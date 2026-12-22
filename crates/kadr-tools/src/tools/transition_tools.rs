//! Transition tools: how videos and images enter and leave the picture, at one
//! clip edge or at every cut at once (decision records 0050 and 0058).
//!
//! A transition at a cut is the entry transition of the clip after it; the
//! clip before keeps showing underneath, past its own end. Fades made by older
//! versions of `add_transition` are opacity keyframes: they keep playing, and
//! `remove_transitions` points at `set_keyframes` to remove them.

use std::borrow::Cow;

use kadr_core::clip::{AnimatableProperty, Clip, ClipContent};
use kadr_core::commands::{ClipEdge, RemoveTransitions, SetClipTransition, SetTransitionsAtCuts};
use kadr_core::cuts::{Cut, TransitionSelection, edge_holding_transition, find_cuts};
use kadr_core::ids::{ClipId, TrackId};
use kadr_core::project::Project;
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_core::transition::{Transition, TransitionDirection, TransitionKind, TransitionStyle};
use kadr_engine::FramesNeverAnalysedByBlur;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};

use crate::catalog::{ToolEffect, ToolEntry, declare_tool};
use crate::output::{ToolError, ToolOutput};
use crate::time_input::{positive_span_from_seconds, seconds_in, seconds_of};
use crate::toolbox::ToolCall;
use crate::tools::blur_tools::frames_never_analysed_note;
use crate::tools::timeline_tools::clip_details;

/// The transition tools.
pub(crate) fn transition_tools() -> Vec<ToolEntry> {
    vec![
        declare_tool(
            "add_transition",
            "Add a transition",
            ADD_TRANSITION_DESCRIPTION,
            ToolEffect::ChangesProject,
            add_transition,
        ),
        declare_tool(
            "add_transitions_at_cuts",
            "Add a transition at every cut",
            ADD_TRANSITIONS_AT_CUTS_DESCRIPTION,
            ToolEffect::ChangesProject,
            add_transitions_at_cuts,
        ),
        declare_tool(
            "remove_transitions",
            "Remove transitions",
            REMOVE_TRANSITIONS_DESCRIPTION,
            ToolEffect::ChangesProject,
            remove_transitions,
        ),
    ]
}

/// How long a transition lasts when Claude gives no duration.
const DEFAULT_TRANSITION_LENGTH_IN_SECONDS: f64 = 0.5;
/// The most cuts named one by one in an answer.
const MAXIMUM_CUTS_LISTED: usize = 30;

/// A style named by Claude: the names of [`TransitionKind`], in snake_case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StyleParameter(TransitionKind);

/// A direction named by Claude: the names of [`TransitionDirection`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DirectionParameter(TransitionDirection);

/// The names separated by commas, each in quotes.
fn quoted_names(names: impl IntoIterator<Item = &'static str>) -> String {
    let quoted: Vec<String> = names
        .into_iter()
        .map(|name| format!("\"{name}\""))
        .collect();
    quoted.join(", ")
}

impl<'de> Deserialize<'de> for StyleParameter {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        TransitionKind::ALL
            .iter()
            .find(|kind| kind.name() == name)
            .map(|&kind| Self(kind))
            .ok_or_else(|| {
                D::Error::custom(format!(
                    "unknown transition style \"{name}\", expected one of {}",
                    quoted_names(TransitionKind::ALL.iter().map(|kind| kind.name()))
                ))
            })
    }
}

impl<'de> Deserialize<'de> for DirectionParameter {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        TransitionDirection::ALL
            .iter()
            .find(|direction| direction.name() == name)
            .map(|&direction| Self(direction))
            .ok_or_else(|| {
                D::Error::custom(format!(
                    "unknown transition direction \"{name}\", expected one of {}",
                    quoted_names(TransitionDirection::ALL.iter().map(|one| one.name()))
                ))
            })
    }
}

impl JsonSchema for StyleParameter {
    fn schema_name() -> Cow<'static, str> {
        "TransitionStyle".into()
    }

    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        let names: Vec<&str> = TransitionKind::ALL.iter().map(|kind| kind.name()).collect();
        json_schema!({ "type": "string", "enum": names })
    }
}

impl JsonSchema for DirectionParameter {
    fn schema_name() -> Cow<'static, str> {
        "TransitionDirection".into()
    }

    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        let names: Vec<&str> = TransitionDirection::ALL
            .iter()
            .map(|direction| direction.name())
            .collect();
        json_schema!({ "type": "string", "enum": names })
    }
}

/// One edge of a clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum EdgeParameter {
    /// The clip's first moments.
    Start,
    /// The clip's last moments.
    End,
}

impl From<EdgeParameter> for ClipEdge {
    fn from(edge: EdgeParameter) -> Self {
        match edge {
            EdgeParameter::Start => ClipEdge::Start,
            EdgeParameter::End => ClipEdge::End,
        }
    }
}

/// The transition described by a tool's settings.
fn transition_from(
    style: Option<StyleParameter>,
    direction: Option<DirectionParameter>,
    duration_in_seconds: Option<f64>,
) -> Result<Transition, ToolError> {
    let duration = positive_span_from_seconds(
        "duration_in_seconds",
        duration_in_seconds.unwrap_or(DEFAULT_TRANSITION_LENGTH_IN_SECONDS),
    )?;
    let kind = style.map_or(TransitionKind::Fade, |style| style.0);
    let direction = direction.map(|direction| direction.0);
    let style = TransitionStyle::with_direction(kind, direction)
        .ok_or_else(|| ToolError::new(unfit_direction_message(kind)))?;
    Ok(Transition { style, duration })
}

/// Why a direction was refused: the kind has none, or has others.
fn unfit_direction_message(kind: TransitionKind) -> String {
    let name = kind.display_name();
    if kind.directions().is_empty() {
        return format!("the {name} transition has no direction: leave direction out");
    }
    format!(
        "the {name} transition goes {}",
        quoted_names(kind.directions().iter().map(|direction| direction.name()))
    )
}

/// "a 0.5 s fade transition", "a 1 s slide transition (direction: left)".
fn describe_transition(transition: Transition) -> String {
    let kind = transition.style.kind().display_name();
    let direction = transition
        .style
        .direction()
        .map(|direction| format!(" (direction: {})", direction.name()))
        .unwrap_or_default();
    format!(
        "a {} s {kind} transition{direction}",
        seconds_in(transition.duration)
    )
}

// ----- add_transition -----

const ADD_TRANSITION_DESCRIPTION: &str = "\
Adds a transition at one edge of a video or image clip, replacing the one there: edge \"start\" \
(default) plays over the clip's first moments, \"end\" over its last ones. Where another clip \
of the same track touches that edge (a cut), both are seen during the transition: a \"fade\" \
becomes a cross-dissolve, a \"slide\" pushes the other clip out. \
Styles: basic: fade, dip_to_black, dip_to_white; movement: slide, zoom, cover (the new picture \
slides over the old one), reveal (the old one slides away), stretch, spin, shrink; blur: \
blur_dissolve, zoom_blur, whip_pan (a quick camera turn); light: white_flash, light_fade (the \
highlights bloom), film_burn (a warm light sweeps over); shapes: wipe, diagonal_wipe, \
circle_open, circle_close, diamond, clock_wipe, blinds, split_doors, slices, blink (an eyelid); \
effects: pixelate, glitch, noise_dissolve, vapour_wipe (a misty edge), wave (a rippling edge), \
heat_haze, shake. \
Directions: slide, cover, reveal, stretch, whip_pan, wipe, diagonal_wipe, vapour_wipe and wave \
go left (default), right, up or down, the way pictures or the edge move; zoom and zoom_blur go \
in (default) or out; blinds and split_doors are horizontal (default) or vertical; the others \
have none. \
A cut has one transition, played at the start of the clip after it, so \"end\" at a \
cut sets the next clip's start. With nothing touching, the clip appears from (or disappears \
into) what is below it, black by default. The answer says where the clip before a cut has no \
video left past it: its last frame is then held during the transition, and which tracked \
blurs now show frames they never analysed (to check and correct with blur_region). \
Transitions change the picture only: fade the sound with set_sound_fades. \
Texts take animations instead (edit_text's entry_animation and exit_animation). For every cut \
at once use add_transitions_at_cuts. Check with get_frame inside the transition. \
Example: {\"clip_id\": 5, \"style\": \"slide\", \"direction\": \"left\", \"duration_in_seconds\": 0.5}";

/// Parameters of `add_transition`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddTransitionParameters {
    /// The video or image clip, from get_timeline. Example: 5.
    clip_id: u64,
    /// "start" (default) or "end".
    edge: Option<EdgeParameter>,
    /// What the pictures do. Default "fade".
    style: Option<StyleParameter>,
    /// Which way, for the styles that have directions: "left", "right", "up" or "down", the
    /// way pictures (or the edge between them) move; "in" (pictures grow) or "out";
    /// "horizontal" or "vertical". Default: the style's first one.
    direction: Option<DirectionParameter>,
    /// How long it lasts, in seconds, at most 60. Default 0.5.
    duration_in_seconds: Option<f64>,
}

fn add_transition(
    toolbox: &mut ToolCall<'_>,
    parameters: AddTransitionParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let (_, clip) = toolbox.require_project()?.require_clip(clip_id)?;
    if matches!(clip.content, ClipContent::Text(_)) {
        return Err(ToolError::new(format!(
            "clip {clip_id} is a text: texts take animations instead of transitions. Call \
             edit_text with entry_animation (how it appears) or exit_animation (how it \
             disappears), for example {{\"clip_id\": {clip_id}, \"entry_animation\": \
             {{\"style\": \"fade\"}}}}"
        )));
    }
    let transition = transition_from(
        parameters.style,
        parameters.direction,
        parameters.duration_in_seconds,
    )?;
    let edge = parameters.edge.map_or(ClipEdge::Start, ClipEdge::from);
    let (holder_id, holder_edge) =
        edge_holding_transition(toolbox.require_project()?, clip_id, edge)?;
    let label = format!(
        "Add a {} transition at the {} of clip {clip_id}",
        transition.style.display_name(),
        edge.display_name()
    );
    let never_analysed_before = FramesNeverAnalysedByBlur::of(toolbox.require_project()?);
    toolbox.change_project(&label, |transaction| {
        match holder_edge {
            ClipEdge::Start => transaction.execute(SetTransitionsAtCuts::new(
                TransitionSelection::ClipStarts(vec![holder_id]),
                transition,
            ))?,
            ClipEdge::End => transaction.execute(SetClipTransition::new(
                holder_id,
                ClipEdge::End,
                Some(transition),
            ))?,
        };
        Ok(())
    })?;
    let project = toolbox.require_project()?;
    let (_, holder) = project.require_clip(holder_id)?;
    let what = describe_transition(transition);
    let mut message = match holder_edge {
        ClipEdge::End => format!(
            "Added {what} at the end of clip {holder_id} ({} s): it disappears into what is below \
             it. Check with get_frame at {} s.",
            seconds_of(holder.timeline_end()),
            seconds_of(moment_inside(holder, holder_edge)),
        ),
        ClipEdge::Start => {
            let cuts = find_cuts(project, &TransitionSelection::ClipStarts(vec![holder_id]))?;
            let place = match cuts.first().and_then(|cut| cut.clip_before_id) {
                Some(clip_before_id) => format!(
                    "at the cut between clips {clip_before_id} and {holder_id} ({} s): clip \
                     {holder_id} enters over clip {clip_before_id}",
                    seconds_of(holder.timeline_start)
                ),
                None => format!(
                    "at the start of clip {holder_id} ({} s): it appears over what is below it",
                    seconds_of(holder.timeline_start)
                ),
            };
            let mut message = format!(
                "Added {what} {place}. Check with get_frame at {} s.",
                seconds_of(moment_inside(holder, holder_edge))
            );
            if let Some(note) = held_frames_note(project, &cuts) {
                message.push(' ');
                message.push_str(&note);
            }
            message
        }
    };
    if let Some(note) = frames_never_analysed_note(&never_analysed_before, project) {
        message.push(' ');
        message.push_str(&note);
    }
    if let Some(note) = keyframe_fade_note(project, &[clip_id]) {
        message.push(' ');
        message.push_str(&note);
    }
    let view = clip_details(project, holder_id)?;
    Ok(ToolOutput::message_with_details(message, &view))
}

/// A moment halfway through the transition at `edge` of `clip`, to look at.
fn moment_inside(clip: &Clip, edge: ClipEdge) -> Timestamp {
    let transition = match edge {
        ClipEdge::Start => clip.entry_transition,
        ClipEdge::End => clip.exit_transition,
    };
    let half = transition
        .map(|transition| transition.duration.min(clip.timeline_duration()))
        .unwrap_or(TimeSpan::ZERO)
        .scaled_by_ratio(1, 2);
    match edge {
        ClipEdge::Start => clip.timeline_start + half,
        ClipEdge::End => clip
            .timeline_end()
            .checked_sub(half)
            .unwrap_or(clip.timeline_start),
    }
}

// ----- add_transitions_at_cuts -----

const ADD_TRANSITIONS_AT_CUTS_DESCRIPTION: &str = "\
Adds the same transition at every cut (where a clip ends and a video or image starts on the \
same video track), as one undo step: on the whole timeline, or only on track_ids, or only at \
the start and end of clip_ids. Each cut gets it at the start of the clip after it, replacing \
any transition there (styles and directions: see add_transition); cuts into a text are left \
alone (texts take animations). The start of \
the timeline and the end of the last clip are not cuts: use add_transition with edge \"start\" \
or \"end\" for a fade from or to black there. The answer lists the cuts, those where the \
clip before has no video left past the cut (its last frame is held), and the tracked blurs \
that now show frames they never analysed (to check and correct with blur_region). \
Example: {\"style\": \"fade\", \"duration_in_seconds\": 0.4}";

/// Parameters of `add_transitions_at_cuts`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddTransitionsAtCutsParameters {
    /// Only the cuts of these video tracks (from get_timeline). Default: every video track.
    track_ids: Option<Vec<u64>>,
    /// Only the cuts at the start or the end of these clips. Not with track_ids.
    clip_ids: Option<Vec<u64>>,
    /// What the pictures do. Default "fade".
    style: Option<StyleParameter>,
    /// Which way, for the styles that have directions, as in add_transition. Default: the
    /// style's first one.
    direction: Option<DirectionParameter>,
    /// How long each transition lasts, in seconds, at most 60. Default 0.5.
    duration_in_seconds: Option<f64>,
}

fn add_transitions_at_cuts(
    toolbox: &mut ToolCall<'_>,
    parameters: AddTransitionsAtCutsParameters,
) -> Result<ToolOutput, ToolError> {
    let transition = transition_from(
        parameters.style,
        parameters.direction,
        parameters.duration_in_seconds,
    )?;
    let selection = selection_from(parameters.track_ids, parameters.clip_ids, false)?;
    let command = SetTransitionsAtCuts::new(selection.clone(), transition);
    let label = kadr_core::commands::EditCommand::label(&command);
    let never_analysed_before = FramesNeverAnalysedByBlur::of(toolbox.require_project()?);
    toolbox.change_project(&label, |transaction| {
        transaction.execute(command)?;
        Ok(())
    })?;
    let project = toolbox.require_project()?;
    let cuts = find_cuts(project, &selection)?;
    let (changed, left_alone): (Vec<&Cut>, Vec<&Cut>) =
        cuts.iter().partition(|cut| cut.takes_transition());
    let mut message = format!(
        "Added {} at {} cut(s) of {selection}: {}.",
        describe_transition(transition),
        changed.len(),
        list_cuts(&changed)
    );
    if !left_alone.is_empty() {
        message.push_str(&format!(
            " Left alone, the clip after them being a text or a sound: {}.",
            list_cuts(&left_alone)
        ));
    }
    let changed_cuts: Vec<Cut> = changed.into_iter().cloned().collect();
    if let Some(note) = held_frames_note(project, &changed_cuts) {
        message.push(' ');
        message.push_str(&note);
    }
    if let Some(note) = frames_never_analysed_note(&never_analysed_before, project) {
        message.push(' ');
        message.push_str(&note);
    }
    message.push_str(" Check one with get_frame a little after its time.");
    Ok(ToolOutput::text(message))
}

/// The selection described by optional track and clip lists. With
/// `allow_whole_timeline_only_when_asked`, giving neither is an error.
fn selection_from(
    track_ids: Option<Vec<u64>>,
    clip_ids: Option<Vec<u64>>,
    allow_whole_timeline_only_when_asked: bool,
) -> Result<TransitionSelection, ToolError> {
    match (track_ids, clip_ids) {
        (Some(_), Some(_)) => Err(ToolError::new("give track_ids or clip_ids, not both")),
        (Some(track_ids), None) if track_ids.is_empty() => Err(ToolError::new(
            "track_ids is empty: leave it out for every track",
        )),
        (None, Some(clip_ids)) if clip_ids.is_empty() => {
            Err(ToolError::new("clip_ids is empty: name at least one clip"))
        }
        (Some(track_ids), None) => Ok(TransitionSelection::Tracks(
            track_ids.into_iter().map(TrackId::from_raw).collect(),
        )),
        (None, Some(clip_ids)) => Ok(TransitionSelection::Clips(
            clip_ids.into_iter().map(ClipId::from_raw).collect(),
        )),
        (None, None) if allow_whole_timeline_only_when_asked => Err(ToolError::new(
            "say which transitions to remove: clip_id, track_ids, or everywhere: true",
        )),
        (None, None) => Ok(TransitionSelection::WholeTimeline),
    }
}

/// "clip 3 → clip 4 at 2 s, …", shortened past [`MAXIMUM_CUTS_LISTED`].
fn list_cuts(cuts: &[&Cut]) -> String {
    let mut listed: Vec<String> = cuts
        .iter()
        .take(MAXIMUM_CUTS_LISTED)
        .map(|cut| match cut.clip_before_id {
            Some(clip_before_id) => format!(
                "clip {clip_before_id} → clip {} at {} s",
                cut.clip_after_id,
                seconds_of(cut.time)
            ),
            None => format!(
                "start of clip {} at {} s",
                cut.clip_after_id,
                seconds_of(cut.time)
            ),
        })
        .collect();
    if cuts.len() > MAXIMUM_CUTS_LISTED {
        listed.push(format!("and {} more", cuts.len() - MAXIMUM_CUTS_LISTED));
    }
    listed.join(", ")
}

/// Says at which cuts the clip before holds its last frame, if any.
fn held_frames_note(project: &Project, cuts: &[Cut]) -> Option<String> {
    let held: Vec<String> = cuts
        .iter()
        .filter_map(|cut| {
            let held = cut.held_frame_duration(project);
            let clip_before_id = cut.clip_before_id?;
            (!held.is_zero()).then(|| {
                format!(
                    "clip {clip_before_id} at {} s ({} s held)",
                    seconds_of(cut.time),
                    seconds_in(held)
                )
            })
        })
        .collect();
    (!held.is_empty()).then(|| {
        format!(
            "At {} cut(s) the clip before has no video left past the cut, so its last frame \
             is held during the transition: {}. If it shows, trim that clip a little shorter \
             or use a shorter transition.",
            held.len(),
            held.join(", ")
        )
    })
}

/// Points at opacity keyframes, which may be a fade made by an older
/// `add_transition`, on the clips named.
fn keyframe_fade_note(project: &Project, clip_ids: &[ClipId]) -> Option<String> {
    let animated: Vec<String> = clip_ids
        .iter()
        .filter(|clip_id| {
            project.require_clip(**clip_id).is_ok_and(|(_, clip)| {
                !clip
                    .animated_property(AnimatableProperty::Opacity)
                    .keyframes()
                    .is_empty()
            })
        })
        .map(ToString::to_string)
        .collect();
    (!animated.is_empty()).then(|| {
        format!(
            "Clip(s) {} also have opacity keyframes (perhaps a fade made by an earlier Kadr): \
             they still play; remove them with set_keyframes and an empty list if they are not \
             wanted.",
            animated.join(", ")
        )
    })
}

// ----- remove_transitions -----

const REMOVE_TRANSITIONS_DESCRIPTION: &str = "\
Removes transitions, as one undo step: those of one clip (clip_id: both edges, or only edge \
\"start\" or \"end\"; at a cut this is also the neighbouring clip's), of whole video tracks \
(track_ids), or of the whole timeline (everywhere: true). Fades made by earlier versions of \
Kadr are opacity keyframes: the answer points them out, and set_keyframes with an empty list \
removes them. Example: {\"clip_id\": 4}";

/// Parameters of `remove_transitions`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RemoveTransitionsParameters {
    /// A clip, from get_timeline. Example: 4.
    clip_id: Option<u64>,
    /// With clip_id, only this edge: "start" or "end". Default: both.
    edge: Option<EdgeParameter>,
    /// Video tracks whose transitions all go.
    track_ids: Option<Vec<u64>>,
    /// true removes every transition of the timeline.
    everywhere: Option<bool>,
}

fn remove_transitions(
    toolbox: &mut ToolCall<'_>,
    parameters: RemoveTransitionsParameters,
) -> Result<ToolOutput, ToolError> {
    let everywhere = parameters.everywhere.unwrap_or(false);
    let chosen = [
        parameters.clip_id.is_some(),
        parameters.track_ids.is_some(),
        everywhere,
    ];
    if chosen.iter().filter(|is_given| **is_given).count() > 1 {
        return Err(ToolError::new(
            "give one of clip_id, track_ids or everywhere: true",
        ));
    }
    if parameters.edge.is_some() && parameters.clip_id.is_none() {
        return Err(ToolError::new("edge goes with clip_id"));
    }
    let clip_ids: Vec<ClipId> = parameters
        .clip_id
        .map(ClipId::from_raw)
        .into_iter()
        .collect();
    let note = keyframe_fade_note(toolbox.require_project()?, &clip_ids);
    // A clip shorter than its two transitions draws them shortened: removing
    // one can draw the other longer, over frames a blur never analysed.
    let never_analysed_before = FramesNeverAnalysedByBlur::of(toolbox.require_project()?);
    let removal = match (parameters.clip_id, parameters.edge) {
        (Some(raw_clip_id), Some(edge)) => {
            let (holder_id, holder_edge) = edge_holding_transition(
                toolbox.require_project()?,
                ClipId::from_raw(raw_clip_id),
                edge.into(),
            )?;
            match holder_edge {
                ClipEdge::Start => {
                    Removal::Selection(TransitionSelection::ClipStarts(vec![holder_id]))
                }
                ClipEdge::End => {
                    let (_, clip) = toolbox.require_project()?.require_clip(holder_id)?;
                    if clip.exit_transition.is_none() {
                        let message =
                            format!("there is no transition at the end of clip {holder_id}");
                        return Err(ToolError::new(match &note {
                            Some(note) => format!("{message}. {note}"),
                            None => message,
                        }));
                    }
                    Removal::ClipEnd(holder_id)
                }
            }
        }
        (Some(raw_clip_id), None) => {
            Removal::Selection(TransitionSelection::Clips(vec![ClipId::from_raw(
                raw_clip_id,
            )]))
        }
        (None, _) if everywhere => Removal::Selection(TransitionSelection::WholeTimeline),
        (None, _) => Removal::Selection(selection_from(parameters.track_ids, None, true)?),
    };
    let label = removal.history_label();
    let result = toolbox.change_project(&label, |transaction| {
        match &removal {
            Removal::Selection(selection) => {
                transaction.execute(RemoveTransitions::new(selection.clone()))?
            }
            Removal::ClipEnd(clip_id) => {
                transaction.execute(SetClipTransition::new(*clip_id, ClipEdge::End, None))?
            }
        };
        Ok(())
    });
    let with_note = |message: String| match &note {
        Some(note) => format!("{message} {note}"),
        None => message,
    };
    match result {
        Ok(()) => {
            let mut message = removal.done_message();
            if let Some(blur_note) =
                frames_never_analysed_note(&never_analysed_before, toolbox.require_project()?)
            {
                message.push(' ');
                message.push_str(&blur_note);
            }
            Ok(ToolOutput::text(with_note(message)))
        }
        Err(error) => Err(ToolError::new(with_note(error.to_string()))),
    }
}

/// What `remove_transitions` removes.
enum Removal {
    /// The transitions of a selection.
    Selection(TransitionSelection),
    /// The exit transition of a clip with no cut after it.
    ClipEnd(ClipId),
}

impl Removal {
    /// The step's name in the history.
    fn history_label(&self) -> String {
        match self {
            Removal::Selection(selection) => format!("Remove the transitions of {selection}"),
            Removal::ClipEnd(clip_id) => {
                format!("Remove the transition at the end of clip {clip_id}")
            }
        }
    }

    /// The answer once done.
    fn done_message(&self) -> String {
        match self {
            Removal::Selection(selection) => format!("Removed the transitions of {selection}."),
            Removal::ClipEnd(clip_id) => {
                format!("Removed the transition at the end of clip {clip_id}.")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_style_is_offered_described_and_understood() {
        let schema = serde_json::to_value(schemars::schema_for!(StyleParameter)).unwrap();
        let offered = schema["enum"].as_array().unwrap();
        assert_eq!(offered.len(), TransitionKind::ALL.len());
        for style in TransitionStyle::all() {
            let name = style.kind().name();
            assert!(offered.contains(&json!(name)), "{name} is not offered");
            assert!(
                ADD_TRANSITION_DESCRIPTION.contains(name),
                "{name} is not described"
            );
            let kind = serde_json::from_value(json!(name)).unwrap();
            let direction = style
                .direction()
                .map(|direction| serde_json::from_value(json!(direction.name())).unwrap());
            let transition = transition_from(Some(kind), direction, None).unwrap();
            assert_eq!(transition.style, style);
        }
    }

    #[test]
    fn the_description_gives_each_style_its_directions() {
        // The sentences on directions, with the kinds each one names.
        let directions = ADD_TRANSITION_DESCRIPTION
            .split_once("Directions: ")
            .unwrap()
            .1;
        let (four_ways, rest) = directions.split_once("go left (default)").unwrap();
        let (_, rest) = rest.split_once("; ").unwrap();
        let (in_or_out, rest) = rest.split_once("go in (default)").unwrap();
        let (_, rest) = rest.split_once("; ").unwrap();
        let (two_axes, _) = rest.split_once("are horizontal (default)").unwrap();
        let named_in = |sentence: &str| {
            sentence
                .split([' ', ','])
                .filter_map(|word| TransitionKind::ALL.iter().find(|kind| kind.name() == word))
                .copied()
                .collect::<Vec<_>>()
        };
        for (sentence, first) in [
            (four_ways, TransitionDirection::Left),
            (in_or_out, TransitionDirection::In),
            (two_axes, TransitionDirection::Horizontal),
        ] {
            let expected: Vec<TransitionKind> = TransitionKind::ALL
                .iter()
                .copied()
                .filter(|kind| kind.directions().first() == Some(&first))
                .collect();
            assert_eq!(named_in(sentence), expected);
        }
    }
}
