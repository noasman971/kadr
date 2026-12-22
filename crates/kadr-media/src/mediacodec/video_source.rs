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
    StallWatch, color_space_of, crop_of, feed_decoder, next_output, picture_layout_of,
    start_decoder,
};
use super::extractor::MediaExtractor;
use super::media_time::{
    FRAME_START_TOLERANCE, MAXIMUM_FORWARD_DECODING_DISTANCE,
    MAXIMUM_FORWARD_DECODING_DISTANCE_IN_PROXIES, frame_is_on_screen_at,
    microseconds_from_timestamp, needs_jump_to_keyframe, timestamp_from_microseconds,
};
use super::picture_layout::{COLOR_FORMAT_YUV420_FLEXIBLE, CropRectangle, PictureBufferLayout};
use super::probe::{TrackKind, find_track, picture_orientation_of, read_stored_picture_size};
use super::rotation::orientation_for_described_size;
use crate::backend::VideoFrameSource;
use crate::error::MediaError;
use crate::picture_turning::turned_upright;
use crate::video_frame::{VideoFrame, YuvColorSpace};

/// How the decoder currently lays out its pictures (it may change mid-stream).
#[derive(Debug, Clone, Copy)]
struct DecodedPictureFormat {
    layout: PictureBufferLayout,
    crop: CropRectangle,
    color_space: YuvColorSpace,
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
    /// Its picture, upright.
    pub(crate) picture: VideoFrame,
}

/// Reads the pictures of one file with `MediaCodec`.
pub(crate) struct MediaCodecVideoFrameSource {
    file_path: PathBuf,
    extractor: MediaExtractor,
    /// The video track the extractor reads.
    track_index: usize,
    decoder: MediaCodec,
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
        let decoder = start_picture_decoder(&mut track_format)
            .map_err(|reason| decoding_failure(file_path, reason))?;
        Ok(Self {
            file_path: file_path.to_path_buf(),
            extractor,
            track_index,
            decoder,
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
            let mut track_format =
                self.extractor
                    .track_format(self.track_index)
                    .ok_or_else(|| {
                        decoding_failure(&self.file_path, "reading the video track again")
                    })?;
            self.decoder = start_picture_decoder(&mut track_format)
                .map_err(|reason| decoding_failure(&self.file_path, reason))?;
            self.picture_format = None;
        }
        self.has_been_fed = false;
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

    /// Decodes the next frame, or returns `None` at the end of the video.
    fn decode_next_frame(&mut self) -> Result<Option<DecodedFrame>, MediaError> {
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
        Ok(DecodedPictureFormat {
            layout,
            crop,
            color_space: color_space_of(&output_format, crop.height),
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
        let converted_picture = Arc::new(converted(current_frame, self.orientation, &file_path)?);
        current_frame.converted_picture = Some(Arc::clone(&converted_picture));
        Ok(converted_picture)
    }

    /// The next frame in presentation order, converted and upright, with its
    /// time; `None` after the last one. For reading a whole file once, in
    /// order (making a proxy): a source read so is never asked for frames by
    /// time.
    pub(crate) fn next_frame_in_order(&mut self) -> Result<Option<FrameInOrder>, MediaError> {
        let Some(frame) = self.decode_next_frame()? else {
            return Ok(None);
        };
        let picture = converted(&frame, self.orientation, &self.file_path)?;
        let time_in_microseconds = frame.time_in_microseconds;
        self.spare_bytes = frame.raw_bytes;
        Ok(Some(FrameInOrder {
            time_in_microseconds,
            picture,
        }))
    }
}

/// The picture of a decoded frame, read from the decoder's layout and turned
/// upright.
fn converted(
    frame: &DecodedFrame,
    orientation: PictureOrientation,
    file_path: &Path,
) -> Result<VideoFrame, MediaError> {
    let DecodedPictureFormat {
        layout,
        crop,
        color_space,
    } = frame.format;
    let picture = layout
        .read_picture(&frame.raw_bytes, crop, color_space)
        .map_err(|error| decoding_failure(file_path, error.to_string()))?;
    Ok(turned_upright(VideoFrame::Yuv420(picture), orientation))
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

/// Creates and starts a decoder for a video track, asking for "flexible" YUV
/// 4:2:0: every Android decoder can give it, described exactly by its format;
/// without asking, some give vendor layouts.
fn start_picture_decoder(track_format: &mut MediaFormat) -> Result<MediaCodec, String> {
    track_format.set_i32(KEY_COLOR_FORMAT, COLOR_FORMAT_YUV420_FLEXIBLE);
    start_decoder(track_format)
}

/// Builds the "could not decode" error for a video.
fn decoding_failure(file_path: &Path, reason: impl Into<String>) -> MediaError {
    MediaError::DecodingFailed {
        file_path: file_path.to_path_buf(),
        reason: reason.into(),
    }
}
