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
//! it knows the current frame is still the one on screen. In a preview that steps
//! back, it also keeps the frames passed (`passed_frames.rs`), until the reading goes on
//! past where it was: the next steps back need no jump.
//!
//! Under a finger or a mouse that slides fast, the exact frame does not show: a
//! *quick picture* is the keyframe itself, one picture decoded instead of a whole
//! group of them (`quick_frame_near`).
//!
//! Files store frame times rounded to their time unit: a decoded frame's time
//! is put back on the nominal frame grid when it is that close to it
//! (`frame_time_on_grid`), so that asking for a frame's exact time gives it.

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ffmpeg_next as ffmpeg;
use ffmpeg_next::Rational;
use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};

use super::known_files::{StreamKind, open_stream};
use super::passed_frames::PassedFrames;
use super::picture_conversion::PictureConverter;
use super::time_conversion::{
    FrameTimes, frame_time_on_grid, frame_time_rounding, microseconds_from_timestamp,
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

/// The longest move back that counts as stepping back: the next one probably goes back
/// too, and the frames passed are worth keeping.
const LONGEST_STEP_BACK: TimeSpan = TimeSpan::from_milliseconds(2_000);

/// The moment left by stepping back from `previous_time` to `source_time`; `None` when
/// that is not stepping back.
fn moment_stepped_back_from(
    previous_time: Option<Timestamp>,
    source_time: Timestamp,
) -> Option<Timestamp> {
    previous_time.filter(|previous_time| {
        previous_time
            .span_since(source_time)
            .is_some_and(|distance| distance > TimeSpan::ZERO && distance <= LONGEST_STEP_BACK)
    })
}

/// What a file's pictures are read for. The frame given for a time is the same for all
/// of them; how it is reached, and its size, are not (decision record 0078).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadingPurpose {
    /// Exports and the pictures shown to Claude: mostly in order.
    WholePictures,
    /// An analysis in the background: read as for an export, on `most_threads` threads at
    /// most, which leaves room for the preview (decision record 0079).
    Analysis { most_threads: NonZeroUsize },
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
            Self::Analysis { most_threads } => DecoderThreading::FramesOnAtMost(most_threads),
            Self::Proxy => DecoderThreading::Slices,
        }
    }

    /// Whether someone may step back, frame by frame, unless
    /// [`expect_no_step_back`](VideoFrameSource::expect_no_step_back) says otherwise.
    fn may_step_back(self) -> bool {
        match self {
            Self::WholePictures | Self::Analysis { .. } => false,
            Self::Preview { .. } | Self::Proxy => true,
        }
    }

    fn picture_converter(self) -> PictureConverter {
        match self {
            Self::Preview {
                sufficient_longer_side,
            } => PictureConverter::for_pictures_shown_at(sufficient_longer_side),
            Self::WholePictures | Self::Analysis { .. } | Self::Proxy => {
                PictureConverter::default()
            }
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

/// How much before the time asked for a jump aims, in turn, once it has landed after it.
/// The first is [`LONGEST_REORDERING_IN_MICROSECONDS`]; the others are for formats that
/// do not jump to keyframes (MPEG-TS), up to a very long distance between two.
const LATE_JUMP_MARGINS_IN_MICROSECONDS: [i64; 4] = [
    LONGEST_REORDERING_IN_MICROSECONDS,
    3_000_000,
    12_000_000,
    60_000_000,
];

/// More than a frame is decoded before it is shown, when frames are out of order in a
/// file: by 16 frames at most. The first frame of a stream is decoded that much before
/// the time the stream starts at.
const LONGEST_REORDERING_IN_MICROSECONDS: i64 = 600_000;

/// A frame decoded from the file, converted to an upright [`VideoFrame`] only
/// when it is shown.
pub(super) struct DecodedFrame {
    pub(super) source_time: Timestamp,
    pub(super) raw_picture: ffmpeg::frame::Video,
    pub(super) converted_picture: Option<Arc<VideoFrame>>,
}

impl DecodedFrame {
    /// The picture, converted and turned upright the first time.
    fn converted_with(
        &mut self,
        converter: &mut PictureConverter,
        orientation: PictureOrientation,
        file_path: &Path,
    ) -> Result<Arc<VideoFrame>, MediaError> {
        if let Some(converted_picture) = &self.converted_picture {
            return Ok(Arc::clone(converted_picture));
        }
        let stored_picture = converter.convert(&self.raw_picture, file_path)?;
        let converted_picture = Arc::new(turned_upright(stored_picture, orientation));
        self.converted_picture = Some(Arc::clone(&converted_picture));
        Ok(converted_picture)
    }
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
    frame_times: FrameTimes,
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
    /// The frames before `current_frame`, kept only since a step back.
    passed_frames: PassedFrames,
    may_step_back: bool,
    /// Since a step back, the moment up to which the frames passed are kept: a little
    /// after the frame it left. Going on further is playing, which needs none.
    keeps_passed_frames_until: Option<Timestamp>,
    /// The moment of the last frame asked for, to tell a step back from a jump.
    last_asked_time: Option<Timestamp>,
    /// The frame the decoder has reached: the one on screen at the last requested time,
    /// or a later one when that time was a step back.
    current_frame: Option<DecodedFrame>,
    /// The frame after `current_frame`, already decoded.
    upcoming_frame: Option<DecodedFrame>,
    quick_picture: Option<QuickPicture>,
    /// The time of the file's first frame, known once it has been read from its start.
    /// In an AVI file whose frames are out of order, it comes after zero.
    first_frame_time: Option<Timestamp>,
    /// Nothing has been decoded yet: the next frame is the file's first.
    is_at_first_frame: bool,
    /// Where the file is left does not matter, the decoder is empty: any frame needs a
    /// jump first. After a quick picture, or a jump that failed.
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
            frame_times: FrameTimes::new(
                stream_start_in_stream_units,
                stream_time_base,
                nominal_frame_rate,
            ),
            purpose,
            keyframe_spacing: KeyframeSpacing::default(),
            nominal_frame_rate,
            frame_time_rounding: frame_time_rounding(stream_time_base),
            orientation,
            decoder,
            picture_converter: purpose.picture_converter(),
            is_still_image,
            end_of_file_reached: false,
            passed_frames: PassedFrames::default(),
            may_step_back: purpose.may_step_back(),
            keeps_passed_frames_until: None,
            last_asked_time: None,
            current_frame: None,
            upcoming_frame: None,
            quick_picture: None,
            first_frame_time: None,
            is_at_first_frame: true,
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
        let starts_in_time = self.is_on_screen_from(current_frame.source_time, source_time);
        let next_frame_not_started = match &self.upcoming_frame {
            Some(upcoming_frame) => source_time < upcoming_frame.source_time,
            None => self.end_of_file_reached,
        };
        starts_in_time && next_frame_not_started
    }

    /// Whether a frame that starts at `frame_time` has started at `source_time`. The
    /// file's first frame has from the beginning: there is none to show before it.
    fn is_on_screen_from(&self, frame_time: Timestamp, source_time: Timestamp) -> bool {
        frame_time <= source_time || self.first_frame_time == Some(frame_time)
    }

    /// The distance ahead beyond which jumping is quicker than decoding forward.
    fn maximum_forward_decoding_distance(&self) -> TimeSpan {
        match self.purpose {
            // An export or an analysis reads in order: it only jumps where it always has.
            ReadingPurpose::WholePictures | ReadingPurpose::Analysis { .. } => {
                MAXIMUM_FORWARD_DECODING_DISTANCE
            }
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

    /// `source_time` as the file counts it, in microseconds: its times include the
    /// stream's start offset.
    fn microseconds_in_file(&self, source_time: Timestamp) -> i64 {
        let stream_start =
            timestamp_from_stream_units(self.stream_start_in_stream_units, self.stream_time_base);
        microseconds_from_timestamp(stream_start + TimeSpan::from_ticks(source_time.ticks()))
    }

    /// Jumps to the keyframe at or before `target`, in microseconds as the file counts
    /// them, maybe before its start. What was read is forgotten, even when the jump
    /// fails: FFmpeg then no longer goes on from where it was.
    fn seek_to_keyframe_before(&mut self, target: i64) -> Result<(), ffmpeg::Error> {
        self.end_of_file_reached = false;
        self.passed_frames.clear();
        self.current_frame = None;
        self.upcoming_frame = None;
        self.keyframe_spacing.forget_last_keyframe();
        self.frame_times.forget_previous();
        self.is_at_first_frame = false;
        self.must_jump = true;
        self.input.seek(target, ..target)?;
        self.decoder.flush();
        self.must_jump = false;
        Ok(())
    }

    /// Jumps to the keyframe at or before `source_time`, as FFmpeg finds it.
    fn seek_to(&mut self, source_time: Timestamp) -> Result<(), MediaError> {
        self.seek_to_keyframe_before(self.microseconds_in_file(source_time))
            .map_err(|error| decoding_failure(&self.file_path, "jumping to a keyframe", error))
    }

    /// Jumps, then decodes forward to the frame on screen at `source_time`.
    ///
    /// FFmpeg looks for keyframes by the time they are decoded at, a frame or two before
    /// they are shown when frames are out of order, and rounds the time asked for to the
    /// stream's unit. Asked for a moment just before a keyframe, it lands on that
    /// keyframe, after the frame wanted: the jump is then made again, earlier.
    fn jump_to(&mut self, source_time: Timestamp) -> Result<(), MediaError> {
        self.seek_to(source_time)?;
        self.decode_forward_to(source_time)?;
        let earliest =
            self.microseconds_in_file(Timestamp::ZERO) - LONGEST_REORDERING_IN_MICROSECONDS;
        for margin in LATE_JUMP_MARGINS_IN_MICROSECONDS {
            if self.has_landed_in_time(source_time) {
                break;
            }
            let earlier = self.microseconds_in_file(source_time) - margin;
            let is_accepted = self.seek_to_keyframe_before(earlier.max(earliest)).is_ok();
            if !is_accepted {
                self.seek_to_start_or(source_time)?;
            }
            self.decode_forward_to(source_time)?;
            if !is_accepted || earlier <= earliest {
                break;
            }
        }
        if let Some(keyframe) = self.keyframe_spacing.last_keyframe {
            self.keyframe_spacing.see_jump(keyframe, source_time);
        }
        Ok(())
    }

    /// Jumps where the file starts, once it has refused an earlier moment: AVI files
    /// have none before their first keyframe. One that refuses this too has no keyframe
    /// listed there: the first jump, made again, lands as near as can be.
    fn seek_to_start_or(&mut self, source_time: Timestamp) -> Result<(), MediaError> {
        self.seek_to_keyframe_before(self.microseconds_in_file(Timestamp::ZERO))
            .or_else(|_| self.seek_to(source_time))
    }

    /// Whether the frame a jump led to is the one on screen at `source_time`, not a
    /// later one.
    fn has_landed_in_time(&self, source_time: Timestamp) -> bool {
        self.current_frame
            .as_ref()
            .is_some_and(|frame| self.is_on_screen_from(frame.source_time, source_time))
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
        let stored_time = timestamp_from_stream_units(
            self.frame_times.time_of_next(raw_picture.timestamp()),
            self.stream_time_base,
        );
        let source_time = frame_time_on_grid(
            stored_time,
            self.nominal_frame_rate,
            self.frame_time_rounding,
        );
        if std::mem::take(&mut self.is_at_first_frame) {
            self.first_frame_time = Some(source_time);
        }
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

    /// Leaves `passed_frame` behind for `next_frame`: kept since a step back, as long as
    /// the reading has not gone past where it was then.
    fn pass(&mut self, passed_frame: DecodedFrame, next_frame: &DecodedFrame) {
        let Some(until) = self.keeps_passed_frames_until else {
            return;
        };
        if next_frame.source_time <= until {
            self.passed_frames.keep(passed_frame, next_frame);
        } else {
            self.keeps_passed_frames_until = None;
            self.passed_frames.clear();
        }
    }

    /// Decodes forward until `current_frame` is the frame on screen at `source_time`.
    fn decode_forward_to(&mut self, source_time: Timestamp) -> Result<(), MediaError> {
        loop {
            if let Some(upcoming_frame) = self.upcoming_frame.take() {
                if upcoming_frame.source_time > source_time && self.current_frame.is_some() {
                    self.upcoming_frame = Some(upcoming_frame);
                    return Ok(());
                }
                if let Some(passed_frame) = self.current_frame.take() {
                    self.pass(passed_frame, &upcoming_frame);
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
        self.seek_to(source_time)?;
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
        let Some(mut decoded_frame) =
            decoded_frame.filter(|frame| frame.source_time <= source_time)
        else {
            return Ok(None);
        };
        let picture = decoded_frame.converted_with(
            &mut self.picture_converter,
            self.orientation,
            &self.file_path,
        )?;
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
        let current_frame = self.current_frame.as_mut().ok_or_else(|| {
            decoding_failure(
                &self.file_path,
                &format!("reading the frame at {source_time}"),
                "the file has no frame there",
            )
        })?;
        current_frame.converted_with(
            &mut self.picture_converter,
            self.orientation,
            &self.file_path,
        )
    }

    /// The frame on screen at `source_time` when it is one of those just passed. The
    /// decoder stays where it is, ready to go on from the current frame.
    fn passed_frame_converted(
        &mut self,
        source_time: Timestamp,
    ) -> Option<Result<Arc<VideoFrame>, MediaError>> {
        let is_before_current_frame = self
            .current_frame
            .as_ref()
            .is_some_and(|current_frame| source_time < current_frame.source_time);
        if !is_before_current_frame {
            return None;
        }
        let passed_frame = self.passed_frames.frame_on_screen_at(source_time)?;
        Some(passed_frame.converted_with(
            &mut self.picture_converter,
            self.orientation,
            &self.file_path,
        ))
    }
}

impl VideoFrameSource for FfmpegVideoFrameSource {
    fn frame_at(&mut self, source_time: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
        let previous_time = self.last_asked_time.replace(source_time);
        if let Some(passed_frame) = self.passed_frame_converted(source_time) {
            return passed_frame;
        }
        if !self.current_frame_covers(source_time) {
            if self.needs_seek_to(source_time) {
                self.keeps_passed_frames_until =
                    moment_stepped_back_from(previous_time, source_time)
                        .filter(|_| self.may_step_back)
                        .map(|moment_left| moment_left + LONGEST_STEP_AHEAD);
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
            && !self.passed_frames.has_frame_on_screen_at(source_time)
            && let Some(keyframe) = self.keyframe_decoded_alone_near(source_time)?
        {
            self.last_asked_time = Some(source_time);
            return Ok(keyframe);
        }
        self.frame_at(source_time)
    }

    fn expect_no_step_back(&mut self) {
        self.may_step_back = false;
        self.keeps_passed_frames_until = None;
        self.passed_frames.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_patterns::{BeepPattern, TestVideoDescription, write_test_video};

    #[test]
    fn passed_frames_are_kept_only_while_a_preview_steps_back() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("video.mp4");
        let duration = TimeSpan::from_whole_seconds(6);
        write_test_video(
            &crate::FfmpegBackend::new().unwrap(),
            &TestVideoDescription {
                output_path: path.clone(),
                width_in_pixels: 320,
                height_in_pixels: 240,
                frame_rate: FrameRate::FPS_30,
                duration,
                audio_sample_rate_in_hertz: 48_000,
                sound: BeepPattern::every_second(
                    1_000.0,
                    0.5,
                    duration,
                    TimeSpan::from_milliseconds(100),
                ),
            },
        )
        .unwrap();
        let open =
            |purpose: ReadingPurpose| FfmpegVideoFrameSource::open(&path, purpose, None).unwrap();
        let kept_by = |mut source: FfmpegVideoFrameSource, frames: &[u64]| {
            for &frame in frames {
                let moment = FrameRate::FPS_30.timestamp_of_frame(frame);
                source.frame_at(moment).unwrap();
            }
            source.passed_frames.len()
        };
        let kept_after = |purpose: ReadingPurpose, frames: &[u64]| kept_by(open(purpose), frames);
        let preview = ReadingPurpose::Preview {
            sufficient_longer_side: 1920,
        };
        // In order, then a jump forwards.
        assert_eq!(kept_after(preview, &[0, 1, 2, 3, 40, 170]), 0);
        // One step back, then others: those since the keyframe before are ready.
        assert!(kept_after(preview, &[40, 39]) > 0);
        assert!(kept_after(preview, &[40, 39, 38, 37]) > 0);
        // A jump gives them back, whatever its direction.
        assert_eq!(kept_after(preview, &[40, 39, 170]), 0);
        assert_eq!(kept_after(preview, &[170, 169, 20]), 0);
        // An export never keeps any.
        assert_eq!(kept_after(ReadingPurpose::WholePictures, &[40, 39, 38]), 0);

        // Back and forth around the frame left, then playing on from there: nobody
        // steps back any more.
        assert!(kept_after(preview, &[40, 39, 40, 41]) > 0);
        let playing_on: Vec<u64> = [40, 39].into_iter().chain(40..=60).collect();
        assert_eq!(kept_after(preview, &playing_on), 0);

        // Thumbnails made from right to left are no steps back.
        for purpose in [preview, ReadingPurpose::Proxy] {
            let mut source = open(purpose);
            source.expect_no_step_back();
            assert_eq!(kept_by(source, &[100, 70, 40, 39, 38, 37]), 0);
        }
    }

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
