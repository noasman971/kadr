//! Automatic subtitles in the background, for the desktop's
//! automatic-subtitles dialog (decision record 0057).
//!
//! The work itself is shared with the mobile app
//! (`kadr_app_backend::speech_jobs`). The desktop keeps its models in the
//! computer's application data folder (`SpeechModelStore::for_this_computer`),
//! offers the balanced model first, and starts a transcription with its open
//! project held ([`start_transcription`]).

use kadr_core::project::Project;
use kadr_engine::automatic_subtitles::SpeechModelStore;
use kadr_media::MediaBackend;

use kadr_app_backend::speech_jobs::{SpeechModel, speech_models_in, start_transcription_of};
pub use kadr_app_backend::speech_jobs::{
    SpeechModelView, SpeechModelsView, StartedTranscription, TranscribedCue, TranscribedSubtitles,
    TranscriptView, TranscriptionProgressView, TranscriptionSettings, TranscriptionTicket,
    Transcriptions, add_transcribed_subtitles_to, check_sound_layout,
};

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult};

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
/// ([`crate::command_error::ErrorCode::ProjectChanged`]: the request may have
/// waited for the project while Claude opened another one, whose track of the
/// same id is another). No ticket is taken then: the transcription running
/// goes on.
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
        start_transcription_of(open_project, shown_opening, take_ticket)
    })
}

/// The models and whether each is on this computer; the balanced one is
/// offered first.
///
/// # Errors
///
/// When the system has no folder for application data.
pub fn speech_models() -> CommandResult<SpeechModelsView> {
    Ok(speech_models_in(&model_store()?, SpeechModel::DEFAULT))
}

/// Downloads the model if needed (and allowed) into the computer's model
/// folder, then transcribes `project` (see
/// `kadr_app_backend::speech_jobs::transcribe_project`).
///
/// # Errors
///
/// When the system has no folder for application data, or as the shared
/// function says.
pub fn transcribe_project(
    project: &Project,
    opening_identity: u64,
    backend: &dyn MediaBackend,
    settings: &TranscriptionSettings,
    ticket: &TranscriptionTicket,
    on_progress: impl FnMut(TranscriptionProgressView),
) -> CommandResult<TranscriptView> {
    kadr_app_backend::speech_jobs::transcribe_project(
        project,
        opening_identity,
        backend,
        &model_store()?,
        settings,
        ticket,
        on_progress,
    )
}

fn model_store() -> CommandResult<SpeechModelStore> {
    SpeechModelStore::for_this_computer().map_err(CommandError::internal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_error::ErrorCode;
    use crate::editing::TickRange;
    use crate::open_project::OpenProject;
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::Timestamp;
    use kadr_engine::automatic_subtitles::SoundLayout;
    use kadr_media::FfmpegBackend;

    #[test]
    fn every_model_is_listed_with_the_balanced_one_first() {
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
        let state = AppState::for_tests(folder);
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
