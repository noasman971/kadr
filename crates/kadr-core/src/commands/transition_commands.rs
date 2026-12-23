//! Commands that set the transitions of videos and images and the animations of
//! texts.
//!
//! Which clips may have a transition, and the allowed durations, are rules of
//! [`validate_project`](crate::validation::validate_project): a command that
//! breaks them is undone and refused by the edit session.
//!
//! [`SetTransitionsAtCuts`] and [`RemoveTransitions`] change many clips at
//! once, as one undo step (decision record 0058).

use std::collections::BTreeMap;

use super::{ClipChangeRecord, ClipEdge, ClipsChangeRecord, CreatedObject, EditCommand};
use crate::clip::{Clip, ClipContent};
use crate::cuts::{TransitionSelection, find_cuts, video_tracks};
use crate::error::EditError;
use crate::ids::ClipId;
use crate::project::Project;
use crate::text_animation::{TextAnimation, TextLoopAnimation};
use crate::time::TimeSpan;
use crate::transition::Transition;

/// Sets, replaces or removes the transition at one edge of a video or image clip.
///
/// The entry transition (`ClipEdge::Start`) plays over the clip's first moments,
/// the exit transition (`ClipEdge::End`) over its last moments. To transition
/// from one clip to the next on the same track, give the second clip an entry
/// transition (or the first one an exit transition): the touching clip keeps
/// showing underneath.
#[derive(Debug)]
pub struct SetClipTransition {
    clip_id: ClipId,
    edge: ClipEdge,
    transition: Option<Transition>,
    change_record: ClipChangeRecord,
}

impl SetClipTransition {
    /// Prepares the change. `None` removes the transition at that edge.
    pub fn new(clip_id: ClipId, edge: ClipEdge, transition: Option<Transition>) -> Self {
        Self {
            clip_id,
            edge,
            transition,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for SetClipTransition {
    fn label(&self) -> String {
        let edge_name = self.edge.display_name();
        match &self.transition {
            Some(transition) => format!(
                "Add a {} transition at the {edge_name} of clip {}",
                transition.style.display_name(),
                self.clip_id
            ),
            None => format!(
                "Remove the transition at the {edge_name} of clip {}",
                self.clip_id
            ),
        }
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (edge, transition) = (self.edge, self.transition);
        self.change_record
            .replace_clip(project, self.clip_id, |clip| {
                let mut new_version = clip.clone();
                match edge {
                    ClipEdge::Start => new_version.entry_transition = transition,
                    ClipEdge::End => new_version.exit_transition = transition,
                }
                Ok(new_version)
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

/// Sets or replaces the transition at every cut of a selection, as one undo step.
///
/// At each cut whose later clip is a video or an image, that clip gets the
/// transition as its entry, and the clip before the cut loses its exit
/// transition, so that a cut has one transition. Other cuts (a text after the
/// cut) are left as they are. With [`TransitionSelection::ClipStarts`], a named
/// clip's start gets the transition even when no clip touches it (it then
/// appears over what is below it). Edges with nothing touching are otherwise
/// left alone: the start of the timeline keeps its own fade, if any.
///
/// Where the clip before a cut has no source left past it, its last frame is
/// held during the transition ([`Cut::held_frame_duration`](crate::cuts::Cut::held_frame_duration)).
#[derive(Debug)]
pub struct SetTransitionsAtCuts {
    selection: TransitionSelection,
    transition: Transition,
    change_record: ClipsChangeRecord,
}

impl SetTransitionsAtCuts {
    /// Prepares the change.
    pub fn new(selection: TransitionSelection, transition: Transition) -> Self {
        Self {
            selection,
            transition,
            change_record: ClipsChangeRecord::default(),
        }
    }
}

impl EditCommand for SetTransitionsAtCuts {
    fn label(&self) -> String {
        let places = match &self.selection {
            TransitionSelection::ClipStarts(_) => self.selection.to_string(),
            _ => format!("every cut of {}", self.selection),
        };
        format!(
            "Add a {} transition at {places}",
            self.transition.style.display_name()
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let cuts = find_cuts(project, &self.selection)?;
        if !cuts.iter().any(crate::cuts::Cut::takes_transition) {
            let reason = cuts
                .iter()
                .find_map(|cut| cut.reason_for_no_transition.clone())
                .unwrap_or_else(|| {
                    "it has no cut, where a clip ends and a video or an image starts on the same \
                     video track"
                        .to_string()
                });
            return Err(EditError::NoPlaceForTransition {
                selection: self.selection.to_string(),
                reason,
            });
        }
        let mut new_versions = NewClipVersions::default();
        for cut in cuts.iter().filter(|cut| cut.takes_transition()) {
            new_versions.change(project, cut.clip_after_id, |clip| {
                clip.entry_transition = Some(self.transition);
            })?;
            if let Some(clip_before_id) = cut.clip_before_id {
                new_versions.change(project, clip_before_id, |clip| clip.exit_transition = None)?;
            }
        }
        let changed_clips = new_versions.changed_clips(project);
        self.change_record.replace_clips(project, changed_clips)?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record
            .restore_previous_versions(project, &label)
    }
}

/// Removes every transition of a selection, as one undo step: both edges of
/// every clip of the whole timeline, of the tracks or of the clips named, and
/// the transitions of the clips touching those clips at a cut. With
/// [`TransitionSelection::ClipStarts`], only the transition at each clip's start:
/// its entry, and the exit of the clip ending there.
#[derive(Debug)]
pub struct RemoveTransitions {
    selection: TransitionSelection,
    change_record: ClipsChangeRecord,
}

impl RemoveTransitions {
    /// Prepares the change.
    pub fn new(selection: TransitionSelection) -> Self {
        Self {
            selection,
            change_record: ClipsChangeRecord::default(),
        }
    }
}

impl EditCommand for RemoveTransitions {
    fn label(&self) -> String {
        format!("Remove the transitions of {}", self.selection)
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let cuts = find_cuts(project, &self.selection)?;
        let mut new_versions = NewClipVersions::default();
        for cut in &cuts {
            new_versions.change(project, cut.clip_after_id, |clip| {
                clip.entry_transition = None
            })?;
            if let Some(clip_before_id) = cut.clip_before_id {
                new_versions.change(project, clip_before_id, |clip| clip.exit_transition = None)?;
            }
        }
        let whole_clips: Vec<ClipId> = match &self.selection {
            TransitionSelection::Clips(clip_ids) => clip_ids.clone(),
            TransitionSelection::ClipStarts(_) => Vec::new(),
            TransitionSelection::WholeTimeline | TransitionSelection::Tracks(_) => {
                video_tracks(project)
                    .filter(|track| self.selection.covers_whole_track(track))
                    .flat_map(|track| track.clips().iter().map(|clip| clip.id))
                    .collect()
            }
        };
        for clip_id in whole_clips {
            new_versions.change(project, clip_id, |clip| {
                clip.entry_transition = None;
                clip.exit_transition = None;
            })?;
        }
        let changed_clips = new_versions.changed_clips(project);
        if changed_clips.is_empty() {
            return Err(EditError::NoTransitionToRemove {
                selection: self.selection.to_string(),
            });
        }
        self.change_record.replace_clips(project, changed_clips)?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record
            .restore_previous_versions(project, &label)
    }
}

/// Records how much of its end a clip lent to the transition of the clip after
/// it (decision record 0154). Moving the end is another command's work
/// ([`RippleTrimClip`](super::RippleTrimClip)): this one only writes down what
/// giving the pictures back should add.
#[derive(Debug)]
pub struct SetLentPictures {
    clip_id: ClipId,
    lent: TimeSpan,
    change_record: ClipChangeRecord,
}

impl SetLentPictures {
    /// Prepares the change.
    pub fn new(clip_id: ClipId, lent: TimeSpan) -> Self {
        Self {
            clip_id,
            lent,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for SetLentPictures {
    fn label(&self) -> String {
        format!(
            "Lend {} of clip {} to the next transition",
            self.lent, self.clip_id
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let lent = self.lent;
        self.change_record
            .replace_clip(project, self.clip_id, |clip| {
                let mut new_version = clip.clone();
                new_version.lent_to_transition = lent;
                Ok(new_version)
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

/// New versions of clips being prepared, before anything changes.
#[derive(Debug, Default)]
struct NewClipVersions {
    by_clip_id: BTreeMap<ClipId, Clip>,
}

impl NewClipVersions {
    /// Changes the new version of a clip, starting from the project's.
    fn change(
        &mut self,
        project: &Project,
        clip_id: ClipId,
        make_change: impl FnOnce(&mut Clip),
    ) -> Result<(), EditError> {
        let new_version = match self.by_clip_id.entry(clip_id) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let (_, current_version) = project.require_clip(clip_id)?;
                entry.insert(current_version.clone())
            }
        };
        make_change(new_version);
        Ok(())
    }

    /// The new versions that differ from the project's clips.
    fn changed_clips(self, project: &Project) -> Vec<Clip> {
        self.by_clip_id
            .into_values()
            .filter(|new_version| {
                project
                    .require_clip(new_version.id)
                    .is_ok_and(|(_, current_version)| current_version != new_version)
            })
            .collect()
    }
}

/// Sets, replaces or removes how a text clip appears (`ClipEdge::Start`) or
/// disappears (`ClipEdge::End`).
#[derive(Debug)]
pub struct SetTextAnimation {
    clip_id: ClipId,
    edge: ClipEdge,
    animation: Option<TextAnimation>,
    change_record: ClipChangeRecord,
}

impl SetTextAnimation {
    /// Prepares the change. `None` removes the animation at that edge.
    pub fn new(clip_id: ClipId, edge: ClipEdge, animation: Option<TextAnimation>) -> Self {
        Self {
            clip_id,
            edge,
            animation,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for SetTextAnimation {
    fn label(&self) -> String {
        let moment = match self.edge {
            ClipEdge::Start => "appears",
            ClipEdge::End => "disappears",
        };
        match &self.animation {
            Some(animation) => format!(
                "Animate how the text of clip {} {moment} ({})",
                self.clip_id,
                animation.style.display_name()
            ),
            None => format!(
                "Remove the animation when the text of clip {} {moment}",
                self.clip_id
            ),
        }
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (edge, animation) = (self.edge, self.animation);
        self.change_record
            .replace_clip(project, self.clip_id, |clip| {
                let mut new_version = clip.clone();
                let ClipContent::Text(text_content) = &mut new_version.content else {
                    return Err(EditError::NotATextClip { clip_id: clip.id });
                };
                match edge {
                    ClipEdge::Start => text_content.entry_animation = animation,
                    ClipEdge::End => text_content.exit_animation = animation,
                }
                Ok(new_version)
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

/// Sets, replaces or removes what a text clip does between its entry and its
/// exit, again and again.
#[derive(Debug)]
pub struct SetTextLoopAnimation {
    clip_id: ClipId,
    animation: Option<TextLoopAnimation>,
    change_record: ClipChangeRecord,
}

impl SetTextLoopAnimation {
    /// Prepares the change. `None` leaves the text still.
    pub fn new(clip_id: ClipId, animation: Option<TextLoopAnimation>) -> Self {
        Self {
            clip_id,
            animation,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for SetTextLoopAnimation {
    fn label(&self) -> String {
        match &self.animation {
            Some(animation) => format!(
                "Animate the text of clip {} while it stays ({})",
                self.clip_id,
                animation.style.display_name()
            ),
            None => format!("Remove the looping animation of clip {}", self.clip_id),
        }
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let animation = self.animation;
        self.change_record
            .replace_clip(project, self.clip_id, |clip| {
                let mut new_version = clip.clone();
                let ClipContent::Text(text_content) = &mut new_version.content else {
                    return Err(EditError::NotATextClip { clip_id: clip.id });
                };
                text_content.loop_animation = animation;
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
    use crate::commands::test_support::{apply_and_check_revert, apply_expecting_error};
    use crate::commands::{AddClip, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition};
    use crate::cuts::TransitionSelection;
    use crate::history::EditSession;
    use crate::media_asset::test_samples::ten_second_video;
    use crate::project::ProjectSettings;
    use crate::text_animation::{TextAnimationStyle, TextLoopStyle};
    use crate::time::{TimeSpan, Timestamp};
    use crate::timeline::TrackKind;
    use crate::transition::{SlideDirection, TransitionStyle};

    /// A project with a video clip (0–4 s) and a text clip (4–6 s) on one track.
    struct Fixture {
        project: Project,
        video_clip_id: ClipId,
        text_clip_id: ClipId,
    }

    fn fixture() -> Fixture {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let media_asset_id = session
            .execute(ImportMedia::new(ten_second_video()))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let video_clip_id = session
            .execute(AddClip::media(
                track_id,
                media_asset_id,
                Timestamp::ZERO,
                Timestamp::from_whole_seconds(4),
                Timestamp::ZERO,
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        let text_clip_id = session
            .execute(AddClip::text(
                track_id,
                "Title",
                TimeSpan::from_whole_seconds(2),
                Timestamp::from_whole_seconds(4),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        Fixture {
            project: session.into_project(),
            video_clip_id,
            text_clip_id,
        }
    }

    fn half_second_slide() -> Transition {
        Transition {
            style: TransitionStyle::Slide {
                direction: SlideDirection::Left,
            },
            duration: TimeSpan::from_milliseconds(500),
        }
    }

    #[test]
    fn transitions_are_set_on_either_edge_and_removed() {
        let fixture = fixture();
        let (project, _) = apply_and_check_revert(
            &fixture.project,
            SetClipTransition::new(
                fixture.video_clip_id,
                ClipEdge::Start,
                Some(half_second_slide()),
            ),
        );
        let (project, _) = apply_and_check_revert(
            &project,
            SetClipTransition::new(
                fixture.video_clip_id,
                ClipEdge::End,
                Some(half_second_slide()),
            ),
        );
        let (_, clip) = project.require_clip(fixture.video_clip_id).unwrap();
        assert_eq!(clip.entry_transition, Some(half_second_slide()));
        assert_eq!(clip.exit_transition, Some(half_second_slide()));

        let (project, _) = apply_and_check_revert(
            &project,
            SetClipTransition::new(fixture.video_clip_id, ClipEdge::Start, None),
        );
        let (_, clip) = project.require_clip(fixture.video_clip_id).unwrap();
        assert_eq!(clip.entry_transition, None);
        assert_eq!(clip.exit_transition, Some(half_second_slide()));
    }

    #[test]
    fn text_animations_only_apply_to_texts() {
        let fixture = fixture();
        let type_on = TextAnimation {
            style: TextAnimationStyle::TypeOn,
            duration: TimeSpan::from_whole_seconds(1),
        };
        let (project, _) = apply_and_check_revert(
            &fixture.project,
            SetTextAnimation::new(fixture.text_clip_id, ClipEdge::Start, Some(type_on)),
        );
        let (_, clip) = project.require_clip(fixture.text_clip_id).unwrap();
        let ClipContent::Text(text_content) = &clip.content else {
            panic!("expected a text clip");
        };
        assert_eq!(text_content.entry_animation, Some(type_on));

        let error = apply_expecting_error(
            &fixture.project,
            SetTextAnimation::new(fixture.video_clip_id, ClipEdge::Start, Some(type_on)),
        );
        assert!(matches!(error, EditError::NotATextClip { .. }));
    }

    #[test]
    fn a_loop_is_set_and_removed_on_texts_only() {
        let fixture = fixture();
        let floating = TextLoopAnimation {
            style: TextLoopStyle::Float,
            period: TextLoopStyle::Float.default_period(),
        };
        let loop_of = |project: &Project| {
            let (_, clip) = project.require_clip(fixture.text_clip_id).unwrap();
            let ClipContent::Text(text_content) = &clip.content else {
                panic!("expected a text clip");
            };
            text_content.loop_animation
        };
        let (project, _) = apply_and_check_revert(
            &fixture.project,
            SetTextLoopAnimation::new(fixture.text_clip_id, Some(floating)),
        );
        assert_eq!(loop_of(&project), Some(floating));
        let (project, _) = apply_and_check_revert(
            &project,
            SetTextLoopAnimation::new(fixture.text_clip_id, None),
        );
        assert_eq!(loop_of(&project), None);

        let error = apply_expecting_error(
            &fixture.project,
            SetTextLoopAnimation::new(fixture.video_clip_id, Some(floating)),
        );
        assert!(matches!(error, EditError::NotATextClip { .. }));
    }

    /// Track 1: videos A (0–2 s), B (2–4 s), C (4–6 s) and a title T (6–7 s)
    /// touching each other. Track 2, above: videos D (0–3 s) and E (3–5 s).
    struct CutsFixture {
        session: EditSession,
        lower_track_id: crate::ids::TrackId,
        upper_track_id: crate::ids::TrackId,
        clips: [ClipId; 6],
    }

    fn cuts_fixture() -> CutsFixture {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let video_id = session
            .execute(ImportMedia::new(ten_second_video()))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let add_track = |session: &mut EditSession| {
            session
                .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
                .unwrap()
                .first_track_id()
                .unwrap()
        };
        let lower_track_id = add_track(&mut session);
        let upper_track_id = add_track(&mut session);
        let mut add_video = |track_id, start: u64, end: u64| {
            session
                .execute(AddClip::media(
                    track_id,
                    video_id,
                    Timestamp::from_whole_seconds(start),
                    Timestamp::from_whole_seconds(end),
                    Timestamp::from_whole_seconds(start),
                ))
                .unwrap()
                .first_clip_id()
                .unwrap()
        };
        let a = add_video(lower_track_id, 0, 2);
        let b = add_video(lower_track_id, 2, 4);
        let c = add_video(lower_track_id, 4, 6);
        let d = add_video(upper_track_id, 0, 3);
        let e = add_video(upper_track_id, 3, 5);
        let title = session
            .execute(AddClip::text(
                lower_track_id,
                "The end",
                TimeSpan::from_whole_seconds(1),
                Timestamp::from_whole_seconds(6),
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        CutsFixture {
            session,
            lower_track_id,
            upper_track_id,
            clips: [a, b, c, d, e, title],
        }
    }

    fn half_second_fade() -> Transition {
        Transition {
            style: TransitionStyle::Fade,
            duration: TimeSpan::from_milliseconds(500),
        }
    }

    fn edges(project: &Project, clip_id: ClipId) -> (Option<Transition>, Option<Transition>) {
        let (_, clip) = project.require_clip(clip_id).unwrap();
        (clip.entry_transition, clip.exit_transition)
    }

    #[test]
    fn a_transition_goes_at_every_cut_in_one_command() {
        let mut fixture = cuts_fixture();
        let [a, b, c, d, e, title] = fixture.clips;
        // An exit slide on A, at the cut with B: the cut gets one transition.
        fixture
            .session
            .execute(SetClipTransition::new(
                a,
                ClipEdge::End,
                Some(half_second_slide()),
            ))
            .unwrap();
        let (project, created) = apply_and_check_revert(
            fixture.session.project(),
            SetTransitionsAtCuts::new(TransitionSelection::WholeTimeline, half_second_fade()),
        );
        assert!(created.is_empty());
        let fade = Some(half_second_fade());
        assert_eq!(edges(&project, a), (None, None));
        assert_eq!(edges(&project, b), (fade, None));
        assert_eq!(edges(&project, c), (fade, None));
        assert_eq!(edges(&project, d), (None, None));
        assert_eq!(edges(&project, e), (fade, None));
        // The title takes text animations: its cut is left alone.
        assert_eq!(edges(&project, title), (None, None));
    }

    #[test]
    fn tracks_clips_and_clip_starts_limit_where_the_transition_goes() {
        let fixture = cuts_fixture();
        let [a, b, c, _, e, _] = fixture.clips;
        let fade = Some(half_second_fade());
        let apply = |selection| {
            apply_and_check_revert(
                fixture.session.project(),
                SetTransitionsAtCuts::new(selection, half_second_fade()),
            )
            .0
        };

        let project = apply(TransitionSelection::Tracks(vec![fixture.upper_track_id]));
        assert_eq!(edges(&project, e), (fade, None));
        assert_eq!(edges(&project, b), (None, None));

        // The cuts at both edges of B.
        let project = apply(TransitionSelection::Clips(vec![b]));
        assert_eq!(edges(&project, b), (fade, None));
        assert_eq!(edges(&project, c), (fade, None));
        assert_eq!(edges(&project, e), (None, None));

        // A clip's start, with nothing before it: a fade from black.
        let project = apply(TransitionSelection::ClipStarts(vec![a]));
        assert_eq!(edges(&project, a), (fade, None));
        assert_eq!(edges(&project, b), (None, None));
    }

    #[test]
    fn a_selection_without_a_place_for_a_transition_is_refused() {
        let fixture = cuts_fixture();
        let [_, _, _, _, _, title] = fixture.clips;
        let error = apply_expecting_error(
            fixture.session.project(),
            SetTransitionsAtCuts::new(
                TransitionSelection::ClipStarts(vec![title]),
                half_second_fade(),
            ),
        );
        let EditError::NoPlaceForTransition { reason, .. } = error else {
            panic!("unexpected error {error:?}");
        };
        assert!(reason.contains("text animations"), "{reason}");

        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let error = session
            .execute(SetTransitionsAtCuts::new(
                TransitionSelection::WholeTimeline,
                half_second_fade(),
            ))
            .unwrap_err();
        assert!(error.to_string().contains("it has no cut"), "{error}");
    }

    #[test]
    fn durations_follow_the_rules_of_single_transitions() {
        let mut fixture = cuts_fixture();
        let instant = Transition {
            duration: TimeSpan::ZERO,
            ..half_second_fade()
        };
        let error = fixture
            .session
            .execute(SetTransitionsAtCuts::new(
                TransitionSelection::WholeTimeline,
                instant,
            ))
            .unwrap_err();
        assert!(
            matches!(
                error,
                EditError::WouldMakeProjectInvalid(
                    crate::validation::ValidationError::InvalidTransition { .. }
                )
            ),
            "{error:?}"
        );
        let [_, b, ..] = fixture.clips;
        assert_eq!(edges(fixture.session.project(), b), (None, None));
    }

    #[test]
    fn removing_clears_every_transition_of_the_selection() {
        let mut fixture = cuts_fixture();
        let [a, b, c, d, e, _] = fixture.clips;
        fixture
            .session
            .execute(SetTransitionsAtCuts::new(
                TransitionSelection::WholeTimeline,
                half_second_fade(),
            ))
            .unwrap();
        for clip_id in [a, d] {
            fixture
                .session
                .execute(SetClipTransition::new(
                    clip_id,
                    ClipEdge::Start,
                    Some(half_second_fade()),
                ))
                .unwrap();
        }
        fixture
            .session
            .execute(SetClipTransition::new(
                c,
                ClipEdge::End,
                Some(half_second_slide()),
            ))
            .unwrap();
        let project = fixture.session.project();
        let fade = Some(half_second_fade());

        // Only the cut before B: B's entry (and A's exit, if it had one).
        let (after_one_cut, _) = apply_and_check_revert(
            project,
            RemoveTransitions::new(TransitionSelection::ClipStarts(vec![b])),
        );
        assert_eq!(edges(&after_one_cut, b), (None, None));
        assert_eq!(edges(&after_one_cut, a), (fade, None));

        // The lower track: every edge, fades from black included.
        let (after_track, _) = apply_and_check_revert(
            project,
            RemoveTransitions::new(TransitionSelection::Tracks(vec![fixture.lower_track_id])),
        );
        for clip_id in [a, b, c] {
            assert_eq!(edges(&after_track, clip_id), (None, None));
        }
        assert_eq!(edges(&after_track, e), (fade, None));

        let (after_all, _) = apply_and_check_revert(
            project,
            RemoveTransitions::new(TransitionSelection::WholeTimeline),
        );
        for clip_id in [a, b, c, d, e] {
            assert_eq!(edges(&after_all, clip_id), (None, None));
        }
        let error = apply_expecting_error(
            &after_all,
            RemoveTransitions::new(TransitionSelection::WholeTimeline),
        );
        assert!(matches!(error, EditError::NoTransitionToRemove { .. }));
    }

    #[test]
    fn removing_around_clips_includes_their_neighbours_at_the_cuts() {
        let mut fixture = cuts_fixture();
        let [a, b, c, ..] = fixture.clips;
        fixture
            .session
            .execute(SetTransitionsAtCuts::new(
                TransitionSelection::WholeTimeline,
                half_second_fade(),
            ))
            .unwrap();
        let (project, _) = apply_and_check_revert(
            fixture.session.project(),
            RemoveTransitions::new(TransitionSelection::Clips(vec![a])),
        );
        // The cut after A is B's entry.
        assert_eq!(edges(&project, b), (None, None));
        assert_eq!(edges(&project, c), (Some(half_second_fade()), None));
    }

    #[test]
    fn labels_describe_the_change() {
        assert_eq!(
            SetTransitionsAtCuts::new(TransitionSelection::WholeTimeline, half_second_fade())
                .label(),
            "Add a fade transition at every cut of the whole timeline"
        );
        assert_eq!(
            SetTransitionsAtCuts::new(
                TransitionSelection::ClipStarts(vec![ClipId::from_raw(3)]),
                half_second_slide()
            )
            .label(),
            "Add a slide transition at the start of clip(s) 3"
        );
        assert_eq!(
            RemoveTransitions::new(TransitionSelection::Tracks(vec![
                crate::ids::TrackId::from_raw(1)
            ]))
            .label(),
            "Remove the transitions of track(s) 1"
        );
    }

    #[test]
    fn single_edge_labels_describe_the_change() {
        let clip_id = ClipId::from_raw(4);
        assert_eq!(
            SetClipTransition::new(clip_id, ClipEdge::End, Some(half_second_slide())).label(),
            "Add a slide transition at the end of clip 4"
        );
        assert_eq!(
            SetTextAnimation::new(clip_id, ClipEdge::End, None).label(),
            "Remove the animation when the text of clip 4 disappears"
        );
    }

    #[test]
    fn lent_pictures_are_recorded_and_undone() {
        let fixture = fixture();
        let lent = TimeSpan::from_milliseconds(300);
        let clip_id = fixture.project.timeline().all_clips().next().unwrap().1.id;
        let (project, created) =
            apply_and_check_revert(&fixture.project, SetLentPictures::new(clip_id, lent));
        assert!(created.is_empty());
        let (_, clip) = project.require_clip(clip_id).unwrap();
        assert_eq!(clip.lent_to_transition, lent);
    }
}
