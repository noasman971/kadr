//! Automatic subtitles on a real spoken clip (decision record 0057): eleven
//! seconds of John F. Kennedy's inaugural address (public domain,
//! `tests/fixtures/speech/jfk.ogg`), placed two seconds into the timeline.
//!
//! These tests need a whisper.cpp model: `KADR_SPEECH_TEST_MODEL` names one,
//! otherwise `ggml-tiny-q5_1.bin` in the speech model folder is used. Without
//! either they are skipped, unless `KADR_REQUIRE_SPEECH_MODEL` is set (as on
//! CI), which turns the skip into a failure.
//!
//! They read the clip with the platform's backend (decision record 0045): on a
//! phone or the emulator, `scripts/run-android-tests.ps1` copies the model and
//! the clip there and names them in `KADR_SPEECH_TEST_MODEL` and
//! `KADR_SPEECH_TEST_CLIP` (decision record 0125).

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use kadr_core::clip::AnimatableProperty;
use kadr_core::commands::{
    AddClip, AddTrack, CreatedObjectsExt, ImportMedia, MoveClip, SetClipPropertyValue,
    SetTrackMuted, TrackPosition,
};
use kadr_core::history::EditSession;
use kadr_core::media_asset::MediaAssetDescription;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::{TimeRange, TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_engine::automatic_subtitles::{
    SoundLayout, SpeechModelStore, TimelineChangedWhileTranscribing, TranscriptDestination,
    TranscriptionRequest, TranscriptionStage, add_transcript_to_project, transcribe_timeline,
};
use kadr_media::MediaBackend;

mod support;
use support::{TestMediaBackend, test_media_backend};

/// Where the clip starts on the timeline.
const CLIP_START_IN_SECONDS: u64 = 2;
/// How long the clip is, rounded up.
const CLIP_LENGTH_IN_SECONDS: u64 = 12;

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

/// The spoken clip: the repository's fixture, or the copy `KADR_SPEECH_TEST_CLIP`
/// names on a phone, where the repository is not.
fn spoken_clip() -> PathBuf {
    std::env::var_os("KADR_SPEECH_TEST_CLIP")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/speech/jfk.ogg")
        })
}

/// A landscape project with the spoken clip on a sound track, two seconds in.
fn project_with_speech(backend: &TestMediaBackend) -> Project {
    let mut session = EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
    let description = backend.probe(&spoken_clip()).unwrap();
    let source_end = Timestamp::ZERO + description.duration.unwrap();
    let media_id = session
        .execute(ImportMedia::new(description))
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
            Timestamp::ZERO,
            source_end,
            Timestamp::from_whole_seconds(CLIP_START_IN_SECONDS),
        ))
        .unwrap();
    session.into_project()
}

fn request(
    model_path: PathBuf,
    language: Option<&str>,
    range: Option<TimeRange>,
) -> TranscriptionRequest {
    TranscriptionRequest {
        model_path,
        language: language.map(str::to_string),
        range,
        maximum_characters_per_cue: None,
    }
}

/// Lower case letters and single spaces only, to compare words.
fn plain_words(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|character| {
            if character.is_alphabetic() {
                character
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Needs no model: what the check compares is the project, not the speech.
#[test]
fn cues_are_refused_once_the_sound_heard_has_moved() {
    let backend = test_media_backend();
    let project = project_with_speech(&backend);
    let heard = SoundLayout::of(&project);
    let mut session = EditSession::new(project).unwrap();
    let clip_id = session.project().timeline().clip_ids()[0];
    let track_id = session.project().timeline().track_ids()[0];

    // What moves no word: the clip's volume, a title, a subtitle track.
    session
        .execute(SetClipPropertyValue::new(
            clip_id,
            AnimatableProperty::Volume,
            0.5,
        ))
        .unwrap();
    let title_track = session
        .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
        .unwrap()
        .first_track_id()
        .unwrap();
    session
        .execute(AddClip::text(
            title_track,
            "Title",
            TimeSpan::from_whole_seconds(3),
            Timestamp::ZERO,
        ))
        .unwrap();
    session
        .execute(AddTrack::new(TrackKind::Subtitle, TrackPosition::Top))
        .unwrap();
    assert_eq!(heard.check_unchanged_in(session.project()), Ok(()));
    assert_eq!(
        heard.fingerprint(),
        SoundLayout::of(session.project()).fingerprint()
    );

    // The speech one second earlier: the cues would be a second late.
    session
        .execute(MoveClip::along_track(
            clip_id,
            Timestamp::from_whole_seconds(CLIP_START_IN_SECONDS - 1),
        ))
        .unwrap();
    assert_eq!(
        heard.check_unchanged_in(session.project()),
        Err(TimelineChangedWhileTranscribing)
    );
    assert_ne!(
        heard.fingerprint(),
        SoundLayout::of(session.project()).fingerprint()
    );
    session.undo().unwrap();
    assert_eq!(heard.check_unchanged_in(session.project()), Ok(()));

    // A muted track is not heard any more.
    session.execute(SetTrackMuted::new(track_id, true)).unwrap();
    assert!(heard.check_unchanged_in(session.project()).is_err());
}

/// Needs no model. Undo gives back the ids it took back: another file put
/// where the speech was, at the same place and length, gets the same media
/// and clip ids, and says other words.
#[test]
fn cues_are_refused_once_another_file_is_heard_with_the_same_ids() {
    let backend = test_media_backend();
    let description = backend.probe(&spoken_clip()).unwrap();
    let source_end = Timestamp::ZERO + description.duration.unwrap();
    let mut session = EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
    let track_id = session
        .execute(AddTrack::new(TrackKind::Audio, TrackPosition::Top))
        .unwrap()
        .first_track_id()
        .unwrap();
    let place_on_the_track = |session: &mut EditSession, file_path: PathBuf| {
        let media_id = session
            .execute(ImportMedia::new(MediaAssetDescription {
                file_path,
                ..description.clone()
            }))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let clip_id = session
            .execute(AddClip::media(
                track_id,
                media_id,
                Timestamp::ZERO,
                source_end,
                Timestamp::from_whole_seconds(CLIP_START_IN_SECONDS),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        (media_id, clip_id)
    };
    let first_take = place_on_the_track(&mut session, spoken_clip());
    let heard = SoundLayout::of(session.project());

    // While it is transcribed: undo both steps, and put the second take there.
    session.undo().unwrap();
    session.undo().unwrap();
    let second_take = place_on_the_track(&mut session, spoken_clip().with_file_name("take 2.ogg"));
    assert_eq!(second_take, first_take, "undo gave back the ids");
    assert_eq!(
        heard.check_unchanged_in(session.project()),
        Err(TimelineChangedWhileTranscribing)
    );
    assert_ne!(
        heard.fingerprint(),
        SoundLayout::of(session.project()).fingerprint()
    );
}

#[test]
fn the_spoken_clip_becomes_cues_where_it_is_on_the_timeline() {
    let Some(model) = test_model() else {
        return;
    };
    let backend = test_media_backend();
    let project = project_with_speech(&backend);
    let mut stages = Vec::new();
    let transcript = transcribe_timeline(
        &project,
        &backend,
        &request(model, None, None),
        |progress| {
            if stages.last() != Some(&progress.stage) {
                stages.push(progress.stage);
            }
            true
        },
    )
    .unwrap()
    .unwrap();

    assert_eq!(transcript.language, "en", "the language is detected");
    assert_eq!(
        stages,
        vec![
            TranscriptionStage::LoadingModel,
            TranscriptionStage::MixingSound,
            TranscriptionStage::RecognisingSpeech
        ]
    );
    let words = plain_words(
        &transcript
            .cues
            .iter()
            .map(|cue| cue.text.as_str())
            .collect::<Vec<_>>()
            .join(" "),
    );
    assert!(
        words.contains("ask not what your country can do for you"),
        "{words}"
    );
    let clip_start = Timestamp::from_whole_seconds(CLIP_START_IN_SECONDS);
    let clip_end = Timestamp::from_whole_seconds(CLIP_START_IN_SECONDS + CLIP_LENGTH_IN_SECONDS);
    let first_cue = transcript.cues.first().unwrap();
    // A cue keeps 100 ms of quiet before its words.
    let earliest_start = Timestamp::from_milliseconds(CLIP_START_IN_SECONDS * 1000 - 200);
    assert!(
        first_cue.start >= earliest_start
            && first_cue.start < clip_start + TimeSpan::from_whole_seconds(2),
        "the first words are said just after the clip starts, not at {}",
        first_cue.start
    );
    for pair in transcript.cues.windows(2) {
        assert!(pair[0].end <= pair[1].start, "cues do not overlap");
    }
    for cue in &transcript.cues {
        assert!(cue.start < cue.end && cue.end <= clip_end);
        assert!(cue.end.span_since(cue.start).unwrap() >= TimeSpan::from_milliseconds(500));
        assert!(
            cue.text.chars().count() <= 84 + 20,
            "cues stay short: {}",
            cue.text
        );
    }

    let mut session = EditSession::new(project).unwrap();
    let added = session
        .transaction("transcribe", |transaction| {
            add_transcript_to_project(
                transaction,
                &transcript,
                &TranscriptDestination::NewTrack {
                    track_name: None,
                    style: None,
                },
            )
        })
        .unwrap()
        .unwrap();
    assert_eq!(added.cue_ids.len(), transcript.cues.len());
    let track = session.project().require_track(added.track_id).unwrap();
    assert_eq!(track.kind, TrackKind::Subtitle);
    assert_eq!(track.name, "Transcription (en)");
    session.undo().unwrap();
    assert_eq!(session.project().timeline().subtitle_tracks().count(), 0);
}

#[test]
fn a_silent_range_gives_no_cue() {
    let Some(model) = test_model() else {
        return;
    };
    let backend = test_media_backend();
    let project = project_with_speech(&backend);
    let before_the_clip = TimeRange::new(
        Timestamp::ZERO,
        Timestamp::from_whole_seconds(CLIP_START_IN_SECONDS),
    );
    let transcript = transcribe_timeline(
        &project,
        &backend,
        &request(model, Some("en"), before_the_clip),
        |_| true,
    )
    .unwrap()
    .unwrap();
    assert!(transcript.cues.is_empty());
    assert_eq!(Some(transcript.range), before_the_clip);
}

#[test]
fn stopping_during_recognition_gives_nothing() {
    let Some(model) = test_model() else {
        return;
    };
    let backend = test_media_backend();
    let project = project_with_speech(&backend);
    let result = transcribe_timeline(
        &project,
        &backend,
        &request(model, Some("en"), None),
        |progress| progress.stage != TranscriptionStage::RecognisingSpeech,
    )
    .unwrap();
    assert!(result.is_none());
}
