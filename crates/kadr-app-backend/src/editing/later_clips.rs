//! Keeping a phone's magnetic main track closed up when a change makes a clip
//! longer or shorter without moving its start: a new speed or speed curve
//! (decision record 0142). The later clips of its track follow its end, in the
//! same undo step: room is made before a clip grows (the track would otherwise
//! hold two clips at once, which is refused), and the gap is closed after it
//! shrinks. The computer's timeline leaves them where they are.

use kadr_core::commands::{EditCommand, InsertTimeInTrack, RemoveTimeFromTrack};
use kadr_core::error::EditError;
use kadr_core::history::Transaction;
use kadr_core::ids::ClipId;
use kadr_core::time::TimeRange;

/// Runs the command `make_command` makes (one that changes how long clip
/// `clip_id` lasts, its start staying) in `transaction`; when
/// `moves_later_clips`, the clips after it on its track move by as much as its
/// end does, and subtitle cues with them.
///
/// `make_command` is called twice when the later clips move: once to learn the
/// clip's new end on a copy of the project, once for the change itself.
///
/// # Errors
///
/// When the clip does not exist or the change is refused (the project is then
/// as it was before).
pub(super) fn execute_with_later_clips_following<Command>(
    transaction: &mut Transaction<'_>,
    clip_id: ClipId,
    moves_later_clips: bool,
    make_command: impl Fn() -> Command,
) -> Result<(), EditError>
where
    Command: EditCommand + 'static,
{
    if !moves_later_clips {
        transaction.execute(make_command())?;
        return Ok(());
    }
    let project = transaction.project();
    let (track, clip) = project.require_clip(clip_id)?;
    let track_id = track.id;
    let old_end = clip.timeline_end();
    let mut trial = project.clone();
    make_command().apply(&mut trial)?;
    let new_end = trial.require_clip(clip_id)?.1.timeline_end();
    if let Some(added) = new_end.span_since(old_end).filter(|span| !span.is_zero()) {
        transaction.execute(InsertTimeInTrack::new(track_id, old_end, added))?;
        transaction.execute(make_command())?;
    } else {
        transaction.execute(make_command())?;
        if let Some(removed) = TimeRange::new(new_end, old_end) {
            transaction.execute(RemoveTimeFromTrack::new(track_id, removed))?;
        }
    }
    Ok(())
}
