//! A clip's beat markers, as the interface edits them (decision record 0112).
//! Finding them runs in the background in each app (the desktop's
//! `beat_jobs.rs`); forgetting them is an edit like any other.

use kadr_core::commands::SetBeatMarkers;
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;

use super::EditOutcome;

/// Undo label of the step that forgets a clip's beats.
pub const REMOVE_BEATS_UNDO_LABEL: &str = "removeBeats";

/// Forgets a clip's beats, in one undo step (none when it has none).
///
/// # Errors
///
/// When the clip does not exist or has no sound.
pub fn remove_beats(session: &mut EditSession, clip_id: ClipId) -> Result<EditOutcome, EditError> {
    if session
        .project()
        .require_clip(clip_id)?
        .1
        .beat_markers
        .is_none()
    {
        return Ok(EditOutcome::default());
    }
    session.transaction(REMOVE_BEATS_UNDO_LABEL, |transaction| {
        transaction.execute(SetBeatMarkers::new(clip_id, None))?;
        Ok(EditOutcome::default())
    })
}
