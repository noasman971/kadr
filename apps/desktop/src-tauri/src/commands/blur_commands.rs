//! Commands of the blur tool: what to draw on the preview, and following a box
//! drawn there through the clip, for a new blur or to correct one.

use std::sync::Arc;

use kadr_core::ids::{ClipId, EffectId};
use kadr_core::time::Timestamp;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

use crate::app_state::AppState;
use crate::blur_overlay::{ClipOverlay, SourceRegion, clip_overlay_at};
use crate::blur_results::{add_tracking_result, prepare_region_tracking};
use crate::command_error::CommandResult;
use crate::editing::BlurShapeChoice;
use crate::tracking_job::{TrackingEvent, TrackingStarted};

/// Where clip `clip_id`'s picture is on the canvas at `time_ticks`, and its
/// blurs' boxes then; `None` when the clip shows no picture at that time.
#[tauri::command]
pub async fn get_clip_overlay(
    state: State<'_, AppState>,
    clip_id: ClipId,
    time_ticks: u64,
) -> CommandResult<Option<ClipOverlay>> {
    let project = state.with_open_project(|open_project| Ok(open_project.snapshot()))?;
    clip_overlay_at(&project, clip_id, Timestamp::from_ticks(time_ticks))
}

/// Starts following `region` (drawn on clip `clip_id` at `time_ticks`, in the
/// source video's pixels) through the clip. Without `effect_id`, a new tracked
/// blur of `shape` is added when it ends; with it, that blur is corrected from
/// the redrawn box (only up to its neighbouring anchors). Either is one undo
/// step; progress and the result come through `on_event`. Like an edit, it
/// starts only on the project of `opening_identity`, the view the box was
/// drawn on: Claude may have opened another project while the request waited.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // The arguments are the front end's, by name.
pub async fn start_region_tracking(
    app: AppHandle,
    state: State<'_, AppState>,
    clip_id: ClipId,
    time_ticks: u64,
    region: SourceRegion,
    shape: BlurShapeChoice,
    effect_id: Option<EffectId>,
    opening_identity: Option<u64>,
    on_event: Channel<TrackingEvent>,
) -> CommandResult<TrackingStarted> {
    let prepared = state.with_open_project(|open_project| {
        let (project, project_identity) =
            open_project.snapshot_of_shown_opening(opening_identity)?;
        prepare_region_tracking(
            &project,
            project_identity,
            clip_id,
            Timestamp::from_ticks(time_ticks),
            region,
            shape,
            effect_id,
        )
    })?;
    let backend = Arc::clone(&state.backend);
    let request = prepared.request.clone();
    state.tracking.start(
        backend,
        request,
        move |event| {
            // The window may have closed meanwhile: nobody is listening then.
            let _ = on_event.send(event);
        },
        move |report| {
            let state = app.state::<AppState>();
            let mut open_project = state.lock_open_project();
            add_tracking_result(open_project.as_mut(), &prepared, &report)
                .unwrap_or_else(TrackingEvent::failed)
        },
    )?;
    Ok(TrackingStarted { clip_id })
}

/// Stops the running analysis, if any; nothing is added.
#[tauri::command]
pub async fn cancel_region_tracking(state: State<'_, AppState>) -> CommandResult<()> {
    state.tracking.cancel();
    Ok(())
}
