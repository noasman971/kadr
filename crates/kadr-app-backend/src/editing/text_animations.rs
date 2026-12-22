//! How titles appear, live and disappear, from the *Animation* part of the
//! title inspector (docs/transitions-and-text-animations.md, "Text
//! animations").
//!
//! Each change is one undo step and names only what changes
//! ([`TextAnimationChanges`]); the rest is read from the project when the change
//! is applied, like the other inspector sections. The exit of each style
//! mirrors its entry when drawn (a typed-on title is erased from its last
//! letter): nothing here has to know it.

use kadr_core::clip::{ClipContent, TextContent};
use kadr_core::commands::{ClipEdge, SetTextAnimation, SetTextLoopAnimation};
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::project::Project;
use kadr_core::text_animation::{
    TextAnimation, TextAnimationStyle, TextLoopAnimation, TextLoopStyle,
};
use kadr_core::time::TimeSpan;
use kadr_core::transition::SlideDirection;
use serde::{Deserialize, Serialize};

use super::clip_settings::find_clip;
use super::{EdgeChoice, EditOutcome};

/// How long a new text animation lasts (Claude's `add_text` gives the same).
pub const NEW_TEXT_ANIMATION_DURATION: TimeSpan = TimeSpan::from_milliseconds(800);

/// Writes an enumeration of the interface (camelCase in JSON) for an
/// enumeration of the engine with the same names, and the way back.
macro_rules! choices_of {
    (
        $(#[$meta:meta])*
        $choice:ident for $style:ident {
            $($(#[$doc:meta])* $variant:ident,)+
        }
        $(with settings { $($(#[$other_doc:meta])* $other:ident,)+ })?
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub enum $choice {
            $($(#[$doc])* $variant,)+
            $($($(#[$other_doc])* $other,)+)?
        }

        impl From<$style> for $choice {
            fn from(style: $style) -> Self {
                match style {
                    $($style::$variant => Self::$variant,)+
                    $($($style::$other { .. } => Self::$other,)+)?
                }
            }
        }
    };
}

choices_of! {
    /// What a title does while it appears or disappears.
    TextAnimationKindChoice for TextAnimationStyle {
        /// The text fades in or out.
        Fade,
        /// The text grows from nothing, slightly overshoots its size and settles.
        Pop,
        /// The text grows into place while fading in.
        ZoomIn,
        /// The text shrinks into place from a larger size while fading in.
        ZoomOut,
        /// The text comes into focus.
        BlurIn,
        /// The text makes one turn on itself while growing into place.
        SpinIn,
        /// The text swings like a hanging sign, then comes to rest.
        Swing,
        /// The text falls from a large size onto the picture, which shakes.
        Stamp,
        /// The text is uncovered from left to right behind a soft edge.
        Wipe,
        /// A bright light around the letters calms down to their own glow.
        GlowIn,
        /// The letters stand far apart, stretched, and close in.
        Stretch,
        /// The letters start on top of each other and spread to their places.
        TrackingExpand,
        /// Each line rises out of a hidden edge under it.
        LineReveal,
        /// The words appear one after another.
        WordByWord,
        /// The words pop up one after another.
        WordPop,
        /// The words shoot in from the left one after another, and spring back.
        ElasticSlide,
        /// The letters appear one after another, as if typed.
        TypeOn,
        /// The letters are typed behind a blinking cursor.
        CursorTyping,
        /// The letters rise into place one after another while fading in.
        RiseByLetter,
        /// The letters fall into place one after another and bounce.
        DropByLetter,
        /// The letters come in riding a wave.
        WaveIn,
        /// The letters spring up from nothing one after another.
        BounceByLetter,
        /// The letters come into focus one after another.
        BlurByLetter,
        /// The letters turn upright one after another.
        RotateIn,
        /// The letters turn over one after another, like cards.
        Flip,
        /// The letters fade in, in no particular order.
        RandomLetters,
        /// The letters light up like a neon sign that hesitates.
        NeonFlicker,
    }
    with settings {
        /// Glides into place while fading in, and on the same way when leaving.
        Slide,
    }
}

choices_of! {
    /// What a title does again and again while it stays.
    TextLoopKindChoice for TextLoopStyle {
        /// The text grows and shrinks slightly, like a heartbeat.
        Pulse,
        /// The text drifts gently up and down.
        Float,
        /// The text rocks from side to side, hung from above.
        Swing,
        /// The letters ride a wave.
        Wave,
        /// The letters hop one after another.
        Bounce,
        /// The text trembles.
        Shake,
        /// The text goes out and comes back.
        Blink,
        /// Letters go out for an instant, like a tired neon sign.
        NeonFlicker,
        /// The light around the letters breathes.
        GlowPulse,
        /// The colours of the rainbow run through the letters.
        Rainbow,
        /// The letters squash and stretch like jelly.
        Jelly,
        /// The text comes slowly closer, then goes back.
        SlowZoom,
    }
}

impl TextAnimationKindChoice {
    /// The engine's style of this kind; `direction` is a slide's.
    pub fn style(self, direction: TextSlideDirectionChoice) -> TextAnimationStyle {
        if self == Self::Slide {
            return TextAnimationStyle::Slide {
                direction: direction.into(),
            };
        }
        TextAnimationStyle::ALL
            .into_iter()
            .find(|style| Self::from(*style) == self)
            .unwrap_or(TextAnimationStyle::Fade)
    }
}

impl TextLoopKindChoice {
    /// The engine's style of this kind.
    pub fn style(self) -> TextLoopStyle {
        TextLoopStyle::ALL
            .into_iter()
            .find(|style| Self::from(*style) == self)
            .unwrap_or(TextLoopStyle::Pulse)
    }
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
        let direction = match animation.style {
            TextAnimationStyle::Slide { direction } => Some(direction.into()),
            _ => None,
        };
        Self {
            kind: animation.style.into(),
            direction,
            duration_ticks: animation.duration.ticks(),
        }
    }
}

/// A looping text animation as the interface shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextLoopView {
    /// What the title does.
    pub kind: TextLoopKindChoice,
    /// How long it takes to do it once.
    pub period_ticks: u64,
}

impl TextLoopView {
    /// The view of `looping`.
    pub fn of(looping: TextLoopAnimation) -> Self {
        Self {
            kind: looping.style.into(),
            period_ticks: looping.period.ticks(),
        }
    }
}

/// How a title appears, lives and disappears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextAnimationsView {
    /// Over its first moments.
    pub entry: Option<TextAnimationView>,
    /// Between the two, again and again.
    #[serde(rename = "loop")]
    pub looping: Option<TextLoopView>,
    /// Over its last moments.
    pub exit: Option<TextAnimationView>,
}

impl TextAnimationsView {
    /// The animations of a title.
    pub fn of(text: &TextContent) -> Self {
        Self {
            entry: text.entry_animation.map(TextAnimationView::of),
            looping: text.loop_animation.map(TextLoopView::of),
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
        let direction = self
            .direction
            .or(current_view.direction)
            .unwrap_or(TextSlideDirectionChoice::Up);
        let style = self.kind.unwrap_or(current_view.kind).style(direction);
        TextAnimation {
            style,
            duration: self
                .duration_ticks
                .map_or(current.duration, TimeSpan::from_ticks),
        }
    }
}

/// The settings of a looping text animation that change; the others keep the
/// value they have in the project when the change is applied.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextLoopChanges {
    /// What the title does. Another kind starts at its own speed, unless a
    /// period is given too.
    pub kind: Option<TextLoopKindChoice>,
    /// How long it takes to do it once.
    pub period_ticks: Option<u64>,
}

impl TextLoopChanges {
    /// `current` (or a new pulse) with these changes.
    fn applied_to(self, current: Option<TextLoopAnimation>) -> TextLoopAnimation {
        let style = match (self.kind, current) {
            (Some(kind), _) => kind.style(),
            (None, Some(current)) => current.style,
            (None, None) => TextLoopStyle::Pulse,
        };
        let kept_period = current
            .filter(|current| current.style == style)
            .map(|current| current.period);
        TextLoopAnimation {
            style,
            period: self
                .period_ticks
                .map(TimeSpan::from_ticks)
                .or(kept_period)
                .unwrap_or(style.default_period()),
        }
    }
}

/// Sets or changes what a title does while it stays, as one undo step
/// (`setTextLoop`).
///
/// # Errors
///
/// The clip is gone or is not a title, or the engine refuses the period (under
/// 0.2 s or over 60 s).
pub fn set_text_loop(
    session: &mut EditSession,
    clip_id: ClipId,
    changes: TextLoopChanges,
) -> Result<EditOutcome, EditError> {
    session.transaction("setTextLoop", |transaction| {
        let current = title_content(transaction.project(), clip_id)?.loop_animation;
        let looping = changes.applied_to(current);
        transaction.execute(SetTextLoopAnimation::new(clip_id, Some(looping)))?;
        Ok(EditOutcome::default())
    })
}

/// Removes what a title does while it stays: it then stands still
/// (`removeTextLoop`).
///
/// # Errors
///
/// The clip is gone or is not a title.
pub fn remove_text_loop(
    session: &mut EditSession,
    clip_id: ClipId,
) -> Result<EditOutcome, EditError> {
    session.transaction("removeTextLoop", |transaction| {
        title_content(transaction.project(), clip_id)?;
        transaction.execute(SetTextLoopAnimation::new(clip_id, None))?;
        Ok(EditOutcome::default())
    })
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
    let text = title_content(project, clip_id)?;
    Ok(match edge {
        EdgeChoice::Start => text.entry_animation,
        EdgeChoice::End => text.exit_animation,
    })
}

fn title_content(project: &Project, clip_id: ClipId) -> Result<&TextContent, EditError> {
    let (_, clip) = find_clip(project, clip_id)?;
    match &clip.content {
        ClipContent::Text(text) => Ok(text),
        _ => Err(EditError::NotATextClip { clip_id }),
    }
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
    fn every_style_of_the_engine_has_its_choice_and_name() {
        let mut names = std::collections::HashSet::new();
        for style in TextAnimationStyle::ALL {
            let kind = TextAnimationKindChoice::from(style);
            let back = kind.style(TextSlideDirectionChoice::Up);
            assert_eq!(back.id(), style.id());
            names.insert(serde_json::to_string(&kind).unwrap());
        }
        assert_eq!(names.len(), TextAnimationStyle::ALL.len());
        assert!(names.contains("\"riseByLetter\""));
        for style in TextLoopStyle::ALL {
            assert_eq!(TextLoopKindChoice::from(style).style(), style);
        }
    }

    #[test]
    fn a_loop_starts_at_its_own_speed_and_changes_one_setting_at_a_time() {
        let (mut session, clip_id) = session_with_a_title();
        let set = |session: &mut EditSession, kind, period_ticks| {
            set_text_loop(session, clip_id, TextLoopChanges { kind, period_ticks }).unwrap();
        };
        let looping = |session: &EditSession| animations_of(session, clip_id).looping.unwrap();

        set(&mut session, Some(TextLoopKindChoice::Wave), None);
        let wave = looping(&session);
        assert_eq!(wave.kind, TextLoopKindChoice::Wave);
        assert_eq!(
            wave.period_ticks,
            TextLoopStyle::Wave.default_period().ticks()
        );
        assert_eq!(session.next_undo_label(), Some("setTextLoop"));

        // The speed alone keeps the kind; another kind comes at its own speed.
        let three_seconds = TimeSpan::from_whole_seconds(3).ticks();
        set(&mut session, None, Some(three_seconds));
        assert_eq!(looping(&session).kind, TextLoopKindChoice::Wave);
        assert_eq!(looping(&session).period_ticks, three_seconds);
        set(&mut session, Some(TextLoopKindChoice::Shake), None);
        assert_eq!(
            looping(&session).period_ticks,
            TextLoopStyle::Shake.default_period().ticks()
        );

        remove_text_loop(&mut session, clip_id).unwrap();
        assert_eq!(animations_of(&session, clip_id).looping, None);
        assert_eq!(session.next_undo_label(), Some("removeTextLoop"));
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
