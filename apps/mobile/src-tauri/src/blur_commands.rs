//! The blur tool's commands (phase 9j, decision record 0140): what the preview
//! draws over a clip, and following a box drawn there with a finger through the
//! clip, for a new blur or to correct one.
//!
//! The work is the desktop's (`kadr_app_backend::tracking_job` and
//! `blur_results`): one analysis at a time on its own thread, the result added
//! as one undo step only to the opening it started on, and only while the clip
//! still shows what was analysed. Opening, creating or closing a project stops
//! the running analysis (`editor_commands.rs`).

use std::sync::Arc;

use kadr_app_backend::blur_overlay::{ClipOverlay, SourceRegion, clip_overlay_at};
use kadr_app_backend::blur_results::{add_tracking_result, prepare_region_tracking};
use kadr_app_backend::command_error::CommandResult;
use kadr_app_backend::editing::BlurShapeChoice;
use kadr_app_backend::tracking_job::{TrackingEvent, TrackingStarted};
use kadr_core::ids::{ClipId, EffectId};
use kadr_core::time::Timestamp;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, Runtime, State};

use crate::app_state::MobileState;

/// Where clip `clip_id`'s picture is on the canvas at `time_ticks`, and its
/// blurs' boxes then; `None` when the clip shows no picture at that time.
#[tauri::command]
pub async fn get_clip_overlay(
    state: State<'_, MobileState>,
    clip_id: ClipId,
    time_ticks: u64,
) -> CommandResult<Option<ClipOverlay>> {
    let project = state
        .editor
        .with_open_project(|open_project| Ok(open_project.snapshot()))?;
    clip_overlay_at(&project, clip_id, Timestamp::from_ticks(time_ticks))
}

/// Starts following `region` (drawn on clip `clip_id` at `time_ticks`, in the
/// source video's pixels) through the clip. Without `effect_id`, a new tracked
/// blur of `shape` is added when it ends; with it, that blur is corrected from
/// the redrawn box. Either is one undo step; progress and the result come
/// through `on_event`. It starts only on the project of `opening_identity`,
/// the view the box was drawn on.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // The arguments are the front end's, by name.
pub async fn start_region_tracking<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, MobileState>,
    clip_id: ClipId,
    time_ticks: u64,
    region: SourceRegion,
    shape: BlurShapeChoice,
    effect_id: Option<EffectId>,
    opening_identity: Option<u64>,
    on_event: Channel<TrackingEvent>,
) -> CommandResult<TrackingStarted> {
    let prepared = state.editor.with_open_project(|open_project| {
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
            // The sheet may have closed meanwhile: nobody is listening then.
            let _ = on_event.send(event);
        },
        move |report| {
            let state = app.state::<MobileState>();
            let mut open_project = state.editor.lock();
            let event = add_tracking_result(open_project.as_mut(), &prepared, &report)
                .unwrap_or_else(TrackingEvent::failed);
            if let (TrackingEvent::Finished { .. }, Some(open_project)) =
                (&event, open_project.as_ref())
            {
                // The preview draws the blur from now on.
                state
                    .engine
                    .show_project(Some(open_project.snapshot()), false);
            }
            event
        },
    )?;
    Ok(TrackingStarted { clip_id })
}

/// Stops the running analysis, if any; nothing is added.
#[tauri::command]
pub async fn cancel_region_tracking(state: State<'_, MobileState>) -> CommandResult<()> {
    state.tracking.cancel();
    Ok(())
}
