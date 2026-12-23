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
//! decoder that refuses, or fails before its first picture, is closed and asked
//! again, in case the phone was busy; then another is started as for any video,
//! and its 8-bit pictures are converted instead. The next videos of the same kind
//! are asked for 8 bits at once (`ten_bit_decoding`), unless one of them was read
//! with 10. What the pictures' values mean is what the decoder
//! announces, or else what the file does (`color_tags`). How each opened video is
//! read is told to the app's log once (`reading_report`).
//!
//! A decoder is never emptied (`flush`) before it has given its first output:
//! Android's `MediaCodec` then forgets the set-up it was started with (H.264's
//! SPS and PPS), and gives pictures in a layout it never describes. A jump
//! before that point (the first frame asked for is not the first one) only
//! moves the extractor, or starts the decoder again if samples were handed to
//! it (decision record 0042, "Lessons").

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::{TimeSpan, Timestamp};
use ndk::media::media_codec::MediaCodec;
use ndk::media::media_format::MediaFormat;

use super::codec_support::{
    BUFFER_FLAG_END_OF_STREAM, CODEC_POLL_TIMEOUT, CodecOutput, FeedOutcome, KEY_COLOR_FORMAT,
    KEY_PROFILE, StallWatch, color_entries_of, crop_of, described_output_of, feed_decoder,
    mime_type_of, next_output, picture_layout_of, start_decoder_once,
};
use super::codec_waiting::StartFailure;
use super::color_tags::{ColorEntries, PictureColors, picture_colors_for};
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
use super::reading_report::{ReadingReport, reason_without_path, send};
use super::rotation::orientation_for_described_size;
use super::software_decoding::{
    DecoderChoice, first_decoder_choice, remember_software_is_needed, software_decoder_names,
};
use super::stream_details::{TEN_BITS, profile_bit_depth};
use super::ten_bit_decoding::{
    RequestedDepth, StartedDecoder, VideoKind, known_ten_bit_failure, needed_depth,
    remember_ten_bit_failure, remember_ten_bits_work, start_with_depth,
};
use crate::backend::VideoFrameSource;
use crate::dynamic_range::{SampleStorage, SdrConverter, StoredPicture};
use crate::error::MediaError;
use crate::picture_shrinking::shrink_yuv_picture_to;
use crate::picture_turning::turned_upright;
use crate::video_frame::{VideoFrame, YuvColorSpace, YuvPicture};

/// How long a decoder asked for 10 bits may give nothing before its first picture:
/// shorter than for any other wait, since 8 bits can still be asked for.
const FIRST_TEN_BIT_PICTURE_TIMEOUT: Duration = Duration::from_secs(2);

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
    /// The decoder; `None` when it was closed to start another, which failed.
    decoder: Option<MediaCodec>,
    /// Whose decoder it is.
    decoder_choice: DecoderChoice,
    /// Why the phone's decoder was given up for Android's, when it was here.
    phone_decoder_failure: Option<String>,
    /// The depth the video's pictures need.
    needed_depth: RequestedDepth,
    /// The depth the decoder was started with.
    requested_depth: RequestedDepth,
    /// The depth the first decoder was asked for.
    first_depth_asked: RequestedDepth,
    /// Why 10 bits were given up, when they were: here, or for an earlier video of
    /// the same kind.
    ten_bit_failure: Option<String>,
    /// The track's codec type and profile.
    video_kind: VideoKind,
    /// The size the track says, before any rotation.
    stored_size: PictureSize,
    /// The colours the file announces, for a decoder that says nothing.
    track_colors: ColorEntries,
    sdr_converter: SdrConverter,
    /// Whether a picture has been decoded since the file was opened.
    has_given_picture: bool,
    /// Whether how the video is read was told to the app's log.
    is_reported: bool,
    /// Where the extractor last jumped to, in the file's microseconds; the start
    /// of the video before any jump.
    last_jump_in_microseconds: i64,
    /// Whether the decoder has given anything (a picture, its format, or the
    /// end) since it started: only then may it be emptied with `flush`.
    has_given_output: bool,
    /// Whether samples were handed to the decoder since it started or was last
    /// emptied.
    has_been_fed: bool,
    /// Whether the decoder was given up for giving nothing for too long.
    has_stalled: bool,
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
        let track_colors = color_entries_of(&track_format);
        let video_kind = VideoKind {
            mime_type: mime_type_of(&mut track_format).unwrap_or_default(),
            profile: track_format.i32(KEY_PROFILE),
        };
        let decoder_choice = first_decoder_choice(
            &video_kind,
            (stored_size.width_in_pixels, stored_size.height_in_pixels),
        );
        let needed_depth = needed_depth(&video_kind, track_colors);
        let ten_bit_failure = match needed_depth {
            RequestedDepth::TenBits => known_ten_bit_failure(decoder_choice, &video_kind),
            RequestedDepth::EightBits => None,
        };
        let first_depth_asked = if ten_bit_failure.is_some() {
            RequestedDepth::EightBits
        } else {
            needed_depth
        };
        let mut source = Self {
            file_path: file_path.to_path_buf(),
            extractor,
            track_index,
            decoder: None,
            decoder_choice,
            phone_decoder_failure: None,
            needed_depth,
            requested_depth: first_depth_asked,
            first_depth_asked,
            ten_bit_failure,
            video_kind,
            stored_size,
            track_colors,
            sdr_converter: SdrConverter::default(),
            has_given_picture: false,
            is_reported: false,
            last_jump_in_microseconds: stream_start_in_microseconds,
            has_given_output: false,
            has_been_fed: false,
            has_stalled: false,
            stream_start_in_microseconds,
            orientation,
            maximum_forward_decoding_distance,
            picture_format: None,
            input_ended: false,
            output_ended: false,
            current_frame: None,
            upcoming_frame: None,
            spare_bytes: Vec::new(),
        };
        let mut started = source.start_decoder_again(first_depth_asked);
        if let Err(error) = &started
            && source.can_try_the_software_decoder()
        {
            // The phone's may only be busy with other videos: not remembered.
            source.phone_decoder_failure = Some(reason_without_path(error));
            source.decoder_choice = DecoderChoice::Software;
            started = source.start_decoder_again(needed_depth);
        }
        source.report_unless_done(started.as_ref().err());
        started.map(|()| source)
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
    /// again, and so is a missing one.
    fn empty_decoder(&mut self) -> Result<(), MediaError> {
        match &self.decoder {
            Some(decoder) if self.has_given_output => decoder.flush().map_err(|error| {
                decoding_failure(&self.file_path, format!("emptying the decoder: {error}"))
            })?,
            Some(_) if !self.has_been_fed => {}
            Some(_) | None => self.start_decoder_again(self.requested_depth)?,
        }
        self.has_been_fed = false;
        Ok(())
    }

    /// Replaces the decoder with a new one, given nothing yet, asked for pictures
    /// of `wanted_depth`. The old one is closed first: a phone runs few at once.
    fn start_decoder_again(&mut self, wanted_depth: RequestedDepth) -> Result<(), MediaError> {
        self.decoder = None;
        self.picture_format = None;
        self.has_given_output = false;
        self.has_been_fed = false;
        self.has_stalled = false;
        let mut track_format = self
            .extractor
            .track_format(self.track_index)
            .ok_or_else(|| decoding_failure(&self.file_path, "reading the video track again"))?;
        let started = start_picture_decoder(&mut track_format, wanted_depth, self.decoder_choice)
            .map_err(|reason| decoding_failure(&self.file_path, reason))?;
        self.decoder = Some(started.decoder);
        self.requested_depth = started.depth;
        if started.ten_bit_failure.is_some() {
            self.ten_bit_failure = started.ten_bit_failure;
        }
        Ok(())
    }

    /// Goes back to where decoding last started, with a decoder asked for 8 bits:
    /// for one that took the request for 10 bits, then failed.
    fn decode_again_with_eight_bits(&mut self) -> Result<(), MediaError> {
        self.decode_again_with(RequestedDepth::EightBits)
    }

    /// Goes back to where decoding last started, with Android's own decoder in
    /// place of the phone's.
    fn decode_again_in_software(&mut self) -> Result<(), MediaError> {
        self.decoder_choice = DecoderChoice::Software;
        self.decode_again_with(self.needed_depth)
    }

    /// Goes back to where decoding last started, with a new decoder.
    fn decode_again_with(&mut self, wanted_depth: RequestedDepth) -> Result<(), MediaError> {
        self.start_decoder_again(wanted_depth)?;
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
    /// chance, then a third with 8, and a phone's decoder that gives no picture at
    /// all is replaced with Android's own.
    fn decode_next_frame(&mut self) -> Result<Option<DecodedFrame>, MediaError> {
        let mut decoded_frame = self.decode_next_frame_as_requested();
        if self.is_waiting_for_first_ten_bit_picture()
            && decoded_frame.is_err()
            && !self.has_stalled
        {
            // Android may have taken it back for another video, and says so at once:
            // the depth is not to blame. One that only gave nothing is not asked
            // again, which would double the wait.
            decoded_frame = self
                .decode_again_with(RequestedDepth::TenBits)
                .and_then(|()| self.decode_next_frame_as_requested());
        }
        if self.is_waiting_for_first_ten_bit_picture()
            && let Err(error) = &decoded_frame
        {
            self.ten_bit_failure = Some(reason_without_path(error));
            decoded_frame = self
                .decode_again_with_eight_bits()
                .and_then(|()| self.decode_next_frame_as_requested());
        }
        if let Err(error) = &decoded_frame
            && self.can_try_the_software_decoder()
        {
            let phone_failure = reason_without_path(error);
            let (depth_failure, phone_depth) = (self.ten_bit_failure.take(), self.requested_depth);
            let in_software = self
                .decode_again_in_software()
                .and_then(|()| self.decode_next_frame_as_requested());
            self.phone_decoder_failure = Some(phone_failure);
            if matches!(in_software, Ok(Some(_))) {
                remember_software_is_needed(
                    &self.video_kind,
                    (
                        self.stored_size.width_in_pixels,
                        self.stored_size.height_in_pixels,
                    ),
                );
                decoded_frame = in_software;
            } else {
                // Neither reads it: the phone's failure is the one to tell.
                (self.ten_bit_failure, self.requested_depth) = (depth_failure, phone_depth);
            }
        }
        if matches!(decoded_frame, Ok(Some(_))) && !self.has_given_picture {
            self.has_given_picture = true;
            match (self.requested_depth, &self.ten_bit_failure) {
                (RequestedDepth::TenBits, _) => {
                    remember_ten_bits_work(self.decoder_choice, &self.video_kind);
                }
                // 8 bits work where 10 did not: only now is the depth to blame.
                (RequestedDepth::EightBits, Some(reason)) => {
                    remember_ten_bit_failure(self.decoder_choice, &self.video_kind, reason);
                }
                (RequestedDepth::EightBits, None) => {}
            }
            self.report_unless_done(None);
        } else if let Err(error) = &decoded_frame {
            self.report_unless_done(Some(error));
        }
        decoded_frame
    }

    /// Whether 10 bits were asked for and no picture came yet: 8 can still be.
    fn is_waiting_for_first_ten_bit_picture(&self) -> bool {
        self.requested_depth == RequestedDepth::TenBits && !self.has_given_picture
    }

    /// Whether the phone's decoder failed without a picture, and Android has one of
    /// its own for this codec.
    fn can_try_the_software_decoder(&self) -> bool {
        self.decoder_choice == DecoderChoice::Phone
            && !self.has_given_picture
            && !software_decoder_names(&self.video_kind.mime_type).is_empty()
    }

    /// Tells the app's log, once, how the video is read: when its first picture
    /// comes, or when `failure` leaves it without one.
    fn report_unless_done(&mut self, failure: Option<&MediaError>) {
        let is_told_later = failure.is_none() && !self.has_given_picture;
        if self.is_reported || is_told_later {
            return;
        }
        self.is_reported = true;
        let (width, height) = (
            self.stored_size.width_in_pixels,
            self.stored_size.height_in_pixels,
        );
        send(&ReadingReport {
            is_proxy: self.maximum_forward_decoding_distance
                == MAXIMUM_FORWARD_DECODING_DISTANCE_IN_PROXIES,
            video_kind: self.video_kind.clone(),
            stored_size: (width, height),
            track_colors: self.track_colors,
            first_depth_asked: self.first_depth_asked,
            depth_used: self.requested_depth,
            ten_bit_failure: self.ten_bit_failure.clone(),
            phone_decoder_failure: self.phone_decoder_failure.clone(),
            decoder_name: self
                .decoder
                .as_ref()
                .and_then(|decoder| decoder.name().ok()),
            output: self
                .decoder
                .as_ref()
                .filter(|_| self.has_given_output)
                .map(|decoder| described_output_of(&decoder.output_format())),
            picture_colors: self.picture_format.map(|format| format.colors),
            failure: failure.map(reason_without_path),
        });
    }

    /// Decodes the next frame with the decoder as it is, or returns `None` at the
    /// end of the video.
    fn decode_next_frame_as_requested(&mut self) -> Result<Option<DecodedFrame>, MediaError> {
        let mut stall_watch = if self.decoder_choice == DecoderChoice::Phone
            && self.is_waiting_for_first_ten_bit_picture()
        {
            StallWatch::with_limit(FIRST_TEN_BIT_PICTURE_TIMEOUT)
        } else {
            StallWatch::new()
        };
        while !self.output_ended {
            if !self.input_ended {
                let decoder = running_decoder(&self.decoder, &self.file_path)?;
                match feed_decoder(decoder, &mut self.extractor)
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
            if let Err(reason) = stall_watch.check("decoding the video") {
                self.has_stalled = true;
                return Err(decoding_failure(&self.file_path, reason));
            }
        }
        Ok(None)
    }

    /// Takes one output of the decoder, if there is one: a frame, a format change
    /// or the end of the video.
    fn take_decoder_output(&mut self) -> Result<Option<DecodedFrame>, MediaError> {
        let decoder = running_decoder(&self.decoder, &self.file_path)?;
        let output = next_output(decoder, CODEC_POLL_TIMEOUT)
            .map_err(|reason| decoding_failure(&self.file_path, reason))?;
        let buffer = match output {
            CodecOutput::Buffer(buffer) => buffer,
            CodecOutput::FormatChanged => {
                self.has_given_output = true;
                self.picture_format = Some(self.read_picture_format(decoder)?);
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
                None => self.read_picture_format(decoder)?,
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
            if self.is_waiting_for_first_ten_bit_picture() {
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
        decoder
            .release_output_buffer(buffer, false)
            .map_err(|error| {
                decoding_failure(&self.file_path, format!("handing a picture back: {error}"))
            })?;
        if is_end_of_stream {
            self.output_ended = true;
        }
        Ok(decoded_frame)
    }

    /// Reads the decoder's current picture layout, crop and colours.
    fn read_picture_format(
        &self,
        decoder: &MediaCodec,
    ) -> Result<DecodedPictureFormat, MediaError> {
        let output_format = decoder.output_format();
        let layout = picture_layout_of(&output_format)
            .map_err(|error| decoding_failure(&self.file_path, error.to_string()))?;
        let crop = crop_of(&output_format, &layout);
        let VideoKind { mime_type, profile } = &self.video_kind;
        let has_ten_bits = layout.storage != SampleStorage::EightBits
            || profile_bit_depth(mime_type, *profile) == Some(TEN_BITS);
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

/// The decoder, unless another could not take its place.
fn running_decoder<'source>(
    decoder: &'source Option<MediaCodec>,
    file_path: &Path,
) -> Result<&'source MediaCodec, MediaError> {
    decoder
        .as_ref()
        .ok_or_else(|| decoding_failure(file_path, "the decoder could not be started again"))
}

/// Creates and starts a decoder for a video track, asked for pictures of
/// `wanted_depth`, or of 8 bits when it keeps refusing 10.
fn start_picture_decoder(
    track_format: &mut MediaFormat,
    wanted_depth: RequestedDepth,
    choice: DecoderChoice,
) -> Result<StartedDecoder<MediaCodec>, String> {
    start_with_depth(
        wanted_depth,
        |depth| start_picture_decoder_once(track_format, depth, choice),
        std::thread::sleep,
    )
}

/// Creates and starts a decoder asked for pictures of `depth`, or says why it did
/// not start.
///
/// 8 bits are asked for as "flexible" YUV 4:2:0: every Android decoder can give
/// it, described exactly by its format; without asking, some give vendor layouts.
fn start_picture_decoder_once(
    track_format: &mut MediaFormat,
    depth: RequestedDepth,
    choice: DecoderChoice,
) -> Result<MediaCodec, StartFailure> {
    let color_format = match depth {
        RequestedDepth::TenBits => COLOR_FORMAT_YUV_P010,
        RequestedDepth::EightBits => COLOR_FORMAT_YUV420_FLEXIBLE,
    };
    track_format.set_i32(KEY_COLOR_FORMAT, color_format);
    start_decoder_once(track_format, choice)
}

/// Builds the "could not decode" error for a video.
fn decoding_failure(file_path: &Path, reason: impl Into<String>) -> MediaError {
    MediaError::DecodingFailed {
        file_path: file_path.to_path_buf(),
        reason: reason.into(),
    }
}
