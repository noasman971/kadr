//! Commands of the inspectors' loudness rows: measure how loud clips sound,
//! bring them to a target, or stop measuring (decision record 0086).

use std::sync::Arc;

use kadr_core::ids::ClipId;
use serde::Serialize;
use tauri::State;
use tauri::ipc::Channel;

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult};
use crate::loudness_jobs::{
    LoudnessMeasure, LoudnessReport, apply_loudness_target, check_loudness_target,
    check_measure_still_applies, measure_loudness,
};
use crate::project_view::ProjectView;

/// The answer to a normalisation.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizeLoudnessResponse {
    /// The project after the change.
    pub view: ProjectView,
    /// Each clip's loudness before and after.
    pub report: LoudnessReport,
}

/// Measures how loud `clip_ids` sound (every clip with sound when empty), in
/// the project of `opening_identity` as it is now. Changes nothing.
/// `on_progress` receives the fraction measured. A newer measure, or
/// [`stop_loudness_measure`], ends this one with a `superseded` error.
#[tauri::command]
pub async fn measure_clip_loudness(
    state: State<'_, AppState>,
    clip_ids: Vec<ClipId>,
    opening_identity: Option<u64>,
    on_progress: Channel<f64>,
) -> CommandResult<LoudnessReport> {
    Ok(
        measure_in_background(&state, clip_ids, opening_identity, on_progress)
            .await?
            .report(),
    )
}

/// Measures `clip_ids` (every clip with sound when empty) like
/// [`measure_clip_loudness`], then sets their volumes so that each sounds as
/// loud as `target_lufs`, in one undo step. Refused when another project was
/// opened meanwhile, or when a measured clip changed: the measure would then
/// set the volume of other sound.
#[tauri::command]
pub async fn normalize_clip_loudness(
    state: State<'_, AppState>,
    clip_ids: Vec<ClipId>,
    target_lufs: f64,
    opening_identity: Option<u64>,
    on_progress: Channel<f64>,
) -> CommandResult<NormalizeLoudnessResponse> {
    check_loudness_target(target_lufs)?;
    let measure = measure_in_background(&state, clip_ids, opening_identity, on_progress).await?;
    state.with_open_project(|open_project| {
        check_measure_still_applies(&measure, &open_project.snapshot(), open_project.identity())?;
        let report = open_project
            .edit(|session, _| apply_loudness_target(session, &measure, target_lufs))?;
        Ok(NormalizeLoudnessResponse {
            view: open_project.view(),
            report,
        })
    })
}

/// Stops measuring loudness (the inspector moved to another clip, or the
/// user stopped it).
#[tauri::command]
pub async fn stop_loudness_measure(state: State<'_, AppState>) -> CommandResult<()> {
    state.loudness_measures.stop_all();
    Ok(())
}

async fn measure_in_background(
    state: &State<'_, AppState>,
    clip_ids: Vec<ClipId>,
    opening_identity: Option<u64>,
    on_progress: Channel<f64>,
) -> CommandResult<LoudnessMeasure> {
    let (project, opening) = state.with_open_project(|open_project| {
        open_project.snapshot_of_shown_opening(opening_identity)
    })?;
    let backend = Arc::clone(&state.backend);
    let ticket = state.loudness_measures.start_new();
    tauri::async_runtime::spawn_blocking(move || {
        measure_loudness(
            project,
            opening,
            backend.as_ref(),
            &clip_ids,
            &ticket,
            |fraction| {
                // The inspector may have closed meanwhile: nobody is listening then.
                let _ = on_progress.send(fraction);
            },
        )
    })
    .await
    .map_err(CommandError::internal)?
}
