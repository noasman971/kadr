//! The Sound sheet's *Even out the loudness* (phase 9m, decision record 0142):
//! measure how loud clips sound, then set their volumes so each sounds as loud
//! as a target, in one undo step.
//!
//! The work is the desktop's (`kadr_app_backend::loudness_jobs`): the sound is
//! measured on a snapshot of the project on a thread of its own, and the
//! volumes change only if the same opening is still open and no measured clip
//! changed meanwhile. Opening, creating or closing a project stops a running
//! measure (`editor_commands.rs`).

use std::sync::Arc;

use kadr_app_backend::command_error::{CommandError, CommandResult};
use kadr_app_backend::loudness_jobs::{
    LoudnessReport, apply_loudness_target, check_loudness_target, check_measure_still_applies,
    measure_loudness,
};
use kadr_app_backend::project_view::ProjectView;
use kadr_core::ids::ClipId;
use serde::Serialize;
use tauri::State;
use tauri::ipc::Channel;

use crate::app_state::MobileState;

/// The answer to a normalisation.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizeLoudnessResponse {
    /// The project after the change.
    pub view: ProjectView,
    /// Each clip's loudness before and after.
    pub report: LoudnessReport,
}

/// Measures how loud `clip_ids` sound (every clip with sound when empty) in
/// the project of `opening_identity` as it is now, then sets their volumes so
/// that each sounds as loud as `target_lufs`, in one undo step. `on_progress`
/// receives the fraction measured. Refused when another project was opened
/// meanwhile or a measured clip changed; a newer measure, or
/// [`stop_loudness_measure`], ends this one with a `superseded` error.
#[tauri::command]
pub async fn normalize_clip_loudness(
    state: State<'_, MobileState>,
    clip_ids: Vec<ClipId>,
    target_lufs: f64,
    opening_identity: Option<u64>,
    on_progress: Channel<f64>,
) -> CommandResult<NormalizeLoudnessResponse> {
    check_loudness_target(target_lufs)?;
    let (project, opening) = state.editor.with_open_project(|open_project| {
        open_project.snapshot_of_shown_opening(opening_identity)
    })?;
    let backend = Arc::clone(&state.backend);
    let ticket = state.loudness_measures.start_new();
    let measure = tauri::async_runtime::spawn_blocking(move || {
        measure_loudness(
            project,
            opening,
            backend.as_ref(),
            &clip_ids,
            &ticket,
            |fraction| {
                // The sheet may have closed meanwhile: nobody is listening then.
                let _ = on_progress.send(fraction);
            },
        )
    })
    .await
    .map_err(CommandError::internal)??;
    state.editor.with_open_project(|open_project| {
        check_measure_still_applies(&measure, &open_project.snapshot(), open_project.identity())?;
        let report = open_project
            .edit(|session, _| apply_loudness_target(session, &measure, target_lufs))?;
        state
            .engine
            .show_project(Some(open_project.snapshot()), false);
        Ok(NormalizeLoudnessResponse {
            view: open_project.view(),
            report,
        })
    })
}

/// Stops measuring loudness (the sheet closed, or the user stopped it).
#[tauri::command]
pub async fn stop_loudness_measure(state: State<'_, MobileState>) -> CommandResult<()> {
    state.loudness_measures.stop_all();
    Ok(())
}
