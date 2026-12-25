//! What the project would be after an edit that is not made (decision record
//! 0147): the preview shows it while a finger moves a slider or a title, and
//! the edit is sent once, when the finger lifts.

use std::sync::Arc;

use kadr_core::history::EditSession;
use kadr_core::project::Project;

use crate::editing::{EditRequest, apply_edit_request};

/// `project` after `request`, which changes nothing but the copy answered:
/// no undo step, nothing saved. `None` when the edit is refused, for example
/// on a clip that is gone.
pub fn project_after(project: &Project, request: &EditRequest) -> Option<Project> {
    let mut session = EditSession::new(project.clone()).ok()?;
    apply_edit_request(&mut session, &mut false, request).ok()?;
    Some(session.into_project())
}

/// What a preview draws while `trial` is tried out: `project` after it, or `project`
/// itself without a trial, and when the trial is refused.
pub fn project_with_trial(project: Arc<Project>, trial: Option<&EditRequest>) -> Arc<Project> {
    match trial.and_then(|request| project_after(&project, request)) {
        Some(tried) => Arc::new(tried),
        None => project,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editing::TitleStyle;
    use kadr_core::clip::AnimatableProperty;
    use kadr_core::ids::ClipId;
    use kadr_core::project::ProjectSettings;

    /// A project with one title, and the title's id.
    fn project_with_a_title() -> (Project, ClipId) {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let outcome = apply_edit_request(
            &mut session,
            &mut false,
            &EditRequest::AddTitle {
                start_ticks: 0,
                text: "Summer".to_string(),
                style: TitleStyle::Title,
            },
        )
        .unwrap();
        let title = outcome.created_clip_ids[0];
        (session.into_project(), title)
    }

    fn position_x_of(project: &Project, clip_id: ClipId) -> f32 {
        let (_, clip) = project.timeline().find_clip(clip_id).unwrap();
        clip.animated_property(AnimatableProperty::PositionX)
            .constant_value
    }

    /// The edit as a front end writes it.
    fn moved_to_120(clip_id: ClipId) -> EditRequest {
        serde_json::from_value(serde_json::json!({
            "type": "setClipValues",
            "clipId": clip_id,
            "changes": [{ "value": "positionX", "amount": 120.0 }],
            "timeTicks": 0,
        }))
        .unwrap()
    }

    #[test]
    fn answers_the_changed_project_and_leaves_the_real_one() {
        let (project, title) = project_with_a_title();
        let tried = project_after(&project, &moved_to_120(title)).unwrap();
        assert_eq!(position_x_of(&tried, title), 120.0);
        assert_eq!(position_x_of(&project, title), 0.0);
    }

    #[test]
    fn answers_nothing_for_a_refused_edit() {
        let (project, _) = project_with_a_title();
        assert!(project_after(&project, &moved_to_120(ClipId::from_raw(999))).is_none());
    }

    #[test]
    fn a_refused_trial_or_none_leaves_the_very_same_project_to_draw() {
        let (project, title) = project_with_a_title();
        let project = Arc::new(project);
        let refused = moved_to_120(ClipId::from_raw(999));
        for trial in [None, Some(&refused)] {
            let shown = project_with_trial(Arc::clone(&project), trial);
            assert!(Arc::ptr_eq(&shown, &project));
        }
        let shown = project_with_trial(Arc::clone(&project), Some(&moved_to_120(title)));
        assert_eq!(position_x_of(&shown, title), 120.0);
        assert_eq!(position_x_of(&project, title), 0.0);
    }
}
