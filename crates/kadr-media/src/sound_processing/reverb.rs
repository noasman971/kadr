//! The reverb: a Freeverb-style reverberator (Jezar at Dreampoint, 2000,
//! public domain), the classic Schroeder–Moorer design.
//!
//! The sound, mixed to mono and scaled down, feeds eight parallel **comb
//! filters** per channel: delay lines of 25 to 37 ms feeding back through a
//! one-pole low-pass (the walls absorbing the highs). Their sum goes through four
//! **all-pass filters** in a row, which blur the echoes into a smooth tail
//! without colouring it. The right channel's lines are slightly longer than the
//! left's (23 samples at 44.1 kHz), which makes the room wide.
//!
//! Every delay is Freeverb's at 44.1 kHz, scaled to the sound's sample rate, so
//! the room sounds the same at any rate.

use kadr_core::sound_effect::Reverb;

use crate::audio_buffer::STEREO_CHANNEL_COUNT;

/// The comb filters' delays at 44.1 kHz, in samples (left channel).
const COMB_DELAYS_AT_44100_HERTZ: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
/// The all-pass filters' delays at 44.1 kHz, in samples (left channel).
const ALL_PASS_DELAYS_AT_44100_HERTZ: [usize; 4] = [556, 441, 341, 225];
/// How much longer the right channel's lines are, at 44.1 kHz.
const STEREO_SPREAD_AT_44100_HERTZ: usize = 23;
/// The sample rate Freeverb's delays were tuned at.
const TUNING_SAMPLE_RATE_IN_HERTZ: f64 = 44_100.0;
/// The level of the sound entering the combs (eight of them add up).
const INPUT_GAIN: f32 = 0.015;
/// The level of the room's sound in the result.
const WET_GAIN: f32 = 3.0;
/// Comb feedback for the smallest and the largest room.
const SMALLEST_ROOM_FEEDBACK: f32 = 0.7;
/// How much a larger room adds to the comb feedback.
const ROOM_FEEDBACK_RANGE: f32 = 0.28;
/// How much damping the walls can add.
const DAMPING_RANGE: f32 = 0.4;
/// The all-pass filters' feedback.
const ALL_PASS_FEEDBACK: f32 = 0.5;
/// Values this small are set to zero: as a tail dies away, numbers far below
/// what can be heard ("denormals") would make the processor crawl.
const SMALLEST_KEPT_VALUE: f32 = 1e-20;

/// A comb filter with a damped feedback.
#[derive(Debug, Clone)]
struct CombFilter {
    line: Vec<f32>,
    position: usize,
    filter_store: f32,
}

impl CombFilter {
    fn new(length: usize) -> Self {
        Self {
            line: vec![0.0; length.max(1)],
            position: 0,
            filter_store: 0.0,
        }
    }

    fn process(&mut self, input: f32, feedback: f32, damping: f32) -> f32 {
        let output = self.line[self.position];
        self.filter_store = flush_tiny(output * (1.0 - damping) + self.filter_store * damping);
        self.line[self.position] = input + self.filter_store * feedback;
        self.position = (self.position + 1) % self.line.len();
        output
    }
}

/// An all-pass filter.
#[derive(Debug, Clone)]
struct AllPassFilter {
    line: Vec<f32>,
    position: usize,
}

impl AllPassFilter {
    fn new(length: usize) -> Self {
        Self {
            line: vec![0.0; length.max(1)],
            position: 0,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let delayed = self.line[self.position];
        let output = delayed - input;
        self.line[self.position] = flush_tiny(input + delayed * ALL_PASS_FEEDBACK);
        self.position = (self.position + 1) % self.line.len();
        output
    }
}

fn flush_tiny(value: f32) -> f32 {
    if value.abs() < SMALLEST_KEPT_VALUE {
        0.0
    } else {
        value
    }
}

/// One channel's filters.
#[derive(Debug, Clone)]
struct ChannelRoom {
    combs: Vec<CombFilter>,
    all_passes: Vec<AllPassFilter>,
}

impl ChannelRoom {
    fn new(sample_rate_in_hertz: u32, spread_at_44100_hertz: usize) -> Self {
        let scaled = |delay: usize| {
            ((delay + spread_at_44100_hertz) as f64 * f64::from(sample_rate_in_hertz)
                / TUNING_SAMPLE_RATE_IN_HERTZ)
                .round() as usize
        };
        Self {
            combs: COMB_DELAYS_AT_44100_HERTZ
                .iter()
                .map(|&delay| CombFilter::new(scaled(delay)))
                .collect(),
            all_passes: ALL_PASS_DELAYS_AT_44100_HERTZ
                .iter()
                .map(|&delay| AllPassFilter::new(scaled(delay)))
                .collect(),
        }
    }

    fn process(&mut self, input: f32, feedback: f32, damping: f32) -> f32 {
        let mut output: f32 = self
            .combs
            .iter_mut()
            .map(|comb| comb.process(input, feedback, damping))
            .sum();
        for all_pass in &mut self.all_passes {
            output = all_pass.process(output);
        }
        output
    }
}

/// Applies `reverb` to interleaved stereo sound, in place. The tail that would
/// sound after the end is cut, like the rest of the clip's sound.
pub fn apply_reverb(interleaved: &mut [f32], sample_rate_in_hertz: u32, reverb: &Reverb) {
    let feedback = SMALLEST_ROOM_FEEDBACK + ROOM_FEEDBACK_RANGE * reverb.room_size_fraction;
    let damping = DAMPING_RANGE * reverb.damping_fraction;
    let wet_level = WET_GAIN * reverb.mix_fraction;
    let dry_level = 1.0 - reverb.mix_fraction;
    let mut rooms = [
        ChannelRoom::new(sample_rate_in_hertz, 0),
        ChannelRoom::new(sample_rate_in_hertz, STEREO_SPREAD_AT_44100_HERTZ),
    ];
    let (frames, _) = interleaved.as_chunks_mut::<STEREO_CHANNEL_COUNT>();
    for frame in frames {
        let input = (frame[0] + frame[1]) * INPUT_GAIN;
        for (sample, room) in frame.iter_mut().zip(&mut rooms) {
            let wet = room.process(input, feedback, damping);
            *sample = *sample * dry_level + wet * wet_level;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: u32 = 48_000;

    fn root_mean_square(values: &[f32]) -> f32 {
        (values.iter().map(|value| value * value).sum::<f32>() / values.len() as f32).sqrt()
    }

    /// Repeatable noise without a random number crate.
    fn noise(frame_count: usize) -> Vec<f32> {
        let mut state = 0x1234_5678_u32;
        (0..frame_count * 2)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state as f32 / u32::MAX as f32 - 0.5) * 0.5
            })
            .collect()
    }

    #[test]
    fn no_mix_changes_nothing() {
        let mut sound = noise(10_000);
        let original = sound.clone();
        apply_reverb(
            &mut sound,
            SAMPLE_RATE,
            &Reverb {
                mix_fraction: 0.0,
                ..Reverb::DEFAULT
            },
        );
        assert_eq!(sound, original);
    }

    #[test]
    fn a_click_leaves_a_tail_that_dies_away_longer_in_a_larger_room() {
        let tail_after = |room_size_fraction: f32| {
            let mut sound = vec![0.0_f32; 2 * SAMPLE_RATE as usize * 3];
            sound[0] = 1.0;
            sound[1] = 1.0;
            apply_reverb(
                &mut sound,
                SAMPLE_RATE,
                &Reverb {
                    room_size_fraction,
                    damping_fraction: 0.5,
                    mix_fraction: 1.0,
                },
            );
            let left: Vec<f32> = sound.iter().step_by(2).copied().collect();
            let second = SAMPLE_RATE as usize;
            (
                root_mean_square(&left[..second / 10]),
                root_mean_square(&left[second..second + second / 10]),
            )
        };
        let (small_start, small_later) = tail_after(0.2);
        let (large_start, large_later) = tail_after(0.95);
        // The room answers at once, then fades.
        assert!(small_start > 1e-3 && large_start > 1e-3);
        assert!(
            small_later < small_start / 100.0,
            "{small_later} vs {small_start}"
        );
        // A larger room rings much longer.
        assert!(
            large_later > small_later * 10.0,
            "{large_later} vs {small_later}"
        );
        assert!(large_later < large_start);
    }

    #[test]
    fn the_room_is_about_as_loud_as_the_sound_and_wide() {
        let mut sound = noise(SAMPLE_RATE as usize * 2);
        let level_before = root_mean_square(&sound);
        apply_reverb(
            &mut sound,
            SAMPLE_RATE,
            &Reverb {
                mix_fraction: 1.0,
                ..Reverb::DEFAULT
            },
        );
        let level_after = root_mean_square(&sound[SAMPLE_RATE as usize..]);
        let ratio = level_after / level_before;
        assert!((0.25..4.0).contains(&ratio), "{ratio}");
        // Left and right differ: the room is wide.
        let left: Vec<f32> = sound.iter().step_by(2).copied().collect();
        let right: Vec<f32> = sound.iter().skip(1).step_by(2).copied().collect();
        let difference: Vec<f32> = left.iter().zip(&right).map(|(l, r)| l - r).collect();
        assert!(root_mean_square(&difference) > level_after * 0.1);
    }
}
