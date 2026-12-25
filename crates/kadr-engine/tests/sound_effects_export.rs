//! Phase 8p: sound effects and the pitch choice of a speed, checked on an
//! exported file.
//!
//! One edit puts each case side by side on the timeline: a tone shifted up an
//! octave, the same tone at twice the speed with its pitch following (an octave
//! up too) and keeping its pitch, beeps with an echo, and a low tone through the
//! telephone voice preset. The loudness measure hears the effects too.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use kadr_core::clip::PlaybackSpeed;
use kadr_core::commands::{
    AddClip, AddTrack, CreatedObjectsExt, ImportMedia, SetClipSpeed, SetSoundEffects,
    SetSpeedKeepsPitch, TrackPosition,
};
use kadr_core::effect::EffectKind;
use kadr_core::history::EditSession;
use kadr_core::ids::{ClipId, MediaAssetId, TrackId};
use kadr_core::media_asset::PictureSize;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::sound_effect::{Echo, PitchShift, VoicePreset};
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_engine::loudness::measure_clips_loudness;
use kadr_engine::{
    ExportCancellation, ExportRequest, RendererPreference, VideoCodec, VideoQuality, export_project,
};
use kadr_media::test_patterns::{
    BeepPattern, TestVideoDescription, tone_strength, write_test_video,
};
use kadr_media::{AudioSegmentRequest, EncodingSpeed, MediaBackend, VideoEncoderPreference};

mod support;
use support::{keep_export_for_inspection, test_media_backend};

const SAMPLE_RATE: u32 = 48_000;
const TONE_FREQUENCY: f32 = 440.0;
const OCTAVE_UP: f32 = 880.0;
const BEEP_FREQUENCY: f32 = 1_000.0;
const LOW_FREQUENCY: f32 = 150.0;
const EXPORT_LENGTH_IN_SECONDS: u64 = 10;

fn seconds(value: u64) -> Timestamp {
    Timestamp::from_whole_seconds(value)
}

fn write_source(directory: &Path, file_name: &str, sound: BeepPattern) -> PathBuf {
    let output_path = directory.join(file_name);
    write_test_video(
        &test_media_backend(),
        &TestVideoDescription {
            output_path: output_path.clone(),
            width_in_pixels: 160,
            height_in_pixels: 120,
            frame_rate: FrameRate::FPS_25,
            duration: TimeSpan::from_whole_seconds(4),
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            sound,
        },
    )
    .unwrap();
    output_path
}

struct Edit {
    session: EditSession,
    track_id: TrackId,
    /// The low tone as it is, and through the telephone preset.
    low_clips: Vec<ClipId>,
}

impl Edit {
    fn import(&mut self, path: &Path) -> MediaAssetId {
        self.session
            .execute(ImportMedia::new(test_media_backend().probe(path).unwrap()))
            .unwrap()
            .first_media_asset_id()
            .unwrap()
    }

    fn add_clip(&mut self, media_id: MediaAssetId, source: (u64, u64), start: u64) -> ClipId {
        self.session
            .execute(AddClip::media(
                self.track_id,
                media_id,
                seconds(source.0),
                seconds(source.1),
                seconds(start),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap()
    }

    fn set_effects(&mut self, clip_id: ClipId, effects: Vec<EffectKind>) {
        self.session
            .execute(SetSoundEffects::new(clip_id, effects))
            .unwrap();
    }

    fn play_twice_as_fast(&mut self, clip_id: ClipId, keeps_pitch: bool) {
        self.session
            .execute(SetClipSpeed::new(
                clip_id,
                PlaybackSpeed::from_fraction(2, 1).unwrap(),
            ))
            .unwrap();
        self.session
            .execute(SetSpeedKeepsPitch::new(clip_id, keeps_pitch))
            .unwrap();
    }
}

/// The edit, from 0 to 10 s:
/// - 0–2 s: the tone, an octave up (pitch shift of 12 semitones);
/// - 2–4 s: the tone's 4 s at twice the speed, its pitch following;
/// - 4–6 s: the same, keeping its pitch;
/// - 6–8 s: beeps (at 6 and 7 s) with a 0.3 s echo at half volume;
/// - 8–9 s: a low tone as it is, 9–10 s: the same through the telephone preset.
fn build_edit(folder: &Path) -> Edit {
    let tone = write_source(
        folder,
        "tone.mp4",
        BeepPattern::continuous(TONE_FREQUENCY, 0.4, TimeSpan::from_whole_seconds(4)),
    );
    let beeps = write_source(
        folder,
        "beeps.mp4",
        BeepPattern::every_second(
            BEEP_FREQUENCY,
            0.5,
            TimeSpan::from_whole_seconds(4),
            TimeSpan::from_milliseconds(100),
        ),
    );
    let low = write_source(
        folder,
        "low.mp4",
        BeepPattern::continuous(LOW_FREQUENCY, 0.4, TimeSpan::from_whole_seconds(4)),
    );
    let mut session = EditSession::new(Project::new(ProjectSettings {
        canvas_size: PictureSize {
            width_in_pixels: 160,
            height_in_pixels: 120,
        },
        frame_rate: FrameRate::FPS_25,
        ..ProjectSettings::landscape_1080p()
    }))
    .unwrap();
    let track_id = session
        .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
        .unwrap()
        .first_track_id()
        .unwrap();
    let mut edit = Edit {
        session,
        track_id,
        low_clips: Vec::new(),
    };
    let tone_id = edit.import(&tone);
    let beeps_id = edit.import(&beeps);
    let low_id = edit.import(&low);

    let shifted = edit.add_clip(tone_id, (0, 2), 0);
    edit.set_effects(
        shifted,
        vec![EffectKind::PitchShift(PitchShift { semitones: 12.0 })],
    );
    let following = edit.add_clip(tone_id, (0, 4), 2);
    edit.play_twice_as_fast(following, false);
    let keeping = edit.add_clip(tone_id, (0, 4), 4);
    edit.play_twice_as_fast(keeping, true);
    let echoed = edit.add_clip(beeps_id, (1, 3), 6);
    edit.set_effects(
        echoed,
        vec![EffectKind::Echo(Echo {
            delay_in_seconds: 0.3,
            feedback_fraction: 0.0,
            volume_fraction: 0.5,
        })],
    );
    let plain = edit.add_clip(low_id, (0, 1), 8);
    let telephone = edit.add_clip(low_id, (1, 2), 9);
    edit.set_effects(telephone, VoicePreset::Telephone.sound_effects());
    edit.low_clips = vec![plain, telephone];
    edit
}

/// Exports the project and decodes its sound, in mono.
fn export_mono_sound(project: &Project, output_path: &Path) -> Vec<f32> {
    let backend = test_media_backend();
    export_project(
        project,
        &backend,
        &ExportRequest {
            output_path: output_path.to_path_buf(),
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
    keep_export_for_inspection(output_path, "sound_effects.mp4");
    backend
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: output_path.to_path_buf(),
            source_start: Timestamp::ZERO,
            source_end: seconds(EXPORT_LENGTH_IN_SECONDS),
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: SAMPLE_RATE,
            output_samples_per_channel: (EXPORT_LENGTH_IN_SECONDS * u64::from(SAMPLE_RATE))
                as usize,
        })
        .unwrap()
        .to_mono()
}

/// How strongly `frequency` sounds in the 100 ms from `seconds`: about the
/// square of its amplitude.
fn strength_at(sound: &[f32], seconds: f32, frequency: f32) -> f32 {
    let first_sample = (seconds * SAMPLE_RATE as f32) as usize;
    tone_strength(
        &sound[first_sample..first_sample + 4_800],
        SAMPLE_RATE,
        frequency,
    )
}

#[test]
fn sound_effects_and_the_pitch_choice_are_in_the_exported_file() {
    let folder = tempfile::tempdir().unwrap();
    let edit = build_edit(folder.path());
    let sound = export_mono_sound(edit.session.project(), &folder.path().join("effects.mp4"));

    // An octave up, by the pitch shift and by the speed whose pitch follows.
    for at in [0.5, 1.5, 2.5, 3.5] {
        let (tone, octave) = (
            strength_at(&sound, at, TONE_FREQUENCY),
            strength_at(&sound, at, OCTAVE_UP),
        );
        assert!(
            octave > 5.0 * tone,
            "at {at} s: {octave} at 880 Hz, {tone} at 440 Hz"
        );
    }
    // The same speed keeping the pitch stays at 440 Hz.
    for at in [4.5, 5.5] {
        let (tone, octave) = (
            strength_at(&sound, at, TONE_FREQUENCY),
            strength_at(&sound, at, OCTAVE_UP),
        );
        assert!(
            tone > 5.0 * octave,
            "at {at} s: {tone} at 440 Hz, {octave} at 880 Hz"
        );
    }

    // The echo repeats each beep 0.3 s later at half its amplitude (a quarter
    // of its strength), then nothing.
    let beep = strength_at(&sound, 6.0, BEEP_FREQUENCY);
    let echo = strength_at(&sound, 6.3, BEEP_FREQUENCY);
    let after = strength_at(&sound, 6.6, BEEP_FREQUENCY);
    assert!(
        (0.18..0.32).contains(&(echo / beep)),
        "beep {beep}, echo {echo}"
    );
    assert!(after < 0.05 * beep, "beep {beep}, after the echo {after}");

    // The telephone preset cuts the low tone by more than 15 dB (a strength
    // 30 times smaller).
    let plain = strength_at(&sound, 8.4, LOW_FREQUENCY);
    let on_the_phone = strength_at(&sound, 9.4, LOW_FREQUENCY);
    assert!(
        on_the_phone < plain / 30.0,
        "plain {plain}, through the telephone {on_the_phone}"
    );

    // Measured for normalising, the telephone clip is quieter by as much.
    let measures = measure_clips_loudness(
        edit.session.project(),
        &test_media_backend(),
        &edit.low_clips,
        |_| true,
    )
    .unwrap();
    let plain_loudness = measures[0].integrated_loudness_in_lufs.unwrap();
    let telephone_loudness = measures[1].integrated_loudness_in_lufs.unwrap();
    assert!(
        plain_loudness - telephone_loudness > 15.0,
        "plain {plain_loudness} LUFS, through the telephone {telephone_loudness} LUFS"
    );
}
