//! What placing a title or a clip with the mouse on the preview needs of the back
//! end (decision record 0159): where a title's box is, and the project as the
//! gesture would leave it, for the preview to draw while the mouse moves. The place
//! itself is an ordinary edit (`apply_edit`), sent once, when the button is let go;
//! where a clip's picture is comes from [`super::blur_commands`].

use std::sync::Arc;

use kadr_app_backend::title_overlay::{TitleOverlay, title_overlay_at};
use kadr_app_backend::trial_edit::project_with_trial;
use kadr_core::ids::ClipId;
use kadr_core::project::Project;
use kadr_core::time::Timestamp;
use tauri::State;

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult};
use crate::editing::EditRequest;

/// Where title `clip_id`'s picture is on the canvas at `time_ticks`; `None` when it
/// is not a title or does not show then.
#[tauri::command]
pub async fn get_title_overlay(
    state: State<'_, AppState>,
    clip_id: ClipId,
    time_ticks: u64,
) -> CommandResult<Option<TitleOverlay>> {
    let project = state.with_open_project(|open_project| Ok(open_project.snapshot()))?;
    // Measuring the words lays them out: off the interface's thread.
    tauri::async_runtime::spawn_blocking(move || {
        title_overlay_at(&project, clip_id, Timestamp::from_ticks(time_ticks))
    })
    .await
    .map_err(CommandError::internal)?
}

/// The project a preview frame draws: `project`, or what `trial` would make of it.
///
/// # Errors
///
/// When the thread trying the edit out stops.
pub(super) async fn project_to_draw(
    project: Arc<Project>,
    trial: Option<Box<EditRequest>>,
) -> CommandResult<Arc<Project>> {
    let Some(trial) = trial else {
        return Ok(project);
    };
    tauri::async_runtime::spawn_blocking(move || project_with_trial(project, Some(&trial)))
        .await
        .map_err(CommandError::internal)
}

#[cfg(test)]
mod tests {
    use kadr_core::history::EditSession;
    use kadr_core::project::ProjectSettings;

    use super::*;
    use crate::editing::{TitleStyle, apply_edit_request};
    use crate::media_workers::{PreviewFrameKind, bounded_size};

    /// The preview's picture of `project`, as the front end gets it.
    fn frame_of(state: &AppState, project: Arc<Project>) -> Vec<u8> {
        state
            .preview
            .request_frame(
                project,
                Timestamp::from_whole_seconds(1),
                bounded_size(320, 180, 320),
                PreviewFrameKind::Still,
            )
            .recv()
            .unwrap()
            .unwrap()
    }

    fn frame_with_trial(state: &AppState, project: &Arc<Project>, trial: EditRequest) -> Vec<u8> {
        let shown = tauri::async_runtime::block_on(project_to_draw(
            Arc::clone(project),
            Some(Box::new(trial)),
        ))
        .unwrap();
        frame_of(state, shown)
    }

    fn moved_by_300(clip_id: ClipId) -> EditRequest {
        serde_json::from_value(serde_json::json!({
            "type": "setClipValues",
            "clipId": clip_id,
            "changes": [{ "value": "positionX", "amount": 300.0 }],
            "timeTicks": 0,
        }))
        .unwrap()
    }

    #[test]
    fn a_trial_draws_what_the_edit_would_and_leaves_the_project() {
        let folder = tempfile::tempdir().unwrap();
        let state = AppState::for_tests(folder.path());
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let add_title = EditRequest::AddTitle {
            start_ticks: 0,
            text: "Summer".to_string(),
            style: TitleStyle::Title,
        };
        let title = apply_edit_request(&mut session, &mut false, &add_title)
            .unwrap()
            .created_clip_ids[0];
        let project = Arc::new(session.project().clone());
        let as_it_is = frame_of(&state, Arc::clone(&project));

        let tried = frame_with_trial(&state, &project, moved_by_300(title));
        assert_ne!(tried, as_it_is, "the title is drawn where it was");
        assert_eq!(frame_of(&state, Arc::clone(&project)), as_it_is);

        // The edit once made shows the very picture that was tried out.
        apply_edit_request(&mut session, &mut false, &moved_by_300(title)).unwrap();
        assert_eq!(
            frame_of(&state, Arc::new(session.project().clone())),
            tried
        );

        let unknown_clip = moved_by_300(ClipId::from_raw(999));
        assert_eq!(frame_with_trial(&state, &project, unknown_clip), as_it_is);
    }
}
