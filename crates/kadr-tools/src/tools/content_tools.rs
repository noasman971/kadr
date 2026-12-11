//! Content tools: texts, colour adjustments, colour LUTs, removing effects.

use std::path::{Path, PathBuf};

use kadr_core::clip::{
    AnimatableProperty, Clip, ClipContent, TextAlignment, TextContent, TextStyle,
};
use kadr_core::commands::{
    AddClip, AddEffect, ClipEdge, CreatedObjectsExt, RemoveEffect, ReplaceEffect,
    SetClipPropertyValue, SetClipText, SetTextAnimation,
};
use kadr_core::effect::{ColorAdjustment, ColorLut, Effect, EffectKind};
use kadr_core::history::Transaction;
use kadr_core::ids::{ClipId, EffectId, TrackId};
use kadr_core::project::Project;
use kadr_core::text_animation::{TextAnimation, TextAnimationStyle};
use kadr_core::text_style::TextStyleChanges;
use kadr_core::time::Timestamp;
use kadr_core::timeline::{Track, TrackKind};
use kadr_core::transition::SlideDirection;
use kadr_engine::color_grading::{ColorTableSummary, load_color_lookup_table};
use kadr_engine::title_style_presets::find_title_style_preset;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::catalog::{ToolEffect, ToolEntry, declare_tool};
use crate::output::{ToolError, ToolOutput};
use crate::time_input::{positive_span_from_seconds, timestamp_from_seconds};
use crate::toolbox::ToolCall;
use crate::tools::common::parse_color;
use crate::tools::text_style_parameters::TitleStyleParameters;
use crate::tools::timeline_tools::{clip_details, is_free, missing_created_object};

/// The content tools.
pub(crate) fn content_tools() -> Vec<ToolEntry> {
    vec![
        declare_tool(
            "add_text",
            "Add a text or title",
            ADD_TEXT_DESCRIPTION,
            ToolEffect::ChangesProject,
            add_text,
        ),
        declare_tool(
            "edit_text",
            "Change a text",
            EDIT_TEXT_DESCRIPTION,
            ToolEffect::ChangesProject,
            edit_text,
        ),
        declare_tool(
            "add_color_adjustment",
            "Adjust colours",
            ADD_COLOR_ADJUSTMENT_DESCRIPTION,
            ToolEffect::ChangesProject,
            add_color_adjustment,
        ),
        declare_tool(
            "add_color_lut",
            "Apply a colour LUT (.cube)",
            ADD_COLOR_LUT_DESCRIPTION,
            ToolEffect::ChangesProject,
            add_color_lut,
        ),
        declare_tool(
            "remove_effect",
            "Remove an effect",
            REMOVE_EFFECT_DESCRIPTION,
            ToolEffect::ChangesProject,
            remove_effect,
        ),
    ]
}

// ----- add_text -----

const ADD_TEXT_DESCRIPTION: &str = "\
Adds a text (a title, a caption) shown over the video from start_time_in_seconds for \
duration_in_seconds. It goes on a video track above the videos (created if needed), centred \
unless center_x/center_y are given: canvas pixels from the top-left corner, so on a 1080×1920 \
canvas a title near the top is center_y_in_pixels 300. Line breaks (\\n) start new lines. The \
default size is one sixteenth of the canvas height. Its look: a \"preset\" (a named style from \
list_title_styles, such as \"bold_outline\" or \"neon\") and/or a \"style\" object (bold, \
italic, underline, case, letter and line spacing, outline, shadow, glow, background box); the \
preset is applied first, then the other values. entry_animation and exit_animation make it \
appear and disappear (fade, slide, pop, type_on, word_by_word; an exit mirrors its entry: a \
typed text is erased from its last letter). Check the result with get_frame, inside the \
animations too.

Example: {\"text\": \"Summer 2026\", \"start_time_in_seconds\": 0, \"duration_in_seconds\": 3, \
\"font_size_in_pixels\": 120, \"center_y_in_pixels\": 300, \"style\": {\"bold\": true, \
\"case\": \"uppercase\", \"shadow\": {\"softness_in_pixels\": 12}}, \
\"entry_animation\": {\"style\": \"type_on\", \"duration_in_seconds\": 1}}";

/// Parameters of `add_text`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddTextParameters {
    /// The words to show. "\n" starts a new line.
    text: String,
    /// When the text appears on the timeline, in seconds. Default 0.
    start_time_in_seconds: Option<f64>,
    /// How long it stays, in seconds. Default 3.
    duration_in_seconds: Option<f64>,
    /// The video track to put it on. Default: a text track above the videos.
    track_id: Option<u64>,
    /// Text height in canvas pixels, 1 to 2000. Default: canvas height ÷ 16.
    font_size_in_pixels: Option<f32>,
    /// "#RRGGBB" or "#RRGGBBAA". Default white "#FFFFFF".
    color: Option<String>,
    /// A font installed on the computer. Default "Inter" (bundled with Kadr).
    font_family: Option<String>,
    /// Alignment of the lines: "left", "center" (default) or "right".
    alignment: Option<AlignmentParameter>,
    /// Horizontal position of the text's centre, in canvas pixels from the left. Default: centre.
    center_x_in_pixels: Option<f32>,
    /// Vertical position of the text's centre, in canvas pixels from the top. Default: centre.
    center_y_in_pixels: Option<f32>,
    /// A named look from list_title_styles ("bold_outline", "neon", or a style the user saved), applied before the other values. It keeps the text's size and alignment.
    preset: Option<String>,
    /// Bold, italic, underline, case, spacing, outline, shadow, glow and background box.
    style: Option<TitleStyleParameters>,
    /// How the text appears, over its first moments. Default: at once, without animation.
    entry_animation: Option<TextAnimationParameter>,
    /// How the text disappears, over its last moments. Default: at once, without animation.
    exit_animation: Option<TextAnimationParameter>,
}

/// How a text appears or disappears.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TextAnimationParameter {
    /// "fade", "slide", "pop", "type_on" (letters one after another), "word_by_word", or "none"
    /// to remove the animation. Default: the text's current one ("fade" when it has none).
    style: Option<TextAnimationStyleParameter>,
    /// With "slide": the way the text moves, "up" (default), "down", "left" or "right".
    direction: Option<TextSlideDirectionParameter>,
    /// How long it lasts, in seconds: more than 0, at most 60. Default: the current duration,
    /// 0.8 for a new animation. Longer than the text, entry and exit are shortened in
    /// proportion when drawn.
    duration_in_seconds: Option<f64>,
}

/// What a text does while it appears or disappears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum TextAnimationStyleParameter {
    /// No animation: the text appears or disappears at once.
    None,
    /// Fades in or out.
    Fade,
    /// Glides into place over 1.5 font sizes while fading in, and on the same way when leaving.
    Slide,
    /// Grows from nothing, overshoots by about 10 % and settles; shrinks away the same way.
    Pop,
    /// Letters appear one after another, as if typed; erased from the last one when leaving.
    TypeOn,
    /// Words appear one after another; disappear from the last one when leaving.
    WordByWord,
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
        if self.style == Some(TextAnimationStyleParameter::None) {
            if self.direction.is_some() || self.duration_in_seconds.is_some() {
                return Err(in_context(
                    "\"none\" removes the animation: give no direction nor duration_in_seconds \
                     with it",
                ));
            }
            return Ok(None);
        }
        let current_direction = current.and_then(|animation| match animation.style {
            TextAnimationStyle::Slide { direction } => Some(direction),
            _ => None,
        });
        let style = match self.style {
            Some(TextAnimationStyleParameter::None) | None => current
                .map(|animation| animation.style)
                .unwrap_or(TextAnimationStyle::Fade),
            Some(TextAnimationStyleParameter::Fade) => TextAnimationStyle::Fade,
            Some(TextAnimationStyleParameter::Slide) => TextAnimationStyle::Slide {
                direction: current_direction.unwrap_or(SlideDirection::Up),
            },
            Some(TextAnimationStyleParameter::Pop) => TextAnimationStyle::Pop,
            Some(TextAnimationStyleParameter::TypeOn) => TextAnimationStyle::TypeOn,
            Some(TextAnimationStyleParameter::WordByWord) => TextAnimationStyle::WordByWord,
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

/// The animation changes asked for a text, as commands for its two edges.
fn text_animation_changes(
    entry: Option<TextAnimationParameter>,
    exit: Option<TextAnimationParameter>,
    current: Option<&TextContent>,
) -> Result<Vec<(ClipEdge, Option<TextAnimation>)>, ToolError> {
    let mut changes = Vec::new();
    for (edge, parameter, current_animation) in [
        (
            ClipEdge::Start,
            entry,
            current.and_then(|text| text.entry_animation),
        ),
        (
            ClipEdge::End,
            exit,
            current.and_then(|text| text.exit_animation),
        ),
    ] {
        if let Some(parameter) = parameter {
            changes.push((edge, parameter.applied_to(edge, current_animation)?));
        }
    }
    Ok(changes)
}

/// Alignment of text lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum AlignmentParameter {
    /// Lines start on the left.
    Left,
    /// Lines are centred.
    Center,
    /// Lines end on the right.
    Right,
}

impl From<AlignmentParameter> for TextAlignment {
    fn from(alignment: AlignmentParameter) -> Self {
        match alignment {
            AlignmentParameter::Left => TextAlignment::Left,
            AlignmentParameter::Center => TextAlignment::Center,
            AlignmentParameter::Right => TextAlignment::Right,
        }
    }
}

const DEFAULT_TEXT_DURATION_IN_SECONDS: f64 = 3.0;
/// The default font size is the canvas height divided by this.
const CANVAS_HEIGHTS_PER_DEFAULT_FONT_SIZE: f32 = 16.0;
/// The name of the track created for texts.
const TEXT_TRACK_NAME: &str = "Texts";

fn add_text(
    toolbox: &mut ToolCall<'_>,
    parameters: AddTextParameters,
) -> Result<ToolOutput, ToolError> {
    let project = toolbox.require_project()?;
    let start = timestamp_from_seconds(
        "start_time_in_seconds",
        parameters.start_time_in_seconds.unwrap_or(0.0),
    )?;
    let duration = positive_span_from_seconds(
        "duration_in_seconds",
        parameters
            .duration_in_seconds
            .unwrap_or(DEFAULT_TEXT_DURATION_IN_SECONDS),
    )?;
    let canvas = project.settings().canvas_size;
    let default_style = TextStyle {
        font_size_in_pixels: canvas.height_in_pixels as f32 / CANVAS_HEIGHTS_PER_DEFAULT_FONT_SIZE,
        ..TextStyle::default()
    };
    let look = RequestedLook::new(
        parameters.preset.as_deref(),
        TopLevelStyle {
            font_size_in_pixels: parameters.font_size_in_pixels,
            color: parameters.color.as_deref(),
            font_family: parameters.font_family.as_deref(),
            alignment: parameters.alignment,
        },
        parameters.style.as_ref(),
    )?;
    let style = look.applied_to(toolbox, &default_style)?;
    let project = toolbox.require_project()?;
    let track = match parameters.track_id {
        Some(raw_track_id) => Some(project.require_track(TrackId::from_raw(raw_track_id))?.id),
        None => text_track_with_room(project, start, start + duration),
    };
    let canvas_centre = (
        canvas.width_in_pixels as f32 / 2.0,
        canvas.height_in_pixels as f32 / 2.0,
    );
    let position_offsets = [
        (
            AnimatableProperty::PositionX,
            parameters.center_x_in_pixels.map(|x| x - canvas_centre.0),
        ),
        (
            AnimatableProperty::PositionY,
            parameters.center_y_in_pixels.map(|y| y - canvas_centre.1),
        ),
    ];
    let animations =
        text_animation_changes(parameters.entry_animation, parameters.exit_animation, None)?;
    let content = ClipContent::Text(TextContent::new(parameters.text.clone(), duration, style));
    let label = format!("Add the text \"{}\"", short_text(&parameters.text));
    let clip_id = toolbox.change_project(&label, |transaction| {
        let track_id = match track {
            Some(track_id) => track_id,
            None => create_text_track(transaction)?,
        };
        let created = transaction.execute(AddClip::new(track_id, content, start))?;
        let clip_id = created
            .first_clip_id()
            .ok_or_else(|| missing_created_object("clip"))?;
        for (property, offset) in position_offsets {
            if let Some(offset) = offset {
                transaction.execute(SetClipPropertyValue::new(clip_id, property, offset))?;
            }
        }
        for (edge, animation) in animations {
            if animation.is_some() {
                transaction.execute(SetTextAnimation::new(clip_id, edge, animation))?;
            }
        }
        Ok(clip_id)
    })?;
    let view = clip_details(toolbox.require_project()?, clip_id)?;
    Ok(ToolOutput::message_with_details(
        format!(
            "Added text clip {clip_id} on track {}, from {} s to {} s. Look at it with get_frame.",
            view.track_id,
            view.summary.timeline_start_in_seconds,
            view.summary.timeline_end_in_seconds
        ),
        &view,
    ))
}

/// The highest video track holding only texts with room for `start`..`end`.
fn text_track_with_room(project: &Project, start: Timestamp, end: Timestamp) -> Option<TrackId> {
    let holds_only_texts = |track: &Track| {
        track
            .clips()
            .iter()
            .all(|clip| matches!(clip.content, ClipContent::Text(_)))
    };
    let top_video_track = project
        .timeline()
        .tracks()
        .iter()
        .rev()
        .find(|track| track.kind == TrackKind::Video)?;
    let is_usable = !top_video_track.clips().is_empty()
        && holds_only_texts(top_video_track)
        && is_free(top_video_track, start, end, None);
    is_usable.then_some(top_video_track.id)
}

fn create_text_track(transaction: &mut Transaction<'_>) -> Result<TrackId, ToolError> {
    let created = transaction.execute(
        kadr_core::commands::AddTrack::new(
            TrackKind::Video,
            kadr_core::commands::TrackPosition::Top,
        )
        .named(TEXT_TRACK_NAME),
    )?;
    Ok(created
        .first_track_id()
        .ok_or_else(|| missing_created_object("track"))?)
}

/// The first words of a text, for history labels.
fn short_text(text: &str) -> String {
    const LABEL_CHARACTER_COUNT: usize = 30;
    let first_line = text.lines().next().unwrap_or_default();
    if first_line.chars().count() <= LABEL_CHARACTER_COUNT && !text.contains('\n') {
        return first_line.to_string();
    }
    let shortened: String = first_line.chars().take(LABEL_CHARACTER_COUNT).collect();
    format!("{shortened}…")
}

/// The font, size, colour and alignment a text tool was given.
struct TopLevelStyle<'parameters> {
    font_size_in_pixels: Option<f32>,
    color: Option<&'parameters str>,
    font_family: Option<&'parameters str>,
    alignment: Option<AlignmentParameter>,
}

/// The look a text tool asks for: a preset, applied first, then the values
/// given.
struct RequestedLook<'parameters> {
    preset: Option<&'parameters str>,
    changes: TextStyleChanges,
}

impl<'parameters> RequestedLook<'parameters> {
    fn new(
        preset: Option<&'parameters str>,
        top_level: TopLevelStyle<'_>,
        style: Option<&TitleStyleParameters>,
    ) -> Result<Self, ToolError> {
        let mut changes = TextStyleChanges::default();
        if let Some(style) = style {
            style.add_to(&mut changes)?;
        }
        changes.font_size_in_pixels = top_level.font_size_in_pixels;
        changes.color = top_level
            .color
            .map(|color| parse_color("color", color))
            .transpose()?;
        changes.font_family = top_level
            .font_family
            .map(|family| family.trim().to_string());
        changes.alignment = top_level.alignment.map(TextAlignment::from);
        Ok(Self { preset, changes })
    }

    fn is_empty(&self) -> bool {
        self.preset.is_none() && self.changes.is_empty()
    }

    /// `current` with this look. A preset takes the size given (or
    /// `current`'s) and scales its lengths to it.
    fn applied_to(
        &self,
        toolbox: &ToolCall<'_>,
        current: &TextStyle,
    ) -> Result<TextStyle, ToolError> {
        let Some(preset_name) = self.preset else {
            return Ok(self.changes.applied_to(current));
        };
        let preset = find_title_style_preset(preset_name, toolbox.title_style_presets_file())
            .map_err(|error| ToolError::new(error.to_string()))?
            .ok_or_else(|| {
                ToolError::new(format!(
                    "there is no title style called \"{}\"; list_title_styles lists them",
                    preset_name.trim()
                ))
            })?;
        let sized = TextStyle {
            font_size_in_pixels: self
                .changes
                .font_size_in_pixels
                .unwrap_or(current.font_size_in_pixels),
            ..current.clone()
        };
        Ok(self.changes.applied_to(&preset.applied_to(&sized)))
    }
}

// ----- edit_text -----

const EDIT_TEXT_DESCRIPTION: &str = "\
Changes the words, the look or the animations of a text clip. Omitted values are unchanged. \
\"preset\" gives it a named look from list_title_styles (keeping its size and alignment), \
applied before the other values; \"style\" changes bold, italic, underline, case, spacing, \
outline, shadow, glow or the background box (an effect object with \"enabled\": false removes \
that effect). entry_animation and exit_animation change how it appears and disappears: only \
the settings given change (a new duration keeps the style), and \"style\": \"none\" removes one. \
To move it, use set_transform; to change when it shows, move_clip or trim_clip. \
Example: {\"clip_id\": 9, \"text\": \"Summer\\n2026\", \"color\": \"#FFD400\", \
\"style\": {\"outline\": {\"color\": \"#000000\", \"width_in_pixels\": 6}, \"glow\": {\"enabled\": false}}} or \
{\"clip_id\": 9, \"entry_animation\": {\"style\": \"slide\", \"direction\": \"up\"}, \
\"exit_animation\": {\"style\": \"none\"}}";

/// Parameters of `edit_text`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EditTextParameters {
    /// The text clip, from get_timeline. Example: 9.
    clip_id: u64,
    /// The new words. "\n" starts a new line.
    text: Option<String>,
    /// Text height in canvas pixels, 1 to 2000.
    font_size_in_pixels: Option<f32>,
    /// "#RRGGBB" or "#RRGGBBAA".
    color: Option<String>,
    /// A font installed on the computer, or "Inter" (bundled).
    font_family: Option<String>,
    /// "left", "center" or "right".
    alignment: Option<AlignmentParameter>,
    /// A named look from list_title_styles, applied before the other values. It keeps the text's size and alignment.
    preset: Option<String>,
    /// Bold, italic, underline, case, spacing, outline, shadow, glow and background box.
    style: Option<TitleStyleParameters>,
    /// How the text appears: the settings given change, the others stay. {"style": "none"}
    /// removes the animation.
    entry_animation: Option<TextAnimationParameter>,
    /// How the text disappears: the settings given change, the others stay. {"style": "none"}
    /// removes the animation.
    exit_animation: Option<TextAnimationParameter>,
}

fn edit_text(
    toolbox: &mut ToolCall<'_>,
    parameters: EditTextParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let (_, clip) = toolbox.require_project()?.require_clip(clip_id)?;
    let ClipContent::Text(current) = &clip.content else {
        return Err(ToolError::new(format!(
            "clip {clip_id} is not a text clip; add a text with add_text"
        )));
    };
    let current = current.clone();
    let look = RequestedLook::new(
        parameters.preset.as_deref(),
        TopLevelStyle {
            font_size_in_pixels: parameters.font_size_in_pixels,
            color: parameters.color.as_deref(),
            font_family: parameters.font_family.as_deref(),
            alignment: parameters.alignment,
        },
        parameters.style.as_ref(),
    )?;
    let changes_words_or_style = parameters.text.is_some() || !look.is_empty();
    if !changes_words_or_style
        && parameters.entry_animation.is_none()
        && parameters.exit_animation.is_none()
    {
        return Err(ToolError::new(
            "nothing to change: give text, font_size_in_pixels, color, font_family, alignment, \
             preset, style, entry_animation or exit_animation",
        ));
    }
    let style = look.applied_to(toolbox, &current.style)?;
    let new_text = parameters
        .text
        .clone()
        .unwrap_or_else(|| current.text.clone());
    let animations = text_animation_changes(
        parameters.entry_animation,
        parameters.exit_animation,
        Some(&current),
    )?;
    toolbox.change_project(&format!("Edit text clip {clip_id}"), |transaction| {
        if changes_words_or_style {
            transaction.execute(SetClipText::new(clip_id, new_text).with_style(style))?;
        }
        for (edge, animation) in animations {
            transaction.execute(SetTextAnimation::new(clip_id, edge, animation))?;
        }
        Ok(())
    })?;
    let view = clip_details(toolbox.require_project()?, clip_id)?;
    Ok(ToolOutput::message_with_details(
        format!("Text clip {clip_id} changed."),
        &view,
    ))
}

// ----- add_color_adjustment -----

const ADD_COLOR_ADJUSTMENT_DESCRIPTION: &str = "\
Adjusts the colours of a video or image clip: exposure in photographic stops (+1 twice as \
bright, −1 half), contrast and saturation as multipliers (1 unchanged, 0 flat grey / black and \
white, 2 strong), highlights and shadows from −1 (darker) to 1 (brighter) for the light or dark \
tones only, hue_in_degrees from −180 to 180 (turns every colour around the colour wheel: 120 \
makes red green), temperature from −1 (cooler, bluer) to 1 (warmer, more orange), tint from −1 \
(greener) to 1 (more magenta). Applied in that order: exposure, contrast, highlights and \
shadows, saturation, hue, temperature, tint. Omitted values stay neutral. Give effect_id to \
change an existing colour adjustment instead of adding one (see get_clip). Check with get_frame \
without clip_id (a clip's own pictures are shown before colour). \
Example: {\"clip_id\": 3, \"exposure_in_stops\": 0.3, \"shadows\": 0.2, \"saturation\": 1.2, \
\"temperature\": 0.1}";

/// Parameters of `add_color_adjustment`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddColorAdjustmentParameters {
    /// The video or image clip, from get_timeline. Example: 3.
    clip_id: u64,
    /// Brightness change in stops, from −5 to 5. Default 0.
    exposure_in_stops: Option<f32>,
    /// Contrast multiplier from 0 to 4. Default 1.
    contrast: Option<f32>,
    /// Saturation multiplier from 0 to 4. Default 1.
    saturation: Option<f32>,
    /// White balance from −1 (cooler) to 1 (warmer). Default 0.
    temperature: Option<f32>,
    /// Green–magenta balance from −1 (greener) to 1 (more magenta). Default 0.
    tint: Option<f32>,
    /// Turns every colour around the colour wheel, from −180 to 180 degrees. Default 0.
    hue_in_degrees: Option<f32>,
    /// Brightens (positive) or darkens the light tones, from −1 to 1. Default 0.
    highlights: Option<f32>,
    /// Brightens (positive) or darkens the dark tones, from −1 to 1. Default 0.
    shadows: Option<f32>,
    /// An existing colour adjustment of this clip to change instead of adding a new one.
    effect_id: Option<u64>,
}

fn add_color_adjustment(
    toolbox: &mut ToolCall<'_>,
    parameters: AddColorAdjustmentParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let (_, clip) = toolbox.require_project()?.require_clip(clip_id)?;
    let replaced = match parameters.effect_id {
        Some(raw_effect_id) => Some(existing_color_adjustment(
            clip,
            EffectId::from_raw(raw_effect_id),
        )?),
        None => None,
    };
    let base = replaced.map_or(ColorAdjustment::NEUTRAL, |(_, adjustment)| adjustment);
    let adjustment = ColorAdjustment {
        exposure_in_stops: parameters
            .exposure_in_stops
            .unwrap_or(base.exposure_in_stops),
        contrast_multiplier: parameters.contrast.unwrap_or(base.contrast_multiplier),
        saturation_multiplier: parameters.saturation.unwrap_or(base.saturation_multiplier),
        temperature_shift: parameters.temperature.unwrap_or(base.temperature_shift),
        tint_shift: parameters.tint.unwrap_or(base.tint_shift),
        hue_shift_in_degrees: parameters
            .hue_in_degrees
            .unwrap_or(base.hue_shift_in_degrees),
        highlights_shift: parameters.highlights.unwrap_or(base.highlights_shift),
        shadows_shift: parameters.shadows.unwrap_or(base.shadows_shift),
    };
    let kind = EffectKind::ColorAdjustment(adjustment);
    let effect_id = toolbox.change_project(
        &format!("Adjust the colours of clip {clip_id}"),
        |transaction| match replaced {
            Some((effect_id, _)) => {
                transaction.execute(ReplaceEffect::new(clip_id, effect_id, kind))?;
                Ok(effect_id)
            }
            None => {
                let created = transaction.execute(AddEffect::new(clip_id, kind))?;
                Ok(created
                    .first_effect_id()
                    .ok_or_else(|| missing_created_object("effect"))?)
            }
        },
    )?;
    let view = clip_details(toolbox.require_project()?, clip_id)?;
    Ok(ToolOutput::message_with_details(
        format!(
            "Colour adjustment {effect_id} applied to clip {clip_id}. Look at it with get_frame."
        ),
        &view.effect_details,
    ))
}

/// The effect `effect_id` of the clip.
fn existing_effect(clip: &Clip, effect_id: EffectId) -> Result<&Effect, ToolError> {
    clip.effects
        .iter()
        .find(|effect| effect.id == effect_id)
        .ok_or_else(|| {
            ToolError::from(kadr_core::error::EditError::EffectNotFound {
                clip_id: clip.id,
                effect_id,
                existing_effect_ids: clip.effects.iter().map(|effect| effect.id).collect(),
            })
        })
}

/// The refusal for an effect of the wrong kind.
fn not_an_effect_of_kind(clip: &Clip, effect: &Effect, wanted_kind: &str) -> ToolError {
    ToolError::new(format!(
        "effect {} of clip {} is a {}, not a {wanted_kind}",
        effect.id,
        clip.id,
        effect.kind.display_name()
    ))
}

/// The colour adjustment `effect_id` of the clip.
fn existing_color_adjustment(
    clip: &Clip,
    effect_id: EffectId,
) -> Result<(EffectId, ColorAdjustment), ToolError> {
    let effect = existing_effect(clip, effect_id)?;
    match &effect.kind {
        EffectKind::ColorAdjustment(adjustment) => Ok((effect_id, *adjustment)),
        EffectKind::ColorLut(_)
        | EffectKind::TrackedBlur(_)
        | EffectKind::Stabilization(_)
        | EffectKind::ChromaKey(_)
        | EffectKind::Sharpen(_)
        | EffectKind::Vignette(_)
        | EffectKind::Equalizer(_)
        | EffectKind::Echo(_)
        | EffectKind::Reverb(_)
        | EffectKind::PitchShift(_) => {
            Err(not_an_effect_of_kind(clip, effect, "colour adjustment"))
        }
    }
}

// ----- add_color_lut -----

const ADD_COLOR_LUT_DESCRIPTION: &str = "\
Gives a video or image clip the look of a colour LUT file in the .cube format (exported by \
DaVinci Resolve, Premiere and most grading tools; 3D or 1D). It applies after the clip's colour \
adjustments (exposure, contrast, saturation, temperature), whatever their order. strength mixes \
the look with the picture: 0 unchanged, 1 the full look. A clip uses one LUT: give effect_id to \
change its file or strength instead of adding another (see get_clip). Find .cube files with \
find_media_files and {\"kind\": \"color_lut\"}; remove a LUT with remove_effect. Check with \
get_frame without clip_id (a clip's own pictures are shown before colour). \
Example: {\"clip_id\": 3, \"lut_file_path\": \"C:\\\\Users\\\\sam\\\\LUTs\\\\teal_orange.cube\", \
\"strength\": 0.7}";

/// Parameters of `add_color_lut`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddColorLutParameters {
    /// The video or image clip, from get_timeline. Example: 3.
    clip_id: u64,
    /// Full path of the .cube file, inside a folder the user allowed. Needed to add a LUT;
    /// with effect_id, omit it to keep the current file.
    lut_file_path: Option<PathBuf>,
    /// From 0 (the picture unchanged) to 1 (the full look). Default 1, or the current value
    /// with effect_id.
    strength: Option<f32>,
    /// An existing colour LUT of this clip to change instead of adding one.
    effect_id: Option<u64>,
}

fn add_color_lut(
    toolbox: &mut ToolCall<'_>,
    parameters: AddColorLutParameters,
) -> Result<ToolOutput, ToolError> {
    // The file first: one outside the allowed folders is refused whatever else is wrong.
    let requested_file = parameters
        .lut_file_path
        .as_deref()
        .map(|file_path| checked_color_lut_file(toolbox, file_path))
        .transpose()?;
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let (_, clip) = toolbox.require_project()?.require_clip(clip_id)?;
    let replaced = match parameters.effect_id {
        Some(raw_effect_id) => Some(existing_color_lut(clip, EffectId::from_raw(raw_effect_id))?),
        None => {
            refuse_second_color_lut(clip)?;
            None
        }
    };
    let file_path = match (requested_file, &replaced) {
        (Some(file_path), _) => file_path,
        (None, Some((_, color_lut))) => checked_color_lut_file(toolbox, &color_lut.file_path)?,
        (None, None) => {
            return Err(ToolError::new(
                "give lut_file_path: the full path of the .cube file to apply",
            ));
        }
    };
    // Read before changing anything: a wrong file is reported now, not at export.
    let summary = ColorTableSummary::of(&*load_color_lookup_table(&file_path)?);
    let strength_fraction = parameters.strength.unwrap_or_else(|| {
        replaced
            .as_ref()
            .map_or(1.0, |(_, color_lut)| color_lut.strength_fraction)
    });
    let file_name = file_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let kind = EffectKind::ColorLut(ColorLut {
        file_path,
        strength_fraction,
    });
    let effect_id = toolbox.change_project(
        &format!("Apply the colour LUT \"{file_name}\" to clip {clip_id}"),
        |transaction| match &replaced {
            Some((effect_id, _)) => {
                transaction.execute(ReplaceEffect::new(clip_id, *effect_id, kind))?;
                Ok(*effect_id)
            }
            None => {
                let created = transaction.execute(AddEffect::new(clip_id, kind))?;
                Ok(created
                    .first_effect_id()
                    .ok_or_else(|| missing_created_object("effect"))?)
            }
        },
    )?;
    let view = clip_details(toolbox.require_project()?, clip_id)?;
    let title = summary
        .title
        .as_ref()
        .map(|title| format!("\"{title}\", "))
        .unwrap_or_default();
    Ok(ToolOutput::message_with_details(
        format!(
            "Colour LUT {effect_id} ({title}{}) applied to clip {clip_id} at strength \
             {strength_fraction}, after its colour adjustments. Look at the result with \
             get_frame without clip_id.",
            summary.size_in_words()
        ),
        &view.effect_details,
    ))
}

/// The colour LUT `effect_id` of the clip.
fn existing_color_lut(clip: &Clip, effect_id: EffectId) -> Result<(EffectId, ColorLut), ToolError> {
    let effect = existing_effect(clip, effect_id)?;
    match &effect.kind {
        EffectKind::ColorLut(color_lut) => Ok((effect_id, color_lut.clone())),
        EffectKind::ColorAdjustment(_)
        | EffectKind::TrackedBlur(_)
        | EffectKind::Stabilization(_)
        | EffectKind::ChromaKey(_)
        | EffectKind::Sharpen(_)
        | EffectKind::Vignette(_)
        | EffectKind::Equalizer(_)
        | EffectKind::Echo(_)
        | EffectKind::Reverb(_)
        | EffectKind::PitchShift(_) => Err(not_an_effect_of_kind(clip, effect, "colour LUT")),
    }
}

/// Only one LUT per clip is drawn: a second one would be silently ignored.
fn refuse_second_color_lut(clip: &Clip) -> Result<(), ToolError> {
    let existing = clip
        .effects
        .iter()
        .find(|effect| matches!(effect.kind, EffectKind::ColorLut(_)));
    match existing {
        Some(effect) => Err(ToolError::new(format!(
            "clip {} already has colour LUT {}: give \"effect_id\": {} to change its file or \
             strength, or remove it with remove_effect first",
            clip.id, effect.id, effect.id
        ))),
        None => Ok(()),
    }
}

/// `file_path` checked like every file Claude names (full path, inside the allowed
/// folders), and named `.cube`: other files are never read as LUTs, so the
/// parser's messages say nothing about them.
fn checked_color_lut_file(toolbox: &ToolCall<'_>, file_path: &Path) -> Result<PathBuf, ToolError> {
    let file_path = toolbox.allowed_folders().check_existing_file(file_path)?;
    let is_cube_file = file_path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(ColorLut::FILE_EXTENSION));
    if !is_cube_file {
        return Err(ToolError::new(format!(
            "\"{}\" is not a .cube file: Kadr reads colour LUTs in the .cube format (export the \
             LUT as .cube from the grading tool)",
            file_path.display()
        )));
    }
    Ok(file_path)
}

// ----- remove_effect -----

const REMOVE_EFFECT_DESCRIPTION: &str = "\
Removes one effect (colour adjustment, colour LUT, chroma key, sharpening, vignette, blur or \
stabilisation) from a clip. Find the effect_id with get_clip. \
Example: {\"clip_id\": 3, \"effect_id\": 12}";

/// Parameters of `remove_effect`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RemoveEffectParameters {
    /// The clip, from get_timeline. Example: 3.
    clip_id: u64,
    /// The effect, from get_clip. Example: 12.
    effect_id: u64,
}

fn remove_effect(
    toolbox: &mut ToolCall<'_>,
    parameters: RemoveEffectParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let effect_id = EffectId::from_raw(parameters.effect_id);
    toolbox.change_project(
        &format!("Remove effect {effect_id} from clip {clip_id}"),
        |transaction| {
            transaction.execute(RemoveEffect::new(clip_id, effect_id))?;
            Ok(())
        },
    )?;
    Ok(ToolOutput::text(format!(
        "Removed effect {effect_id} from clip {clip_id}."
    )))
}
