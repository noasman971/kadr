//! Speech recognition with a real model (decision record 0057).
//!
//! These tests need a whisper.cpp model: `KADR_SPEECH_TEST_MODEL` names one,
//! otherwise `ggml-tiny-q5_1.bin` in the speech model folder is used. Without
//! either they are skipped, unless `KADR_REQUIRE_SPEECH_MODEL` is set (as on
//! CI), which turns the skip into a failure. The spoken clip itself is checked
//! in `kadr-engine/tests/automatic_subtitles.rs`, which can decode it.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::f32::consts::TAU;
use std::path::PathBuf;

use kadr_speech::{
    RecognitionError, RecognitionSettings, SPEECH_SAMPLE_RATE_IN_HERTZ, SpeechModelStore,
    SpeechRecognizer,
};

/// The model the tests use, or `None` to skip them.
fn test_model() -> Option<PathBuf> {
    let path = std::env::var_os("KADR_SPEECH_TEST_MODEL")
        .map(PathBuf::from)
        .or_else(|| {
            SpeechModelStore::for_this_computer()
                .ok()
                .map(|store| store.folder().join("ggml-tiny-q5_1.bin"))
        })
        .filter(|path| path.is_file());
    if path.is_none() {
        assert!(
            std::env::var_os("KADR_REQUIRE_SPEECH_MODEL").is_none(),
            "KADR_REQUIRE_SPEECH_MODEL is set but there is no speech test model: \
             set KADR_SPEECH_TEST_MODEL to a whisper.cpp model file"
        );
        eprintln!("skipped: no speech test model (set KADR_SPEECH_TEST_MODEL)");
    }
    path
}

/// `seconds` of a quiet 220 Hz hum, at the rate recognition expects.
fn hum(seconds: u32) -> Vec<f32> {
    let count = (SPEECH_SAMPLE_RATE_IN_HERTZ * seconds) as usize;
    (0..count)
        .map(|index| {
            let time = index as f32 / SPEECH_SAMPLE_RATE_IN_HERTZ as f32;
            0.1 * (TAU * 220.0 * time).sin()
        })
        .collect()
}

#[test]
fn stopping_ends_recognition_without_a_result() {
    let Some(model) = test_model() else {
        return;
    };
    let recognizer = SpeechRecognizer::load(&model).unwrap();
    let settings = RecognitionSettings {
        language: Some("en".to_string()),
        maximum_characters_per_segment: 42,
        thread_count: None,
    };
    let mut asked = 0;
    let result = recognizer
        .recognize(&hum(20), &settings, |_| {
            asked += 1;
            false
        })
        .unwrap();
    assert!(result.is_none());
    assert!(asked >= 1);
}

#[test]
fn recognition_reports_progress_and_the_language_asked_for() {
    let Some(model) = test_model() else {
        return;
    };
    let recognizer = SpeechRecognizer::load(&model).unwrap();
    let settings = RecognitionSettings {
        language: Some("fr".to_string()),
        maximum_characters_per_segment: 42,
        thread_count: None,
    };
    let mut fractions = Vec::new();
    let recognition = recognizer
        .recognize(&hum(3), &settings, |fraction| {
            fractions.push(fraction);
            true
        })
        .unwrap()
        .unwrap();
    assert_eq!(recognition.language, "fr");
    assert!(
        fractions
            .iter()
            .all(|fraction| (0.0..=1.0).contains(fraction))
    );
    for segment in &recognition.segments {
        assert!(segment.start_in_milliseconds <= segment.end_in_milliseconds);
    }
}

#[test]
fn an_unknown_language_is_refused_before_recognition() {
    let Some(model) = test_model() else {
        return;
    };
    let recognizer = SpeechRecognizer::load(&model).unwrap();
    let settings = RecognitionSettings {
        language: Some("xx".to_string()),
        maximum_characters_per_segment: 42,
        thread_count: None,
    };
    let error = recognizer
        .recognize(&hum(1), &settings, |_| true)
        .unwrap_err();
    assert!(matches!(error, RecognitionError::UnknownLanguage { .. }));
}
