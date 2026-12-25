//! Phase 8q acceptance tests: clips played backwards and along speed curves
//! export the right pictures and sound.
//!
//! The source video shows its own frame number as a barcode and beeps for
//! 100 ms at every whole second. After export, every output frame is checked
//! to come from the source frame the clip's time mapping gives (and that
//! mapping to follow the curve's formula), and every beep to be where the
//! reversal or the curve puts it, within 20 ms (CLAUDE.md: speed changes).

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use kadr_core::clip::{PlaybackDirection, PlaybackSpeed};
use kadr_core::commands::{
    AddClip, AddTrack, CreatedObjectsExt, ImportMedia, SetClipDirection, SetClipSpeedRamp,
    TrackPosition,
};
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::media_asset::PictureSize;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::speed_ramp::{SpeedInterpolation, SpeedRampPreset, SpeedShapePoint};
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_engine::{ExportCancellation, ExportRequest, RendererPreference, export_project};
use kadr_media::test_patterns::{
    BeepPattern, TestVideoDescription, find_beep_starts_apart, read_frame_index_barcode,
    write_test_video,
};
use kadr_media::{
    AudioBuffer, AudioSegmentRequest, EncodingSpeed, MediaBackend, VideoCodec,
    VideoEncoderPreference, VideoQuality,
};

mod support;
use support::{keep_export_for_inspection, test_media_backend};

const SAMPLE_RATE: u32 = 48_000;
const BEEP_FREQUENCY: f32 = 1_000.0;
const BEEP_DURATION: TimeSpan = TimeSpan::from_milliseconds(100);
/// CLAUDE.md: 20 ms with speed changes (the pitch-keeping stretch moves sounds a little).
const SYNC_TOLERANCE: TimeSpan = TimeSpan::from_milliseconds(20);
const FRAME_RATE: FrameRate = FrameRate::FPS_30;

fn seconds(value: u64) -> Timestamp {
    Timestamp::from_whole_seconds(value)
}

/// A barcoded video lasting `duration_in_seconds`, beeping at every whole second.
fn beeping_barcode_video(directory: &Path, duration_in_seconds: u64) -> PathBuf {
    let output_path = directory.join("barcode.mp4");
    let duration = TimeSpan::from_whole_seconds(duration_in_seconds);
    write_test_video(
        &test_media_backend(),
        &TestVideoDescription {
            output_path: output_path.clone(),
            width_in_pixels: 320,
            height_in_pixels: 240,
            frame_rate: FRAME_RATE,
            duration,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            sound: BeepPattern::every_second(BEEP_FREQUENCY, 0.5, duration, BEEP_DURATION),
        },
    )
    .unwrap();
    output_path
}

/// An edit of `video` on one track, at the size of the video.
struct TestEdit {
    session: EditSession,
    media_id: kadr_core::ids::MediaAssetId,
    track_id: kadr_core::ids::TrackId,
}

impl TestEdit {
    fn new(backend: &dyn MediaBackend, video: &Path) -> Self {
        let mut session = EditSession::new(Project::new(ProjectSettings {
            canvas_size: PictureSize {
                width_in_pixels: 320,
                height_in_pixels: 240,
            },
            ..ProjectSettings::landscape_1080p()
        }))
        .unwrap();
        let media_id = session
            .execute(ImportMedia::new(backend.probe(video).unwrap()))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        Self {
            session,
            media_id,
            track_id,
        }
    }

    /// Places the file from `source_start` to `source_end` at `timeline_start`.
    fn add(
        &mut self,
        source_start: Timestamp,
        source_end: Timestamp,
        timeline_start: Timestamp,
    ) -> ClipId {
        self.session
            .execute(AddClip::media(
                self.track_id,
                self.media_id,
                source_start,
                source_end,
                timeline_start,
            ))
            .unwrap()
            .first_clip_id()
            .unwrap()
    }

    fn project(&self) -> &Project {
        self.session.project()
    }
}

/// Exports `project` with the CPU renderer (no GPU, so the tests of this file
/// need not take turns) and returns the file.
fn export(project: &Project, directory: &Path, file_name: &str) -> PathBuf {
    let output_path = directory.join(file_name);
    let report = export_project(
        project,
        &test_media_backend(),
        &ExportRequest {
            output_path: output_path.clone(),
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
            renderer_preference: RendererPreference::CpuOnly,
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            copies_unchanged_parts: false,
        },
        &mut |_| {},
        &ExportCancellation::new(),
    )
    .unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    keep_export_for_inspection(&output_path, file_name);
    output_path
}

/// Checks that each of the exported file's first `frame_count` frames shows
/// the source frame `project` shows then (its clips' time mappings).
fn assert_frames_follow_the_mapping(project: &Project, exported: &Path, frame_count: u64) {
    let backend = test_media_backend();
    let mut exported_video = backend.open_video_source(exported).unwrap();
    for frame_index in 0..frame_count {
        let timeline_time = FRAME_RATE.timestamp_of_frame(frame_index);
        let clip = project
            .timeline()
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .find(|clip| clip.contains_timeline_time(timeline_time))
            .unwrap();
        let expected_source_frame =
            FRAME_RATE.frame_index_at(clip.source_time_at(timeline_time).unwrap());
        let exported_frame = exported_video.frame_at(timeline_time).unwrap();
        assert_eq!(
            u64::from(read_frame_index_barcode(&exported_frame)),
            expected_source_frame,
            "output frame {frame_index} at {timeline_time}"
        );
    }
}

/// The exported file's sound over its first `duration`.
fn exported_sound(exported: &Path, duration: TimeSpan) -> AudioBuffer {
    test_media_backend()
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: exported.to_path_buf(),
            source_start: Timestamp::ZERO,
            source_end: Timestamp::ZERO + duration,
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: SAMPLE_RATE,
            output_samples_per_channel: (duration.as_seconds() * f64::from(SAMPLE_RATE)).round()
                as usize,
        })
        .unwrap()
}

/// Checks that the beeps of `sound` start at `expected` (in order). A beep
/// slowed down can dip and rise again before it ends (WSOLA repeats its last
/// periods): what starts within a quarter of a second of a beep is that beep.
fn assert_beeps_at(sound: &AudioBuffer, expected: &[Timestamp]) {
    let found = find_beep_starts_apart(sound, BEEP_FREQUENCY, TimeSpan::from_milliseconds(250));
    assert_eq!(
        found.len(),
        expected.len(),
        "found {found:?}, expected {expected:?}"
    );
    for (found, expected) in found.iter().zip(expected) {
        assert!(
            found.ticks().abs_diff(expected.ticks()) <= SYNC_TOLERANCE.ticks(),
            "beep found at {found}, expected at {expected}"
        );
    }
}

#[test]
fn a_reversed_clip_exports_its_frames_and_its_sound_backwards() {
    let directory = tempfile::tempdir().unwrap();
    let backend = test_media_backend();
    let video = beeping_barcode_video(directory.path(), 6);
    let mut edit = TestEdit::new(&backend, &video);
    // Source 1–4 s backwards with its sound, then 4–5 s backwards without.
    let with_sound = edit.add(seconds(1), seconds(4), seconds(0));
    let without_sound = edit.add(seconds(4), seconds(5), seconds(3));
    edit.session
        .execute(SetClipDirection::new(
            with_sound,
            PlaybackDirection::Reversed,
        ))
        .unwrap();
    edit.session
        .execute(SetClipDirection::new(
            without_sound,
            PlaybackDirection::ReversedWithoutSound,
        ))
        .unwrap();

    let exported = export(edit.project(), directory.path(), "reversed.mp4");

    // The frames count down: 119 (the last before 4 s) to 30, then 149 to 120.
    assert_frames_follow_the_mapping(edit.project(), &exported, 120);
    let mut exported_video = backend.open_video_source(&exported).unwrap();
    for (frame_index, source_frame) in [(0, 119), (89, 30), (90, 149), (119, 120)] {
        let picture = exported_video
            .frame_at(FRAME_RATE.timestamp_of_frame(frame_index))
            .unwrap();
        assert_eq!(read_frame_index_barcode(&picture), source_frame);
    }
    // A beep from s to s + 0.1 is heard backwards from 4 − s − 0.1: at 0.9,
    // 1.9 and 2.9 s. The second clip's beep (at 3.9 s) is silenced.
    assert_beeps_at(
        &exported_sound(&exported, TimeSpan::from_whole_seconds(4)),
        &[
            Timestamp::from_milliseconds(900),
            Timestamp::from_milliseconds(1_900),
            Timestamp::from_milliseconds(2_900),
        ],
    );
}

#[test]
fn a_speed_curve_exports_frames_and_beeps_where_its_integral_puts_them() {
    let directory = tempfile::tempdir().unwrap();
    let backend = test_media_backend();
    let video = beeping_barcode_video(directory.path(), 8);
    let mut edit = TestEdit::new(&backend, &video);
    // Source 1–7 s, from 0.5× to 1.5× at a steady rate: a mean speed of 1, so
    // it lasts 6 s, and at t seconds it has played 0.5 t + t²/12 seconds.
    let clip_id = edit.add(seconds(1), seconds(7), seconds(0));
    let point = |position, thousandths| SpeedShapePoint {
        position,
        speed: PlaybackSpeed::from_fraction(thousandths, 1_000).unwrap(),
        interpolation_to_next: SpeedInterpolation::Linear,
    };
    edit.session
        .execute(SetClipSpeedRamp::new(
            clip_id,
            Some(vec![point(0.0, 500), point(1.0, 1_500)]),
        ))
        .unwrap();
    let clip = edit.project().require_clip(clip_id).unwrap().1.clone();
    assert!(
        clip.timeline_duration()
            .ticks()
            .abs_diff(seconds(6).ticks())
            <= 1,
        "{:?}",
        clip.timeline_duration()
    );

    // The mapping follows the curve's formula, to the microsecond.
    for frame_index in 0..180 {
        let timeline_time = FRAME_RATE.timestamp_of_frame(frame_index);
        let t = timeline_time.as_seconds();
        let expected = 1.0 + 0.5 * t + t * t / 12.0;
        let mapped = clip.source_time_at(timeline_time).unwrap().as_seconds();
        assert!(
            (mapped - expected).abs() < 1e-6,
            "{t} s: {mapped}, not {expected}"
        );
    }

    let exported = export(edit.project(), directory.path(), "speed_curve.mp4");

    assert_frames_follow_the_mapping(edit.project(), &exported, 180);
    // The beep of source second s plays when 0.5 t + t²/12 = s − 1:
    // t = −3 + √(9 + 12 (s − 1)).
    let expected_beeps: Vec<Timestamp> = (1..=6_u32)
        .map(|second| {
            let t = -3.0 + (9.0 + 12.0 * f64::from(second - 1)).sqrt();
            Timestamp::from_ticks((t * 705_600_000.0).round() as u64)
        })
        .collect();
    assert_beeps_at(
        &exported_sound(&exported, TimeSpan::from_whole_seconds(6)),
        &expected_beeps,
    );
}

#[test]
fn a_reversed_clip_along_a_speed_curve_exports_what_its_mapping_gives() {
    let directory = tempfile::tempdir().unwrap();
    let backend = test_media_backend();
    let video = beeping_barcode_video(directory.path(), 5);
    let mut edit = TestEdit::new(&backend, &video);
    let clip_id = edit.add(seconds(1), seconds(4), seconds(0));
    edit.session
        .execute(SetClipSpeedRamp::new(
            clip_id,
            Some(SpeedRampPreset::Montage.shape()),
        ))
        .unwrap();
    edit.session
        .execute(SetClipDirection::new(clip_id, PlaybackDirection::Reversed))
        .unwrap();
    let clip = edit.project().require_clip(clip_id).unwrap().1.clone();
    let frame_count = FRAME_RATE.frame_count_covering(clip.timeline_duration());

    let exported = export(edit.project(), directory.path(), "reversed_curve.mp4");

    assert_frames_follow_the_mapping(edit.project(), &exported, frame_count);
    // Each beep is heard backwards, where the clip plays its last moment.
    let expected_beeps: Vec<Timestamp> = [3, 2, 1]
        .map(|second| {
            let (heard_from, _) = clip
                .timeline_range_showing_source(seconds(second), seconds(second) + BEEP_DURATION)
                .unwrap();
            heard_from
        })
        .to_vec();
    assert_beeps_at(
        &exported_sound(&exported, clip.timeline_duration()),
        &expected_beeps,
    );
}
