//! Changing the sample rate of stereo sound (for example 44.1 kHz → 48 kHz), or
//! squeezing or stretching it to an exact length like a tape played faster or
//! slower (its pitch follows).
//!
//! FFmpeg's `aresample` changes rates on desktop; on Android, and for every speed
//! change that does not keep the pitch, Kadr does it itself with the classic
//! **windowed-sinc interpolation** (J. O. Smith, "Digital Audio Resampling",
//! CCRMA, 2002):
//!
//! 1. Each output sample sits at a fractional position of the input
//!    (`output_index × input_units / output_units`, computed exactly with
//!    integers), counted from the input's start, or from the sample a range
//!    starts at ([`StereoResampler::starting_at`]): the same range converted
//!    with more or less sound before it gives the same samples.
//! 2. Its value is the sum of the input samples around that position, each
//!    weighted by the ideal low-pass filter `sinc`, cut to a few samples on each
//!    side by a Blackman window so that it stays short.
//! 3. When there are fewer output samples than input samples, the filter's
//!    cut-off moves down to the new Nyquist frequency, so that frequencies the
//!    result cannot hold are removed instead of folding back as noise (aliasing).
//!
//! The weights are precomputed in a table (`KERNEL_STEPS_PER_SAMPLE` steps per
//! input sample) and interpolated linearly.
//!
//! [`StereoResampler`] converts a sound held whole; [`StreamingResampler`] gives
//! the same samples for a sound that comes piece by piece, for long files.

use std::f64::consts::PI;

use crate::audio_buffer::STEREO_CHANNEL_COUNT;

/// Input samples used on each side of an output position, at the same or a
/// higher rate. More is cleaner and slower; 16 keeps every alias below −80 dB.
const KERNEL_HALF_WIDTH_IN_SAMPLES: usize = 16;
/// Resolution of the precomputed kernel table.
const KERNEL_STEPS_PER_SAMPLE: usize = 256;
/// Slightly below the Nyquist frequency, so the window's transition band stays
/// out of the audible top octave's aliases.
const CUT_OFF_FRACTION_OF_NYQUIST: f64 = 0.95;

/// A converter from one fixed number of samples per second (or per sound) to
/// another.
#[derive(Debug, Clone)]
pub struct StereoResampler {
    /// Input samples for `output_units` output samples: the input rate, or the
    /// input's length.
    input_units: u64,
    /// Output samples for `input_units` input samples.
    output_units: u64,
    /// The input sample the first output one stands on.
    first_input_frame: u64,
    /// Input samples used on each side, widened when there are fewer output samples.
    half_width_in_input_samples: usize,
    /// The windowed sinc from distance 0 to `half_width_in_input_samples`.
    kernel_table: Vec<f32>,
}

impl StereoResampler {
    /// A converter from `input_rate_in_hertz` to `output_rate_in_hertz`: the
    /// sound lasts as long and keeps its pitch.
    pub fn new(input_rate_in_hertz: u32, output_rate_in_hertz: u32) -> Self {
        Self::with_ratio(
            u64::from(input_rate_in_hertz),
            u64::from(output_rate_in_hertz),
        )
    }

    /// A converter turning `input_frame_count` samples per channel into exactly
    /// `output_frame_count`, played at the same rate: fewer samples play faster
    /// and higher, more play slower and lower, like a tape.
    pub fn fitting_length(input_frame_count: usize, output_frame_count: usize) -> Self {
        Self::with_ratio(input_frame_count as u64, output_frame_count as u64)
    }

    fn with_ratio(input_units: u64, output_units: u64) -> Self {
        let cut_off = cut_off_between(input_units, output_units);
        let output_per_input = output_units as f64 / input_units.max(1) as f64;
        // A lower cut-off needs a proportionally longer filter for the same sharpness.
        let half_width_in_input_samples = (KERNEL_HALF_WIDTH_IN_SAMPLES as f64
            / output_per_input.clamp(f64::MIN_POSITIVE, 1.0))
        .ceil()
        .min(f64::from(u16::MAX)) as usize;
        let table_length = half_width_in_input_samples * KERNEL_STEPS_PER_SAMPLE + 1;
        let kernel_table = (0..table_length)
            .map(|step| {
                let distance = step as f64 / KERNEL_STEPS_PER_SAMPLE as f64;
                windowed_sinc(distance, cut_off, half_width_in_input_samples as f64) as f32
            })
            .collect();
        Self {
            input_units,
            output_units,
            first_input_frame: 0,
            half_width_in_input_samples,
            kernel_table,
        }
    }

    /// The same converter with its first output sample exactly on input sample
    /// `first_input_frame`. The input before it is not given, but it still
    /// counts in the samples around the first ones.
    #[must_use]
    pub fn starting_at(mut self, first_input_frame: u64) -> Self {
        self.first_input_frame = first_input_frame;
        self
    }

    /// Converts interleaved stereo samples. With [`Self::new`], the result lasts
    /// as long as the input (rounded up to whole output samples); with
    /// [`Self::fitting_length`], it has exactly the length asked for.
    pub fn resample(&self, interleaved_input: &[f32]) -> Vec<f32> {
        if self.is_a_copy() {
            return without_the_first(interleaved_input, self.first_input_frame).to_vec();
        }
        let input_frame_count = interleaved_input.len() / STEREO_CHANNEL_COUNT;
        let output_frame_count = self.output_frame_count_for(input_frame_count as u64);
        let mut output = Vec::with_capacity(output_frame_count as usize * STEREO_CHANNEL_COUNT);
        for output_index in 0..output_frame_count {
            let (whole_position, fraction) = self.input_position_of(output_index);
            output.extend(self.interpolate_at(
                interleaved_input,
                whole_position as usize,
                fraction,
            ));
        }
        output
    }

    /// Whether the output is the input.
    fn is_a_copy(&self) -> bool {
        self.input_units == self.output_units || self.input_units == 0
    }

    /// Output samples per channel lasting `input_frame_count` input samples, less
    /// those before the first one converted (rounded up).
    fn output_frame_count_for(&self, input_frame_count: u64) -> u64 {
        let converted_frame_count = input_frame_count.saturating_sub(self.first_input_frame);
        (u128::from(converted_frame_count) * u128::from(self.output_units))
            .div_ceil(u128::from(self.input_units)) as u64
    }

    /// The exact position of output sample `output_index` in the input, as a
    /// whole part and a fraction.
    fn input_position_of(&self, output_index: u64) -> (u64, f64) {
        let scaled_position = u128::from(output_index) * u128::from(self.input_units);
        let whole_position =
            self.first_input_frame + (scaled_position / u128::from(self.output_units)) as u64;
        let fraction =
            (scaled_position % u128::from(self.output_units)) as f64 / self.output_units as f64;
        (whole_position, fraction)
    }

    /// The value of both channels at `whole_position + fraction` in the input.
    fn interpolate_at(
        &self,
        interleaved_input: &[f32],
        whole_position: usize,
        fraction: f64,
    ) -> [f32; 2] {
        let input_frame_count = interleaved_input.len() / STEREO_CHANNEL_COUNT;
        let first_tap = whole_position.saturating_sub(self.half_width_in_input_samples - 1);
        let last_tap = (whole_position + self.half_width_in_input_samples)
            .min(input_frame_count.saturating_sub(1));
        let mut sums = [0.0_f32; 2];
        for tap in first_tap..=last_tap {
            let distance = (tap as f64 - whole_position as f64 - fraction).abs();
            let weight = self.kernel_at(distance);
            sums[0] += interleaved_input[tap * STEREO_CHANNEL_COUNT] * weight;
            sums[1] += interleaved_input[tap * STEREO_CHANNEL_COUNT + 1] * weight;
        }
        sums
    }

    /// The kernel at `distance` input samples, interpolated in the table.
    fn kernel_at(&self, distance: f64) -> f32 {
        let table_position = distance * KERNEL_STEPS_PER_SAMPLE as f64;
        let index = table_position.floor() as usize;
        let Some(&before) = self.kernel_table.get(index) else {
            return 0.0;
        };
        let after = self.kernel_table.get(index + 1).copied().unwrap_or(0.0);
        let blend = (table_position - index as f64) as f32;
        before + (after - before) * blend
    }
}

/// `interleaved_samples` without the first `frame_count` samples per channel.
fn without_the_first(interleaved_samples: &[f32], frame_count: u64) -> &[f32] {
    let left_out = usize::try_from(frame_count)
        .unwrap_or(usize::MAX)
        .saturating_mul(STEREO_CHANNEL_COUNT);
    interleaved_samples.get(left_out..).unwrap_or_default()
}

/// Changes the sample rate of a sound that comes piece by piece. Whatever the
/// pieces, the samples given are exactly those [`StereoResampler::resample`]
/// gives for the whole sound: each keeps its exact position counted from the
/// start, and waits until every input sample around it has come. Only the few
/// input samples the next ones need are held.
#[derive(Debug, Clone)]
pub struct StreamingResampler {
    resampler: StereoResampler,
    /// The input still needed, interleaved.
    kept_input: Vec<f32>,
    /// Where `kept_input` starts in the whole input, in samples per channel (what
    /// is copied is not kept: the end of the input so far).
    first_kept_frame: u64,
    /// Output samples per channel given so far.
    given_frame_count: u64,
}

impl StreamingResampler {
    /// A converter from `input_rate_in_hertz` to `output_rate_in_hertz` (at
    /// least 1).
    pub fn new(input_rate_in_hertz: u32, output_rate_in_hertz: u32) -> Self {
        Self {
            resampler: StereoResampler::new(input_rate_in_hertz, output_rate_in_hertz.max(1)),
            kept_input: Vec::new(),
            first_kept_frame: 0,
            given_frame_count: 0,
        }
    }

    /// The same converter with its first output sample exactly on input sample
    /// `first_input_frame`, as [`StereoResampler::starting_at`]: call it before
    /// any [`Self::push`].
    #[must_use]
    pub fn starting_at(mut self, first_input_frame: u64) -> Self {
        self.resampler = self.resampler.starting_at(first_input_frame);
        self
    }

    /// Takes the next interleaved stereo samples (whole pairs) and gives the
    /// converted ones that are ready.
    pub fn push(&mut self, interleaved_input: &[f32]) -> Vec<f32> {
        if self.resampler.is_a_copy() {
            let frames_before_the_first = self
                .resampler
                .first_input_frame
                .saturating_sub(self.first_kept_frame);
            self.first_kept_frame += (interleaved_input.len() / STEREO_CHANNEL_COUNT) as u64;
            return without_the_first(interleaved_input, frames_before_the_first).to_vec();
        }
        self.kept_input.extend_from_slice(interleaved_input);
        let end_frame = self.end_of_input();
        let half_width = self.resampler.half_width_in_input_samples as u64;
        let output =
            self.convert_while(|_, whole_position| whole_position + half_width < end_frame);
        self.forget_passed_input();
        output
    }

    /// The last samples, once the whole input has come.
    pub fn finish(mut self) -> Vec<f32> {
        if self.resampler.is_a_copy() {
            return Vec::new();
        }
        let output_frame_count = self.resampler.output_frame_count_for(self.end_of_input());
        self.convert_while(|output_index, _| output_index < output_frame_count)
    }

    /// Input samples per channel received so far.
    fn end_of_input(&self) -> u64 {
        self.first_kept_frame + (self.kept_input.len() / STEREO_CHANNEL_COUNT) as u64
    }

    /// Converts the next output samples as long as `is_ready` says so, given
    /// each one's index and the whole part of its position in the input.
    fn convert_while(&mut self, is_ready: impl Fn(u64, u64) -> bool) -> Vec<f32> {
        let mut output = Vec::new();
        loop {
            let output_index = self.given_frame_count;
            let (whole_position, fraction) = self.resampler.input_position_of(output_index);
            if !is_ready(output_index, whole_position) {
                return output;
            }
            let kept_position = (whole_position - self.first_kept_frame) as usize;
            output.extend(
                self.resampler
                    .interpolate_at(&self.kept_input, kept_position, fraction),
            );
            self.given_frame_count += 1;
        }
    }

    /// Drops the input before what the next output sample needs.
    fn forget_passed_input(&mut self) {
        let (next_position, _) = self.resampler.input_position_of(self.given_frame_count);
        let first_needed_frame = next_position
            .saturating_sub(self.resampler.half_width_in_input_samples as u64)
            .clamp(self.first_kept_frame, self.end_of_input());
        let passed_frames = (first_needed_frame - self.first_kept_frame) as usize;
        self.kept_input
            .drain(..passed_frames * STEREO_CHANNEL_COUNT);
        self.first_kept_frame = first_needed_frame;
    }
}

/// Squeezes or stretches interleaved stereo sound to exactly
/// `output_frame_count` samples per channel, played at the same rate: the speed
/// and the pitch both change by `input length / output length`, like a tape.
pub fn resample_to_length(interleaved_input: &[f32], output_frame_count: usize) -> Vec<f32> {
    let input_frame_count = interleaved_input.len() / STEREO_CHANNEL_COUNT;
    if input_frame_count == 0 {
        return vec![0.0; output_frame_count * STEREO_CHANNEL_COUNT];
    }
    let mut output = StereoResampler::fitting_length(input_frame_count, output_frame_count)
        .resample(interleaved_input);
    output.resize(output_frame_count * STEREO_CHANNEL_COUNT, 0.0);
    output
}

/// The filter's cut-off, relative to the input Nyquist frequency: just below the
/// lower of the two Nyquist frequencies.
fn cut_off_between(input_units: u64, output_units: u64) -> f64 {
    let output_per_input = output_units as f64 / input_units.max(1) as f64;
    output_per_input.min(1.0) * CUT_OFF_FRACTION_OF_NYQUIST
}

/// `cut_off · sinc(cut_off · distance)` times a Blackman window reaching zero at
/// `half_width`. Integrates to 1, so a constant signal keeps its level.
fn windowed_sinc(distance: f64, cut_off: f64, half_width: f64) -> f64 {
    if distance >= half_width {
        return 0.0;
    }
    let argument = PI * cut_off * distance;
    let sinc = if argument.abs() < 1e-12 {
        1.0
    } else {
        argument.sin() / argument
    };
    // Blackman window over [−half_width, half_width], centred on zero.
    let phase = PI * distance / half_width;
    let window = 0.42 + 0.5 * phase.cos() + 0.08 * (2.0 * phase).cos();
    cut_off * sinc * window
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_patterns::tone_strength;

    fn stereo_sine(
        frequency_in_hertz: f64,
        sample_rate_in_hertz: u32,
        sample_count: usize,
    ) -> Vec<f32> {
        (0..sample_count)
            .flat_map(|index| {
                let value = (0.5
                    * (2.0 * PI * frequency_in_hertz * index as f64
                        / f64::from(sample_rate_in_hertz))
                    .sin()) as f32;
                [value, value]
            })
            .collect()
    }

    fn left_channel(interleaved: &[f32]) -> Vec<f32> {
        interleaved.iter().step_by(2).copied().collect()
    }

    #[test]
    fn same_rate_is_a_copy() {
        let input = stereo_sine(440.0, 48_000, 100);
        assert_eq!(StereoResampler::new(48_000, 48_000).resample(&input), input);
    }

    #[test]
    fn length_follows_the_rate_ratio() {
        let input = stereo_sine(440.0, 44_100, 44_100);

        let output = StereoResampler::new(44_100, 48_000).resample(&input);

        assert_eq!(output.len(), 48_000 * 2);
    }

    #[test]
    fn a_tone_keeps_its_pitch_and_level() {
        let input = stereo_sine(1_000.0, 44_100, 44_100);

        let output = StereoResampler::new(44_100, 48_000).resample(&input);
        // Away from the edges, where the filter runs out of input.
        let middle = &left_channel(&output)[4_800..43_200];

        let strength_at_tone = tone_strength(middle, 48_000, 1_000.0);
        let strength_off_tone = tone_strength(middle, 48_000, 1_300.0);
        assert!((strength_at_tone - 0.25).abs() < 0.02, "{strength_at_tone}");
        assert!(strength_off_tone < 0.001, "{strength_off_tone}");
    }

    #[test]
    fn constant_sound_keeps_its_level() {
        let input = vec![0.3_f32; 2 * 1_000];

        let output = StereoResampler::new(48_000, 44_100).resample(&input);

        for sample in &output[200..1_600] {
            assert!((sample - 0.3).abs() < 0.003, "{sample}");
        }
    }

    #[test]
    fn lowering_the_rate_removes_what_the_new_rate_cannot_hold() {
        // 20 kHz cannot exist at 22.05 kHz (Nyquist 11.025 kHz): it must vanish,
        // not fold back to 2.05 kHz.
        let input = stereo_sine(20_000.0, 44_100, 44_100);
        let resampler = StereoResampler::new(44_100, 22_050);

        let output = resampler.resample(&input);
        let middle = &left_channel(&output)[2_000..20_000];

        assert!(cut_off_between(44_100, 22_050) < 0.5);
        assert!(tone_strength(middle, 22_050, 2_050.0) < 0.000_1);
    }

    /// Sound with something new in every sample, so that any shift shows.
    fn noise_like_sound(frame_count: usize) -> Vec<f32> {
        (0..frame_count * STEREO_CHANNEL_COUNT)
            .map(|index| ((index * index % 7_919) as f32 / 7_919.0 - 0.5) * 1.6)
            .collect()
    }

    #[test]
    fn a_sound_in_pieces_gives_exactly_the_samples_of_the_whole() {
        for (input_rate, output_rate, frame_count) in [
            (44_100, 8_000, 30_011),
            (48_000, 8_000, 20_003),
            (22_050, 48_000, 5_001),
            (8_000, 8_000, 3_000),
            // Shorter than the filter.
            (48_000, 8_000, 40),
            (48_000, 8_000, 0),
        ] {
            for first_frame in [0, 1, 1_103, 40_000] {
                check_pieces_against_the_whole(input_rate, output_rate, frame_count, first_frame);
            }
        }
    }

    fn check_pieces_against_the_whole(
        input_rate: u32,
        output_rate: u32,
        frame_count: usize,
        first_frame: u64,
    ) {
        let input = noise_like_sound(frame_count);
        let whole = StereoResampler::new(input_rate, output_rate)
            .starting_at(first_frame)
            .resample(&input);
        for piece_length in [1, 97, 1_024, 7_000] {
            let mut resampler =
                StreamingResampler::new(input_rate, output_rate).starting_at(first_frame);
            let mut most_kept = 0;
            let mut pieces = Vec::new();
            for piece in input.chunks(piece_length * STEREO_CHANNEL_COUNT) {
                pieces.extend(resampler.push(piece));
                most_kept = most_kept.max(resampler.kept_input.len() / STEREO_CHANNEL_COUNT);
            }
            pieces.extend(resampler.finish());
            assert!(
                pieces == whole,
                "{frame_count} samples from {input_rate} to {output_rate} Hz in pieces of \
                 {piece_length}, from {first_frame}: {} values instead of {}",
                pieces.len(),
                whole.len()
            );
            // The filter's width on each side, 96 samples from 48 to 8 kHz.
            assert!(most_kept <= 2 * 96 + 1, "{most_kept} samples kept");
        }
    }

    #[test]
    fn a_range_converts_the_same_whatever_the_sound_before_it() {
        for (input_rate, output_rate) in [(44_100, 48_000), (48_000, 44_100), (22_050, 48_000)] {
            let input = noise_like_sound(30_000);
            let range_start = 20_011;
            let with_everything_before = StereoResampler::new(input_rate, output_rate)
                .starting_at(range_start)
                .resample(&input);
            for frames_before in [100, 997, 1_024, 5_000] {
                let decoded_from = range_start as usize - frames_before;
                let with_less_before = StereoResampler::new(input_rate, output_rate)
                    .starting_at(frames_before as u64)
                    .resample(&input[decoded_from * STEREO_CHANNEL_COUNT..]);
                assert!(
                    with_less_before == with_everything_before,
                    "{input_rate} to {output_rate} Hz, {frames_before} samples before"
                );
            }
        }
    }

    #[test]
    fn the_kernel_is_zero_beyond_its_width() {
        assert_eq!(windowed_sinc(16.0, 0.95, 16.0), 0.0);
        assert!((windowed_sinc(0.0, 0.95, 16.0) - 0.95).abs() < 1e-12);
    }

    #[test]
    fn fitting_a_length_gives_exactly_that_length() {
        let input = stereo_sine(440.0, 48_000, 10_007);
        for output_frame_count in [1, 5_003, 10_007, 33_333] {
            assert_eq!(
                resample_to_length(&input, output_frame_count).len(),
                output_frame_count * 2
            );
        }
        assert_eq!(resample_to_length(&[], 12), vec![0.0; 24]);
    }

    #[test]
    fn a_shorter_length_plays_faster_and_higher_like_a_tape() {
        // One second of 1 kHz squeezed into 2/3 s: 1.5 kHz.
        let input = stereo_sine(1_000.0, 48_000, 48_000);

        let output = left_channel(&resample_to_length(&input, 32_000));
        let middle = &output[4_000..28_000];

        assert!(tone_strength(middle, 48_000, 1_500.0) > 0.2);
        assert!(tone_strength(middle, 48_000, 1_000.0) < 0.001);
    }

    #[test]
    fn a_longer_length_plays_slower_and_lower() {
        let input = stereo_sine(1_000.0, 48_000, 24_000);

        let output = left_channel(&resample_to_length(&input, 48_000));
        let middle = &output[4_000..44_000];

        assert!(tone_strength(middle, 48_000, 500.0) > 0.2);
        assert!(tone_strength(middle, 48_000, 1_000.0) < 0.001);
    }

    #[test]
    fn squeezing_removes_what_would_fold_back() {
        // 15 kHz played four times faster would be 60 kHz, above the 24 kHz
        // Nyquist frequency: it must vanish, not fold back.
        let input = stereo_sine(15_000.0, 48_000, 48_000);

        let output = left_channel(&resample_to_length(&input, 12_000));
        let middle = &output[1_000..11_000];

        let loudest = middle
            .iter()
            .fold(0.0_f32, |loudest, value| loudest.max(value.abs()));
        assert!(loudest < 0.01, "{loudest}");
    }
}
