//! Exports that copy the parts of videos nothing changes (decision record 0160): each frame
//! and the sound must be those of the export that encodes everything.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use kadr_core::clip::PlaybackSpeed;
use kadr_core::commands::{
    AddClip, AddEffect, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition,
};
use kadr_core::effect::{
    BlurOffStretch, ColorAdjustment, EffectKind, PixelRegion, RegionSample, RegionSampleOrigin,
    TrackedBlur, TrackingConfidence,
};
use kadr_core::history::EditSession;
use kadr_core::ids::{ClipId, TrackId};
use kadr_core::media_asset::PictureSize;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_engine::{
    CopySurvey, ExportCancellation, ExportReport, ExportRequest, NotCopiedReason,
    RendererPreference, export_project, survey_copyable_parts,
};
use kadr_media::compressed_video::{
    CompressedPicture, CompressedVideoSource, CompressedVideoStream, CopyObstacle, JoinedVideo,
    JoiningExportSink,
};
use kadr_media::test_patterns::{
    BeepPattern, find_beep_starts, frame_index_barcode_yuv, read_frame_index_barcode,
};
use kadr_media::{
    AudioBuffer, AudioSegmentRequest, EncodingSpeed, ExportCapabilities, ExportSink,
    ExportSinkSettings, MediaBackend, MediaError, VideoCodec, VideoEncoderPreference, VideoFrame,
    VideoFrameSource, VideoQuality,
};

mod support;
use support::{TestMediaBackend, keep_export_for_inspection, test_media_backend};

const SIZE: PictureSize = PictureSize {
    width_in_pixels: 320,
    height_in_pixels: 192,
};
const FRAME_RATE: FrameRate = FrameRate::FPS_30;
const SAMPLE_RATE: u32 = 48_000;
/// The frames of a test video: 8 s.
const VIDEO_FRAME_COUNT: u32 = 240;

fn frame_time(frame: u64) -> Timestamp {
    FRAME_RATE.timestamp_of_frame(frame)
}

/// A video whose frames show their numbers, from `first_number`, with a beep every second.
fn write_video(path: &Path, size: PictureSize, codec: VideoCodec, first_number: u32) {
    let backend = test_media_backend();
    let mut sink = backend
        .create_export_sink(&ExportSinkSettings {
            output_path: path.to_path_buf(),
            width_in_pixels: size.width_in_pixels,
            height_in_pixels: size.height_in_pixels,
            frame_rate: FRAME_RATE,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            video_codec: codec,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
        })
        .unwrap();
    for number in first_number..first_number + VIDEO_FRAME_COUNT {
        let picture = frame_index_barcode_yuv(size.width_in_pixels, size.height_in_pixels, number);
        sink.write_video_frame(&picture).unwrap();
    }
    let duration = TimeSpan::from_whole_seconds(8);
    let beeps = BeepPattern::every_second(1_000.0, 0.5, duration, TimeSpan::from_milliseconds(100));
    sink.write_audio(&beeps.render(SAMPLE_RATE, duration))
        .unwrap();
    sink.finish().unwrap();
}

/// A project being edited, with one video track.
struct Editing {
    session: EditSession,
    video_track: TrackId,
    next_frame: u64,
}

impl Editing {
    fn on_canvas(canvas_size: PictureSize) -> Self {
        let settings = ProjectSettings {
            canvas_size,
            frame_rate: FRAME_RATE,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            ..ProjectSettings::landscape_1080p()
        };
        let mut session = EditSession::new(Project::new(settings)).unwrap();
        let video_track = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        Self {
            session,
            video_track,
            next_frame: 0,
        }
    }

    /// Adds the frames `frames` of `video` after the last clip.
    fn add(&mut self, video: &Path, frames: Range<u64>) -> ClipId {
        let description = test_media_backend().probe(video).unwrap();
        let media = self
            .session
            .execute(ImportMedia::new(description))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let clip = self
            .session
            .execute(AddClip::media(
                self.video_track,
                media,
                frame_time(frames.start),
                frame_time(frames.end),
                frame_time(self.next_frame),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        self.next_frame += frames.end - frames.start;
        clip
    }

    fn add_effect(&mut self, clip: ClipId, effect: EffectKind) {
        self.session.execute(AddEffect::new(clip, effect)).unwrap();
    }

    fn add_title(&mut self, frames: Range<u64>) {
        let track = self
            .session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        self.session
            .execute(AddClip::text(
                track,
                "Hi",
                TimeSpan::from_ticks(frame_time(frames.end - frames.start).ticks()),
                frame_time(frames.start),
            ))
            .unwrap();
    }

    fn project(&self) -> &Project {
        self.session.project()
    }

    fn frame_count(&self) -> u64 {
        FRAME_RATE.frame_count_covering(self.project().timeline().duration())
    }
}

fn export(
    project: &Project,
    backend: &dyn MediaBackend,
    output_path: &Path,
    codec: VideoCodec,
    copies_unchanged_parts: bool,
) -> ExportReport {
    let mut last_progress = 0;
    let report = export_project(
        project,
        backend,
        &ExportRequest {
            output_path: output_path.to_path_buf(),
            video_codec: codec,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
            renderer_preference: RendererPreference::CpuOnly,
            copies_unchanged_parts,
        },
        &mut |progress| last_progress = progress.encoded_frame_count,
        &ExportCancellation::new(),
    )
    .unwrap();
    assert_eq!(last_progress, report.frame_count);
    report
}

fn numbers_shown_by(path: &Path, frame_count: u64) -> Vec<u32> {
    let mut source = test_media_backend().open_video_source(path).unwrap();
    (0..frame_count)
        .map(|frame| read_frame_index_barcode(&source.frame_at(frame_time(frame)).unwrap()))
        .collect()
}

fn beeps_heard_in(path: &Path, duration: TimeSpan) -> Vec<Timestamp> {
    let sound = test_media_backend()
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: path.to_path_buf(),
            source_start: Timestamp::ZERO,
            source_end: Timestamp::ZERO + duration,
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: SAMPLE_RATE,
            output_samples_per_channel: usize::try_from(
                duration.ticks() / (kadr_core::time::TICKS_PER_SECOND / u64::from(SAMPLE_RATE)),
            )
            .unwrap(),
        })
        .unwrap();
    find_beep_starts(&sound, 1_000.0)
}

/// Exports `project` with and without copies, checks that the two files show the same
/// frames and play the same sound, and gives how many frames were copied.
fn copied_frames_of_the_same_export(
    editing: &Editing,
    folder: &Path,
    codec: VideoCodec,
    name: &str,
) -> u64 {
    let backend = test_media_backend();
    let (encoded, copied) = (folder.join("encoded.mp4"), folder.join("copied.mp4"));
    let encoded_report = export(editing.project(), &backend, &encoded, codec, false);
    let copied_report = export(editing.project(), &backend, &copied, codec, true);
    keep_export_for_inspection(&copied, name);
    assert_eq!(encoded_report.copied_frame_count, 0);
    assert_eq!(copied_report.warnings, encoded_report.warnings);
    let frame_count = editing.frame_count();
    assert_eq!(
        numbers_shown_by(&copied, frame_count),
        numbers_shown_by(&encoded, frame_count)
    );
    let duration = editing.project().timeline().duration();
    assert_eq!(
        beeps_heard_in(&copied, duration),
        beeps_heard_in(&encoded, duration)
    );
    let duration_of = |path: &Path| backend.probe(path).unwrap().duration.unwrap().ticks();
    let difference = duration_of(&copied).abs_diff(duration_of(&encoded));
    assert!(difference < TimeSpan::from_milliseconds(1).ticks());
    copied_report.copied_frame_count
}

fn seconds_not_copied(survey: &CopySurvey, reason: NotCopiedReason) -> f64 {
    survey
        .not_copied
        .iter()
        .find(|part| part.reason == reason)
        .map_or(0.0, |part| part.duration.as_seconds())
}

#[test]
fn an_edited_timeline_is_copied_where_nothing_changes_it() {
    let folder = tempfile::tempdir().unwrap();
    let (first, second) = (folder.path().join("a.mp4"), folder.path().join("b.mp4"));
    write_video(&first, SIZE, VideoCodec::H264, 0);
    write_video(&second, SIZE, VideoCodec::H264, 300);
    let mut editing = Editing::on_canvas(SIZE);
    editing.add(&first, 10..110);
    editing.add(&second, 0..240);
    let colored = editing.add(&first, 100..160);
    editing.add(&first, 160..239);
    editing.add_effect(
        colored,
        EffectKind::ColorAdjustment(ColorAdjustment {
            contrast_multiplier: 1.3,
            ..ColorAdjustment::NEUTRAL
        }),
    );
    editing.add_title(200..230);

    let codec = VideoCodec::H264;
    let copied = copied_frames_of_the_same_export(&editing, folder.path(), codec, "copied.mp4");
    // Of 479 frames, 60 have other colours and 30 a title; the rest is copied but around
    // the cuts.
    assert!((230..389).contains(&copied), "{copied}");

    let survey = survey_copyable_parts(
        editing.project(),
        &test_media_backend(),
        &ExportCancellation::new(),
    )
    .unwrap();
    assert_eq!(survey.codec, Some(codec));
    let duration_of = |frames| TimeSpan::from_ticks(frame_time(frames).ticks());
    assert_eq!(survey.copied, duration_of(copied));
    assert!((seconds_not_copied(&survey, NotCopiedReason::Edited) - 3.0).abs() < 1e-6);
    let total: u64 = survey
        .not_copied
        .iter()
        .map(|part| part.duration.ticks())
        .sum::<u64>()
        + duration_of(copied).ticks();
    assert_eq!(total, survey.duration.ticks());
}

#[test]
fn a_video_exported_whole_is_copied_whole() {
    let folder = tempfile::tempdir().unwrap();
    let video = folder.path().join("a.mp4");
    write_video(&video, SIZE, VideoCodec::H264, 0);
    let mut editing = Editing::on_canvas(SIZE);
    // Cut in two pieces that follow each other: nothing shows the cut.
    editing.add(&video, 0..90);
    editing.add(&video, 90..240);
    let codec = VideoCodec::H264;
    let copied = copied_frames_of_the_same_export(&editing, folder.path(), codec, "whole.mp4");
    assert_eq!(copied, 240);
}

#[test]
fn the_file_takes_the_format_of_the_videos_copied() {
    let backend = test_media_backend();
    let codec = VideoCodec::Hevc;
    let is_unavailable = backend
        .export_capabilities()
        .video_unavailability_reason(codec, VideoEncoderPreference::SoftwareOnly)
        .is_some();
    if is_unavailable {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let (hevc, h264) = (folder.path().join("a.mp4"), folder.path().join("b.mp4"));
    write_video(&hevc, SIZE, codec, 0);
    write_video(&h264, SIZE, VideoCodec::H264, 300);
    let mut editing = Editing::on_canvas(SIZE);
    editing.add(&hevc, 0..200);
    editing.add(&h264, 0..64);
    // H.264 is asked for: what is left to encode is in HEVC, as what is copied.
    let asked = VideoCodec::H264;
    let copied = copied_frames_of_the_same_export(&editing, folder.path(), asked, "hevc.mp4");
    assert!((120..=200).contains(&copied), "{copied}");

    let survey = survey_copyable_parts(editing.project(), &backend, &ExportCancellation::new());
    let survey = survey.unwrap();
    assert_eq!(survey.codec, Some(codec));
    let other_kind = seconds_not_copied(&survey, NotCopiedReason::OtherKind);
    assert!(other_kind >= 1.0, "{survey:?}");
}

/// A blur hides a face: a clip that has one is encoded whole, even where the blur is not.
#[test]
fn a_clip_with_a_blur_is_never_copied() {
    let folder = tempfile::tempdir().unwrap();
    let video = folder.path().join("a.mp4");
    write_video(&video, SIZE, VideoCodec::H264, 0);
    let mut editing = Editing::on_canvas(SIZE);
    let blurred = editing.add(&video, 0..240);
    let region_samples = (0..30)
        .map(|frame| RegionSample {
            source_time: frame_time(frame),
            region: PixelRegion {
                left_in_pixels: 10.0,
                top_in_pixels: 150.0,
                width_in_pixels: 20.0,
                height_in_pixels: 20.0,
            },
            confidence: TrackingConfidence::Confident,
            origin: RegionSampleOrigin::UserSelection,
        })
        .collect();
    let blur = TrackedBlur {
        region_samples,
        ..TrackedBlur::with_default_style()
    };
    let blur = blur.with_off_stretches_added(&[BlurOffStretch {
        start_source_time: frame_time(30),
        end_source_time: None,
    }]);
    editing.add_effect(blurred, EffectKind::TrackedBlur(blur));
    let backend = test_media_backend();
    let output = folder.path().join("out.mp4");
    let report = export(editing.project(), &backend, &output, VideoCodec::H264, true);
    assert_eq!(report.copied_frame_count, 0);
}

#[test]
fn a_video_of_another_size_is_encoded() {
    let folder = tempfile::tempdir().unwrap();
    let video = folder.path().join("a.mp4");
    write_video(&video, SIZE, VideoCodec::H264, 0);
    let mut editing = Editing::on_canvas(PictureSize {
        width_in_pixels: 640,
        height_in_pixels: 384,
    });
    editing.add(&video, 0..240);
    let backend = test_media_backend();
    let survey = survey_copyable_parts(editing.project(), &backend, &ExportCancellation::new());
    let survey = survey.unwrap();
    assert_eq!(survey.codec, None);
    assert_eq!(survey.copied, TimeSpan::ZERO);
    let resized = seconds_not_copied(&survey, NotCopiedReason::PictureSize);
    assert!((resized - 8.0).abs() < 1e-6, "{survey:?}");
}

/// Writes "turn a quarter turn clockwise" in the video track's header.
fn write_phone_rotation(path: &Path) {
    let mut bytes = fs::read(path).unwrap();
    let one = 1_i32 << 16;
    let matrix: Vec<u8> = [0, one, 0, -one, 0, 0, 0, 0, 1 << 30]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect();
    let headers: Vec<usize> = bytes
        .windows(4)
        .enumerate()
        .filter(|(_, name)| *name == b"tkhd")
        .map(|(position, _)| position + 4)
        .collect();
    for header in headers {
        // The matrix of a version 0 header, then the width (0 for sound).
        let (start, end) = (header + 40, header + 76);
        assert_eq!(bytes[header], 0, "a version 0 header");
        if bytes[end..end + 4] != [0; 4] {
            bytes[start..end].copy_from_slice(&matrix);
        }
    }
    fs::write(path, bytes).unwrap();
}

/// The brightness of a grid of points of a picture.
fn brightness_grid(picture: &VideoFrame) -> Vec<u8> {
    let VideoFrame::Yuv420(picture) = picture else {
        panic!("a video gives YUV pictures");
    };
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    (0..8)
        .flat_map(|row| (0..8).map(move |column| (row, column)))
        .map(|(row, column)| {
            let (x, y) = ((2 * column + 1) * width / 16, (2 * row + 1) * height / 16);
            picture.y_plane()[y * width + x]
        })
        .collect()
}

/// A phone held upright stores its pictures lying: the encoded ones lie beside them, and
/// all are shown upright.
#[test]
fn a_phone_video_is_copied_with_its_rotation() {
    let folder = tempfile::tempdir().unwrap();
    let video = folder.path().join("phone.mp4");
    write_video(&video, SIZE, VideoCodec::H264, 0);
    write_phone_rotation(&video);
    let upright = PictureSize {
        width_in_pixels: SIZE.height_in_pixels,
        height_in_pixels: SIZE.width_in_pixels,
    };
    let mut editing = Editing::on_canvas(upright);
    editing.add(&video, 20..200);
    let backend = test_media_backend();
    let (encoded, copied) = (
        folder.path().join("encoded.mp4"),
        folder.path().join("copied.mp4"),
    );
    export(
        editing.project(),
        &backend,
        &encoded,
        VideoCodec::H264,
        false,
    );
    let report = export(editing.project(), &backend, &copied, VideoCodec::H264, true);
    keep_export_for_inspection(&copied, "phone-copied.mp4");
    assert!(report.copied_frame_count >= 120, "{report:?}");
    assert_eq!(report.warnings, Vec::<String>::new());
    assert_eq!(backend.probe(&copied).unwrap().picture_size, Some(upright));
    let (mut encoded, mut copied) = (
        backend.open_video_source(&encoded).unwrap(),
        backend.open_video_source(&copied).unwrap(),
    );
    for frame in 0..180 {
        let encoded = brightness_grid(&encoded.frame_at(frame_time(frame)).unwrap());
        let copied = brightness_grid(&copied.frame_at(frame_time(frame)).unwrap());
        let is_alike = encoded
            .iter()
            .zip(&copied)
            .all(|(encoded, copied)| encoded.abs_diff(*copied) <= 24);
        assert!(is_alike, "frame {frame}: {encoded:?} {copied:?}");
    }
}

/// The test's backend, whose videos break off while they are copied.
struct CopiesThatFail {
    videos: TestMediaBackend,
}

struct SourceThatStops {
    source: Box<dyn CompressedVideoSource>,
    pictures_left: usize,
}

/// How many pictures are read before a copy fails: enough to choose what is copied.
const PICTURES_BEFORE_FAILING: usize = 100;

impl CompressedVideoSource for SourceThatStops {
    fn stream(&self) -> &CompressedVideoStream {
        self.source.stream()
    }

    fn jump_to(&mut self, source_time: Timestamp) -> Result<(), MediaError> {
        self.pictures_left = PICTURES_BEFORE_FAILING;
        self.source.jump_to(source_time)
    }

    fn next_picture(&mut self) -> Result<Option<CompressedPicture>, MediaError> {
        self.pictures_left = self.pictures_left.saturating_sub(1);
        if self.pictures_left == 0 {
            return Err(MediaError::DecodingFailed {
                file_path: PathBuf::from("a.mp4"),
                reason: "the disk was pulled out".to_string(),
            });
        }
        self.source.next_picture()
    }
}

impl MediaBackend for CopiesThatFail {
    fn probe(
        &self,
        file_path: &Path,
    ) -> Result<kadr_core::media_asset::MediaAssetDescription, MediaError> {
        self.videos.probe(file_path)
    }

    fn open_video_source(&self, file_path: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        self.videos.open_video_source(file_path)
    }

    fn decode_audio_segment(
        &self,
        request: &AudioSegmentRequest,
    ) -> Result<AudioBuffer, MediaError> {
        self.videos.decode_audio_segment(request)
    }

    fn create_export_sink(
        &self,
        settings: &ExportSinkSettings,
    ) -> Result<Box<dyn ExportSink>, MediaError> {
        self.videos.create_export_sink(settings)
    }

    fn open_compressed_video(
        &self,
        file_path: &Path,
        described_size: Option<PictureSize>,
    ) -> Result<Box<dyn CompressedVideoSource>, CopyObstacle> {
        Ok(Box::new(SourceThatStops {
            source: self
                .videos
                .open_compressed_video(file_path, described_size)?,
            pictures_left: PICTURES_BEFORE_FAILING,
        }))
    }

    fn create_joining_export_sink(
        &self,
        settings: &ExportSinkSettings,
        video: &JoinedVideo,
    ) -> Result<Box<dyn JoiningExportSink>, MediaError> {
        self.videos.create_joining_export_sink(settings, video)
    }

    fn export_capabilities(&self) -> ExportCapabilities {
        self.videos.export_capabilities()
    }
}

#[test]
fn an_export_whose_copies_fail_is_made_again_without_them() {
    let folder = tempfile::tempdir().unwrap();
    let video = folder.path().join("a.mp4");
    write_video(&video, SIZE, VideoCodec::H264, 0);
    let mut editing = Editing::on_canvas(SIZE);
    editing.add(&video, 0..240);
    let backend = CopiesThatFail {
        videos: test_media_backend(),
    };
    let output = folder.path().join("out.mp4");
    let report = export(editing.project(), &backend, &output, VideoCodec::H264, true);
    assert_eq!(report.copied_frame_count, 0);
    assert_eq!(report.warnings.len(), 1);
    assert!(report.warnings[0].contains("the disk was pulled out"));
    let expected: Vec<u32> = (0..VIDEO_FRAME_COUNT).collect();
    assert_eq!(numbers_shown_by(&output, 240), expected);
}
