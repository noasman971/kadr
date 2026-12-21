//! Following a box drawn on the preview, for a new tracked blur or the
//! correction of one (docs/ux.md, "Blurring a face"), in both apps: what to
//! follow ([`prepare_region_tracking`]), then adding the finished analysis to
//! the open project, each as one undo step ([`add_tracking_result`]).
//!
//! A correction is merged with the blur **as it is now** (its style may have
//! changed during the analysis) by `kadr_engine::corrected_tracked_blur`: the
//! analysed stretch, between the neighbouring anchors, keeps the surer answer
//! frame by frame (docs/tracking-and-blur.md, "Correcting a tracked blur").
//!
//! A result lands only on the opening it started on, and only while its clip
//! shows what was analysed: a clip cut in two meanwhile (in the app or by
//! Claude) would get the blur on its first piece only, and the face would show
//! in the others (CLAUDE.md, "A background analysis…").

use kadr_core::commands::{AddEffect, CreatedObjectsExt, ReplaceEffect};
use kadr_core::effect::{EffectKind, TrackedBlur};
use kadr_core::error::EditError;
use kadr_core::ids::{ClipId, EffectId};
use kadr_core::project::Project;
use kadr_core::time::Timestamp;
use kadr_engine::{
    ClipFootage, FootageChange, RegionTrackingReport, RegionTrackingRequest, corrected_tracked_blur,
};

use crate::blur_overlay::SourceRegion;
use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::editing::{BlurShapeChoice, tracked_blur_of};
use crate::open_project::OpenProject;
use crate::project_view::{ProjectView, UnsureRangeView};
use crate::tracking_job::TrackingEvent;

/// Undo label of a blur added by following a box.
pub const BLUR_REGION_UNDO_LABEL: &str = "blurRegion";
/// Undo label of a blur corrected from a redrawn box.
pub const CORRECT_BLUR_UNDO_LABEL: &str = "correctBlur";

/// What an analysis is for.
#[derive(Debug, Clone, PartialEq)]
pub enum TrackingPurpose {
    /// A new tracked blur, in this style (its samples are empty).
    NewBlur {
        /// Style, shape and margin of the new blur.
        style: TrackedBlur,
    },
    /// The correction of an existing tracked blur from a redrawn box.
    Correction {
        /// The blur corrected.
        effect_id: EffectId,
    },
}

/// The clip an analysis started on, as it was then.
#[derive(Debug, Clone)]
pub struct AnalysedClip {
    /// The opening of its project ([`OpenProject::identity`]).
    project_identity: u64,
    clip_id: ClipId,
    /// What the clip showed of its video.
    footage: ClipFootage,
}

impl AnalysedClip {
    /// Clip `clip_id` as `project`, of the opening `project_identity`, has it now.
    ///
    /// # Errors
    ///
    /// When the clip does not exist or shows no video.
    pub fn of(project: &Project, project_identity: u64, clip_id: ClipId) -> CommandResult<Self> {
        Ok(Self {
            project_identity,
            clip_id,
            footage: ClipFootage::of_clip(project, clip_id)?,
        })
    }

    /// The clip analysed.
    pub fn clip_id(&self) -> ClipId {
        self.clip_id
    }
}

/// An analysis about to start from a box drawn on the preview.
#[derive(Debug, Clone)]
pub struct PreparedTracking {
    /// What the tracker follows.
    pub request: RegionTrackingRequest,
    /// A new blur, or the correction of one.
    pub purpose: TrackingPurpose,
    /// The clip, as it is when the analysis starts.
    pub analysed: AnalysedClip,
}

/// Prepares following `region` (drawn on clip `clip_id` at `time`, in the
/// source video's pixels) through the clip, in `project`, the opening
/// `project_identity`. Without `effect_id`, the result is a new tracked blur of
/// `shape`; with it, that blur is corrected from the redrawn box (only up to
/// its neighbouring anchors).
///
/// # Errors
///
/// When the clip shows no video there, the blur does not exist, or the box is
/// too small or outside the picture: nothing starts.
pub fn prepare_region_tracking(
    project: &Project,
    project_identity: u64,
    clip_id: ClipId,
    time: Timestamp,
    region: SourceRegion,
    shape: BlurShapeChoice,
    effect_id: Option<EffectId>,
) -> CommandResult<PreparedTracking> {
    let (request, purpose) = match effect_id {
        None => (
            RegionTrackingRequest::for_clip(project, clip_id, time, region.into())?,
            TrackingPurpose::NewBlur {
                style: TrackedBlur {
                    shape: shape.into(),
                    ..TrackedBlur::with_default_style()
                },
            },
        ),
        Some(effect_id) => (
            RegionTrackingRequest::for_correction(
                project,
                clip_id,
                effect_id,
                time,
                region.into(),
            )?,
            TrackingPurpose::Correction { effect_id },
        ),
    };
    request.check_selection()?;
    Ok(PreparedTracking {
        request,
        purpose,
        analysed: AnalysedClip::of(project, project_identity, clip_id)?,
    })
}

/// Adds the analysis `report` of `prepared` to `open_project` (`None`: no
/// project is open), as one undo step, if it is the opening the analysis
/// started on and the clip still shows what was analysed.
///
/// # Errors
///
/// `trackingProjectClosed` when another project (or none) is open now,
/// `trackingClipChanged` when the clip was cut or trimmed meanwhile, and the
/// errors of [`add_analysis_to_project`]; the project is then unchanged.
pub fn add_tracking_result(
    open_project: Option<&mut OpenProject>,
    prepared: &PreparedTracking,
    report: &RegionTrackingReport,
) -> CommandResult<TrackingEvent> {
    let analysed = &prepared.analysed;
    let open_project = match open_project {
        Some(open_project) if open_project.identity() == analysed.project_identity => open_project,
        _ => return Err(project_closed()),
    };
    let clip_id = analysed.clip_id;
    let footage = ClipFootage::of_clip(open_project.project(), clip_id)?;
    if let Some(change) = footage.change_since(&analysed.footage) {
        return Err(clip_changed(clip_id, change));
    }
    add_analysis_to_project(
        open_project,
        clip_id,
        &prepared.purpose,
        &prepared.request,
        report,
    )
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

/// Adds the analysis `report` of `request` to the project, as one undo step.
///
/// # Errors
///
/// When the clip or the corrected blur no longer exists, or the engine refuses
/// the change; the project is then unchanged.
pub fn add_analysis_to_project(
    open_project: &mut OpenProject,
    clip_id: ClipId,
    purpose: &TrackingPurpose,
    request: &RegionTrackingRequest,
    report: &RegionTrackingReport,
) -> CommandResult<TrackingEvent> {
    let effect_id = match purpose {
        TrackingPurpose::NewBlur { style } => {
            let kind = EffectKind::TrackedBlur(report.tracked_blur_like(style));
            open_project.edit(|session, _| {
                session.transaction(BLUR_REGION_UNDO_LABEL, |transaction| {
                    transaction
                        .execute(AddEffect::new(clip_id, kind))?
                        .first_effect_id()
                        .ok_or_else(|| EditError::InternalInconsistency {
                            details: "the blur created was not reported".to_string(),
                        })
                })
            })?
        }
        TrackingPurpose::Correction { effect_id } => {
            let current = tracked_blur_of(open_project.project(), clip_id, *effect_id)?;
            let kind = EffectKind::TrackedBlur(corrected_tracked_blur(current, request, report));
            open_project.edit(|session, _| {
                session.transaction(CORRECT_BLUR_UNDO_LABEL, |transaction| {
                    transaction.execute(ReplaceEffect::new(clip_id, *effect_id, kind))?;
                    Ok(())
                })
            })?;
            *effect_id
        }
    };
    let view = open_project.view();
    let unsure_ranges = unsure_ranges_shown(&view, clip_id, effect_id);
    Ok(TrackingEvent::finished(
        view,
        clip_id,
        effect_id,
        matches!(purpose, TrackingPurpose::Correction { .. }),
        &unsure_ranges,
    ))
}

/// The unsure stretches of blur `effect_id` that clip `clip_id` shows, as the
/// timeline's bands and the inspector count them. A blur keeps the samples of
/// what its clip's cut leaves out (a trim, the other part of a split): their
/// stretches are not moments to check.
fn unsure_ranges_shown(
    view: &ProjectView,
    clip_id: ClipId,
    effect_id: EffectId,
) -> Vec<UnsureRangeView> {
    view.tracks
        .iter()
        .flat_map(|track| &track.clips)
        .filter(|clip| clip.id == clip_id)
        .flat_map(|clip| &clip.tracked_blurs)
        .find(|blur| blur.effect_id == effect_id)
        .map(|blur| blur.unsure_ranges.clone())
        .unwrap_or_default()
}

/// Helpers shared with the blur commands' tests.
#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use kadr_core::effect::{PixelRegion, RegionSampleOrigin, TrackingConfidence};
    use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
    use kadr_engine::region_tracking::TrackedFrame;

    use super::*;
    use crate::editing::{EditRequest, TrimEdge, apply_edit_request, import_media_files};

    const FRAME_RATE: FrameRate = FrameRate::FPS_30;

    pub(crate) fn project_with_a_video(folder: &std::path::Path) -> (OpenProject, ClipId) {
        let mut open_project = OpenProject::create(
            folder.join("Blur.kadr"),
            ProjectSettings::landscape_1080p(),
            false,
        )
        .unwrap();
        let video = MediaAssetDescription {
            file_path: PathBuf::from("C:/videos/interview.mp4"),
            display_name: "interview.mp4".to_string(),
            kind: MediaKind::Video,
            duration: Some(TimeSpan::from_whole_seconds(4)),
            picture_size: Some(PictureSize {
                width_in_pixels: 1920,
                height_in_pixels: 1080,
            }),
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

    pub(crate) fn region_at_left(left: f32) -> PixelRegion {
        PixelRegion {
            left_in_pixels: left,
            top_in_pixels: 200.0,
            width_in_pixels: 120.0,
            height_in_pixels: 150.0,
        }
    }

    /// An analysis of `request`'s frames: left 300 everywhere, `confidence_at`
    /// each frame, the selection kept at its frame.
    pub(crate) fn report_of(
        request: &RegionTrackingRequest,
        confidence_at: impl Fn(u64) -> TrackingConfidence,
    ) -> RegionTrackingReport {
        let first = FRAME_RATE.frame_index_at(request.source_start);
        let last = FRAME_RATE
            .frame_count_covering(TimeSpan::from_ticks(request.source_end.ticks()))
            .saturating_sub(1);
        let selected = FRAME_RATE.frame_index_at(request.selection_time);
        let frames: Vec<TrackedFrame> = (first..=last)
            .map(|frame_index| TrackedFrame {
                source_time: FRAME_RATE.timestamp_of_frame(frame_index),
                region: if frame_index == selected {
                    request.selection
                } else {
                    region_at_left(300.0)
                },
                confidence: confidence_at(frame_index),
                origin: if frame_index == selected {
                    request.selection_origin
                } else {
                    RegionSampleOrigin::Tracker
                },
                peak_to_sidelobe_ratio: Some(20.0),
            })
            .collect();
        let region_samples = frames
            .iter()
            .map(|frame| kadr_core::effect::RegionSample {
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

    #[test]
    fn a_new_blur_then_a_correction_are_two_undo_steps() {
        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, clip_id) = project_with_a_video(folder.path());

        // Selected at 0.5 s, lost from 2 s to the end.
        let request = RegionTrackingRequest::for_clip(
            open_project.project(),
            clip_id,
            Timestamp::from_milliseconds(500),
            region_at_left(300.0),
        )
        .unwrap();
        let report = report_of(&request, |frame| {
            if frame >= 60 {
                TrackingConfidence::Lost
            } else {
                TrackingConfidence::Confident
            }
        });
        let purpose = TrackingPurpose::NewBlur {
            style: TrackedBlur::with_default_style(),
        };
        let TrackingEvent::Finished {
            effect_id,
            lost_range_count,
            is_correction,
            ..
        } = add_analysis_to_project(&mut open_project, clip_id, &purpose, &request, &report)
            .unwrap()
        else {
            panic!("expected a finished event");
        };
        assert_eq!((lost_range_count, is_correction), (1, false));
        assert_eq!(
            open_project.view().undo_label.as_deref(),
            Some("blurRegion")
        );

        // Corrected at 2.5 s: confident from there on.
        let correction = RegionTrackingRequest::for_correction(
            open_project.project(),
            clip_id,
            effect_id,
            Timestamp::from_milliseconds(2_500),
            region_at_left(900.0),
        )
        .unwrap();
        assert_eq!(correction.source_start, FRAME_RATE.timestamp_of_frame(15));
        let report = report_of(&correction, |frame| {
            if frame >= 70 {
                TrackingConfidence::Confident
            } else {
                TrackingConfidence::Lost
            }
        });
        let purpose = TrackingPurpose::Correction { effect_id };
        let TrackingEvent::Finished {
            lost_range_count,
            is_correction,
            ..
        } = add_analysis_to_project(&mut open_project, clip_id, &purpose, &correction, &report)
            .unwrap()
        else {
            panic!("expected a finished event");
        };
        assert!(is_correction);
        assert_eq!(lost_range_count, 1);
        assert_eq!(
            open_project.view().undo_label.as_deref(),
            Some("correctBlur")
        );
        let blur = tracked_blur_of(open_project.project(), clip_id, effect_id).unwrap();
        let (region, confidence) = blur.region_at(FRAME_RATE.timestamp_of_frame(80)).unwrap();
        assert_eq!(confidence, TrackingConfidence::Confident);
        assert_eq!(region.left_in_pixels, 300.0);
        // The redrawn box is kept exactly.
        assert_eq!(
            blur.region_at(FRAME_RATE.timestamp_of_frame(75)).unwrap().0,
            region_at_left(900.0)
        );
        assert_eq!(
            blur.region_samples
                .iter()
                .filter(|sample| sample.origin == RegionSampleOrigin::ManualCorrection)
                .count(),
            1
        );

        // Undo removes the correction only.
        open_project.undo().unwrap();
        let blur = tracked_blur_of(open_project.project(), clip_id, effect_id).unwrap();
        assert_eq!(
            blur.region_at(FRAME_RATE.timestamp_of_frame(75)).unwrap().1,
            TrackingConfidence::Lost
        );
    }

    #[test]
    fn a_correction_counts_only_the_unsure_moments_its_clip_still_shows() {
        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, clip_id) = project_with_a_video(folder.path());

        // Selected at 2 s, lost during the first second.
        let request = RegionTrackingRequest::for_clip(
            open_project.project(),
            clip_id,
            Timestamp::from_whole_seconds(2),
            region_at_left(300.0),
        )
        .unwrap();
        let report = report_of(&request, |frame| {
            if frame < 30 {
                TrackingConfidence::Lost
            } else {
                TrackingConfidence::Confident
            }
        });
        let purpose = TrackingPurpose::NewBlur {
            style: TrackedBlur::with_default_style(),
        };
        let TrackingEvent::Finished {
            effect_id,
            lost_range_count,
            ..
        } = add_analysis_to_project(&mut open_project, clip_id, &purpose, &request, &report)
            .unwrap()
        else {
            panic!("expected a finished event");
        };
        assert_eq!(lost_range_count, 1);

        // The lost second is trimmed off: the clip starts at 1.5 s of its video.
        open_project
            .edit(|session, adopts| {
                apply_edit_request(
                    session,
                    adopts,
                    &EditRequest::TrimClip {
                        clip_id,
                        edge: TrimEdge::Start,
                        time_ticks: Timestamp::from_milliseconds(1_500).ticks(),
                    },
                )
            })
            .unwrap();

        // A correction at 3 s, confident: nothing the clip shows is left to check,
        // though the blur keeps the lost samples of the trimmed second.
        let correction = RegionTrackingRequest::for_correction(
            open_project.project(),
            clip_id,
            effect_id,
            Timestamp::from_whole_seconds(3),
            region_at_left(900.0),
        )
        .unwrap();
        let report = report_of(&correction, |_| TrackingConfidence::Confident);
        let purpose = TrackingPurpose::Correction { effect_id };
        let TrackingEvent::Finished {
            view,
            lost_range_count,
            uncertain_range_count,
            ..
        } = add_analysis_to_project(&mut open_project, clip_id, &purpose, &correction, &report)
            .unwrap()
        else {
            panic!("expected a finished event");
        };
        let blur = tracked_blur_of(open_project.project(), clip_id, effect_id).unwrap();
        assert_eq!(blur.unsure_ranges().len(), 1);
        assert_eq!((lost_range_count, uncertain_range_count), (0, 0));
        assert!(unsure_ranges_shown(&view, clip_id, effect_id).is_empty());
    }

    #[test]
    fn unsure_moments_under_a_neighbours_transition_are_counted_where_they_show() {
        use kadr_core::commands::{ClipEdge, SetClipTransition};
        use kadr_core::transition::{Transition, TransitionStyle};

        use crate::blur_overlay::ConfidenceView;
        use crate::project_view::{FramesNeverAnalysedView, UnsureRangeView};

        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, first) = project_with_a_video(folder.path());
        // Cut at 2 s, the first piece fading out over 0.5 s: the second piece
        // shows under it from 1.5 s, before its own start.
        let second = open_project
            .edit(|session, adopts| {
                apply_edit_request(
                    session,
                    adopts,
                    &EditRequest::SplitClips {
                        clip_ids: vec![first],
                        time_ticks: Timestamp::from_whole_seconds(2).ticks(),
                    },
                )
            })
            .unwrap()
            .created_clip_ids[0];
        open_project
            .edit(|session, _| {
                session.execute(SetClipTransition::new(
                    first,
                    ClipEdge::End,
                    Some(Transition {
                        style: TransitionStyle::Fade,
                        duration: TimeSpan::from_milliseconds(500),
                    }),
                ))
            })
            .unwrap();

        // Lost under the transition only.
        let request = RegionTrackingRequest::for_clip(
            open_project.project(),
            second,
            Timestamp::from_whole_seconds(3),
            region_at_left(300.0),
        )
        .unwrap();
        assert_eq!(request.source_start, Timestamp::from_milliseconds(1_500));
        let report = report_of(&request, |frame| {
            if frame < 60 {
                TrackingConfidence::Lost
            } else {
                TrackingConfidence::Confident
            }
        });
        let purpose = TrackingPurpose::NewBlur {
            style: TrackedBlur::with_default_style(),
        };
        let TrackingEvent::Finished {
            view,
            effect_id,
            lost_range_count,
            ..
        } = add_analysis_to_project(&mut open_project, second, &purpose, &request, &report)
            .unwrap()
        else {
            panic!("expected a finished event");
        };
        assert_eq!(lost_range_count, 1);
        assert_eq!(
            unsure_ranges_shown(&view, second, effect_id),
            vec![UnsureRangeView {
                start_ticks: Timestamp::from_milliseconds(1_500).ticks(),
                end_ticks: Timestamp::from_whole_seconds(2).ticks(),
                confidence: ConfidenceView::Lost,
                // Analysed, and lost by the tracker.
                frames_never_analysed: FramesNeverAnalysedView::None,
            }]
        );
    }

    #[test]
    fn frames_a_transition_shows_past_the_blurs_analysis_are_moments_to_check() {
        use kadr_core::commands::{ClipEdge, SetClipTransition};
        use kadr_core::transition::{Transition, TransitionStyle};

        use crate::blur_overlay::ConfidenceView;
        use crate::project_view::{FramesNeverAnalysedView, UnsureRangeView};

        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, first) = project_with_a_video(folder.path());
        // Cut at 2 s; the first piece is blurred, confidently on every frame.
        let second = open_project
            .edit(|session, adopts| {
                apply_edit_request(
                    session,
                    adopts,
                    &EditRequest::SplitClips {
                        clip_ids: vec![first],
                        time_ticks: Timestamp::from_whole_seconds(2).ticks(),
                    },
                )
            })
            .unwrap()
            .created_clip_ids[0];
        let request = RegionTrackingRequest::for_clip(
            open_project.project(),
            first,
            Timestamp::from_whole_seconds(1),
            region_at_left(300.0),
        )
        .unwrap();
        let report = report_of(&request, |_| TrackingConfidence::Confident);
        let purpose = TrackingPurpose::NewBlur {
            style: TrackedBlur::with_default_style(),
        };
        let TrackingEvent::Finished {
            effect_id,
            lost_range_count,
            ..
        } = add_analysis_to_project(&mut open_project, first, &purpose, &request, &report).unwrap()
        else {
            panic!("expected a finished event");
        };
        assert_eq!(lost_range_count, 0);

        // A half-second fade into the second piece, set afterwards, shows the
        // first one from 2 s to 2.5 s, where the blur holds its last region:
        // a moment to check, until a correction there analyses it.
        open_project
            .edit(|session, _| {
                session.execute(SetClipTransition::new(
                    second,
                    ClipEdge::Start,
                    Some(Transition {
                        style: TransitionStyle::Fade,
                        duration: TimeSpan::from_milliseconds(500),
                    }),
                ))
            })
            .unwrap();
        assert_eq!(
            unsure_ranges_shown(&open_project.view(), first, effect_id),
            vec![UnsureRangeView {
                start_ticks: Timestamp::from_whole_seconds(2).ticks(),
                end_ticks: Timestamp::from_milliseconds(2_500).ticks(),
                confidence: ConfidenceView::Lost,
                // Its tooltip says the blur never analysed it.
                frames_never_analysed: FramesNeverAnalysedView::All,
            }]
        );
        // The preview draws the box there as lost, hidden with the wider margin
        // as the render does; the clip's own last frame, analysed, stays sure
        // up to its end.
        let box_at = |milliseconds| {
            crate::blur_overlay::clip_overlay_at(
                open_project.project(),
                first,
                Timestamp::from_milliseconds(milliseconds),
            )
            .unwrap()
            .unwrap()
            .blur_boxes[0]
                .clone()
        };
        let held = box_at(2_250);
        assert_eq!(held.confidence, ConfidenceView::Lost);
        assert!(held.hidden_area.width > box_at(1_000).hidden_area.width);
        assert_eq!(box_at(1_990).confidence, ConfidenceView::Confident);

        let correction = RegionTrackingRequest::for_correction(
            open_project.project(),
            first,
            effect_id,
            Timestamp::from_milliseconds(2_250),
            region_at_left(320.0),
        )
        .unwrap();
        let report = report_of(&correction, |_| TrackingConfidence::Confident);
        let purpose = TrackingPurpose::Correction { effect_id };
        let TrackingEvent::Finished {
            view,
            lost_range_count,
            uncertain_range_count,
            ..
        } = add_analysis_to_project(&mut open_project, first, &purpose, &correction, &report)
            .unwrap()
        else {
            panic!("expected a finished event");
        };
        assert_eq!((lost_range_count, uncertain_range_count), (0, 0));
        assert!(unsure_ranges_shown(&view, first, effect_id).is_empty());
    }

    #[test]
    fn an_unsure_end_and_the_frames_never_analysed_past_it_say_both_causes() {
        use kadr_core::commands::{ClipEdge, SetClipTransition};
        use kadr_core::transition::{Transition, TransitionStyle};

        use crate::blur_overlay::ConfidenceView;
        use crate::project_view::{FramesNeverAnalysedView, UnsureRangeView};

        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, first) = project_with_a_video(folder.path());
        // Cut at 2 s; the first piece is blurred, the tracker unsure on its
        // last 10 frames (from 1.667 s).
        let second = open_project
            .edit(|session, adopts| {
                apply_edit_request(
                    session,
                    adopts,
                    &EditRequest::SplitClips {
                        clip_ids: vec![first],
                        time_ticks: Timestamp::from_whole_seconds(2).ticks(),
                    },
                )
            })
            .unwrap()
            .created_clip_ids[0];
        let request = RegionTrackingRequest::for_clip(
            open_project.project(),
            first,
            Timestamp::from_whole_seconds(1),
            region_at_left(300.0),
        )
        .unwrap();
        let report = report_of(&request, |frame| {
            if frame >= 50 {
                TrackingConfidence::Uncertain
            } else {
                TrackingConfidence::Confident
            }
        });
        let purpose = TrackingPurpose::NewBlur {
            style: TrackedBlur::with_default_style(),
        };
        let TrackingEvent::Finished { effect_id, .. } =
            add_analysis_to_project(&mut open_project, first, &purpose, &request, &report).unwrap()
        else {
            panic!("expected a finished event");
        };
        let unsure_start = FRAME_RATE.timestamp_of_frame(50).ticks();
        assert_eq!(
            unsure_ranges_shown(&open_project.view(), first, effect_id),
            vec![UnsureRangeView {
                start_ticks: unsure_start,
                end_ticks: Timestamp::from_whole_seconds(2).ticks(),
                confidence: ConfidenceView::Uncertain,
                frames_never_analysed: FramesNeverAnalysedView::None,
            }]
        );

        // A half-second fade into the second piece, set afterwards, shows the
        // first one from 2 s to 2.5 s, never analysed: listed with the unsure
        // end as one lost stretch (as Claude's `get_blur_status` lists it),
        // whose tooltip must not say the blur never analysed any of it.
        open_project
            .edit(|session, _| {
                session.execute(SetClipTransition::new(
                    second,
                    ClipEdge::Start,
                    Some(Transition {
                        style: TransitionStyle::Fade,
                        duration: TimeSpan::from_milliseconds(500),
                    }),
                ))
            })
            .unwrap();
        assert_eq!(
            unsure_ranges_shown(&open_project.view(), first, effect_id),
            vec![UnsureRangeView {
                start_ticks: unsure_start,
                end_ticks: Timestamp::from_milliseconds(2_500).ticks(),
                confidence: ConfidenceView::Lost,
                frames_never_analysed: FramesNeverAnalysedView::Part,
            }]
        );
    }

    #[test]
    fn a_clip_trimmed_to_frames_past_an_unsure_end_says_they_were_never_analysed() {
        use crate::blur_overlay::ConfidenceView;
        use crate::project_view::{FramesNeverAnalysedView, UnsureRangeView};

        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, clip_id) = project_with_a_video(folder.path());
        let trim = |open_project: &mut OpenProject, edge: TrimEdge, seconds: u64| {
            open_project
                .edit(|session, adopts| {
                    apply_edit_request(
                        session,
                        adopts,
                        &EditRequest::TrimClip {
                            clip_id,
                            edge,
                            time_ticks: Timestamp::from_whole_seconds(seconds).ticks(),
                        },
                    )
                })
                .unwrap();
        };
        // The clip shows the first 2 s of its video; the tracker is unsure on
        // its last 10 frames (from 1.667 s).
        trim(&mut open_project, TrimEdge::End, 2);
        let request = RegionTrackingRequest::for_clip(
            open_project.project(),
            clip_id,
            Timestamp::from_whole_seconds(1),
            region_at_left(300.0),
        )
        .unwrap();
        let report = report_of(&request, |frame| {
            if frame >= 50 {
                TrackingConfidence::Uncertain
            } else {
                TrackingConfidence::Confident
            }
        });
        let purpose = TrackingPurpose::NewBlur {
            style: TrackedBlur::with_default_style(),
        };
        let TrackingEvent::Finished { effect_id, .. } =
            add_analysis_to_project(&mut open_project, clip_id, &purpose, &request, &report)
                .unwrap()
        else {
            panic!("expected a finished event");
        };

        // Made longer, then trimmed at its start: it shows 3 s to 4 s of its
        // video, from 3 s on the timeline, none of which the blur analysed.
        // The engine lists the unsure end and those frames as one stretch,
        // but the band covers only the latter: its tooltip must not speak of
        // frames the tracker analysed.
        trim(&mut open_project, TrimEdge::End, 4);
        trim(&mut open_project, TrimEdge::Start, 3);
        assert_eq!(
            unsure_ranges_shown(&open_project.view(), clip_id, effect_id),
            vec![UnsureRangeView {
                start_ticks: Timestamp::from_whole_seconds(3).ticks(),
                end_ticks: Timestamp::from_whole_seconds(4).ticks(),
                confidence: ConfidenceView::Lost,
                frames_never_analysed: FramesNeverAnalysedView::All,
            }]
        );
    }

    fn has_a_blur(open_project: &OpenProject) -> bool {
        open_project
            .project()
            .timeline()
            .all_clips()
            .any(|(_, clip)| !clip.effects.is_empty())
    }

    fn prepared_new_blur(open_project: &OpenProject, clip_id: ClipId) -> PreparedTracking {
        prepare_region_tracking(
            open_project.project(),
            open_project.identity(),
            clip_id,
            Timestamp::from_milliseconds(500),
            region_at_left(300.0).into(),
            BlurShapeChoice::Ellipse,
            None,
        )
        .unwrap()
    }

    #[test]
    fn a_clip_cut_during_the_analysis_gets_no_blur() {
        let folder = tempfile::tempdir().unwrap();
        let (mut open_project, clip_id) = project_with_a_video(folder.path());
        let prepared = prepared_new_blur(&open_project, clip_id);
        let report = report_of(&prepared.request, |_| TrackingConfidence::Confident);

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
        let error = add_tracking_result(Some(&mut open_project), &prepared, &report).unwrap_err();
        assert_eq!(error.code, ErrorCode::TrackingClipChanged);
        assert!(error.to_string().contains("was cut or trimmed"), "{error}");
        assert!(!has_a_blur(&open_project));

        // The cut undone, the clip shows what was analysed again.
        open_project.undo().unwrap();
        let TrackingEvent::Finished { .. } =
            add_tracking_result(Some(&mut open_project), &prepared, &report).unwrap()
        else {
            panic!("expected a finished event");
        };
        assert!(has_a_blur(&open_project));
    }

    #[test]
    fn a_result_lands_only_on_the_opening_it_started_on() {
        let folder = tempfile::tempdir().unwrap();
        let (open_project, clip_id) = project_with_a_video(folder.path());
        let prepared = prepared_new_blur(&open_project, clip_id);
        let report = report_of(&prepared.request, |_| TrackingConfidence::Confident);
        let project_file = open_project.file_path().to_path_buf();
        drop(open_project);

        // No project open any more.
        let error = add_tracking_result(None, &prepared, &report).unwrap_err();
        assert_eq!(error.code, ErrorCode::TrackingProjectClosed);

        // The same file opened again is another opening, whose clip of the
        // same id may be another clip.
        let mut reopened = OpenProject::open(project_file, &|_| None).unwrap();
        let error = add_tracking_result(Some(&mut reopened), &prepared, &report).unwrap_err();
        assert_eq!(error.code, ErrorCode::TrackingProjectClosed);
        assert!(!has_a_blur(&reopened));
    }

    #[test]
    fn a_box_too_small_starts_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let (open_project, clip_id) = project_with_a_video(folder.path());
        let tiny = SourceRegion {
            left: 300.0,
            top: 200.0,
            width: 2.0,
            height: 2.0,
        };
        let error = prepare_region_tracking(
            open_project.project(),
            open_project.identity(),
            clip_id,
            Timestamp::from_milliseconds(500),
            tiny,
            BlurShapeChoice::Rectangle,
            None,
        )
        .unwrap_err();
        assert_ne!(error.code, ErrorCode::Internal, "{error}");
    }
}
