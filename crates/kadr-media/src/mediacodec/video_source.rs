//! Frame-accurate reading of a video's pictures with the phone's hardware decoder.
//!
//! Same strategy as the FFmpeg backend: jump to the keyframe before the requested
//! time only when going backwards or more than two seconds ahead, then decode
//! forward, always keeping one decoded frame ahead to know when the current one
//! stops being on screen. A proxy, where every frame is a keyframe (decision
//! record 0046), is opened with [`MediaCodecVideoFrameSource::open_proxy`]: it
//! jumps unless the frame asked for is one of the next few.
//!
//! The proxy maker reads every frame in order, with its time, through
//! [`MediaCodecVideoFrameSource::next_frame_in_order`].
//!
//! Decoded pictures sit in the decoder's own buffers, which must be handed back
//! quickly. Each one is copied as raw bytes (a plain memory copy, reusing two
//! buffers) and only rearranged into a [`YuvPicture`](crate::YuvPicture), and
//! turned upright (decision record 0070), when it is actually shown: after a
//! jump, the frames decoded on the way are never converted.
//!
//! HDR and BT.2020 videos (phones' own) are asked of the decoder with their 10
//! bits (P010) and converted to SDR with the rest (decision record 0072). A
//! decoder that refuses, or fails before its first picture, is started again as
//! for any video, and its 8-bit pictures are converted instead. Their colours are
//! those the decoder announces, or else those the file does.
//!
//! A decoder is never emptied (`flush`) before it has given its first output:
//! Android's `MediaCodec` then forgets the set-up it was started with (H.264's
//! SPS and PPS), and gives pictures in a layout it never describes. A jump
//! before that point (the first frame asked for is not the first one) only
//! moves the extractor, or starts the decoder again if samples were handed to
//! it (decision record 0042, "Lessons").

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::{TimeSpan, Timestamp};
use ndk::media::media_codec::MediaCodec;
use ndk::media::media_format::MediaFormat;

use super::codec_support::{
    BUFFER_FLAG_END_OF_STREAM, CODEC_POLL_TIMEOUT, CodecOutput, FeedOutcome, KEY_COLOR_FORMAT,
    KEY_PROFILE, StallWatch, color_entries_of, crop_of, feed_decoder, mime_type_of, next_output,
    picture_layout_of, start_decoder,
};
use super::color_tags::{
    ColorEntries, PictureColors, is_decoded_with_ten_bits, picture_colors_for,
};
use super::extractor::MediaExtractor;
use super::media_time::{
    FRAME_START_TOLERANCE, MAXIMUM_FORWARD_DECODING_DISTANCE,
    MAXIMUM_FORWARD_DECODING_DISTANCE_IN_PROXIES, frame_is_on_screen_at,
    microseconds_from_timestamp, needs_jump_to_keyframe, timestamp_from_microseconds,
};
use super::picture_layout::{
    COLOR_FORMAT_YUV_P010, COLOR_FORMAT_YUV420_FLEXIBLE, CropRectangle, PictureBufferLayout,
};
use super::probe::{TrackKind, find_track, picture_orientation_of, read_stored_picture_size};
use super::rotation::orientation_for_described_size;
use super::stream_details::{TEN_BITS, profile_bit_depth};
use crate::backend::VideoFrameSource;
use crate::dynamic_range::{SampleStorage, SdrConverter, StoredPicture};
use crate::error::MediaError;
use crate::picture_shrinking::shrink_yuv_picture_to;
use crate::picture_turning::turned_upright;
use crate::video_frame::{VideoFrame, YuvColorSpace, YuvPicture};

/// The sample depth pictures are asked of the decoder with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RequestedDepth {
    /// 8 bits, in any layout the decoder describes.
    EightBits,
    /// 10 bits (P010), for the pictures to convert to SDR.
    TenBits,
}

/// How the decoder currently lays out its pictures (it may change mid-stream).
#[derive(Debug, Clone, Copy)]
struct DecodedPictureFormat {
    layout: PictureBufferLayout,
    crop: CropRectangle,
    /// What the pictures' values mean.
    colors: PictureColors,
}

/// A decoded frame, copied out of the decoder's buffer.
struct DecodedFrame {
    source_time: Timestamp,
    /// The same time as the file stores it, from the first frame.
    time_in_microseconds: i64,
    raw_bytes: Vec<u8>,
    format: DecodedPictureFormat,
    converted_picture: Option<Arc<VideoFrame>>,
}

/// A frame given by [`MediaCodecVideoFrameSource::next_frame_in_order`].
pub(crate) struct FrameInOrder {
    /// Its time from the first frame, in microseconds, as the file stores it.
    pub(crate) time_in_microseconds: i64,
    /// Its picture, upright, at the size asked for.
    pub(crate) picture: YuvPicture,
}

/// Reads the pictures of one file with `MediaCodec`.
pub(crate) struct MediaCodecVideoFrameSource {
    file_path: PathBuf,
    extractor: MediaExtractor,
    /// The video track the extractor reads.
    track_index: usize,
    decoder: MediaCodec,
    /// The depth the decoder was started with.
    requested_depth: RequestedDepth,
    /// The colours the file announces, for a decoder that says nothing.
    track_colors: ColorEntries,
    /// Whether the track's profile has 10 bits.
    has_ten_bit_profile: bool,
    sdr_converter: SdrConverter,
    /// Whether a picture has been decoded since the file was opened.
    has_given_picture: bool,
    /// Where the extractor last jumped to, in the file's microseconds; the start
    /// of the video before any jump.
    last_jump_in_microseconds: i64,
    /// Whether the decoder has given anything (a picture, its format, or the
    /// end) since it started: only then may it be emptied with `flush`.
    has_given_output: bool,
    /// Whether samples were handed to the decoder since it started or was last
    /// emptied.
    has_been_fed: bool,
    /// Presentation time of the first frame, subtracted from every frame's time
    /// so that source time 0 is the first frame (like FFmpeg's stream start).
    stream_start_in_microseconds: i64,
    /// How the decoded pictures are turned before they are given.
    orientation: PictureOrientation,
    /// How far ahead a frame is reached by decoding forward rather than by a
    /// jump to the keyframe before it.
    maximum_forward_decoding_distance: TimeSpan,
    picture_format: Option<DecodedPictureFormat>,
    input_ended: bool,
    output_ended: bool,
    current_frame: Option<DecodedFrame>,
    upcoming_frame: Option<DecodedFrame>,
    /// A byte buffer to reuse for the next decoded frame.
    spare_bytes: Vec<u8>,
}

impl MediaCodecVideoFrameSource {
    /// Opens the pictures of `file_path` and starts a decoder. They are turned
    /// upright, unless `described_size` is their size lying on their side (see
    /// [`MediaBackend::open_video_source_as_described`](crate::MediaBackend::open_video_source_as_described)).
    pub(crate) fn open(
        file_path: &Path,
        described_size: Option<PictureSize>,
    ) -> Result<Self, MediaError> {
        Self::open_with(file_path, described_size, MAXIMUM_FORWARD_DECODING_DISTANCE)
    }

    /// Opens a proxy made by `video_proxy`, every frame of which is a keyframe:
    /// any frame but the next few is reached by a jump, which decodes it alone.
    pub(crate) fn open_proxy(file_path: &Path) -> Result<Self, MediaError> {
        Self::open_with(
            file_path,
            None,
            MAXIMUM_FORWARD_DECODING_DISTANCE_IN_PROXIES,
        )
    }

    fn open_with(
        file_path: &Path,
        described_size: Option<PictureSize>,
        maximum_forward_decoding_distance: TimeSpan,
    ) -> Result<Self, MediaError> {
        let mut extractor = MediaExtractor::open(file_path)?;
        let (track_index, mut track_format) =
            find_track(&extractor, TrackKind::Video).ok_or_else(|| MediaError::NoVideoStream {
                file_path: file_path.to_path_buf(),
            })?;
        extractor
            .select_track(track_index)
            .map_err(|reason| decoding_failure(file_path, reason))?;
        let stream_start_in_microseconds =
            extractor.sample_time_in_microseconds().unwrap_or(0).max(0);
        let stored_size = read_stored_picture_size(&track_format);
        let orientation = orientation_for_described_size(
            picture_orientation_of(&track_format, stored_size),
            stored_size,
            described_size,
        );
        let color_entries = color_entries_of(&track_format);
        let mime_type = mime_type_of(&mut track_format).unwrap_or_default();
        let profile = track_format.i32(KEY_PROFILE);
        let has_ten_bits_to_convert = is_decoded_with_ten_bits(&mime_type, profile, color_entries);
        let wanted_depth = if has_ten_bits_to_convert {
            RequestedDepth::TenBits
        } else {
            RequestedDepth::EightBits
        };
        let (decoder, requested_depth) = start_picture_decoder(&mut track_format, wanted_depth)
            .map_err(|reason| decoding_failure(file_path, reason))?;
        Ok(Self {
            file_path: file_path.to_path_buf(),
            extractor,
            track_index,
            decoder,
            requested_depth,
            track_colors: color_entries,
            has_ten_bit_profile: profile_bit_depth(&mime_type, profile) == Some(TEN_BITS),
            sdr_converter: SdrConverter::default(),
            has_given_picture: false,
            last_jump_in_microseconds: stream_start_in_microseconds,
            has_given_output: false,
            has_been_fed: false,
            stream_start_in_microseconds,
            orientation,
            maximum_forward_decoding_distance,
            picture_format: None,
            input_ended: false,
            output_ended: false,
            current_frame: None,
            upcoming_frame: None,
            spare_bytes: Vec::new(),
        })
    }

    /// Whether the frame already on screen is still the right one.
    fn current_frame_covers(&self, source_time: Timestamp) -> bool {
        let Some(current_frame) = &self.current_frame else {
            return false;
        };
        frame_is_on_screen_at(
            current_frame.source_time,
            self.upcoming_frame.as_ref().map(|frame| frame.source_time),
            self.output_ended,
            source_time,
        )
    }

    /// Jumps to the keyframe at or before `source_time` and empties the decoder.
    fn jump_to_keyframe_before(&mut self, source_time: Timestamp) -> Result<(), MediaError> {
        let target = self.stream_start_in_microseconds + microseconds_from_timestamp(source_time);
        self.extractor
            .seek_to_keyframe_before(target)
            .map_err(|reason| decoding_failure(&self.file_path, reason))?;
        self.last_jump_in_microseconds = target;
        self.empty_decoder()?;
        self.input_ended = false;
        self.output_ended = false;
        for frame in [self.current_frame.take(), self.upcoming_frame.take()]
            .into_iter()
            .flatten()
        {
            self.spare_bytes = frame.raw_bytes;
        }
        Ok(())
    }

    /// Empties the decoder of the samples handed to it, before a jump. Before its
    /// first output, `flush` would also make it forget its set-up: a decoder that
    /// was given nothing is left as it is, one that was given samples is started
    /// again.
    fn empty_decoder(&mut self) -> Result<(), MediaError> {
        if self.has_given_output {
            self.decoder.flush().map_err(|error| {
                decoding_failure(&self.file_path, format!("emptying the decoder: {error}"))
            })?;
        } else if self.has_been_fed {
            self.start_decoder_again(self.requested_depth)?;
        }
        self.has_been_fed = false;
        Ok(())
    }

    /// Replaces the decoder with a new one, given nothing yet, asked for pictures
    /// of `wanted_depth`.
    fn start_decoder_again(&mut self, wanted_depth: RequestedDepth) -> Result<(), MediaError> {
        let mut track_format = self
            .extractor
            .track_format(self.track_index)
            .ok_or_else(|| decoding_failure(&self.file_path, "reading the video track again"))?;
        let (decoder, requested_depth) = start_picture_decoder(&mut track_format, wanted_depth)
            .map_err(|reason| decoding_failure(&self.file_path, reason))?;
        self.decoder = decoder;
        self.requested_depth = requested_depth;
        self.picture_format = None;
        self.has_given_output = false;
        self.has_been_fed = false;
        Ok(())
    }

    /// Goes back to where decoding last started, with a decoder asked for 8 bits:
    /// for one that took the request for 10 bits, then failed.
    fn decode_again_with_eight_bits(&mut self) -> Result<(), MediaError> {
        self.start_decoder_again(RequestedDepth::EightBits)?;
        self.extractor
            .seek_to_keyframe_before(self.last_jump_in_microseconds)
            .map_err(|reason| decoding_failure(&self.file_path, reason))?;
        self.input_ended = false;
        self.output_ended = false;
        Ok(())
    }

    /// Decodes forward until `current_frame` is the frame on screen at `source_time`.
    fn decode_forward_to(&mut self, source_time: Timestamp) -> Result<(), MediaError> {
        loop {
            if let Some(upcoming_frame) = self.upcoming_frame.take() {
                let is_after_target =
                    upcoming_frame.source_time > source_time + FRAME_START_TOLERANCE;
                if is_after_target && self.current_frame.is_some() {
                    self.upcoming_frame = Some(upcoming_frame);
                    return Ok(());
                }
                if let Some(replaced_frame) = self.current_frame.replace(upcoming_frame) {
                    self.spare_bytes = replaced_frame.raw_bytes;
                }
            }
            match self.decode_next_frame()? {
                Some(decoded_frame) => self.upcoming_frame = Some(decoded_frame),
                None => return Ok(()),
            }
        }
    }

    /// Decodes the next frame, or returns `None` at the end of the video. A decoder
    /// asked for 10 bits that fails before its first picture is given a second
    /// chance with 8.
    fn decode_next_frame(&mut self) -> Result<Option<DecodedFrame>, MediaError> {
        let mut decoded_frame = self.decode_next_frame_as_requested();
        let may_try_eight_bits =
            self.requested_depth == RequestedDepth::TenBits && !self.has_given_picture;
        if decoded_frame.is_err() && may_try_eight_bits {
            self.decode_again_with_eight_bits()?;
            decoded_frame = self.decode_next_frame_as_requested();
        }
        self.has_given_picture |= matches!(decoded_frame, Ok(Some(_)));
        decoded_frame
    }

    /// Decodes the next frame with the decoder as it is, or returns `None` at the
    /// end of the video.
    fn decode_next_frame_as_requested(&mut self) -> Result<Option<DecodedFrame>, MediaError> {
        let mut stall_watch = StallWatch::new();
        while !self.output_ended {
            if !self.input_ended {
                match feed_decoder(&self.decoder, &mut self.extractor)
                    .map_err(|reason| decoding_failure(&self.file_path, reason))?
                {
                    FeedOutcome::SampleGiven => {
                        self.has_been_fed = true;
                        stall_watch.record_progress();
                    }
                    FeedOutcome::EndOfStreamGiven => {
                        self.has_been_fed = true;
                        self.input_ended = true;
                    }
                    FeedOutcome::DecoderBusy => {}
                }
            }
            if let Some(frame) = self.take_decoder_output()? {
                return Ok(Some(frame));
            }
            stall_watch
                .check("decoding the video")
                .map_err(|reason| decoding_failure(&self.file_path, reason))?;
        }
        Ok(None)
    }

    /// Takes one output of the decoder, if there is one: a frame, a format change
    /// or the end of the video.
    fn take_decoder_output(&mut self) -> Result<Option<DecodedFrame>, MediaError> {
        let output = next_output(&self.decoder, CODEC_POLL_TIMEOUT)
            .map_err(|reason| decoding_failure(&self.file_path, reason))?;
        let buffer = match output {
            CodecOutput::Buffer(buffer) => buffer,
            CodecOutput::FormatChanged => {
                self.has_given_output = true;
                self.picture_format = Some(self.read_picture_format()?);
                return Ok(None);
            }
            CodecOutput::NothingYet => return Ok(None),
        };
        self.has_given_output = true;
        let information = *buffer.info();
        let is_end_of_stream = information.flags() & BUFFER_FLAG_END_OF_STREAM != 0;
        let has_picture = information.size() > 0;
        let decoded_frame = if has_picture {
            let format = match self.picture_format {
                Some(format) => format,
                None => self.read_picture_format()?,
            };
            self.picture_format = Some(format);
            let offset = usize::try_from(information.offset()).unwrap_or(0);
            let size = usize::try_from(information.size()).unwrap_or(0);
            let mut raw_bytes = std::mem::take(&mut self.spare_bytes);
            raw_bytes.clear();
            raw_bytes.extend_from_slice(
                buffer
                    .buffer()
                    .get(offset..offset + size)
                    .unwrap_or_default(),
            );
            if self.requested_depth == RequestedDepth::TenBits && !self.has_given_picture {
                // A layout that does not fit the picture is found out now, while
                // 8 bits can still be asked for.
                format
                    .layout
                    .visible_windows(&raw_bytes, format.crop)
                    .map_err(|error| decoding_failure(&self.file_path, error.to_string()))?;
            }
            let time_in_microseconds =
                information.presentation_time_us() - self.stream_start_in_microseconds;
            Some(DecodedFrame {
                source_time: timestamp_from_microseconds(time_in_microseconds),
                time_in_microseconds,
                raw_bytes,
                format,
                converted_picture: None,
            })
        } else {
            None
        };
        self.decoder
            .release_output_buffer(buffer, false)
            .map_err(|error| {
                decoding_failure(&self.file_path, format!("handing a picture back: {error}"))
            })?;
        if is_end_of_stream {
            self.output_ended = true;
        }
        Ok(decoded_frame)
    }

    /// Reads the decoder's current picture layout, crop and colour space.
    fn read_picture_format(&self) -> Result<DecodedPictureFormat, MediaError> {
        let output_format = self.decoder.output_format();
        let layout = picture_layout_of(&output_format)
            .map_err(|error| decoding_failure(&self.file_path, error.to_string()))?;
        let crop = crop_of(&output_format, &layout);
        let has_ten_bits = layout.storage != SampleStorage::EightBits || self.has_ten_bit_profile;
        Ok(DecodedPictureFormat {
            layout,
            crop,
            colors: picture_colors_for(
                color_entries_of(&output_format),
                self.track_colors,
                has_ten_bits,
                (crop.width, crop.height),
            ),
        })
    }

    /// Converts the current frame (once) and returns it.
    fn current_frame_converted(
        &mut self,
        source_time: Timestamp,
    ) -> Result<Arc<VideoFrame>, MediaError> {
        let file_path = self.file_path.clone();
        let current_frame = self.current_frame.as_mut().ok_or_else(|| {
            decoding_failure(
                &file_path,
                format!("reading the frame at {source_time}: the file has no frame there"),
            )
        })?;
        if let Some(converted_picture) = &current_frame.converted_picture {
            return Ok(Arc::clone(converted_picture));
        }
        let converted_picture = Arc::new(converted(
            current_frame,
            self.orientation,
            &mut self.sdr_converter,
            &file_path,
        )?);
        current_frame.converted_picture = Some(Arc::clone(&converted_picture));
        Ok(converted_picture)
    }

    /// The next frame in presentation order, converted, upright and shrunk to
    /// `size`, with its time; `None` after the last one. For reading a whole file
    /// once, in order (making a proxy): a source read so is never asked for frames
    /// by time.
    pub(crate) fn next_frame_in_order(
        &mut self,
        size: PictureSize,
    ) -> Result<Option<FrameInOrder>, MediaError> {
        let Some(frame) = self.decode_next_frame()? else {
            return Ok(None);
        };
        let picture = converted_and_shrunk(
            &frame,
            self.orientation,
            size,
            &mut self.sdr_converter,
            &self.file_path,
        )?;
        let time_in_microseconds = frame.time_in_microseconds;
        self.spare_bytes = frame.raw_bytes;
        Ok(Some(FrameInOrder {
            time_in_microseconds,
            picture,
        }))
    }
}

impl DecodedFrame {
    /// The picture to convert to SDR, read where the decoder's bytes were copied;
    /// `None` for an ordinary one.
    fn picture_to_convert(
        &self,
        file_path: &Path,
    ) -> Result<Option<StoredPicture<'_>>, MediaError> {
        self.format
            .colors
            .to_convert
            .map(|colors| {
                self.format
                    .layout
                    .picture_to_convert(&self.raw_bytes, self.format.crop, colors)
                    .map_err(|error| decoding_failure(file_path, error.to_string()))
            })
            .transpose()
    }
}

/// `picture` in SDR.
fn converted_to_sdr(
    picture: &StoredPicture<'_>,
    sdr_converter: &mut SdrConverter,
    file_path: &Path,
) -> Result<YuvPicture, MediaError> {
    sdr_converter
        .convert(picture)
        .map_err(|error| decoding_failure(file_path, format!("converting an HDR picture: {error}")))
}

/// The picture of a decoded frame, read from the decoder's layout, in SDR and
/// turned upright.
fn converted(
    frame: &DecodedFrame,
    orientation: PictureOrientation,
    sdr_converter: &mut SdrConverter,
    file_path: &Path,
) -> Result<VideoFrame, MediaError> {
    let picture = match frame.picture_to_convert(file_path)? {
        Some(picture) => converted_to_sdr(&picture, sdr_converter, file_path)?,
        None => frame
            .format
            .layout
            .read_picture(
                &frame.raw_bytes,
                frame.format.crop,
                frame.format.colors.color_space,
            )
            .map_err(|error| decoding_failure(file_path, error.to_string()))?,
    };
    Ok(turned_upright(VideoFrame::Yuv420(picture), orientation))
}

/// Like [`converted`], shrunk to `size`. A picture to convert to SDR is shrunk
/// first: there is then much less to convert.
fn converted_and_shrunk(
    frame: &DecodedFrame,
    orientation: PictureOrientation,
    size: PictureSize,
    sdr_converter: &mut SdrConverter,
    file_path: &Path,
) -> Result<YuvPicture, MediaError> {
    let picture = match frame.picture_to_convert(file_path)? {
        Some(picture) => {
            let stored_size = orientation.turned_size(size);
            let shrunk = picture.shrunk_to(
                stored_size.width_in_pixels as usize,
                stored_size.height_in_pixels as usize,
            );
            let converted = converted_to_sdr(&shrunk.as_stored(), sdr_converter, file_path)?;
            turned_upright(VideoFrame::Yuv420(converted), orientation)
        }
        None => converted(frame, orientation, sdr_converter, file_path)?,
    };
    Ok(shrunk_picture(picture, size))
}

/// `frame` as YUV 4:2:0 at `size`. Android's decoders only give YUV; a picture
/// given as RGBA would be converted with BT.709, as the export converts its
/// canvas.
fn shrunk_picture(frame: VideoFrame, size: PictureSize) -> YuvPicture {
    let picture = match frame {
        VideoFrame::Yuv420(picture) => picture,
        VideoFrame::Rgba(image) => YuvPicture::from_rgba(&image, YuvColorSpace::BT709_LIMITED),
    };
    if picture.width() == size.width_in_pixels && picture.height() == size.height_in_pixels {
        return picture;
    }
    shrink_yuv_picture_to(&picture, size)
}

impl VideoFrameSource for MediaCodecVideoFrameSource {
    fn frame_at(&mut self, source_time: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
        if !self.current_frame_covers(source_time) {
            let current_start = self.current_frame.as_ref().map(|frame| frame.source_time);
            if needs_jump_to_keyframe(
                current_start,
                source_time,
                self.maximum_forward_decoding_distance,
            ) {
                self.jump_to_keyframe_before(source_time)?;
            }
            self.decode_forward_to(source_time)?;
        }
        self.current_frame_converted(source_time)
    }

    fn quick_frame_near(&mut self, source_time: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
        if !self.current_frame_covers(source_time) {
            self.jump_to_keyframe_before(source_time)?;
            self.current_frame = self.decode_next_frame()?;
        }
        self.current_frame_converted(source_time)
    }
}

/// Creates and starts a decoder for a video track, and says which depth it was
/// asked for: `wanted_depth`, or 8 bits when it refuses 10.
///
/// 8 bits are asked for as "flexible" YUV 4:2:0: every Android decoder can give
/// it, described exactly by its format; without asking, some give vendor layouts.
fn start_picture_decoder(
    track_format: &mut MediaFormat,
    wanted_depth: RequestedDepth,
) -> Result<(MediaCodec, RequestedDepth), String> {
    if wanted_depth == RequestedDepth::TenBits {
        track_format.set_i32(KEY_COLOR_FORMAT, COLOR_FORMAT_YUV_P010);
        if let Ok(decoder) = start_decoder(track_format) {
            return Ok((decoder, RequestedDepth::TenBits));
        }
    }
    track_format.set_i32(KEY_COLOR_FORMAT, COLOR_FORMAT_YUV420_FLEXIBLE);
    start_decoder(track_format).map(|decoder| (decoder, RequestedDepth::EightBits))
}

/// Builds the "could not decode" error for a video.
fn decoding_failure(file_path: &Path, reason: impl Into<String>) -> MediaError {
    MediaError::DecodingFailed {
        file_path: file_path.to_path_buf(),
        reason: reason.into(),
    }
}
