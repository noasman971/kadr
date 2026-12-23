//! Tests of long clips, decoded in parts: the sound is the whole clip's, sample
//! for sample, and only what is near the range asked is decoded and kept.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use kadr_core::commands::{
    AddClip, AddTrack, CreatedObjectsExt, ImportMedia, SetSoundEffects, TrackPosition,
};
use kadr_core::effect::EffectKind;
use kadr_core::history::EditSession;
use kadr_core::media_asset::{AudioFormat, MediaAssetDescription, MediaKind};
use kadr_core::project::ProjectSettings;
use kadr_core::sound_effect::Echo;
use kadr_core::time::{TICKS_PER_SECOND, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_media::{
    AudioSegmentRequest, ExportSink, ExportSinkSettings, SoundExportSinkSettings, SoundFileFormat,
    VideoFrameSource,
};

use super::*;
use crate::export::ExportCancellation;
use crate::export::audio_mixer::mix_timeline_sound;
use crate::test_media::test_media_backend;

const PROJECT_RATE: usize = 48_000;
const FILE_LENGTH_IN_SECONDS: u64 = 23;

/// How loud the noise of a test file in `format` is, and how far apart two
/// readings of the same sample may be. An AAC encoder may keep only the level of
/// a noisy band, for which the decoder draws other noise after each jump
/// (`sound_parts.rs`): AAC gets no noise of its own, and room for the little drawn
/// in the bands without sound. A part one sample off would be 0.015 apart.
fn noise_level_and_tolerance_for(format: SoundFileFormat) -> (f32, f32) {
    match format {
        SoundFileFormat::AacInM4a => (0.0, 0.001),
        SoundFileFormat::Wav | SoundFileFormat::Mp3 => (0.2, 0.0),
    }
}

/// A tone rising from 300 Hz to 3 750 Hz under noise: any gap, shift or jump
/// shows.
fn rising_tone_and_noise(sample_rate: u32, frame_count: usize, noise_level: f32) -> AudioBuffer {
    let mut noise_state = 0x2545_F491_u32;
    let samples = (0..frame_count)
        .flat_map(|frame| {
            noise_state ^= noise_state << 13;
            noise_state ^= noise_state >> 17;
            noise_state ^= noise_state << 5;
            let noise = (noise_state as f32 / u32::MAX as f32 - 0.5) * noise_level;
            let time = frame as f64 / f64::from(sample_rate);
            let phase = std::f64::consts::TAU * (300.0 * time + 75.0 * time * time);
            let tone = phase.sin() as f32 * 0.4;
            [tone + noise, tone - noise]
        })
        .collect();
    AudioBuffer::from_interleaved_stereo(sample_rate, samples)
}

/// A file of [`rising_tone_and_noise`], or `None` when this backend cannot write
/// it.
fn write_long_sound(
    backend: &dyn MediaBackend,
    directory: &Path,
    format: SoundFileFormat,
    sample_rate: u32,
) -> Option<PathBuf> {
    if backend
        .export_capabilities()
        .sound_unavailability_reason(format)
        .is_some()
    {
        return None;
    }
    let output_path = directory.join(format!("{format:?}-{sample_rate}.sound"));
    let mut sink = backend
        .create_sound_export_sink(&SoundExportSinkSettings {
            output_path: output_path.clone(),
            audio_sample_rate_in_hertz: sample_rate,
            format,
        })
        .unwrap();
    let frame_count = (u64::from(sample_rate) * FILE_LENGTH_IN_SECONDS) as usize;
    let (noise_level, _) = noise_level_and_tolerance_for(format);
    let sound = rising_tone_and_noise(sample_rate, frame_count, noise_level);
    sink.write_audio(&sound).unwrap();
    sink.finish().unwrap();
    Some(output_path)
}

/// A project playing the described sound from `source_start` to `source_end`,
/// from the timeline's start, once on each of `track_count` tracks.
fn project_playing(
    description: &MediaAssetDescription,
    source_start: Timestamp,
    source_end: Timestamp,
    track_count: usize,
) -> Project {
    let mut session = EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
    for _ in 0..track_count {
        let media_id = session
            .execute(ImportMedia::new(description.clone()))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Audio, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        session
            .execute(AddClip::media(
                track_id,
                media_id,
                source_start,
                source_end,
                Timestamp::ZERO,
            ))
            .unwrap();
    }
    session.into_project()
}

fn sound_description(file_path: PathBuf, seconds: u64) -> MediaAssetDescription {
    MediaAssetDescription {
        file_path,
        display_name: "a long sound".to_string(),
        kind: MediaKind::Audio,
        duration: Some(TimeSpan::from_whole_seconds(seconds)),
        picture_size: None,
        frame_rate: None,
        audio_format: Some(AudioFormat {
            sample_rate_in_hertz: PROJECT_RATE as u32,
            channel_count: 2,
        }),
    }
}

/// The timeline mixed `chunk_length` samples at a time, from `first_sample`.
fn heard_in_chunks(
    mixer: &mut TimelineSoundMixer,
    project: &Project,
    backend: &dyn MediaBackend,
    samples: std::ops::Range<usize>,
    chunk_length: usize,
) -> Vec<f32> {
    let mut heard = Vec::new();
    let mut first_sample = samples.start;
    while first_sample < samples.end {
        let count = chunk_length.min(samples.end - first_sample);
        let chunk = mixer
            .mix_range(project, backend, first_sample, count)
            .unwrap();
        heard.extend_from_slice(chunk.interleaved_samples());
        first_sample += count;
    }
    heard
}

/// The largest difference between two sounds, and the sample it is at.
fn largest_difference(first: &[f32], second: &[f32]) -> (f32, usize) {
    assert_eq!(first.len(), second.len());
    first
        .iter()
        .zip(second)
        .enumerate()
        .map(|(index, (first, second))| ((first - second).abs(), index / 2))
        .fold((0.0, 0), |largest, difference| {
            if difference.0 > largest.0 {
                difference
            } else {
                largest
            }
        })
}

#[test]
fn a_long_clip_played_in_parts_is_the_export_sample_for_sample() {
    let directory = tempfile::tempdir().unwrap();
    let backend = test_media_backend();
    // A third of a second is a whole number of samples at no rate here but
    // 48 kHz, and of microseconds at none.
    let third_of_a_second = Timestamp::from_ticks(TICKS_PER_SECOND / 3);
    let odd_end = Timestamp::from_ticks(TICKS_PER_SECOND * 22 + TICKS_PER_SECOND / 7);
    let sounds = [
        (SoundFileFormat::Wav, 44_100),
        (SoundFileFormat::Wav, 48_000),
        (SoundFileFormat::Wav, 22_050),
        (SoundFileFormat::Mp3, 44_100),
        (SoundFileFormat::AacInM4a, 44_100),
        (SoundFileFormat::AacInM4a, 48_000),
    ];
    for (format, sample_rate) in sounds {
        let Some(file) = write_long_sound(&backend, directory.path(), format, sample_rate) else {
            continue;
        };
        let description = backend.probe(&file).unwrap();
        let project = project_playing(&description, third_of_a_second, odd_end, 1);
        let export = mix_timeline_sound(&project, &backend, &ExportCancellation::new()).unwrap();

        let mut mixer = TimelineSoundMixer::new();
        let playback = heard_in_chunks(
            &mut mixer,
            &project,
            &backend,
            0..export.samples_per_channel(),
            47_999,
        );

        assert_eq!(mixer.clip_sounds.len(), 3, "the clip was cut in parts");
        let (difference, sample) = largest_difference(&playback, export.interleaved_samples());
        let (_, tolerance) = noise_level_and_tolerance_for(format);
        assert!(
            difference <= tolerance,
            "{format:?} at {sample_rate} Hz: {difference} apart at sample {sample}"
        );
    }
}

/// A sound that never ends, made from the time asked: `sample_at` gives the
/// value at a sample of the source, for the n-th request.
struct SyntheticSound<SampleAt> {
    sample_at: SampleAt,
    requests: Mutex<Vec<AudioSegmentRequest>>,
}

impl<SampleAt: Fn(usize, usize) -> f32 + Send + Sync> SyntheticSound<SampleAt> {
    fn new(sample_at: SampleAt) -> Self {
        Self {
            sample_at,
            requests: Mutex::new(Vec::new()),
        }
    }

    /// The seconds of source each request decoded, since the last call.
    fn take_decoded_seconds(&self) -> Vec<(u64, u64)> {
        let second = TimeSpan::from_whole_seconds(1).ticks();
        self.requests
            .lock()
            .unwrap()
            .drain(..)
            .map(|request| {
                (
                    request.source_start.ticks() / second,
                    request.source_end.ticks() / second,
                )
            })
            .collect()
    }
}

impl<SampleAt: Fn(usize, usize) -> f32 + Send + Sync> MediaBackend for SyntheticSound<SampleAt> {
    fn probe(&self, _: &Path) -> Result<MediaAssetDescription, MediaError> {
        unreachable!("the project is described by hand")
    }

    fn open_video_source(&self, _: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
        unreachable!("sound only")
    }

    fn decode_audio_segment(
        &self,
        request: &AudioSegmentRequest,
    ) -> Result<AudioBuffer, MediaError> {
        let request_index = {
            let mut requests = self.requests.lock().unwrap();
            requests.push(request.clone());
            requests.len() - 1
        };
        let rate = request.output_sample_rate_in_hertz;
        let first = sample_index_at(request.source_start, rate);
        let samples = (first..first + request.output_samples_per_channel)
            .flat_map(|sample| [(self.sample_at)(request_index, sample); 2])
            .collect();
        Ok(AudioBuffer::from_interleaved_stereo(rate, samples))
    }

    fn create_export_sink(
        &self,
        _: &ExportSinkSettings,
    ) -> Result<Box<dyn ExportSink>, MediaError> {
        unreachable!("nothing is exported")
    }
}

/// A value of its own for each sample of the source.
fn sample_number(_: usize, sample: usize) -> f32 {
    (sample % 7_919) as f32 / 7_919.0
}

fn hour_long_project(track_count: usize) -> Project {
    project_playing(
        &sound_description("an-hour.m4a".into(), 3_600),
        Timestamp::ZERO,
        Timestamp::from_whole_seconds(3_600),
        track_count,
    )
}

#[test]
fn playing_from_the_middle_of_an_hour_decodes_only_what_is_around() {
    let backend = SyntheticSound::new(sample_number);
    let project = hour_long_project(1);
    let mut mixer = TimelineSoundMixer::new();
    let start = 1_825 * PROJECT_RATE;

    let heard = heard_in_chunks(
        &mut mixer,
        &project,
        &backend,
        start..start + PROJECT_RATE,
        PROJECT_RATE,
    );
    assert_eq!(backend.take_decoded_seconds(), [(1_819, 1_830)]);
    for (index, sample) in heard.iter().step_by(2).enumerate() {
        assert_eq!(*sample, sample_number(0, start + index));
    }

    // Four seconds later the next part is needed, and it alone.
    heard_in_chunks(
        &mut mixer,
        &project,
        &backend,
        start + PROJECT_RATE..start + 8 * PROJECT_RATE,
        PROJECT_RATE,
    );
    assert_eq!(backend.take_decoded_seconds(), [(1_829, 1_840)]);

    // Playing the same again decodes nothing.
    heard_in_chunks(
        &mut mixer,
        &project,
        &backend,
        start..start + 8 * PROJECT_RATE,
        PROJECT_RATE,
    );
    assert!(backend.take_decoded_seconds().is_empty());
}

#[test]
fn an_hour_of_sound_never_fills_more_than_the_limit() {
    let backend = SyntheticSound::new(sample_number);
    let project = hour_long_project(1);
    let mut mixer = TimelineSoundMixer::new();
    let mut most_kept = 0;
    for second in (0..3_600).step_by(5) {
        let heard = mixer
            .mix_range(&project, &backend, second * PROJECT_RATE, PROJECT_RATE)
            .unwrap();
        assert_eq!(
            heard.interleaved_samples()[0],
            sample_number(0, second * PROJECT_RATE)
        );
        let kept = mixer
            .clip_sounds
            .iter()
            .map(CachedClipSound::kept_samples_per_channel)
            .sum();
        most_kept = most_kept.max(kept);
    }
    assert!(
        most_kept <= MAXIMUM_CACHED_SAMPLES_PER_CHANNEL,
        "{most_kept} samples per channel kept"
    );
    assert_eq!(backend.take_decoded_seconds().len(), 360, "once each part");
}

#[test]
fn clips_heard_together_are_decoded_once_even_beyond_the_limit() {
    let backend = SyntheticSound::new(sample_number);
    let project = hour_long_project(3);
    let mut mixer = TimelineSoundMixer {
        maximum_cached_samples_per_channel: Some(PROJECT_RATE),
        ..TimelineSoundMixer::new()
    };
    heard_in_chunks(
        &mut mixer,
        &project,
        &backend,
        0..8 * PROJECT_RATE,
        PROJECT_RATE,
    );
    // The three tracks play the same file: one sound is enough.
    assert_eq!(backend.take_decoded_seconds().len(), 1);

    // The echo needs the whole minute, the other clip a new part every ten
    // seconds: whichever is mixed first, no part pushes the minute out.
    for (echoing_track, first_decoded) in [(0, [(0, 60), (0, 10)]), (1, [(0, 10), (0, 60)])] {
        let mut mixer = TimelineSoundMixer {
            maximum_cached_samples_per_channel: Some(PROJECT_RATE),
            ..TimelineSoundMixer::new()
        };
        let short_echo = project_playing(
            &sound_description("a-minute.m4a".into(), 60),
            Timestamp::ZERO,
            Timestamp::from_whole_seconds(60),
            2,
        );
        let mut session = EditSession::new(short_echo).unwrap();
        let echoing_clip = session.project().timeline().clip_ids()[echoing_track];
        session
            .execute(SetSoundEffects::new(
                echoing_clip,
                vec![EffectKind::Echo(Echo::DEFAULT)],
            ))
            .unwrap();
        heard_in_chunks(
            &mut mixer,
            session.project(),
            &backend,
            0..35 * PROJECT_RATE,
            PROJECT_RATE,
        );
        let mut expected = first_decoded.to_vec();
        expected.extend([(9, 20), (19, 30), (29, 40)]);
        assert_eq!(
            backend.take_decoded_seconds(),
            expected,
            "the echo on track {echoing_track}"
        );
    }
}

#[test]
fn two_parts_still_meet_without_a_click_beyond_the_limit() {
    // Each part comes at a level of its own: without the fade, a step of 0.25.
    let backend = SyntheticSound::new(|request, _| request as f32 * 0.25);
    let project = hour_long_project(1);
    let mut mixer = TimelineSoundMixer {
        maximum_cached_samples_per_channel: Some(PROJECT_RATE),
        ..TimelineSoundMixer::new()
    };
    let heard = heard_in_chunks(
        &mut mixer,
        &project,
        &backend,
        9 * PROJECT_RATE..11 * PROJECT_RATE,
        PROJECT_RATE,
    );
    assert_eq!(backend.take_decoded_seconds(), [(0, 10), (9, 20)]);
    let largest_step = heard
        .iter()
        .step_by(2)
        .zip(heard.iter().step_by(2).skip(1))
        .map(|(sample, next)| (next - sample).abs())
        .fold(0.0, f32::max);
    assert!(largest_step < 0.001, "a step of {largest_step}");
}

#[test]
fn parts_the_decoder_places_a_little_apart_meet_without_a_click() {
    // Each request comes 0 to 40 samples early, as from a container that
    // rounds its times to the millisecond.
    let quiet_tone = |request: usize, sample: usize| {
        let shifted = sample + request * 40 % 47;
        (std::f64::consts::TAU * 440.0 * shifted as f64 / PROJECT_RATE as f64).sin() as f32 * 0.5
    };
    let backend = SyntheticSound::new(quiet_tone);
    let project = hour_long_project(1);
    let heard = heard_in_chunks(
        &mut TimelineSoundMixer::new(),
        &project,
        &backend,
        0..65 * PROJECT_RATE,
        7_919,
    );
    let steepest_slope = (std::f64::consts::TAU * 440.0 / PROJECT_RATE as f64 * 0.5) as f32;
    let left: Vec<f32> = heard.iter().step_by(2).copied().collect();
    for (index, pair) in left.windows(2).enumerate() {
        // The fade adds at most the two sounds' distance over its length.
        assert!(
            (pair[1] - pair[0]).abs() <= steepest_slope + 1.0 / 480.0,
            "a click at sample {index}: {pair:?}"
        );
    }
}

#[test]
fn what_is_heard_next_can_be_made_ahead() {
    let backend = SyntheticSound::new(sample_number);
    let project = hour_long_project(1);
    let mut mixer = TimelineSoundMixer::new();
    let at = |second: usize| second * PROJECT_RATE;
    mixer
        .mix_range(&project, &backend, at(3), PROJECT_RATE)
        .unwrap();
    backend.take_decoded_seconds();

    // Within the part being played: nothing to make.
    assert!(mixer.sounds_to_prepare(&project, at(4), at(5)).is_empty());
    let ahead = mixer.sounds_to_prepare(&project, at(6), at(5));
    assert_eq!(ahead.len(), 1);
    for sound in ahead {
        mixer.keep(sound.make(&backend).unwrap());
    }
    assert_eq!(backend.take_decoded_seconds(), [(9, 20)]);
    let heard = heard_in_chunks(&mut mixer, &project, &backend, at(4)..at(20), PROJECT_RATE);
    assert!(backend.take_decoded_seconds().is_empty());
    assert_eq!(heard[at(15) * 2], sample_number(0, at(19)));
}

#[test]
fn reading_from_start_to_end_keeps_one_part_at_a_time() {
    let backend = SyntheticSound::new(sample_number);
    let project = hour_long_project(1);
    let mut mixer = TimelineSoundMixer::without_cache_limit();
    let sample_rate = 16_000;
    let chunk = 30 * sample_rate;
    for index in 0..120 {
        let first_sample = index * chunk;
        let heard = mixer
            .mix_range_at_sample_rate(&project, &backend, sample_rate as u32, first_sample, chunk)
            .unwrap();
        assert_eq!(
            heard.interleaved_samples()[0],
            sample_number(0, first_sample)
        );
        mixer.forget_sounds_ending_before(&project, sample_rate as u32, first_sample + chunk);
        assert!(mixer.clip_sounds.len() <= 1, "after chunk {index}");
    }
    assert_eq!(backend.take_decoded_seconds().len(), 60);
}
