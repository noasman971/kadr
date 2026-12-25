//! Overlays on the phone: a video or a photo laid over the main one (decision
//! record 0157).
//!
//! An overlay is an ordinary clip on a video track above the main one, drawn at
//! half the size it would fill the picture with. Nothing new is stored: the
//! computer shows and edits the same clip on the same track.
//!
//! - The **main track** is the bottom video track, as everywhere on the phone.
//! - A **titles track** is one the titles are put on ([`TITLES_TRACK_NAME`]), or
//!   one that holds texts only. Overlays never go there, and go *under* the
//!   lowest one: a title is read over what an overlay shows.
//! - Every other video track above the main one can hold overlays.
//!
//! Nothing here puts an overlay past the end of the main video, which would then
//! go on over black: it is cut there, or brought back to end with it. An edge
//! pulled by hand and a slower speed still can go past it.
//!
//! A track made for an overlay goes away with its last clip, in the same undo
//! step, or the phone's timeline would keep an empty lane.

use kadr_core::animation::Keyframe;
use kadr_core::clip::{AnimatableProperty, Clip, ClipContent};
use kadr_core::commands::{
    AddClip, AddTrack, ClipEdge, CreatedObjectsExt, DuplicateClip, EditCommand, InsertTimeInTrack,
    MoveClip, RemoveClip, RemoveTimeFromTrack, RemoveTrack, SetClipBackgroundFill,
    SetClipBlendMode, SetClipPropertyValue, SetClipSpeed, SetClipSpeedRamp, SetClipTransition,
    SetKeyframe, TrackPosition, TrimClip,
};
use kadr_core::compositing::BlendMode;
use kadr_core::error::EditError;
use kadr_core::history::{EditSession, Transaction};
use kadr_core::ids::{ClipId, MediaAssetId, TrackId};
use kadr_core::project::Project;
use kadr_core::speed_ramp::SpeedRampPreset;
use kadr_core::time::{TimeRange, TimeSpan, Timestamp};
use kadr_core::timeline::{Track, TrackKind};
use kadr_engine::FramesNeverAnalysedByBlur;

use super::clip_settings::{reset_picture_to_size, speed_from_multiplier};
use super::cut_transitions::{clip_touching_end, is_main_track, remove_entry_if_any};
use super::time_settings::SpeedPresetChoice;
use super::titles::TITLES_TRACK_NAME;
use super::transitions::outcome_of_change;
use super::{EditNotice, EditOutcome, missing_created_object, track_end};

/// The size of a new overlay, 1 filling the picture as the main video does.
const OVERLAY_SCALE: f32 = 0.5;
/// What must stay of an overlay for it to be cut where the main video ends.
const SHORTEST_OVERLAY_CUT_WITH_THE_VIDEO: TimeSpan = TimeSpan::from_whole_seconds(1);
/// How far a copy shown with its original is moved, as a part of the canvas's
/// width and height: both are then seen.
const SHIFT_OF_A_COPY: f32 = 0.05;
/// Turning a picture this much keeps it straight.
const QUARTER_TURN_IN_DEGREES: f32 = 90.0;

/// Whether every clip of `track` is a text, and there is at least one.
fn holds_texts_only(track: &Track) -> bool {
    !track.clips().is_empty()
        && track
            .clips()
            .iter()
            .all(|clip| matches!(clip.content, ClipContent::Text(_)))
}

/// Whether `track` is one of the titles' own.
fn is_titles_track(track: &Track) -> bool {
    track.kind == TrackKind::Video && (track.name == TITLES_TRACK_NAME || holds_texts_only(track))
}

/// Whether `track` can hold overlays: a video track above the main one that is
/// not the titles'. A hidden track is left alone: nothing put there would show.
fn takes_overlays(project: &Project, track: &Track) -> bool {
    track.kind == TrackKind::Video
        && !track.is_hidden
        && !is_titles_track(track)
        && !is_main_track(project, track)
}

/// Whether a clip shows a video or a photo, moving or frozen.
fn shows_a_file(clip: &Clip) -> bool {
    matches!(
        clip.content,
        ClipContent::Media(_) | ClipContent::FrozenFrame(_)
    )
}

/// Whether no clip of `track` shows between `start` and `end`.
fn is_free(track: &Track, start: Timestamp, end: Timestamp) -> bool {
    track
        .clips()
        .iter()
        .all(|clip| clip.timeline_end() <= start || end <= clip.timeline_start)
}

/// The track an overlay from `start` lasting `length` goes on: over every
/// overlay shown meanwhile and under the titles. The lowest free one does, so
/// that overlays following each other share a lane; none free, one is made.
fn overlay_track_for(
    transaction: &mut Transaction<'_>,
    start: Timestamp,
    length: TimeSpan,
) -> Result<TrackId, EditError> {
    let project = transaction.project();
    let tracks = project.timeline().tracks();
    let main_index = tracks
        .iter()
        .position(|track| is_main_track(project, track))
        .unwrap_or(0);
    let mut lowest_free = None;
    let mut index_above = main_index + 1;
    for (index, track) in tracks.iter().enumerate().skip(main_index + 1) {
        if is_titles_track(track) {
            break;
        }
        if !takes_overlays(project, track) {
            continue;
        }
        index_above = index + 1;
        if is_free(track, start, start + length) {
            lowest_free = lowest_free.or(Some(track.id));
        } else {
            // What is shown then would hide an overlay put under it.
            lowest_free = None;
        }
    }
    match lowest_free {
        Some(track_id) => Ok(track_id),
        None => transaction
            .execute(AddTrack::new(
                TrackKind::Video,
                TrackPosition::AtIndex(index_above),
            ))?
            .first_track_id()
            .ok_or_else(missing_created_object),
    }
}

/// Where the main video ends; `None` when nothing is on its track.
fn main_video_end(project: &Project) -> Option<Timestamp> {
    main_track_of(project)
        .map(Track::end)
        .filter(|end| *end > Timestamp::ZERO)
}

/// Whether enough of the main video is left after `time` for an overlay to be
/// cut where it ends.
fn has_room_after(main_end: Timestamp, time: Timestamp) -> bool {
    main_end
        .span_since(time)
        .is_some_and(|left| left >= SHORTEST_OVERLAY_CUT_WITH_THE_VIDEO)
}

/// Where a clip lasting `length` and wanted from `start` goes, and how long it
/// lasts there, to end with the main video at the latest: it comes earlier
/// rather than being cut, and one longer than the whole video lasts as long.
fn brought_within(
    main_end: Timestamp,
    start: Timestamp,
    length: TimeSpan,
) -> (Timestamp, TimeSpan) {
    let whole_video = main_end.span_since(Timestamp::ZERO).unwrap_or(length);
    let length = length.min(whole_video);
    let latest_start = main_end.checked_sub(length).unwrap_or(Timestamp::ZERO);
    (start.min(latest_start), length)
}

/// Where a file lasting `length` goes over the main video when it is added at
/// `start`, and how long it lasts there: cut where the main video ends, or
/// brought back to end with it when too little of it would stay.
fn place_of_new_overlay(
    project: &Project,
    start: Timestamp,
    length: TimeSpan,
) -> (Timestamp, TimeSpan) {
    let Some(main_end) = main_video_end(project) else {
        return (start, length);
    };
    match main_end.span_since(start) {
        Some(left) if has_room_after(main_end, start) => (start, length.min(left)),
        _ => brought_within(main_end, start, length),
    }
}

/// Where the file after the overlay `previous_id` goes, `first_id` being the first
/// of the files chosen together: right after it, or where the first one starts,
/// so on a lane above, when the main video is about to end.
///
/// # Errors
///
/// When one of the clips does not exist.
pub(super) fn start_after(
    project: &Project,
    first_id: ClipId,
    previous_id: ClipId,
) -> Result<Timestamp, EditError> {
    let previous_end = project.require_clip(previous_id)?.1.timeline_end();
    match main_video_end(project) {
        Some(main_end) if !has_room_after(main_end, previous_end) => {
            Ok(project.require_clip(first_id)?.1.timeline_start)
        }
        _ => Ok(previous_end),
    }
}

/// The main track, when the project has a video track.
fn main_track_of(project: &Project) -> Option<&Track> {
    project
        .timeline()
        .tracks()
        .iter()
        .find(|track| is_main_track(project, track))
}

/// Lays the file `media_id`, lasting `length`, over the main video from `start`
/// ([`place_of_new_overlay`]), centred at half its size, inside the transaction
/// that imported it.
///
/// # Errors
///
/// The engine's refusal, for example of a file without pictures.
pub(super) fn place_overlay(
    transaction: &mut Transaction<'_>,
    media_id: MediaAssetId,
    start: Timestamp,
    length: TimeSpan,
) -> Result<ClipId, EditError> {
    let (start, length) = place_of_new_overlay(transaction.project(), start, length);
    let track_id = overlay_track_for(transaction, start, length)?;
    let clip_id = transaction
        .execute(AddClip::media(
            track_id,
            media_id,
            Timestamp::ZERO,
            Timestamp::ZERO + length,
            start,
        ))?
        .first_clip_id()
        .ok_or_else(missing_created_object)?;
    transaction.execute(SetClipPropertyValue::new(
        clip_id,
        AnimatableProperty::Scale,
        OVERLAY_SCALE,
    ))?;
    Ok(clip_id)
}

/// Puts a clip on an overlay track from `start`, cutting its end when it lasts more
/// than `length`.
fn lay_over(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
    start: Timestamp,
    length: TimeSpan,
) -> Result<(), EditError> {
    let (_, clip) = transaction.project().require_clip(clip_id)?;
    if length < clip.timeline_duration() {
        let new_end = clip.timeline_start + length;
        transaction.execute(TrimClip::new(clip_id, ClipEdge::End, new_end))?;
    }
    let track_id = overlay_track_for(transaction, start, length)?;
    transaction.execute(MoveClip::to_track(clip_id, track_id, start))?;
    Ok(())
}

/// Moves a clip of the main track over the others, at the moment it is shown
/// at and half as big, and closes up the main track.
///
/// The main track closes as when the clip is deleted: the later clips come
/// earlier, the subtitles lose the same moments (said in a notice, as the clip
/// is still heard), and the pictures borrowed by the transitions beside it are
/// given back. A clip that would go on after what is left of the main video comes
/// back to end with it; one longer than that is cut there.
///
/// # Errors
///
/// When the clip does not exist, is not on the main track, or is alone there.
pub fn move_clip_to_overlay(
    session: &mut EditSession,
    clip_id: ClipId,
) -> Result<EditOutcome, EditError> {
    session.transaction("moveClipToOverlay", |transaction| {
        let never_analysed_before = FramesNeverAnalysedByBlur::of(transaction.project());
        check_can_leave_main_track(transaction.project(), clip_id)?;
        remove_transitions_around(transaction, clip_id)?;

        let (track, clip) = transaction.project().require_clip(clip_id)?;
        let main_track_id = track.id;
        let (start, length) = (clip.timeline_start, clip.timeline_duration());
        let (new_start, new_length) =
            brought_within(main_track_end_without(track, clip), start, length);
        lay_over(transaction, clip_id, new_start, new_length)?;
        let cue_count_before = subtitle_cue_count(transaction.project());
        if let Some(left_empty) = TimeRange::new(start, start + length) {
            transaction.execute(RemoveTimeFromTrack::new(main_track_id, left_empty))?;
        }
        // What fills the canvas around a clip would hide the video under it.
        transaction.execute(SetClipBackgroundFill::new(clip_id, None))?;
        multiply_size(transaction, clip_id, OVERLAY_SCALE)?;
        let mut outcome = outcome_of_change(&never_analysed_before, transaction.project());
        let cue_count = cue_count_before.saturating_sub(subtitle_cue_count(transaction.project()));
        if cue_count > 0 {
            outcome
                .notices
                .push(EditNotice::SubtitlesRemoved { cue_count });
        }
        Ok(outcome)
    })
}

/// How many subtitle cues the project has.
fn subtitle_cue_count(project: &Project) -> usize {
    project
        .timeline()
        .tracks()
        .iter()
        .filter(|track| track.kind == TrackKind::Subtitle)
        .map(|track| track.clips().len())
        .sum()
}

/// Where the main track would end once closed up without `clip`.
fn main_track_end_without(track: &Track, clip: &Clip) -> Timestamp {
    let length = clip.timeline_duration();
    track
        .clips()
        .iter()
        .filter(|other| other.id != clip.id)
        .map(|other| {
            let end = other.timeline_end();
            if other.timeline_start < clip.timeline_start {
                end
            } else {
                end.checked_sub(length).unwrap_or(Timestamp::ZERO)
            }
        })
        .max()
        .unwrap_or(Timestamp::ZERO)
}

/// Refuses a clip that is not a picture of the main track, or is alone there.
fn check_can_leave_main_track(project: &Project, clip_id: ClipId) -> Result<(), EditError> {
    let (track, clip) = project.require_clip(clip_id)?;
    let reason = if !is_main_track(project, track) || !shows_a_file(clip) {
        "it is not a video or a photo of the main video track"
    } else if track.clips().len() == 1 {
        "the main video track would be empty, with nothing to go over"
    } else {
        return Ok(());
    };
    Err(stays_on_its_track(clip_id, reason))
}

/// Removes the transitions at both edges of a clip of the main track, the clips
/// around it taking back the pictures they lent.
fn remove_transitions_around(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
) -> Result<(), EditError> {
    remove_entry_if_any(transaction, clip_id)?;
    let (track, clip) = transaction.project().require_clip(clip_id)?;
    if let Some(next_id) = clip_touching_end(track, clip).map(|next| next.id) {
        remove_entry_if_any(transaction, next_id)?;
    }
    remove_own_transitions(transaction, clip_id)
}

/// Removes the transitions a clip carries itself.
fn remove_own_transitions(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
) -> Result<(), EditError> {
    let (_, clip) = transaction.project().require_clip(clip_id)?;
    let edges = [
        (ClipEdge::Start, clip.entry_transition.is_some()),
        (ClipEdge::End, clip.exit_transition.is_some()),
    ];
    for (edge, _) in edges.into_iter().filter(|(_, is_set)| *is_set) {
        transaction.execute(SetClipTransition::new(clip_id, edge, None))?;
    }
    Ok(())
}

/// Puts an overlay into the main track, before `before_clip_id` (after the last
/// clip when `None`), filling the picture again. The later clips and the
/// subtitles make room for it, as for a file added there.
///
/// # Errors
///
/// When a clip does not exist, `clip_id` is no overlay, or `before_clip_id` is
/// not on the main track.
pub fn move_overlay_to_main(
    session: &mut EditSession,
    clip_id: ClipId,
    before_clip_id: Option<ClipId>,
) -> Result<EditOutcome, EditError> {
    session.transaction("moveOverlayToMain", |transaction| {
        let never_analysed_before = FramesNeverAnalysedByBlur::of(transaction.project());
        let overlay_track_id = check_is_overlay(transaction.project(), clip_id)?;
        let (main_track_id, start) = place_in_main_track(transaction.project(), before_clip_id)?;
        remove_own_transitions(transaction, clip_id)?;

        let (_, clip) = transaction.project().require_clip(clip_id)?;
        let length = clip.timeline_duration();
        transaction.execute(InsertTimeInTrack::new(main_track_id, start, length))?;
        transaction.execute(MoveClip::to_track(clip_id, main_track_id, start))?;
        remove_overlay_track_if_empty(transaction, overlay_track_id)?;
        fill_the_picture(transaction, clip_id)?;
        Ok(outcome_of_change(
            &never_analysed_before,
            transaction.project(),
        ))
    })
}

/// The track of an overlay; refuses the clips of the main track, the sounds, the
/// titles and the subtitles.
fn check_is_overlay(project: &Project, clip_id: ClipId) -> Result<TrackId, EditError> {
    let (track, clip) = project.require_clip(clip_id)?;
    if track.kind == TrackKind::Video && shows_a_file(clip) && !is_main_track(project, track) {
        Ok(track.id)
    } else {
        Err(stays_on_its_track(
            clip_id,
            "it is not a video or a photo over the main video",
        ))
    }
}

/// The main track, and where a clip put before `before_clip_id` starts on it.
fn place_in_main_track(
    project: &Project,
    before_clip_id: Option<ClipId>,
) -> Result<(TrackId, Timestamp), EditError> {
    let Some(before_clip_id) = before_clip_id else {
        // An overlay is above it, so there is one.
        let main_track = main_track_of(project).ok_or_else(missing_created_object)?;
        return Ok((main_track.id, track_end(project, main_track.id)));
    };
    let (track, clip) = project.require_clip(before_clip_id)?;
    if is_main_track(project, track) {
        Ok((track.id, clip.timeline_start))
    } else {
        Err(stays_on_its_track(
            before_clip_id,
            "it is not on the main video track",
        ))
    }
}

/// Brings a clip placed by hand back to filling the picture: in the middle, at
/// its full size, straight, and covering what is under it (nothing: blended with
/// black, some modes give black). A size that keyframes animate gets back what
/// going on top took from it; the other animated values stay as they are.
fn fill_the_picture(transaction: &mut Transaction<'_>, clip_id: ClipId) -> Result<(), EditError> {
    let nearest_quarter_turn =
        |degrees: f32| (degrees / QUARTER_TURN_IN_DEGREES).round() * QUARTER_TURN_IN_DEGREES;
    let (_, clip) = transaction.project().require_clip(clip_id)?;
    let has_animated_size = clip
        .animated_property(AnimatableProperty::Scale)
        .is_animated();
    if clip.blend_mode != BlendMode::Normal {
        transaction.execute(SetClipBlendMode::new(clip_id, BlendMode::Normal))?;
    }
    if has_animated_size {
        multiply_size(transaction, clip_id, 1.0 / OVERLAY_SCALE)?;
    } else {
        change_unless_animated(transaction, clip_id, AnimatableProperty::Scale, |_| 1.0)?;
    }
    change_unless_animated(transaction, clip_id, AnimatableProperty::PositionX, |_| 0.0)?;
    change_unless_animated(transaction, clip_id, AnimatableProperty::PositionY, |_| 0.0)?;
    change_unless_animated(
        transaction,
        clip_id,
        AnimatableProperty::Rotation,
        nearest_quarter_turn,
    )
}

/// Makes a clip `factor` times as big, at each keyframe of its size when it has
/// some: a zoom stays the same zoom.
fn multiply_size(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
    factor: f32,
) -> Result<(), EditError> {
    let property = AnimatableProperty::Scale;
    let (smallest, largest) = property.allowed_range();
    let multiplied = |scale: f32| (scale * factor).clamp(smallest, largest);
    let (_, clip) = transaction.project().require_clip(clip_id)?;
    let keyframes = clip.animated_property(property).keyframes().to_vec();
    for keyframe in keyframes {
        let value = multiplied(keyframe.value);
        let keyframe = Keyframe { value, ..keyframe };
        transaction.execute(SetKeyframe::new(clip_id, property, keyframe))?;
    }
    change_unless_animated(transaction, clip_id, property, multiplied)
}

/// Changes a value of a clip, unless keyframes animate it or it stays the same.
fn change_unless_animated(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
    property: AnimatableProperty,
    new_value: impl Fn(f32) -> f32,
) -> Result<(), EditError> {
    let (_, clip) = transaction.project().require_clip(clip_id)?;
    let value = clip.animated_property(property);
    let changed = new_value(value.constant_value);
    if value.is_animated() || changed == value.constant_value {
        return Ok(());
    }
    transaction.execute(SetClipPropertyValue::new(clip_id, property, changed))?;
    Ok(())
}

/// Copies an overlay right after itself, or, where another overlay is in the way,
/// on a lane above. A copy that would go on after the main video comes back to end
/// with it: shown with the original then, it is moved a little so that both are
/// seen.
///
/// # Errors
///
/// When the clip does not exist or is no overlay.
pub fn duplicate_overlay(
    session: &mut EditSession,
    clip_id: ClipId,
) -> Result<EditOutcome, EditError> {
    session.transaction("duplicateClips", |transaction| {
        check_is_overlay(transaction.project(), clip_id)?;
        let (_, original) = transaction.project().require_clip(clip_id)?;
        let original_end = original.timeline_end();
        let whole_length = original.timeline_duration();
        let (start, length) = match main_video_end(transaction.project()) {
            Some(main_end) => brought_within(main_end, original_end, whole_length),
            None => (original_end, whole_length),
        };
        let copy_id = transaction
            .execute(DuplicateClip::new(clip_id))?
            .first_clip_id()
            .ok_or_else(missing_created_object)?;
        let (_, copy) = transaction.project().require_clip(copy_id)?;
        if (copy.timeline_start, whole_length) != (start, length) {
            lay_over(transaction, copy_id, start, length)?;
        }
        if start < original_end {
            shift_picture(transaction, copy_id)?;
        }
        Ok(EditOutcome {
            created_clip_ids: vec![copy_id],
            notices: Vec::new(),
        })
    })
}

/// Moves a clip a little to the right and down, unless keyframes animate its place.
fn shift_picture(transaction: &mut Transaction<'_>, clip_id: ClipId) -> Result<(), EditError> {
    let canvas = transaction.project().settings().canvas_size;
    for (property, side) in [
        (AnimatableProperty::PositionX, canvas.width_in_pixels),
        (AnimatableProperty::PositionY, canvas.height_in_pixels),
    ] {
        let shift = side as f32 * SHIFT_OF_A_COPY;
        change_unless_animated(transaction, clip_id, property, |position| position + shift)?;
    }
    Ok(())
}

/// Puts an overlay's picture settings back as they were when it was added: in the
/// middle, at half its size, straight, opaque, uncropped and not mirrored. At the
/// full size a main clip goes back to, it would hide the video.
///
/// # Errors
///
/// When the clip does not exist or is no overlay.
pub fn reset_overlay_picture(
    session: &mut EditSession,
    clip_id: ClipId,
) -> Result<EditOutcome, EditError> {
    check_is_overlay(session.project(), clip_id)?;
    reset_picture_to_size(session, clip_id, OVERLAY_SCALE)
}

/// Changes an overlay's speed; one that would then run into the next overlay of
/// its lane goes to a lane above.
///
/// # Errors
///
/// When the clip does not exist, is no overlay, or is a freeze frame.
pub fn set_overlay_speed(
    session: &mut EditSession,
    clip_id: ClipId,
    multiplier: f64,
) -> Result<EditOutcome, EditError> {
    let speed = speed_from_multiplier(multiplier);
    session.transaction("changeSpeed", |transaction| {
        execute_finding_room(transaction, clip_id, || SetClipSpeed::new(clip_id, speed))
    })
}

/// Makes an overlay's speed follow a ready-made curve, or none (`None`: normal
/// speed again), finding room as [`set_overlay_speed`] does.
///
/// # Errors
///
/// As [`set_overlay_speed`].
pub fn set_overlay_speed_curve(
    session: &mut EditSession,
    clip_id: ClipId,
    preset: Option<SpeedPresetChoice>,
) -> Result<EditOutcome, EditError> {
    let shape = preset.map(|preset| SpeedRampPreset::from(preset).shape());
    session.transaction("changeSpeedCurve", |transaction| {
        execute_finding_room(transaction, clip_id, || {
            SetClipSpeedRamp::new(clip_id, shape.clone())
        })
    })
}

/// Runs the command `make_command` makes, which changes how long an overlay lasts,
/// its start staying. An overlay that would run into the next one of its lane
/// goes to a free lane above first: the engine would refuse it where it is.
fn execute_finding_room<Command>(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
    make_command: impl Fn() -> Command,
) -> Result<EditOutcome, EditError>
where
    Command: EditCommand + 'static,
{
    let track_id = check_is_overlay(transaction.project(), clip_id)?;
    let (_, clip) = transaction.project().require_clip(clip_id)?;
    let (start, old_end) = (clip.timeline_start, clip.timeline_end());
    let length = length_after(transaction.project(), clip_id, make_command())?;
    let track = transaction.project().require_track(track_id)?;
    if !is_free(track, old_end, start + length) {
        let free_track_id = overlay_track_for(transaction, start, length)?;
        transaction.execute(MoveClip::to_track(clip_id, free_track_id, start))?;
    }
    transaction.execute(make_command())?;
    Ok(EditOutcome::default())
}

/// How long a clip would last after `command`, tried on a copy of the project
/// where nothing is in its way.
fn length_after(
    project: &Project,
    clip_id: ClipId,
    mut command: impl EditCommand,
) -> Result<TimeSpan, EditError> {
    let start = project.require_clip(clip_id)?.1.timeline_start;
    let mut trial = project.clone();
    let empty_track_id = AddTrack::new(TrackKind::Video, TrackPosition::Top)
        .apply(&mut trial)?
        .first_track_id()
        .ok_or_else(missing_created_object)?;
    MoveClip::to_track(clip_id, empty_track_id, start).apply(&mut trial)?;
    command.apply(&mut trial)?;
    Ok(trial.require_clip(clip_id)?.1.timeline_duration())
}

/// Deletes an overlay, and its track with it when nothing else is there.
///
/// # Errors
///
/// When the clip does not exist or is no overlay.
pub fn remove_overlay(
    session: &mut EditSession,
    clip_id: ClipId,
) -> Result<EditOutcome, EditError> {
    session.transaction("removeClips", |transaction| {
        let track_id = check_is_overlay(transaction.project(), clip_id)?;
        transaction.execute(RemoveClip::new(clip_id))?;
        remove_overlay_track_if_empty(transaction, track_id)?;
        Ok(EditOutcome::default())
    })
}

/// Removes a track an overlay just left, if nothing else is there: the phone
/// has no way to remove an empty lane. The titles' track stays theirs.
fn remove_overlay_track_if_empty(
    transaction: &mut Transaction<'_>,
    track_id: TrackId,
) -> Result<(), EditError> {
    let project = transaction.project();
    let track = project.require_track(track_id)?;
    if track.clips().is_empty() && !is_titles_track(track) && !is_main_track(project, track) {
        transaction.execute(RemoveTrack::new(track_id))?;
    }
    Ok(())
}

fn stays_on_its_track(clip_id: ClipId, reason: &str) -> EditError {
    EditError::ClipStaysOnItsTrack {
        clip_id,
        reason: reason.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
    use kadr_core::project::ProjectSettings;
    use kadr_core::subtitle::TimedSubtitleCue;
    use kadr_core::time::FrameRate;
    use kadr_engine::preview::PreviewRenderer;
    use kadr_engine::{MediaBackend, MediaError, RendererPreference};
    use kadr_media::{
        AudioBuffer, AudioSegmentRequest, ExportSink, ExportSinkSettings, VideoFrame,
        VideoFrameSource,
    };

    use super::*;
    use crate::editing::{
        EditRequest, MediaPlacement, TitleStyle, apply_edit_request, import_and_place_media_files,
    };

    fn seconds(value: u64) -> Timestamp {
        Timestamp::from_whole_seconds(value)
    }

    fn file(name: &str, kind: MediaKind, duration: Option<u64>) -> MediaAssetDescription {
        MediaAssetDescription {
            file_path: format!("C:/media/{name}").into(),
            display_name: name.to_string(),
            kind,
            duration: duration.map(TimeSpan::from_whole_seconds),
            picture_size: Some(PictureSize {
                width_in_pixels: 1080,
                height_in_pixels: 1920,
            }),
            frame_rate: (kind == MediaKind::Video).then_some(FrameRate::FPS_25),
            audio_format: None,
        }
    }

    fn video(name: &str, duration: u64) -> MediaAssetDescription {
        file(name, MediaKind::Video, Some(duration))
    }

    fn photo(name: &str) -> MediaAssetDescription {
        file(name, MediaKind::Image, None)
    }

    /// A phone project: the main track filled clip after clip.
    struct Phone {
        session: EditSession,
        waits_for_a_format: bool,
    }

    impl Phone {
        fn new(main_videos: Vec<MediaAssetDescription>) -> Self {
            let session =
                EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
            let mut phone = Self {
                session,
                waits_for_a_format: false,
            };
            phone.place(main_videos, MediaPlacement::AtEndOfFirstTrack);
            phone
        }

        fn place(
            &mut self,
            files: Vec<MediaAssetDescription>,
            placement: MediaPlacement,
        ) -> Vec<ClipId> {
            import_and_place_media_files(
                &mut self.session,
                &mut self.waits_for_a_format,
                files,
                placement,
            )
            .unwrap()
            .created_clip_ids
        }

        fn lay_over(
            &mut self,
            files: Vec<MediaAssetDescription>,
            start_seconds: u64,
        ) -> Vec<ClipId> {
            let start_ticks = seconds(start_seconds).ticks();
            self.place(files, MediaPlacement::Overlay { start_ticks })
        }

        fn ask(&mut self, request: &EditRequest) -> Result<EditOutcome, EditError> {
            apply_edit_request(&mut self.session, &mut self.waits_for_a_format, request)
        }

        fn add_title(&mut self, start_seconds: u64) -> ClipId {
            let request = EditRequest::AddTitle {
                start_ticks: seconds(start_seconds).ticks(),
                text: "MMM".to_string(),
                style: TitleStyle::BigWord,
            };
            self.ask(&request).unwrap().created_clip_ids[0]
        }

        fn project(&self) -> &Project {
            self.session.project()
        }

        fn clip(&self, clip_id: ClipId) -> &Clip {
            self.project().require_clip(clip_id).unwrap().1
        }

        /// The place of a clip's track in the stack, 0 being the main track.
        fn level_of(&self, clip_id: ClipId) -> usize {
            let (track, _) = self.project().require_clip(clip_id).unwrap();
            let tracks = self.project().timeline().tracks();
            tracks
                .iter()
                .position(|other| other.id == track.id)
                .unwrap()
        }

        /// Start and end of a clip, in seconds.
        fn range(&self, clip_id: ClipId) -> (f64, f64) {
            let clip = self.clip(clip_id);
            (
                clip.timeline_start.as_seconds(),
                clip.timeline_end().as_seconds(),
            )
        }

        fn main_clips(&self) -> Vec<ClipId> {
            let clips = self.project().timeline().tracks()[0].clips();
            clips.iter().map(|clip| clip.id).collect()
        }

        fn value(&self, clip_id: ClipId, property: AnimatableProperty) -> f32 {
            self.clip(clip_id)
                .animated_property(property)
                .constant_value
        }

        fn undo(&mut self) {
            self.session.undo().unwrap();
        }
    }

    #[test]
    fn an_overlay_goes_just_above_the_main_video_and_under_the_titles() {
        let mut phone = Phone::new(vec![video("main.mp4", 20)]);
        let title = phone.add_title(0);
        phone.waits_for_a_format = true;
        let before = phone.project().clone();

        let overlay = phone.lay_over(vec![video("over.mp4", 4)], 2)[0];
        assert_eq!(phone.level_of(overlay), 1);
        assert_eq!(phone.level_of(title), 2);
        assert_eq!(phone.range(overlay), (2.0, 6.0));
        assert_eq!(phone.value(overlay, AnimatableProperty::Scale), 0.5);
        assert_eq!(phone.value(overlay, AnimatableProperty::PositionX), 0.0);
        assert_eq!(phone.session.next_undo_label(), Some("addOverlay"));
        // The project keeps its format, and goes on waiting for a main video.
        assert_eq!(phone.project().settings(), before.settings());
        assert!(phone.waits_for_a_format);

        // One undo takes the file, its track and the clip away.
        phone.undo();
        assert_eq!(phone.project(), &before);
    }

    #[test]
    fn overlays_shown_together_are_stacked_and_later_ones_share_a_track() {
        let mut phone = Phone::new(vec![video("main.mp4", 60)]);
        let first = phone.lay_over(vec![video("a.mp4", 4)], 0)[0];
        let over_it = phone.lay_over(vec![photo("b.jpg")], 1)[0];
        let later = phone.lay_over(vec![video("c.mp4", 4)], 10)[0];
        assert_eq!(phone.level_of(first), 1);
        assert_eq!(phone.level_of(over_it), 2);
        assert_eq!(phone.level_of(later), 1);

        // The lower track is free at 4 s, but the upper one shows a photo until
        // 6 s: a new overlay under it would be hidden.
        let over_the_photo = phone.lay_over(vec![video("d.mp4", 1)], 4)[0];
        assert_eq!(phone.level_of(over_the_photo), 3);

        // The titles stay above every overlay added since.
        let title = phone.add_title(20);
        let last = phone.lay_over(vec![video("e.mp4", 4)], 1)[0];
        assert!(phone.level_of(last) < phone.level_of(title));
    }

    #[test]
    fn several_files_follow_each_other_in_one_undo_step() {
        let mut phone = Phone::new(vec![video("main.mp4", 60)]);
        let before = phone.project().clone();
        let overlays = phone.lay_over(
            vec![video("a.mp4", 4), photo("b.jpg"), video("c.mp4", 3)],
            2,
        );
        let ranges: Vec<_> = overlays.iter().map(|id| phone.range(*id)).collect();
        assert_eq!(ranges, [(2.0, 6.0), (6.0, 11.0), (11.0, 14.0)]);
        assert!(overlays.iter().all(|id| phone.level_of(*id) == 1));
        phone.undo();
        assert_eq!(phone.project(), &before);
    }

    #[test]
    fn an_overlay_stops_with_the_main_video() {
        let mut phone = Phone::new(vec![video("main.mp4", 10)]);
        let cut = phone.lay_over(vec![video("a.mp4", 8)], 7)[0];
        assert_eq!(phone.range(cut), (7.0, 10.0));
        // Its other pictures are still there: the edge can be pulled out again.
        let pulled_out = EditRequest::TrimClip {
            clip_id: cut,
            edge: crate::editing::TrimEdge::End,
            time_ticks: seconds(15).ticks(),
        };
        phone.ask(&pulled_out).unwrap();
        assert_eq!(phone.range(cut), (7.0, 15.0));
        phone.undo();

        let exactly_one_second = phone.lay_over(vec![photo("b.jpg")], 9)[0];
        assert_eq!(phone.range(exactly_one_second), (9.0, 10.0));
        // A shorter file still fits whole with less than a second left.
        let start = Timestamp::from_milliseconds(9_500);
        let half_a_second = TimeSpan::from_milliseconds(500);
        let place = place_of_new_overlay(phone.project(), start, half_a_second);
        assert_eq!(place, (start, half_a_second));
    }

    #[test]
    fn an_overlay_added_at_the_end_comes_back_to_end_with_the_main_video() {
        // The playhead stays on the last frame once the video was watched.
        let mut phone = Phone::new(vec![video("main.mp4", 10)]);
        let last_frame = Timestamp::from_milliseconds(9_960);
        for start_ticks in [last_frame.ticks(), seconds(10).ticks(), seconds(60).ticks()] {
            let photo = vec![photo("a.jpg")];
            let photo = phone.place(photo, MediaPlacement::Overlay { start_ticks })[0];
            assert_eq!(phone.range(photo), (5.0, 10.0));
        }
        // One longer than the whole video lasts as long as it.
        let long = phone.lay_over(vec![video("b.mp4", 60)], 10)[0];
        assert_eq!(phone.range(long), (0.0, 10.0));
        assert_eq!(
            phone.project().timeline().duration(),
            TimeSpan::from_whole_seconds(10)
        );
    }

    #[test]
    fn files_the_main_video_has_no_room_for_start_again_on_a_lane_above() {
        let mut phone = Phone::new(vec![video("main.mp4", 10)]);
        let files = vec![
            video("a.mp4", 30),
            video("b.mp4", 30),
            photo("c.jpg"),
            photo("d.jpg"),
        ];
        let overlays = phone.lay_over(files, 1);
        let places: Vec<_> = overlays
            .iter()
            .map(|id| (phone.range(*id), phone.level_of(*id)))
            .collect();
        assert_eq!(
            places,
            [
                ((1.0, 10.0), 1),
                ((1.0, 10.0), 2),
                ((1.0, 6.0), 3),
                ((6.0, 10.0), 3),
            ]
        );
        assert_eq!(
            phone.project().timeline().duration(),
            TimeSpan::from_whole_seconds(10)
        );
    }

    #[test]
    fn a_track_mixing_titles_and_pictures_takes_overlays_but_never_the_titles_track() {
        let mut phone = Phone::new(vec![video("main.mp4", 60)]);
        let overlay = phone.lay_over(vec![photo("a.jpg")], 0)[0];
        let title = phone.add_title(0);
        // The computer moved a title onto the overlay's track.
        let overlay_track = phone.project().require_clip(overlay).unwrap().0.id;
        let mixed = EditRequest::MoveClip {
            clip_id: title,
            track_id: Some(overlay_track),
            start_ticks: seconds(10).ticks(),
        };
        phone.ask(&mixed).unwrap();

        // The empty *Titles* track stays the titles' own.
        let beside_it = phone.lay_over(vec![photo("b.jpg")], 20)[0];
        assert_eq!(phone.level_of(beside_it), 1);
        let over_the_text = phone.lay_over(vec![photo("c.jpg")], 11)[0];
        assert_eq!(phone.level_of(over_the_text), 2);
        let new_title = phone.add_title(11);
        assert_eq!(phone.level_of(new_title), 3);
        assert_eq!(phone.project().timeline().tracks().len(), 4);
    }

    #[test]
    fn a_deleted_overlay_takes_its_empty_track_with_it() {
        let mut phone = Phone::new(vec![video("main.mp4", 60)]);
        let overlays = phone.lay_over(vec![photo("a.jpg"), photo("b.jpg")], 0);
        let remove = |clip_id| EditRequest::RemoveOverlay { clip_id };
        phone.ask(&remove(overlays[0])).unwrap();
        assert_eq!(phone.project().timeline().tracks().len(), 2);

        let before = phone.project().clone();
        phone.ask(&remove(overlays[1])).unwrap();
        assert_eq!(phone.project().timeline().tracks().len(), 1);
        phone.undo();
        assert_eq!(phone.project(), &before);

        let main_clip = phone.main_clips()[0];
        let refused = phone.ask(&remove(main_clip)).unwrap_err();
        assert!(matches!(refused, EditError::ClipStaysOnItsTrack { .. }));
    }

    #[test]
    fn a_main_clip_moved_on_top_closes_up_the_main_track() {
        let mut phone = Phone::new(vec![
            video("a.mp4", 4),
            video("b.mp4", 3),
            video("c.mp4", 8),
        ]);
        let [first, moved, last] = phone.main_clips()[..] else {
            panic!("three clips");
        };
        let title = phone.add_title(8);
        let fill = kadr_core::compositing::BackgroundFill::default_blurred_copy();
        phone
            .session
            .execute(SetClipBackgroundFill::new(moved, Some(fill)))
            .unwrap();
        let before = phone.project().clone();

        phone
            .ask(&EditRequest::MoveClipToOverlay { clip_id: moved })
            .unwrap();
        assert_eq!(phone.main_clips(), [first, last]);
        assert_eq!(phone.range(last), (4.0, 12.0));
        assert_eq!(phone.range(moved), (4.0, 7.0));
        assert_eq!(phone.level_of(moved), 1);
        assert_eq!(phone.value(moved, AnimatableProperty::Scale), 0.5);
        assert_eq!(phone.clip(moved).background_fill, None);
        assert_eq!(phone.range(title), (8.0, 11.0), "titles stay in place");
        assert_eq!(phone.session.next_undo_label(), Some("moveClipToOverlay"));
        phone.undo();
        assert_eq!(phone.project(), &before);
    }

    #[test]
    fn the_last_main_clip_moved_on_top_ends_with_what_is_left() {
        let mut phone = Phone::new(vec![video("a.mp4", 4), video("b.mp4", 3)]);
        let last = phone.main_clips()[1];
        phone
            .ask(&EditRequest::MoveClipToOverlay { clip_id: last })
            .unwrap();
        assert_eq!(phone.range(last), (1.0, 4.0));

        let only_one = phone.main_clips()[0];
        let refused = phone
            .ask(&EditRequest::MoveClipToOverlay { clip_id: only_one })
            .unwrap_err();
        assert!(matches!(refused, EditError::ClipStaysOnItsTrack { .. }));

        // One longer than what is left is cut with it; its other pictures are
        // still there.
        let mut phone = Phone::new(vec![video("a.mp4", 2), video("b.mp4", 9)]);
        let last = phone.main_clips()[1];
        phone
            .ask(&EditRequest::MoveClipToOverlay { clip_id: last })
            .unwrap();
        assert_eq!(phone.range(last), (0.0, 2.0));
        let pulled_out = EditRequest::TrimClip {
            clip_id: last,
            edge: crate::editing::TrimEdge::End,
            time_ticks: seconds(9).ticks(),
        };
        phone.ask(&pulled_out).unwrap();
        assert_eq!(phone.range(last), (0.0, 9.0));
    }

    #[test]
    fn a_long_clip_in_the_middle_never_goes_on_after_the_video_left_under_it() {
        let mut phone = Phone::new(vec![
            video("a.mp4", 4),
            video("b.mp4", 20),
            video("c.mp4", 2),
        ]);
        let before = phone.project().clone();
        let middle = phone.main_clips()[1];
        let move_on_top = |clip_id| EditRequest::MoveClipToOverlay { clip_id };
        phone.ask(&move_on_top(middle)).unwrap();
        assert_eq!(phone.range(middle), (0.0, 6.0));
        assert_eq!(
            phone.project().timeline().duration(),
            TimeSpan::from_whole_seconds(6)
        );
        phone.undo();
        assert_eq!(phone.project(), &before);

        // One that fits comes back only as much as it must.
        let mut phone = Phone::new(vec![
            video("a.mp4", 4),
            video("b.mp4", 4),
            video("c.mp4", 2),
        ]);
        let middle = phone.main_clips()[1];
        phone.ask(&move_on_top(middle)).unwrap();
        assert_eq!(phone.range(middle), (2.0, 6.0));
    }

    #[test]
    fn a_clip_moved_on_top_gives_back_the_pictures_its_transitions_borrowed() {
        let mut phone = Phone::new(vec![
            video("a.mp4", 4),
            video("b.mp4", 4),
            video("c.mp4", 4),
        ]);
        let [first, moved, last] = phone.main_clips()[..] else {
            panic!("three clips");
        };
        for clip_id in [moved, last] {
            let transition: EditRequest = serde_json::from_value(serde_json::json!({
                "type": "setTransitionAtCut",
                "clipId": clip_id,
                "edge": "start",
                "changes": { "kind": "fade", "durationTicks": TimeSpan::from_whole_seconds(1).ticks() },
            }))
            .unwrap();
            phone.ask(&transition).unwrap();
        }
        assert!(!phone.clip(first).lent_to_transition.is_zero());
        assert!(!phone.clip(moved).lent_to_transition.is_zero());
        let before = phone.project().clone();

        phone
            .ask(&EditRequest::MoveClipToOverlay { clip_id: moved })
            .unwrap();
        for clip_id in [first, moved, last] {
            let clip = phone.clip(clip_id);
            assert!(clip.lent_to_transition.is_zero());
            assert!(clip.entry_transition.is_none() && clip.exit_transition.is_none());
        }
        assert_eq!(phone.range(first), (0.0, 4.0));
        assert_eq!(phone.range(moved), (4.0, 8.0));
        assert_eq!(phone.range(last), (4.0, 8.0));
        phone.undo();
        assert_eq!(phone.project(), &before);
    }

    #[test]
    fn subtitles_follow_the_main_track_when_clips_leave_it_and_come_back() {
        let mut phone = Phone::new(vec![
            video("a.mp4", 4),
            video("b.mp4", 4),
            video("c.mp4", 4),
        ]);
        let moved = phone.main_clips()[1];
        phone
            .session
            .execute(kadr_core::commands::AddTrack::new(
                TrackKind::Subtitle,
                TrackPosition::Top,
            ))
            .unwrap();
        let subtitles = phone.project().timeline().tracks()[1].id;
        let cue = |from: u64, to: u64, text: &str| TimedSubtitleCue {
            start: seconds(from),
            end: seconds(to),
            text: text.to_string(),
        };
        phone
            .session
            .execute(kadr_core::commands::AddSubtitleCues::new(
                subtitles,
                vec![cue(5, 6, "said in b"), cue(9, 10, "said in c")],
            ))
            .unwrap();
        let cue_starts = |phone: &Phone| -> Vec<f64> {
            let track = phone.project().require_track(subtitles).unwrap();
            let clips = track.clips().iter();
            clips.map(|clip| clip.timeline_start.as_seconds()).collect()
        };

        let outcome = phone
            .ask(&EditRequest::MoveClipToOverlay { clip_id: moved })
            .unwrap();
        assert_eq!(cue_starts(&phone), [5.0], "as when the clip is deleted");
        // The clip is still heard: the user is told that its words went.
        let notices = serde_json::to_value(&outcome.notices).unwrap();
        let told = serde_json::json!([{ "type": "subtitlesRemoved", "cueCount": 1 }]);
        assert_eq!(notices, told);
        let into_the_video = EditRequest::MoveOverlayToMain {
            clip_id: moved,
            before_clip_id: Some(phone.main_clips()[1]),
        };
        phone.ask(&into_the_video).unwrap();
        assert_eq!(cue_starts(&phone), [9.0]);

        // Nothing is said in it: nothing to tell.
        let outcome = phone
            .ask(&EditRequest::MoveClipToOverlay { clip_id: moved })
            .unwrap();
        assert_eq!(outcome.notices, []);
    }

    #[test]
    fn an_overlay_put_into_the_video_opens_its_place_and_fills_the_picture() {
        let mut phone = Phone::new(vec![video("a.mp4", 4), video("b.mp4", 4)]);
        let overlay = phone.lay_over(vec![photo("over.jpg")], 1)[0];
        for (property, value) in [
            (AnimatableProperty::PositionX, 300.0),
            (AnimatableProperty::PositionY, -200.0),
            (AnimatableProperty::Rotation, 97.0),
        ] {
            phone
                .session
                .execute(SetClipPropertyValue::new(overlay, property, value))
                .unwrap();
        }
        phone
            .session
            .execute(SetClipBlendMode::new(overlay, BlendMode::Multiply))
            .unwrap();
        let before = phone.project().clone();
        let [first, second] = phone.main_clips()[..] else {
            panic!("two clips");
        };

        phone
            .ask(&EditRequest::MoveOverlayToMain {
                clip_id: overlay,
                before_clip_id: Some(second),
            })
            .unwrap();
        assert_eq!(phone.main_clips(), [first, overlay, second]);
        assert_eq!(phone.range(overlay), (4.0, 9.0));
        assert_eq!(phone.range(second), (9.0, 13.0));
        assert_eq!(phone.value(overlay, AnimatableProperty::Scale), 1.0);
        assert_eq!(phone.value(overlay, AnimatableProperty::PositionX), 0.0);
        assert_eq!(phone.value(overlay, AnimatableProperty::PositionY), 0.0);
        assert_eq!(phone.value(overlay, AnimatableProperty::Rotation), 90.0);
        // Nothing is under it any more: multiplied by black, it would be black.
        assert_eq!(phone.clip(overlay).blend_mode, BlendMode::Normal);
        assert_eq!(phone.project().timeline().tracks().len(), 1);
        phone.undo();
        assert_eq!(phone.project(), &before);

        // After the last clip.
        phone
            .ask(&EditRequest::MoveOverlayToMain {
                clip_id: overlay,
                before_clip_id: None,
            })
            .unwrap();
        assert_eq!(phone.range(overlay), (8.0, 13.0));
    }

    #[test]
    fn a_zoom_made_with_keyframes_is_the_same_zoom_half_as_big() {
        let mut phone = Phone::new(vec![video("a.mp4", 4), video("b.mp4", 4)]);
        let [moved, other] = phone.main_clips()[..] else {
            panic!("two clips");
        };
        for (second, value) in [(0, 1.0), (3, 1.5)] {
            let keyframe = Keyframe {
                time_offset: TimeSpan::from_whole_seconds(second),
                value,
                interpolation_to_next: kadr_core::animation::Interpolation::EaseIn,
            };
            let property = AnimatableProperty::Scale;
            phone
                .session
                .execute(SetKeyframe::new(moved, property, keyframe))
                .unwrap();
        }
        let size = phone.clip(moved).transform.scale_factor.clone();
        let sizes = |phone: &Phone| -> Vec<f32> {
            let keyframes = phone.clip(moved).transform.scale_factor.keyframes();
            keyframes.iter().map(|keyframe| keyframe.value).collect()
        };

        phone
            .ask(&EditRequest::MoveClipToOverlay { clip_id: moved })
            .unwrap();
        assert_eq!(sizes(&phone), [0.5, 0.75]);
        phone
            .ask(&EditRequest::MoveOverlayToMain {
                clip_id: moved,
                before_clip_id: Some(other),
            })
            .unwrap();
        assert_eq!(phone.clip(moved).transform.scale_factor, size);
    }

    #[test]
    fn a_slower_overlay_goes_above_the_next_one_it_would_run_into() {
        let mut phone = Phone::new(vec![video("main.mp4", 60)]);
        let overlays = phone.lay_over(vec![video("a.mp4", 4), video("b.mp4", 4)], 0);
        let before = phone.project().clone();
        let speed = |clip_id, speed| EditRequest::SetOverlaySpeed { clip_id, speed };

        phone.ask(&speed(overlays[0], 0.5)).unwrap();
        assert_eq!(phone.range(overlays[0]), (0.0, 8.0));
        assert_eq!(phone.level_of(overlays[0]), 2);
        assert_eq!(phone.range(overlays[1]), (4.0, 8.0));
        assert_eq!(phone.level_of(overlays[1]), 1);
        assert_eq!(phone.session.next_undo_label(), Some("changeSpeed"));
        phone.undo();
        assert_eq!(phone.project(), &before);

        // With room, or shorter, it stays on its lane.
        phone.ask(&speed(overlays[0], 2.0)).unwrap();
        assert_eq!(
            (phone.range(overlays[0]), phone.level_of(overlays[0])),
            ((0.0, 2.0), 1)
        );
        phone.ask(&speed(overlays[1], 0.5)).unwrap();
        assert_eq!(
            (phone.range(overlays[1]), phone.level_of(overlays[1])),
            ((4.0, 12.0), 1)
        );
    }

    #[test]
    fn a_ready_made_speed_curve_finds_room_too() {
        let mut phone = Phone::new(vec![video("main.mp4", 60)]);
        let overlays = phone.lay_over(vec![video("a.mp4", 4), video("b.mp4", 4)], 0);
        let curve = |preset| EditRequest::SetOverlaySpeedCurve {
            clip_id: overlays[0],
            preset,
        };
        // Its slow part makes the clip longer.
        phone.ask(&curve(Some(SpeedPresetChoice::Bullet))).unwrap();
        assert!(
            phone.range(overlays[0]).1 > 4.0,
            "{:?}",
            phone.range(overlays[0])
        );
        assert_eq!(phone.level_of(overlays[0]), 2);
        phone.ask(&curve(None)).unwrap();
        assert_eq!(phone.range(overlays[0]), (0.0, 4.0));

        // A main clip has its own request, which moves the later ones.
        let before = phone.project().clone();
        let main_clip = EditRequest::SetOverlaySpeed {
            clip_id: phone.main_clips()[0],
            speed: 2.0,
        };
        assert!(phone.ask(&main_clip).is_err());
        assert_eq!(phone.project(), &before);
    }

    #[test]
    fn a_copy_of_an_overlay_stays_over_the_main_video() {
        let mut phone = Phone::new(vec![video("main.mp4", 10)]);
        let copy_of = |phone: &mut Phone, clip_id| {
            let request = EditRequest::DuplicateOverlay { clip_id };
            phone.ask(&request).unwrap().created_clip_ids[0]
        };
        // With room after it: right after it, on its lane.
        let short = phone.lay_over(vec![video("a.mp4", 2)], 0)[0];
        let after = copy_of(&mut phone, short);
        assert_eq!((phone.range(after), phone.level_of(after)), ((2.0, 4.0), 1));
        assert_eq!(phone.value(after, AnimatableProperty::PositionX), 0.0);
        // Another overlay there: the same moment, on a lane above.
        let above = copy_of(&mut phone, short);
        assert_eq!((phone.range(above), phone.level_of(above)), ((2.0, 4.0), 2));

        // Cut where the video ends: the copy ends there too, both being seen.
        let last = phone.lay_over(vec![video("b.mp4", 20)], 6)[0];
        let before = phone.project().clone();
        let copy = copy_of(&mut phone, last);
        assert_eq!((phone.range(copy), phone.level_of(copy)), ((6.0, 10.0), 2));
        assert_eq!(phone.value(copy, AnimatableProperty::PositionX), 96.0);
        assert_eq!(phone.value(copy, AnimatableProperty::PositionY), 54.0);
        assert_eq!(phone.value(copy, AnimatableProperty::Scale), 0.5);
        phone.undo();
        assert_eq!(phone.project(), &before);
    }

    #[test]
    fn a_reset_overlay_goes_back_to_half_its_size() {
        let mut phone = Phone::new(vec![video("main.mp4", 10)]);
        let overlay = phone.lay_over(vec![photo("a.jpg")], 0)[0];
        for (property, value) in [
            (AnimatableProperty::Scale, 0.8),
            (AnimatableProperty::PositionX, 40.0),
        ] {
            phone
                .session
                .execute(SetClipPropertyValue::new(overlay, property, value))
                .unwrap();
        }
        let reset = |clip_id| EditRequest::ResetOverlayPicture { clip_id };
        phone.ask(&reset(overlay)).unwrap();
        assert_eq!(phone.value(overlay, AnimatableProperty::Scale), 0.5);
        assert_eq!(phone.value(overlay, AnimatableProperty::PositionX), 0.0);
        assert_eq!(phone.session.next_undo_label(), Some("resetPicture"));
        let main_clip = phone.main_clips()[0];
        assert!(phone.ask(&reset(main_clip)).is_err());
    }

    #[test]
    fn titles_and_main_clips_are_no_overlays() {
        let mut phone = Phone::new(vec![video("a.mp4", 4), video("b.mp4", 4)]);
        let title = phone.add_title(0);
        let [first, second] = phone.main_clips()[..] else {
            panic!("two clips");
        };
        for request in [
            EditRequest::MoveOverlayToMain {
                clip_id: title,
                before_clip_id: None,
            },
            EditRequest::MoveOverlayToMain {
                clip_id: first,
                before_clip_id: Some(second),
            },
            EditRequest::MoveClipToOverlay { clip_id: title },
        ] {
            let before = phone.project().clone();
            let refused = phone.ask(&request).unwrap_err();
            assert!(matches!(refused, EditError::ClipStaysOnItsTrack { .. }));
            assert_eq!(phone.project(), &before);
        }
    }

    /// Files of one flat colour each: red for `over.mp4`, blue for the others.
    struct FlatPictures;

    struct FlatPicture(image::Rgba<u8>);

    impl VideoFrameSource for FlatPicture {
        fn frame_at(&mut self, _: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
            let picture = image::RgbaImage::from_pixel(1080, 1920, self.0);
            Ok(Arc::new(VideoFrame::Rgba(picture)))
        }
    }

    impl MediaBackend for FlatPictures {
        fn probe(&self, _: &Path) -> Result<MediaAssetDescription, MediaError> {
            unreachable!("the files are described by hand")
        }

        fn open_video_source(&self, path: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            let is_overlay = path.ends_with("over.mp4");
            let color = if is_overlay {
                [220, 20, 20, 255]
            } else {
                [20, 20, 220, 255]
            };
            Ok(Box::new(FlatPicture(image::Rgba(color))))
        }

        fn decode_audio_segment(&self, _: &AudioSegmentRequest) -> Result<AudioBuffer, MediaError> {
            unreachable!("no sound is asked for")
        }

        fn create_export_sink(
            &self,
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            unreachable!("nothing is written")
        }
    }

    #[test]
    fn a_frame_shows_the_overlay_over_the_video_and_the_title_over_both() {
        let mut phone = Phone::new(vec![video("main.mp4", 10)]);
        phone.add_title(0);
        phone.lay_over(vec![video("over.mp4", 4)], 0);

        // The preview and the exports draw their frames with the same composer.
        let canvas = phone.project().settings().canvas_size;
        let picture = PreviewRenderer::new(RendererPreference::CpuOnly)
            .unwrap()
            .render_frame(phone.project(), &FlatPictures, seconds(1), canvas)
            .unwrap()
            .to_rgba();
        let is_red = |x, y| {
            let [red, _, blue, _] = picture.get_pixel(x, y).0;
            red > 150 && blue < 100
        };
        let is_blue = |x, y| {
            let [red, _, blue, _] = picture.get_pixel(x, y).0;
            blue > 150 && red < 100
        };

        // The 1080 × 1920 pictures fill the height of the 1920 × 1080 canvas: 608
        // pixels wide in the middle for the main one, half as much for the overlay.
        let (middle_x, middle_y) = (canvas.width_in_pixels / 2, canvas.height_in_pixels / 2);
        assert!(is_blue(middle_x, 100), "the main video above the overlay");
        assert!(is_blue(middle_x - 250, 300), "the main video beside it");
        assert!(is_red(middle_x, middle_y - 240), "the overlay's top");
        assert!(is_red(middle_x, middle_y + 240), "the overlay's bottom");
        let white_pixels_in_the_middle = (middle_x - 150..middle_x + 150)
            .filter(|x| {
                picture
                    .get_pixel(*x, middle_y)
                    .0
                    .iter()
                    .all(|value| *value > 230)
            })
            .count();
        assert!(white_pixels_in_the_middle > 20, "the title on the overlay");
    }
}
