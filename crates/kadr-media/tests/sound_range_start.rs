//! A range of a file's sound starts on the sample asked, wherever it is in the
//! file: it is the same range of the whole sound. A compressed sound cannot be
//! decoded from any place at once, and what the decoder does not give after a
//! jump must neither be missing nor make the range come early.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use kadr_core::clip::PlaybackSpeed;
use kadr_core::time::Timestamp;
use kadr_media::{
    AudioBuffer, AudioSegmentRequest, FfmpegBackend, MediaBackend, SoundExportSinkSettings,
    SoundFileFormat,
};

const FILE_LENGTH_IN_MILLISECONDS: u64 = 5_000;
const RANGE_LENGTH_IN_MILLISECONDS: u64 = 1_000;
/// Where the ranges start: whole samples at every rate here. Half of them are
/// closer to the file's start than what is decoded before a range (500 ms). None
/// reaches the file's end, where the tone stops short: a click, full of noise.
const RANGE_STARTS_IN_MILLISECONDS: [u64; 8] = [10, 130, 490, 500, 510, 1_000, 2_350, 3_700];
/// The rates of the files: a video's, a CD's and a voice recording's, whose
/// AAC frames last three times longer.
const SAMPLE_RATES: [u32; 3] = [48_000, 44_100, 16_000];
/// The most a sample may differ between two readings: an AAC decoder draws other
/// noise after each jump, which is hardly any in the tone used here. A range one
/// sample off would be 0.015 apart, even where the tone is the lowest.
const LARGEST_DIFFERENCE: f32 = 0.001;
/// The same, on average, for a sound played faster: the time stretch chooses where
/// to cut by comparing sounds, so a tiny difference may change its choice.
const LARGEST_MEAN_DIFFERENCE_WHEN_STRETCHED: f32 = 0.01;
/// The furthest shift looked for when a range is not in its place.
const LONGEST_SHIFT_IN_SAMPLES: usize = 5_000;
/// Samples per channel compared to find that shift.
const SAMPLES_COMPARED_FOR_A_SHIFT: usize = 2_000;

fn backend() -> FfmpegBackend {
    FfmpegBackend::new().unwrap()
}

/// A tone rising from 300 to 2 800 Hz: no moment of it is like another, so any
/// shift shows. It has no noise on purpose: AAC may keep only the level of a noisy
/// band, for which the decoder then draws other noise after each jump.
fn rising_tone(sample_rate: u32) -> AudioBuffer {
    let samples = (0..samples_in(FILE_LENGTH_IN_MILLISECONDS, sample_rate))
        .flat_map(|frame| {
            let time = frame as f64 / f64::from(sample_rate);
            let phase = std::f64::consts::TAU * (300.0 * time + 250.0 * time * time);
            [phase.sin() as f32 * 0.4, phase.cos() as f32 * 0.4]
        })
        .collect();
    AudioBuffer::from_interleaved_stereo(sample_rate, samples)
}

/// Writes `sound` alone, or returns `None` when this FFmpeg cannot.
fn write_sound_file(
    directory: &Path,
    format: SoundFileFormat,
    sound: &AudioBuffer,
) -> Option<PathBuf> {
    if let Some(reason) = backend()
        .export_capabilities()
        .sound_unavailability_reason(format)
    {
        eprintln!("{format:?} skipped: {reason}");
        return None;
    }
    let sample_rate = sound.sample_rate_in_hertz();
    let output_path = directory.join(format!("{sample_rate}.{}", format.file_extension()));
    let mut sink = backend()
        .create_sound_export_sink(&SoundExportSinkSettings {
            output_path: output_path.clone(),
            audio_sample_rate_in_hertz: sample_rate,
            format,
        })
        .unwrap();
    sink.write_audio(sound).unwrap();
    sink.finish().unwrap();
    Some(output_path)
}

fn samples_in(milliseconds: u64, sample_rate: u32) -> usize {
    (milliseconds * u64::from(sample_rate) / 1_000) as usize
}

/// The whole sound of a test file, interleaved.
fn read_whole_sound(file_path: &Path, sample_rate: u32) -> Vec<f32> {
    read_sound(
        file_path,
        0,
        FILE_LENGTH_IN_MILLISECONDS,
        PlaybackSpeed::NORMAL,
        sample_rate,
    )
}

/// The second of a test file's sound from `start`, at `speed`.
fn read_range(
    file_path: &Path,
    start_in_milliseconds: u64,
    speed: PlaybackSpeed,
    sample_rate: u32,
) -> Vec<f32> {
    let end = start_in_milliseconds + RANGE_LENGTH_IN_MILLISECONDS;
    read_sound(file_path, start_in_milliseconds, end, speed, sample_rate)
}

/// The interleaved samples of `file_path` from `start` to `end`, at `speed`.
fn read_sound(
    file_path: &Path,
    start_in_milliseconds: u64,
    end_in_milliseconds: u64,
    speed: PlaybackSpeed,
    sample_rate: u32,
) -> Vec<f32> {
    let samples = samples_in(end_in_milliseconds - start_in_milliseconds, sample_rate) as f64;
    backend()
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: file_path.to_path_buf(),
            source_start: Timestamp::from_milliseconds(start_in_milliseconds),
            source_end: Timestamp::from_milliseconds(end_in_milliseconds),
            speed,
            output_sample_rate_in_hertz: sample_rate,
            output_samples_per_channel: (samples / speed.as_multiplier()) as usize,
        })
        .unwrap()
        .interleaved_samples()
        .to_vec()
}

/// The largest difference between the samples of two sounds.
fn largest_difference(first: &[f32], second: &[f32]) -> f32 {
    first
        .iter()
        .zip(second)
        .map(|(first, second)| (first - second).abs())
        .fold(0.0, f32::max)
}

/// The mean difference between the samples of two sounds.
fn mean_difference(first: &[f32], second: &[f32]) -> f32 {
    let total: f32 = first
        .iter()
        .zip(second)
        .map(|(first, second)| (first - second).abs())
        .sum();
    total / first.len().min(second.len()).max(1) as f32
}

/// How many samples before its place `range` is, which should start at
/// `start_sample` of `whole`: the shift that makes them the most alike.
fn samples_early(range: &[f32], whole: &[f32], start_sample: usize) -> usize {
    // From the middle of the range: its start may be wrong in itself.
    let middle_sample = range.len() / 4;
    let compared = &range[middle_sample * 2..][..SAMPLES_COMPARED_FOR_A_SHIFT * 2];
    let place = start_sample + middle_sample;
    (0..LONGEST_SHIFT_IN_SAMPLES)
        .filter_map(|shift| Some((shift, whole.get((place + shift) * 2..)?)))
        .map(|(shift, from_there)| (shift, mean_difference(compared, from_there)))
        .min_by(|first, second| first.1.total_cmp(&second.1))
        .map_or(0, |(shift, _)| shift)
}

/// Checks that every range of the sounds in `format`, at each of the
/// [`SAMPLE_RATES`], is the same range of its whole sound.
fn check_ranges_of(format: SoundFileFormat) {
    let directory = tempfile::tempdir().unwrap();
    let mut problems = Vec::new();
    for sample_rate in SAMPLE_RATES {
        let Some(file) = write_sound_file(directory.path(), format, &rising_tone(sample_rate))
        else {
            continue;
        };
        let whole = read_whole_sound(&file, sample_rate);
        for start in RANGE_STARTS_IN_MILLISECONDS {
            let range = read_range(&file, start, PlaybackSpeed::NORMAL, sample_rate);
            let first_sample = samples_in(start, sample_rate);
            let expected = &whole[first_sample * 2..][..range.len()];
            let difference = largest_difference(&range, expected);
            if difference > LARGEST_DIFFERENCE {
                problems.push(format!(
                    "at {sample_rate} Hz, from {start} ms: {} samples early, {difference} apart",
                    samples_early(&range, &whole, first_sample),
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{format:?}:\n{}", problems.join("\n"));
}

#[test]
fn a_range_of_an_aac_file_is_that_range_of_the_whole_sound() {
    check_ranges_of(SoundFileFormat::AacInM4a);
}

#[test]
fn a_range_of_an_mp3_file_is_that_range_of_the_whole_sound() {
    check_ranges_of(SoundFileFormat::Mp3);
}

#[test]
fn a_range_played_faster_starts_on_time_too() {
    let directory = tempfile::tempdir().unwrap();
    let sample_rate = 48_000;
    let compressed = write_sound_file(
        directory.path(),
        SoundFileFormat::AacInM4a,
        &rising_tone(sample_rate),
    )
    .unwrap();
    // The same sound uncompressed, which is read from any sample at once.
    let whole = read_whole_sound(&compressed, sample_rate);
    let uncompressed = write_sound_file(
        directory.path(),
        SoundFileFormat::Wav,
        &AudioBuffer::from_interleaved_stereo(sample_rate, whole),
    )
    .unwrap();
    let speed = PlaybackSpeed::from_fraction(3, 2).unwrap();
    for start in RANGE_STARTS_IN_MILLISECONDS {
        let range = read_range(&compressed, start, speed, sample_rate);
        let expected = read_range(&uncompressed, start, speed, sample_rate);
        let difference = mean_difference(&range, &expected);
        assert!(
            difference <= LARGEST_MEAN_DIFFERENCE_WHEN_STRETCHED,
            "from {start} ms: {difference} apart"
        );
    }
}
