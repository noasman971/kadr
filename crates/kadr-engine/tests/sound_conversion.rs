//! A sound file turned into MP3 by the platform's media backend: what it holds
//! is all there, at its place, and it can be stopped.

// Helper functions unwrap too: clippy only allows it in the tests themselves.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::cell::Cell;
use std::path::{Path, PathBuf};

use kadr_core::clip::PlaybackSpeed;
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_engine::sound_conversion::{SoundConversionError, convert_sound_to_mp3};
use kadr_media::audio_buffer::sample_index_at;
use kadr_media::test_patterns::{BeepPattern, find_beep_starts};
use kadr_media::{
    AudioBuffer, AudioSegmentRequest, MediaBackend, SoundExportSinkSettings, SoundFileFormat,
};
use support::test_media_backend;

const FREQUENCY_IN_HERTZ: f32 = 1_000.0;
const SECONDS: u64 = 6;

/// Six seconds with a beep at the start of each, as an AAC file.
fn beeps_in_aac(folder: &Path, sample_rate_in_hertz: u32) -> PathBuf {
    let path = folder.join("beeps.m4a");
    let duration = TimeSpan::from_whole_seconds(SECONDS);
    let beeps = BeepPattern::every_second(
        FREQUENCY_IN_HERTZ,
        0.5,
        duration,
        TimeSpan::from_milliseconds(100),
    );
    let mut sink = test_media_backend()
        .create_sound_export_sink(&SoundExportSinkSettings {
            output_path: path.clone(),
            audio_sample_rate_in_hertz: sample_rate_in_hertz,
            format: SoundFileFormat::AacInM4a,
        })
        .unwrap();
    sink.write_audio(&beeps.render(sample_rate_in_hertz, duration))
        .unwrap();
    sink.finish().unwrap();
    path
}

fn read_whole(path: &Path, sample_rate_in_hertz: u32) -> AudioBuffer {
    let end = Timestamp::from_whole_seconds(SECONDS);
    test_media_backend()
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: path.to_path_buf(),
            source_start: Timestamp::ZERO,
            source_end: end,
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: sample_rate_in_hertz,
            output_samples_per_channel: sample_index_at(end, sample_rate_in_hertz),
        })
        .unwrap()
}

/// Whether MP3 is written here: an FFmpeg may come without its encoder.
fn writes_mp3() -> bool {
    let capabilities = test_media_backend().export_capabilities();
    match capabilities.sound_unavailability_reason(SoundFileFormat::Mp3) {
        Some(reason) => {
            eprintln!("MP3 is not written here: {reason}");
            false
        }
        None => true,
    }
}

#[test]
fn every_beep_is_at_its_place_in_the_mp3_file() {
    if !writes_mp3() {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let source = beeps_in_aac(folder.path(), 44_100);
    let mp3 = folder.path().join("beeps.mp3");
    let mut told = Vec::new();
    convert_sound_to_mp3(
        &test_media_backend(),
        &source,
        &mp3,
        &|| true,
        &mut |fraction| told.push(fraction),
    )
    .unwrap();

    let description = test_media_backend().probe(&mp3).unwrap();
    let seconds = description.duration.unwrap().as_seconds();
    assert!((seconds - SECONDS as f64).abs() < 0.1, "{seconds} s");
    let format = description.audio_format.unwrap();
    assert_eq!(format.sample_rate_in_hertz, 44_100);

    let starts = find_beep_starts(&read_whole(&mp3, 44_100), FREQUENCY_IN_HERTZ);
    assert_eq!(starts.len() as u64, SECONDS, "{starts:?}");
    for (second, start) in starts.iter().enumerate() {
        let late = (start.as_seconds() - second as f64).abs();
        assert!(late < 0.02, "the beep of second {second} is {late} s off");
    }
    assert!(told.is_sorted() && told.len() > 5, "{told:?}");
    assert_eq!(told.last(), Some(&1.0));
}

#[test]
fn a_conversion_nobody_wants_any_more_stops() {
    if !writes_mp3() {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let source = beeps_in_aac(folder.path(), 48_000);
    let is_wanted = Cell::new(true);
    let stopped = convert_sound_to_mp3(
        &test_media_backend(),
        &source,
        &folder.path().join("beeps.mp3"),
        &|| is_wanted.get(),
        &mut |_| is_wanted.set(false),
    );
    assert!(matches!(stopped, Err(SoundConversionError::Stopped)));
}
