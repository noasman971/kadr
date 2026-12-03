//! Commands of the stabilisation: measuring the camera's motion through a clip
//! in the background, and stopping it. Changing the smoothing, hiding or
//! removing a stabilisation are edit requests (`editing/stabilization_settings.rs`).

use std::sync::Arc;

use kadr_core::ids::ClipId;
use kadr_core::project::Project;
use kadr_engine::{
    CameraPathReport, ClipFootage, FootageChange, RegionTrackingError, StabilizationError,
    StabilizationRequest,
};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

use crate::app_state::AppState;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::open_project::OpenProject;
use crate::stabilization_job::StabilizationEvent;
use crate::stabilization_results::add_analysis_to_project;

/// Starts measuring the camera's motion through clip `clip_id` (plus a second
/// on each side, when the file has it). When it ends, the stabilisation is
/// added to the clip, or the clip's existing one is replaced, as one undo step;
/// progress and the result come through `on_event`. Like an edit, it starts
/// only on the project of `opening_identity`, the view the click was made on:
/// Claude may have opened another project while the request waited.
#[tauri::command]
pub async fn start_clip_stabilization(
    app: AppHandle,
    state: State<'_, AppState>,
    clip_id: ClipId,
    opening_identity: Option<u64>,
    on_event: Channel<StabilizationEvent>,
) -> CommandResult<()> {
    let (project, project_identity) = state.with_open_project(|open_project| {
        open_project.snapshot_of_shown_opening(opening_identity)
    })?;
    let request = StabilizationRequest::for_clip(&project, clip_id)?;
    let analysed = AnalysedClip {
        project_identity,
        clip_id,
        footage: footage_of(&project, clip_id)?,
    };
    let backend = Arc::clone(&state.backend);
    state.stabilization.start(
        backend,
        request,
        move |event| {
            // The window may have closed meanwhile: nobody is listening then.
            let _ = on_event.send(event);
        },
        move |report| {
            add_result(&app.state::<AppState>(), &analysed, &report)
                .unwrap_or_else(StabilizationEvent::failed)
        },
    )
}

/// Stops the running analysis, if any; nothing is added.
#[tauri::command]
pub async fn cancel_clip_stabilization(state: State<'_, AppState>) -> CommandResult<()> {
    state.stabilization.cancel();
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

/// What clip `clip_id` of `project` shows of its video, refused with the
/// stabilisation's errors: it accepts the clips [`StabilizationRequest::for_clip`]
/// accepts (a video with a frame rate, on a video track).
fn footage_of(project: &Project, clip_id: ClipId) -> CommandResult<ClipFootage> {
    ClipFootage::of_clip(project, clip_id).map_err(|error| match error {
        RegionTrackingError::Edit(edit_error) => CommandError::from(edit_error),
        _ => CommandError::from(StabilizationError::NotAVideoClip { clip_id }),
    })
}

/// Adds the analysis to the project, if it is still the one it started on.
fn add_result(
    state: &AppState,
    analysed: &AnalysedClip,
    report: &CameraPathReport,
) -> CommandResult<StabilizationEvent> {
    state
        .with_open_project(|open_project| add_result_to(open_project, analysed, report))
        .map_err(|error| match error.code {
            ErrorCode::NoProjectOpen => project_closed(),
            _ => error,
        })
}

/// Adds the analysis to `open_project`, if it is the project the analysis
/// started on and the clip still shows the same part of the same video: a clip
/// cut in two meanwhile (in the app or by Claude) would get the stabilisation
/// on its first piece only, and the others, cut before it existed, would stay
/// shaky without a word. A trim is refused too: it cannot be told from a cut.
///
/// Changed transitions beside the clip are accepted, even one showing more of
/// the clip than was analysed, which a blur refuses (`blur_commands.rs`). The
/// camera's path is stored by source time and stays right wherever it was
/// measured, and the clip itself shows the same part of its file, so the result
/// is the one a transition changed just after the analysis would give. Within
/// the second analysed past what the clip showed (decision record 0053), that
/// needs nothing more; frames a longer transition shows past it are not
/// steadied, and the clip's view says so (`coversClip` false), for the
/// inspector to ask for a new analysis.
fn add_result_to(
    open_project: &mut OpenProject,
    analysed: &AnalysedClip,
    report: &CameraPathReport,
) -> CommandResult<StabilizationEvent> {
    if open_project.identity() != analysed.project_identity {
        return Err(project_closed());
    }
    let clip_id = analysed.clip_id;
    let footage = footage_of(open_project.project(), clip_id)?;
    match footage.change_since(&analysed.footage) {
        None | Some(FootageChange::TransitionsChanged) => {}
        Some(FootageChange::CutOrTrimmed) => return Err(clip_cut_or_trimmed(clip_id)),
        Some(FootageChange::VideoDescribedAgain) => return Err(video_described_again(clip_id)),
    }
    add_analysis_to_project(open_project, clip_id, report)
}

fn project_closed() -> CommandError {
    CommandError::new(
        ErrorCode::StabilizationProjectClosed,
        "the project was closed before the camera's motion was measured to the end",
    )
}

/// A clip cut (or trimmed: `ClipFootage` cannot tell a trim from a cut) while
/// it was analysed.
fn clip_cut_or_trimmed(clip_id: ClipId) -> CommandError {
    CommandError::new(
        ErrorCode::StabilizationClipChanged,
        format!(
            "clip {clip_id} was cut or trimmed while it was analysed, so the stabilisation was \
             not added: the pieces cut from it would stay shaky, and a trim is refused too, as \
             it cannot be told from a cut"
        ),
    )
}

/// A clip whose video was described again while it was analysed.
fn video_described_again(clip_id: ClipId) -> CommandError {
    CommandError::new(
        ErrorCode::StabilizationClipChanged,
        format!(
            "the video of clip {clip_id} was described again while it was analysed, so the \
             stabilisation was not added: the camera's motion was measured in other pixels"
        ),
    )
}

#[cfg(test)]
mod tests {
    use kadr_core::media_asset::PictureSize;
    use kadr_core::time::Timestamp;

    use super::*;
    use crate::editing::{
        EdgeChoice, EditRequest, TransitionChanges, TrimEdge, apply_edit_request,
    };
    use crate::stabilization_results::tests::{project_with_a_video, shaky_report};

    fn is_stabilized(open_project: &OpenProject) -> bool {
        open_project
            .project()
            .timeline()
            .all_clips()
            .any(|(_, clip)| !clip.effects.is_empty())
    }

    /// Clip `clip_id` as an analysis starting now records it.
    fn analysed_now(open_project: &OpenProject, clip_id: ClipId) -> AnalysedClip {
        AnalysedClip {
            project_identity: open_project.identity(),
            clip_id,
            footage: footage_of(open_project.project(), clip_id).unwrap(),
        }
    }

    fn edit(open_project: &mut OpenProject, request: &EditRequest) -> Vec<ClipId> {
        open_project
            .edit(|session, adopts| apply_edit_request(session, adopts, request))
            .unwrap()
            .created_clip_ids
    }

    #[test]
    fn a_clip_cut_during_the_analysis_gets_no_stabilisation() {
        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, clip_id) = project_with_a_video(folder.path());
        let analysed = analysed_now(&open_project, clip_id);
        let report = shaky_report(120);

        // Cut in two at 2 s while the analysis ran: the second piece, cut
        // before the stabilisation existed, would stay shaky.
        edit(
            &mut open_project,
            &EditRequest::SplitClips {
                clip_ids: vec![clip_id],
                time_ticks: Timestamp::from_whole_seconds(2).ticks(),
            },
        );
        let error = add_result_to(&mut open_project, &analysed, &report).unwrap_err();
        assert_eq!(error.code, ErrorCode::StabilizationClipChanged);
        assert!(error.to_string().contains("was cut or trimmed"), "{error}");
        assert!(!is_stabilized(&open_project));

        // The cut undone, the clip shows what was analysed again.
        open_project.undo().unwrap();
        let StabilizationEvent::Finished { .. } =
            add_result_to(&mut open_project, &analysed, &report).unwrap()
        else {
            panic!("expected a finished event");
        };
        assert!(is_stabilized(&open_project));
    }

    #[test]
    fn a_clip_only_trimmed_during_the_analysis_is_refused_too_and_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, clip_id) = project_with_a_video(folder.path());
        let analysed = analysed_now(&open_project, clip_id);

        // Its end trimmed to 3 s: no piece, but a trim cannot be told from a
        // cut (`ClipFootage`), so it is refused on purpose, and says so.
        edit(
            &mut open_project,
            &EditRequest::TrimClip {
                clip_id,
                edge: TrimEdge::End,
                time_ticks: Timestamp::from_whole_seconds(3).ticks(),
            },
        );
        let error = add_result_to(&mut open_project, &analysed, &shaky_report(120)).unwrap_err();
        assert_eq!(error.code, ErrorCode::StabilizationClipChanged);
        assert!(
            error
                .to_string()
                .contains("a trim is refused too, as it cannot be told from a cut"),
            "{error}"
        );
        assert!(!is_stabilized(&open_project));
    }

    #[test]
    fn a_video_described_again_during_the_analysis_gets_no_stabilisation() {
        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, clip_id) = project_with_a_video(folder.path());
        // Analysed while the video was described lying (a phone video before
        // its rotation was applied): the measured shifts are in other pixels.
        let mut analysed = analysed_now(&open_project, clip_id);
        analysed.footage.picture_size = PictureSize {
            width_in_pixels: 1080,
            height_in_pixels: 1920,
        };
        let error = add_result_to(&mut open_project, &analysed, &shaky_report(120)).unwrap_err();
        assert_eq!(error.code, ErrorCode::StabilizationClipChanged);
        assert!(error.to_string().contains("described again"), "{error}");
        // Nothing was cut: no piece would stay shaky.
        assert!(!error.to_string().contains("piece"), "{error}");
        assert!(!is_stabilized(&open_project));
    }

    #[test]
    fn a_clip_given_another_transition_during_the_analysis_is_stabilised() {
        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, first) = project_with_a_video(folder.path());
        // The first clip shows 0 to 3 s of the 4 s file; a second clip follows it.
        edit(
            &mut open_project,
            &EditRequest::TrimClip {
                clip_id: first,
                edge: TrimEdge::End,
                time_ticks: Timestamp::from_whole_seconds(3).ticks(),
            },
        );
        let media_id = open_project.project().media_assets()[0].id;
        let second = edit(&mut open_project, &EditRequest::AddMediaAtEnd { media_id })[0];
        let analysed = analysed_now(&open_project, first);

        // A fade at the cut while the analysis ran: the first clip is drawn
        // past its cut under it, and shows more of its file.
        edit(
            &mut open_project,
            &EditRequest::SetEdgeTransition {
                clip_id: second,
                edge: EdgeChoice::Start,
                changes: TransitionChanges::default(),
            },
        );
        let footage = footage_of(open_project.project(), first).unwrap();
        assert_eq!(
            footage.change_since(&analysed.footage),
            Some(FootageChange::TransitionsChanged)
        );
        let StabilizationEvent::Finished {
            clip_id: steadied, ..
        } = add_result_to(&mut open_project, &analysed, &shaky_report(120)).unwrap()
        else {
            panic!("expected a finished event");
        };
        assert_eq!(steadied, first);
        assert!(is_stabilized(&open_project));
    }
}
