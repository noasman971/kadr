//! Stabilisation tools: steady a shaky camera on a clip, follow the analysis,
//! and tune how strongly the camera's motion is smoothed.
//!
//! `stabilize_clip` starts a background analysis (`kadr_engine::stabilization`)
//! and answers with a task identifier. When the analysis ends, the toolbox adds
//! the stabilisation to the project as one undo step (see
//! `stabilization_tasks.rs`). Changing the smoothing of a clip already
//! stabilised needs no new analysis: it is instant.

use kadr_core::clip::{Clip, ClipContent};
use kadr_core::commands::{AddEffect, CreatedObjectsExt, ReplaceEffect};
use kadr_core::effect::{EffectKind, Stabilization};
use kadr_core::ids::{ClipId, EffectId};
use kadr_core::project::Project;
use kadr_core::time::TimeSpan;
use kadr_engine::{StabilizationRequest, stabilization_summary, stabilization_with_smoothing};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::catalog::{ToolEffect, ToolEntry, declare_tool};
use crate::output::{ToolError, ToolOutput};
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
minute of 1080p takes about 25 s).
2. When finished, the stabilisation is in the project (one undo step). Check two or three frames \
with get_frame WITHOUT clip_id: the timeline's pictures are steadied, a clip's own pictures \
(get_frame with clip_id) are not.
3. To change how strongly the motion is smoothed, call it again with smoothing_in_seconds: this \
is instant, no new analysis. Larger values (1 to 3) steady more but enlarge the picture more and \
can make it float; smaller ones (0.2 to 0.3) follow the camera more closely.

A clip made longer after its analysis is not steadied on the new part: call it with \
analyse_again true. Remove a stabilisation with remove_effect.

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
    /// true to measure the camera's motion again (after the clip was made longer); the smoothing
    /// is kept unless smoothing_in_seconds is given.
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
            covers_clip(clip, stabilization),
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
    let project_file = toolbox.require_project_session()?.file_path().to_path_buf();
    let frame_count = request.frame_count();
    let backend = toolbox.shared_backend();
    let task_id = toolbox.stabilization_tasks_mut().start(
        clip_id,
        project_file,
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

/// The stabilisation of `clip` (the rules allow one), enabled or not.
fn stabilization_of(clip: &Clip) -> Option<(EffectId, &Stabilization)> {
    clip.effects.iter().find_map(|effect| match &effect.kind {
        EffectKind::Stabilization(stabilization) => Some((effect.id, stabilization)),
        _ => None,
    })
}

/// Whether the analysis covers every frame the clip shows.
fn covers_clip(clip: &Clip, stabilization: &Stabilization) -> bool {
    match &clip.content {
        ClipContent::Media(segment) => {
            stabilization.covers(segment.source_start, segment.source_end)
        }
        ClipContent::Text(_) | ClipContent::Subtitle(_) => false,
    }
}

// ----- get_stabilization_status -----

const GET_STABILIZATION_STATUS_DESCRIPTION: &str = "\
Follows a stabilize_clip analysis (task_id), or describes the stabilisation of one clip \
(clip_id), or lists every stabilisation task and stabilised clip (no parameter). Once finished: \
how much the picture is enlarged, the largest correction, and the moments the camera's motion \
could not be followed (a cut, a blurred or uniform picture), in timeline seconds, where the \
smoothing starts again. Check two or three frames with get_frame WITHOUT clip_id: if the picture \
floats or is enlarged too much, call stabilize_clip with a smaller smoothing_in_seconds; if shake \
is left, a larger one.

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
            match stabilization_view_of_clip(clip) {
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
                        .filter_map(stabilization_view_of_clip)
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
    /// Whether every frame the clip shows was analysed (false after making it longer).
    covers_whole_clip: bool,
    /// Where the camera's motion could not be followed, in timeline seconds.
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
                .and_then(|project| project.require_clip(status.clip_id).ok())
                .and_then(|(_, clip)| stabilization_view_of_clip(clip))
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

/// The stabilisation of `clip`, as shown to Claude.
fn stabilization_view_of_clip(clip: &Clip) -> Option<StabilizationView> {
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
        covers_whole_clip: covers_clip(clip, stabilization),
        moments_not_followed: moments_not_followed(clip, stabilization),
    })
}

/// The stretches the clip shows where the camera's motion could not be
/// followed, in timeline seconds.
fn moments_not_followed(clip: &Clip, stabilization: &Stabilization) -> Vec<MomentView> {
    let ClipContent::Media(segment) = &clip.content else {
        return Vec::new();
    };
    stabilization
        .unmeasured_ranges()
        .iter()
        .filter(|range| {
            range.last_source_time >= segment.source_start
                && range.first_source_time < segment.source_end
        })
        .filter_map(|range| {
            let first = range.first_source_time.max(segment.source_start);
            let last = range.last_source_time.min(
                segment
                    .source_end
                    .checked_sub(TimeSpan::from_ticks(1))
                    .unwrap_or(segment.source_start),
            );
            Some(MomentView {
                from_second: seconds_of(clip.timeline_time_showing(first)?),
                to_second: seconds_of(clip.timeline_time_showing(last)?),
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
                        analysed.task_id, analysed.clip_id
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
    if session.file_path() != analysed.project_file {
        return Err(ToolError::new(format!(
            "the project \"{}\" was closed before the analysis ended",
            analysed.project_file.display()
        )));
    }
    let clip_id = analysed.clip_id;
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
