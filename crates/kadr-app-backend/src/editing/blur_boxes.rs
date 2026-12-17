//! Changing a tracked blur by hand at one moment (decision record 0130):
//! placing its box on the frame under the playhead, removing that box, turning
//! the blur off or back on from there, and turning it off wherever the face
//! was lost.
//!
//! Every change is read from the project as it is when applied, at the frame
//! of the clip's file the playhead shows (in its handles too, where a
//! neighbour's transition shows it), and is one undo step.

use kadr_core::clip::{Clip, ClipContent};
use kadr_core::commands::ReplaceEffect;
use kadr_core::effect::{
    BlurOffStretch, EffectKind, HandPlacedBox, SourceDirection, SourceFrame, TrackedBlur,
    TrackingConfidence,
};
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::{ClipId, EffectId};
use kadr_core::project::Project;
use kadr_core::time::{FrameRate, Timestamp};
use kadr_engine::clip_geometry::clip_source_time_shown_at;
use kadr_engine::tracked_blur_ranges_to_check;

use super::EditOutcome;
use super::blur_settings::tracked_blur_of;
use crate::blur_overlay::SourceRegion;

/// The frame of a clip's file under the playhead.
struct MomentInFile {
    frame: SourceFrame,
    frame_rate: FrameRate,
    direction: SourceDirection,
}

/// The frame of clip `clip_id`'s file shown at `timeline_time`.
fn moment_in_file(
    project: &Project,
    clip_id: ClipId,
    timeline_time: Timestamp,
) -> Result<MomentInFile, EditError> {
    let (_, clip) = project.require_clip(clip_id)?;
    let source_time = clip_source_time_shown_at(project, clip_id, timeline_time)?
        .ok_or_else(|| outside(clip, timeline_time))?;
    let frame_rate = video_frame_rate_of(project, clip);
    let direction = match &clip.content {
        ClipContent::Media(segment) if segment.direction.is_reversed() => SourceDirection::Backward,
        _ => SourceDirection::Forward,
    };
    Ok(MomentInFile {
        frame: SourceFrame::showing(source_time, frame_rate),
        frame_rate,
        direction,
    })
}

fn outside(clip: &Clip, timeline_time: Timestamp) -> EditError {
    EditError::TimeOutsideClip {
        clip_id: clip.id,
        requested_time: timeline_time,
        clip_start: clip.timeline_start,
        clip_end: clip.timeline_end(),
    }
}

/// The frame rate of the video `clip` shows, the project's when its file gave
/// none.
fn video_frame_rate_of(project: &Project, clip: &Clip) -> FrameRate {
    clip.media_asset_id()
        .and_then(|media_asset_id| project.media_asset(media_asset_id))
        .and_then(|media| media.description.frame_rate)
        .unwrap_or(project.settings().frame_rate)
}

/// Replaces the blur with `changed` as one undo step named `label`.
fn replace_blur(
    session: &mut EditSession,
    clip_id: ClipId,
    effect_id: EffectId,
    changed: TrackedBlur,
    label: &str,
) -> Result<EditOutcome, EditError> {
    session.transaction(label, |transaction| {
        transaction.execute(ReplaceEffect::new(
            clip_id,
            effect_id,
            EffectKind::TrackedBlur(changed),
        ))?;
        Ok(EditOutcome::default())
    })
}

/// Places the blur's box at `region` (source pixels) on the frame shown at
/// `timeline_time`, replacing a box already placed there.
///
/// # Errors
///
/// When the blur does not exist, the clip does not show its file then, or the
/// region is empty or not finite.
pub fn place_blur_box(
    session: &mut EditSession,
    clip_id: ClipId,
    effect_id: EffectId,
    timeline_time: Timestamp,
    region: SourceRegion,
) -> Result<EditOutcome, EditError> {
    let project = session.project();
    let blur = tracked_blur_of(project, clip_id, effect_id)?;
    let moment = moment_in_file(project, clip_id, timeline_time)?;
    let changed = blur.with_hand_placed_box(
        HandPlacedBox {
            source_time: moment.frame.start,
            region: region.into(),
        },
        moment.frame_rate,
    );
    replace_blur(session, clip_id, effect_id, changed, "placeBlurBox")
}

/// Removes the box placed by hand on the frame shown at `timeline_time`; the
/// tracked path is shown there again. Nothing changes when there is none.
///
/// # Errors
///
/// When the blur does not exist or the clip does not show its file then.
pub fn remove_blur_box(
    session: &mut EditSession,
    clip_id: ClipId,
    effect_id: EffectId,
    timeline_time: Timestamp,
) -> Result<EditOutcome, EditError> {
    let project = session.project();
    let blur = tracked_blur_of(project, clip_id, effect_id)?;
    let moment = moment_in_file(project, clip_id, timeline_time)?;
    let changed = blur.without_hand_placed_box_on_frame_of(moment.frame.start, moment.frame_rate);
    if &changed == blur {
        return Ok(EditOutcome::default());
    }
    replace_blur(session, clip_id, effect_id, changed, "removeBlurBox")
}

/// Turns the blur off (`is_shown` false) or back on from the frame shown at
/// `timeline_time`, in the direction the clip plays, up to where it already
/// changes ([`TrackedBlur::shown_from`]).
///
/// # Errors
///
/// When the blur does not exist or the clip does not show its file then.
pub fn set_blur_shown_from(
    session: &mut EditSession,
    clip_id: ClipId,
    effect_id: EffectId,
    timeline_time: Timestamp,
    is_shown: bool,
) -> Result<EditOutcome, EditError> {
    let project = session.project();
    let blur = tracked_blur_of(project, clip_id, effect_id)?;
    let moment = moment_in_file(project, clip_id, timeline_time)?;
    let changed = blur.shown_from(moment.frame, is_shown, moment.direction);
    if &changed == blur {
        return Ok(EditOutcome::default());
    }
    let label = if is_shown {
        "showBlurFromHere"
    } else {
        "hideBlurFromHere"
    };
    replace_blur(session, clip_id, effect_id, changed, label)
}

/// Turns the blur off on every stretch to check where the face was lost
/// (frames never analysed included), as the interfaces list them.
///
/// # Errors
///
/// When the blur does not exist.
pub fn remove_blur_where_lost(
    session: &mut EditSession,
    clip_id: ClipId,
    effect_id: EffectId,
) -> Result<EditOutcome, EditError> {
    let project = session.project();
    let blur = tracked_blur_of(project, clip_id, effect_id)?;
    let (_, clip) = project.require_clip(clip_id)?;
    let frame_rate = video_frame_rate_of(project, clip);
    let lost: Vec<BlurOffStretch> = tracked_blur_ranges_to_check(project, clip_id, blur)
        .into_iter()
        .filter(|range| range.confidence == TrackingConfidence::Lost)
        .map(|range| BlurOffStretch {
            start_source_time: range.first_source_time,
            end_source_time: Some(SourceFrame::showing(range.last_source_time, frame_rate).end),
        })
        .collect();
    if lost.is_empty() {
        return Ok(EditOutcome::default());
    }
    let changed = blur.with_off_stretches_added(&lost);
    replace_blur(session, clip_id, effect_id, changed, "hideBlurWhereLost")
}
