//! Sound fades: how a clip's sound rises from silence at its start and falls
//! back to silence at its end.
//!
//! A fade is a duration counted from the clip's edge, never a time on the
//! timeline: trimming a clip keeps its fades at its new edges, and splitting it
//! gives the fade-in to the first part and the fade-out to the second. Fades
//! longer than the clip are shortened to fit, like transitions (see
//! [`fitted_edge_durations`]).
//!
//! The level goes in a straight line (in amplitude) from 0 to 1 over the fade-in
//! and from 1 to 0 over the fade-out, like FFmpeg's `afade` with its default
//! curve. It multiplies the clip's volume, animated or not.
//!
//! Decision record: `docs/decisions/0085-sound-fades-on-clip-edges.md`.

use serde::{Deserialize, Serialize};

use crate::time::TimeSpan;
use crate::transition::{MAXIMUM_EDGE_ANIMATION_DURATION, fitted_edge_durations};

/// The longest sound fade allowed.
pub const MAXIMUM_SOUND_FADE_DURATION: TimeSpan = MAXIMUM_EDGE_ANIMATION_DURATION;

/// How long a clip's sound takes to rise at its start and to fall at its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct SoundFades {
    /// From the clip's start, how long the sound takes to rise from silence.
    /// Zero: no fade-in.
    pub fade_in: TimeSpan,
    /// Until the clip's end, how long the sound takes to fall to silence.
    /// Zero: no fade-out.
    pub fade_out: TimeSpan,
}

impl SoundFades {
    /// No fade at either edge.
    pub const NONE: Self = Self {
        fade_in: TimeSpan::ZERO,
        fade_out: TimeSpan::ZERO,
    };

    /// Whether neither edge fades.
    pub fn is_none(self) -> bool {
        self.fade_in.is_zero() && self.fade_out.is_zero()
    }

    /// The fade-in and fade-out a clip lasting `clip_duration` really plays:
    /// shortened in proportion when together they are longer than the clip.
    pub fn fitted_to(self, clip_duration: TimeSpan) -> (TimeSpan, TimeSpan) {
        let as_option = |duration: TimeSpan| (!duration.is_zero()).then_some(duration);
        let (fade_in, fade_out) = fitted_edge_durations(
            as_option(self.fade_in),
            as_option(self.fade_out),
            clip_duration,
        );
        (
            fade_in.unwrap_or(TimeSpan::ZERO),
            fade_out.unwrap_or(TimeSpan::ZERO),
        )
    }

    /// A gain curve for a clip lasting `clip_duration`, to ask many times (once
    /// per sound sample).
    pub fn gain_curve(self, clip_duration: TimeSpan) -> SoundFadeCurve {
        let (fade_in, fade_out) = self.fitted_to(clip_duration);
        SoundFadeCurve {
            fade_in_in_seconds: fade_in.as_seconds(),
            fade_out_in_seconds: fade_out.as_seconds(),
            clip_duration_in_seconds: clip_duration.as_seconds(),
        }
    }

    /// The level the fades give `time_in_clip` after the clip's start, from 0
    /// (silent) to 1 (unchanged).
    pub fn gain_at(self, time_in_clip: TimeSpan, clip_duration: TimeSpan) -> f32 {
        self.gain_curve(clip_duration)
            .gain_at_seconds(time_in_clip.as_seconds())
    }
}

/// The fades of one clip, fitted to its length, ready to give the level at any
/// moment. Built by [`SoundFades::gain_curve`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundFadeCurve {
    fade_in_in_seconds: f64,
    fade_out_in_seconds: f64,
    clip_duration_in_seconds: f64,
}

impl SoundFadeCurve {
    /// Whether the curve leaves the sound unchanged everywhere.
    pub fn is_flat(self) -> bool {
        self.fade_in_in_seconds <= 0.0 && self.fade_out_in_seconds <= 0.0
    }

    /// The level `seconds_in_clip` after the clip's start, from 0 to 1. Before
    /// the start or after the end, the level at that edge.
    pub fn gain_at_seconds(self, seconds_in_clip: f64) -> f32 {
        let time = seconds_in_clip.clamp(0.0, self.clip_duration_in_seconds);
        let mut gain = 1.0_f64;
        if self.fade_in_in_seconds > 0.0 && time < self.fade_in_in_seconds {
            gain = gain.min(time / self.fade_in_in_seconds);
        }
        let time_left = self.clip_duration_in_seconds - time;
        if self.fade_out_in_seconds > 0.0 && time_left < self.fade_out_in_seconds {
            gain = gain.min(time_left / self.fade_out_in_seconds);
        }
        gain.clamp(0.0, 1.0) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(value: f64) -> TimeSpan {
        TimeSpan::from_seconds(value).unwrap()
    }

    #[test]
    fn the_level_rises_over_the_fade_in_and_falls_over_the_fade_out() {
        let fades = SoundFades {
            fade_in: seconds(1.0),
            fade_out: seconds(2.0),
        };
        let clip_duration = seconds(10.0);
        let gain = |at: f64| fades.gain_at(seconds(at), clip_duration);
        assert_eq!(gain(0.0), 0.0);
        assert!((gain(0.5) - 0.5).abs() < 1e-6);
        assert_eq!(gain(1.0), 1.0);
        assert_eq!(gain(5.0), 1.0);
        assert_eq!(gain(8.0), 1.0);
        assert!((gain(9.0) - 0.5).abs() < 1e-6);
        assert_eq!(gain(10.0), 0.0);
    }

    #[test]
    fn no_fade_leaves_the_sound_unchanged() {
        let curve = SoundFades::NONE.gain_curve(seconds(3.0));
        assert!(curve.is_flat());
        assert_eq!(curve.gain_at_seconds(0.0), 1.0);
        assert_eq!(curve.gain_at_seconds(3.0), 1.0);
        assert!(SoundFades::NONE.is_none());
    }

    #[test]
    fn fades_longer_than_the_clip_are_shortened_to_meet() {
        let fades = SoundFades {
            fade_in: seconds(3.0),
            fade_out: seconds(1.0),
        };
        let (fade_in, fade_out) = fades.fitted_to(seconds(2.0));
        assert_eq!(fade_in, seconds(1.5));
        assert_eq!(fade_out, seconds(0.5));
        // Where they meet, the level is at its highest and never above 1.
        let curve = fades.gain_curve(seconds(2.0));
        assert!((curve.gain_at_seconds(1.5) - 1.0).abs() < 1e-6);
        assert!(curve.gain_at_seconds(1.0) < 1.0);
    }
}
