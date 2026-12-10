//! Compositing and picture tools (phase 8o): blend modes, background fills,
//! chroma keys, sharpening and vignettes.
//!
//! A clip has at most one chroma key, one sharpening and one vignette: their
//! tools change the existing one instead of adding another.

use kadr_core::color::Color;
use kadr_core::commands::{
    AddEffect, CreatedObjectsExt, RemoveEffect, ReplaceEffect, SetClipBackgroundFill,
    SetClipBlendMode,
};
use kadr_core::compositing::{BackgroundFill, BlendMode};
use kadr_core::effect::{ChromaKey, EffectKind, Sharpen, Vignette};
use kadr_core::ids::{ClipId, EffectId};
use kadr_engine::still_frames::clip_color_around;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::catalog::{ToolEffect, ToolEntry, declare_tool};
use crate::output::{ToolError, ToolOutput};
use crate::time_input::timestamp_from_seconds;
use crate::toolbox::ToolCall;
use crate::tools::common::parse_color;
use crate::tools::timeline_tools::{clip_details, missing_created_object};

/// The compositing and picture tools.
pub(crate) fn compositing_tools() -> Vec<ToolEntry> {
    vec![
        declare_tool(
            "set_blend_mode",
            "Set how a clip blends with what is below",
            SET_BLEND_MODE_DESCRIPTION,
            ToolEffect::ChangesProject,
            set_blend_mode,
        ),
        declare_tool(
            "set_background_fill",
            "Fill the canvas behind a clip (blurred copy or colour)",
            SET_BACKGROUND_FILL_DESCRIPTION,
            ToolEffect::ChangesProject,
            set_background_fill,
        ),
        declare_tool(
            "set_chroma_key",
            "Key out a green or blue screen",
            SET_CHROMA_KEY_DESCRIPTION,
            ToolEffect::ChangesProject,
            set_chroma_key,
        ),
        declare_tool(
            "set_sharpening",
            "Sharpen a clip",
            SET_SHARPENING_DESCRIPTION,
            ToolEffect::ChangesProject,
            set_sharpening,
        ),
        declare_tool(
            "set_vignette",
            "Darken a clip's edges (vignette)",
            SET_VIGNETTE_DESCRIPTION,
            ToolEffect::ChangesProject,
            set_vignette,
        ),
    ]
}

// ----- set_blend_mode -----

const SET_BLEND_MODE_DESCRIPTION: &str = "\
Sets how a video, image or text clip's colours combine with the tracks below it. normal covers \
them (the default). multiply darkens: white disappears (a drawing scanned on white over a \
video). screen lightens: black disappears (light leaks, fire, smoke or sparks filmed on black). \
overlay adds contrast; soft_light is a gentler overlay; add adds the clip's light; darken and \
lighten keep the darker or lighter of the two; difference shows what differs. It works with the \
clip's opacity, keyframes and transitions. Check with get_frame without clip_id. \
Example: {\"clip_id\": 7, \"blend_mode\": \"screen\"}";

/// A blend mode, as tools name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum BlendModeParameter {
    /// The clip covers what is below.
    Normal,
    /// Darkens; white changes nothing.
    Multiply,
    /// Lightens; black changes nothing.
    Screen,
    /// More contrast: multiply on dark areas below, screen on light ones.
    Overlay,
    /// Adds the clip's light, up to white.
    Add,
    /// The darker of the two, channel by channel.
    Darken,
    /// The lighter of the two, channel by channel.
    Lighten,
    /// A gentle overlay.
    SoftLight,
    /// The difference between the two.
    Difference,
}

impl BlendModeParameter {
    fn blend_mode(self) -> BlendMode {
        match self {
            Self::Normal => BlendMode::Normal,
            Self::Multiply => BlendMode::Multiply,
            Self::Screen => BlendMode::Screen,
            Self::Overlay => BlendMode::Overlay,
            Self::Add => BlendMode::Add,
            Self::Darken => BlendMode::Darken,
            Self::Lighten => BlendMode::Lighten,
            Self::SoftLight => BlendMode::SoftLight,
            Self::Difference => BlendMode::Difference,
        }
    }
}

/// Parameters of `set_blend_mode`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetBlendModeParameters {
    /// The video, image or text clip, from get_timeline. Example: 7.
    clip_id: u64,
    /// How its colours combine with the tracks below.
    blend_mode: BlendModeParameter,
}

fn set_blend_mode(
    toolbox: &mut ToolCall<'_>,
    parameters: SetBlendModeParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    toolbox.require_project()?.require_clip(clip_id)?;
    let blend_mode = parameters.blend_mode.blend_mode();
    toolbox.change_project(
        &format!("Blend clip {clip_id} in the {blend_mode} mode"),
        |transaction| {
            transaction.execute(SetClipBlendMode::new(clip_id, blend_mode))?;
            Ok(())
        },
    )?;
    let view = clip_details(toolbox.require_project()?, clip_id)?;
    Ok(ToolOutput::message_with_details(
        format!(
            "Clip {clip_id} now blends in the {blend_mode} mode. Look at it with get_frame \
             without clip_id."
        ),
        &view,
    ))
}

// ----- set_background_fill -----

const SET_BACKGROUND_FILL_DESCRIPTION: &str = "\
Fills the canvas behind a video or image clip that does not cover it (a landscape video in a \
vertical project) instead of the project's background colour: \"blurred_copy\" draws the clip \
itself, enlarged to cover the canvas and blurred (the usual look of vertical videos), \"color\" \
a plain colour, \"none\" removes the fill. The fill covers the whole canvas under the clip (it \
hides the tracks below) and fades and moves with the clip's transitions, but not with its \
position, scale, rotation or opacity. A blurred copy keeps the clip's crop and stabilisation \
and gets its colour adjustments and LUT (not its chroma key, sharpening or vignette); a colour \
is drawn exactly as given. Check with get_frame without clip_id. \
Examples: {\"clip_id\": 3, \"kind\": \"blurred_copy\", \"blur_strength\": 0.6}; \
{\"clip_id\": 3, \"kind\": \"color\", \"color\": \"#1E1E1E\"}";

/// What fills the canvas behind a clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum BackgroundFillKind {
    /// The clip enlarged to cover the canvas, blurred.
    BlurredCopy,
    /// A plain colour.
    Color,
    /// No fill: the project's background colour or the tracks below show.
    None,
}

/// Parameters of `set_background_fill`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetBackgroundFillParameters {
    /// The video or image clip, from get_timeline. Example: 3.
    clip_id: u64,
    /// What fills the canvas behind it.
    kind: BackgroundFillKind,
    /// For "blurred_copy": from 0 (enlarged, sharp) to 1 (the strongest blur). Default 0.5,
    /// or the current value.
    blur_strength: Option<f32>,
    /// For "color": the colour, "#RRGGBB". Default black, or the current colour.
    color: Option<String>,
}

fn set_background_fill(
    toolbox: &mut ToolCall<'_>,
    parameters: SetBackgroundFillParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let (_, clip) = toolbox.require_project()?.require_clip(clip_id)?;
    let current = clip.background_fill;
    let fill = match parameters.kind {
        BackgroundFillKind::BlurredCopy => {
            let current_strength = match current {
                Some(BackgroundFill::BlurredCopy { blur_strength }) => blur_strength,
                _ => BackgroundFill::DEFAULT_BLUR_STRENGTH,
            };
            Some(BackgroundFill::BlurredCopy {
                blur_strength: parameters.blur_strength.unwrap_or(current_strength),
            })
        }
        BackgroundFillKind::Color => {
            let color = match (&parameters.color, current) {
                (Some(text), _) => parse_color("color", text)?,
                (None, Some(BackgroundFill::Color { color })) => color,
                (None, _) => Color::BLACK,
            };
            Some(BackgroundFill::Color { color })
        }
        BackgroundFillKind::None => None,
    };
    let label = match fill {
        Some(fill) => format!(
            "Fill the canvas behind clip {clip_id} with {}",
            fill.display_name()
        ),
        None => format!("Remove the background fill of clip {clip_id}"),
    };
    toolbox.change_project(&label, |transaction| {
        transaction.execute(SetClipBackgroundFill::new(clip_id, fill))?;
        Ok(())
    })?;
    let view = clip_details(toolbox.require_project()?, clip_id)?;
    let message = match fill {
        Some(_) => format!(
            "The canvas behind clip {clip_id} is now filled. Look at it with get_frame without \
             clip_id."
        ),
        None => format!("Clip {clip_id} has no background fill now."),
    };
    Ok(ToolOutput::message_with_details(message, &view))
}

// ----- set_chroma_key -----

const SET_CHROMA_KEY_DESCRIPTION: &str = "\
Makes one colour of a video or image clip transparent, so the tracks below show through: a \
green or blue screen behind a person (classic colour keying). Put the keyed clip on a track \
above the new background. Give the screen's colour as key_color, or let Kadr read it on the \
clip with pick_color_at: a point of the screen in the clip's source picture, as get_frame with \
clip_id shows it (source pixels from the top-left corner), at a time on the timeline. \
Colours within similarity of the key (compared by hue and saturation, not brightness, so the \
screen's shadows go too) become transparent, then opaque over softness; spill_suppression \
removes the screen's colour reflected on the subject's edges. A clip has one key: calling again \
changes it; remove it with remove_effect. Check with get_frame without clip_id; raise similarity \
if bits of screen remain, lower it if the subject gets holes. \
Example: {\"clip_id\": 5, \"pick_color_at\": {\"x_in_pixels\": 60, \"y_in_pixels\": 80, \
\"time_in_seconds\": 2}}";

/// Where to read the key colour on the clip.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ColorPickPoint {
    /// Source pixels from the left edge of the clip's picture (get_frame with clip_id).
    x_in_pixels: f32,
    /// Source pixels from the top edge.
    y_in_pixels: f32,
    /// A time on the timeline when the clip shows the screen there.
    time_in_seconds: f64,
}

/// Parameters of `set_chroma_key`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetChromaKeyParameters {
    /// The video or image clip, from get_timeline. Example: 5.
    clip_id: u64,
    /// The colour to make transparent, "#RRGGBB" (a green screen is often near "#00B140").
    /// Give this or pick_color_at to add a key; omit both to keep the current colour.
    key_color: Option<String>,
    /// Read the key colour on the clip (the average of 5 × 5 pixels around the point).
    pick_color_at: Option<ColorPickPoint>,
    /// From 0 to 1: how far from the key's colour is still fully transparent. Default 0.2.
    similarity: Option<f32>,
    /// From 0 (a hard edge) to 1: how gradually the edge becomes opaque. Default 0.1.
    softness: Option<f32>,
    /// From 0 to 1: how much of the screen's colour is removed from the edges. Default 0.5.
    spill_suppression: Option<f32>,
}

fn set_chroma_key(
    toolbox: &mut ToolCall<'_>,
    parameters: SetChromaKeyParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let project = toolbox.require_project()?;
    let (_, clip) = project.require_clip(clip_id)?;
    let existing = one_per_clip_effect(&clip.effects, |kind| match kind {
        EffectKind::ChromaKey(chroma_key) => Some(*chroma_key),
        _ => None,
    });
    let requested_color = match (&parameters.key_color, &parameters.pick_color_at) {
        (Some(_), Some(_)) => {
            return Err(ToolError::new("give key_color or pick_color_at, not both"));
        }
        (Some(text), None) => Some(parse_color("key_color", text)?),
        (None, Some(point)) => {
            let time =
                timestamp_from_seconds("pick_color_at.time_in_seconds", point.time_in_seconds)?;
            Some(clip_color_around(
                project,
                toolbox.backend(),
                clip_id,
                time,
                (point.x_in_pixels, point.y_in_pixels),
            )?)
        }
        (None, None) => None,
    };
    let base = match (requested_color, existing) {
        (Some(color), Some((_, chroma_key))) => ChromaKey {
            key_color: color,
            ..chroma_key
        },
        (Some(color), None) => ChromaKey::for_color(color),
        (None, Some((_, chroma_key))) => chroma_key,
        (None, None) => {
            return Err(ToolError::new(
                "give key_color or pick_color_at: the colour of the screen to make transparent",
            ));
        }
    };
    let chroma_key = ChromaKey {
        similarity: parameters.similarity.unwrap_or(base.similarity),
        softness: parameters.softness.unwrap_or(base.softness),
        spill_suppression: parameters
            .spill_suppression
            .unwrap_or(base.spill_suppression),
        ..base
    };
    let effect_id = set_one_per_clip_effect(
        toolbox,
        clip_id,
        existing.map(|(effect_id, _)| effect_id),
        Some(EffectKind::ChromaKey(chroma_key)),
        &format!(
            "Key out {} in clip {clip_id}",
            chroma_key.key_color.to_hex()
        ),
    )?;
    let view = clip_details(toolbox.require_project()?, clip_id)?;
    Ok(ToolOutput::message_with_details(
        format!(
            "Chroma key {} keys out {} in clip {clip_id}. Look at the result with get_frame \
             without clip_id.",
            effect_id.map_or_else(String::new, |effect_id| effect_id.to_string()),
            chroma_key.key_color.to_hex()
        ),
        &view.effect_details,
    ))
}

// ----- set_sharpening -----

const SET_SHARPENING_DESCRIPTION: &str = "\
Makes a video or image clip's fine details crisper (an unsharp mask on brightness, so colours \
do not fringe). amount from 0 to 1: 0.2 to 0.4 is a gentle sharpening, 1 a strong one; 0 removes \
it. Applied before the colour adjustments. Check with get_frame without clip_id. \
Example: {\"clip_id\": 3, \"amount\": 0.3}";

/// Parameters of `set_sharpening`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetSharpeningParameters {
    /// The video or image clip, from get_timeline. Example: 3.
    clip_id: u64,
    /// From 0 (removes the sharpening) to 1 (strong).
    amount: f32,
}

fn set_sharpening(
    toolbox: &mut ToolCall<'_>,
    parameters: SetSharpeningParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let (_, clip) = toolbox.require_project()?.require_clip(clip_id)?;
    let existing = one_per_clip_effect(&clip.effects, |kind| match kind {
        EffectKind::Sharpen(sharpen) => Some(*sharpen),
        _ => None,
    });
    let kind = (parameters.amount != 0.0).then_some(EffectKind::Sharpen(Sharpen {
        amount: parameters.amount,
    }));
    let label = match kind {
        Some(_) => format!("Sharpen clip {clip_id}"),
        None => format!("Remove the sharpening of clip {clip_id}"),
    };
    set_one_per_clip_effect(
        toolbox,
        clip_id,
        existing.map(|(effect_id, _)| effect_id),
        kind,
        &label,
    )?;
    let view = clip_details(toolbox.require_project()?, clip_id)?;
    let message = if parameters.amount == 0.0 {
        format!("Clip {clip_id} is not sharpened now.")
    } else {
        format!(
            "Clip {clip_id} is sharpened at {}. Look at it with get_frame without clip_id.",
            parameters.amount
        )
    };
    Ok(ToolOutput::message_with_details(
        message,
        &view.effect_details,
    ))
}

// ----- set_vignette -----

const SET_VIGNETTE_DESCRIPTION: &str = "\
Darkens the edges and corners of a video or image clip (a vignette), drawing the eye to the \
centre. amount from 0 to 1 (how dark the corners get; 0 removes it), softness from 0 (a sharp \
ring) to 1 (a gradual darkening from the centre), default 0.5. It follows the clip's window: \
its crop, position and scale. Applied after the colour adjustments and LUT. Check with \
get_frame without clip_id. \
Example: {\"clip_id\": 3, \"amount\": 0.4}";

/// Parameters of `set_vignette`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetVignetteParameters {
    /// The video or image clip, from get_timeline. Example: 3.
    clip_id: u64,
    /// From 0 (removes the vignette) to 1 (black corners).
    amount: f32,
    /// From 0 (a sharp ring) to 1 (gradual). Default 0.5, or the current value.
    softness: Option<f32>,
}

fn set_vignette(
    toolbox: &mut ToolCall<'_>,
    parameters: SetVignetteParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let (_, clip) = toolbox.require_project()?.require_clip(clip_id)?;
    let existing = one_per_clip_effect(&clip.effects, |kind| match kind {
        EffectKind::Vignette(vignette) => Some(*vignette),
        _ => None,
    });
    let softness = parameters.softness.unwrap_or_else(|| {
        existing.map_or(Vignette::DEFAULT_SOFTNESS, |(_, vignette)| {
            vignette.softness
        })
    });
    let kind = (parameters.amount != 0.0).then_some(EffectKind::Vignette(Vignette {
        amount: parameters.amount,
        softness,
    }));
    let label = match kind {
        Some(_) => format!("Add a vignette to clip {clip_id}"),
        None => format!("Remove the vignette of clip {clip_id}"),
    };
    set_one_per_clip_effect(
        toolbox,
        clip_id,
        existing.map(|(effect_id, _)| effect_id),
        kind,
        &label,
    )?;
    let view = clip_details(toolbox.require_project()?, clip_id)?;
    let message = if parameters.amount == 0.0 {
        format!("Clip {clip_id} has no vignette now.")
    } else {
        format!(
            "Clip {clip_id} has a vignette of {} (softness {softness}). Look at it with \
             get_frame without clip_id.",
            parameters.amount
        )
    };
    Ok(ToolOutput::message_with_details(
        message,
        &view.effect_details,
    ))
}

// ----- shared -----

/// The first effect of `effects` that `settings_of` recognises, with its id
/// and settings.
fn one_per_clip_effect<Settings>(
    effects: &[kadr_core::effect::Effect],
    settings_of: impl Fn(&EffectKind) -> Option<Settings>,
) -> Option<(EffectId, Settings)> {
    effects
        .iter()
        .find_map(|effect| settings_of(&effect.kind).map(|settings| (effect.id, settings)))
}

/// Gives clip `clip_id` the effect `kind` in place of `existing` (adding it
/// when there is none), or removes `existing` when `kind` is `None`, as one
/// undo step labelled `label`. Returns the effect's id (`None` once removed).
fn set_one_per_clip_effect(
    toolbox: &mut ToolCall<'_>,
    clip_id: ClipId,
    existing: Option<EffectId>,
    kind: Option<EffectKind>,
    label: &str,
) -> Result<Option<EffectId>, ToolError> {
    if existing.is_none() && kind.is_none() {
        return Ok(None);
    }
    toolbox.change_project(label, |transaction| match (existing, kind) {
        (Some(effect_id), Some(kind)) => {
            transaction.execute(ReplaceEffect::new(clip_id, effect_id, kind))?;
            Ok(Some(effect_id))
        }
        (None, Some(kind)) => {
            let created = transaction.execute(AddEffect::new(clip_id, kind))?;
            Ok(Some(
                created
                    .first_effect_id()
                    .ok_or_else(|| missing_created_object("effect"))?,
            ))
        }
        (Some(effect_id), None) => {
            transaction.execute(RemoveEffect::new(clip_id, effect_id))?;
            Ok(None)
        }
        (None, None) => Ok(None),
    })
}
