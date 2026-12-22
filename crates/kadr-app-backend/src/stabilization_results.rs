//! Steadying a shaky clip (docs/ux.md, "Steadying a shaky clip"), in both
//! apps (phase 9n): what to analyse ([`prepare_stabilization`]), then adding
//! the finished analysis to the open project ([`add_stabilization_result`]):
//! a new stabilisation, or the clip's existing one analysed again, each as one
//! undo step.
//!
//! An analysis run again keeps the smoothing the clip has **when it ends**: the
//! user may have changed it meanwhile.
//!
//! A result lands only on the opening it started on, and only while its clip
//! shows the same part of the same video: a clip cut in two meanwhile (in the
//! app or by Claude) would get the stabilisation on its first piece only, and
//! the others would stay shaky without a word (CLAUDE.md, "A background
//! analysis…"). Changed transitions beside the clip are accepted, which a blur
//! refuses (`blur_results.rs`): the camera's path is stored by source time and
//! stays right wherever it was measured.

use kadr_core::clip::Clip;
use kadr_core::commands::{AddEffect, CreatedObjectsExt, ReplaceEffect};
use kadr_core::effect::{EffectKind, Stabilization};
use kadr_core::error::EditError;
use kadr_core::ids::{ClipId, EffectId};
use kadr_core::project::Project;
use kadr_engine::{
    CameraPathReport, ClipFootage, FootageChange, RegionTrackingError, StabilizationError,
    StabilizationRequest,
};

use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::open_project::OpenProject;
use crate::stabilization_job::StabilizationEvent;

/// Undo label of a stabilisation added.
pub const STABILIZE_CLIP_UNDO_LABEL: &str = "stabilizeClip";
/// Undo label of a stabilisation analysed again.
pub const ANALYSE_STABILIZATION_AGAIN_UNDO_LABEL: &str = "analyseStabilizationAgain";

/// The clip an analysis started on, as it was then.
#[derive(Debug, Clone, PartialEq)]
pub struct AnalysedClip {
    /// The opening of its project ([`OpenProject::identity`]).
    pub project_identity: u64,
    /// The clip.
    pub clip_id: ClipId,
    /// What the clip showed of its video.
    pub footage: ClipFootage,
}

/// What an analysis about to start measures, and the clip it was asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedStabilization {
    /// What the engine analyses: the clip's range, plus a second on each side
    /// when the file has it.
    pub request: StabilizationRequest,
    /// The clip as it was when the analysis started.
    pub analysed: AnalysedClip,
}

/// What steadying clip `clip_id` of `project` (the opening `project_identity`)
/// analyses.
///
/// # Errors
///
/// When the clip does not exist or is not a video with a frame rate on a video
/// track.
pub fn prepare_stabilization(
    project: &Project,
    project_identity: u64,
    clip_id: ClipId,
) -> CommandResult<PreparedStabilization> {
    let request = StabilizationRequest::for_clip(project, clip_id)?;
    let analysed = AnalysedClip {
        project_identity,
        clip_id,
        footage: footage_of(project, clip_id)?,
    };
    Ok(PreparedStabilization { request, analysed })
}

/// Adds the analysis `report` of `prepared` to `open_project` (`None`: no
/// project is open), as one undo step, if it is the opening the analysis
/// started on and the clip still shows the same part of the same video.
///
/// Changed transitions beside the clip are accepted, even one showing more of
/// the clip than was analysed: within the second analysed past what the clip
/// showed (decision record 0053), that needs nothing more; frames a longer
/// transition shows past it are not steadied, and the clip's view says so
/// (`coversClip` false), for the interface to ask for a new analysis.
///
/// # Errors
///
/// `stabilizationProjectClosed` when another project (or none) is open now,
/// `stabilizationClipChanged` when the clip was cut or trimmed (a trim cannot
/// be told from a cut) or its video described again meanwhile, and the errors
/// of [`add_analysis_to_project`]; the project is then unchanged.
pub fn add_stabilization_result(
    open_project: Option<&mut OpenProject>,
    prepared: &PreparedStabilization,
    report: &CameraPathReport,
) -> CommandResult<StabilizationEvent> {
    let analysed = &prepared.analysed;
    let open_project = match open_project {
        Some(open_project) if open_project.identity() == analysed.project_identity => open_project,
        _ => return Err(project_closed()),
    };
    let clip_id = analysed.clip_id;
    let footage = footage_of(open_project.project(), clip_id)?;
    match footage.change_since(&analysed.footage) {
        None | Some(FootageChange::TransitionsChanged) => {}
        Some(FootageChange::CutOrTrimmed) => return Err(clip_cut_or_trimmed(clip_id)),
        Some(FootageChange::VideoDescribedAgain) => return Err(video_described_again(clip_id)),
    }
    add_analysis_to_project(open_project, clip_id, report)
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

/// Adds the analysis `report` of clip `clip_id` to the project, as one undo step.
///
/// # Errors
///
/// When the clip no longer exists, or the engine refuses the change; the project
/// is then unchanged.
pub fn add_analysis_to_project(
    open_project: &mut OpenProject,
    clip_id: ClipId,
    report: &CameraPathReport,
) -> CommandResult<StabilizationEvent> {
    let (_, clip) = open_project.project().require_clip(clip_id)?;
    let existing = stabilization_of(clip)
        .map(|(effect_id, current)| (effect_id, current.smoothing_in_seconds));
    let (effect_id, stabilization, is_new) = match existing {
        Some((effect_id, smoothing_in_seconds)) => {
            let stabilization = report.stabilization_with(smoothing_in_seconds);
            let kind = EffectKind::Stabilization(stabilization.clone());
            open_project.edit(|session, _| {
                session.transaction(ANALYSE_STABILIZATION_AGAIN_UNDO_LABEL, |transaction| {
                    transaction.execute(ReplaceEffect::new(clip_id, effect_id, kind))?;
                    Ok(())
                })
            })?;
            (effect_id, stabilization, false)
        }
        None => {
            let stabilization =
                report.stabilization_with(Stabilization::DEFAULT_SMOOTHING_IN_SECONDS);
            let kind = EffectKind::Stabilization(stabilization.clone());
            let effect_id = open_project.edit(|session, _| {
                session.transaction(STABILIZE_CLIP_UNDO_LABEL, |transaction| {
                    transaction
                        .execute(AddEffect::new(clip_id, kind))?
                        .first_effect_id()
                        .ok_or_else(|| EditError::InternalInconsistency {
                            details: "the stabilisation created was not reported".to_string(),
                        })
                })
            })?;
            (effect_id, stabilization, true)
        }
    };
    Ok(StabilizationEvent::Finished {
        view: Box::new(open_project.view()),
        clip_id,
        effect_id,
        is_new,
        zoom_factor: stabilization.zoom_factor,
        unmeasured_frame_count: report.unmeasured_frame_count,
    })
}

/// The stabilisation of `clip` (the rules allow one), enabled or not.
pub fn stabilization_of(clip: &Clip) -> Option<(EffectId, &Stabilization)> {
    clip.effects.iter().find_map(|effect| match &effect.kind {
        EffectKind::Stabilization(stabilization) => Some((effect.id, stabilization)),
        EffectKind::ColorAdjustment(_)
        | EffectKind::ColorLut(_)
        | EffectKind::TrackedBlur(_)
        | EffectKind::ChromaKey(_)
        | EffectKind::Sharpen(_)
        | EffectKind::Vignette(_)
        | EffectKind::Equalizer(_)
        | EffectKind::Echo(_)
        | EffectKind::Reverb(_)
        | EffectKind::PitchShift(_) => None,
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use kadr_core::effect::CameraPathSample;
    use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{FrameRate, TimeSpan, Timestamp};

    use super::*;
    use crate::editing::{
        EdgeChoice, EditRequest, StabilizationChanges, TransitionChanges, TrimEdge,
        apply_edit_request, import_media_files,
    };
    use crate::project_view::StabilizationView;

    const FRAME_RATE: FrameRate = FrameRate::FPS_30;
    const PICTURE_SIZE: PictureSize = PictureSize {
        width_in_pixels: 1920,
        height_in_pixels: 1080,
    };

    fn project_with_a_video(folder: &std::path::Path) -> (OpenProject, ClipId) {
        let mut open_project = OpenProject::create(
            folder.join("Steady.kadr"),
            ProjectSettings::landscape_1080p(),
            false,
        )
        .unwrap();
        let video = MediaAssetDescription {
            file_path: PathBuf::from("C:/videos/walk.mp4"),
            display_name: "walk.mp4".to_string(),
            kind: MediaKind::Video,
            duration: Some(TimeSpan::from_whole_seconds(4)),
            picture_size: Some(PICTURE_SIZE),
            frame_rate: Some(FRAME_RATE),
            audio_format: None,
        };
        let media_ids = open_project
            .edit(|session, _| import_media_files(session, vec![video]))
            .unwrap();
        let outcome = open_project
            .edit(|session, adopts| {
                apply_edit_request(
                    session,
                    adopts,
                    &EditRequest::AddMediaAtEnd {
                        media_id: media_ids[0],
                    },
                )
            })
            .unwrap();
        (open_project, outcome.created_clip_ids[0])
    }

    /// An analysis of the first `frame_count` frames of the file: a shaking
    /// camera, its motion lost at frame 60.
    fn shaky_report(frame_count: u64) -> CameraPathReport {
        let camera_path: Vec<CameraPathSample> = (0..frame_count)
            .map(|frame_index| {
                let frame = frame_index as f32;
                CameraPathSample {
                    source_time: FRAME_RATE.timestamp_of_frame(frame_index),
                    shift_x_in_pixels: 12.0 * (0.9 * frame).sin(),
                    shift_y_in_pixels: 8.0 * (1.3 * frame).sin(),
                    rotation_in_degrees: 0.0,
                    scale_factor: 1.0,
                    motion_was_measured: frame_index != 0 && frame_index != 60,
                }
            })
            .collect();
        CameraPathReport {
            camera_path: camera_path.into(),
            analysed_picture_size: PICTURE_SIZE,
            unmeasured_frame_count: 1,
            shrink_factor: 3,
        }
    }

    fn stabilization_view(
        open_project: &OpenProject,
        clip_id: ClipId,
    ) -> Option<StabilizationView> {
        open_project
            .view()
            .tracks
            .iter()
            .flat_map(|track| track.clips.iter())
            .find(|clip| clip.id == clip_id)
            .and_then(|clip| clip.stabilization.clone())
    }

    fn edit(open_project: &mut OpenProject, request: &EditRequest) -> CommandResult<()> {
        open_project
            .edit(|session, adopts| apply_edit_request(session, adopts, request))
            .map(|_| ())
    }

    #[test]
    fn a_stabilisation_is_added_tuned_analysed_again_and_removed() {
        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, clip_id) = project_with_a_video(folder.path());

        let StabilizationEvent::Finished {
            effect_id,
            is_new,
            zoom_factor,
            unmeasured_frame_count,
            ..
        } = add_analysis_to_project(&mut open_project, clip_id, &shaky_report(120)).unwrap()
        else {
            panic!("expected a finished event");
        };
        assert!(is_new);
        assert!(zoom_factor > 1.0);
        assert_eq!(unmeasured_frame_count, 1);
        assert_eq!(
            open_project.view().undo_label.as_deref(),
            Some(STABILIZE_CLIP_UNDO_LABEL)
        );
        let view = stabilization_view(&open_project, clip_id).unwrap();
        assert_eq!(view.effect_id, effect_id);
        assert_eq!(
            view.smoothing_in_seconds,
            Stabilization::DEFAULT_SMOOTHING_IN_SECONDS
        );
        assert!(view.covers_clip && view.is_enabled);
        assert_eq!(view.unmeasured_ranges.len(), 1);

        // A stronger smoothing is instant and needs at least the same enlargement.
        let smoother = EditRequest::SetStabilizationSettings {
            clip_id,
            effect_id,
            changes: StabilizationChanges {
                smoothing_in_seconds: Some(2.0),
            },
        };
        edit(&mut open_project, &smoother).unwrap();
        assert_eq!(
            open_project.view().undo_label.as_deref(),
            Some("changeStabilization")
        );
        let smoothed = stabilization_view(&open_project, clip_id).unwrap();
        assert_eq!(smoothed.smoothing_in_seconds, 2.0);
        assert!(smoothed.zoom_factor >= view.zoom_factor);

        // Analysed again: the same effect, the smoothing kept.
        let StabilizationEvent::Finished {
            effect_id: analysed_again,
            is_new,
            ..
        } = add_analysis_to_project(&mut open_project, clip_id, &shaky_report(120)).unwrap()
        else {
            panic!("expected a finished event");
        };
        assert_eq!((analysed_again, is_new), (effect_id, false));
        assert_eq!(
            open_project.view().undo_label.as_deref(),
            Some(ANALYSE_STABILIZATION_AGAIN_UNDO_LABEL)
        );
        let kept = stabilization_view(&open_project, clip_id).unwrap();
        assert_eq!(kept.smoothing_in_seconds, 2.0);

        // A smoothing out of range is refused; hiding keeps it; removing drops it.
        let too_smooth = EditRequest::SetStabilizationSettings {
            clip_id,
            effect_id,
            changes: StabilizationChanges {
                smoothing_in_seconds: Some(20.0),
            },
        };
        assert!(edit(&mut open_project, &too_smooth).is_err());
        let hide = EditRequest::SetStabilizationEnabled {
            clip_id,
            effect_id,
            is_enabled: false,
        };
        edit(&mut open_project, &hide).unwrap();
        assert!(
            !stabilization_view(&open_project, clip_id)
                .unwrap()
                .is_enabled
        );
        let remove = EditRequest::RemoveStabilization { clip_id, effect_id };
        edit(&mut open_project, &remove).unwrap();
        assert!(stabilization_view(&open_project, clip_id).is_none());
        open_project.undo().unwrap();
        assert!(stabilization_view(&open_project, clip_id).is_some());
    }

    #[test]
    fn a_clip_longer_than_its_analysis_is_not_covered() {
        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, clip_id) = project_with_a_video(folder.path());
        add_analysis_to_project(&mut open_project, clip_id, &shaky_report(60)).unwrap();
        let view = stabilization_view(&open_project, clip_id).unwrap();
        assert!(!view.covers_clip);
    }

    #[test]
    fn a_transition_showing_the_clip_past_its_analysis_leaves_it_not_covered() {
        use kadr_core::commands::{ClipEdge, SetClipTransition};
        use kadr_core::transition::{Transition, TransitionStyle};

        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, first) = project_with_a_video(folder.path());
        // Cut at 1 s: the first piece shows 0 to 1 s of the 4 s file, and its
        // analysis covers 0 to 2 s (a second after it).
        let second = open_project
            .edit(|session, adopts| {
                apply_edit_request(
                    session,
                    adopts,
                    &EditRequest::SplitClips {
                        clip_ids: vec![first],
                        time_ticks: Timestamp::from_whole_seconds(1).ticks(),
                    },
                )
            })
            .unwrap()
            .created_clip_ids[0];
        add_analysis_to_project(&mut open_project, first, &shaky_report(60)).unwrap();
        assert!(
            stabilization_view(&open_project, first)
                .unwrap()
                .covers_clip
        );

        // A 1.5 s fade into the second piece shows the first one, steadied,
        // up to 2.5 s of the file: past what was analysed.
        open_project
            .edit(|session, _| {
                session.execute(SetClipTransition::new(
                    second,
                    ClipEdge::Start,
                    Some(Transition {
                        style: TransitionStyle::Fade,
                        duration: TimeSpan::from_milliseconds(1_500),
                    }),
                ))
            })
            .unwrap();
        assert!(
            !stabilization_view(&open_project, first)
                .unwrap()
                .covers_clip
        );
    }

    fn is_stabilized(open_project: &OpenProject) -> bool {
        open_project
            .project()
            .timeline()
            .all_clips()
            .any(|(_, clip)| !clip.effects.is_empty())
    }

    /// Clip `clip_id` as an analysis starting now records it.
    fn analysed_now(open_project: &OpenProject, clip_id: ClipId) -> PreparedStabilization {
        prepare_stabilization(open_project.project(), open_project.identity(), clip_id).unwrap()
    }

    fn add_result_to(
        open_project: &mut OpenProject,
        prepared: &PreparedStabilization,
        report: &CameraPathReport,
    ) -> CommandResult<StabilizationEvent> {
        add_stabilization_result(Some(open_project), prepared, report)
    }

    fn edit_creating(open_project: &mut OpenProject, request: &EditRequest) -> Vec<ClipId> {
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
        edit_creating(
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
        edit_creating(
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
        analysed.analysed.footage.picture_size = PictureSize {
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
        edit_creating(
            &mut open_project,
            &EditRequest::TrimClip {
                clip_id: first,
                edge: TrimEdge::End,
                time_ticks: Timestamp::from_whole_seconds(3).ticks(),
            },
        );
        let media_id = open_project.project().media_assets()[0].id;
        let second = edit_creating(&mut open_project, &EditRequest::AddMediaAtEnd { media_id })[0];
        let analysed = analysed_now(&open_project, first);

        // A fade at the cut while the analysis ran: the first clip is drawn
        // past its cut under it, and shows more of its file.
        edit_creating(
            &mut open_project,
            &EditRequest::SetEdgeTransition {
                clip_id: second,
                edge: EdgeChoice::Start,
                changes: TransitionChanges::default(),
            },
        );
        let footage = ClipFootage::of_clip(open_project.project(), first).unwrap();
        assert_eq!(
            footage.change_since(&analysed.analysed.footage),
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

    #[test]
    fn a_result_for_another_opening_or_none_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let (open_project, clip_id) = project_with_a_video(folder.path());
        let prepared = analysed_now(&open_project, clip_id);
        let error = add_stabilization_result(None, &prepared, &shaky_report(120)).unwrap_err();
        assert_eq!(error.code, ErrorCode::StabilizationProjectClosed);

        let (mut other, _) = project_with_a_video(&folder.path().join("other"));
        let error =
            add_stabilization_result(Some(&mut other), &prepared, &shaky_report(120)).unwrap_err();
        assert_eq!(error.code, ErrorCode::StabilizationProjectClosed);
        assert!(!is_stabilized(&other));
    }
}
