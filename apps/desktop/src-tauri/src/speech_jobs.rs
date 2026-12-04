//! Automatic subtitles in the background, for the automatic-subtitles dialog
//! (decision record 0057).
//!
//! The dialog asks for a transcription of the project as it is; the model is
//! downloaded first if the user agreed. Only the latest transcription matters:
//! starting another or stopping (the dialog closed, the project closed or
//! replaced) makes the running one stop. Nothing changes in the project until
//! the dialog sends the cues back ([`TranscribedSubtitles`]), and they are
//! added only to the opening transcribed, and only if the sound heard has not
//! moved on the timeline meanwhile ([`add_transcribed_subtitles_to`]).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kadr_core::ids::TrackId;
use kadr_core::project::Project;
use kadr_core::time::{TimeRange, Timestamp};
use kadr_engine::automatic_subtitles::{
    MODEL_SOURCE_DESCRIPTION, SoundLayout, SpeechModel, SpeechModelError, SpeechModelStore,
    TimelineChangedWhileTranscribing, TranscriptionError, TranscriptionRequest, TranscriptionStage,
    transcribe_timeline,
};
use kadr_media::MediaBackend;
use serde::{Deserialize, Serialize};

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::editing::{EditOutcome, TickRange, add_transcribed_subtitles};
use crate::open_project::OpenProject;

/// The transcriptions started, so that a newer one stops an older one.
#[derive(Debug, Default)]
pub struct Transcriptions {
    latest_number: Arc<AtomicU64>,
}

impl Transcriptions {
    /// A ticket for a new transcription; every earlier one stops.
    pub fn start_new(&self) -> TranscriptionTicket {
        let number = self.latest_number.fetch_add(1, Ordering::SeqCst) + 1;
        TranscriptionTicket {
            number,
            latest_number: Arc::clone(&self.latest_number),
        }
    }

    /// Stops every transcription.
    pub fn stop_all(&self) {
        self.latest_number.fetch_add(1, Ordering::SeqCst);
    }
}

/// One transcription, wanted until a newer one starts or they are stopped.
#[derive(Debug, Clone)]
pub struct TranscriptionTicket {
    number: u64,
    latest_number: Arc<AtomicU64>,
}

impl TranscriptionTicket {
    /// Whether the transcription should go on.
    pub fn is_still_wanted(&self) -> bool {
        self.latest_number.load(Ordering::SeqCst) == self.number
    }
}

/// A transcription the dialog asked for, ready to run off the project.
#[derive(Debug)]
pub struct StartedTranscription {
    /// The project as it was when the transcription started.
    pub project: Arc<Project>,
    /// Its opening ([`OpenProject::identity`]), for the cues to go back to it.
    pub opening_identity: u64,
    /// Wanted until a newer transcription starts or the project is left.
    pub ticket: TranscriptionTicket,
}

/// Starts a transcription of the open project, asked on the view of opening
/// `shown_opening` (the dialog's): takes a snapshot of the project and a
/// ticket, both with the project held. Claude's tool calls replace the project
/// with it held too, and then stop the analyses of the project left
/// (`claude_link.rs`, [`AppState::stop_analyses_of_open_project`]): that stop
/// ends this ticket. A ticket taken once the project was let go could come
/// after the stop, and transcribe the project left for nothing.
///
/// # Errors
///
/// When no project is open, or another opening is open now
/// ([`ErrorCode::ProjectChanged`]: the request may have waited for the
/// project while Claude opened another one, whose track of the same id is
/// another). No ticket is taken then: the transcription running goes on.
pub fn start_transcription(
    state: &AppState,
    shown_opening: Option<u64>,
) -> CommandResult<StartedTranscription> {
    start_transcription_taking_ticket(state, shown_opening, || state.transcriptions.start_new())
}

/// [`start_transcription`], where `take_ticket` takes the ticket: tests check
/// that it runs with the project held.
fn start_transcription_taking_ticket(
    state: &AppState,
    shown_opening: Option<u64>,
    take_ticket: impl FnOnce() -> TranscriptionTicket,
) -> CommandResult<StartedTranscription> {
    state.with_open_project(|open_project| {
        let (project, opening_identity) = open_project.snapshot_of_shown_opening(shown_opening)?;
        Ok(StartedTranscription {
            project,
            opening_identity,
            ticket: take_ticket(),
        })
    })
}

/// A model, as the dialog lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechModelView {
    /// `"fast"`, `"balanced"` or `"accurate"`.
    pub name: &'static str,
    /// Its size, in megabytes.
    pub size_in_megabytes: u64,
    /// Whether it is on this computer.
    pub is_downloaded: bool,
}

/// What the dialog shows about models.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechModelsView {
    /// Every model, quickest first.
    pub models: Vec<SpeechModelView>,
    /// The one chosen when none is.
    pub default_model: &'static str,
    /// Where models come from, said before a download.
    pub source: &'static str,
    /// Where they are kept.
    pub folder: String,
}

/// The models and whether each is on this computer.
///
/// # Errors
///
/// When the system has no folder for application data.
pub fn speech_models() -> CommandResult<SpeechModelsView> {
    let store = model_store()?;
    Ok(SpeechModelsView {
        models: SpeechModel::ALL
            .into_iter()
            .map(|model| SpeechModelView {
                name: model.name(),
                size_in_megabytes: model.size_in_megabytes(),
                is_downloaded: store.downloaded_path(model).is_some(),
            })
            .collect(),
        default_model: SpeechModel::DEFAULT.name(),
        source: MODEL_SOURCE_DESCRIPTION,
        folder: store.folder().display().to_string(),
    })
}

/// What the dialog asks for.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionSettings {
    /// `"fast"`, `"balanced"` or `"accurate"`.
    pub model: String,
    /// `"fr"`, `"en"`…, or `None` to detect the language.
    pub language: Option<String>,
    /// The part of the timeline, or `None` for all of it.
    pub range: Option<TickRange>,
    /// The user agreed to download the model if it is missing.
    pub allow_model_download: bool,
}

/// What a transcription is doing, for the dialog's progress bar.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionProgressView {
    /// `"downloadingModel"`, `"loadingModel"`, `"mixingSound"` or
    /// `"recognisingSpeech"`.
    pub stage: &'static str,
    /// How far that stage is, from 0 to 1.
    pub fraction: f64,
}

/// One cue found, on the timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribedCue {
    /// When it appears.
    pub start_ticks: u64,
    /// When it disappears.
    pub end_ticks: u64,
    /// Its words.
    pub text: String,
}

/// What a transcription found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptView {
    /// The cues, in time order.
    pub cues: Vec<TranscribedCue>,
    /// The language spoken.
    pub language: String,
    /// The part of the timeline transcribed.
    pub range: TickRange,
    /// Where the sound heard was on the timeline ([`SoundLayout::fingerprint`]):
    /// the cues are added only if it is still there.
    pub sound_layout: String,
    /// The opening of the project transcribed ([`OpenProject::identity`]): the
    /// cues are added only to it, not to a project opened since.
    pub opening_identity: u64,
}

/// The cues of a transcription, sent back by the dialog to be added.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribedSubtitles {
    /// The cues, on the timeline.
    pub cues: Vec<TranscribedCue>,
    /// The language spoken (`"fr"`…), for the new track's name.
    pub language: String,
    /// The part of the timeline transcribed.
    pub range: TickRange,
    /// The subtitle track whose cues are replaced, or `None` for a new track.
    pub track_id: Option<TrackId>,
    /// [`TranscriptView::sound_layout`], as received.
    pub sound_layout: String,
    /// [`TranscriptView::opening_identity`], as received.
    pub opening_identity: u64,
}

/// Adds the cues of `subtitles` to `open_project`, as one undo step, on a new
/// subtitle track or in place of a track's cues over the transcribed range.
///
/// # Errors
///
/// [`ErrorCode::ProjectChanged`] when `open_project` is not the opening that
/// was transcribed (Claude opened another project, or the same file again,
/// meanwhile: its track of the same id is another track), checked first;
/// [`ErrorCode::TimelineChangedWhileTranscribing`] when its sound moved
/// ([`check_sound_layout`]); or the edit's refusal. Nothing changes then.
pub fn add_transcribed_subtitles_to(
    open_project: &mut OpenProject,
    subtitles: &TranscribedSubtitles,
) -> CommandResult<EditOutcome> {
    open_project.check_shown_opening(Some(subtitles.opening_identity))?;
    check_sound_layout(open_project.project(), &subtitles.sound_layout)?;
    open_project.edit(|session, _| {
        add_transcribed_subtitles(
            session,
            &subtitles.cues,
            &subtitles.language,
            subtitles.range,
            subtitles.track_id,
        )
    })
}

/// Checks that `project`'s sound is where the transcription heard it.
///
/// # Errors
///
/// [`ErrorCode::TimelineChangedWhileTranscribing`] when clips with sound were
/// moved, cut, trimmed, added, removed or given another speed since, or a
/// track holding some was muted or unmuted ([`SoundLayout`]): the cues would be
/// at the wrong times.
pub fn check_sound_layout(project: &Project, sound_layout: &str) -> CommandResult<()> {
    if SoundLayout::of(project).fingerprint() == sound_layout {
        Ok(())
    } else {
        Err(CommandError::new(
            ErrorCode::TimelineChangedWhileTranscribing,
            TimelineChangedWhileTranscribing,
        ))
    }
}

/// Downloads the model if needed (and allowed), then transcribes `project`, a
/// snapshot of opening `opening_identity` (sent back with the cues).
/// `on_progress` receives what it is doing.
///
/// # Errors
///
/// When the settings are wrong, the model is missing and may not be
/// downloaded ([`ErrorCode::SpeechModelMissing`]), the download or the
/// transcription fails, or a newer transcription replaced this one
/// ([`ErrorCode::Superseded`]).
pub fn transcribe_project(
    project: &Project,
    opening_identity: u64,
    backend: &dyn MediaBackend,
    settings: &TranscriptionSettings,
    ticket: &TranscriptionTicket,
    mut on_progress: impl FnMut(TranscriptionProgressView),
) -> CommandResult<TranscriptView> {
    let model = SpeechModel::from_name(&settings.model).ok_or_else(|| {
        CommandError::new(
            ErrorCode::EditRefused,
            format!("there is no speech model called \"{}\"", settings.model),
        )
    })?;
    let range = match settings.range {
        Some(range) => Some(
            TimeRange::new(
                Timestamp::from_ticks(range.start_ticks),
                Timestamp::from_ticks(range.end_ticks),
            )
            .ok_or_else(|| {
                CommandError::new(ErrorCode::EditRefused, "the range ends before it starts")
            })?,
        ),
        None => None,
    };
    let store = model_store()?;
    let superseded = || CommandError::new(ErrorCode::Superseded, "a newer transcription started");
    // What stopped downloads kept of a model in place, or of one not asked
    // for in a month, is deleted.
    store.remove_leftover_downloads();
    let model_path = match store.downloaded_path(model) {
        Some(path) => path,
        None if settings.allow_model_download => store
            .download(model, |progress| {
                on_progress(TranscriptionProgressView {
                    stage: "downloadingModel",
                    fraction: progress.fraction(),
                });
                ticket.is_still_wanted()
            })
            .map_err(command_error_for_download)?
            .ok_or_else(superseded)?,
        None => {
            return Err(CommandError::new(
                ErrorCode::SpeechModelMissing,
                format!(
                    "the {model} speech model ({} MB) is not on this computer",
                    model.size_in_megabytes()
                ),
            ));
        }
    };
    let request = TranscriptionRequest {
        model_path,
        language: settings.language.clone().filter(|code| !code.is_empty()),
        range,
        maximum_characters_per_cue: None,
    };
    let transcript = transcribe_timeline(project, backend, &request, |progress| {
        on_progress(TranscriptionProgressView {
            stage: match progress.stage {
                TranscriptionStage::LoadingModel => "loadingModel",
                TranscriptionStage::MixingSound => "mixingSound",
                TranscriptionStage::RecognisingSpeech => "recognisingSpeech",
            },
            fraction: progress.fraction,
        });
        ticket.is_still_wanted()
    })
    .map_err(command_error_for)?
    .ok_or_else(superseded)?;
    Ok(TranscriptView {
        cues: transcript
            .cues
            .iter()
            .map(|cue| TranscribedCue {
                start_ticks: cue.start.ticks(),
                end_ticks: cue.end.ticks(),
                text: cue.text.clone(),
            })
            .collect(),
        language: transcript.language,
        range: TickRange::from(transcript.range),
        sound_layout: SoundLayout::of(project).fingerprint(),
        opening_identity,
    })
}

fn model_store() -> CommandResult<SpeechModelStore> {
    SpeechModelStore::for_this_computer().map_err(CommandError::internal)
}

/// A model download's failure, for the dialog: another download of the model
/// running (Claude's, or another Kadr program's) is not a network failure.
fn command_error_for_download(error: SpeechModelError) -> CommandError {
    let code = match error {
        SpeechModelError::BeingDownloaded { .. } => ErrorCode::SpeechModelBeingDownloaded,
        _ => ErrorCode::SpeechModelNotDownloaded,
    };
    CommandError::new(code, error)
}

fn command_error_for(error: TranscriptionError) -> CommandError {
    match error {
        TranscriptionError::NothingToTranscribe { .. } => {
            CommandError::new(ErrorCode::EditRefused, error)
        }
        TranscriptionError::Media(_) => CommandError::new(ErrorCode::MediaUnreadable, error),
        TranscriptionError::Recognition(_) => {
            CommandError::new(ErrorCode::TranscriptionFailed, error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::project::ProjectSettings;
    use kadr_media::FfmpegBackend;

    #[test]
    fn a_newer_transcription_or_a_stop_ends_the_earlier_ones() {
        let transcriptions = Transcriptions::default();
        let first = transcriptions.start_new();
        assert!(first.is_still_wanted());
        let second = transcriptions.start_new();
        assert!(!first.is_still_wanted());
        transcriptions.stop_all();
        assert!(!second.is_still_wanted());
    }

    #[test]
    fn a_model_downloaded_meanwhile_by_claude_is_no_network_failure() {
        let error = command_error_for_download(SpeechModelError::BeingDownloaded {
            file_name: "ggml-small-q5_1.bin".to_string(),
        });
        assert_eq!(error.code, ErrorCode::SpeechModelBeingDownloaded);
        assert!(
            error.details.contains("already being downloaded"),
            "{error}"
        );
        let cut = command_error_for_download(SpeechModelError::Download {
            url: "ggml-small-q5_1.bin".to_string(),
            message: "connection reset".to_string(),
        });
        assert_eq!(cut.code, ErrorCode::SpeechModelNotDownloaded);
    }

    #[test]
    fn every_model_is_listed_with_its_size() {
        let view = speech_models().unwrap();
        let names: Vec<&str> = view.models.iter().map(|model| model.name).collect();
        assert_eq!(names, vec!["fast", "balanced", "accurate"]);
        assert_eq!(view.default_model, "balanced");
        assert!(view.source.contains("huggingface.co"));
    }

    #[test]
    fn cues_are_refused_once_the_sound_heard_has_moved() {
        use kadr_core::clip::AnimatableProperty;
        use kadr_core::commands::{
            AddClip, AddTrack, CreatedObjectsExt, ImportMedia, MoveClip, SetClipPropertyValue,
            TrackPosition,
        };
        use kadr_core::history::EditSession;
        use kadr_core::timeline::TrackKind;

        let backend = FfmpegBackend::new().unwrap();
        let speech = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/fixtures/speech/jfk.ogg");
        let description = backend.probe(&speech).unwrap();
        let source_end = Timestamp::ZERO + description.duration.unwrap();
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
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
        let clip_id = session
            .execute(AddClip::media(
                track_id,
                media_id,
                Timestamp::ZERO,
                source_end,
                Timestamp::from_whole_seconds(2),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        let heard = SoundLayout::of(session.project()).fingerprint();
        assert!(check_sound_layout(session.project(), &heard).is_ok());

        // A quieter clip moves no word.
        session
            .execute(SetClipPropertyValue::new(
                clip_id,
                AnimatableProperty::Volume,
                0.5,
            ))
            .unwrap();
        assert!(check_sound_layout(session.project(), &heard).is_ok());

        // Claude moves the speech while it is transcribed.
        session
            .execute(MoveClip::along_track(
                clip_id,
                Timestamp::from_whole_seconds(1),
            ))
            .unwrap();
        let error = check_sound_layout(session.project(), &heard).unwrap_err();
        assert_eq!(error.code, ErrorCode::TimelineChangedWhileTranscribing);
        assert!(error.to_string().contains("transcribe again"), "{error}");
    }

    #[test]
    fn wrong_settings_are_refused_before_anything_runs() {
        let backend = FfmpegBackend::new().unwrap();
        let project = Project::new(ProjectSettings::vertical_1080x1920());
        let ticket = Transcriptions::default().start_new();
        let settings = TranscriptionSettings {
            model: "huge".to_string(),
            language: None,
            range: None,
            allow_model_download: false,
        };
        let error =
            transcribe_project(&project, 1, &backend, &settings, &ticket, |_| {}).unwrap_err();
        assert_eq!(error.code, ErrorCode::EditRefused);
        let backwards = TranscriptionSettings {
            model: "fast".to_string(),
            range: Some(TickRange {
                start_ticks: 10,
                end_ticks: 5,
            }),
            ..settings
        };
        let error =
            transcribe_project(&project, 1, &backend, &backwards, &ticket, |_| {}).unwrap_err();
        assert_eq!(error.code, ErrorCode::EditRefused);
    }

    /// A project opened in the window, its speech on a track.
    fn project_with_speech(folder: &std::path::Path) -> OpenProject {
        use crate::editing::{EditRequest, apply_edit_request, import_media_files};

        let backend = FfmpegBackend::new().unwrap();
        let speech = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/fixtures/speech/jfk.ogg");
        let mut open_project = OpenProject::create(
            folder.join("Interview.kadr"),
            ProjectSettings::landscape_1080p(),
            false,
        )
        .unwrap();
        let media_ids = open_project
            .edit(|session, _| import_media_files(session, vec![backend.probe(&speech).unwrap()]))
            .unwrap();
        open_project
            .edit(|session, adopts| {
                apply_edit_request(
                    session,
                    adopts,
                    &EditRequest::AddMediaAtEnd {
                        media_id: media_ids[0],
                    },
                )
            })
            .unwrap();
        open_project
    }

    /// What the dialog sends back after a transcription of `open_project`:
    /// one cue, on a new track.
    fn cues_found_in(open_project: &OpenProject) -> TranscribedSubtitles {
        TranscribedSubtitles {
            cues: vec![TranscribedCue {
                start_ticks: Timestamp::from_milliseconds(400).ticks(),
                end_ticks: Timestamp::from_milliseconds(2_000).ticks(),
                text: "And so, my fellow Americans".to_string(),
            }],
            language: "en".to_string(),
            range: TickRange {
                start_ticks: 0,
                end_ticks: Timestamp::from_whole_seconds(10).ticks(),
            },
            track_id: None,
            sound_layout: SoundLayout::of(open_project.project()).fingerprint(),
            opening_identity: open_project.identity(),
        }
    }

    fn subtitle_track_count(open_project: &OpenProject) -> usize {
        open_project.project().timeline().subtitle_tracks().count()
    }

    #[test]
    fn cues_go_only_to_the_opening_transcribed() {
        let folder = tempfile::tempdir().unwrap();
        let mut first = project_with_speech(folder.path());
        let subtitles = cues_found_in(&first);

        // Claude opens the same file again while it is transcribed: the same
        // sound, but another opening, whose track of the same id is another.
        let mut reopened = OpenProject::open(first.file_path().to_path_buf(), &|_| None).unwrap();
        let error = add_transcribed_subtitles_to(&mut reopened, &subtitles).unwrap_err();
        assert_eq!(error.code, ErrorCode::ProjectChanged);
        assert_eq!(subtitle_track_count(&reopened), 0);

        // A rename keeps the opening, and the cues.
        first.rename("Interview edited").unwrap();
        let outcome = add_transcribed_subtitles_to(&mut first, &subtitles).unwrap();
        assert_eq!(outcome.created_clip_ids.len(), 1);
        assert_eq!(subtitle_track_count(&first), 1);
    }

    /// The app's state, with a new project, `Interview.kadr`, open.
    fn app_state_with_a_project(folder: &std::path::Path) -> AppState {
        let state = AppState::new(
            folder.join("configuration"),
            folder.join("projects"),
            folder.join("proxies"),
            Box::new(|_| {}),
        )
        .unwrap();
        *state.lock_open_project() = Some(new_project(folder, "Interview.kadr"));
        state
    }

    fn new_project(folder: &std::path::Path, file_name: &str) -> OpenProject {
        OpenProject::create(
            folder.join(file_name),
            ProjectSettings::landscape_1080p(),
            false,
        )
        .unwrap()
    }

    fn shown_opening(state: &AppState) -> u64 {
        state.lock_open_project().as_ref().unwrap().identity()
    }

    #[test]
    fn a_start_asked_on_another_opening_is_refused_and_stops_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let state = app_state_with_a_project(folder.path());
        let interview = shown_opening(&state);

        // The user clicks Start on the interview while Claude's open_project
        // holds the project: the start waits, then finds Claude's project.
        let waited_start = std::thread::scope(|scope| {
            let mut slot = state.lock_open_project();
            let start = scope.spawn(|| start_transcription(&state, Some(interview)));
            *slot = Some(new_project(folder.path(), "Trip.kadr"));
            drop(slot);
            state.stop_analyses_of_open_project();
            start.join().unwrap()
        });
        assert_eq!(waited_start.unwrap_err().code, ErrorCode::ProjectChanged);

        // The dialog opened on the trip transcribes it. A start still asked on
        // the interview is refused, and stops nothing.
        let trip = shown_opening(&state);
        let running = start_transcription(&state, Some(trip)).unwrap();
        assert_eq!(running.opening_identity, trip);
        let late_start = start_transcription(&state, Some(interview)).unwrap_err();
        assert_eq!(late_start.code, ErrorCode::ProjectChanged);
        assert!(
            running.ticket.is_still_wanted(),
            "a refused start stopped the transcription running"
        );
    }

    #[test]
    fn a_start_takes_its_ticket_with_the_project_held() {
        let folder = tempfile::tempdir().unwrap();
        let state = app_state_with_a_project(folder.path());
        let interview = shown_opening(&state);
        let mut ticket_taken = false;
        let started = start_transcription_taking_ticket(&state, Some(interview), || {
            // Claude's open_project waits for the project until the ticket is
            // taken, so the stop that follows it ends this transcription.
            assert!(
                matches!(
                    state.open_project.try_lock(),
                    Err(std::sync::TryLockError::WouldBlock)
                ),
                "the ticket is taken with the project let go"
            );
            ticket_taken = true;
            state.transcriptions.start_new()
        })
        .unwrap();
        assert!(ticket_taken);
        assert_eq!(started.opening_identity, interview);
        assert!(started.ticket.is_still_wanted());

        // Claude opens another project, then stops the analyses of this one.
        *state.lock_open_project() = Some(new_project(folder.path(), "Trip.kadr"));
        state.stop_analyses_of_open_project();
        assert!(!started.ticket.is_still_wanted());
    }
}
