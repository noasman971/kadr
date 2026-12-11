//! What the project view says about a clip's sound effects and beats (phase
//! 8p, decision records 0110 to 0112), for the Sound inspector and the
//! timeline.

use kadr_core::clip::{Clip, ClipContent};
use kadr_core::effect::EffectKind;
use kadr_core::ids::EffectId;
use serde::Serialize;

/// One sound effect of a clip.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundEffectView {
    /// Identifier in the project.
    pub effect_id: EffectId,
    /// Whether it is heard (off: kept, not heard).
    pub is_enabled: bool,
    /// What it is and its settings.
    #[serde(flatten)]
    pub settings: SoundEffectSettingsView,
}

/// A sound effect's settings, with the names of the interface's requests
/// (`SoundEffectChanges`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SoundEffectSettingsView {
    /// The equaliser; a cut is `None` when off.
    Equalizer {
        /// The low cut's frequency.
        low_cut_hertz: Option<f32>,
        /// The low shelf's gain.
        low_gain_decibels: f32,
        /// The low shelf's frequency.
        low_frequency_hertz: f32,
        /// The middle bell's gain.
        mid_gain_decibels: f32,
        /// The middle bell's centre.
        mid_frequency_hertz: f32,
        /// The high shelf's gain.
        high_gain_decibels: f32,
        /// The high shelf's frequency.
        high_frequency_hertz: f32,
        /// The high cut's frequency.
        high_cut_hertz: Option<f32>,
    },
    /// The echo.
    Echo {
        /// Time between repeats.
        delay_seconds: f32,
        /// Each repeat's level relative to the one before.
        feedback: f32,
        /// The first repeat's level.
        volume: f32,
    },
    /// The reverb.
    Reverb {
        /// From a small room (0) to a hall (1).
        room_size: f32,
        /// How quickly the high frequencies die away.
        damping: f32,
        /// How much of the room is heard.
        mix: f32,
    },
    /// The pitch shift.
    PitchShift {
        /// From −12 to 12 semitones.
        semitones: f32,
    },
}

impl SoundEffectSettingsView {
    /// The view of `kind`, or `None` for a picture effect.
    fn of(kind: &EffectKind) -> Option<Self> {
        Some(match kind {
            EffectKind::Equalizer(equalizer) => Self::Equalizer {
                low_cut_hertz: equalizer.low_cut_in_hertz,
                low_gain_decibels: equalizer.low_gain_in_decibels,
                low_frequency_hertz: equalizer.low_frequency_in_hertz,
                mid_gain_decibels: equalizer.mid_gain_in_decibels,
                mid_frequency_hertz: equalizer.mid_frequency_in_hertz,
                high_gain_decibels: equalizer.high_gain_in_decibels,
                high_frequency_hertz: equalizer.high_frequency_in_hertz,
                high_cut_hertz: equalizer.high_cut_in_hertz,
            },
            EffectKind::Echo(echo) => Self::Echo {
                delay_seconds: echo.delay_in_seconds,
                feedback: echo.feedback_fraction,
                volume: echo.volume_fraction,
            },
            EffectKind::Reverb(reverb) => Self::Reverb {
                room_size: reverb.room_size_fraction,
                damping: reverb.damping_fraction,
                mix: reverb.mix_fraction,
            },
            EffectKind::PitchShift(pitch_shift) => Self::PitchShift {
                semitones: pitch_shift.semitones,
            },
            EffectKind::ColorAdjustment(_)
            | EffectKind::ColorLut(_)
            | EffectKind::TrackedBlur(_)
            | EffectKind::Stabilization(_)
            | EffectKind::ChromaKey(_)
            | EffectKind::Sharpen(_)
            | EffectKind::Vignette(_) => return None,
        })
    }

    /// Where the effect comes in the fixed order the sound goes through them.
    fn order(&self) -> usize {
        match self {
            Self::PitchShift { .. } => 0,
            Self::Equalizer { .. } => 1,
            Self::Echo { .. } => 2,
            Self::Reverb { .. } => 3,
        }
    }
}

/// The sound effects of `clip`, in the order the sound goes through them.
pub fn sound_effects_of(clip: &Clip) -> Vec<SoundEffectView> {
    let mut effects: Vec<SoundEffectView> = clip
        .effects
        .iter()
        .filter_map(|effect| {
            Some(SoundEffectView {
                effect_id: effect.id,
                is_enabled: effect.is_enabled,
                settings: SoundEffectSettingsView::of(&effect.kind)?,
            })
        })
        .collect();
    effects.sort_by_key(|effect| effect.settings.order());
    effects
}

/// Whether `clip`'s sound keeps its pitch at its speed (true for clips
/// without a speed).
pub fn keeps_pitch_of(clip: &Clip) -> bool {
    match &clip.content {
        ClipContent::Media(segment) => segment.keeps_pitch,
        ClipContent::Text(_) | ClipContent::Subtitle(_) | ClipContent::FrozenFrame(_) => true,
    }
}

/// The beat markers a clip plays, on the timeline.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BeatsView {
    /// The tempo as the clip plays it (its speed included), in beats per
    /// minute; `None` when the sound has no steady tempo.
    pub tempo_bpm: Option<f64>,
    /// Where each beat the clip plays falls on the timeline, in order.
    pub beat_ticks: Vec<u64>,
    /// How marked each beat is, from 0 to 1, in the same order.
    pub strengths: Vec<f32>,
}

/// `clip`'s beat markers as it plays them, or `None` when it has none.
pub fn beats_of(clip: &Clip) -> Option<BeatsView> {
    let markers = clip.beat_markers.as_ref()?;
    let ClipContent::Media(segment) = &clip.content else {
        return None;
    };
    let (beat_ticks, strengths) = markers
        .beats_between(segment.source_start, segment.source_end)
        .filter_map(|beat| {
            Some((
                clip.timeline_time_showing(beat.source_time)?.ticks(),
                beat.strength_fraction,
            ))
        })
        .unzip();
    Some(BeatsView {
        tempo_bpm: markers
            .tempo_in_beats_per_minute
            .map(|tempo| f64::from(tempo) * segment.speed.as_multiplier()),
        beat_ticks,
        strengths,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::beat_markers::{BeatMarker, BeatMarkers};
    use kadr_core::clip::{MediaSegment, PlaybackSpeed};
    use kadr_core::effect::Effect;
    use kadr_core::ids::{ClipId, MediaAssetId};
    use kadr_core::sound_effect::{Echo, PitchShift};
    use kadr_core::time::Timestamp;

    fn clip_at_twice_the_speed() -> Clip {
        let mut clip = Clip::new(
            ClipId::from_raw(1),
            ClipContent::Media(MediaSegment {
                media_asset_id: MediaAssetId::from_raw(1),
                source_start: Timestamp::from_whole_seconds(1),
                source_end: Timestamp::from_whole_seconds(5),
                speed: PlaybackSpeed::from_fraction(2, 1).unwrap(),
                keeps_pitch: false,
            }),
            Timestamp::from_whole_seconds(10),
        );
        clip.effects = vec![
            Effect {
                id: EffectId::from_raw(4),
                is_enabled: false,
                kind: EffectKind::Echo(Echo::DEFAULT),
            },
            Effect {
                id: EffectId::from_raw(5),
                is_enabled: true,
                kind: EffectKind::PitchShift(PitchShift { semitones: -3.0 }),
            },
        ];
        clip.beat_markers = Some(BeatMarkers {
            analysed_source_start: Timestamp::ZERO,
            analysed_source_end: Timestamp::from_whole_seconds(6),
            tempo_in_beats_per_minute: Some(60.0),
            beats: (0..6)
                .map(|second| BeatMarker {
                    source_time: Timestamp::from_whole_seconds(second),
                    strength_fraction: 0.5,
                })
                .collect(),
        });
        clip
    }

    #[test]
    fn sound_effects_come_in_the_order_they_apply_with_the_requests_names() {
        let clip = clip_at_twice_the_speed();
        let effects = sound_effects_of(&clip);
        assert_eq!(effects[0].effect_id, EffectId::from_raw(5));
        let json = serde_json::to_value(&effects[1]).unwrap();
        assert_eq!(json["kind"], "echo");
        assert_eq!(json["isEnabled"], false);
        assert!(json["delaySeconds"].is_number());
        assert!(!keeps_pitch_of(&clip));
    }

    #[test]
    fn beats_show_where_the_clip_plays_them() {
        let beats = beats_of(&clip_at_twice_the_speed()).unwrap();
        // Source 1 s to 4 s (5 s excluded), twice as fast, from 10 s.
        let seconds: Vec<f64> = beats
            .beat_ticks
            .iter()
            .map(|&ticks| kadr_core::time::Timestamp::from_ticks(ticks).as_seconds())
            .collect();
        assert_eq!(seconds, [10.0, 10.5, 11.0, 11.5]);
        assert_eq!(beats.tempo_bpm, Some(120.0));
    }
}
