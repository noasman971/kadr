//! Measuring the loudness of clips in the background, and bringing them to a
//! loudness target, for the desktop inspectors' Sound sections and the phone's Sound
//! sheet (decision records 0086 and 0142).
//!
//! The sound is measured on a snapshot of the project, so the window stays
//! usable meanwhile. Normalising then changes the volumes in one undo step,
//! only if the same opening of the project is still open and no measured clip
//! changed: otherwise the measure would set the volume of other sound. Only
//! the latest measure matters: a newer one, or the project closing, stops the
//! running one after its current 30 s of sound.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::project::Project;
use kadr_engine::loudness::{
    ClipLoudness, LoudnessCorrection, LoudnessError, TARGET_LOUDNESS_RANGE_IN_LUFS,
    clips_with_sound, is_accepted_target, loudness_correction_commands, measure_clips_loudness,
    plan_loudness_corrections,
};
use kadr_media::MediaBackend;
use serde::Serialize;

use crate::command_error::{CommandError, CommandResult, ErrorCode};

/// Undo label of the step that brings clips to a loudness target.
const NORMALIZE_LOUDNESS_UNDO_LABEL: &str = "normalizeLoudness";

/// The measures started, so that a newer one stops an older one.
#[derive(Debug, Default)]
pub struct LoudnessMeasures {
    latest_measure_number: Arc<AtomicU64>,
}

impl LoudnessMeasures {
    /// A ticket for a new measure; every earlier measure stops.
    pub fn start_new(&self) -> LoudnessTicket {
        let number = self.latest_measure_number.fetch_add(1, Ordering::SeqCst) + 1;
        LoudnessTicket {
            number,
            latest_measure_number: Arc::clone(&self.latest_measure_number),
        }
    }

    /// Stops every measure (the project is closing, or the user stopped it).
    pub fn stop_all(&self) {
        self.latest_measure_number.fetch_add(1, Ordering::SeqCst);
    }
}

/// One measure, wanted until a newer one starts or the measures are stopped.
#[derive(Debug, Clone)]
pub struct LoudnessTicket {
    number: u64,
    latest_measure_number: Arc<AtomicU64>,
}

impl LoudnessTicket {
    /// Whether the measure should go on.
    pub fn is_still_wanted(&self) -> bool {
        self.latest_measure_number.load(Ordering::SeqCst) == self.number
    }
}

/// One clip's loudness, for the interface.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipLoudnessView {
    /// The clip.
    pub clip_id: ClipId,
    /// Integrated loudness in LUFS, with the clip's volume and fades; `None`
    /// when the clip is silent (or shorter than 0.4 s).
    pub loudness_lufs: Option<f64>,
    /// After normalising: what the volume was multiplied by.
    pub volume_factor: Option<f64>,
    /// After normalising: the loudness now.
    pub loudness_after_lufs: Option<f64>,
    /// After normalising: the volume reached its maximum before the target.
    pub is_limited_by_maximum_volume: bool,
}

impl ClipLoudnessView {
    fn of_measure(measure: &ClipLoudness) -> Self {
        Self {
            clip_id: measure.clip_id,
            loudness_lufs: measure.integrated_loudness_in_lufs,
            volume_factor: None,
            loudness_after_lufs: None,
            is_limited_by_maximum_volume: false,
        }
    }

    fn of_correction(correction: &LoudnessCorrection) -> Self {
        Self {
            clip_id: correction.clip_id,
            loudness_lufs: correction.measured_loudness_in_lufs,
            volume_factor: correction
                .measured_loudness_in_lufs
                .map(|_| f64::from(correction.volume_factor)),
            loudness_after_lufs: correction.corrected_loudness_in_lufs,
            is_limited_by_maximum_volume: correction.is_limited_by_maximum_volume,
        }
    }
}

/// The answer to a measure, or to a normalisation.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessReport {
    /// Each clip measured, in timeline order when every clip was asked.
    pub clips: Vec<ClipLoudnessView>,
    /// After normalising: how many clips changed volume.
    pub changed_clip_count: usize,
}

/// A measure made on a snapshot of the project, kept to check, when it is
/// applied, that it still describes the open project.
#[derive(Debug, Clone)]
pub struct LoudnessMeasure {
    /// The opening of the project measured.
    pub opening_identity: u64,
    /// The project as it was measured.
    measured_project: Arc<Project>,
    /// Each clip's loudness.
    measures: Vec<ClipLoudness>,
}

impl LoudnessMeasure {
    /// The measure as the interface shows it.
    pub fn report(&self) -> LoudnessReport {
        LoudnessReport {
            clips: self
                .measures
                .iter()
                .map(ClipLoudnessView::of_measure)
                .collect(),
            changed_clip_count: 0,
        }
    }
}

/// Measures the loudness of `clip_ids` (every clip with sound when empty) in
/// `project`, opening `opening_identity`. `on_progress` receives the fraction
/// measured (0 to 1).
///
/// # Errors
///
/// When a clip does not exist or has no sound, its file cannot be read, or a
/// newer measure replaced this one ([`ErrorCode::Superseded`]).
pub fn measure_loudness(
    project: Arc<Project>,
    opening_identity: u64,
    backend: &dyn MediaBackend,
    clip_ids: &[ClipId],
    ticket: &LoudnessTicket,
    mut on_progress: impl FnMut(f64),
) -> CommandResult<LoudnessMeasure> {
    let clip_ids = if clip_ids.is_empty() {
        clips_with_sound(&project)
    } else {
        clip_ids.to_vec()
    };
    let measures = measure_clips_loudness(&project, backend, &clip_ids, |fraction| {
        on_progress(fraction);
        ticket.is_still_wanted()
    })
    .map_err(command_error_for)?;
    Ok(LoudnessMeasure {
        opening_identity,
        measured_project: project,
        measures,
    })
}

/// Refuses a target the engine does not accept.
///
/// # Errors
///
/// [`ErrorCode::EditRefused`] for a target outside the accepted range.
pub fn check_loudness_target(target_lufs: f64) -> CommandResult<()> {
    if is_accepted_target(target_lufs) {
        return Ok(());
    }
    let (quietest, loudest) = TARGET_LOUDNESS_RANGE_IN_LUFS;
    Err(CommandError::new(
        ErrorCode::EditRefused,
        format!("the loudness target must be from {quietest} to {loudest} LUFS, not {target_lufs}"),
    ))
}

/// Checks that `measure` still describes `project`, opening `opening_identity`:
/// the same opening, and each measured clip and its file as they were.
///
/// # Errors
///
/// [`ErrorCode::ProjectChanged`] for another opening,
/// [`ErrorCode::LoudnessClipChanged`] when a clip changed or is gone.
pub fn check_measure_still_applies(
    measure: &LoudnessMeasure,
    project: &Project,
    opening_identity: u64,
) -> CommandResult<()> {
    if measure.opening_identity != opening_identity {
        return Err(CommandError::new(
            ErrorCode::ProjectChanged,
            "the loudness was measured on another project than the one now open",
        ));
    }
    for clip_loudness in &measure.measures {
        let clip_id = clip_loudness.clip_id;
        let sound_of = |project: &Project| {
            let (_, clip) = project.require_clip(clip_id).ok()?;
            let media_asset = clip
                .media_asset_id()
                .and_then(|media_asset_id| project.media_asset(media_asset_id));
            Some((clip.clone(), media_asset.cloned()))
        };
        if sound_of(project) != sound_of(&measure.measured_project) {
            return Err(CommandError::new(
                ErrorCode::LoudnessClipChanged,
                format!(
                    "clip {clip_id} changed while its loudness was measured: nothing was changed"
                ),
            ));
        }
    }
    Ok(())
}

/// Sets the volume of the measured clips so that each one sounds as loud as
/// `target_lufs`, in one undo step (none when no volume changes). Call
/// [`check_measure_still_applies`] first.
///
/// # Errors
///
/// The engine's refusal; the project is then unchanged.
pub fn apply_loudness_target(
    session: &mut EditSession,
    measure: &LoudnessMeasure,
    target_lufs: f64,
) -> Result<LoudnessReport, EditError> {
    let corrections = plan_loudness_corrections(session.project(), &measure.measures, target_lufs);
    let commands = loudness_correction_commands(&corrections);
    let changed_clip_count = commands.len();
    if changed_clip_count > 0 {
        session.execute_all(NORMALIZE_LOUDNESS_UNDO_LABEL, commands)?;
    }
    Ok(LoudnessReport {
        clips: corrections
            .iter()
            .map(ClipLoudnessView::of_correction)
            .collect(),
        changed_clip_count,
    })
}

/// The interface's error for a failed measure.
fn command_error_for(error: LoudnessError) -> CommandError {
    match error {
        LoudnessError::Edit(edit_error) => edit_error.into(),
        LoudnessError::Stopped => CommandError::new(ErrorCode::Superseded, error),
        LoudnessError::Media(_) => CommandError::new(ErrorCode::LoudnessMeasureFailed, error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::commands::{AddClip, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition};
    use kadr_core::media_asset::{AudioFormat, MediaAssetDescription, MediaKind};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{TimeSpan, Timestamp};
    use kadr_core::timeline::TrackKind;
    use std::path::PathBuf;

    fn session_with_a_sound() -> (EditSession, ClipId) {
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
                Timestamp::from_whole_seconds(5),
                Timestamp::ZERO,
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        (session, clip_id)
    }

    fn measured(session: &EditSession, clip_id: ClipId, loudness: Option<f64>) -> LoudnessMeasure {
        LoudnessMeasure {
            opening_identity: 7,
            measured_project: Arc::new(session.project().clone()),
            measures: vec![ClipLoudness {
                clip_id,
                integrated_loudness_in_lufs: loudness,
            }],
        }
    }

    #[test]
    fn a_measure_applies_only_to_the_same_opening_and_unchanged_clips() {
        let (mut session, clip_id) = session_with_a_sound();
        let measure = measured(&session, clip_id, Some(-20.0));
        assert!(check_measure_still_applies(&measure, session.project(), 7).is_ok());
        let error = check_measure_still_applies(&measure, session.project(), 8).unwrap_err();
        assert_eq!(error.code, ErrorCode::ProjectChanged);

        session
            .execute(kadr_core::commands::SetClipPropertyValue::new(
                clip_id,
                kadr_core::clip::AnimatableProperty::Volume,
                0.5,
            ))
            .unwrap();
        let error = check_measure_still_applies(&measure, session.project(), 7).unwrap_err();
        assert_eq!(error.code, ErrorCode::LoudnessClipChanged);
    }

    #[test]
    fn normalising_is_one_undo_step_and_silent_clips_stay() {
        let (mut session, clip_id) = session_with_a_sound();
        let measure = measured(&session, clip_id, Some(-20.0));
        let report = apply_loudness_target(&mut session, &measure, -14.0).unwrap();
        assert_eq!(report.changed_clip_count, 1);
        assert_eq!(
            session.next_undo_label(),
            Some(NORMALIZE_LOUDNESS_UNDO_LABEL)
        );
        let volume = session
            .project()
            .require_clip(clip_id)
            .unwrap()
            .1
            .volume_multiplier
            .constant_value;
        // +6 dB is twice the amplitude.
        assert!((volume - 1.995).abs() < 0.01, "{volume}");
        assert!((report.clips[0].loudness_after_lufs.unwrap() + 14.0).abs() < 1e-6);

        let steps = session.undo_history_labels().len();
        let silent = measured(&session, clip_id, None);
        let report = apply_loudness_target(&mut session, &silent, -14.0).unwrap();
        assert_eq!(report.changed_clip_count, 0);
        assert_eq!(session.undo_history_labels().len(), steps);
        assert!(check_loudness_target(-14.0).is_ok());
        assert!(check_loudness_target(-60.0).is_err());
    }
}
