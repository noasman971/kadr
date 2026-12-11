//! Finding the beats of a clip on a real encoded file: the beats land on the
//! file's clicks in source time, whatever the clip's place and speed, and stay
//! valid while the clip plays the same file.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use kadr_core::clip::PlaybackSpeed;
use kadr_core::commands::{
    AddClip, AddTrack, CreatedObjectsExt, ImportMedia, SetBeatMarkers, SetClipSpeed, SplitClip,
    TrackPosition,
};
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::media_asset::PictureSize;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_engine::beat_analysis::BeatAnalysisRequest;
use kadr_media::MediaBackend;
use kadr_media::test_patterns::{BeepPattern, TestVideoDescription, write_test_video};

mod support;
use support::test_media_backend;

/// Encoding and decoding sound shifts it by a few milliseconds.
const BEAT_TOLERANCE_IN_SECONDS: f64 = 0.03;

/// The tempo of the clicks: one every half second.
const TEMPO_IN_BEATS_PER_MINUTE: f64 = 120.0;

/// When the file's clicks sound: every half second from 0.3 s to 9.8 s.
fn click_times_in_seconds() -> Vec<f64> {
    (0..20).map(|index| 0.3 + index as f64 * 0.5).collect()
}

/// A 10 s video whose sound is a short click every half second.
fn video_with_clicks(directory: &Path) -> PathBuf {
    let path = directory.join("clicks.mp4");
    write_test_video(
        &test_media_backend(),
        &TestVideoDescription {
            output_path: path.clone(),
            width_in_pixels: 160,
            height_in_pixels: 120,
            frame_rate: FrameRate::FPS_25,
            duration: TimeSpan::from_whole_seconds(10),
            audio_sample_rate_in_hertz: 48_000,
            sound: BeepPattern {
                frequency_in_hertz: 1_000.0,
                amplitude: 0.6,
                beep_starts: click_times_in_seconds()
                    .into_iter()
                    .map(|seconds| Timestamp::from_seconds(seconds).unwrap())
                    .collect(),
                beep_length: TimeSpan::from_milliseconds(40),
            },
        },
    )
    .unwrap();
    path
}

/// A project with the video's 1 s to 9 s at 2 s on the timeline. Returns the
/// session and the clip.
fn project_with_part_of(video: &Path) -> (EditSession, ClipId) {
    let settings = ProjectSettings {
        canvas_size: PictureSize {
            width_in_pixels: 160,
            height_in_pixels: 120,
        },
        frame_rate: FrameRate::FPS_25,
        ..ProjectSettings::landscape_1080p()
    };
    let mut session = EditSession::new(Project::new(settings)).unwrap();
    let media_id = session
        .execute(ImportMedia::new(test_media_backend().probe(video).unwrap()))
        .unwrap()
        .first_media_asset_id()
        .unwrap();
    let track_id = session
        .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
        .unwrap()
        .first_track_id()
        .unwrap();
    let clip_id = session
        .execute(AddClip::media(
            track_id,
            media_id,
            Timestamp::from_whole_seconds(1),
            Timestamp::from_whole_seconds(9),
            Timestamp::from_whole_seconds(2),
        ))
        .unwrap()
        .first_clip_id()
        .unwrap();
    (session, clip_id)
}

#[test]
fn the_beats_of_a_clip_land_on_its_clicks_in_source_time() {
    let folder = tempfile::tempdir().unwrap();
    let video = video_with_clicks(folder.path());
    let (mut session, clip_id) = project_with_part_of(&video);
    // Played twice as fast: the beats stay on the same moments of the file.
    session
        .execute(SetClipSpeed::new(
            clip_id,
            PlaybackSpeed::from_fraction(2, 1).unwrap(),
        ))
        .unwrap();

    let request = BeatAnalysisRequest::for_clip(session.project(), clip_id).unwrap();
    let markers = request.run(&test_media_backend()).unwrap();

    assert_eq!(
        markers.analysed_source_start,
        Timestamp::from_whole_seconds(1)
    );
    assert_eq!(
        markers.analysed_source_end,
        Timestamp::from_whole_seconds(9)
    );
    let tempo = f64::from(markers.tempo_in_beats_per_minute.unwrap());
    assert!(
        (tempo - TEMPO_IN_BEATS_PER_MINUTE).abs() < 3.0,
        "tempo {tempo}"
    );
    // The clicks inside the analysed part, except at its very edges.
    let expected: Vec<f64> = click_times_in_seconds()
        .into_iter()
        .filter(|&time| (1.1..8.9).contains(&time))
        .collect();
    for time in &expected {
        assert!(
            markers
                .beats
                .iter()
                .any(|beat| (beat.source_time.as_seconds() - time).abs()
                    <= BEAT_TOLERANCE_IN_SECONDS),
            "no beat at {time} s: {:?}",
            markers.beats
        );
    }
    assert!(
        markers.beats.len() <= expected.len() + 2,
        "{:?}",
        markers.beats
    );

    // Stored on the clip, they show on the timeline where the clip plays them.
    session
        .execute(SetBeatMarkers::new(clip_id, Some(markers)))
        .unwrap();
    let (_, clip) = session.project().require_clip(clip_id).unwrap();
    let first_beat = clip.beat_markers.as_ref().unwrap().beats[0].source_time;
    let (shown_at, _) = clip
        .beats_on_timeline()
        .into_iter()
        .find(|(_, beat)| beat.source_time == first_beat)
        .unwrap();
    // 1.3 s of the file is 0.3 s into the clip, played in 0.15 s, from 2 s.
    assert!(
        (shown_at.as_seconds() - 2.15).abs() <= BEAT_TOLERANCE_IN_SECONDS,
        "first beat shown at {shown_at}"
    );
}

#[test]
fn an_analysis_still_fits_its_clip_when_it_is_cut_but_not_when_it_is_gone() {
    let folder = tempfile::tempdir().unwrap();
    let video = video_with_clicks(folder.path());
    let (mut session, clip_id) = project_with_part_of(&video);
    let request = BeatAnalysisRequest::for_clip(session.project(), clip_id).unwrap();

    session
        .execute(SplitClip::new(clip_id, Timestamp::from_whole_seconds(5)))
        .unwrap();
    assert!(request.still_fits(session.project()));

    session.undo().unwrap();
    session
        .execute(kadr_core::commands::RemoveClip::new(clip_id))
        .unwrap();
    assert!(!request.still_fits(session.project()));
}
