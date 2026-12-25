//! Phase 8k: the sound basics, checked on exported files.
//!
//! A video's sound extracted to an audio track stays in sync with the picture,
//! sound fades shape the exported sound, and a clip normalised to a loudness
//! target is exported at that loudness.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use kadr_core::clip::PlaybackSpeed;
use kadr_core::commands::{
    AddClip, AddTrack, CreatedObjectsExt, ExtractClipSound, ImportMedia, SetClipSpeed,
    SetSoundFades, SetTrackMuted, SetTracksMuted, TrackPosition,
};
use kadr_core::history::EditSession;
use kadr_core::ids::{ClipId, TrackId};
use kadr_core::media_asset::PictureSize;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::sound_fades::SoundFades;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_engine::loudness::{
    integrated_loudness_of, loudness_correction_commands, measure_clips_loudness,
    plan_loudness_corrections,
};
use kadr_engine::{
    ExportCancellation, ExportRequest, RendererPreference, VideoCodec, VideoQuality, export_project,
};
use kadr_media::test_patterns::{
    BeepPattern, TestVideoDescription, find_beep_starts, tone_strength, write_test_video,
};
use kadr_media::{
    AudioBuffer, AudioSegmentRequest, EncodingSpeed, MediaBackend, VideoEncoderPreference,
};

mod support;
use support::{TestMediaBackend, keep_export_for_inspection, test_media_backend};

const SAMPLE_RATE: u32 = 48_000;
const BEEP_FREQUENCY: f32 = 1_000.0;
const MUSIC_FREQUENCY: f32 = 300.0;
/// Under one frame; covers AAC's delay and the pitch-keeping stretch.
const SYNC_TOLERANCE: TimeSpan = TimeSpan::from_milliseconds(20);
/// How far the exported loudness may be from the target: AAC changes the sound
/// a little.
const LOUDNESS_TOLERANCE_IN_LU: f64 = 0.5;

fn seconds(value: u64) -> Timestamp {
    Timestamp::from_whole_seconds(value)
}

fn write_source(
    directory: &Path,
    file_name: &str,
    duration_in_seconds: u64,
    sound: BeepPattern,
) -> PathBuf {
    let output_path = directory.join(file_name);
    write_test_video(
        &test_media_backend(),
        &TestVideoDescription {
            output_path: output_path.clone(),
            width_in_pixels: 160,
            height_in_pixels: 120,
            frame_rate: FrameRate::FPS_30,
            duration: TimeSpan::from_whole_seconds(duration_in_seconds),
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            sound,
        },
    )
    .unwrap();
    output_path
}

/// The edit: an interview cut in two (source 1–3 s at 0 s, then source 4–7 s at
/// 2 s played at 1.5×, so 2 s long), both clips' sound extracted to an audio
/// track, and music under the whole edit on a second audio track.
struct SoundEdit {
    session: EditSession,
    interview_sound_track_id: TrackId,
    music_track_id: TrackId,
    music_clip_id: ClipId,
}

fn build_edit(backend: &dyn MediaBackend, interview_path: &Path, music_path: &Path) -> SoundEdit {
    let mut session = EditSession::new(Project::new(ProjectSettings {
        canvas_size: PictureSize {
            width_in_pixels: 160,
            height_in_pixels: 120,
        },
        ..ProjectSettings::landscape_1080p()
    }))
    .unwrap();
    let mut import = |path: &Path| {
        session
            .execute(ImportMedia::new(backend.probe(path).unwrap()))
            .unwrap()
            .first_media_asset_id()
            .unwrap()
    };
    let interview_id = import(interview_path);
    let music_id = import(music_path);
    let mut add_track = |kind| {
        session
            .execute(AddTrack::new(kind, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap()
    };
    let video_track_id = add_track(TrackKind::Video);
    let music_track_id = add_track(TrackKind::Audio);
    let mut add_clip = |track_id, media_id, source: (u64, u64), start| {
        session
            .execute(AddClip::media(
                track_id,
                media_id,
                seconds(source.0),
                seconds(source.1),
                seconds(start),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap()
    };
    let first_clip_id = add_clip(video_track_id, interview_id, (1, 3), 0);
    let faster_clip_id = add_clip(video_track_id, interview_id, (4, 7), 2);
    let music_clip_id = add_clip(music_track_id, music_id, (0, 4), 0);
    session
        .execute(SetClipSpeed::new(
            faster_clip_id,
            PlaybackSpeed::from_fraction(3, 2).unwrap(),
        ))
        .unwrap();

    // The music track was the first audio track; the interview's sound goes on
    // a new one, as the music is under it.
    let created = session
        .execute(ExtractClipSound::new(first_clip_id))
        .unwrap();
    let interview_sound_track_id = created.first_track_id().unwrap();
    let created = session
        .execute(ExtractClipSound::new(faster_clip_id))
        .unwrap();
    assert_eq!(
        created.first_track_id(),
        None,
        "the new track is free there"
    );
    SoundEdit {
        session,
        interview_sound_track_id,
        music_track_id,
        music_clip_id,
    }
}

fn export_sound(project: &Project, backend: &TestMediaBackend, output_path: &Path) -> AudioBuffer {
    export_project(
        project,
        backend,
        &ExportRequest {
            output_path: output_path.to_path_buf(),
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::Recommended,
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
            renderer_preference: RendererPreference::CpuOnly,
            copies_unchanged_parts: false,
        },
        &mut |_| {},
        &ExportCancellation::new(),
    )
    .unwrap();
    if let Some(file_name) = output_path.file_name().and_then(|name| name.to_str()) {
        keep_export_for_inspection(output_path, &format!("sound_basics_{file_name}"));
    }
    let samples_per_channel = (4 * SAMPLE_RATE) as usize;
    backend
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: output_path.to_path_buf(),
            source_start: Timestamp::ZERO,
            source_end: seconds(4),
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: SAMPLE_RATE,
            output_samples_per_channel: samples_per_channel,
        })
        .unwrap()
}

/// How strongly `frequency` sounds in the 50 ms from `seconds`.
fn strength_at(sound: &[f32], seconds: f32, frequency: f32) -> f32 {
    let first_sample = (seconds * SAMPLE_RATE as f32) as usize;
    tone_strength(
        &sound[first_sample..first_sample + 2_400],
        SAMPLE_RATE,
        frequency,
    )
}

fn music_strength_at(sound: &[f32], seconds: f32) -> f32 {
    strength_at(sound, seconds, MUSIC_FREQUENCY)
}

#[test]
fn extracted_sound_fades_and_normalised_loudness_reach_the_exported_file() {
    let directory = tempfile::tempdir().unwrap();
    let backend = test_media_backend();
    let interview_path = write_source(
        directory.path(),
        "interview.mp4",
        8,
        BeepPattern::every_second(
            BEEP_FREQUENCY,
            0.5,
            TimeSpan::from_whole_seconds(8),
            TimeSpan::from_milliseconds(100),
        ),
    );
    let music_path = write_source(
        directory.path(),
        "music.mp4",
        5,
        BeepPattern::continuous(MUSIC_FREQUENCY, 0.3, TimeSpan::from_whole_seconds(5)),
    );
    let mut edit = build_edit(&backend, &interview_path, &music_path);

    // 1. The extracted sound plays where the pictures are: beeps at source
    // seconds 1, 2 (first clip) and 4, 5, 6 (second clip, 1.5×).
    let sound = export_sound(
        edit.session.project(),
        &backend,
        &directory.path().join("extracted.mp4"),
    );
    let found_beeps = find_beep_starts(&sound, BEEP_FREQUENCY);
    let expected_in_milliseconds = [0, 1_000, 2_000, 2_667, 3_333];
    assert_eq!(
        found_beeps.len(),
        expected_in_milliseconds.len(),
        "{found_beeps:?}"
    );
    for (found, expected) in found_beeps.iter().zip(expected_in_milliseconds) {
        let expected = Timestamp::from_milliseconds(expected);
        assert!(
            found.ticks().abs_diff(expected.ticks()) <= SYNC_TOLERANCE.ticks(),
            "beep at {found}, expected at {expected}"
        );
    }
    // The videos themselves are silent now: with the extracted sound muted,
    // no beep is left.
    edit.session
        .execute(SetTrackMuted::new(edit.interview_sound_track_id, true))
        .unwrap();
    // (`find_beep_starts` compares with the loudest moment, so it would find
    // noise in a file without beeps: compare with the first export instead.)
    let without_interview = export_sound(
        edit.session.project(),
        &backend,
        &directory.path().join("muted.mp4"),
    );
    let (with_beeps, without_beeps) = (sound.to_mono(), without_interview.to_mono());
    for beep_in_milliseconds in expected_in_milliseconds {
        // 10 to 60 ms into each beep (the shortest lasts 67 ms).
        let at_seconds = (beep_in_milliseconds + 10) as f32 / 1_000.0;
        let beep_strength = strength_at(&with_beeps, at_seconds, BEEP_FREQUENCY);
        let left_over = strength_at(&without_beeps, at_seconds, BEEP_FREQUENCY);
        // Strength goes with the square of the level: −40 dB.
        assert!(
            left_over < beep_strength / 10_000.0,
            "beep at {beep_in_milliseconds} ms: {left_over} left of {beep_strength}"
        );
    }

    // 2. The music fades in over 1 s and out over 1 s (it ends at 4 s).
    edit.session
        .execute(SetSoundFades::new(
            edit.music_clip_id,
            SoundFades {
                fade_in: TimeSpan::from_whole_seconds(1),
                fade_out: TimeSpan::from_whole_seconds(1),
            },
        ))
        .unwrap();
    let faded = export_sound(
        edit.session.project(),
        &backend,
        &directory.path().join("faded.mp4"),
    )
    .to_mono();
    let full_strength = music_strength_at(&faded, 2.0);
    // 0.3 at full volume: about 0.09.
    assert!((0.07..0.11).contains(&full_strength), "{full_strength}");
    for (at_seconds, expected_level) in [(0.45_f32, 0.5_f32), (3.45, 0.5), (0.2, 0.25), (3.7, 0.25)]
    {
        // Strength goes with the square of the level; 50 ms around the moment.
        let strength = music_strength_at(&faded, at_seconds);
        let level = (strength / full_strength).sqrt();
        assert!(
            (level - expected_level).abs() < 0.06,
            "level {level} at {at_seconds} s instead of {expected_level}"
        );
    }

    // 3. Normalised to −20 LUFS, the music alone is exported at −20 LUFS.
    let project = edit.session.project().clone();
    let measures =
        measure_clips_loudness(&project, &backend, &[edit.music_clip_id], |_| true).unwrap();
    let measured = measures[0].integrated_loudness_in_lufs.unwrap();
    let corrections = plan_loudness_corrections(&project, &measures, -20.0);
    assert!(!corrections[0].is_limited_by_maximum_volume);
    assert!((corrections[0].corrected_loudness_in_lufs.unwrap() - -20.0).abs() < 1e-6);
    edit.session
        .execute_all("Normalise", loudness_correction_commands(&corrections))
        .unwrap();
    edit.session
        .execute(SetTracksMuted::new(
            vec![edit.interview_sound_track_id],
            true,
        ))
        .unwrap();
    assert!(
        !edit
            .session
            .project()
            .require_track(edit.music_track_id)
            .unwrap()
            .is_muted
    );
    let normalised = export_sound(
        edit.session.project(),
        &backend,
        &directory.path().join("normalised.mp4"),
    );
    let exported_loudness = integrated_loudness_of(&normalised).unwrap();
    assert!(
        (exported_loudness - -20.0).abs() < LOUDNESS_TOLERANCE_IN_LU,
        "exported at {exported_loudness} LUFS (measured {measured} before)"
    );
}
