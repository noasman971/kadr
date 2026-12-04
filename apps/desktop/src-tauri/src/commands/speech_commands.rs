//! Commands of the automatic-subtitles dialog (decision record 0057): list the
//! speech models, transcribe the project, stop, and add the cues found (one
//! undo step, refused if another project is open now, or if the sound heard
//! moved on the timeline meanwhile).

use std::sync::Arc;

use tauri::State;
use tauri::ipc::Channel;

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult};
use crate::commands::editing_commands::EditResponse;
use crate::speech_jobs::{
    SpeechModelsView, TranscribedSubtitles, TranscriptView, TranscriptionProgressView,
    TranscriptionSettings, add_transcribed_subtitles_to, speech_models, transcribe_project,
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
/// it is doing. A newer transcription, [`stop_transcription`], or the project
/// closed or replaced, ends this one with a `superseded` error. Like an edit,
/// it starts only on the project of `opening_identity`, the view the dialog
/// was opened on: Claude may have opened another project while the request
/// waited. The transcript names that opening, for the cues to go back to it.
#[tauri::command]
pub async fn transcribe_speech(
    state: State<'_, AppState>,
    settings: TranscriptionSettings,
    opening_identity: Option<u64>,
    on_progress: Channel<TranscriptionProgressView>,
) -> CommandResult<TranscriptView> {
    // The ticket is taken with the project held: a project opened next stops
    // it (`AppState::stop_analyses_of_open_project`).
    let (project, project_identity, ticket) = state.with_open_project(|open_project| {
        let (project, project_identity) =
            open_project.snapshot_of_shown_opening(opening_identity)?;
        Ok((project, project_identity, state.transcriptions.start_new()))
    })?;
    let backend = Arc::clone(&state.backend);
    tauri::async_runtime::spawn_blocking(move || {
        transcribe_project(
            &project,
            project_identity,
            backend.as_ref(),
            &settings,
            &ticket,
            |progress| {
                // The dialog may have closed meanwhile: nobody is listening then.
                let _ = on_progress.send(progress);
            },
        )
    })
    .await
    .map_err(CommandError::internal)?
}

/// Adds the cues a transcription found (one undo step), on a new subtitle
/// track or replacing those of a track over the transcribed range. Refused,
/// changing nothing, when another project is open now (`projectChanged`), or
/// when the sound heard moved since the transcription started (clips with
/// sound moved, cut, trimmed, added, removed or given another speed, or a
/// track holding some muted or unmuted, by Claude, say): the cues would be at
/// the wrong times.
#[tauri::command]
pub async fn add_transcribed_subtitles(
    state: State<'_, AppState>,
    subtitles: TranscribedSubtitles,
) -> CommandResult<EditResponse> {
    state.with_open_project(|open_project| {
        let outcome = add_transcribed_subtitles_to(open_project, &subtitles)?;
        Ok(EditResponse {
            view: open_project.view(),
            outcome,
        })
    })
}

/// Stops transcribing (the dialog closed).
#[tauri::command]
pub async fn stop_transcription(state: State<'_, AppState>) -> CommandResult<()> {
    state.transcriptions.stop_all();
    Ok(())
}
