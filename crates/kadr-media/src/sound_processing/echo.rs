//! The echo: a delay line feeding back into itself.
//!
//! What enters the line is the sound plus the line's own output scaled by the
//! feedback, so each repeat is the previous one, quieter:
//!
//! ```text
//! line[n] = sound[n] + feedback × line[n − delay]
//! result[n] = sound[n] + volume × line[n − delay]
//! ```
//!
//! A sound at time 0 comes back at `delay` with `volume`, at `2 × delay` with
//! `volume × feedback`, and so on. The delay is rounded to whole samples.

use kadr_core::sound_effect::Echo;

use crate::audio_buffer::STEREO_CHANNEL_COUNT;

/// The echo's delay in whole samples (at least one).
pub(crate) fn delay_in_samples(echo: &Echo, sample_rate_in_hertz: u32) -> usize {
    ((f64::from(echo.delay_in_seconds) * f64::from(sample_rate_in_hertz)).round() as usize).max(1)
}

/// Applies `echo` to interleaved stereo sound, in place. The repeats that would
/// sound after the end are cut, like the rest of the clip's sound.
pub fn apply_echo(interleaved: &mut [f32], sample_rate_in_hertz: u32, echo: &Echo) {
    let delay = delay_in_samples(echo, sample_rate_in_hertz);
    let feedback = echo.feedback_fraction;
    let volume = echo.volume_fraction;
    // The line's last `delay` values, per channel, as a ring.
    let mut line = vec![0.0_f32; delay * STEREO_CHANNEL_COUNT];
    let mut position = 0;
    let (frames, _) = interleaved.as_chunks_mut::<STEREO_CHANNEL_COUNT>();
    for frame in frames {
        for (channel, sample) in frame.iter_mut().enumerate() {
            let slot = &mut line[position * STEREO_CHANNEL_COUNT + channel];
            let delayed = *slot;
            *slot = *sample + feedback * delayed;
            *sample += volume * delayed;
        }
        position = (position + 1) % delay;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: u32 = 48_000;

    fn impulse(frame_count: usize) -> Vec<f32> {
        let mut sound = vec![0.0; frame_count * 2];
        sound[0] = 1.0;
        sound[1] = 0.5;
        sound
    }

    #[test]
    fn repeats_come_at_each_delay_each_quieter_by_the_feedback() {
        let echo = Echo {
            delay_in_seconds: 0.25,
            feedback_fraction: 0.5,
            volume_fraction: 0.8,
        };
        let mut sound = impulse(48_000);

        apply_echo(&mut sound, SAMPLE_RATE, &echo);

        let delay = 12_000;
        assert_eq!(delay_in_samples(&echo, SAMPLE_RATE), delay);
        let left: Vec<f32> = sound.iter().step_by(2).copied().collect();
        assert_eq!(left[0], 1.0);
        assert!((left[delay] - 0.8).abs() < 1e-6);
        assert!((left[2 * delay] - 0.4).abs() < 1e-6);
        assert!((left[3 * delay] - 0.2).abs() < 1e-6);
        // Nothing anywhere else.
        for (index, value) in left.iter().enumerate() {
            if index % delay != 0 {
                assert_eq!(*value, 0.0, "sample {index}");
            }
        }
        // Each channel echoes its own sound.
        assert!((sound[delay * 2 + 1] - 0.4).abs() < 1e-6);
    }

    #[test]
    fn without_feedback_there_is_one_repeat() {
        let echo = Echo {
            delay_in_seconds: 0.01,
            feedback_fraction: 0.0,
            volume_fraction: 1.0,
        };
        let mut sound = impulse(2_000);

        apply_echo(&mut sound, SAMPLE_RATE, &echo);

        let nonzero: Vec<usize> = sound
            .iter()
            .step_by(2)
            .enumerate()
            .filter(|(_, value)| **value != 0.0)
            .map(|(index, _)| index)
            .collect();
        assert_eq!(nonzero, vec![0, 480]);
    }
}
