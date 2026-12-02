//! Commands of the automatic-subtitles dialog (decision record 0057): list the
//! speech models, transcribe the project, or stop. Adding the cues found is an
//! edit (`addTranscribedSubtitles`).

use std::sync::Arc;

use tauri::State;
use tauri::ipc::Channel;

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult};
use crate::speech_jobs::{
    SpeechModelsView, TranscriptView, TranscriptionProgressView, TranscriptionSettings,
    speech_models, transcribe_project,
};

/// The speech models, their sizes and which ones are on this computer.
#[tauri::command]
pub async fn list_speech_models() -> CommandResult<SpeechModelsView> {
    tauri::async_runtime::spawn_blocking(speech_models)
        .await
        .map_err(CommandError::internal)?
}

/// Transcribes the speech of the project as it is now, downloading the model
/// first if `settings` allow it. Changes nothing. `on_progress` receives what
/// it is doing. A newer transcription, or [`stop_transcription`], ends this one
/// with a `superseded` error.
#[tauri::command]
pub async fn transcribe_speech(
    state: State<'_, AppState>,
    settings: TranscriptionSettings,
    on_progress: Channel<TranscriptionProgressView>,
) -> CommandResult<TranscriptView> {
    let project = state.with_open_project(|open_project| Ok(open_project.snapshot()))?;
    let backend = Arc::clone(&state.backend);
    let ticket = state.transcriptions.start_new();
    tauri::async_runtime::spawn_blocking(move || {
        transcribe_project(&project, backend.as_ref(), &settings, &ticket, |progress| {
            // The dialog may have closed meanwhile: nobody is listening then.
            let _ = on_progress.send(progress);
        })
    })
    .await
    .map_err(CommandError::internal)?
}

/// Stops transcribing (the dialog closed).
#[tauri::command]
pub async fn stop_transcription(state: State<'_, AppState>) -> CommandResult<()> {
    state.transcriptions.stop_all();
    Ok(())
}
