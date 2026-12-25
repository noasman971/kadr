//! Frame-accurate reading of the pictures of a video file, turned upright.
//!
//! Video files only allow jumping to *keyframes*, which can be seconds apart.
//! To show the exact frame at a given time, the source jumps to the keyframe
//! before it and decodes forward until it reaches the frame that is on screen
//! at that time. Requests in increasing order (playback, export) just keep
//! decoding forward without jumping, up to a distance that depends on what the
//! pictures are read for ([`ReadingPurpose`]).
//!
//! The source always keeps one decoded frame ahead (`upcoming_frame`): that is how
//! it knows the current frame is still the one on screen.
//!
//! Under a finger or a mouse that slides fast, the exact frame does not show: a
//! *quick picture* is the keyframe itself, one picture decoded instead of a whole
//! group of them (`quick_frame_near`).
//!
//! Files store frame times rounded to their time unit: a decoded frame's time
//! is put back on the nominal frame grid when it is that close to it
//! (`frame_time_on_grid`), so that asking for a frame's exact time gives it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ffmpeg_next as ffmpeg;
use ffmpeg_next::Rational;
use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};

use super::known_files::{StreamKind, open_stream};
use super::picture_conversion::PictureConverter;
use super::time_conversion::{
    frame_time_on_grid, frame_time_rounding, microseconds_from_timestamp,
    timestamp_from_stream_units,
};
use super::{
    DecoderThreading, PictureDecoder, decoding_failure, is_still_image_format, open_picture_decoder,
};
use crate::backend::VideoFrameSource;
use crate::error::MediaError;
use crate::picture_turning::turned_upright;
use crate::video_frame::VideoFrame;

/// Beyond this distance ahead, a jump to a keyframe is taken rather than decoding
/// forward, while nothing is known of where the keyframes are.
const MAXIMUM_FORWARD_DECODING_DISTANCE: TimeSpan = TimeSpan::from_milliseconds(2_000);

/// The same for a proxy, which has a keyframe every few frames: 6 frames at 30 per
/// second. Longer than a step of the fastest playback (133 ms at 4 times the speed),
/// which must go on without jumping.
const MAXIMUM_FORWARD_DECODING_DISTANCE_IN_A_PROXY: TimeSpan = TimeSpan::from_milliseconds(200);

/// The same for an original shown by the preview, however close its keyframes are. After
/// a jump, the decoder first reads a frame per thread, up to 16, before it gives any.
const SHORTEST_JUMP_AHEAD_IN_AN_ORIGINAL: TimeSpan = TimeSpan::from_milliseconds(500);

/// The longest move forward that counts as going on with the reading, frame after
/// frame: a step of the fastest playback (133 ms) and a little more.
const LONGEST_STEP_AHEAD: TimeSpan = TimeSpan::from_milliseconds(200);

/// What a file's pictures are read for. The frame given for a time is the same for all
/// three; how it is reached, and its size, are not (decision record 0078).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadingPurpose {
    /// Exports, analyses and the pictures shown to Claude: mostly in order.
    WholePictures,
    /// The preview and the thumbnails, from the original: many jumps, and pictures whose
    /// longer side needs no more than `sufficient_longer_side` pixels.
    Preview { sufficient_longer_side: u32 },
    /// The preview and the thumbnails, from a proxy.
    Proxy,
}

impl ReadingPurpose {
    fn decoder_threading(self) -> DecoderThreading {
        match self {
            Self::WholePictures | Self::Preview { .. } => DecoderThreading::Frames,
            Self::Proxy => DecoderThreading::Slices,
        }
    }

    fn picture_converter(self) -> PictureConverter {
        match self {
            Self::Preview {
                sufficient_longer_side,
            } => PictureConverter::for_pictures_shown_at(sufficient_longer_side),
            Self::WholePictures | Self::Proxy => PictureConverter::default(),
        }
    }
}

/// How far apart a file's keyframes are, as far as the frames read so far tell.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct KeyframeSpacing {
    last_keyframe: Option<Timestamp>,
    longest_seen: Option<TimeSpan>,
}

impl KeyframeSpacing {
    /// Counts a keyframe read while decoding forwards.
    fn see_keyframe(&mut self, time: Timestamp) {
        if let Some(distance) = self
            .last_keyframe
            .and_then(|last_keyframe| time.span_since(last_keyframe))
        {
            self.see_distance(distance);
        }
        self.last_keyframe = Some(time);
    }

    /// Counts a jump that landed on a keyframe at `keyframe` for a frame at `target`:
    /// there is no keyframe in between.
    fn see_jump(&mut self, keyframe: Timestamp, target: Timestamp) {
        if let Some(distance) = target.span_since(keyframe) {
            self.see_distance(distance);
        }
    }

    fn see_distance(&mut self, distance: TimeSpan) {
        self.longest_seen = self.longest_seen.max(Some(distance));
    }

    /// The reading goes on from elsewhere: the next keyframe does not follow the last.
    fn forget_last_keyframe(&mut self) {
        self.last_keyframe = None;
    }
}

/// How much before the time asked for a jump aims, in turn, until it lands before it.
/// The second is more than frames are out of order in a file, 16 of them at most; the
/// others are for formats that do not jump to keyframes (MPEG-TS), up to a very long
/// distance between two.
const JUMP_MARGINS: [TimeSpan; 5] = [
    TimeSpan::ZERO,
    TimeSpan::from_milliseconds(600),
    TimeSpan::from_milliseconds(3_000),
    TimeSpan::from_milliseconds(12_000),
    TimeSpan::from_milliseconds(60_000),
];

/// A frame decoded from the file, converted to an upright [`VideoFrame`] only
/// when it is shown.
struct DecodedFrame {
    source_time: Timestamp,
    raw_picture: ffmpeg::frame::Video,
    converted_picture: Option<Arc<VideoFrame>>,
}

/// The keyframe given last by `quick_frame_near`.
struct QuickPicture {
    /// The presentation time of its packet: which keyframe it is.
    packet_time: Option<i64>,
    picture: Arc<VideoFrame>,
}

/// Reads the pictures of one file with FFmpeg.
pub(crate) struct FfmpegVideoFrameSource {
    file_path: PathBuf,
    input: ffmpeg::format::context::Input,
    stream_index: usize,
    stream_time_base: Rational,
    stream_start_in_stream_units: i64,
    purpose: ReadingPurpose,
    keyframe_spacing: KeyframeSpacing,
    /// The stream's nominal frame rate, whose grid rounded frame times go back to.
    nominal_frame_rate: Option<FrameRate>,
    /// How far from its exact time a stored frame time may be, from rounding.
    frame_time_rounding: TimeSpan,
    /// How the decoded pictures must be turned to be upright.
    orientation: PictureOrientation,
    decoder: ffmpeg::decoder::Video,
    picture_converter: PictureConverter,
    is_still_image: bool,
    end_of_file_reached: bool,
    /// The frame on screen at the last requested time.
    current_frame: Option<DecodedFrame>,
    /// The frame after `current_frame`, already decoded.
    upcoming_frame: Option<DecodedFrame>,
    quick_picture: Option<QuickPicture>,
    /// The file was left just after the keyframe of a quick picture, with an empty
    /// decoder: any frame needs a jump first.
    must_jump: bool,
}

impl FfmpegVideoFrameSource {
    /// Opens the pictures of `file_path`, to read them for `purpose`. They are turned
    /// upright, unless `described_size` is their size lying on their side (see
    /// [`open_video_source_as_described`](crate::MediaBackend::open_video_source_as_described)).
    pub(crate) fn open(
        file_path: &Path,
        purpose: ReadingPurpose,
        described_size: Option<PictureSize>,
    ) -> Result<Self, MediaError> {
        let (input, stream) = open_stream(file_path, StreamKind::Pictures)?;
        let is_still_image = is_still_image_format(&input);
        let PictureDecoder {
            stream_index,
            stream_time_base,
            stream_start_in_stream_units,
            nominal_frame_rate,
            stored_size,
            orientation,
            decoder,
        } = open_picture_decoder(stream, file_path, purpose.decoder_threading())?;
        let orientation = if described_size == Some(stored_size) {
            PictureOrientation::UPRIGHT
        } else {
            orientation
        };

        Ok(Self {
            file_path: file_path.to_path_buf(),
            input,
            stream_index,
            stream_time_base,
            stream_start_in_stream_units,
            purpose,
            keyframe_spacing: KeyframeSpacing::default(),
            nominal_frame_rate,
            frame_time_rounding: frame_time_rounding(stream_time_base),
            orientation,
            decoder,
            picture_converter: purpose.picture_converter(),
            is_still_image,
            end_of_file_reached: false,
            current_frame: None,
            upcoming_frame: None,
            quick_picture: None,
            must_jump: false,
        })
    }

    /// Whether the frame already on screen is still the right one for `source_time`.
    fn current_frame_covers(&self, source_time: Timestamp) -> bool {
        let Some(current_frame) = &self.current_frame else {
            return false;
        };
        if self.is_still_image {
            return true;
        }
        let starts_in_time = current_frame.source_time <= source_time;
        let next_frame_not_started = match &self.upcoming_frame {
            Some(upcoming_frame) => source_time < upcoming_frame.source_time,
            None => self.end_of_file_reached,
        };
        starts_in_time && next_frame_not_started
    }

    /// The distance ahead beyond which jumping is quicker than decoding forward.
    fn maximum_forward_decoding_distance(&self) -> TimeSpan {
        match self.purpose {
            // An export reads in order: it only jumps where it always has.
            ReadingPurpose::WholePictures => MAXIMUM_FORWARD_DECODING_DISTANCE,
            ReadingPurpose::Proxy => MAXIMUM_FORWARD_DECODING_DISTANCE_IN_A_PROXY,
            // Past the longest distance seen between keyframes, there is one on the way.
            ReadingPurpose::Preview { .. } => self.keyframe_spacing.longest_seen.map_or(
                MAXIMUM_FORWARD_DECODING_DISTANCE,
                |spacing| {
                    spacing.clamp(
                        SHORTEST_JUMP_AHEAD_IN_AN_ORIGINAL,
                        MAXIMUM_FORWARD_DECODING_DISTANCE,
                    )
                },
            ),
        }
    }

    /// Whether reaching `source_time` requires jumping instead of decoding forward.
    fn needs_seek_to(&self, source_time: Timestamp) -> bool {
        if self.is_still_image {
            return false;
        }
        let Some(current_frame) = &self.current_frame else {
            return self.must_jump || source_time > Timestamp::ZERO;
        };
        let is_backwards = source_time < current_frame.source_time;
        let is_far_ahead = source_time
            .span_since(current_frame.source_time)
            .is_some_and(|distance| distance > self.maximum_forward_decoding_distance());
        is_backwards || is_far_ahead
    }

    /// Jumps to the keyframe at or before the moment `margin` before `source_time`, which
    /// may be before the start of the file.
    fn seek_to_keyframe_before(
        &mut self,
        source_time: Timestamp,
        margin: TimeSpan,
    ) -> Result<(), MediaError> {
        // Container timestamps include the stream's start offset.
        let stream_start =
            timestamp_from_stream_units(self.stream_start_in_stream_units, self.stream_time_base);
        let target_in_file = stream_start + TimeSpan::from_ticks(source_time.ticks());
        let target_in_microseconds = microseconds_from_timestamp(target_in_file)
            - microseconds_from_timestamp(Timestamp::ZERO + margin);
        self.input
            .seek(target_in_microseconds, ..target_in_microseconds)
            .map_err(|error| decoding_failure(&self.file_path, "jumping to a keyframe", error))?;
        self.decoder.flush();
        self.end_of_file_reached = false;
        self.current_frame = None;
        self.upcoming_frame = None;
        self.must_jump = false;
        self.keyframe_spacing.forget_last_keyframe();
        Ok(())
    }

    /// Jumps, then decodes forward to the frame on screen at `source_time`.
    ///
    /// FFmpeg rounds the time of a jump to the stream's unit: asked for a moment just
    /// before a keyframe, it lands on that keyframe, after the frame asked for. The jump
    /// is then made again, earlier.
    fn jump_to(&mut self, source_time: Timestamp) -> Result<(), MediaError> {
        for margin in JUMP_MARGINS {
            self.seek_to_keyframe_before(source_time, margin)?;
            self.decode_forward_to(source_time)?;
            let has_landed_in_time = self
                .current_frame
                .as_ref()
                .is_some_and(|frame| frame.source_time <= source_time);
            let was_from_the_start = source_time.checked_sub(margin).is_none();
            if has_landed_in_time || was_from_the_start {
                break;
            }
        }
        if let Some(keyframe) = self.keyframe_spacing.last_keyframe {
            self.keyframe_spacing.see_jump(keyframe, source_time);
        }
        Ok(())
    }

    /// Decodes the next frame of the file, or returns `None` at the end.
    fn decode_next_frame(&mut self) -> Result<Option<DecodedFrame>, MediaError> {
        loop {
            if let Some(decoded_frame) = self.frame_ready() {
                return Ok(Some(decoded_frame));
            }
            if self.end_of_file_reached {
                return Ok(None);
            }
            self.feed_decoder_with_next_packet()?;
        }
    }

    /// The frame the decoder has ready, if any.
    fn frame_ready(&mut self) -> Option<DecodedFrame> {
        let mut raw_picture = ffmpeg::frame::Video::empty();
        self.decoder.receive_frame(&mut raw_picture).ok()?;
        let presentation_time = raw_picture
            .timestamp()
            .unwrap_or(self.stream_start_in_stream_units);
        let stored_time = timestamp_from_stream_units(
            presentation_time - self.stream_start_in_stream_units,
            self.stream_time_base,
        );
        let source_time = frame_time_on_grid(
            stored_time,
            self.nominal_frame_rate,
            self.frame_time_rounding,
        );
        Some(DecodedFrame {
            source_time,
            raw_picture,
            converted_picture: None,
        })
    }

    /// The next packet of the picture stream, or `None` at the end of the file.
    fn next_picture_packet(&mut self) -> Option<ffmpeg::Packet> {
        self.input
            .packets()
            .find(|(stream, _)| stream.index() == self.stream_index)
            .map(|(_, packet)| packet)
    }

    /// Reads the next packet of the picture stream and gives it to the decoder.
    fn feed_decoder_with_next_packet(&mut self) -> Result<(), MediaError> {
        if let Some(packet) = self.next_picture_packet() {
            if packet.is_key()
                && let Some(presentation_time) = packet.pts()
            {
                self.keyframe_spacing
                    .see_keyframe(timestamp_from_stream_units(
                        presentation_time - self.stream_start_in_stream_units,
                        self.stream_time_base,
                    ));
            }
            return self.decoder.send_packet(&packet).map_err(|error| {
                decoding_failure(&self.file_path, "decoding a video packet", error)
            });
        }
        self.end_of_file_reached = true;
        self.decoder.send_eof().map_err(|error| {
            decoding_failure(&self.file_path, "finishing the video decoding", error)
        })
    }

    /// Decodes forward until `current_frame` is the frame on screen at `source_time`.
    fn decode_forward_to(&mut self, source_time: Timestamp) -> Result<(), MediaError> {
        loop {
            if let Some(upcoming_frame) = self.upcoming_frame.take() {
                if upcoming_frame.source_time > source_time && self.current_frame.is_some() {
                    self.upcoming_frame = Some(upcoming_frame);
                    return Ok(());
                }
                self.current_frame = Some(upcoming_frame);
            }
            match self.decode_next_frame()? {
                Some(decoded_frame) => self.upcoming_frame = Some(decoded_frame),
                None => return Ok(()),
            }
        }
    }

    /// The keyframe at or before `source_time`, decoded alone. `None` when that takes
    /// more than its own packet, or when the first one of the file comes later.
    ///
    /// The packet is followed at once by the end-of-file signal: the decoder then gives
    /// its picture without waiting for the frames after it, as it does otherwise to
    /// work on several at once and to put them in order.
    fn keyframe_decoded_alone_near(
        &mut self,
        source_time: Timestamp,
    ) -> Result<Option<Arc<VideoFrame>>, MediaError> {
        self.seek_to_keyframe_before(source_time, TimeSpan::ZERO)?;
        self.must_jump = true;
        let Some(packet) = self.next_picture_packet().filter(ffmpeg::Packet::is_key) else {
            return Ok(None);
        };
        let packet_time = packet.pts();
        if let Some(quick_picture) = &self.quick_picture
            && packet_time.is_some()
            && quick_picture.packet_time == packet_time
        {
            return Ok(Some(Arc::clone(&quick_picture.picture)));
        }
        // A packet the decoder refuses is not an error here: the exact frame is read
        // instead, and says what is wrong if it cannot be either.
        let is_decoding =
            self.decoder.send_packet(&packet).is_ok() && self.decoder.send_eof().is_ok();
        let decoded_frame = is_decoding.then(|| self.frame_ready()).flatten();
        self.decoder.flush();
        let Some(decoded_frame) = decoded_frame.filter(|frame| frame.source_time <= source_time)
        else {
            return Ok(None);
        };
        self.current_frame = Some(decoded_frame);
        let converted = self.current_frame_converted(source_time);
        self.current_frame = None;
        let picture = converted?;
        self.quick_picture = Some(QuickPicture {
            packet_time,
            picture: Arc::clone(&picture),
        });
        Ok(Some(picture))
    }

    /// Whether the frame at `source_time` is only a few frames further than the current
    /// one: decoding on is then as quick as a keyframe, and exact.
    fn is_a_few_frames_ahead(&self, source_time: Timestamp) -> bool {
        self.current_frame
            .as_ref()
            .and_then(|current_frame| source_time.span_since(current_frame.source_time))
            .is_some_and(|distance| distance <= LONGEST_STEP_AHEAD)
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
                &format!("reading the frame at {source_time}"),
                "the file has no frame there",
            )
        })?;
        if let Some(converted_picture) = &current_frame.converted_picture {
            return Ok(Arc::clone(converted_picture));
        }
        let stored_picture = self
            .picture_converter
            .convert(&current_frame.raw_picture, &file_path)?;
        let converted_picture = Arc::new(turned_upright(stored_picture, self.orientation));
        current_frame.converted_picture = Some(Arc::clone(&converted_picture));
        Ok(converted_picture)
    }
}

impl VideoFrameSource for FfmpegVideoFrameSource {
    fn frame_at(&mut self, source_time: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
        if !self.current_frame_covers(source_time) {
            if self.needs_seek_to(source_time) {
                self.jump_to(source_time)?;
            } else {
                self.decode_forward_to(source_time)?;
            }
        }
        self.current_frame_converted(source_time)
    }

    fn quick_frame_near(&mut self, source_time: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
        let is_exact_as_quick = self.is_still_image
            || self.purpose == ReadingPurpose::Proxy
            || self.current_frame_covers(source_time)
            || self.is_a_few_frames_ahead(source_time);
        if !is_exact_as_quick
            && let Some(keyframe) = self.keyframe_decoded_alone_near(source_time)?
        {
            return Ok(keyframe);
        }
        self.frame_at(source_time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyframe_spacing_is_the_longest_distance_seen() {
        let at = Timestamp::from_milliseconds;
        let mut spacing = KeyframeSpacing::default();
        assert_eq!(spacing.longest_seen, None);
        spacing.see_keyframe(at(0));
        assert_eq!(spacing.longest_seen, None);
        for time in [1_000, 1_400, 2_600] {
            spacing.see_keyframe(at(time));
        }
        assert_eq!(
            spacing.longest_seen,
            Some(TimeSpan::from_milliseconds(1_200))
        );
        // A jump: what is between its landing and the frames before is not known.
        spacing.forget_last_keyframe();
        spacing.see_keyframe(at(30_000));
        spacing.see_jump(at(30_000), at(31_500));
        assert_eq!(
            spacing.longest_seen,
            Some(TimeSpan::from_milliseconds(1_500))
        );
        // A keyframe a little after the frame asked for says nothing.
        spacing.see_jump(at(40_000), at(39_990));
        assert_eq!(
            spacing.longest_seen,
            Some(TimeSpan::from_milliseconds(1_500))
        );
    }
}
