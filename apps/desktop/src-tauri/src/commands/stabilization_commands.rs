//! Commands of the stabilisation: measuring the camera's motion through a clip
//! in the background, and stopping it. Changing the smoothing, hiding or
//! removing a stabilisation are edit requests (`editing/stabilization_settings.rs`).

use std::sync::Arc;

use kadr_core::ids::ClipId;
use kadr_engine::{CameraPathReport, StabilizationRequest};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::stabilization_job::StabilizationEvent;
use crate::stabilization_results::add_analysis_to_project;

/// Starts measuring the camera's motion through clip `clip_id` (plus a second
/// on each side, when the file has it). When it ends, the stabilisation is
/// added to the clip, or the clip's existing one is replaced, as one undo step;
/// progress and the result come through `on_event`.
#[tauri::command]
pub async fn start_clip_stabilization(
    app: AppHandle,
    state: State<'_, AppState>,
    clip_id: ClipId,
    on_event: Channel<StabilizationEvent>,
) -> CommandResult<()> {
    let (project, project_identity) = state
        .with_open_project(|open_project| Ok((open_project.snapshot(), open_project.identity())))?;
    let request = StabilizationRequest::for_clip(&project, clip_id)?;
    let backend = Arc::clone(&state.backend);
    state.stabilization.start(
        backend,
        request,
        move |event| {
            // The window may have closed meanwhile: nobody is listening then.
            let _ = on_event.send(event);
        },
        move |report| {
            add_result(&app.state::<AppState>(), project_identity, clip_id, &report)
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

/// Adds the analysis to the project, if it is still the one it started on.
fn add_result(
    state: &AppState,
    project_identity: u64,
    clip_id: ClipId,
    report: &CameraPathReport,
) -> CommandResult<StabilizationEvent> {
    state
        .with_open_project(|open_project| {
            if open_project.identity() != project_identity {
                return Err(project_closed());
            }
            add_analysis_to_project(open_project, clip_id, report)
        })
        .map_err(|error| match error.code {
            ErrorCode::NoProjectOpen => project_closed(),
            _ => error,
        })
}

fn project_closed() -> CommandError {
    CommandError::new(
        ErrorCode::StabilizationProjectClosed,
        "the project was closed before the camera's motion was measured to the end",
    )
}
