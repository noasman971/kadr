//! Commands of the blur tool: what to draw on the preview, and following a box
//! drawn there through the clip, for a new blur or to correct one.

use std::sync::Arc;

use kadr_core::effect::TrackedBlur;
use kadr_core::ids::{ClipId, EffectId};
use kadr_core::time::Timestamp;
use kadr_engine::{ClipFootage, FootageChange, RegionTrackingReport, RegionTrackingRequest};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

use crate::app_state::AppState;
use crate::blur_overlay::{ClipOverlay, SourceRegion, clip_overlay_at};
use crate::blur_results::{TrackingPurpose, add_analysis_to_project};
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::editing::BlurShapeChoice;
use crate::open_project::OpenProject;
use crate::tracking_job::{TrackingEvent, TrackingStarted};

/// Where clip `clip_id`'s picture is on the canvas at `time_ticks`, and its
/// blurs' boxes then; `None` when the clip shows no picture at that time.
#[tauri::command]
pub async fn get_clip_overlay(
    state: State<'_, AppState>,
    clip_id: ClipId,
    time_ticks: u64,
) -> CommandResult<Option<ClipOverlay>> {
    let project = state.with_open_project(|open_project| Ok(open_project.snapshot()))?;
    clip_overlay_at(&project, clip_id, Timestamp::from_ticks(time_ticks))
}

/// Starts following `region` (drawn on clip `clip_id` at `time_ticks`, in the
/// source video's pixels) through the clip. Without `effect_id`, a new tracked
/// blur of `shape` is added when it ends; with it, that blur is corrected from
/// the redrawn box (only up to its neighbouring anchors). Either is one undo
/// step; progress and the result come through `on_event`. Like an edit, it
/// starts only on the project of `opening_identity`, the view the box was
/// drawn on: Claude may have opened another project while the request waited.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // The arguments are the front end's, by name.
pub async fn start_region_tracking(
    app: AppHandle,
    state: State<'_, AppState>,
    clip_id: ClipId,
    time_ticks: u64,
    region: SourceRegion,
    shape: BlurShapeChoice,
    effect_id: Option<EffectId>,
    opening_identity: Option<u64>,
    on_event: Channel<TrackingEvent>,
) -> CommandResult<TrackingStarted> {
    let (project, project_identity) = state.with_open_project(|open_project| {
        open_project.snapshot_of_shown_opening(opening_identity)
    })?;
    let time = Timestamp::from_ticks(time_ticks);
    let (request, purpose) = match effect_id {
        None => (
            RegionTrackingRequest::for_clip(&project, clip_id, time, region.into())?,
            TrackingPurpose::NewBlur {
                style: TrackedBlur {
                    shape: shape.into(),
                    ..TrackedBlur::with_default_style()
                },
            },
        ),
        Some(effect_id) => (
            RegionTrackingRequest::for_correction(
                &project,
                clip_id,
                effect_id,
                time,
                region.into(),
            )?,
            TrackingPurpose::Correction { effect_id },
        ),
    };
    request.check_selection()?;
    let analysed = AnalysedClip {
        project_identity,
        clip_id,
        footage: ClipFootage::of_clip(&project, clip_id)?,
    };
    let backend = Arc::clone(&state.backend);
    let analysed_request = request.clone();
    state.tracking.start(
        backend,
        request,
        move |event| {
            // The window may have closed meanwhile: nobody is listening then.
            let _ = on_event.send(event);
        },
        move |report| {
            add_result(
                &app.state::<AppState>(),
                &analysed,
                &purpose,
                &analysed_request,
                &report,
            )
            .unwrap_or_else(TrackingEvent::failed)
        },
    )?;
    Ok(TrackingStarted { clip_id })
}

/// Stops the running analysis, if any; nothing is added.
#[tauri::command]
pub async fn cancel_region_tracking(state: State<'_, AppState>) -> CommandResult<()> {
    state.tracking.cancel();
    Ok(())
}

/// The clip an analysis started on, as it was then.
struct AnalysedClip {
    /// The opening of its project ([`OpenProject::identity`]).
    project_identity: u64,
    clip_id: ClipId,
    /// What the clip showed of its video.
    footage: ClipFootage,
}

/// Adds the analysis to the project, if it is still the one it started on.
fn add_result(
    state: &AppState,
    analysed: &AnalysedClip,
    purpose: &TrackingPurpose,
    request: &RegionTrackingRequest,
    report: &RegionTrackingReport,
) -> CommandResult<TrackingEvent> {
    state
        .with_open_project(|open_project| {
            add_result_to(open_project, analysed, purpose, request, report)
        })
        .map_err(|error| match error.code {
            ErrorCode::NoProjectOpen => project_closed(),
            _ => error,
        })
}

/// Adds the analysis to `open_project`, if it is the project the analysis
/// started on and the clip still shows what was analysed: a clip cut in two
/// meanwhile (in the app or by Claude) would get the blur on its first piece
/// only, and the face would show in the others, cut before the blur existed.
fn add_result_to(
    open_project: &mut OpenProject,
    analysed: &AnalysedClip,
    purpose: &TrackingPurpose,
    request: &RegionTrackingRequest,
    report: &RegionTrackingReport,
) -> CommandResult<TrackingEvent> {
    if open_project.identity() != analysed.project_identity {
        return Err(project_closed());
    }
    let clip_id = analysed.clip_id;
    let footage = ClipFootage::of_clip(open_project.project(), clip_id)?;
    if let Some(change) = footage.change_since(&analysed.footage) {
        return Err(clip_changed(clip_id, change));
    }
    add_analysis_to_project(open_project, clip_id, purpose, request, report)
}

fn project_closed() -> CommandError {
    CommandError::new(
        ErrorCode::TrackingProjectClosed,
        "the project was closed before the region was followed to the end",
    )
}

fn clip_changed(clip_id: ClipId, change: FootageChange) -> CommandError {
    let what = match change {
        FootageChange::CutOrTrimmed => "was cut or trimmed",
        FootageChange::TransitionsChanged => "showed more of its video under a transition",
        FootageChange::VideoDescribedAgain => "had its video described again",
    };
    CommandError::new(
        ErrorCode::TrackingClipChanged,
        format!(
            "clip {clip_id} {what} while it was analysed, so the blur was not added: it would \
             not hide the face everywhere the clip and the pieces cut from it show it"
        ),
    )
}

#[cfg(test)]
mod tests {
    use kadr_core::effect::TrackingConfidence;

    use super::*;
    use crate::blur_results::tests::{project_with_a_video, region_at_left, report_of};
    use crate::editing::{EditRequest, apply_edit_request};

    fn has_a_blur(open_project: &OpenProject) -> bool {
        open_project
            .project()
            .timeline()
            .all_clips()
            .any(|(_, clip)| !clip.effects.is_empty())
    }

    #[test]
    fn a_clip_cut_during_the_analysis_gets_no_blur() {
        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, clip_id) = project_with_a_video(folder.path());
        let request = RegionTrackingRequest::for_clip(
            open_project.project(),
            clip_id,
            Timestamp::from_milliseconds(500),
            region_at_left(300.0),
        )
        .unwrap();
        let analysed = AnalysedClip {
            project_identity: open_project.identity(),
            clip_id,
            footage: ClipFootage::of_clip(open_project.project(), clip_id).unwrap(),
        };
        let report = report_of(&request, |_| TrackingConfidence::Confident);
        let purpose = TrackingPurpose::NewBlur {
            style: TrackedBlur::with_default_style(),
        };

        // Cut in two at 2 s while the analysis ran: the second piece would
        // show the face unblurred.
        open_project
            .edit(|session, adopts| {
                apply_edit_request(
                    session,
                    adopts,
                    &EditRequest::SplitClips {
                        clip_ids: vec![clip_id],
                        time_ticks: Timestamp::from_whole_seconds(2).ticks(),
                    },
                )
            })
            .unwrap();
        let error =
            add_result_to(&mut open_project, &analysed, &purpose, &request, &report).unwrap_err();
        assert_eq!(error.code, ErrorCode::TrackingClipChanged);
        assert!(error.to_string().contains("was cut or trimmed"), "{error}");
        assert!(!has_a_blur(&open_project));

        // The cut undone, the clip shows what was analysed again.
        open_project.undo().unwrap();
        let TrackingEvent::Finished { .. } =
            add_result_to(&mut open_project, &analysed, &purpose, &request, &report).unwrap()
        else {
            panic!("expected a finished event");
        };
        assert!(has_a_blur(&open_project));
    }
}
