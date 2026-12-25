//! Blur tools: hide a face (or a plate, a screen) through a whole clip from one
//! rectangle, follow the analysis, and check and correct the result.
//!
//! `blur_region` starts a background analysis (`kadr_engine::region_tracking`)
//! and answers with a task identifier. When the analysis ends, the toolbox adds
//! the tracked blur to the project as one undo step (see `blur_tasks.rs`).
//! `get_blur_status` then lists the ranges where the tracker was unsure, so that
//! Claude can look at them with `get_frame` and correct them with `blur_region`
//! and an `effect_id`.

use kadr_core::clip::Clip;
use kadr_core::commands::{AddEffect, CreatedObjectsExt, ReplaceEffect};
use kadr_core::effect::{
    BlurShape, BlurStyle, EffectKind, PixelRegion, TrackedBlur, TrackingConfidence, UnsureRange,
};
use kadr_core::history::EditSession;
use kadr_core::ids::{ClipId, EffectId};
use kadr_core::project::Project;
use kadr_core::time::TimeSpan;
use kadr_engine::clip_geometry::timeline_range_showing_source;
use kadr_engine::{
    ClipFootage, FootageChange, FramesNeverAnalysedByBlur, RegionTrackingRequest,
    corrected_tracked_blur, find_tracked_blur, tracked_blur_frames_never_analysed,
    tracked_blur_ranges_to_check,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::blur_tasks::{
    AnalysedBlur, AnalysedClip, BlurTaskPurpose, BlurTaskState, BlurTaskStatus, BlurTasks,
};
use crate::catalog::{ToolEffect, ToolEntry, declare_tool};
use crate::output::{ToolError, ToolOutput};
use crate::project_host::EditableProject;
use crate::time_input::{seconds_in, seconds_of, timestamp_from_seconds};
use crate::toolbox::ToolCall;
use crate::tools::common::parse_color;
use crate::tools::picture_tools::ensure_project_media_readable;
use crate::tools::timeline_tools::missing_created_object;

/// The blur tools.
pub(crate) fn blur_tools() -> Vec<ToolEntry> {
    vec![
        declare_tool(
            "blur_region",
            "Blur a face through a clip",
            BLUR_REGION_DESCRIPTION,
            ToolEffect::ChangesProject,
            blur_region,
        ),
        declare_tool(
            BLUR_STATUS_TOOL_NAME,
            "Follow and check a blur",
            GET_BLUR_STATUS_DESCRIPTION,
            ToolEffect::ReadsOnly,
            get_blur_status,
        ),
        declare_tool(
            "cancel_blur",
            "Cancel a blur analysis",
            CANCEL_BLUR_DESCRIPTION,
            ToolEffect::ChangesProject,
            cancel_blur,
        ),
    ]
}

/// The name of the status tool, whose answers need no background notice.
pub(crate) const BLUR_STATUS_TOOL_NAME: &str = "get_blur_status";

/// Blur strength when none is given.
const DEFAULT_BLUR_RADIUS_IN_PIXELS: f32 = 30.0;
/// Pixel block size when none is given.
const DEFAULT_PIXEL_BLOCK_SIZE_IN_PIXELS: u32 = 24;

// ----- blur_region -----

const BLUR_REGION_DESCRIPTION: &str = "\
Hides a face (or a licence plate, a screen, a logo) through a whole video clip from ONE \
rectangle: Kadr's tracker (classic computer vision, no AI) follows the rectangle forwards and \
backwards through the clip, then blurs it on every frame.

1. Call get_frame with the clip_id and a time_in_seconds where the face is clearly visible. \
Measure the rectangle around the whole face (forehead to chin, ear to ear) on that picture and \
convert it to the video's original pixels with the factor get_frame gives. Pass the same \
clip_id and time_in_seconds here. A margin is added around it automatically.
2. The analysis runs in the background: this tool answers at once with a task_id (\"blur-1\"). \
Call get_blur_status with it every few seconds (a minute of 1080p takes about 10 s). Until it is \
finished, do not cut or trim this clip (split_clip, trim_clip, remove_silences): pieces cut from \
a blurred clip keep its blur. Nor make it show more of its video past its cuts, where it keeps \
showing under the transitions of the clips touching it (a cut's transition is the start of the \
clip after it): those frames were not analysed, and the result would be refused. That happens \
when the transition at the cut after this clip is added or made longer (add_transition with \
edge \"end\" on this clip or \"start\" on the next one, add_transitions_at_cuts), when the clip \
is sped up next to one (set_clip_speed), when a clip starting with a transition comes right \
after it or one ending with a transition right before it (move_clip, remove_clip with \
close_gap), or when a clip right before or after it, shorter than its two transitions (both are \
then drawn shortened), changes so that its transition at this clip's cut is drawn longer: its \
other transition removed or shortened, it made longer, or it cut into pieces (split_clip, \
remove_silences: the piece touching this clip loses its other transition). The transition at \
this clip's own start shows the clip before it, not this one: adding or changing it is fine, as \
is removing or shortening a transition at either of its edges.
3. When finished, the blur is in the project (one undo step) and get_blur_status lists the \
ranges where the tracker was unsure. Look at each with get_frame (clip_id, a time inside it). \
If the face shows, call blur_region again with effect_id (the blur to correct), a time in that \
range and the face's rectangle there: tracking restarts from that frame and only replaces what \
it does better. Made after the blur, a change showing more of the clip (as in step 2, or \
trim_clip making it longer) shows frames the blur never analysed: get_blur_status lists them as \
lost, to correct the same way.

Coordinates: pixels of the clip's source video, as on get_frame with clip_id (not canvas \
pixels), origin at the top-left corner, x to the right, y down. One blur_region per face. With \
effect_id and the same rectangle the style can change too.

Example: {\"clip_id\": 4, \"time_in_seconds\": 2.5, \"left_in_pixels\": 420, \"top_in_pixels\": \
180, \"width_in_pixels\": 160, \"height_in_pixels\": 200}";

/// How the region is hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum HidingStyle {
    /// A strong soft blur.
    GaussianBlur,
    /// Big square pixels.
    Pixelate,
    /// A plain colour.
    SolidFill,
}

/// Shape of the hidden area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum HiddenShape {
    /// An ellipse inside the rectangle: suits faces.
    Ellipse,
    /// The rectangle itself: suits plates and screens.
    Rectangle,
}

/// Parameters of `blur_region`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BlurRegionParameters {
    /// The video clip, from get_timeline. Example: 4.
    clip_id: u64,
    /// The moment ON THE TIMELINE the rectangle was measured at, in seconds (the same time given
    /// to get_frame with this clip_id). The clip must be on screen then.
    time_in_seconds: f64,
    /// Left edge of the rectangle, in pixels of the clip's source video.
    left_in_pixels: f32,
    /// Top edge of the rectangle, in pixels of the clip's source video.
    top_in_pixels: f32,
    /// Width of the rectangle, in pixels of the source video (at least 24 in 1080p).
    width_in_pixels: f32,
    /// Height of the rectangle, in pixels of the source video (at least 24 in 1080p).
    height_in_pixels: f32,
    /// To correct an existing tracked blur of this clip (from get_blur_status or get_clip)
    /// instead of adding a new one: the rectangle is where the region really is at
    /// time_in_seconds.
    effect_id: Option<u64>,
    /// "gaussian_blur" (default), "pixelate" or "solid_fill".
    style: Option<HidingStyle>,
    /// Blur radius (gaussian_blur, default 30, 1 to 500) or size of the squares (pixelate,
    /// default 24, 2 to 512), in pixels of the source video.
    strength_in_pixels: Option<f32>,
    /// With solid_fill: the colour, "#RRGGBB". Default black.
    fill_color: Option<String>,
    /// "ellipse" (default, for faces) or "rectangle" (plates, screens).
    shape: Option<HiddenShape>,
    /// Extra space hidden around the tracked rectangle, in percent of its size, 0 to 200.
    /// Default 20; it grows by half where the tracker is unsure.
    margin_in_percent: Option<f32>,
}

fn blur_region(
    toolbox: &mut ToolCall<'_>,
    parameters: BlurRegionParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    let time = timestamp_from_seconds("time_in_seconds", parameters.time_in_seconds)?;
    let rectangle = PixelRegion {
        left_in_pixels: parameters.left_in_pixels,
        top_in_pixels: parameters.top_in_pixels,
        width_in_pixels: parameters.width_in_pixels,
        height_in_pixels: parameters.height_in_pixels,
    };
    let project = toolbox.require_project()?;
    ensure_project_media_readable(toolbox, project)?;
    let (request, purpose) = match parameters.effect_id.map(EffectId::from_raw) {
        None => {
            let style = style_from(&parameters, &TrackedBlur::with_default_style())?;
            check_style_is_valid(project, clip_id, None, &style)?;
            (
                RegionTrackingRequest::for_clip(project, clip_id, time, rectangle),
                BlurTaskPurpose::NewBlur { style },
            )
        }
        Some(effect_id) => {
            let current = find_tracked_blur(project, clip_id, effect_id)
                .map_err(|error| ToolError::new(error.to_string()))?;
            let new_style = if changes_style(&parameters) {
                let style = style_from(&parameters, current)?;
                check_style_is_valid(project, clip_id, Some(effect_id), &style)?;
                Some(style)
            } else {
                None
            };
            (
                RegionTrackingRequest::for_correction(project, clip_id, effect_id, time, rectangle),
                BlurTaskPurpose::Correction {
                    effect_id,
                    new_style,
                },
            )
        }
    };
    let request = request.map_err(|error| tracking_error_for_claude(&error.to_string()))?;
    request
        .check_selection()
        .map_err(|error| tracking_error_for_claude(&error.to_string()))?;
    let analysed_clip = analysed_clip_now(toolbox.require_project_session()?, clip_id)?;
    let analysed_seconds = request
        .source_end
        .span_since(request.source_start)
        .map_or(0.0, seconds_in);
    let backend = toolbox.shared_backend();
    let task_id =
        toolbox
            .blur_tasks_mut()
            .start(analysed_clip, purpose.clone(), request, backend)?;
    let what = match purpose {
        BlurTaskPurpose::NewBlur { .. } => format!("Tracking started on clip {clip_id}"),
        BlurTaskPurpose::Correction { effect_id, .. } => {
            format!("Correction of blur {effect_id} on clip {clip_id} started")
        }
    };
    Ok(ToolOutput::text(format!(
        "{what} as task {task_id}: {analysed_seconds} s of video to analyse. Call \
         get_blur_status with {{\"task_id\": \"{task_id}\"}} every few seconds until it is \
         finished; the blur is added to the project then."
    )))
}

/// Clip `clip_id` of `session`'s project as it is when its analysis starts.
fn analysed_clip_now(
    session: &dyn EditableProject,
    clip_id: ClipId,
) -> Result<AnalysedClip, ToolError> {
    AnalysedClip::now(session, clip_id)
        .map_err(|error| tracking_error_for_claude(&error.to_string()))
}

/// Whether the call asks for another style, shape or margin.
fn changes_style(parameters: &BlurRegionParameters) -> bool {
    parameters.style.is_some()
        || parameters.strength_in_pixels.is_some()
        || parameters.fill_color.is_some()
        || parameters.shape.is_some()
        || parameters.margin_in_percent.is_some()
}

/// `base` (style, shape, margin; no samples) with the changes the call asks for.
fn style_from(
    parameters: &BlurRegionParameters,
    base: &TrackedBlur,
) -> Result<TrackedBlur, ToolError> {
    let current_style = match base.style {
        BlurStyle::GaussianBlur { .. } => HidingStyle::GaussianBlur,
        BlurStyle::Pixelate { .. } => HidingStyle::Pixelate,
        BlurStyle::SolidFill { .. } => HidingStyle::SolidFill,
    };
    let chosen_style = parameters.style.unwrap_or(current_style);
    let keeps_kind = chosen_style == current_style;
    let style = match chosen_style {
        HidingStyle::GaussianBlur => BlurStyle::GaussianBlur {
            radius_in_pixels: match (parameters.strength_in_pixels, base.style) {
                (Some(strength), _) => strength,
                (None, BlurStyle::GaussianBlur { radius_in_pixels }) if keeps_kind => {
                    radius_in_pixels
                }
                (None, _) => DEFAULT_BLUR_RADIUS_IN_PIXELS,
            },
        },
        HidingStyle::Pixelate => BlurStyle::Pixelate {
            block_size_in_pixels: match (parameters.strength_in_pixels, base.style) {
                (Some(strength), _) => whole_pixels(strength)?,
                (
                    None,
                    BlurStyle::Pixelate {
                        block_size_in_pixels,
                    },
                ) if keeps_kind => block_size_in_pixels,
                (None, _) => DEFAULT_PIXEL_BLOCK_SIZE_IN_PIXELS,
            },
        },
        HidingStyle::SolidFill => BlurStyle::SolidFill {
            color: match (&parameters.fill_color, base.style) {
                (Some(color_text), _) => parse_color("fill_color", color_text)?,
                (None, BlurStyle::SolidFill { color }) => color,
                (None, _) => kadr_core::color::Color::BLACK,
            },
        },
    };
    Ok(TrackedBlur {
        style,
        shape: match parameters.shape {
            Some(HiddenShape::Ellipse) => BlurShape::Ellipse,
            Some(HiddenShape::Rectangle) => BlurShape::Rectangle,
            None => base.shape,
        },
        margin_in_percent: parameters
            .margin_in_percent
            .unwrap_or(base.margin_in_percent),
        region_samples: Vec::new().into(),
        ..base.clone()
    })
}

fn whole_pixels(strength: f32) -> Result<u32, ToolError> {
    if !strength.is_finite() || strength < 0.0 {
        return Err(ToolError::new(format!(
            "strength_in_pixels must be a positive number of pixels, not {strength}"
        )));
    }
    Ok(strength.round() as u32)
}

/// Refuses a style the project rules would refuse, before spending time on the
/// analysis: the style is tried on a copy of the project.
fn check_style_is_valid(
    project: &Project,
    clip_id: ClipId,
    replaced_effect: Option<EffectId>,
    style: &TrackedBlur,
) -> Result<(), ToolError> {
    let mut trial = EditSession::new(project.clone())?;
    let kind = EffectKind::TrackedBlur(style.clone());
    match replaced_effect {
        Some(effect_id) => trial.execute(ReplaceEffect::new(clip_id, effect_id, kind))?,
        None => trial.execute(AddEffect::new(clip_id, kind))?,
    };
    Ok(())
}

/// The tracking error, with what to do about it.
fn tracking_error_for_claude(message: &str) -> ToolError {
    ToolError::new(format!(
        "{message}. Check the clip with get_timeline and the rectangle on a fresh get_frame (with \
         this clip_id and time), in the source video's pixels"
    ))
}

// ----- get_blur_status -----

const GET_BLUR_STATUS_DESCRIPTION: &str = "\
Follows blur_region analyses and shows what is left to check. With task_id: that analysis \
(running: percent done and time left; finished: the blur's effect_id and the ranges to check; \
failed or cancelled: why). With clip_id: every tracked blur of that clip and its ranges to \
check. With neither: every analysis and every tracked blur of the project.

A range to check is \"uncertain\" (the tracker probably followed the region; the hidden area was \
widened) or \"lost\" (the region was hidden or left the picture, or the frames were never \
analysed: shown since the blur was made, by a transition showing the clip further past its cut \
or the clip made longer; the blur stays where it was last seen). Times are seconds on the \
timeline; a range may lie just outside the clip, where the transition of the clip touching it \
shows it underneath. Look at look_at_time_in_seconds with \
get_frame and the clip_id: if the face shows, correct it with blur_region, the clip_id and the \
blur's effect_id, even at such a time.

Example: {\"task_id\": \"blur-1\"}";

/// Parameters of `get_blur_status`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetBlurStatusParameters {
    /// The task given by blur_region, for example "blur-1".
    task_id: Option<String>,
    /// A clip whose tracked blurs to show, for example 4.
    clip_id: Option<u64>,
}

fn get_blur_status(
    toolbox: &mut ToolCall<'_>,
    parameters: GetBlurStatusParameters,
) -> Result<ToolOutput, ToolError> {
    match (&parameters.task_id, parameters.clip_id) {
        (Some(_), Some(_)) => Err(ToolError::new(
            "give task_id or clip_id, not both (or neither for everything)",
        )),
        (Some(task_id), None) => {
            let status = toolbox.blur_tasks().status(task_id)?;
            let view = task_view(toolbox.require_project().ok(), &status);
            Ok(ToolOutput::message_with_details(task_message(&view), &view))
        }
        (None, Some(raw_clip_id)) => {
            let project = toolbox.require_project()?;
            let clip_id = ClipId::from_raw(raw_clip_id);
            let (_, clip) = project.require_clip(clip_id)?;
            let blurs = blur_views_of_clip(project, clip);
            let message = match blurs.len() {
                0 => format!("Clip {clip_id} has no tracked blur. Add one with blur_region."),
                count => format!(
                    "Clip {clip_id} has {count} tracked blur(s); {} range(s) to check.",
                    blurs
                        .iter()
                        .map(|blur| blur.ranges_to_check.len())
                        .sum::<usize>()
                ),
            };
            Ok(ToolOutput::message_with_details(message, &blurs))
        }
        (None, None) => {
            let project = toolbox.require_project().ok();
            let tasks: Vec<BlurTaskView> = toolbox
                .blur_tasks()
                .all_statuses()
                .iter()
                .map(|status| task_view(project, status))
                .collect();
            let blurs: Vec<TrackedBlurView> = project
                .map(|project| {
                    project
                        .timeline()
                        .tracks()
                        .iter()
                        .flat_map(|track| track.clips())
                        .flat_map(|clip| blur_views_of_clip(project, clip))
                        .collect()
                })
                .unwrap_or_default();
            let message = format!(
                "{} blur analysis task(s) since Kadr started; {} tracked blur(s) in the project.",
                tasks.len(),
                blurs.len()
            );
            Ok(ToolOutput::message_with_details(
                message,
                &serde_json::json!({ "tasks": tasks, "tracked_blurs": blurs }),
            ))
        }
    }
}

/// One analysis, as shown to Claude.
#[derive(Debug, Serialize)]
struct BlurTaskView {
    task_id: String,
    clip_id: u64,
    /// "new_blur" or "correction".
    purpose: &'static str,
    /// "running", "finished", "failed" or "cancelled".
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    percent_done: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    estimated_seconds_left: Option<f64>,
    elapsed_seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    frame_counts: Option<FrameCountsView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    /// The blur as it is in the project now.
    #[serde(skip_serializing_if = "Option::is_none")]
    tracked_blur: Option<TrackedBlurView>,
}

/// How many frames the tracker was confident, uncertain and lost on.
#[derive(Debug, Serialize)]
struct FrameCountsView {
    confident: usize,
    uncertain: usize,
    lost: usize,
}

/// A tracked blur and the ranges to check.
#[derive(Debug, Serialize)]
struct TrackedBlurView {
    clip_id: u64,
    effect_id: u64,
    is_enabled: bool,
    style: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    strength_in_pixels: Option<f32>,
    shape: &'static str,
    margin_in_percent: f32,
    /// How many times it was corrected.
    correction_count: usize,
    ranges_to_check: Vec<RangeToCheckView>,
}

/// A stretch where the tracker was unsure, in timeline seconds.
#[derive(Debug, Serialize)]
struct RangeToCheckView {
    start_time_in_seconds: f64,
    /// The start of the last unsure frame.
    end_time_in_seconds: f64,
    /// A good time to look at with get_frame (the middle of the range).
    look_at_time_in_seconds: f64,
    /// "uncertain" or "lost" (lost also for frames the blur never analysed).
    confidence: &'static str,
}

fn task_view(project: Option<&Project>, status: &BlurTaskStatus) -> BlurTaskView {
    let (purpose, corrected_effect) = match &status.purpose {
        BlurTaskPurpose::NewBlur { .. } => ("new_blur", None),
        BlurTaskPurpose::Correction { effect_id, .. } => ("correction", Some(*effect_id)),
    };
    let mut view = BlurTaskView {
        task_id: status.task_id.clone(),
        clip_id: status.clip_id.raw(),
        purpose,
        state: "running",
        percent_done: None,
        estimated_seconds_left: None,
        elapsed_seconds: rounded_to_tenths(status.elapsed.as_secs_f64()),
        frame_counts: None,
        reason: None,
        tracked_blur: None,
    };
    match &status.state {
        BlurTaskState::Running { progress } => {
            if progress.total_frame_count > 0 {
                let fraction = progress.fraction();
                view.percent_done = Some(rounded_to_tenths(fraction * 100.0));
                if fraction > 0.0 {
                    let elapsed = status.elapsed.as_secs_f64();
                    view.estimated_seconds_left =
                        Some(rounded_to_tenths(elapsed / fraction - elapsed));
                }
            }
        }
        // Finished, being added to the project right now.
        BlurTaskState::Analysed { .. } => view.percent_done = Some(100.0),
        BlurTaskState::Applied {
            effect_id,
            confidence_counts: (confident, uncertain, lost),
            ..
        } => {
            view.state = "finished";
            view.frame_counts = Some(FrameCountsView {
                confident: *confident,
                uncertain: *uncertain,
                lost: *lost,
            });
            view.tracked_blur = project.and_then(|project| {
                let (_, clip) = project.require_clip(status.clip_id).ok()?;
                blur_views_of_clip(project, clip)
                    .into_iter()
                    .find(|blur| blur.effect_id == effect_id.raw())
            });
        }
        BlurTaskState::Failed { reason } => {
            view.state = "failed";
            view.reason = Some(reason.clone());
        }
        BlurTaskState::Cancelled => view.state = "cancelled",
    }
    if view.tracked_blur.is_none()
        && let Some(effect_id) = corrected_effect
        && view.state == "finished"
    {
        view.reason = Some(format!(
            "blur {effect_id} is no longer on clip {}",
            status.clip_id
        ));
    }
    view
}

fn task_message(view: &BlurTaskView) -> String {
    let task_id = &view.task_id;
    let clip_id = view.clip_id;
    match view.state {
        "running" => match (view.percent_done, view.estimated_seconds_left) {
            (Some(percent), Some(seconds_left)) => format!(
                "{task_id} is analysing clip {clip_id}: {percent} % done, about {seconds_left} s \
                 left. Call get_blur_status again in a few seconds."
            ),
            _ => format!(
                "{task_id} is starting on clip {clip_id}. Call get_blur_status again in a few \
                 seconds."
            ),
        },
        "finished" => match &view.tracked_blur {
            Some(blur) if blur.ranges_to_check.is_empty() => format!(
                "{task_id} finished in {} s: tracked blur {} hides the region on clip {clip_id}, \
                 and the tracker was confident on every frame. Look at one or two frames with \
                 get_frame (clip_id {clip_id}) to confirm it is hidden.",
                view.elapsed_seconds, blur.effect_id
            ),
            Some(blur) => format!(
                "{task_id} finished in {} s: tracked blur {effect_id} hides the region on clip \
                 {clip_id}. Check the {} range(s) below with get_frame (clip_id {clip_id}, \
                 look_at_time_in_seconds). Where the face shows, call blur_region with effect_id \
                 {effect_id}, that time and the face's rectangle there.",
                view.elapsed_seconds,
                blur.ranges_to_check.len(),
                effect_id = blur.effect_id
            ),
            None => format!(
                "{task_id} finished, but its blur is no longer in the project (undone or removed)."
            ),
        },
        "failed" => format!(
            "{task_id} failed: {}. Nothing was changed.",
            view.reason.as_deref().unwrap_or("unknown reason")
        ),
        _ => format!("{task_id} was cancelled. Nothing was changed."),
    }
}

/// The tracked blurs of `clip` (of `project`), with their ranges to check.
fn blur_views_of_clip(project: &Project, clip: &Clip) -> Vec<TrackedBlurView> {
    clip.effects
        .iter()
        .filter_map(|effect| match &effect.kind {
            EffectKind::TrackedBlur(blur) => Some(TrackedBlurView {
                clip_id: clip.id.raw(),
                effect_id: effect.id.raw(),
                is_enabled: effect.is_enabled,
                style: match blur.style {
                    BlurStyle::GaussianBlur { .. } => "gaussian_blur",
                    BlurStyle::Pixelate { .. } => "pixelate",
                    BlurStyle::SolidFill { .. } => "solid_fill",
                },
                strength_in_pixels: match blur.style {
                    BlurStyle::GaussianBlur { radius_in_pixels } => Some(radius_in_pixels),
                    BlurStyle::Pixelate {
                        block_size_in_pixels,
                    } => Some(block_size_in_pixels as f32),
                    BlurStyle::SolidFill { .. } => None,
                },
                shape: match blur.shape {
                    BlurShape::Ellipse => "ellipse",
                    BlurShape::Rectangle => "rectangle",
                },
                margin_in_percent: blur.margin_in_percent,
                correction_count: blur
                    .region_samples
                    .iter()
                    .filter(|sample| {
                        sample.origin == kadr_core::effect::RegionSampleOrigin::ManualCorrection
                    })
                    .count(),
                ranges_to_check: tracked_blur_ranges_to_check(project, clip.id, blur)
                    .iter()
                    .filter_map(|range| range_on_timeline(project, clip, range))
                    .collect(),
            }),
            EffectKind::ColorAdjustment(_)
            | EffectKind::ColorLut(_)
            | EffectKind::Stabilization(_)
            | EffectKind::ChromaKey(_)
            | EffectKind::Sharpen(_)
            | EffectKind::Vignette(_)
            | EffectKind::Equalizer(_)
            | EffectKind::Echo(_)
            | EffectKind::Reverb(_)
            | EffectKind::PitchShift(_) => None,
        })
        .collect()
}

/// The part of `range` the clip shows, in timeline seconds: inside the clip,
/// and in its handles, under the transition of the clip touching it (Claude
/// looks there with get_frame and corrects there with blur_region, both with
/// this clip's id). `None` when the clip does not show it (trimmed away).
fn range_on_timeline(
    project: &Project,
    clip: &Clip,
    range: &UnsureRange,
) -> Option<RangeToCheckView> {
    // The range's last frame is included: up to one tick past its start.
    let (start, end_excluded) = timeline_range_showing_source(
        project,
        clip.id,
        range.first_source_time,
        range.last_source_time + TimeSpan::from_ticks(1),
    )
    .ok()??;
    let end = end_excluded
        .checked_sub(TimeSpan::from_ticks(1))
        .map_or(start, |end| end.max(start));
    let middle = start + TimeSpan::from_ticks(end.span_since(start)?.ticks() / 2);
    Some(RangeToCheckView {
        start_time_in_seconds: seconds_of(start),
        end_time_in_seconds: seconds_of(end),
        look_at_time_in_seconds: seconds_of(middle),
        confidence: match range.confidence {
            TrackingConfidence::Lost => "lost",
            TrackingConfidence::Uncertain | TrackingConfidence::Confident => "uncertain",
        },
    })
}

/// The note an edit's answer ends with when the edit made tracked blurs show
/// frames they never analysed (a transition added or made longer beside their
/// clip), `before` being the project's frames never analysed before the edit:
/// each blur, where those frames are on the timeline, and how to correct it.
/// `None` when the edit made no blur show more of them.
pub(crate) fn frames_never_analysed_note(
    before: &FramesNeverAnalysedByBlur,
    project: &Project,
) -> Option<String> {
    let blurs: Vec<String> = before
        .blurs_showing_more_in(project)
        .into_iter()
        .filter_map(|(clip_id, effect_id)| {
            let (_, clip) = project.require_clip(clip_id).ok()?;
            let blur = find_tracked_blur(project, clip_id, effect_id).ok()?;
            let places: Vec<String> = tracked_blur_frames_never_analysed(project, clip_id, blur)
                .iter()
                .filter_map(|range| range_on_timeline(project, clip, range))
                .map(|range| {
                    format!(
                        "{} s to {} s",
                        range.start_time_in_seconds, range.end_time_in_seconds
                    )
                })
                .collect();
            Some(if places.is_empty() {
                format!("blur {effect_id} of clip {clip_id}")
            } else {
                format!(
                    "blur {effect_id} of clip {clip_id} ({})",
                    places.join(" and ")
                )
            })
        })
        .collect();
    (!blurs.is_empty()).then(|| {
        format!(
            "Tracked blur(s) now show frames they never analysed, where each holds its first \
             or last box whatever the face does: {}. Look there with get_frame (the clip_id, a \
             time in the range); where the face shows, correct the blur with blur_region (the \
             clip_id, the blur's effect_id, that time and the face's rectangle). \
             get_blur_status lists these frames as lost.",
            blurs.join(", ")
        )
    })
}

fn rounded_to_tenths(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

// ----- cancel_blur -----

const CANCEL_BLUR_DESCRIPTION: &str = "\
Stops a blur_region analysis that is still running; nothing is added to the project. A \
finished blur is removed with undo or remove_effect instead. Example: {\"task_id\": \"blur-1\"}";

/// Parameters of `cancel_blur`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CancelBlurParameters {
    /// The task given by blur_region, for example "blur-1".
    task_id: String,
}

fn cancel_blur(
    toolbox: &mut ToolCall<'_>,
    parameters: CancelBlurParameters,
) -> Result<ToolOutput, ToolError> {
    let status = toolbox.blur_tasks().cancel(&parameters.task_id)?;
    let message = match status.state {
        BlurTaskState::Applied { effect_id, .. } => format!(
            "{} had already finished: blur {effect_id} is in the project. Remove it with undo or \
             remove_effect if it is not wanted.",
            status.task_id
        ),
        BlurTaskState::Failed { reason } => {
            format!("{} had already failed: {reason}", status.task_id)
        }
        _ => format!(
            "{} is cancelled; nothing is added to the project.",
            status.task_id
        ),
    };
    Ok(ToolOutput::text(message))
}

// ----- Adding finished analyses to the project -----

/// Adds every finished analysis to the open project, each as one undo step, and
/// returns a sentence about each for Claude.
pub(crate) fn add_analysed_blurs_to_project(toolbox: &mut ToolCall<'_>) -> Vec<String> {
    let analysed = toolbox.blur_tasks().analysed_blurs();
    analysed
        .into_iter()
        .map(|analysed_blur| {
            let (outcome, notice) = match add_analysed_blur(toolbox, &analysed_blur) {
                Ok(effect_id) => (
                    BlurTaskState::Applied {
                        effect_id,
                        confidence_counts: analysed_blur.report.confidence_counts(),
                        duration: analysed_blur.duration,
                    },
                    format!(
                        "{} finished: tracked blur {effect_id} is on clip {} (see get_blur_status).",
                        analysed_blur.task_id, analysed_blur.clip.clip_id
                    ),
                ),
                Err(error) => {
                    let reason = format!(
                        "the analysis finished but its result could not be added to the project: \
                         {error}"
                    );
                    let notice = format!("{} failed: {reason}.", analysed_blur.task_id);
                    (BlurTaskState::Failed { reason }, notice)
                }
            };
            toolbox
                .blur_tasks()
                .record_outcome(analysed_blur.task_number, outcome);
            notice
        })
        .collect()
}

/// Stops the analyses whose result was not added yet, and names each, as
/// `blur-1 (a new blur on clip 3 of "trip.kadr")`
/// ([`crate::KadrToolbox::stop_unfinished_analyses`]).
pub(crate) fn stop_unfinished_blurs(tasks: &BlurTasks) -> Vec<String> {
    tasks
        .stop_unfinished()
        .into_iter()
        .map(|status| {
            let clip_id = status.clip_id;
            let what = match status.purpose {
                BlurTaskPurpose::NewBlur { .. } => format!("a new blur on clip {clip_id}"),
                BlurTaskPurpose::Correction { effect_id, .. } => {
                    format!("a correction of blur {effect_id} on clip {clip_id}")
                }
            };
            format!(
                "{} ({what} of \"{}\")",
                status.task_id,
                status.project_file.display()
            )
        })
        .collect()
}

fn add_analysed_blur(
    toolbox: &mut ToolCall<'_>,
    analysed: &AnalysedBlur,
) -> Result<EffectId, ToolError> {
    let session = toolbox.require_project_session()?;
    // A renamed project, or one saved under another name, is the same project;
    // one opened again may have changed meanwhile (its pictures turned upright).
    if session.opening_identity() != analysed.clip.project_opening {
        return Err(ToolError::new(format!(
            "the project \"{}\" was closed or opened again before the analysis ended. Call \
             blur_region again on the project open now",
            analysed.clip.project_file.display()
        )));
    }
    ensure_clip_shows_what_was_analysed(session.project(), &analysed.clip)?;
    let clip_id = analysed.clip.clip_id;
    match &analysed.purpose {
        BlurTaskPurpose::NewBlur { style } => {
            let kind = EffectKind::TrackedBlur(analysed.report.tracked_blur_like(style));
            toolbox.change_project(&format!("Blur a region on clip {clip_id}"), |transaction| {
                let created = transaction.execute(AddEffect::new(clip_id, kind))?;
                Ok(created
                    .first_effect_id()
                    .ok_or_else(|| missing_created_object("effect"))?)
            })
        }
        BlurTaskPurpose::Correction {
            effect_id,
            new_style,
        } => {
            let current = find_tracked_blur(toolbox.require_project()?, clip_id, *effect_id)
                .map_err(|error| ToolError::new(error.to_string()))?;
            let corrected = corrected_tracked_blur(current, &analysed.request, &analysed.report);
            let corrected = match new_style {
                Some(style) => TrackedBlur {
                    region_samples: corrected.region_samples,
                    ..style.clone()
                },
                None => corrected,
            };
            let effect_id = *effect_id;
            toolbox.change_project(
                &format!("Correct blur {effect_id} on clip {clip_id}"),
                |transaction| {
                    transaction.execute(ReplaceEffect::new(
                        clip_id,
                        effect_id,
                        EffectKind::TrackedBlur(corrected),
                    ))?;
                    Ok(effect_id)
                },
            )
        }
    }
}

/// Refuses to add an analysis to a clip that no longer shows what was analysed:
/// cut or trimmed meanwhile (the pieces cut from it would show the face, and
/// they hold no blur yet to copy), its video described again, or more of it
/// shown past its cuts, under the transitions of the clips touching it, than
/// was analysed. The rule is on what shows, not on what changed: the
/// transition at the cut after it (the next clip's start) added or made
/// longer, the clip sped up or moved next to one, or a neighbour shorter than
/// its two transitions drawing the one at this clip's cut longer (its other
/// transition removed or shortened, it made longer, or it cut into pieces:
/// the piece touching this clip loses its other transition) all show more of
/// it. A change that shows no more of it is fine, as the analysis covers
/// it: a transition at its edges removed or shortened, the clip moved away
/// from one, or the transition at its own start added or changed, which shows
/// the clip before it.
fn ensure_clip_shows_what_was_analysed(
    project: &Project,
    analysed: &AnalysedClip,
) -> Result<(), ToolError> {
    let clip_id = analysed.clip_id;
    let footage = ClipFootage::of_clip(project, clip_id)
        .map_err(|error| ToolError::new(error.to_string()))?;
    let before = &analysed.footage;
    let Some(change) = footage.change_since(before) else {
        return Ok(());
    };
    let change = match change {
        FootageChange::CutOrTrimmed => format!(
            "clip {clip_id} was cut or trimmed while it was analysed (it shows {} s to {} s of \
             its video now, {} s to {} s when the analysis started)",
            seconds_of(footage.clip_source_start),
            seconds_of(footage.clip_source_end),
            seconds_of(before.clip_source_start),
            seconds_of(before.clip_source_end)
        ),
        FootageChange::TransitionsChanged => format!(
            "the transitions of the clips touching clip {clip_id} show more of its video than \
             was analysed (with them it shows {} s to {} s of its video now, {} s to {} s when \
             the analysis started): the transition at the cut after it was added or made \
             longer, the clip was sped up or moved next to one, or a neighbour changed meanwhile",
            seconds_of(footage.shown_source_start),
            seconds_of(footage.shown_source_end),
            seconds_of(before.shown_source_start),
            seconds_of(before.shown_source_end)
        ),
        FootageChange::VideoDescribedAgain => {
            format!("the video of clip {clip_id} was described again while it was analysed")
        }
    };
    Err(ToolError::new(format!(
        "{change}, so the blur was not added: it would not hide the face everywhere the clip \
         and the pieces cut from it show it. Call get_timeline, then blur_region again on \
         clip {clip_id} and on every piece cut from it. Cutting a clip that already has its \
         blur is fine: the pieces keep it"
    )))
}

#[cfg(test)]
mod tests {
    //! What becomes of an analysis's result when the project changed while it
    //! ran. The analyses are recorded as finished (`BlurTasks::add_analysed_task`)
    //! rather than run on a real video.

    use std::path::PathBuf;
    use std::sync::Arc;

    use kadr_core::commands::{AddClip, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition};
    use kadr_core::effect::{RegionSample, RegionSampleOrigin};
    use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{FrameRate, Timestamp};
    use kadr_core::timeline::TrackKind;
    use kadr_engine::project_files::save_project_file;
    use kadr_engine::region_tracking::TrackedFrame;
    use kadr_engine::{FfmpegBackend, RegionTrackingReport};
    use serde_json::{Value, json};

    use super::*;
    use crate::{AllowedFolders, FileProjectHost, KadrToolbox, ProjectHost};

    const FRAME_RATE: FrameRate = FrameRate::FPS_30;

    /// Claude's toolbox in file mode, with a project open whose only clip shows
    /// 0 to 10 s of a 1920 × 1080 video.
    struct Fixture {
        folder: tempfile::TempDir,
        toolbox: KadrToolbox,
        host: FileProjectHost,
        clip_id: ClipId,
    }

    /// An analysis as `blur_region` starts it.
    struct StartedAnalysis {
        clip: AnalysedClip,
        purpose: BlurTaskPurpose,
        request: RegionTrackingRequest,
    }

    /// The face's rectangle, in the video's pixels.
    const FACE: PixelRegion = PixelRegion {
        left_in_pixels: 800.0,
        top_in_pixels: 300.0,
        width_in_pixels: 200.0,
        height_in_pixels: 250.0,
    };

    impl Fixture {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let mut session =
                EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
            let video_id = session
                .execute(ImportMedia::new(MediaAssetDescription {
                    file_path: folder.path().join("interview.mp4"),
                    display_name: "interview.mp4".to_string(),
                    kind: MediaKind::Video,
                    duration: Some(TimeSpan::from_whole_seconds(10)),
                    picture_size: Some(PictureSize {
                        width_in_pixels: 1920,
                        height_in_pixels: 1080,
                    }),
                    frame_rate: Some(FRAME_RATE),
                    audio_format: None,
                }))
                .unwrap()
                .first_media_asset_id()
                .unwrap();
            let track_id = session
                .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
                .unwrap()
                .first_track_id()
                .unwrap();
            let clip_id = session
                .execute(AddClip::media(
                    track_id,
                    video_id,
                    Timestamp::ZERO,
                    Timestamp::from_whole_seconds(10),
                    Timestamp::ZERO,
                ))
                .unwrap()
                .first_clip_id()
                .unwrap();
            let project_file = folder.path().join("edit.kadr");
            save_project_file(session.project(), &project_file).unwrap();
            let mut fixture = Self {
                toolbox: KadrToolbox::new(
                    AllowedFolders::new([folder.path().to_path_buf()]),
                    Arc::new(FfmpegBackend::new().unwrap()),
                ),
                folder,
                host: FileProjectHost::default(),
                clip_id,
            };
            fixture.call(
                "open_project",
                json!({ "file_path": project_file.display().to_string() }),
            );
            fixture
        }

        /// `file_name` in the test's folder, written as the tools resolve it:
        /// the temporary folder can be a link (macOS) or a short name
        /// (Windows), and the tools name projects by their canonical path.
        fn path_in_folder(&self, file_name: &str) -> PathBuf {
            dunce::canonicalize(self.folder.path())
                .unwrap()
                .join(file_name)
        }

        /// Runs a tool that must succeed.
        fn call(&mut self, tool_name: &str, arguments: Value) {
            self.answer_of(tool_name, arguments);
        }

        /// Runs a tool that must succeed, and returns its answer's text.
        fn answer_of(&mut self, tool_name: &str, arguments: Value) -> String {
            let output = self
                .toolbox
                .call_tool_on(&mut self.host, tool_name, arguments);
            assert!(
                !output.is_error,
                "{tool_name} failed: {}",
                output.all_text()
            );
            output.all_text()
        }

        fn project(&self) -> &Project {
            self.host.open_project().unwrap().project()
        }

        /// A new blur's analysis of the clip, selected 2 s after its start,
        /// starting now.
        fn start_analysis(&self) -> StartedAnalysis {
            let session = self.host.open_project().unwrap();
            let (_, clip) = session.project().require_clip(self.clip_id).unwrap();
            StartedAnalysis {
                clip: analysed_clip_now(session, self.clip_id).unwrap(),
                purpose: BlurTaskPurpose::NewBlur {
                    style: TrackedBlur::with_default_style(),
                },
                request: RegionTrackingRequest::for_clip(
                    session.project(),
                    self.clip_id,
                    clip.timeline_start + TimeSpan::from_whole_seconds(2),
                    FACE,
                )
                .unwrap(),
            }
        }

        /// The analysis correcting blur `effect_id` at 6 s, starting now.
        fn start_correction(&self, effect_id: EffectId) -> StartedAnalysis {
            let session = self.host.open_project().unwrap();
            StartedAnalysis {
                clip: analysed_clip_now(session, self.clip_id).unwrap(),
                purpose: BlurTaskPurpose::Correction {
                    effect_id,
                    new_style: None,
                },
                request: RegionTrackingRequest::for_correction(
                    session.project(),
                    self.clip_id,
                    effect_id,
                    Timestamp::from_whole_seconds(6),
                    FACE,
                )
                .unwrap(),
            }
        }

        /// Ends `analysis` (the region found where it was selected, on every
        /// frame) and lets the toolbox add it; returns the task's state then.
        fn finish_analysis(&mut self, analysis: StartedAnalysis) -> BlurTaskState {
            let report = steady_report(&analysis.request);
            let task_id = self.toolbox.blur_tasks_mut().add_analysed_task(
                analysis.clip,
                analysis.purpose,
                analysis.request,
                report,
            );
            self.toolbox
                .apply_finished_background_work_on(&mut self.host);
            self.toolbox
                .blur_tasks_mut()
                .status(&task_id)
                .unwrap()
                .state
        }

        /// How many tracked blurs the clips of the project have, in all.
        fn tracked_blur_count(&self) -> usize {
            self.project()
                .timeline()
                .tracks()
                .iter()
                .flat_map(|track| track.clips())
                .flat_map(|clip| blur_views_of_clip(self.project(), clip))
                .count()
        }
    }

    /// The region where it was selected, confidently, on every analysed frame.
    fn steady_report(request: &RegionTrackingRequest) -> RegionTrackingReport {
        let first_frame = FRAME_RATE.frame_index_at(request.source_start);
        let end_frame = FRAME_RATE.frame_index_at(request.source_end);
        let frames: Vec<TrackedFrame> = (first_frame..end_frame)
            .map(|frame_index| TrackedFrame {
                source_time: FRAME_RATE.timestamp_of_frame(frame_index),
                region: request.selection,
                confidence: TrackingConfidence::Confident,
                origin: RegionSampleOrigin::Tracker,
                peak_to_sidelobe_ratio: Some(20.0),
            })
            .collect();
        let region_samples = frames
            .iter()
            .map(|frame| RegionSample {
                source_time: frame.source_time,
                region: frame.region,
                confidence: frame.confidence,
                origin: frame.origin,
            })
            .collect();
        RegionTrackingReport {
            frames,
            region_samples,
            unsure_ranges: Vec::new(),
            shrink_factor: 3,
        }
    }

    fn failure_reason(state: &BlurTaskState) -> &str {
        match state {
            BlurTaskState::Failed { reason } => reason,
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[test]
    fn a_blur_analysed_unchanged_is_added_to_its_clip() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        let state = fixture.finish_analysis(analysis);
        assert!(matches!(state, BlurTaskState::Applied { .. }), "{state:?}");
        assert_eq!(fixture.tracked_blur_count(), 1);
    }

    #[test]
    fn an_analysis_stopped_when_calls_go_to_the_app_is_never_added() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        let report = steady_report(&analysis.request);
        let task_id = fixture.toolbox.blur_tasks_mut().add_analysed_task(
            analysis.clip,
            analysis.purpose,
            analysis.request,
            report,
        );
        assert!(fixture.toolbox.has_finished_background_work());

        let stopped = fixture.toolbox.stop_unfinished_analyses();
        let project_file = fixture.path_in_folder("edit.kadr");
        assert_eq!(
            stopped,
            [format!(
                "{task_id} (a new blur on clip {} of \"{}\")",
                fixture.clip_id,
                project_file.display()
            )]
        );
        assert!(!fixture.toolbox.has_finished_background_work());
        fixture
            .toolbox
            .apply_finished_background_work_on(&mut fixture.host);
        assert_eq!(fixture.tracked_blur_count(), 0);
        let state = fixture
            .toolbox
            .blur_tasks_mut()
            .status(&task_id)
            .unwrap()
            .state;
        assert_eq!(state, BlurTaskState::Cancelled);
        // Nothing is left to stop, or to tell.
        assert!(fixture.toolbox.stop_unfinished_analyses().is_empty());
        assert!(fixture.toolbox.take_background_notices().is_empty());
    }

    #[test]
    fn a_project_saved_under_another_name_meanwhile_still_gets_its_blur() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        let renamed = fixture.path_in_folder("renamed.kadr");
        fixture.call(
            "save_project",
            json!({ "file_path": renamed.display().to_string() }),
        );

        let state = fixture.finish_analysis(analysis);
        assert!(matches!(state, BlurTaskState::Applied { .. }), "{state:?}");
        assert_eq!(fixture.tracked_blur_count(), 1);
        assert_eq!(
            fixture.host.open_project().unwrap().file_path(),
            renamed.as_path()
        );
    }

    #[test]
    fn a_project_opened_again_meanwhile_gets_no_blur() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        // Opening the file again may correct the project (pictures turned upright).
        let project_file = fixture.path_in_folder("edit.kadr");
        fixture.call(
            "open_project",
            json!({ "file_path": project_file.display().to_string() }),
        );

        let state = fixture.finish_analysis(analysis);
        assert!(failure_reason(&state).contains("opened again"), "{state:?}");
        assert_eq!(fixture.tracked_blur_count(), 0);
    }

    #[test]
    fn a_clip_cut_meanwhile_gets_no_blur_rather_than_one_on_its_first_piece() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        // The second piece gets a copy of the clip's effects: no blur yet.
        let clip_id = fixture.clip_id.raw();
        fixture.call(
            "split_clip",
            json!({ "clip_id": clip_id, "time_in_seconds": 4.0 }),
        );

        let state = fixture.finish_analysis(analysis);
        let reason = failure_reason(&state);
        assert!(reason.contains("was cut or trimmed"), "{reason}");
        assert!(reason.contains("every piece cut from it"), "{reason}");
        assert_eq!(fixture.tracked_blur_count(), 0);
    }

    #[test]
    fn a_clip_moved_meanwhile_still_gets_its_blur() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        let clip_id = fixture.clip_id.raw();
        fixture.call(
            "move_clip",
            json!({ "clip_id": clip_id, "start_time_in_seconds": 3.0 }),
        );

        let state = fixture.finish_analysis(analysis);
        assert!(matches!(state, BlurTaskState::Applied { .. }), "{state:?}");
        assert_eq!(fixture.tracked_blur_count(), 1);
    }

    /// Cuts the clip at 4 s, and fades the second piece in over 1 s: the
    /// first piece (the fixture's clip) shows 0 to 4 s of the video, and 4 to
    /// 5 s under the fade.
    fn cut_with_a_fade(fixture: &mut Fixture) {
        let clip_id = fixture.clip_id.raw();
        fixture.call(
            "split_clip",
            json!({ "clip_id": clip_id, "time_in_seconds": 4.0 }),
        );
        fixture.call(
            "add_transition",
            json!({ "clip_id": clip_id, "edge": "end", "duration_in_seconds": 1.0 }),
        );
    }

    #[test]
    fn a_transition_removed_beside_the_clip_meanwhile_keeps_its_blur() {
        let mut fixture = Fixture::new();
        cut_with_a_fade(&mut fixture);
        let analysis = fixture.start_analysis();
        // The clip shows less of what was analysed: all of it is still covered.
        let clip_id = fixture.clip_id.raw();
        fixture.call(
            "remove_transitions",
            json!({ "clip_id": clip_id, "edge": "end" }),
        );

        let state = fixture.finish_analysis(analysis);
        assert!(matches!(state, BlurTaskState::Applied { .. }), "{state:?}");
        assert_eq!(fixture.tracked_blur_count(), 1);
    }

    #[test]
    fn a_transition_made_longer_beside_the_clip_meanwhile_is_refused() {
        let mut fixture = Fixture::new();
        cut_with_a_fade(&mut fixture);
        let analysis = fixture.start_analysis();
        // Under a 2 s fade, the clip shows 4 to 6 s of its video: not analysed.
        let clip_id = fixture.clip_id.raw();
        fixture.call(
            "add_transition",
            json!({ "clip_id": clip_id, "edge": "end", "duration_in_seconds": 2.0 }),
        );

        let state = fixture.finish_analysis(analysis);
        let reason = failure_reason(&state);
        assert!(reason.contains("show more of its video"), "{reason}");
        assert!(reason.contains("0 s to 6 s"), "{reason}");
        assert_eq!(fixture.tracked_blur_count(), 0);
    }

    #[test]
    fn a_transition_added_at_the_clips_own_start_meanwhile_keeps_its_blur() {
        let mut fixture = Fixture::new();
        let first_piece = fixture.clip_id;
        fixture.call(
            "split_clip",
            json!({ "clip_id": first_piece.raw(), "time_in_seconds": 4.0 }),
        );
        // The second piece, showing 4 to 10 s of the video, is the one blurred.
        let (_, second_piece) = fixture
            .project()
            .timeline()
            .all_clips()
            .find(|(_, clip)| clip.id != first_piece)
            .unwrap();
        let blurred_clip = second_piece.id;
        fixture.clip_id = blurred_clip;
        let analysis = fixture.start_analysis();
        // A 1 s fade at its start: the cut's transition, under which the first
        // piece goes on past its end. The second piece shows no more of its video.
        fixture.call(
            "add_transition",
            json!({ "clip_id": blurred_clip.raw(), "edge": "start", "duration_in_seconds": 1.0 }),
        );
        let footage_of = |clip_id| ClipFootage::of_clip(fixture.project(), clip_id).unwrap();
        assert_eq!(
            footage_of(first_piece).shown_source_end,
            Timestamp::from_whole_seconds(5)
        );
        assert_eq!(footage_of(blurred_clip), analysis.clip.footage);

        let state = fixture.finish_analysis(analysis);
        assert!(matches!(state, BlurTaskState::Applied { .. }), "{state:?}");
        assert_eq!(fixture.tracked_blur_count(), 1);
    }

    #[test]
    fn a_clip_sped_up_next_to_a_transition_meanwhile_is_refused() {
        let mut fixture = Fixture::new();
        cut_with_a_fade(&mut fixture);
        let analysis = fixture.start_analysis();
        // No transition changed, but at twice the speed the 1 s fade shows 4 to
        // 6 s of its video: not analysed (blur_region's description says so).
        let clip_id = fixture.clip_id.raw();
        fixture.call(
            "set_clip_speed",
            json!({ "clip_id": clip_id, "speed": 2.0, "shift_later_clips": true }),
        );

        let state = fixture.finish_analysis(analysis);
        let reason = failure_reason(&state);
        assert!(reason.contains("show more of its video"), "{reason}");
        assert!(reason.contains("0 s to 6 s"), "{reason}");
        assert_eq!(fixture.tracked_blur_count(), 0);
    }

    #[test]
    fn a_correction_of_a_clip_cut_meanwhile_is_refused() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        let BlurTaskState::Applied { effect_id, .. } = fixture.finish_analysis(analysis) else {
            panic!("the first analysis should be added");
        };
        let correction = fixture.start_correction(effect_id);
        let project_before = fixture.project().clone();
        let clip_id = fixture.clip_id.raw();
        fixture.call(
            "split_clip",
            json!({ "clip_id": clip_id, "time_in_seconds": 4.0 }),
        );

        let state = fixture.finish_analysis(correction);
        assert!(
            failure_reason(&state).contains("was cut or trimmed"),
            "{state:?}"
        );
        // Both pieces keep the blur as it was before the correction.
        let blur_of_first_piece = |project: &Project| {
            find_tracked_blur(project, fixture.clip_id, effect_id)
                .unwrap()
                .clone()
        };
        assert_eq!(
            blur_of_first_piece(fixture.project()),
            blur_of_first_piece(&project_before)
        );
        assert_eq!(fixture.tracked_blur_count(), 2);
    }

    #[test]
    fn the_same_blur_in_a_project_opened_again_is_not_refused_as_being_corrected() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        let BlurTaskState::Applied { effect_id, .. } = fixture.finish_analysis(analysis) else {
            panic!("the first analysis should be added");
        };
        let backend: Arc<dyn kadr_engine::MediaBackend> = Arc::new(FfmpegBackend::new().unwrap());
        // A correction of that blur of this opening is still running.
        let running = fixture.start_correction(effect_id);
        let running_task = fixture.toolbox.blur_tasks_mut().add_running_task(
            running.clip,
            running.purpose,
            running.request,
        );

        // Correcting the same blur of the same opening is refused meanwhile.
        let again = fixture.start_correction(effect_id);
        let error = fixture
            .toolbox
            .blur_tasks_mut()
            .start(
                again.clip,
                again.purpose,
                again.request,
                Arc::clone(&backend),
            )
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(&format!(
                "{running_task} is still correcting blur {effect_id}"
            )),
            "{error}"
        );

        // The file opened again: its blur of the same ids belongs to another
        // opening, where the running correction can never be added.
        let project_file = fixture.path_in_folder("edit.kadr");
        fixture.call(
            "open_project",
            json!({ "file_path": project_file.display().to_string() }),
        );
        let reopened = fixture.start_correction(effect_id);
        assert_eq!(reopened.clip.clip_id, fixture.clip_id);
        let task_id = fixture
            .toolbox
            .blur_tasks_mut()
            .start(reopened.clip, reopened.purpose, reopened.request, backend)
            .unwrap();
        assert_ne!(task_id, running_task);
    }

    #[test]
    fn ranges_to_check_include_what_a_transition_shows_past_the_cut() {
        use kadr_core::commands::{ClipEdge, SetClipTransition};
        use kadr_core::transition::{Transition, TransitionStyle};

        // Two pieces of a video, the second fading in over 1 s: the first one
        // shows under it, past its cut, from 4 s to 5 s.
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let video_id = session
            .execute(ImportMedia::new(MediaAssetDescription {
                file_path: PathBuf::from("C:/videos/interview.mp4"),
                display_name: "interview.mp4".to_string(),
                kind: MediaKind::Video,
                duration: Some(TimeSpan::from_whole_seconds(10)),
                picture_size: Some(PictureSize {
                    width_in_pixels: 1920,
                    height_in_pixels: 1080,
                }),
                frame_rate: Some(FRAME_RATE),
                audio_format: None,
            }))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let seconds = Timestamp::from_whole_seconds;
        let [first, second] = [(0, 4, 0), (6, 10, 4)].map(|(source_start, source_end, start)| {
            session
                .execute(AddClip::media(
                    track_id,
                    video_id,
                    seconds(source_start),
                    seconds(source_end),
                    seconds(start),
                ))
                .unwrap()
                .first_clip_id()
                .unwrap()
        });
        session
            .execute(SetClipTransition::new(
                second,
                ClipEdge::Start,
                Some(Transition {
                    style: TransitionStyle::Fade,
                    duration: TimeSpan::from_whole_seconds(1),
                }),
            ))
            .unwrap();
        let project = session.project();
        let (_, clip) = project.require_clip(first).unwrap();
        let unsure_from = |first_millisecond, last_millisecond| UnsureRange {
            first_source_time: Timestamp::from_milliseconds(first_millisecond),
            last_source_time: Timestamp::from_milliseconds(last_millisecond),
            confidence: TrackingConfidence::Lost,
        };

        let under_the_transition = range_on_timeline(project, clip, &unsure_from(4_200, 4_600))
            .expect("the transition shows it");
        assert_eq!(
            (
                under_the_transition.start_time_in_seconds,
                under_the_transition.end_time_in_seconds,
                under_the_transition.look_at_time_in_seconds,
            ),
            (4.2, 4.6, 4.4)
        );
        // Across the cut, as one range.
        let across = range_on_timeline(project, clip, &unsure_from(3_500, 4_500)).unwrap();
        assert_eq!(
            (across.start_time_in_seconds, across.end_time_in_seconds),
            (3.5, 4.5)
        );
        // Past what the transition shows: nothing to check.
        assert!(range_on_timeline(project, clip, &unsure_from(5_200, 5_600)).is_none());
    }

    #[test]
    fn frames_a_transition_set_later_shows_are_lost_ranges_to_check() {
        let mut fixture = Fixture::new();
        let clip_id = fixture.clip_id.raw();
        fixture.call(
            "split_clip",
            json!({ "clip_id": clip_id, "time_in_seconds": 4.0 }),
        );
        let analysis = fixture.start_analysis();
        let state = fixture.finish_analysis(analysis);
        assert!(matches!(state, BlurTaskState::Applied { .. }), "{state:?}");
        let ranges_to_check = |fixture: &Fixture| -> Vec<(f64, f64, &'static str)> {
            let (_, clip) = fixture.project().require_clip(fixture.clip_id).unwrap();
            blur_views_of_clip(fixture.project(), clip)
                .into_iter()
                .flat_map(|blur| blur.ranges_to_check)
                .map(|range| {
                    (
                        range.start_time_in_seconds,
                        range.end_time_in_seconds,
                        range.confidence,
                    )
                })
                .collect()
        };
        // The clip's view (get_clip, and the answers of its edits) counts the
        // frames it shows as those ranges list them.
        let frame_counts = |fixture: &Fixture| -> (Value, Value, Value) {
            let view =
                crate::tools::timeline_tools::clip_details(fixture.project(), fixture.clip_id)
                    .unwrap();
            let blur = &serde_json::to_value(view).unwrap()["effects"][0];
            (
                blur["tracked_frame_count"].clone(),
                blur["uncertain_frame_count"].clone(),
                blur["lost_frame_count"].clone(),
            )
        };
        // Confident on every frame it analysed: nothing to check.
        assert!(ranges_to_check(&fixture).is_empty());
        assert_eq!(frame_counts(&fixture), (json!(120), json!(0), json!(0)));

        // A 1 s fade set afterwards shows the first piece from 4 s to 5 s:
        // frames the analysis never saw, where the blur holds its last box.
        fixture.call(
            "add_transition",
            json!({ "clip_id": clip_id, "edge": "end", "duration_in_seconds": 1.0 }),
        );
        let ranges = ranges_to_check(&fixture);
        assert_eq!(ranges.len(), 1, "{ranges:?}");
        let (start, end, confidence) = ranges[0];
        assert_eq!((start, confidence), (4.0, "lost"));
        // Up to the start of the last frame shown (149, at 4.967 s).
        assert!(4.9 < end && end < 5.0, "{end}");
        // Its 30 frames are lost in the clip's view too.
        assert_eq!(frame_counts(&fixture), (json!(120), json!(0), json!(30)));
    }

    #[test]
    fn a_transition_showing_frames_a_blur_never_analysed_says_so() {
        let mut fixture = Fixture::new();
        let clip_id = fixture.clip_id.raw();
        fixture.call(
            "split_clip",
            json!({ "clip_id": clip_id, "time_in_seconds": 4.0 }),
        );
        let analysis = fixture.start_analysis();
        let BlurTaskState::Applied { effect_id, .. } = fixture.finish_analysis(analysis) else {
            panic!("the blur was not added");
        };
        let note_on_the_blur =
            |end: &str| format!("blur {effect_id} of clip {clip_id} (4 s to {end} s)");

        // A half-second fade at the cut shows the blurred piece from 4 s to
        // 4.5 s, frames its blur never analysed (the last one starts at 4.467 s).
        let answer = fixture.answer_of(
            "add_transition",
            json!({ "clip_id": clip_id, "edge": "end" }),
        );
        assert!(answer.contains(&note_on_the_blur("4.466667")), "{answer}");
        assert!(
            answer.contains("correct the blur with blur_region"),
            "{answer}"
        );
        // The same fade again shows no more of them: nothing to say.
        let answer = fixture.answer_of(
            "add_transition",
            json!({ "clip_id": clip_id, "edge": "end" }),
        );
        assert!(!answer.contains("never analysed"), "{answer}");
        // A longer one at every cut shows more of them.
        let answer = fixture.answer_of(
            "add_transitions_at_cuts",
            json!({ "duration_in_seconds": 1.0 }),
        );
        assert!(answer.contains(&note_on_the_blur("4.966667")), "{answer}");
        // Removed, it shows none.
        let answer = fixture.answer_of("remove_transitions", json!({ "everywhere": true }));
        assert!(!answer.contains("never analysed"), "{answer}");
    }
}
