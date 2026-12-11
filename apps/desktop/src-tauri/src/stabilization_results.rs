//! Adding a finished stabilisation analysis to the open project (docs/ux.md,
//! "Steadying a shaky clip"): a new stabilisation, or the clip's existing one
//! analysed again, each as one undo step.
//!
//! An analysis run again keeps the smoothing the clip has **when it ends**: the
//! user may have changed it meanwhile.

use kadr_core::clip::Clip;
use kadr_core::commands::{AddEffect, CreatedObjectsExt, ReplaceEffect};
use kadr_core::effect::{EffectKind, Stabilization};
use kadr_core::error::EditError;
use kadr_core::ids::{ClipId, EffectId};
use kadr_engine::CameraPathReport;

use crate::command_error::CommandResult;
use crate::open_project::OpenProject;
use crate::stabilization_job::StabilizationEvent;

/// Undo label of a stabilisation added.
pub const STABILIZE_CLIP_UNDO_LABEL: &str = "stabilizeClip";
/// Undo label of a stabilisation analysed again.
pub const ANALYSE_STABILIZATION_AGAIN_UNDO_LABEL: &str = "analyseStabilizationAgain";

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

/// Helpers shared with the stabilisation commands' tests.
#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use kadr_core::effect::CameraPathSample;
    use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{FrameRate, TimeSpan};

    use super::*;
    use crate::editing::{
        EditRequest, StabilizationChanges, apply_edit_request, import_media_files,
    };
    use crate::project_view::StabilizationView;

    const FRAME_RATE: FrameRate = FrameRate::FPS_30;
    const PICTURE_SIZE: PictureSize = PictureSize {
        width_in_pixels: 1920,
        height_in_pixels: 1080,
    };

    pub(crate) fn project_with_a_video(folder: &std::path::Path) -> (OpenProject, ClipId) {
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
    pub(crate) fn shaky_report(frame_count: u64) -> CameraPathReport {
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
        use kadr_core::time::Timestamp;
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
}
