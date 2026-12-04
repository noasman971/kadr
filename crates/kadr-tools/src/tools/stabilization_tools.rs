//! Stabilisation tools: steady a shaky camera on a clip, follow the analysis,
//! and tune how strongly the camera's motion is smoothed.
//!
//! `stabilize_clip` starts a background analysis (`kadr_engine::stabilization`)
//! and answers with a task identifier. When the analysis ends, the toolbox adds
//! the stabilisation to the project as one undo step (see
//! `stabilization_tasks.rs`). Changing the smoothing of a clip already
//! stabilised needs no new analysis: it is instant.

use kadr_core::clip::Clip;
use kadr_core::commands::{AddEffect, CreatedObjectsExt, ReplaceEffect};
use kadr_core::effect::{EffectKind, Stabilization};
use kadr_core::ids::{ClipId, EffectId};
use kadr_core::project::Project;
use kadr_core::time::TimeSpan;
use kadr_engine::clip_geometry::timeline_range_showing_source;
use kadr_engine::{
    ClipFootage, FootageChange, RegionTrackingError, StabilizationError, StabilizationRequest,
    stabilization_covers_clip, stabilization_summary, stabilization_with_smoothing,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::blur_tasks::AnalysedClip;
use crate::catalog::{ToolEffect, ToolEntry, declare_tool};
use crate::output::{ToolError, ToolOutput};
use crate::project_host::EditableProject;
use crate::stabilization_tasks::{
    AnalysedStabilization, StabilizationTaskState, StabilizationTaskStatus, StabilizationTasks,
};
use crate::time_input::seconds_of;
use crate::toolbox::ToolCall;
use crate::tools::picture_tools::ensure_project_media_readable;
use crate::tools::timeline_tools::missing_created_object;
use crate::views::zoom_in_percent;

/// The stabilisation tools.
pub(crate) fn stabilization_tools() -> Vec<ToolEntry> {
    vec![
        declare_tool(
            "stabilize_clip",
            "Steady a shaky clip",
            STABILIZE_CLIP_DESCRIPTION,
            ToolEffect::ChangesProject,
            stabilize_clip,
        ),
        declare_tool(
            STABILIZATION_STATUS_TOOL_NAME,
            "Follow a stabilisation",
            GET_STABILIZATION_STATUS_DESCRIPTION,
            ToolEffect::ReadsOnly,
            get_stabilization_status,
        ),
        declare_tool(
            "cancel_stabilization",
            "Cancel a stabilisation analysis",
            CANCEL_STABILIZATION_DESCRIPTION,
            ToolEffect::ChangesProject,
            cancel_stabilization,
        ),
    ]
}

/// The name of the status tool, whose answers need no background notice.
pub(crate) const STABILIZATION_STATUS_TOOL_NAME: &str = "get_stabilization_status";

/// Frames analysed per second, for the estimate given when an analysis starts
/// (1080p; smaller videos go faster).
const ESTIMATED_FRAMES_ANALYSED_PER_SECOND: f64 = 80.0;

// ----- stabilize_clip -----

const STABILIZE_CLIP_DESCRIPTION: &str = "\
Steadies a shaky video clip (handheld phone, walking): Kadr measures how the camera moved \
(classic computer vision, no AI), smooths that motion and moves each frame to follow the smooth \
motion, enlarging the picture slightly so its moving edges stay hidden.

1. Call it with the clip_id: the analysis runs in the background and this tool answers at once \
with a task_id (\"stabilize-1\"). Call get_stabilization_status with it every few seconds (a \
minute of 1080p takes about 25 s). Do not cut or trim this clip (split_clip, trim_clip, \
remove_silences) until it is finished, or the result is refused; once it is added, pieces cut \
from the clip keep it.
2. When finished, the stabilisation is in the project (one undo step). Check two or three frames \
with get_frame WITHOUT clip_id: the timeline's pictures are steadied, a clip's own pictures \
(get_frame with clip_id) are not.
3. To change how strongly the motion is smoothed, call it again with smoothing_in_seconds: this \
is instant, no new analysis. Larger values (1 to 3) steady more but enlarge the picture more and \
can make it float; smaller ones (0.2 to 0.3) follow the camera more closely.

A clip made longer after its analysis, or shown longer past its cut by a transition set or made \
longer beside it (more than a second), is not steadied on the new part: covers_whole_clip is then \
false; call it with analyse_again true. Remove a stabilisation with remove_effect.

Example: {\"clip_id\": 4} or {\"clip_id\": 4, \"smoothing_in_seconds\": 1.0}";

/// Parameters of `stabilize_clip`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StabilizeClipParameters {
    /// The video clip to steady, from get_timeline. Example: 4.
    clip_id: u64,
    /// How strongly the camera's motion is smoothed, in seconds (0.1 to 10). New stabilisations
    /// default to 0.5. On a clip already stabilised, changes it instantly, with no new analysis.
    smoothing_in_seconds: Option<f32>,
    /// true to measure the camera's motion again (after the clip, or a transition beside it, was
    /// made longer); the smoothing is kept unless smoothing_in_seconds is given.
    analyse_again: Option<bool>,
}

fn stabilize_clip(
    toolbox: &mut ToolCall<'_>,
    parameters: StabilizeClipParameters,
) -> Result<ToolOutput, ToolError> {
    let clip_id = ClipId::from_raw(parameters.clip_id);
    if let Some(smoothing_in_seconds) = parameters.smoothing_in_seconds {
        refuse_smoothing_out_of_range(smoothing_in_seconds)?;
    }
    let project = toolbox.require_project()?;
    let (_, clip) = project.require_clip(clip_id)?;
    let existing = stabilization_of(clip).map(|(effect_id, stabilization)| {
        (
            effect_id,
            stabilization.clone(),
            stabilization_covers_clip(project, clip_id, stabilization),
        )
    });
    match (existing, parameters.analyse_again.unwrap_or(false)) {
        (Some((effect_id, stabilization, covers_whole_clip)), false) => {
            match parameters.smoothing_in_seconds {
                Some(smoothing_in_seconds) => change_smoothing(
                    toolbox,
                    clip_id,
                    effect_id,
                    &stabilization,
                    smoothing_in_seconds,
                    covers_whole_clip,
                ),
                None => Err(ToolError::new(format!(
                    "clip {clip_id} is already stabilised by effect {effect_id} (smoothing {} s, \
                     enlarged by {} %): give smoothing_in_seconds to change how strongly it is \
                     smoothed (instant), or analyse_again true to measure the camera's motion \
                     again",
                    stabilization.smoothing_in_seconds,
                    zoom_in_percent(stabilization.zoom_factor)
                ))),
            }
        }
        // The smoothing is settled when the analysis ends: it may change meanwhile.
        _ => start_analysis(toolbox, clip_id, parameters.smoothing_in_seconds),
    }
}

/// Refuses a smoothing the project's rules would refuse.
fn refuse_smoothing_out_of_range(smoothing_in_seconds: f32) -> Result<(), ToolError> {
    let range =
        Stabilization::MINIMUM_SMOOTHING_IN_SECONDS..=Stabilization::MAXIMUM_SMOOTHING_IN_SECONDS;
    if range.contains(&smoothing_in_seconds) {
        return Ok(());
    }
    Err(ToolError::new(format!(
        "smoothing_in_seconds must be between {} and {} seconds (0.5 by default), not \
         {smoothing_in_seconds}",
        range.start(),
        range.end()
    )))
}

/// Re-tunes an existing stabilisation: the same path, another smoothing and the
/// enlargement it needs.
fn change_smoothing(
    toolbox: &mut ToolCall<'_>,
    clip_id: ClipId,
    effect_id: EffectId,
    stabilization: &Stabilization,
    smoothing_in_seconds: f32,
    covers_whole_clip: bool,
) -> Result<ToolOutput, ToolError> {
    let changed = stabilization_with_smoothing(stabilization, smoothing_in_seconds);
    let zoom = zoom_in_percent(changed.zoom_factor);
    toolbox.change_project(
        &format!("Change the stabilisation of clip {clip_id}"),
        |transaction| {
            transaction.execute(ReplaceEffect::new(
                clip_id,
                effect_id,
                EffectKind::Stabilization(changed),
            ))?;
            Ok(())
        },
    )?;
    let view = SmoothingChangeView {
        effect_id: effect_id.raw(),
        smoothing_in_seconds,
        zoom_in_percent: zoom,
        covers_whole_clip,
    };
    let coverage = if covers_whole_clip {
        String::new()
    } else {
        " Part of the clip was not analysed: call stabilize_clip with analyse_again true."
            .to_string()
    };
    Ok(ToolOutput::message_with_details(
        format!(
            "Stabilisation {effect_id} of clip {clip_id} now smooths over {smoothing_in_seconds} \
             s; the picture is enlarged by {zoom} %. Check a frame with get_frame without \
             clip_id.{coverage}"
        ),
        &view,
    ))
}

/// What changing the smoothing did.
#[derive(Debug, Serialize)]
struct SmoothingChangeView {
    effect_id: u64,
    smoothing_in_seconds: f32,
    zoom_in_percent: f64,
    covers_whole_clip: bool,
}

/// Starts measuring the camera's motion through the clip.
fn start_analysis(
    toolbox: &mut ToolCall<'_>,
    clip_id: ClipId,
    requested_smoothing_in_seconds: Option<f32>,
) -> Result<ToolOutput, ToolError> {
    let project = toolbox.require_project()?;
    let request = StabilizationRequest::for_clip(project, clip_id)
        .map_err(|error| ToolError::new(error.to_string()))?;
    ensure_project_media_readable(toolbox, project)?;
    let analysed_clip = analysed_clip_now(toolbox.require_project_session()?, clip_id)?;
    let frame_count = request.frame_count();
    let backend = toolbox.shared_backend();
    let task_id = toolbox.stabilization_tasks_mut().start(
        analysed_clip,
        requested_smoothing_in_seconds,
        request,
        backend,
    )?;
    let estimated_seconds =
        (frame_count as f64 / ESTIMATED_FRAMES_ANALYSED_PER_SECOND).ceil() as u64;
    Ok(ToolOutput::text(format!(
        "Stabilisation of clip {clip_id} started as task {task_id}: {frame_count} frames to \
         analyse, about {estimated_seconds} s. Call get_stabilization_status with \
         {{\"task_id\": \"{task_id}\"}} every few seconds until it is finished; the \
         stabilisation is added to the project then."
    )))
}

/// Clip `clip_id` of `session`'s project as it is when its analysis starts. It
/// accepts the clips [`StabilizationRequest::for_clip`] accepts (a video with a
/// frame rate, on a video track).
fn analysed_clip_now(
    session: &dyn EditableProject,
    clip_id: ClipId,
) -> Result<AnalysedClip, ToolError> {
    AnalysedClip::now(session, clip_id).map_err(|error| ToolError::new(error.to_string()))
}

/// The stabilisation of `clip` (the rules allow one), enabled or not.
fn stabilization_of(clip: &Clip) -> Option<(EffectId, &Stabilization)> {
    clip.effects.iter().find_map(|effect| match &effect.kind {
        EffectKind::Stabilization(stabilization) => Some((effect.id, stabilization)),
        _ => None,
    })
}

// ----- get_stabilization_status -----

const GET_STABILIZATION_STATUS_DESCRIPTION: &str = "\
Follows a stabilize_clip analysis (task_id), or describes the stabilisation of one clip \
(clip_id), or lists every stabilisation task and stabilised clip (no parameter). Once finished: \
how much the picture is enlarged, the largest correction, and the moments the camera's motion \
could not be followed (a cut, a blurred or uniform picture), in timeline seconds, where the \
smoothing starts again. A moment may lie just outside the clip, where the transition of the clip \
touching it shows it underneath. Check two or three frames with get_frame WITHOUT clip_id: if \
the picture floats or is enlarged too much, call stabilize_clip with a smaller \
smoothing_in_seconds; if shake is left, a larger one.

Example: {\"task_id\": \"stabilize-1\"}";

/// Parameters of `get_stabilization_status`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetStabilizationStatusParameters {
    /// The task given by stabilize_clip, for example "stabilize-1".
    task_id: Option<String>,
    /// A clip whose stabilisation to describe, for example 4.
    clip_id: Option<u64>,
}

fn get_stabilization_status(
    toolbox: &mut ToolCall<'_>,
    parameters: GetStabilizationStatusParameters,
) -> Result<ToolOutput, ToolError> {
    match (&parameters.task_id, parameters.clip_id) {
        (Some(_), Some(_)) => Err(ToolError::new(
            "give task_id or clip_id, not both (or neither for everything)",
        )),
        (Some(task_id), None) => {
            let status = toolbox.stabilization_tasks().status(task_id)?;
            let view = task_view(toolbox.require_project().ok(), &status);
            Ok(ToolOutput::message_with_details(task_message(&view), &view))
        }
        (None, Some(raw_clip_id)) => {
            let project = toolbox.require_project()?;
            let clip_id = ClipId::from_raw(raw_clip_id);
            let (_, clip) = project.require_clip(clip_id)?;
            match stabilization_view_of_clip(project, clip) {
                Some(view) => Ok(ToolOutput::message_with_details(
                    format!(
                        "Clip {clip_id} is stabilised by effect {} (smoothing {} s, enlarged by \
                         {} %).",
                        view.effect_id, view.smoothing_in_seconds, view.zoom_in_percent
                    ),
                    &view,
                )),
                None => Ok(ToolOutput::text(format!(
                    "Clip {clip_id} is not stabilised. Steady it with stabilize_clip."
                ))),
            }
        }
        (None, None) => {
            let project = toolbox.require_project().ok();
            let tasks: Vec<StabilizationTaskView> = toolbox
                .stabilization_tasks()
                .all_statuses()
                .iter()
                .map(|status| task_view(project, status))
                .collect();
            let stabilizations: Vec<StabilizationView> = project
                .map(|project| {
                    project
                        .timeline()
                        .tracks()
                        .iter()
                        .flat_map(|track| track.clips())
                        .filter_map(|clip| stabilization_view_of_clip(project, clip))
                        .collect()
                })
                .unwrap_or_default();
            let message = format!(
                "{} stabilisation task(s) since Kadr started; {} stabilised clip(s) in the \
                 project.",
                tasks.len(),
                stabilizations.len()
            );
            Ok(ToolOutput::message_with_details(
                message,
                &serde_json::json!({ "tasks": tasks, "stabilized_clips": stabilizations }),
            ))
        }
    }
}

/// One analysis, as shown to Claude.
#[derive(Debug, Serialize)]
struct StabilizationTaskView {
    task_id: String,
    clip_id: u64,
    /// "running", "finished", "failed" or "cancelled".
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    percent_done: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    estimated_seconds_left: Option<f64>,
    elapsed_seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    /// The stabilisation as it is in the project now.
    #[serde(skip_serializing_if = "Option::is_none")]
    stabilization: Option<StabilizationView>,
}

/// A clip's stabilisation.
#[derive(Debug, Serialize)]
struct StabilizationView {
    clip_id: u64,
    effect_id: u64,
    is_enabled: bool,
    smoothing_in_seconds: f32,
    zoom_in_percent: f64,
    /// The largest move of a frame, in pixels of the source video.
    largest_shift_in_pixels: f64,
    /// The largest turn of a frame, in degrees.
    largest_rotation_in_degrees: f64,
    /// Frames whose shake is larger than the enlargement hides: only partly steadied.
    frames_only_partly_steadied: usize,
    /// Whether every frame the clip shows was analysed, those its neighbours' transitions show
    /// past its cuts included (false after making it, or a transition beside it, longer).
    covers_whole_clip: bool,
    /// Where the camera's motion could not be followed, in timeline seconds; a
    /// moment may lie just outside the clip, under the transition of the clip
    /// touching it.
    moments_not_followed: Vec<MomentView>,
}

/// A stretch of the timeline.
#[derive(Debug, Serialize)]
struct MomentView {
    from_second: f64,
    to_second: f64,
}

fn task_view(project: Option<&Project>, status: &StabilizationTaskStatus) -> StabilizationTaskView {
    let mut view = StabilizationTaskView {
        task_id: status.task_id.clone(),
        clip_id: status.clip_id.raw(),
        state: "running",
        percent_done: None,
        estimated_seconds_left: None,
        elapsed_seconds: rounded_to_tenths(status.elapsed.as_secs_f64()),
        reason: None,
        stabilization: None,
    };
    match &status.state {
        StabilizationTaskState::Running { progress } => {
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
        StabilizationTaskState::Analysed { .. } => view.percent_done = Some(100.0),
        StabilizationTaskState::Applied { effect_id, .. } => {
            view.state = "finished";
            view.stabilization = project
                .and_then(|project| {
                    let (_, clip) = project.require_clip(status.clip_id).ok()?;
                    stabilization_view_of_clip(project, clip)
                })
                .filter(|stabilization| stabilization.effect_id == effect_id.raw());
            if view.stabilization.is_none() {
                view.reason = Some(format!(
                    "stabilisation {effect_id} is no longer on clip {}",
                    status.clip_id
                ));
            }
        }
        StabilizationTaskState::Failed { reason } => {
            view.state = "failed";
            view.reason = Some(reason.clone());
        }
        StabilizationTaskState::Cancelled => view.state = "cancelled",
    }
    view
}

fn task_message(view: &StabilizationTaskView) -> String {
    let task_id = &view.task_id;
    let clip_id = view.clip_id;
    match view.state {
        "running" => match (view.percent_done, view.estimated_seconds_left) {
            (Some(percent), Some(seconds_left)) => format!(
                "{task_id} is analysing clip {clip_id}: {percent} % done, about {seconds_left} s \
                 left. Call get_stabilization_status again in a few seconds."
            ),
            _ => format!(
                "{task_id} is starting on clip {clip_id}. Call get_stabilization_status again in \
                 a few seconds."
            ),
        },
        "finished" => match &view.stabilization {
            Some(stabilization) => {
                let mut message = format!(
                    "{task_id} finished in {} s: stabilisation {} steadies clip {clip_id}, the \
                     picture enlarged by {} %. Check two or three frames with get_frame WITHOUT \
                     clip_id. If the picture floats or is enlarged too much, call stabilize_clip \
                     with a smaller smoothing_in_seconds (instant); if shake is left, a larger \
                     one (now {} s).",
                    view.elapsed_seconds,
                    stabilization.effect_id,
                    stabilization.zoom_in_percent,
                    stabilization.smoothing_in_seconds
                );
                if !stabilization.moments_not_followed.is_empty() {
                    message.push_str(&format!(
                        " The camera's motion could not be followed at {} moment(s) (cuts, \
                         blurred or uniform pictures), listed below: the smoothing starts again \
                         there.",
                        stabilization.moments_not_followed.len()
                    ));
                }
                message
            }
            None => format!(
                "{task_id} finished, but its stabilisation is no longer in the project (undone \
                 or removed)."
            ),
        },
        "failed" => format!(
            "{task_id} failed: {}. Nothing was changed.",
            view.reason.as_deref().unwrap_or("unknown reason")
        ),
        _ => format!("{task_id} was cancelled. Nothing was changed."),
    }
}

/// The stabilisation of `clip` (of `project`), as shown to Claude.
fn stabilization_view_of_clip(project: &Project, clip: &Clip) -> Option<StabilizationView> {
    let effect = clip
        .effects
        .iter()
        .find(|effect| matches!(effect.kind, EffectKind::Stabilization(_)))?;
    let EffectKind::Stabilization(stabilization) = &effect.kind else {
        return None;
    };
    let summary = stabilization_summary(stabilization);
    Some(StabilizationView {
        clip_id: clip.id.raw(),
        effect_id: effect.id.raw(),
        is_enabled: effect.is_enabled,
        smoothing_in_seconds: stabilization.smoothing_in_seconds,
        zoom_in_percent: zoom_in_percent(summary.zoom_factor),
        largest_shift_in_pixels: rounded_to_tenths(f64::from(summary.largest_shift_in_pixels)),
        largest_rotation_in_degrees: (f64::from(summary.largest_rotation_in_degrees) * 100.0)
            .round()
            / 100.0,
        frames_only_partly_steadied: summary.partly_corrected_frame_count,
        covers_whole_clip: stabilization_covers_clip(project, clip.id, stabilization),
        moments_not_followed: moments_not_followed(project, clip, stabilization),
    })
}

/// The stretches the clip shows where the camera's motion could not be
/// followed, in timeline seconds, each from the start of its first frame to
/// the start of its last one: inside the clip, and in its handles, under the
/// transition of the clip touching it, where its steadied picture shows too.
/// The app lists the same moments (`unsure_ranges_on_timeline` in its
/// `project_view.rs`), as a blur's ranges to check are listed (`blur_tools.rs`).
fn moments_not_followed(
    project: &Project,
    clip: &Clip,
    stabilization: &Stabilization,
) -> Vec<MomentView> {
    stabilization
        .unmeasured_ranges()
        .iter()
        .filter_map(|range| {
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
            Some(MomentView {
                from_second: seconds_of(start),
                to_second: seconds_of(end),
            })
        })
        .collect()
}

fn rounded_to_tenths(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

// ----- cancel_stabilization -----

const CANCEL_STABILIZATION_DESCRIPTION: &str = "\
Stops a stabilize_clip analysis that is still running; nothing is added to the project. A \
finished stabilisation is removed with undo or remove_effect instead. Example: {\"task_id\": \
\"stabilize-1\"}";

/// Parameters of `cancel_stabilization`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CancelStabilizationParameters {
    /// The task given by stabilize_clip, for example "stabilize-1".
    task_id: String,
}

fn cancel_stabilization(
    toolbox: &mut ToolCall<'_>,
    parameters: CancelStabilizationParameters,
) -> Result<ToolOutput, ToolError> {
    let status = toolbox.stabilization_tasks().cancel(&parameters.task_id)?;
    let message = match status.state {
        StabilizationTaskState::Applied { effect_id, .. } => format!(
            "{} had already finished: stabilisation {effect_id} is in the project. Remove it with \
             undo or remove_effect if it is not wanted.",
            status.task_id
        ),
        StabilizationTaskState::Failed { reason } => {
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

/// Stops the analyses whose result was not added yet, and names each, as
/// `stabilize-1 (a stabilisation of clip 3 of "trip.kadr")`
/// ([`crate::KadrToolbox::stop_unfinished_analyses`]).
pub(crate) fn stop_unfinished_stabilizations(tasks: &StabilizationTasks) -> Vec<String> {
    tasks
        .stop_unfinished()
        .into_iter()
        .map(|stopped| {
            format!(
                "{} (a stabilisation of clip {} of \"{}\")",
                stopped.task_id,
                stopped.clip_id,
                stopped.project_file.display()
            )
        })
        .collect()
}

/// Adds every finished analysis to the open project, each as one undo step, and
/// returns a sentence about each for Claude.
pub(crate) fn add_analysed_stabilizations_to_project(toolbox: &mut ToolCall<'_>) -> Vec<String> {
    let analysed = toolbox.stabilization_tasks().analysed_stabilizations();
    analysed
        .into_iter()
        .map(|analysed| {
            let (outcome, notice) = match add_analysed_stabilization(toolbox, &analysed) {
                Ok((effect_id, stabilization)) => (
                    StabilizationTaskState::Applied {
                        effect_id,
                        summary: stabilization_summary(&stabilization),
                        duration: analysed.duration,
                    },
                    format!(
                        "{} finished: stabilisation {effect_id} steadies clip {} (see \
                         get_stabilization_status).",
                        analysed.task_id, analysed.clip.clip_id
                    ),
                ),
                Err(error) => {
                    let reason = format!(
                        "the analysis finished but its result could not be added to the project: \
                         {error}"
                    );
                    let notice = format!("{} failed: {reason}.", analysed.task_id);
                    (StabilizationTaskState::Failed { reason }, notice)
                }
            };
            toolbox
                .stabilization_tasks()
                .record_outcome(analysed.task_number, outcome);
            notice
        })
        .collect()
}

/// Adds one finished analysis: a new stabilisation, or the clip's existing one
/// replaced.
fn add_analysed_stabilization(
    toolbox: &mut ToolCall<'_>,
    analysed: &AnalysedStabilization,
) -> Result<(EffectId, Stabilization), ToolError> {
    let session = toolbox.require_project_session()?;
    // A renamed project, or one saved under another name, is the same project;
    // one opened again may have changed meanwhile (its pictures turned upright).
    if session.opening_identity() != analysed.clip.project_opening {
        return Err(ToolError::new(format!(
            "the project \"{}\" was closed or opened again before the analysis ended. Call \
             stabilize_clip again on the project open now",
            analysed.clip.project_file.display()
        )));
    }
    ensure_clip_shows_what_was_analysed(session.project(), &analysed.clip)?;
    let clip_id = analysed.clip.clip_id;
    let (_, clip) = toolbox.require_project()?.require_clip(clip_id)?;
    let existing = stabilization_of(clip)
        .map(|(effect_id, current)| (effect_id, current.smoothing_in_seconds));
    let existing_effect_id = existing.map(|(effect_id, _)| effect_id);
    // The smoothing asked for, or the one the clip has now: the user or Claude
    // may have changed it while the analysis ran.
    let smoothing_in_seconds = analysed
        .requested_smoothing_in_seconds
        .or(existing.map(|(_, smoothing_in_seconds)| smoothing_in_seconds))
        .unwrap_or(Stabilization::DEFAULT_SMOOTHING_IN_SECONDS);
    let stabilization = analysed.report.stabilization_with(smoothing_in_seconds);
    match existing_effect_id {
        Some(effect_id) => {
            let kind = EffectKind::Stabilization(stabilization.clone());
            toolbox.change_project(
                &format!("Analyse the stabilisation of clip {clip_id} again"),
                |transaction| {
                    transaction.execute(ReplaceEffect::new(clip_id, effect_id, kind))?;
                    Ok(())
                },
            )?;
            Ok((effect_id, stabilization))
        }
        None => {
            let kind = EffectKind::Stabilization(stabilization.clone());
            let effect_id =
                toolbox.change_project(&format!("Stabilise clip {clip_id}"), |transaction| {
                    let created = transaction.execute(AddEffect::new(clip_id, kind))?;
                    Ok(created
                        .first_effect_id()
                        .ok_or_else(|| missing_created_object("effect"))?)
                })?;
            Ok((effect_id, stabilization))
        }
    }
}

/// Refuses to add an analysis to a clip that no longer shows the part of its
/// video that was analysed, with each change's own reason: cut or trimmed
/// meanwhile (the stabilisation would land on its first piece only, and the
/// others, cut before it existed, would stay shaky; a trim cannot be told from
/// a cut, so it is refused too), or its video described again (the path was
/// measured in other pixels). A clip that is no longer a video on a video
/// track is refused in the words `stabilize_clip` uses, as by the app.
///
/// Changed transitions beside the clip are accepted, even one showing more of
/// it than was analysed, which a blur refuses: the camera's path is stored by
/// source time and stays right wherever it was measured, and the clip itself
/// shows the same part of its file, so the result is the one a transition
/// changed just after the analysis would give. Frames shown past what was
/// analysed are then not steadied: `covers_whole_clip` turns false, asking for
/// `analyse_again` (decision record 0053). The app's own stabilisation does the
/// same.
fn ensure_clip_shows_what_was_analysed(
    project: &Project,
    analysed: &AnalysedClip,
) -> Result<(), ToolError> {
    let clip_id = analysed.clip_id;
    let footage = footage_of(project, clip_id)?;
    let before = &analysed.footage;
    // Analysed again, or stabilised meanwhile: the clip (and the pieces cut from
    // it, which copy its effects) keep a stabilisation measured before, which
    // `stabilize_clip` changes only with `analyse_again`.
    let how_to_stabilize = match project.require_clip(clip_id) {
        Ok((_, clip)) if stabilization_of(clip).is_some() => {
            "stabilize_clip with analyse_again true"
        }
        _ => "stabilize_clip again",
    };
    match footage.change_since(before) {
        None | Some(FootageChange::TransitionsChanged) => Ok(()),
        Some(FootageChange::CutOrTrimmed) => Err(ToolError::new(format!(
            "clip {clip_id} was cut or trimmed while it was analysed (it shows {} s to {} s of \
             its video now, {} s to {} s when the analysis started), so the stabilisation was \
             not added: on this clip alone, the pieces cut from it would stay shaky, and a trim \
             is refused too, as it cannot be told from a cut. Call get_timeline, then \
             {how_to_stabilize} on clip {clip_id} and on every piece cut from it. Cutting a \
             clip once its stabilisation is added is fine: the pieces keep it",
            seconds_of(footage.clip_source_start),
            seconds_of(footage.clip_source_end),
            seconds_of(before.clip_source_start),
            seconds_of(before.clip_source_end)
        ))),
        Some(FootageChange::VideoDescribedAgain) => Err(ToolError::new(format!(
            "the video of clip {clip_id} was described again while it was analysed (another \
             file, picture size or frame rate), so the camera's motion was measured in other \
             pixels and the stabilisation was not added. Call {how_to_stabilize} on clip \
             {clip_id}"
        ))),
    }
}

/// What clip `clip_id` of `project` shows of its video, refused in the words
/// of [`StabilizationRequest::for_clip`] (a video with a frame rate, on a video
/// track), as `stabilize_clip` refuses it.
fn footage_of(project: &Project, clip_id: ClipId) -> Result<ClipFootage, ToolError> {
    ClipFootage::of_clip(project, clip_id).map_err(|error| match error {
        RegionTrackingError::Edit(edit_error) => ToolError::from(edit_error),
        _ => ToolError::new(StabilizationError::NotAVideoClip { clip_id }.to_string()),
    })
}

#[cfg(test)]
mod tests {
    //! What becomes of an analysis's result when the project changed while it
    //! ran. The analyses are recorded as finished
    //! (`StabilizationTasks::add_analysed_task`) rather than run on a real
    //! video.

    use std::path::PathBuf;
    use std::sync::Arc;

    use kadr_core::commands::{AddClip, AddTrack, ImportMedia, TrackPosition};
    use kadr_core::effect::CameraPathSample;
    use kadr_core::history::EditSession;
    use kadr_core::media_asset::{AudioFormat, MediaAssetDescription, MediaKind, PictureSize};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{FrameRate, Timestamp};
    use kadr_core::timeline::TrackKind;
    use kadr_engine::project_files::save_project_file;
    use kadr_engine::{CameraPathReport, FfmpegBackend};
    use serde_json::{Value, json};

    use super::*;
    use crate::{AllowedFolders, FileProjectHost, KadrToolbox, ProjectHost};

    const FRAME_RATE: FrameRate = FrameRate::FPS_30;

    /// Claude's toolbox in file mode, with a project open whose two clips show
    /// 2 to 6 s and 10 to 14 s of a 20 s video with sound, end to end.
    struct Fixture {
        folder: tempfile::TempDir,
        toolbox: KadrToolbox,
        host: FileProjectHost,
        /// The first clip: the one analysed.
        clip_id: ClipId,
    }

    /// An analysis as `stabilize_clip` starts it.
    struct StartedAnalysis {
        clip: AnalysedClip,
        request: StabilizationRequest,
    }

    impl Fixture {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let mut session =
                EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
            let video_id = session
                .execute(ImportMedia::new(MediaAssetDescription {
                    file_path: folder.path().join("shaky.mp4"),
                    display_name: "shaky.mp4".to_string(),
                    kind: MediaKind::Video,
                    duration: Some(TimeSpan::from_whole_seconds(20)),
                    picture_size: Some(PictureSize {
                        width_in_pixels: 1920,
                        height_in_pixels: 1080,
                    }),
                    frame_rate: Some(FRAME_RATE),
                    audio_format: Some(AudioFormat {
                        sample_rate_in_hertz: 48_000,
                        channel_count: 2,
                    }),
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
            let [clip_id, _] = [(2, 6, 0), (10, 14, 4)].map(|(source_start, source_end, start)| {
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
            let project_file = folder.path().join("trip.kadr");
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

        /// `file_name` in the test's folder, written as the tools resolve it
        /// (the tools name projects by their canonical path).
        fn path_in_folder(&self, file_name: &str) -> PathBuf {
            dunce::canonicalize(self.folder.path())
                .unwrap()
                .join(file_name)
        }

        /// Runs a tool that must succeed.
        fn call(&mut self, tool_name: &str, arguments: Value) {
            let output = self
                .toolbox
                .call_tool_on(&mut self.host, tool_name, arguments);
            assert!(
                !output.is_error,
                "{tool_name} failed: {}",
                output.all_text()
            );
        }

        fn project(&self) -> &Project {
            self.host.open_project().unwrap().project()
        }

        /// The analysis of the first clip, starting now.
        fn start_analysis(&self) -> StartedAnalysis {
            let session = self.host.open_project().unwrap();
            StartedAnalysis {
                clip: analysed_clip_now(session, self.clip_id).unwrap(),
                request: StabilizationRequest::for_clip(session.project(), self.clip_id).unwrap(),
            }
        }

        /// Records `analysis` as finished, without letting the toolbox add it
        /// yet; returns its task identifier.
        fn end_analysis(&mut self, analysis: StartedAnalysis) -> String {
            let report = shaky_report(&analysis.request);
            self.toolbox
                .stabilization_tasks_mut()
                .add_analysed_task(analysis.clip, None, report)
        }

        /// Ends `analysis` and lets the toolbox add it; returns the task's
        /// state then.
        fn finish_analysis(&mut self, analysis: StartedAnalysis) -> StabilizationTaskState {
            let task_id = self.end_analysis(analysis);
            self.toolbox
                .apply_finished_background_work_on(&mut self.host);
            self.toolbox
                .stabilization_tasks_mut()
                .status(&task_id)
                .unwrap()
                .state
        }

        /// How many clips of the project are stabilised.
        fn stabilized_clip_count(&self) -> usize {
            self.project()
                .timeline()
                .tracks()
                .iter()
                .flat_map(|track| track.clips())
                .filter(|clip| stabilization_of(clip).is_some())
                .count()
        }
    }

    /// A shaking camera, measured on every frame `request` analyses.
    fn shaky_report(request: &StabilizationRequest) -> CameraPathReport {
        let first_frame = FRAME_RATE.frame_index_at(request.source_start);
        let end_frame = FRAME_RATE.frame_index_at(request.source_end);
        let camera_path: Vec<CameraPathSample> = (first_frame..end_frame)
            .map(|frame_index| {
                let frame = frame_index as f32;
                CameraPathSample {
                    source_time: FRAME_RATE.timestamp_of_frame(frame_index),
                    shift_x_in_pixels: 12.0 * (0.9 * frame).sin(),
                    shift_y_in_pixels: 8.0 * (1.3 * frame).sin(),
                    rotation_in_degrees: 0.0,
                    scale_factor: 1.0,
                    motion_was_measured: frame_index != first_frame,
                }
            })
            .collect();
        CameraPathReport {
            camera_path: camera_path.into(),
            analysed_picture_size: request.picture_size,
            unmeasured_frame_count: 0,
            shrink_factor: 3,
        }
    }

    fn failure_reason(state: &StabilizationTaskState) -> &str {
        match state {
            StabilizationTaskState::Failed { reason } => reason,
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[test]
    fn a_stabilisation_analysed_unchanged_is_added_to_its_clip() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        let state = fixture.finish_analysis(analysis);
        assert!(
            matches!(state, StabilizationTaskState::Applied { .. }),
            "{state:?}"
        );
        assert_eq!(fixture.stabilized_clip_count(), 1);
    }

    #[test]
    fn an_analysis_stopped_when_calls_go_to_the_app_is_named_and_never_added() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        let task_id = fixture.end_analysis(analysis);
        assert!(fixture.toolbox.has_finished_background_work());

        let stopped = fixture.toolbox.stop_unfinished_analyses();
        assert_eq!(
            stopped,
            [format!(
                "{task_id} (a stabilisation of clip {} of \"{}\")",
                fixture.clip_id,
                fixture.path_in_folder("trip.kadr").display()
            )]
        );
        fixture
            .toolbox
            .apply_finished_background_work_on(&mut fixture.host);
        assert_eq!(fixture.stabilized_clip_count(), 0);
    }

    #[test]
    fn a_project_saved_under_another_name_meanwhile_still_gets_its_stabilisation() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        let renamed = fixture.path_in_folder("renamed.kadr");
        fixture.call(
            "save_project",
            json!({ "file_path": renamed.display().to_string() }),
        );

        let state = fixture.finish_analysis(analysis);
        assert!(
            matches!(state, StabilizationTaskState::Applied { .. }),
            "{state:?}"
        );
        assert_eq!(fixture.stabilized_clip_count(), 1);
        assert_eq!(
            fixture.host.open_project().unwrap().file_path(),
            renamed.as_path()
        );
    }

    #[test]
    fn a_project_opened_again_meanwhile_gets_no_stabilisation() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        // Opening the file again may correct the project (pictures turned upright).
        let project_file = fixture.path_in_folder("trip.kadr");
        fixture.call(
            "open_project",
            json!({ "file_path": project_file.display().to_string() }),
        );

        let state = fixture.finish_analysis(analysis);
        let reason = failure_reason(&state);
        assert!(reason.contains("opened again"), "{reason}");
        assert!(reason.contains("stabilize_clip again"), "{reason}");
        assert_eq!(fixture.stabilized_clip_count(), 0);
    }

    #[test]
    fn the_same_clip_id_in_a_project_opened_again_is_not_refused_as_being_stabilised() {
        let mut fixture = Fixture::new();
        let backend: Arc<dyn kadr_engine::MediaBackend> = Arc::new(FfmpegBackend::new().unwrap());
        // stabilize-1 still analyses the first clip of this opening.
        let running = fixture.start_analysis().clip;
        let running_task = fixture
            .toolbox
            .stabilization_tasks_mut()
            .add_running_task(running);

        // The same clip of the same opening is refused meanwhile.
        let again = fixture.start_analysis();
        let error = fixture
            .toolbox
            .stabilization_tasks_mut()
            .start(again.clip, None, again.request, Arc::clone(&backend))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(&format!("{running_task} is still stabilising")),
            "{error}"
        );

        // The file opened again: its clip of the same id belongs to another
        // opening, where stabilize-1 can never be added.
        let project_file = fixture.path_in_folder("trip.kadr");
        fixture.call(
            "open_project",
            json!({ "file_path": project_file.display().to_string() }),
        );
        let reopened = fixture.start_analysis();
        assert_eq!(reopened.clip.clip_id, fixture.clip_id);
        let task_id = fixture
            .toolbox
            .stabilization_tasks_mut()
            .start(reopened.clip, None, reopened.request, backend)
            .unwrap();
        assert_ne!(task_id, running_task);
    }

    #[test]
    fn a_clip_cut_meanwhile_gets_no_stabilisation_rather_than_one_on_its_first_piece() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        // The second piece gets a copy of the clip's effects: no stabilisation yet.
        let clip_id = fixture.clip_id.raw();
        fixture.call(
            "split_clip",
            json!({ "clip_id": clip_id, "time_in_seconds": 2.0 }),
        );

        let state = fixture.finish_analysis(analysis);
        let reason = failure_reason(&state);
        assert!(reason.contains("was cut or trimmed"), "{reason}");
        assert!(reason.contains("a trim is refused too"), "{reason}");
        assert!(
            reason.contains(&format!(
                "stabilize_clip again on clip {clip_id} and on every piece cut from it"
            )),
            "{reason}"
        );
        assert_eq!(fixture.stabilized_clip_count(), 0);
    }

    #[test]
    fn a_stabilised_clip_cut_while_analysed_again_is_to_be_analysed_again_with_its_pieces() {
        let mut fixture = Fixture::new();
        let first = fixture.start_analysis();
        let state = fixture.finish_analysis(first);
        assert!(
            matches!(state, StabilizationTaskState::Applied { .. }),
            "{state:?}"
        );
        // Analysed again (analyse_again), and cut meanwhile: both pieces keep
        // the first stabilisation, which only analyse_again replaces.
        let again = fixture.start_analysis();
        let clip_id = fixture.clip_id.raw();
        fixture.call(
            "split_clip",
            json!({ "clip_id": clip_id, "time_in_seconds": 2.0 }),
        );

        let state = fixture.finish_analysis(again);
        let reason = failure_reason(&state);
        assert!(
            reason.contains(&format!(
                "stabilize_clip with analyse_again true on clip {clip_id} and on every piece cut \
                 from it"
            )),
            "{reason}"
        );
        assert_eq!(fixture.stabilized_clip_count(), 2);
    }

    #[test]
    fn a_video_described_again_meanwhile_gets_no_stabilisation() {
        let mut fixture = Fixture::new();
        // Analysed while the video was described lying (a phone video before
        // its rotation was applied): the measured shifts are in other pixels.
        let mut analysis = fixture.start_analysis();
        analysis.clip.footage.picture_size = PictureSize {
            width_in_pixels: 1080,
            height_in_pixels: 1920,
        };

        let state = fixture.finish_analysis(analysis);
        let reason = failure_reason(&state);
        assert!(reason.contains("described again"), "{reason}");
        assert!(reason.contains("measured in other pixels"), "{reason}");
        // Nothing was cut: no piece to stabilise.
        assert!(!reason.contains("piece"), "{reason}");
        assert_eq!(fixture.stabilized_clip_count(), 0);
    }

    #[test]
    fn a_clip_moved_to_an_audio_track_meanwhile_is_refused_in_the_stabilisations_words() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        // A video with sound may go on an audio track, where only its sound plays.
        fixture.call("add_track", json!({ "kind": "audio" }));
        let audio_track = fixture
            .project()
            .timeline()
            .tracks()
            .iter()
            .find(|track| track.kind == TrackKind::Audio)
            .unwrap()
            .id;
        let clip_id = fixture.clip_id.raw();
        fixture.call(
            "move_clip",
            json!({
                "clip_id": clip_id,
                "start_time_in_seconds": 0.0,
                "track_id": audio_track.raw()
            }),
        );

        let state = fixture.finish_analysis(analysis);
        let reason = failure_reason(&state);
        assert!(
            reason.contains("only video clips on a video track can be stabilised"),
            "{reason}"
        );
        assert_eq!(fixture.stabilized_clip_count(), 0);
    }

    #[test]
    fn a_clip_given_another_transition_meanwhile_is_still_stabilised() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        // A fade into the next clip: the first one shows past its cut under it.
        let clip_id = fixture.clip_id.raw();
        fixture.call(
            "add_transition",
            json!({ "clip_id": clip_id, "edge": "end", "duration_in_seconds": 1.0 }),
        );
        let footage = ClipFootage::of_clip(fixture.project(), fixture.clip_id).unwrap();
        assert_eq!(
            footage.change_since(&analysis.clip.footage),
            Some(FootageChange::TransitionsChanged)
        );

        let state = fixture.finish_analysis(analysis);
        assert!(
            matches!(state, StabilizationTaskState::Applied { .. }),
            "{state:?}"
        );
        assert_eq!(fixture.stabilized_clip_count(), 1);
    }

    #[test]
    fn a_transition_showing_the_clip_past_its_analysis_leaves_it_not_covered() {
        let mut fixture = Fixture::new();
        let analysis = fixture.start_analysis();
        let state = fixture.finish_analysis(analysis);
        assert!(
            matches!(state, StabilizationTaskState::Applied { .. }),
            "{state:?}"
        );
        let covers_whole_clip = |fixture: &Fixture| {
            let (_, clip) = fixture.project().require_clip(fixture.clip_id).unwrap();
            stabilization_view_of_clip(fixture.project(), clip)
                .unwrap()
                .covers_whole_clip
        };
        // Analysed from 1 s to 7 s of the file, for a clip showing 2 to 6 s.
        assert!(covers_whole_clip(&fixture));

        // A 2 s fade into the next clip shows this one, steadied, past its cut
        // up to 8 s of the file: past what was analysed.
        let clip_id = fixture.clip_id.raw();
        fixture.call(
            "add_transition",
            json!({ "clip_id": clip_id, "edge": "end", "duration_in_seconds": 2.0 }),
        );
        assert!(!covers_whole_clip(&fixture));
    }

    #[test]
    fn moments_not_followed_include_what_a_transition_shows_past_the_cut() {
        use kadr_core::commands::{ClipEdge, SetClipTransition};
        use kadr_core::transition::{Transition, TransitionStyle};

        // Two pieces of a video, the second fading in over 1 s: the first one
        // shows under it, past its cut, from 4 s to 5 s.
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let picture_size = PictureSize {
            width_in_pixels: 1920,
            height_in_pixels: 1080,
        };
        let video_id = session
            .execute(ImportMedia::new(MediaAssetDescription {
                file_path: PathBuf::from("C:/videos/walk.mp4"),
                display_name: "walk.mp4".to_string(),
                kind: MediaKind::Video,
                duration: Some(TimeSpan::from_whole_seconds(10)),
                picture_size: Some(picture_size),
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

        // The first clip's analysis (0 to 6 s): the camera's motion was lost
        // at 1 s, from 3.5 to 4.5 s (across the cut), from 4.6 to 4.8 s (under
        // the transition) and from 5.5 to 5.8 s (past what it shows).
        let lost_frames = [30..=30, 105..=135, 138..=144, 165..=174];
        let camera_path: Vec<CameraPathSample> = (0..180)
            .map(|frame_index| CameraPathSample {
                source_time: FRAME_RATE.timestamp_of_frame(frame_index),
                shift_x_in_pixels: 0.0,
                shift_y_in_pixels: 0.0,
                rotation_in_degrees: 0.0,
                scale_factor: 1.0,
                motion_was_measured: frame_index != 0
                    && !lost_frames.iter().any(|lost| lost.contains(&frame_index)),
            })
            .collect();
        let stabilization = CameraPathReport {
            camera_path: camera_path.into(),
            analysed_picture_size: picture_size,
            unmeasured_frame_count: 0,
            shrink_factor: 3,
        }
        .stabilization_with(Stabilization::DEFAULT_SMOOTHING_IN_SECONDS);

        let moments: Vec<(f64, f64)> = moments_not_followed(project, clip, &stabilization)
            .iter()
            .map(|moment| (moment.from_second, moment.to_second))
            .collect();
        assert_eq!(moments, [(1.0, 1.0), (3.5, 4.5), (4.6, 4.8)]);
    }
}
