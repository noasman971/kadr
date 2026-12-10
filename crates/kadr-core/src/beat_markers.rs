//! The beats found in a clip's sound, kept as markers (decision record 0112).
//!
//! Beats are a property of the sound itself, so they are stored by **source
//! time**, like a tracked blur's regions: they stay on the same notes when the
//! clip is moved, trimmed, split or played at another speed, and their place on
//! the timeline is computed from the clip ([`crate::clip::Clip::timeline_time_showing`]).
//! Splitting a clip gives each part the whole list; each shows the beats inside
//! its own source range.
//!
//! The analysis (`kadr-vision`'s `beat_detection`, run by `kadr-engine`) covers
//! the clip's source range when it runs: a clip made longer afterwards shows no
//! beats in its new part until it is analysed again.

use serde::{Deserialize, Serialize};

use crate::time::{TimeSpan, Timestamp};

/// The beats of a clip's sound, and what was analysed to find them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BeatMarkers {
    /// Where the analysed part of the source starts.
    pub analysed_source_start: Timestamp,
    /// Where it ends (excluded).
    pub analysed_source_end: Timestamp,
    /// The steady tempo found, in beats per minute, or `None` when the sound
    /// has none (speech, free rhythm): the beats are then its strongest onsets.
    pub tempo_in_beats_per_minute: Option<f32>,
    /// The beats, sorted by source time, inside the analysed part.
    pub beats: Vec<BeatMarker>,
}

/// One beat.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BeatMarker {
    /// When the beat sounds, in the source file.
    pub source_time: Timestamp,
    /// How marked the beat is, from 0 (barely) to 1 (the strongest of the clip).
    pub strength_fraction: f32,
}

impl BeatMarkers {
    /// The slowest tempo kept, in beats per minute.
    pub const SLOWEST_TEMPO_IN_BEATS_PER_MINUTE: f32 = 20.0;
    /// The fastest tempo kept, in beats per minute.
    pub const FASTEST_TEMPO_IN_BEATS_PER_MINUTE: f32 = 400.0;

    /// The beats between `source_start` (included) and `source_end` (excluded).
    pub fn beats_between(
        &self,
        source_start: Timestamp,
        source_end: Timestamp,
    ) -> impl Iterator<Item = &BeatMarker> {
        let first = self
            .beats
            .partition_point(|beat| beat.source_time < source_start);
        self.beats[first..]
            .iter()
            .take_while(move |beat| beat.source_time < source_end)
    }

    /// How long the analysed part lasts.
    pub fn analysed_span(&self) -> TimeSpan {
        self.analysed_source_end
            .span_since(self.analysed_source_start)
            .unwrap_or(TimeSpan::ZERO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn markers(times_in_milliseconds: &[u64]) -> BeatMarkers {
        BeatMarkers {
            analysed_source_start: Timestamp::ZERO,
            analysed_source_end: Timestamp::from_milliseconds(10_000),
            tempo_in_beats_per_minute: Some(120.0),
            beats: times_in_milliseconds
                .iter()
                .map(|&milliseconds| BeatMarker {
                    source_time: Timestamp::from_milliseconds(milliseconds),
                    strength_fraction: 1.0,
                })
                .collect(),
        }
    }

    #[test]
    fn beats_between_includes_the_start_and_excludes_the_end() {
        let markers = markers(&[0, 500, 1_000, 1_500]);
        let found: Vec<u64> = markers
            .beats_between(
                Timestamp::from_milliseconds(500),
                Timestamp::from_milliseconds(1_500),
            )
            .map(|beat| beat.source_time.ticks())
            .collect();
        assert_eq!(
            found,
            vec![
                Timestamp::from_milliseconds(500).ticks(),
                Timestamp::from_milliseconds(1_000).ticks()
            ]
        );
        assert_eq!(markers.analysed_span(), TimeSpan::from_whole_seconds(10));
    }
}
