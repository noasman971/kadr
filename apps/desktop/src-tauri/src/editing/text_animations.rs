//! How titles appear and disappear, from the *Animation* part of the title
//! inspector (docs/transitions-and-text-animations.md, "Text animations").
//!
//! Each change is one undo step and names only what changes
//! ([`TextAnimationChanges`]); the rest is read from the project when the change
//! is applied, like the other inspector sections. The exit of each style
//! mirrors its entry when drawn (a typed-on title is erased from its last
//! letter): nothing here has to know it.

use kadr_core::clip::{ClipContent, TextContent};
use kadr_core::commands::{ClipEdge, SetTextAnimation};
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::project::Project;
use kadr_core::text_animation::{TextAnimation, TextAnimationStyle};
use kadr_core::time::TimeSpan;
use kadr_core::transition::SlideDirection;
use serde::{Deserialize, Serialize};

use super::clip_settings::find_clip;
use super::{EdgeChoice, EditOutcome};

/// How long a new text animation lasts (Claude's `add_text` gives the same).
pub const NEW_TEXT_ANIMATION_DURATION: TimeSpan = TimeSpan::from_milliseconds(800);

/// What a title does while it appears or disappears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextAnimationKindChoice {
    /// Fades in or out.
    Fade,
    /// Glides into place while fading in, and on the same way when leaving.
    Slide,
    /// Grows from nothing, overshoots and settles.
    Pop,
    /// Letters appear one after another.
    TypeOn,
    /// Words appear one after another.
    WordByWord,
}

/// Which way a sliding title moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextSlideDirectionChoice {
    /// Moves up (comes from below): the default.
    Up,
    /// Moves down.
    Down,
    /// Moves to the left.
    Left,
    /// Moves to the right.
    Right,
}

impl From<TextSlideDirectionChoice> for SlideDirection {
    fn from(direction: TextSlideDirectionChoice) -> Self {
        match direction {
            TextSlideDirectionChoice::Up => SlideDirection::Up,
            TextSlideDirectionChoice::Down => SlideDirection::Down,
            TextSlideDirectionChoice::Left => SlideDirection::Left,
            TextSlideDirectionChoice::Right => SlideDirection::Right,
        }
    }
}

impl From<SlideDirection> for TextSlideDirectionChoice {
    fn from(direction: SlideDirection) -> Self {
        match direction {
            SlideDirection::Up => TextSlideDirectionChoice::Up,
            SlideDirection::Down => TextSlideDirectionChoice::Down,
            SlideDirection::Left => TextSlideDirectionChoice::Left,
            SlideDirection::Right => TextSlideDirectionChoice::Right,
        }
    }
}

/// A text animation as the interface shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextAnimationView {
    /// What the title does.
    pub kind: TextAnimationKindChoice,
    /// Which way a slide goes; `None` for the other kinds.
    pub direction: Option<TextSlideDirectionChoice>,
    /// How long it lasts.
    pub duration_ticks: u64,
}

impl TextAnimationView {
    /// The view of `animation`.
    pub fn of(animation: TextAnimation) -> Self {
        let (kind, direction) = match animation.style {
            TextAnimationStyle::Fade => (TextAnimationKindChoice::Fade, None),
            TextAnimationStyle::Slide { direction } => {
                (TextAnimationKindChoice::Slide, Some(direction.into()))
            }
            TextAnimationStyle::Pop => (TextAnimationKindChoice::Pop, None),
            TextAnimationStyle::TypeOn => (TextAnimationKindChoice::TypeOn, None),
            TextAnimationStyle::WordByWord => (TextAnimationKindChoice::WordByWord, None),
        };
        Self {
            kind,
            direction,
            duration_ticks: animation.duration.ticks(),
        }
    }
}

/// How a title appears and disappears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextAnimationsView {
    /// Over its first moments.
    pub entry: Option<TextAnimationView>,
    /// Over its last moments.
    pub exit: Option<TextAnimationView>,
}

impl TextAnimationsView {
    /// The animations of a title.
    pub fn of(text: &TextContent) -> Self {
        Self {
            entry: text.entry_animation.map(TextAnimationView::of),
            exit: text.exit_animation.map(TextAnimationView::of),
        }
    }
}

/// The settings of a text animation that change; the others keep the value
/// they have in the project when the change is applied.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextAnimationChanges {
    /// What the title does.
    pub kind: Option<TextAnimationKindChoice>,
    /// Which way a slide goes (ignored by the other kinds).
    pub direction: Option<TextSlideDirectionChoice>,
    /// How long it lasts.
    pub duration_ticks: Option<u64>,
}

impl TextAnimationChanges {
    /// `current` (or a new fade) with these changes. A slide keeps the
    /// direction it had, or goes up.
    fn applied_to(self, current: Option<TextAnimation>) -> TextAnimation {
        let current = current.unwrap_or(TextAnimation {
            style: TextAnimationStyle::Fade,
            duration: NEW_TEXT_ANIMATION_DURATION,
        });
        let current_view = TextAnimationView::of(current);
        let kind = self.kind.unwrap_or(current_view.kind);
        let style = match kind {
            TextAnimationKindChoice::Fade => TextAnimationStyle::Fade,
            TextAnimationKindChoice::Slide => TextAnimationStyle::Slide {
                direction: self
                    .direction
                    .or(current_view.direction)
                    .unwrap_or(TextSlideDirectionChoice::Up)
                    .into(),
            },
            TextAnimationKindChoice::Pop => TextAnimationStyle::Pop,
            TextAnimationKindChoice::TypeOn => TextAnimationStyle::TypeOn,
            TextAnimationKindChoice::WordByWord => TextAnimationStyle::WordByWord,
        };
        TextAnimation {
            style,
            duration: self
                .duration_ticks
                .map_or(current.duration, TimeSpan::from_ticks),
        }
    }
}

/// Sets or changes how a title appears (`Start`) or disappears (`End`), as one
/// undo step (`setTextAnimation`).
///
/// # Errors
///
/// The clip is gone or is not a title, or the engine refuses the duration (none
/// at all, or more than 60 s).
pub fn set_text_animation(
    session: &mut EditSession,
    clip_id: ClipId,
    edge: EdgeChoice,
    changes: TextAnimationChanges,
) -> Result<EditOutcome, EditError> {
    session.transaction("setTextAnimation", |transaction| {
        let current = animation_at(transaction.project(), clip_id, edge)?;
        let animation = changes.applied_to(current);
        transaction.execute(SetTextAnimation::new(
            clip_id,
            ClipEdge::from(edge),
            Some(animation),
        ))?;
        Ok(EditOutcome::default())
    })
}

/// Removes how a title appears or disappears: it then does so at once
/// (`removeTextAnimation`).
///
/// # Errors
///
/// The clip is gone or is not a title.
pub fn remove_text_animation(
    session: &mut EditSession,
    clip_id: ClipId,
    edge: EdgeChoice,
) -> Result<EditOutcome, EditError> {
    session.transaction("removeTextAnimation", |transaction| {
        animation_at(transaction.project(), clip_id, edge)?;
        transaction.execute(SetTextAnimation::new(clip_id, ClipEdge::from(edge), None))?;
        Ok(EditOutcome::default())
    })
}

/// The animation at `edge` of title `clip_id`.
fn animation_at(
    project: &Project,
    clip_id: ClipId,
    edge: EdgeChoice,
) -> Result<Option<TextAnimation>, EditError> {
    let (_, clip) = find_clip(project, clip_id)?;
    let ClipContent::Text(text) = &clip.content else {
        return Err(EditError::NotATextClip { clip_id });
    };
    Ok(match edge {
        EdgeChoice::Start => text.entry_animation,
        EdgeChoice::End => text.exit_animation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::clip::TextStyle;
    use kadr_core::commands::{AddClip, AddTrack, CreatedObjectsExt, TrackPosition};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::Timestamp;
    use kadr_core::timeline::TrackKind;

    /// A session with a three-second title, and its id.
    fn session_with_a_title() -> (EditSession, ClipId) {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let clip_id = session
            .execute(AddClip::new(
                track_id,
                ClipContent::Text(TextContent::new(
                    "Lisbonne",
                    TimeSpan::from_whole_seconds(3),
                    TextStyle::default(),
                )),
                Timestamp::ZERO,
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        (session, clip_id)
    }

    fn animations_of(session: &EditSession, clip_id: ClipId) -> TextAnimationsView {
        let (_, clip) = session.project().timeline().find_clip(clip_id).unwrap();
        let ClipContent::Text(text) = &clip.content else {
            panic!("clip {clip_id} is a title");
        };
        TextAnimationsView::of(text)
    }

    #[test]
    fn choosing_a_kind_starts_a_new_animation_and_keeps_its_other_settings() {
        let (mut session, clip_id) = session_with_a_title();
        set_text_animation(
            &mut session,
            clip_id,
            EdgeChoice::Start,
            TextAnimationChanges {
                kind: Some(TextAnimationKindChoice::TypeOn),
                ..TextAnimationChanges::default()
            },
        )
        .unwrap();
        let entry = animations_of(&session, clip_id).entry.unwrap();
        assert_eq!(entry.kind, TextAnimationKindChoice::TypeOn);
        assert_eq!(entry.duration_ticks, NEW_TEXT_ANIMATION_DURATION.ticks());
        assert_eq!(animations_of(&session, clip_id).exit, None);
        assert_eq!(session.next_undo_label(), Some("setTextAnimation"));

        // A duration alone keeps the kind; a slide goes up unless told otherwise.
        let two_seconds = TimeSpan::from_whole_seconds(2).ticks();
        set_text_animation(
            &mut session,
            clip_id,
            EdgeChoice::Start,
            TextAnimationChanges {
                duration_ticks: Some(two_seconds),
                ..TextAnimationChanges::default()
            },
        )
        .unwrap();
        set_text_animation(
            &mut session,
            clip_id,
            EdgeChoice::Start,
            TextAnimationChanges {
                kind: Some(TextAnimationKindChoice::Slide),
                ..TextAnimationChanges::default()
            },
        )
        .unwrap();
        let entry = animations_of(&session, clip_id).entry.unwrap();
        assert_eq!(entry.kind, TextAnimationKindChoice::Slide);
        assert_eq!(entry.direction, Some(TextSlideDirectionChoice::Up));
        assert_eq!(entry.duration_ticks, two_seconds);

        // The direction changes alone, then survives a kind and back.
        set_text_animation(
            &mut session,
            clip_id,
            EdgeChoice::Start,
            TextAnimationChanges {
                direction: Some(TextSlideDirectionChoice::Left),
                ..TextAnimationChanges::default()
            },
        )
        .unwrap();
        let entry = animations_of(&session, clip_id).entry.unwrap();
        assert_eq!(entry.direction, Some(TextSlideDirectionChoice::Left));
    }

    #[test]
    fn the_exit_is_set_and_removed_on_its_own_in_one_step_each() {
        let (mut session, clip_id) = session_with_a_title();
        set_text_animation(
            &mut session,
            clip_id,
            EdgeChoice::End,
            TextAnimationChanges {
                kind: Some(TextAnimationKindChoice::Pop),
                ..TextAnimationChanges::default()
            },
        )
        .unwrap();
        assert_eq!(
            animations_of(&session, clip_id).exit.map(|exit| exit.kind),
            Some(TextAnimationKindChoice::Pop)
        );
        assert_eq!(animations_of(&session, clip_id).entry, None);
        remove_text_animation(&mut session, clip_id, EdgeChoice::End).unwrap();
        assert_eq!(animations_of(&session, clip_id).exit, None);
        assert_eq!(session.next_undo_label(), Some("removeTextAnimation"));
        session.undo().unwrap();
        assert!(animations_of(&session, clip_id).exit.is_some());
    }

    #[test]
    fn a_duration_the_engine_refuses_changes_nothing() {
        let (mut session, clip_id) = session_with_a_title();
        let too_long = TimeSpan::from_whole_seconds(61).ticks();
        let error = set_text_animation(
            &mut session,
            clip_id,
            EdgeChoice::Start,
            TextAnimationChanges {
                kind: Some(TextAnimationKindChoice::Fade),
                duration_ticks: Some(too_long),
                ..TextAnimationChanges::default()
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("60"), "{error}");
        assert_eq!(animations_of(&session, clip_id).entry, None);
    }

    #[test]
    fn a_clip_that_is_gone_is_refused() {
        let (mut session, _) = session_with_a_title();
        let error = remove_text_animation(&mut session, ClipId::from_raw(999), EdgeChoice::Start)
            .unwrap_err();
        assert!(matches!(error, EditError::ClipNotFound { .. }), "{error}");
    }
}
