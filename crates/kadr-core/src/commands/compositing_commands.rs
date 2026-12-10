//! Commands that change how a clip's picture is laid over the canvas: its
//! blend mode and its background fill (decision records 0105 and 0106).

use super::{ClipChangeRecord, CreatedObject, EditCommand};
use crate::compositing::{BackgroundFill, BlendMode};
use crate::error::EditError;
use crate::ids::ClipId;
use crate::project::Project;

/// Sets how a clip's colours combine with what is below it.
#[derive(Debug)]
pub struct SetClipBlendMode {
    clip_id: ClipId,
    blend_mode: BlendMode,
    change_record: ClipChangeRecord,
}

impl SetClipBlendMode {
    /// Prepares the change.
    pub fn new(clip_id: ClipId, blend_mode: BlendMode) -> Self {
        Self {
            clip_id,
            blend_mode,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for SetClipBlendMode {
    fn label(&self) -> String {
        format!(
            "Blend clip {} in {} mode",
            self.clip_id,
            self.blend_mode.name()
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let blend_mode = self.blend_mode;
        self.change_record
            .replace_clip(project, self.clip_id, |clip| {
                let mut new_version = clip.clone();
                new_version.blend_mode = blend_mode;
                Ok(new_version)
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

/// Sets (or, with `None`, removes) what fills the canvas around a clip's
/// picture.
#[derive(Debug)]
pub struct SetClipBackgroundFill {
    clip_id: ClipId,
    background_fill: Option<BackgroundFill>,
    change_record: ClipChangeRecord,
}

impl SetClipBackgroundFill {
    /// Prepares the change.
    pub fn new(clip_id: ClipId, background_fill: Option<BackgroundFill>) -> Self {
        Self {
            clip_id,
            background_fill,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for SetClipBackgroundFill {
    fn label(&self) -> String {
        match self.background_fill {
            Some(fill) => format!(
                "Fill the background of clip {} with a {}",
                self.clip_id,
                fill.display_name()
            ),
            None => format!("Remove the background fill of clip {}", self.clip_id),
        }
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let background_fill = self.background_fill;
        self.change_record
            .replace_clip(project, self.clip_id, |clip| {
                let mut new_version = clip.clone();
                new_version.background_fill = background_fill;
                Ok(new_version)
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;
    use crate::commands::test_support::{apply_and_check_revert, apply_expecting_error};
    use crate::commands::{AddClip, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition};
    use crate::history::EditSession;
    use crate::media_asset::test_samples::ten_second_video;
    use crate::project::ProjectSettings;
    use crate::time::{TimeSpan, Timestamp};
    use crate::timeline::TrackKind;
    use crate::validation::ValidationError;

    /// A project with a video clip and a text clip.
    fn project_with_clips() -> (Project, ClipId, ClipId) {
        let project = Project::new(ProjectSettings::landscape_1080p());
        let (project, created) =
            apply_and_check_revert(&project, ImportMedia::new(ten_second_video()));
        let media_asset_id = created.first_media_asset_id().unwrap();
        let (project, created) = apply_and_check_revert(
            &project,
            AddTrack::new(TrackKind::Video, TrackPosition::Top),
        );
        let track_id = created.first_track_id().unwrap();
        let start = Timestamp::ZERO;
        let end = Timestamp::from_whole_seconds(4);
        let (project, created) = apply_and_check_revert(
            &project,
            AddClip::media(track_id, media_asset_id, start, end, start),
        );
        let video_clip_id = created.first_clip_id().unwrap();
        let (project, created) = apply_and_check_revert(
            &project,
            AddClip::text(
                track_id,
                "Title",
                TimeSpan::from_whole_seconds(2),
                Timestamp::from_whole_seconds(5),
            ),
        );
        (project, video_clip_id, created.first_clip_id().unwrap())
    }

    fn clip_of(project: &Project, clip_id: ClipId) -> &crate::clip::Clip {
        project.require_clip(clip_id).unwrap().1
    }

    #[test]
    fn the_blend_mode_and_the_background_fill_change_and_come_back() {
        let (project, video_clip_id, _) = project_with_clips();
        let (changed, _) = apply_and_check_revert(
            &project,
            SetClipBlendMode::new(video_clip_id, BlendMode::Screen),
        );
        assert_eq!(
            clip_of(&changed, video_clip_id).blend_mode,
            BlendMode::Screen
        );

        let blurred = BackgroundFill::default_blurred_copy();
        let (changed, _) = apply_and_check_revert(
            &changed,
            SetClipBackgroundFill::new(video_clip_id, Some(blurred)),
        );
        assert_eq!(
            clip_of(&changed, video_clip_id).background_fill,
            Some(blurred)
        );
        let (removed, _) =
            apply_and_check_revert(&changed, SetClipBackgroundFill::new(video_clip_id, None));
        assert_eq!(clip_of(&removed, video_clip_id).background_fill, None);
    }

    #[test]
    fn a_missing_clip_is_reported_without_changing_anything() {
        let (project, _, _) = project_with_clips();
        let missing = ClipId::from_raw(999);
        assert!(matches!(
            apply_expecting_error(&project, SetClipBlendMode::new(missing, BlendMode::Add)),
            EditError::ClipNotFound { .. }
        ));
    }

    #[test]
    fn a_text_takes_a_blend_mode_but_no_background_fill() {
        let (project, video_clip_id, text_clip_id) = project_with_clips();
        let mut session = EditSession::new(project).unwrap();
        session
            .execute(SetClipBlendMode::new(text_clip_id, BlendMode::Overlay))
            .unwrap();
        let refused = session.execute(SetClipBackgroundFill::new(
            text_clip_id,
            Some(BackgroundFill::Color {
                color: Color::BLACK,
            }),
        ));
        assert!(matches!(
            refused,
            Err(EditError::WouldMakeProjectInvalid(
                ValidationError::InvalidCompositing { .. }
            ))
        ));
        let too_strong = session.execute(SetClipBackgroundFill::new(
            video_clip_id,
            Some(BackgroundFill::BlurredCopy { blur_strength: 1.5 }),
        ));
        assert!(matches!(
            too_strong,
            Err(EditError::WouldMakeProjectInvalid(
                ValidationError::InvalidCompositing { .. }
            ))
        ));
    }
}
