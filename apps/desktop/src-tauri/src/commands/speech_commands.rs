//! Commands of the automatic-subtitles dialog (decision record 0057): list the
//! speech models, transcribe the project, stop, and add the cues found (one
//! undo step, refused if the sound heard moved on the timeline meanwhile).

use std::sync::Arc;

use tauri::State;
use tauri::ipc::Channel;

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult};
use crate::commands::editing_commands::EditResponse;
use crate::editing::add_transcribed_subtitles as add_cues_to_session;
use crate::speech_jobs::{
    SpeechModelsView, TranscribedSubtitles, TranscriptView, TranscriptionProgressView,
    TranscriptionSettings, check_sound_layout, speech_models, transcribe_project,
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

/// Adds the cues a transcription found (one undo step), on a new subtitle
/// track or replacing those of a track over the transcribed range. Refused,
/// changing nothing, when clips with sound were moved, cut, added or removed
/// since the transcription started (by Claude, say): the cues would be at the
/// wrong times.
#[tauri::command]
pub async fn add_transcribed_subtitles(
    state: State<'_, AppState>,
    subtitles: TranscribedSubtitles,
) -> CommandResult<EditResponse> {
    state.with_open_project(|open_project| {
        check_sound_layout(open_project.project(), &subtitles.sound_layout)?;
        let outcome = open_project.edit(|session, _| {
            add_cues_to_session(
                session,
                &subtitles.cues,
                &subtitles.language,
                subtitles.range,
                subtitles.track_id,
            )
        })?;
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
