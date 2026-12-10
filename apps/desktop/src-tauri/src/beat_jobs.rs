//! Finding a clip's beats in the background, for the Sound inspector's
//! "Detect beats" button (decision record 0112).
//!
//! The clip's sound is analysed from a snapshot of the project, so the window
//! stays usable meanwhile. The beats are then stored on the clip in one undo
//! step, only if the same opening of the project is still open and the clip
//! still plays the same file: beats are kept by the file's moments, so a clip
//! moved, trimmed, cut or sped up meanwhile still takes them, but another
//! project's clip of the same id does not. Only the latest analysis matters: a
//! newer one, or the project closing, stops the running one after its current
//! 30 s of sound.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kadr_core::beat_markers::BeatMarkers;
use kadr_core::commands::SetBeatMarkers;
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::project::Project;
use kadr_engine::beat_analysis::BeatAnalysisRequest;
use kadr_media::MediaBackend;

use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::editing::EditOutcome;

/// Undo label of the step that stores a clip's beats.
pub const DETECT_BEATS_UNDO_LABEL: &str = "detectBeats";
/// Undo label of the step that forgets them.
pub const REMOVE_BEATS_UNDO_LABEL: &str = "removeBeats";

/// The beat analyses started, so that a newer one stops an older one.
#[derive(Debug, Default)]
pub struct BeatAnalyses {
    latest_analysis_number: Arc<AtomicU64>,
}

impl BeatAnalyses {
    /// A ticket for a new analysis; every earlier analysis stops.
    pub fn start_new(&self) -> BeatTicket {
        let number = self.latest_analysis_number.fetch_add(1, Ordering::SeqCst) + 1;
        BeatTicket {
            number,
            latest_analysis_number: Arc::clone(&self.latest_analysis_number),
        }
    }

    /// Stops every analysis (the project is closing, or the user stopped it).
    pub fn stop_all(&self) {
        self.latest_analysis_number.fetch_add(1, Ordering::SeqCst);
    }
}

/// One analysis, wanted until a newer one starts or the analyses are stopped.
#[derive(Debug, Clone)]
pub struct BeatTicket {
    number: u64,
    latest_analysis_number: Arc<AtomicU64>,
}

impl BeatTicket {
    /// Whether the analysis should go on.
    pub fn is_still_wanted(&self) -> bool {
        self.latest_analysis_number.load(Ordering::SeqCst) == self.number
    }
}

/// The beats found, with what was analysed to find them.
#[derive(Debug, Clone)]
pub struct FoundBeats {
    /// The opening of the project analysed.
    pub opening_identity: u64,
    /// What was analysed: the clip and its file.
    request: BeatAnalysisRequest,
    /// The beats.
    markers: BeatMarkers,
}

/// What to analyse for clip `clip_id` of `project`.
///
/// # Errors
///
/// When the clip does not exist or has no sound.
pub fn beat_analysis_of(project: &Project, clip_id: ClipId) -> CommandResult<BeatAnalysisRequest> {
    Ok(BeatAnalysisRequest::for_clip(project, clip_id)?)
}

/// Finds the beats `request` describes, in the project of `opening_identity`.
/// `on_progress` receives the fraction analysed (0 to 1).
///
/// # Errors
///
/// When the file cannot be read ([`ErrorCode::BeatDetectionFailed`]) or a
/// newer analysis replaced this one ([`ErrorCode::Superseded`]).
pub fn find_beats(
    request: BeatAnalysisRequest,
    opening_identity: u64,
    backend: &dyn MediaBackend,
    ticket: &BeatTicket,
    mut on_progress: impl FnMut(f64),
) -> CommandResult<FoundBeats> {
    let markers = request
        .run_with_progress(backend, |fraction| {
            on_progress(fraction);
            ticket.is_still_wanted()
        })
        .map_err(|error| CommandError::new(ErrorCode::BeatDetectionFailed, error))?
        .ok_or_else(|| {
            CommandError::new(
                ErrorCode::Superseded,
                "a newer beat detection replaced this one",
            )
        })?;
    Ok(FoundBeats {
        opening_identity,
        request,
        markers,
    })
}

/// Checks that `found` still belongs in `project`, opening `opening_identity`:
/// the same opening, and its clip still playing the same file.
///
/// # Errors
///
/// [`ErrorCode::ProjectChanged`] for another opening,
/// [`ErrorCode::BeatClipChanged`] when the clip is gone or plays another file.
pub fn check_found_beats_still_fit(
    found: &FoundBeats,
    project: &Project,
    opening_identity: u64,
) -> CommandResult<()> {
    if found.opening_identity != opening_identity {
        return Err(CommandError::new(
            ErrorCode::ProjectChanged,
            "the beats were found in another project than the one now open",
        ));
    }
    if !found.request.still_fits(project) {
        return Err(CommandError::new(
            ErrorCode::BeatClipChanged,
            format!(
                "clip {} was removed or plays another file now: its beats were not kept",
                found.request.clip_id
            ),
        ));
    }
    Ok(())
}

/// Stores `found` on its clip, in one undo step. Call
/// [`check_found_beats_still_fit`] first.
///
/// # Errors
///
/// The engine's refusal; the project is then unchanged.
pub fn store_found_beats(
    session: &mut EditSession,
    found: FoundBeats,
) -> Result<EditOutcome, EditError> {
    let clip_id = found.request.clip_id;
    session.transaction(DETECT_BEATS_UNDO_LABEL, |transaction| {
        transaction.execute(SetBeatMarkers::new(clip_id, Some(found.markers)))?;
        Ok(EditOutcome::default())
    })
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::beat_markers::BeatMarker;
    use kadr_core::commands::{
        AddClip, AddTrack, CreatedObjectsExt, ImportMedia, RemoveClip, SplitClip, TrackPosition,
    };
    use kadr_core::media_asset::{AudioFormat, MediaAssetDescription, MediaKind};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{TimeSpan, Timestamp};
    use kadr_core::timeline::TrackKind;
    use std::path::PathBuf;

    fn session_with_a_song() -> (EditSession, ClipId) {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let media_id = session
            .execute(ImportMedia::new(MediaAssetDescription {
                file_path: PathBuf::from("C:/music/song.mp3"),
                display_name: "song.mp3".to_string(),
                kind: MediaKind::Audio,
                duration: Some(TimeSpan::from_whole_seconds(10)),
                picture_size: None,
                frame_rate: None,
                audio_format: Some(AudioFormat {
                    sample_rate_in_hertz: 48_000,
                    channel_count: 2,
                }),
            }))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Audio, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let clip_id = session
            .execute(AddClip::media(
                track_id,
                media_id,
                Timestamp::ZERO,
                Timestamp::from_whole_seconds(8),
                Timestamp::ZERO,
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        (session, clip_id)
    }

    fn found(session: &EditSession, clip_id: ClipId) -> FoundBeats {
        let request = beat_analysis_of(session.project(), clip_id).unwrap();
        FoundBeats {
            opening_identity: 3,
            markers: BeatMarkers {
                analysed_source_start: request.source_start,
                analysed_source_end: request.source_end,
                tempo_in_beats_per_minute: Some(120.0),
                beats: (0..16)
                    .map(|index| BeatMarker {
                        source_time: Timestamp::from_milliseconds(250 + 500 * index),
                        strength_fraction: 1.0,
                    })
                    .collect(),
            },
            request,
        }
    }

    #[test]
    fn beats_land_on_a_cut_clip_of_the_same_opening_in_one_step() {
        let (mut session, clip_id) = session_with_a_song();
        let beats = found(&session, clip_id);
        session
            .execute(SplitClip::new(clip_id, Timestamp::from_whole_seconds(4)))
            .unwrap();

        let error = check_found_beats_still_fit(&beats, session.project(), 4).unwrap_err();
        assert_eq!(error.code, ErrorCode::ProjectChanged);

        check_found_beats_still_fit(&beats, session.project(), 3).unwrap();
        store_found_beats(&mut session, beats).unwrap();
        assert_eq!(session.next_undo_label(), Some(DETECT_BEATS_UNDO_LABEL));
        let (_, clip) = session.project().require_clip(clip_id).unwrap();
        assert_eq!(clip.beat_markers.as_ref().unwrap().beats.len(), 16);

        remove_beats(&mut session, clip_id).unwrap();
        assert_eq!(session.next_undo_label(), Some(REMOVE_BEATS_UNDO_LABEL));
        let steps = session.undo_history_labels().len();
        remove_beats(&mut session, clip_id).unwrap();
        assert_eq!(session.undo_history_labels().len(), steps);
    }

    #[test]
    fn beats_of_a_removed_clip_are_refused() {
        let (mut session, clip_id) = session_with_a_song();
        let beats = found(&session, clip_id);
        session.execute(RemoveClip::new(clip_id)).unwrap();
        let error = check_found_beats_still_fit(&beats, session.project(), 3).unwrap_err();
        assert_eq!(error.code, ErrorCode::BeatClipChanged);
    }

    #[test]
    fn a_newer_analysis_stops_the_older_one() {
        let analyses = BeatAnalyses::default();
        let first = analyses.start_new();
        assert!(first.is_still_wanted());
        let second = analyses.start_new();
        assert!(!first.is_still_wanted());
        assert!(second.is_still_wanted());
        analyses.stop_all();
        assert!(!second.is_still_wanted());
    }
}
