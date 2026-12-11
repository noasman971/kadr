//! Raising or lowering the pitch without changing the length.
//!
//! Two steps that each change what the other must not:
//!
//! 1. The sound is made longer by the frequency ratio, keeping its pitch
//!    (the WSOLA time stretch of [`super::time_stretch`]): an octave up first
//!    makes it twice as long.
//! 2. It is then squeezed back to its original length like a tape played faster
//!    ([`super::resampling::resample_to_length`]): twice as fast, an octave up.
//!
//! Lowering the pitch does the opposite (shorter, then slower). The result has
//! exactly as many samples as the sound, so the clip stays in sync.

use kadr_core::sound_effect::PitchShift;

use super::resampling::resample_to_length;
use super::time_stretch::stretch_stereo;
use crate::audio_buffer::STEREO_CHANNEL_COUNT;

/// Shifts smaller than this (a hundredth of a semitone) change nothing audible.
const SMALLEST_AUDIBLE_SHIFT_IN_SEMITONES: f32 = 0.01;

/// The sound of interleaved stereo `interleaved` shifted by `pitch_shift`, with
/// the same number of samples.
pub fn shift_pitch(
    interleaved: &[f32],
    sample_rate_in_hertz: u32,
    pitch_shift: &PitchShift,
) -> Vec<f32> {
    if pitch_shift.semitones.abs() < SMALLEST_AUDIBLE_SHIFT_IN_SEMITONES {
        return interleaved.to_vec();
    }
    let frame_count = interleaved.len() / STEREO_CHANNEL_COUNT;
    let ratio = pitch_shift.frequency_ratio();
    // Playing at 1/ratio makes the sound `ratio` times longer, at the same pitch.
    let stretched = stretch_stereo(interleaved, sample_rate_in_hertz, 1.0 / ratio);
    resample_to_length(&stretched, frame_count)
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use super::*;
    use crate::test_patterns::tone_strength;

    const SAMPLE_RATE: u32 = 48_000;

    fn stereo_sine(frequency_in_hertz: f64, frame_count: usize) -> Vec<f32> {
        (0..frame_count)
            .flat_map(|index| {
                let value = (0.5
                    * (2.0 * PI * frequency_in_hertz * index as f64 / f64::from(SAMPLE_RATE)).sin())
                    as f32;
                [value, value]
            })
            .collect()
    }

    /// The loudest frequency of `samples`, from a Hann-windowed FFT, refined
    /// between bins with a parabola through the peak and its neighbours.
    fn loudest_frequency(samples: &[f32]) -> f64 {
        use rustfft::FftPlanner;
        use rustfft::num_complex::Complex;

        let length = samples.len().next_power_of_two() / 2;
        let mut spectrum: Vec<Complex<f64>> = samples[..length]
            .iter()
            .enumerate()
            .map(|(index, &value)| {
                let window = 0.5 - 0.5 * (2.0 * PI * index as f64 / length as f64).cos();
                Complex::new(f64::from(value) * window, 0.0)
            })
            .collect();
        FftPlanner::new()
            .plan_fft_forward(length)
            .process(&mut spectrum);
        let magnitudes: Vec<f64> = spectrum[..length / 2]
            .iter()
            .map(|bin| bin.norm())
            .collect();
        let peak = (1..magnitudes.len() - 1)
            .max_by(|&first, &second| magnitudes[first].total_cmp(&magnitudes[second]))
            .unwrap_or(1);
        let (before, at, after) = (
            magnitudes[peak - 1].ln(),
            magnitudes[peak].ln(),
            magnitudes[peak + 1].ln(),
        );
        let offset = 0.5 * (before - after) / (before - 2.0 * at + after);
        (peak as f64 + offset) * f64::from(SAMPLE_RATE) / length as f64
    }

    #[test]
    fn no_shift_changes_nothing() {
        let sound = stereo_sine(440.0, 4_800);
        assert_eq!(
            shift_pitch(&sound, SAMPLE_RATE, &PitchShift { semitones: 0.0 }),
            sound
        );
    }

    #[test]
    fn the_pitch_moves_by_the_semitones_and_the_length_stays() {
        let sound = stereo_sine(440.0, SAMPLE_RATE as usize * 2);
        for semitones in [12.0_f32, 7.0, -5.0, -12.0] {
            let shifted = shift_pitch(&sound, SAMPLE_RATE, &PitchShift { semitones });
            assert_eq!(shifted.len(), sound.len(), "{semitones} semitones");

            let left: Vec<f32> = shifted.iter().step_by(2).copied().collect();
            let middle = &left[left.len() / 4..left.len() * 3 / 4];
            let expected = 440.0 * 2.0_f64.powf(f64::from(semitones) / 12.0);
            let found = loudest_frequency(middle);
            // Within a sixth of a semitone (1 %).
            assert!(
                (found / expected - 1.0).abs() < 0.01,
                "{semitones} semitones: {found:.1} Hz, expected {expected:.1} Hz"
            );
            // The original pitch is gone.
            assert!(
                tone_strength(middle, SAMPLE_RATE, 440.0)
                    < tone_strength(middle, SAMPLE_RATE, expected as f32) / 20.0,
                "{semitones} semitones keeps 440 Hz"
            );
        }
    }
}
