//! The automatic subtitles' commands (decision records 0057 and 0125): list
//! the speech models, transcribe the project, stop, and add the cues found
//! (one undo step, refused if another project is open now, or if the sound
//! heard moved on the timeline meanwhile).
//!
//! The work is the desktop's (`kadr_app_backend::speech_jobs`). The phone keeps
//! its models in the app's own folder (`SpeechModels/`, see
//! [`crate::app_folders`]), downloads one only when the user agreed in the
//! sheet, and offers the fast model first: the balanced one weighs three
//! times more and takes about three times longer.

use std::sync::Arc;

use kadr_app_backend::command_error::{CommandError, CommandResult, ErrorCode};
use kadr_app_backend::editing::EditResponse;
use kadr_app_backend::speech_jobs::{
    SpeechModel, SpeechModelStore, SpeechModelsView, StartedTranscription, TranscribedSubtitles,
    TranscriptView, TranscriptionProgressView, TranscriptionSettings, add_transcribed_subtitles_to,
    speech_models_in, start_transcription_of, transcribe_project,
};
use tauri::State;
use tauri::ipc::Channel;

use crate::app_state::MobileState;

/// The model a phone offers first: the quickest to download and to run. The
/// owner's phone should confirm it (docs/android.md, "What is left").
pub const PHONE_DEFAULT_MODEL: SpeechModel = SpeechModel::Fast;

/// The speech models, their sizes and which ones are on the phone.
#[tauri::command]
pub async fn list_speech_models(state: State<'_, MobileState>) -> CommandResult<SpeechModelsView> {
    let store = model_store(&state);
    run_blocking(move || Ok(speech_models_in(&store, PHONE_DEFAULT_MODEL))).await
}

/// Transcribes the speech of the project as it is now, downloading the model
/// first if `settings` allow it. Changes nothing. `on_progress` receives what
/// it is doing. A newer transcription, [`stop_transcription`], or the project
/// closed or replaced, ends this one with a `superseded` error. It starts only
/// on the project of `opening_identity`, the view the sheet was opened on, and
/// the transcript names that opening, for the cues to go back to it.
#[tauri::command]
pub async fn transcribe_speech(
    state: State<'_, MobileState>,
    settings: TranscriptionSettings,
    opening_identity: Option<u64>,
    on_progress: Channel<TranscriptionProgressView>,
) -> CommandResult<TranscriptView> {
    // Refused on another opening; the ticket is taken with the project held,
    // so a project opened or closed next stops it (`editor_commands.rs`).
    let StartedTranscription {
        project,
        opening_identity: transcribed_opening,
        ticket,
    } = state.editor.with_open_project(|open_project| {
        start_transcription_of(open_project, opening_identity, || {
            state.transcriptions.start_new()
        })
    })?;
    let backend = Arc::clone(&state.backend);
    let store = model_store(&state);
    run_blocking(move || {
        transcribe_project(
            &project,
            transcribed_opening,
            backend.as_ref(),
            &store,
            &settings,
            &ticket,
            |progress| {
                // The sheet may have closed meanwhile: nobody is listening then.
                let _ = on_progress.send(progress);
            },
        )
    })
    .await
}

/// Adds the cues a transcription found (one undo step) on a new subtitle
/// track. Refused, changing nothing, when another project is open now
/// (`projectChanged`), or when the sound heard moved since the transcription
/// started: the cues would be at the wrong times.
#[tauri::command]
pub async fn add_transcribed_subtitles(
    state: State<'_, MobileState>,
    subtitles: TranscribedSubtitles,
) -> CommandResult<EditResponse> {
    state.editor.with_open_project(|open_project| {
        let outcome = add_transcribed_subtitles_to(open_project, &subtitles)?;
        // The preview draws the cues from now on.
        state
            .engine
            .show_project(Some(open_project.snapshot()), false);
        Ok(EditResponse {
            view: open_project.view(),
            outcome,
        })
    })
}

/// Stops transcribing (the sheet closed).
#[tauri::command]
pub async fn stop_transcription(state: State<'_, MobileState>) -> CommandResult<()> {
    state.transcriptions.stop_all();
    Ok(())
}

/// The phone's model folder.
fn model_store(state: &MobileState) -> SpeechModelStore {
    SpeechModelStore::new(state.folders.speech_models_folder())
}

/// Runs `work` off the async threads: loading a model and recognising speech
/// take seconds to minutes.
async fn run_blocking<Output: Send + 'static>(
    work: impl FnOnce() -> CommandResult<Output> + Send + 'static,
) -> CommandResult<Output> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| CommandError::new(ErrorCode::Internal, error))?
}
