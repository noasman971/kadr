//! The clip operations of phase 8m: duplicating clips, making a clip show
//! another media, freezing a picture, mirroring, and deleting clips while
//! closing the gaps they leave. Each function is one undo step.

use kadr_core::commands::{
    CreatedObject, DuplicateClip, FreezeFrame, MediaReplacement, RemoveClip,
    RemoveClipsAndCloseGaps, ReplaceClipMedia, SetClipFlip,
};
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::{ClipId, MediaAssetId};
use kadr_core::time::{TimeSpan, Timestamp};

use super::{EditNotice, EditOutcome};

/// Copies clips, each with everything it has, on its own track right after
/// itself (or at the first free place after it). Returns the copies, which the
/// interface selects.
///
/// # Errors
///
/// When a clip does not exist; nothing is copied then.
pub fn duplicate_clips(
    session: &mut EditSession,
    clip_ids: &[ClipId],
) -> Result<EditOutcome, EditError> {
    // In timeline order, so that copies of neighbours land one after the other.
    let mut ordered: Vec<(Timestamp, ClipId)> = clip_ids
        .iter()
        .map(|clip_id| {
            session
                .project()
                .require_clip(*clip_id)
                .map(|(_, clip)| (clip.timeline_start, *clip_id))
        })
        .collect::<Result<_, _>>()?;
    ordered.sort();
    ordered.dedup();
    session.transaction("duplicateClips", |transaction| {
        let mut created_clip_ids = Vec::new();
        for (_, clip_id) in ordered {
            for created in transaction.execute(DuplicateClip::new(clip_id))? {
                if let CreatedObject::Clip(copy_id) = created {
                    created_clip_ids.push(copy_id);
                }
            }
        }
        Ok(EditOutcome {
            created_clip_ids,
            notices: Vec::new(),
        })
    })
}

/// Makes clip `clip_id` show `media_id` from its beginning, keeping its place
/// and settings (decision record 0096). Tells the user what was removed and
/// whether the clip got shorter.
///
/// # Errors
///
/// When the clip or the media does not exist, the clip is a title, a subtitle
/// or a freeze frame, it already shows that media, or the media does not fit
/// the clip's track.
pub fn replace_clip_media(
    session: &mut EditSession,
    clip_id: ClipId,
    media_id: MediaAssetId,
) -> Result<EditOutcome, EditError> {
    let replacement =
        MediaReplacement::plan(session.project(), clip_id, media_id, Timestamp::ZERO)?;
    session.transaction("replaceClipMedia", |transaction| {
        transaction.execute(ReplaceClipMedia::new(clip_id, media_id))?;
        Ok(())
    })?;
    let removed_effect_count = replacement.removed_effects.len();
    let was_shortened = replacement.shortened_from.is_some();
    let notices = if removed_effect_count > 0 || was_shortened {
        vec![EditNotice::MediaReplaced {
            removed_effect_count,
            was_shortened,
        }]
    } else {
        Vec::new()
    };
    Ok(EditOutcome {
        created_clip_ids: Vec::new(),
        notices,
    })
}

/// Holds the picture video clip `clip_id` shows at `time` (inside it, or its
/// end for its last picture) for `duration`, pushing the rest of its track
/// later (decision record 0097). Returns the freeze frame, which the interface
/// selects.
///
/// # Errors
///
/// When the clip does not exist, is not a video on a video track, or does not
/// show `time`.
pub fn freeze_frame(
    session: &mut EditSession,
    clip_id: ClipId,
    time: Timestamp,
    duration: TimeSpan,
) -> Result<EditOutcome, EditError> {
    session.transaction("freezeFrame", |transaction| {
        let created = transaction.execute(FreezeFrame::new(clip_id, time, duration))?;
        let still = created.into_iter().find_map(|object| match object {
            CreatedObject::Clip(still_id) => Some(still_id),
            _ => None,
        });
        Ok(EditOutcome {
            created_clip_ids: still.into_iter().collect(),
            notices: Vec::new(),
        })
    })
}

/// Mirrors a clip's picture (decision record 0098): the sides given change,
/// the other keeps the value it has in the project when the request is
/// applied.
///
/// # Errors
///
/// When the clip does not exist.
pub fn set_clip_flip(
    session: &mut EditSession,
    clip_id: ClipId,
    horizontally: Option<bool>,
    vertically: Option<bool>,
) -> Result<EditOutcome, EditError> {
    let mut flip = SetClipFlip::new(clip_id);
    if let Some(is_flipped) = horizontally {
        flip = flip.horizontally(is_flipped);
    }
    if let Some(is_flipped) = vertically {
        flip = flip.vertically(is_flipped);
    }
    session.transaction("flipClip", |transaction| {
        transaction.execute(flip)?;
        Ok(EditOutcome::default())
    })
}

/// Deletes clips. With `closes_gaps` (Shift+Delete), the later clips of their
/// tracks move earlier to close the gaps they leave, and subtitle cues lose the
/// same moments (decision record 0099); otherwise the gaps stay.
///
/// # Errors
///
/// When a clip does not exist; nothing is deleted then.
pub fn remove_clips(
    session: &mut EditSession,
    clip_ids: &[ClipId],
    closes_gaps: bool,
) -> Result<EditOutcome, EditError> {
    if closes_gaps {
        return session.transaction("removeClipsAndCloseGaps", |transaction| {
            transaction.execute(RemoveClipsAndCloseGaps::new(clip_ids.to_vec()))?;
            Ok(EditOutcome::default())
        });
    }
    session.transaction("removeClips", |transaction| {
        for clip_id in clip_ids {
            transaction.execute(RemoveClip::new(*clip_id))?;
        }
        Ok(EditOutcome::default())
    })
}
