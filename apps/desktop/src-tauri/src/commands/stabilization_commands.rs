//! Commands of the stabilisation: measuring the camera's motion through a clip
//! in the background, and stopping it. Changing the smoothing, hiding or
//! removing a stabilisation are edit requests (`editing/stabilization_settings.rs`).
//! The work is shared with the phone (`kadr_app_backend::stabilization_job`
//! and `stabilization_results`, phase 9n).

use std::sync::Arc;

use kadr_core::ids::ClipId;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

use crate::app_state::AppState;
use crate::command_error::CommandResult;
use crate::stabilization_job::StabilizationEvent;
use crate::stabilization_results::{add_stabilization_result, prepare_stabilization};

/// Starts measuring the camera's motion through clip `clip_id` (plus a second
/// on each side, when the file has it). When it ends, the stabilisation is
/// added to the clip, or the clip's existing one is replaced, as one undo step;
/// progress and the result come through `on_event`. Like an edit, it starts
/// only on the project of `opening_identity`, the view the click was made on:
/// Claude may have opened another project while the request waited.
#[tauri::command]
pub async fn start_clip_stabilization(
    app: AppHandle,
    state: State<'_, AppState>,
    clip_id: ClipId,
    opening_identity: Option<u64>,
    on_event: Channel<StabilizationEvent>,
) -> CommandResult<()> {
    let prepared = state.with_open_project(|open_project| {
        let (project, project_identity) =
            open_project.snapshot_of_shown_opening(opening_identity)?;
        prepare_stabilization(&project, project_identity, clip_id)
    })?;
    let backend = Arc::clone(&state.backend);
    let request = prepared.request.clone();
    state.stabilization.start(
        backend,
        request,
        move |event| {
            // The window may have closed meanwhile: nobody is listening then.
            let _ = on_event.send(event);
        },
        move |report| {
            let state = app.state::<AppState>();
            let mut open_project = state.lock_open_project();
            add_stabilization_result(open_project.as_mut(), &prepared, &report)
                .unwrap_or_else(StabilizationEvent::failed)
        },
    )
}

/// Stops the running analysis, if any; nothing is added.
#[tauri::command]
pub async fn cancel_clip_stabilization(state: State<'_, AppState>) -> CommandResult<()> {
    state.stabilization.cancel();
    Ok(())
}
