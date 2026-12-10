//! Commands of the Sound inspector's beat row: find a clip's beats in the
//! background and keep them as markers, or stop finding them (decision record
//! 0112). Forgetting them is an edit request (`removeBeats`).

use std::sync::Arc;

use kadr_core::ids::ClipId;
use tauri::State;
use tauri::ipc::Channel;

use crate::app_state::AppState;
use crate::beat_jobs::{
    beat_analysis_of, check_found_beats_still_fit, find_beats, store_found_beats,
};
use crate::command_error::{CommandError, CommandResult};
use crate::project_view::ProjectView;

/// Finds the beats of clip `clip_id` in the project of `opening_identity` as
/// it is now, then keeps them on the clip in one undo step. Refused when
/// another project was opened meanwhile, or the clip was removed or plays
/// another file. `on_progress` receives the fraction analysed. A newer
/// detection, or [`stop_beat_detection`], ends this one with a `superseded`
/// error.
#[tauri::command]
pub async fn detect_clip_beats(
    state: State<'_, AppState>,
    clip_id: ClipId,
    opening_identity: Option<u64>,
    on_progress: Channel<f64>,
) -> CommandResult<ProjectView> {
    let (project, opening) = state.with_open_project(|open_project| {
        open_project.snapshot_of_shown_opening(opening_identity)
    })?;
    let request = beat_analysis_of(&project, clip_id)?;
    let backend = Arc::clone(&state.backend);
    let ticket = state.beat_analyses.start_new();
    let found = tauri::async_runtime::spawn_blocking(move || {
        find_beats(request, opening, backend.as_ref(), &ticket, |fraction| {
            // The inspector may have closed meanwhile: nobody is listening then.
            let _ = on_progress.send(fraction);
        })
    })
    .await
    .map_err(CommandError::internal)??;
    state.with_open_project(|open_project| {
        check_found_beats_still_fit(&found, &open_project.snapshot(), open_project.identity())?;
        open_project.edit(|session, _| store_found_beats(session, found))?;
        Ok(open_project.view())
    })
}

/// Stops finding beats (the inspector moved to another clip, or the user
/// stopped it).
#[tauri::command]
pub async fn stop_beat_detection(state: State<'_, AppState>) -> CommandResult<()> {
    state.beat_analyses.stop_all();
    Ok(())
}
