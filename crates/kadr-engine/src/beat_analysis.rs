//! Finding the beats of a clip's sound, to cut on the beat (decision record
//! 0112).
//!
//! The clip's part of its file is decoded piece by piece (mono, at
//! [`ANALYSIS_SAMPLE_RATE_IN_HERTZ`], at normal speed) and fed to
//! `kadr_vision`'s [`BeatDetector`], so even a long file never sits whole in
//! memory. The beats come back as [`BeatMarkers`] in **source time**, to be
//! stored on the clip with `kadr_core`'s `SetBeatMarkers`: they stay on the same
//! notes whatever the clip's speed, trim or place, and its sound effects do not
//! change them (the analysis hears the file, not the processed sound).
//!
//! A background analysis checks, when it lands, that the clip still plays the
//! same file ([`BeatAnalysisRequest::still_fits`]): beats by source time stay
//! right for any part of that file, so a clip cut or trimmed meanwhile keeps
//! them; the beats it shows are those inside its range.

use std::path::PathBuf;

use kadr_core::beat_markers::{BeatMarker, BeatMarkers};
use kadr_core::clip::{ClipContent, PlaybackSpeed};
use kadr_core::error::EditError;
use kadr_core::ids::{ClipId, MediaAssetId};
use kadr_core::project::Project;
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_core::validation::reason_clip_has_no_sound;
use kadr_media::audio_buffer::sample_index_at;
use kadr_media::{AudioSegmentRequest, MediaBackend, MediaError};
use kadr_vision::beat_detection::{BeatDetection, BeatDetector};

/// Beats are found in sound resampled to 16 kHz: drums, plucks and syllables
/// all show below 8 kHz, and it is three times less work than 48 kHz.
pub const ANALYSIS_SAMPLE_RATE_IN_HERTZ: u32 = 16_000;

/// Length of each decoded piece of sound.
const DECODED_PIECE_LENGTH: TimeSpan = TimeSpan::from_whole_seconds(30);

/// What a beat analysis of a clip reads: the clip's part of its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BeatAnalysisRequest {
    /// The clip analysed.
    pub clip_id: ClipId,
    /// The media it plays.
    pub media_asset_id: MediaAssetId,
    /// Its file.
    pub file_path: PathBuf,
    /// Where the clip's part of the file starts.
    pub source_start: Timestamp,
    /// Where it ends (excluded).
    pub source_end: Timestamp,
}

impl BeatAnalysisRequest {
    /// The analysis of clip `clip_id`'s sound in `project`.
    ///
    /// # Errors
    ///
    /// The clip does not exist or has no sound (a text, a file without sound).
    pub fn for_clip(project: &Project, clip_id: ClipId) -> Result<Self, EditError> {
        let (_, clip) = project.require_clip(clip_id)?;
        if let Some(reason) = reason_clip_has_no_sound(project, clip) {
            return Err(EditError::ClipHasNoSound { clip_id, reason });
        }
        let ClipContent::Media(segment) = &clip.content else {
            return Err(EditError::ClipHasNoSound {
                clip_id,
                reason: "it plays no file".to_string(),
            });
        };
        let media_asset = project.require_media_asset(segment.media_asset_id)?;
        Ok(Self {
            clip_id,
            media_asset_id: segment.media_asset_id,
            file_path: media_asset.description.file_path.clone(),
            source_start: segment.source_start,
            source_end: segment.source_end,
        })
    }

    /// Whether beats found by this analysis still belong on its clip in
    /// `project`: the clip exists and plays the same file. A clip cut, trimmed,
    /// moved or sped up meanwhile still fits (beats are by source time).
    pub fn still_fits(&self, project: &Project) -> bool {
        project
            .timeline()
            .find_clip(self.clip_id)
            .is_some_and(|(_, clip)| match &clip.content {
                ClipContent::Media(segment) => {
                    segment.media_asset_id == self.media_asset_id
                        && project
                            .media_asset(segment.media_asset_id)
                            .is_some_and(|asset| asset.description.file_path == self.file_path)
                }
                _ => false,
            })
    }

    /// Finds the beats.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be opened or has no sound.
    pub fn run(&self, backend: &dyn MediaBackend) -> Result<BeatMarkers, MediaError> {
        let markers = self.run_with_progress(backend, |_| true)?;
        Ok(markers.unwrap_or_else(|| no_beats(self.source_start, self.source_end)))
    }

    /// Like [`Self::run`], for long files: after each decoded piece,
    /// `keep_going` receives the fraction analysed (0 to 1) and returns `false`
    /// to stop. Returns `None` when stopped.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be opened or has no sound.
    pub fn run_with_progress(
        &self,
        backend: &dyn MediaBackend,
        keep_going: impl FnMut(f64) -> bool,
    ) -> Result<Option<BeatMarkers>, MediaError> {
        find_beats_with_progress(
            backend,
            &self.file_path,
            self.source_start,
            self.source_end,
            keep_going,
        )
    }
}

/// Finds the beats in `source_start`..`source_end` of a file's sound, piece by
/// piece: after each piece, `keep_going` receives the fraction analysed (0 to
/// 1) and returns `false` to stop. Returns `None` when stopped.
///
/// # Errors
///
/// Fails when the file cannot be opened or has no sound.
pub fn find_beats_with_progress(
    backend: &dyn MediaBackend,
    file_path: &std::path::Path,
    source_start: Timestamp,
    source_end: Timestamp,
    mut keep_going: impl FnMut(f64) -> bool,
) -> Result<Option<BeatMarkers>, MediaError> {
    let mut detector = BeatDetector::new(ANALYSIS_SAMPLE_RATE_IN_HERTZ);
    let analysed_span = source_end
        .span_since(source_start)
        .unwrap_or(TimeSpan::ZERO);
    let mut piece_start = source_start;
    while piece_start < source_end {
        let piece_end = piece_start
            .checked_add(DECODED_PIECE_LENGTH)
            .unwrap_or(source_end)
            .min(source_end);
        let first_sample = sample_index_at(piece_start, ANALYSIS_SAMPLE_RATE_IN_HERTZ);
        let end_sample = sample_index_at(piece_end, ANALYSIS_SAMPLE_RATE_IN_HERTZ);
        let piece = backend.decode_audio_segment(&AudioSegmentRequest {
            file_path: file_path.to_path_buf(),
            source_start: piece_start,
            source_end: piece_end,
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: ANALYSIS_SAMPLE_RATE_IN_HERTZ,
            output_samples_per_channel: end_sample.saturating_sub(first_sample),
        })?;
        detector.push_samples(&piece.to_mono());
        piece_start = piece_end;
        let analysed_fraction = piece_end
            .span_since(source_start)
            .unwrap_or(TimeSpan::ZERO)
            .fraction_of(analysed_span);
        if !keep_going(analysed_fraction) {
            return Ok(None);
        }
    }
    Ok(Some(beat_markers_from_detection(
        &detector.finish(),
        source_start,
        source_end,
    )))
}

/// The markers of beats detected in sound starting at `source_start`: source
/// times, only those inside the analysed part, strictly increasing.
fn beat_markers_from_detection(
    detection: &BeatDetection,
    source_start: Timestamp,
    source_end: Timestamp,
) -> BeatMarkers {
    let mut beats: Vec<BeatMarker> = Vec::with_capacity(detection.beats.len());
    for beat in &detection.beats {
        let Ok(offset) = TimeSpan::from_seconds(beat.time_in_seconds) else {
            continue;
        };
        let Some(source_time) = source_start.checked_add(offset) else {
            continue;
        };
        let after_the_last = beats
            .last()
            .is_none_or(|last| last.source_time < source_time);
        if source_time < source_end && after_the_last {
            beats.push(BeatMarker {
                source_time,
                strength_fraction: beat.strength_fraction.clamp(0.0, 1.0),
            });
        }
    }
    let tempo = detection
        .tempo_in_beats_per_minute
        .map(|tempo| tempo as f32)
        .filter(|tempo| {
            (BeatMarkers::SLOWEST_TEMPO_IN_BEATS_PER_MINUTE
                ..=BeatMarkers::FASTEST_TEMPO_IN_BEATS_PER_MINUTE)
                .contains(tempo)
        });
    BeatMarkers {
        analysed_source_start: source_start,
        analysed_source_end: source_end,
        tempo_in_beats_per_minute: tempo,
        beats,
    }
}

/// An analysis that found nothing.
fn no_beats(source_start: Timestamp, source_end: Timestamp) -> BeatMarkers {
    BeatMarkers {
        analysed_source_start: source_start,
        analysed_source_end: source_end,
        tempo_in_beats_per_minute: None,
        beats: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use kadr_vision::beat_detection::DetectedBeat;

    use super::*;

    #[test]
    fn detected_beats_become_source_times_inside_the_analysed_part() {
        let detection = BeatDetection {
            tempo_in_beats_per_minute: Some(120.0),
            beats: vec![
                DetectedBeat {
                    time_in_seconds: 0.25,
                    strength_fraction: 0.5,
                },
                DetectedBeat {
                    time_in_seconds: 0.75,
                    strength_fraction: 1.0,
                },
                // Past the end of the analysed part.
                DetectedBeat {
                    time_in_seconds: 2.5,
                    strength_fraction: 0.8,
                },
            ],
        };

        let markers = beat_markers_from_detection(
            &detection,
            Timestamp::from_whole_seconds(10),
            Timestamp::from_whole_seconds(12),
        );

        assert_eq!(markers.tempo_in_beats_per_minute, Some(120.0));
        let times: Vec<Timestamp> = markers.beats.iter().map(|beat| beat.source_time).collect();
        assert_eq!(
            times,
            [
                Timestamp::from_milliseconds(10_250),
                Timestamp::from_milliseconds(10_750)
            ]
        );
    }
}
