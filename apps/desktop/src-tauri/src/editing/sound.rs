//! The sound basics (phase 8k): fades at a clip's edges, a video's sound
//! extracted to an audio track, and every track muted at once. Loudness
//! normalisation measures first, in the background: see
//! [`crate::loudness_jobs`].

use kadr_core::commands::{CreatedObjectsExt, ExtractClipSound, SetSoundFades, SetTracksMuted};
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::sound_fades::SoundFades;
use kadr_core::time::TimeSpan;
use serde::Deserialize;

use super::EditOutcome;

/// Undo label of a change to a clip's sound fades.
const SET_SOUND_FADES_UNDO_LABEL: &str = "setSoundFades";
/// Undo label of the extraction of a video's sound.
const EXTRACT_AUDIO_UNDO_LABEL: &str = "extractAudio";
/// Undo labels of "mute all" and "unmute all".
const MUTE_ALL_UNDO_LABEL: &str = "muteAllTracks";
const UNMUTE_ALL_UNDO_LABEL: &str = "unmuteAllTracks";

/// The fades that change; the others keep the length they have in the project
/// when the request is applied.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SoundFadeChanges {
    /// The fade-in's new length (0 removes it).
    pub fade_in_ticks: Option<u64>,
    /// The fade-out's new length (0 removes it).
    pub fade_out_ticks: Option<u64>,
}

/// Changes the fades of a clip's sound, as one undo step.
///
/// # Errors
///
/// When the clip does not exist, has no sound, or a fade is longer than the
/// engine allows.
pub fn set_sound_fades(
    session: &mut EditSession,
    clip_id: ClipId,
    changes: SoundFadeChanges,
) -> Result<EditOutcome, EditError> {
    let current = session.project().require_clip(clip_id)?.1.sound_fades;
    let fades = SoundFades {
        fade_in: changes
            .fade_in_ticks
            .map_or(current.fade_in, TimeSpan::from_ticks),
        fade_out: changes
            .fade_out_ticks
            .map_or(current.fade_out, TimeSpan::from_ticks),
    };
    if fades == current {
        return Ok(EditOutcome::default());
    }
    session.transaction(SET_SOUND_FADES_UNDO_LABEL, |transaction| {
        transaction.execute(SetSoundFades::new(clip_id, fades))?;
        Ok(EditOutcome::default())
    })
}

/// Moves a video's sound to an audio track (a new one if none is free there)
/// and silences the video, as one undo step. The new sound clip is the
/// created clip, for the interface to select.
///
/// # Errors
///
/// When the clip does not exist, is not a video with sound on a video track,
/// or is silent already (its sound extracted before).
pub fn extract_audio(session: &mut EditSession, clip_id: ClipId) -> Result<EditOutcome, EditError> {
    session.transaction(EXTRACT_AUDIO_UNDO_LABEL, |transaction| {
        let created = transaction.execute(ExtractClipSound::new(clip_id))?;
        Ok(EditOutcome {
            created_clip_ids: created.first_clip_id().into_iter().collect(),
            notices: Vec::new(),
        })
    })
}

/// Mutes or unmutes every track that plays sound, as one undo step. Changes
/// nothing (and adds no step) when they all are already.
///
/// # Errors
///
/// None in practice: the tracks are taken from the project itself.
pub fn set_all_tracks_muted(
    session: &mut EditSession,
    is_muted: bool,
) -> Result<EditOutcome, EditError> {
    let project = session.project();
    let track_ids: Vec<_> = project
        .track_ids_with_sound()
        .into_iter()
        .filter(|&track_id| {
            project
                .timeline()
                .track(track_id)
                .is_some_and(|track| track.is_muted != is_muted)
        })
        .collect();
    if track_ids.is_empty() {
        return Ok(EditOutcome::default());
    }
    let label = if is_muted {
        MUTE_ALL_UNDO_LABEL
    } else {
        UNMUTE_ALL_UNDO_LABEL
    };
    session.transaction(label, |transaction| {
        transaction.execute(SetTracksMuted::new(track_ids, is_muted))?;
        Ok(EditOutcome::default())
    })
}
