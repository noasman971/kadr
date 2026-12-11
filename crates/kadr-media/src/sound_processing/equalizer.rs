//! The equaliser: second-order IIR filters ("biquads") in a row.
//!
//! Each band is one filter from R. Bristow-Johnson's *Audio EQ Cookbook*: a low
//! shelf, a peaking bell and a high shelf. The low and high cuts are fourth-order
//! Butterworth filters (two biquads each, 24 dB per octave). The filters run in
//! double precision (transposed direct form II), which stays stable and quiet
//! even for low frequencies at 48 kHz.

use std::f64::consts::{PI, SQRT_2};

use kadr_core::sound_effect::Equalizer;

use crate::audio_buffer::STEREO_CHANNEL_COUNT;

/// Width of the middle band: Q = 1 is about an octave and a half.
const MIDDLE_BAND_QUALITY: f64 = 1.0;
/// The two Q factors of a fourth-order Butterworth filter.
const BUTTERWORTH_FOURTH_ORDER_QUALITIES: [f64; 2] =
    [0.541_196_100_146_197, 1.306_562_964_876_376_6];
/// Frequencies are kept below this fraction of the sample rate (just under the
/// Nyquist frequency, where the cookbook's formulas break down).
const HIGHEST_FREQUENCY_FRACTION_OF_SAMPLE_RATE: f64 = 0.45;
/// Gains closer to 0 dB than this change nothing audible: the band is skipped.
const SMALLEST_AUDIBLE_GAIN_IN_DECIBELS: f32 = 0.01;

/// The coefficients of one biquad, divided by `a0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BiquadCoefficients {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

/// What a biquad does.
#[derive(Debug, Clone, Copy)]
pub(crate) enum BiquadShape {
    /// Boosts or cuts below the frequency.
    LowShelf { gain_in_decibels: f64 },
    /// Boosts or cuts around the frequency.
    Peaking { gain_in_decibels: f64, quality: f64 },
    /// Boosts or cuts above the frequency.
    HighShelf { gain_in_decibels: f64 },
    /// Keeps what is above the frequency.
    HighPass { quality: f64 },
    /// Keeps what is below the frequency.
    LowPass { quality: f64 },
}

impl BiquadCoefficients {
    /// The cookbook filter of `shape` at `frequency_in_hertz`.
    pub(crate) fn new(
        shape: BiquadShape,
        frequency_in_hertz: f64,
        sample_rate_in_hertz: u32,
    ) -> Self {
        let sample_rate = f64::from(sample_rate_in_hertz.max(1));
        let frequency =
            frequency_in_hertz.clamp(1.0, sample_rate * HIGHEST_FREQUENCY_FRACTION_OF_SAMPLE_RATE);
        let angle = 2.0 * PI * frequency / sample_rate;
        let (sine, cosine) = angle.sin_cos();
        let [b0, b1, b2, a0, a1, a2] = match shape {
            BiquadShape::Peaking {
                gain_in_decibels,
                quality,
            } => {
                let amplitude = 10.0_f64.powf(gain_in_decibels / 40.0);
                let alpha = sine / (2.0 * quality);
                [
                    1.0 + alpha * amplitude,
                    -2.0 * cosine,
                    1.0 - alpha * amplitude,
                    1.0 + alpha / amplitude,
                    -2.0 * cosine,
                    1.0 - alpha / amplitude,
                ]
            }
            BiquadShape::LowShelf { gain_in_decibels } => {
                let amplitude = 10.0_f64.powf(gain_in_decibels / 40.0);
                // Shelf slope 1: the steepest without a bump.
                let alpha = sine / 2.0 * SQRT_2;
                let root = 2.0 * amplitude.sqrt() * alpha;
                [
                    amplitude * ((amplitude + 1.0) - (amplitude - 1.0) * cosine + root),
                    2.0 * amplitude * ((amplitude - 1.0) - (amplitude + 1.0) * cosine),
                    amplitude * ((amplitude + 1.0) - (amplitude - 1.0) * cosine - root),
                    (amplitude + 1.0) + (amplitude - 1.0) * cosine + root,
                    -2.0 * ((amplitude - 1.0) + (amplitude + 1.0) * cosine),
                    (amplitude + 1.0) + (amplitude - 1.0) * cosine - root,
                ]
            }
            BiquadShape::HighShelf { gain_in_decibels } => {
                let amplitude = 10.0_f64.powf(gain_in_decibels / 40.0);
                let alpha = sine / 2.0 * SQRT_2;
                let root = 2.0 * amplitude.sqrt() * alpha;
                [
                    amplitude * ((amplitude + 1.0) + (amplitude - 1.0) * cosine + root),
                    -2.0 * amplitude * ((amplitude - 1.0) + (amplitude + 1.0) * cosine),
                    amplitude * ((amplitude + 1.0) + (amplitude - 1.0) * cosine - root),
                    (amplitude + 1.0) - (amplitude - 1.0) * cosine + root,
                    2.0 * ((amplitude - 1.0) - (amplitude + 1.0) * cosine),
                    (amplitude + 1.0) - (amplitude - 1.0) * cosine - root,
                ]
            }
            BiquadShape::HighPass { quality } => {
                let alpha = sine / (2.0 * quality);
                [
                    (1.0 + cosine) / 2.0,
                    -(1.0 + cosine),
                    (1.0 + cosine) / 2.0,
                    1.0 + alpha,
                    -2.0 * cosine,
                    1.0 - alpha,
                ]
            }
            BiquadShape::LowPass { quality } => {
                let alpha = sine / (2.0 * quality);
                [
                    (1.0 - cosine) / 2.0,
                    1.0 - cosine,
                    (1.0 - cosine) / 2.0,
                    1.0 + alpha,
                    -2.0 * cosine,
                    1.0 - alpha,
                ]
            }
        };
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    /// How much the filter multiplies a sine at `frequency_in_hertz` (its
    /// magnitude response).
    pub(crate) fn gain_at(&self, frequency_in_hertz: f64, sample_rate_in_hertz: u32) -> f64 {
        let angle = 2.0 * PI * frequency_in_hertz / f64::from(sample_rate_in_hertz);
        // H(z) with z = e^{jω}: (b0 + b1 z⁻¹ + b2 z⁻²) / (1 + a1 z⁻¹ + a2 z⁻²).
        let (sine_1, cosine_1) = angle.sin_cos();
        let (sine_2, cosine_2) = (2.0 * angle).sin_cos();
        let numerator = (
            self.b0 + self.b1 * cosine_1 + self.b2 * cosine_2,
            -(self.b1 * sine_1 + self.b2 * sine_2),
        );
        let denominator = (
            1.0 + self.a1 * cosine_1 + self.a2 * cosine_2,
            -(self.a1 * sine_1 + self.a2 * sine_2),
        );
        (numerator.0.hypot(numerator.1)) / (denominator.0.hypot(denominator.1))
    }
}

/// One biquad running over interleaved stereo sound, with each channel's memory.
#[derive(Debug, Clone)]
struct RunningBiquad {
    coefficients: BiquadCoefficients,
    /// The two state values of each channel.
    states: [[f64; 2]; STEREO_CHANNEL_COUNT],
}

impl RunningBiquad {
    fn new(coefficients: BiquadCoefficients) -> Self {
        Self {
            coefficients,
            states: [[0.0; 2]; STEREO_CHANNEL_COUNT],
        }
    }

    fn filter(&mut self, interleaved: &mut [f32]) {
        let BiquadCoefficients { b0, b1, b2, a1, a2 } = self.coefficients;
        let (frames, _) = interleaved.as_chunks_mut::<STEREO_CHANNEL_COUNT>();
        for frame in frames {
            for (sample, state) in frame.iter_mut().zip(&mut self.states) {
                let input = f64::from(*sample);
                let output = b0 * input + state[0];
                state[0] = b1 * input - a1 * output + state[1];
                state[1] = b2 * input - a2 * output;
                *sample = output as f32;
            }
        }
    }
}

/// The filters making `equalizer` at `sample_rate_in_hertz`, in order: low cut,
/// low shelf, middle bell, high shelf, high cut. Bands at 0 dB are left out, and
/// so is a high cut the sample rate cannot hear anyway.
pub(crate) fn equalizer_filters(
    equalizer: &Equalizer,
    sample_rate_in_hertz: u32,
) -> Vec<BiquadCoefficients> {
    let mut filters = Vec::new();
    let filter = |shape, frequency: f32| {
        BiquadCoefficients::new(shape, f64::from(frequency), sample_rate_in_hertz)
    };
    if let Some(low_cut) = equalizer.low_cut_in_hertz {
        for quality in BUTTERWORTH_FOURTH_ORDER_QUALITIES {
            filters.push(filter(BiquadShape::HighPass { quality }, low_cut));
        }
    }
    let bands = [
        (
            equalizer.low_gain_in_decibels,
            equalizer.low_frequency_in_hertz,
            BiquadShape::LowShelf {
                gain_in_decibels: f64::from(equalizer.low_gain_in_decibels),
            },
        ),
        (
            equalizer.mid_gain_in_decibels,
            equalizer.mid_frequency_in_hertz,
            BiquadShape::Peaking {
                gain_in_decibels: f64::from(equalizer.mid_gain_in_decibels),
                quality: MIDDLE_BAND_QUALITY,
            },
        ),
        (
            equalizer.high_gain_in_decibels,
            equalizer.high_frequency_in_hertz,
            BiquadShape::HighShelf {
                gain_in_decibels: f64::from(equalizer.high_gain_in_decibels),
            },
        ),
    ];
    for (gain, frequency, shape) in bands {
        if gain.abs() >= SMALLEST_AUDIBLE_GAIN_IN_DECIBELS {
            filters.push(filter(shape, frequency));
        }
    }
    let highest_frequency =
        f64::from(sample_rate_in_hertz) * HIGHEST_FREQUENCY_FRACTION_OF_SAMPLE_RATE;
    if let Some(high_cut) = equalizer
        .high_cut_in_hertz
        .filter(|&high_cut| f64::from(high_cut) < highest_frequency)
    {
        for quality in BUTTERWORTH_FOURTH_ORDER_QUALITIES {
            filters.push(filter(BiquadShape::LowPass { quality }, high_cut));
        }
    }
    filters
}

/// Applies `equalizer` to interleaved stereo sound, in place.
pub fn apply_equalizer(interleaved: &mut [f32], sample_rate_in_hertz: u32, equalizer: &Equalizer) {
    for coefficients in equalizer_filters(equalizer, sample_rate_in_hertz) {
        RunningBiquad::new(coefficients).filter(interleaved);
    }
}

/// How much `equalizer` multiplies a sine at `frequency_in_hertz`, in decibels.
pub fn equalizer_response_in_decibels(
    equalizer: &Equalizer,
    sample_rate_in_hertz: u32,
    frequency_in_hertz: f64,
) -> f64 {
    let gain: f64 = equalizer_filters(equalizer, sample_rate_in_hertz)
        .iter()
        .map(|filter| filter.gain_at(frequency_in_hertz, sample_rate_in_hertz))
        .product();
    20.0 * gain.max(1e-12).log10()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_patterns::tone_strength;

    const SAMPLE_RATE: u32 = 48_000;

    fn stereo_sine(frequency_in_hertz: f64, sample_count: usize) -> Vec<f32> {
        (0..sample_count)
            .flat_map(|index| {
                let value = (0.25
                    * (2.0 * PI * frequency_in_hertz * index as f64 / f64::from(SAMPLE_RATE)).sin())
                    as f32;
                [value, value]
            })
            .collect()
    }

    /// The level change of a sine through the equaliser, measured on the sound.
    fn measured_gain_in_decibels(equalizer: &Equalizer, frequency_in_hertz: f64) -> f64 {
        let mut sound = stereo_sine(frequency_in_hertz, SAMPLE_RATE as usize);
        let before = tone_strength(
            &sound.iter().step_by(2).copied().collect::<Vec<_>>()[24_000..],
            SAMPLE_RATE,
            frequency_in_hertz as f32,
        );
        apply_equalizer(&mut sound, SAMPLE_RATE, equalizer);
        let after = tone_strength(
            // Half a second in: the filters have settled.
            &sound.iter().step_by(2).copied().collect::<Vec<_>>()[24_000..],
            SAMPLE_RATE,
            frequency_in_hertz as f32,
        );
        // Strengths are squared amplitudes.
        10.0 * f64::from(after / before).log10()
    }

    #[test]
    fn a_flat_equalizer_changes_nothing() {
        let mut sound = stereo_sine(440.0, 1_000);
        let original = sound.clone();
        apply_equalizer(&mut sound, SAMPLE_RATE, &Equalizer::FLAT);
        assert_eq!(sound, original);
        assert!(equalizer_filters(&Equalizer::FLAT, SAMPLE_RATE).is_empty());
    }

    #[test]
    fn each_band_boosts_its_own_frequencies_only() {
        let low = Equalizer {
            low_gain_in_decibels: 12.0,
            ..Equalizer::FLAT
        };
        let mid = Equalizer {
            mid_gain_in_decibels: -12.0,
            ..Equalizer::FLAT
        };
        let high = Equalizer {
            high_gain_in_decibels: 9.0,
            ..Equalizer::FLAT
        };
        let response = |equalizer: &Equalizer, frequency| {
            equalizer_response_in_decibels(equalizer, SAMPLE_RATE, frequency)
        };
        // Deep in its band, a shelf reaches its full gain; far away, nothing.
        assert!(
            (response(&low, 30.0) - 12.0).abs() < 0.3,
            "{}",
            response(&low, 30.0)
        );
        assert!(response(&low, 4_000.0).abs() < 0.3);
        // A bell reaches its gain at its centre.
        assert!((response(&mid, 1_000.0) + 12.0).abs() < 0.01);
        assert!(response(&mid, 50.0).abs() < 0.5);
        assert!(response(&mid, 15_000.0).abs() < 0.5);
        assert!((response(&high, 16_000.0) - 9.0).abs() < 0.5);
        assert!(response(&high, 100.0).abs() < 0.1);
        // At the shelf's own frequency, half the gain.
        assert!(
            (response(&low, 250.0) - 6.0).abs() < 0.3,
            "{}",
            response(&low, 250.0)
        );
    }

    #[test]
    fn the_sound_follows_the_computed_response() {
        let equalizer = Equalizer {
            low_gain_in_decibels: 6.0,
            mid_gain_in_decibels: -9.0,
            high_gain_in_decibels: 4.0,
            ..Equalizer::FLAT
        };
        for frequency in [60.0, 1_000.0, 3_000.0, 12_000.0] {
            let expected = equalizer_response_in_decibels(&equalizer, SAMPLE_RATE, frequency);
            let measured = measured_gain_in_decibels(&equalizer, frequency);
            assert!(
                (expected - measured).abs() < 0.2,
                "{frequency} Hz: expected {expected:.2} dB, measured {measured:.2} dB"
            );
        }
    }

    #[test]
    fn cuts_remove_what_is_outside_the_telephone_band() {
        let telephone = Equalizer {
            low_cut_in_hertz: Some(300.0),
            high_cut_in_hertz: Some(3_400.0),
            ..Equalizer::FLAT
        };
        let response =
            |frequency| equalizer_response_in_decibels(&telephone, SAMPLE_RATE, frequency);
        // A Butterworth filter is 3 dB down at its frequency, 24 dB per octave beyond.
        assert!((response(300.0) + 3.0).abs() < 0.3, "{}", response(300.0));
        assert!(
            (response(3_400.0) + 3.0).abs() < 0.3,
            "{}",
            response(3_400.0)
        );
        assert!(response(1_000.0).abs() < 0.2);
        assert!(response(75.0) < -45.0, "{}", response(75.0));
        assert!(response(13_600.0) < -45.0, "{}", response(13_600.0));
        let measured = measured_gain_in_decibels(&telephone, 100.0);
        assert!(measured < -35.0, "{measured}");
    }

    #[test]
    fn a_high_cut_above_what_the_rate_holds_is_left_out() {
        let equalizer = Equalizer {
            high_cut_in_hertz: Some(12_000.0),
            ..Equalizer::FLAT
        };
        assert_eq!(equalizer_filters(&equalizer, 48_000).len(), 2);
        // At 16 kHz (speech recognition), 12 kHz does not exist.
        assert!(equalizer_filters(&equalizer, 16_000).is_empty());
    }
}
