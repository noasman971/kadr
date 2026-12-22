//! How `add_text` and `edit_text` are asked to move a text: its entry, its exit
//! and its loop (decision records 0050 and 0155).
//!
//! The names of the styles are the engine's own, read from it: a style added
//! there is offered to Claude at once.

use std::borrow::Cow;

use kadr_core::commands::ClipEdge;
use kadr_core::text_animation::{
    TextAnimation, TextAnimationSet, TextAnimationStyle, TextLoopAnimation, TextLoopStyle,
};
use kadr_core::transition::SlideDirection;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer};

use crate::output::ToolError;
use crate::time_input::positive_span_from_seconds;

/// The name that removes an animation.
const NO_ANIMATION: &str = "none";

/// How a text appears or disappears.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TextAnimationParameter {
    /// "none" removes the animation. Default: the text's current one ("fade" when it has none).
    /// Whole text: fade, slide, pop, zoom_in (grows), zoom_out (shrinks into place), blur_in,
    /// glow_in, spin_in, swing, stamp (falls and shakes), neon_flicker, wipe (uncovered from the
    /// left), stretch and tracking_expand (letters spread into place). Line by line: line_reveal
    /// (rises out of a hidden edge). Word by word: word_by_word, word_pop, elastic_slide. Letter
    /// by letter: type_on, cursor_typing, rise_by_letter, drop_by_letter, wave_in,
    /// bounce_by_letter, blur_by_letter, rotate_in, flip, random_letters.
    style: Option<TextAnimationStyleParameter>,
    /// With "slide": the way the text moves, "up" (default), "down", "left" or "right".
    direction: Option<TextSlideDirectionParameter>,
    /// How long it lasts, in seconds: more than 0, at most 60. Default: the current duration,
    /// 0.8 for a new animation. Longer than the text, entry and exit are shortened in
    /// proportion when drawn.
    duration_in_seconds: Option<f64>,
}

/// What a text does again and again while it stays.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TextLoopParameter {
    /// "none" stops it. Default: the text's current one ("pulse" when it has none). "wave" and
    /// "bounce" move the letters one after another; "rainbow" changes their colours.
    style: Option<TextLoopStyleParameter>,
    /// How long it takes to do it once, in seconds: 0.2 to 60, smaller is faster. Default: the
    /// current period, or the style's own for a new style (0.6 for shake to 8 for slow_zoom).
    period_in_seconds: Option<f64>,
}

/// An entry's or exit's style, or `None` for "none".
#[derive(Debug, Clone, Copy, PartialEq)]
struct TextAnimationStyleParameter(Option<TextAnimationStyle>);

/// A loop's style, or `None` for "none".
#[derive(Debug, Clone, Copy, PartialEq)]
struct TextLoopStyleParameter(Option<TextLoopStyle>);

fn animation_names() -> Vec<&'static str> {
    std::iter::once(NO_ANIMATION)
        .chain(TextAnimationStyle::ALL.map(|style| style.id()))
        .collect()
}

fn loop_names() -> Vec<&'static str> {
    std::iter::once(NO_ANIMATION)
        .chain(TextLoopStyle::ALL.map(TextLoopStyle::id))
        .collect()
}

fn unknown_name(name: &str, names: &[&str]) -> String {
    format!(
        "unknown style \"{name}\", expected one of: {}",
        names.join(", ")
    )
}

impl<'de> Deserialize<'de> for TextAnimationStyleParameter {
    fn deserialize<Source: Deserializer<'de>>(source: Source) -> Result<Self, Source::Error> {
        let name = String::deserialize(source)?;
        if name == NO_ANIMATION {
            return Ok(Self(None));
        }
        TextAnimationStyle::from_id(&name)
            .map(|style| Self(Some(style)))
            .ok_or_else(|| serde::de::Error::custom(unknown_name(&name, &animation_names())))
    }
}

impl<'de> Deserialize<'de> for TextLoopStyleParameter {
    fn deserialize<Source: Deserializer<'de>>(source: Source) -> Result<Self, Source::Error> {
        let name = String::deserialize(source)?;
        if name == NO_ANIMATION {
            return Ok(Self(None));
        }
        TextLoopStyle::from_id(&name)
            .map(|style| Self(Some(style)))
            .ok_or_else(|| serde::de::Error::custom(unknown_name(&name, &loop_names())))
    }
}

impl JsonSchema for TextAnimationStyleParameter {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "TextAnimationStyle".into()
    }

    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string", "enum": animation_names() })
    }
}

impl JsonSchema for TextLoopStyleParameter {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "TextLoopStyle".into()
    }

    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string", "enum": loop_names() })
    }
}

/// Which way a sliding text moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum TextSlideDirectionParameter {
    /// Moves up (comes from below).
    Up,
    /// Moves down (comes from above).
    Down,
    /// Moves to the left (comes from the right).
    Left,
    /// Moves to the right (comes from the left).
    Right,
}

impl From<TextSlideDirectionParameter> for SlideDirection {
    fn from(direction: TextSlideDirectionParameter) -> Self {
        match direction {
            TextSlideDirectionParameter::Up => SlideDirection::Up,
            TextSlideDirectionParameter::Down => SlideDirection::Down,
            TextSlideDirectionParameter::Left => SlideDirection::Left,
            TextSlideDirectionParameter::Right => SlideDirection::Right,
        }
    }
}

/// How long a new text animation lasts when Claude gives no duration (the
/// desktop app's default too).
const DEFAULT_TEXT_ANIMATION_LENGTH_IN_SECONDS: f64 = 0.8;

impl TextAnimationParameter {
    /// The animation at `edge` once this change is applied to `current`: `None`
    /// removes it.
    fn applied_to(
        self,
        edge: ClipEdge,
        current: Option<TextAnimation>,
    ) -> Result<Option<TextAnimation>, ToolError> {
        let parameter_name = match edge {
            ClipEdge::Start => "entry_animation",
            ClipEdge::End => "exit_animation",
        };
        let in_context = |message: &str| ToolError::new(format!("{parameter_name}: {message}"));
        let current_style = current.map(|animation| animation.style);
        let style = match self.style {
            Some(TextAnimationStyleParameter(None)) => {
                if self.direction.is_some() || self.duration_in_seconds.is_some() {
                    return Err(in_context(
                        "\"none\" removes the animation: give no direction nor \
                         duration_in_seconds with it",
                    ));
                }
                return Ok(None);
            }
            // A slide keeps the way it went.
            Some(TextAnimationStyleParameter(Some(asked))) => match current_style {
                Some(current) if current.id() == asked.id() => current,
                _ => asked,
            },
            None => current_style.unwrap_or(TextAnimationStyle::Fade),
        };
        let style = match (style, self.direction) {
            (_, None) => style,
            (TextAnimationStyle::Slide { .. }, Some(direction)) => TextAnimationStyle::Slide {
                direction: direction.into(),
            },
            (other, Some(_)) => {
                return Err(in_context(&format!(
                    "only a slide has a direction, and this animation is a {}: give \"style\": \
                     \"slide\" with the direction, or no direction",
                    other.display_name()
                )));
            }
        };
        let duration = match self.duration_in_seconds {
            Some(seconds) => positive_span_from_seconds("duration_in_seconds", seconds)
                .map_err(|error| error.in_context(parameter_name))?,
            None => match current {
                Some(animation) => animation.duration,
                None => positive_span_from_seconds(
                    "duration_in_seconds",
                    DEFAULT_TEXT_ANIMATION_LENGTH_IN_SECONDS,
                )?,
            },
        };
        Ok(Some(TextAnimation { style, duration }))
    }
}

impl TextLoopParameter {
    /// The loop once this change is applied to `current`: `None` removes it.
    fn applied_to(
        self,
        current: Option<TextLoopAnimation>,
    ) -> Result<Option<TextLoopAnimation>, ToolError> {
        let style = match self.style {
            Some(TextLoopStyleParameter(None)) => {
                if self.period_in_seconds.is_some() {
                    return Err(ToolError::new(
                        "loop_animation: \"none\" stops the animation: give no \
                         period_in_seconds with it",
                    ));
                }
                return Ok(None);
            }
            Some(TextLoopStyleParameter(Some(style))) => style,
            None => current.map_or(TextLoopStyle::Pulse, |looping| looping.style),
        };
        let period = match (self.period_in_seconds, current) {
            (Some(seconds), _) => positive_span_from_seconds("period_in_seconds", seconds)
                .map_err(|error| error.in_context("loop_animation"))?,
            (None, Some(current)) if current.style == style => current.period,
            (None, _) => style.default_period(),
        };
        Ok(Some(TextLoopAnimation { style, period }))
    }
}

/// The animation changes asked for a text.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TextAnimationParameters {
    pub(crate) entry: Option<TextAnimationParameter>,
    pub(crate) exit: Option<TextAnimationParameter>,
    pub(crate) looping: Option<TextLoopParameter>,
}

impl TextAnimationParameters {
    /// Whether no change is asked.
    pub(crate) fn is_empty(&self) -> bool {
        self.entry.is_none() && self.exit.is_none() && self.looping.is_none()
    }

    /// `current` with these changes.
    pub(crate) fn applied_to(
        self,
        current: TextAnimationSet,
    ) -> Result<TextAnimationSet, ToolError> {
        let mut animations = current;
        if let Some(entry) = self.entry {
            animations.entry = entry.applied_to(ClipEdge::Start, current.entry)?;
        }
        if let Some(looping) = self.looping {
            animations.looping = looping.applied_to(current.looping)?;
        }
        if let Some(exit) = self.exit {
            animations.exit = exit.applied_to(ClipEdge::End, current.exit)?;
        }
        Ok(animations)
    }
}
