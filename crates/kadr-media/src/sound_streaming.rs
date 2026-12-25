//! Handing a range of decoded sound over piece by piece, in the exact length
//! asked for: what the backends' `stream_audio_segment` share.

use std::ops::ControlFlow;

use crate::audio_buffer::STEREO_CHANNEL_COUNT;
#[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
use crate::audio_buffer::sample_index_at;
#[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
use crate::sound_processing::resampling::StreamingResampler;
#[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
use kadr_core::time::Timestamp;

/// Silence is handed over in pieces of this many samples per channel, however
/// long it lasts.
pub(crate) const SILENCE_PIECE_IN_FRAMES: usize = 4_096;

#[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
const MICROSECONDS_PER_SECOND: i128 = 1_000_000;

/// Calls `give` with `frame_count` samples per channel of silence, in pieces,
/// until it stops.
fn give_silence(frame_count: usize, mut give: impl FnMut(&[f32]) -> ControlFlow<()>) {
    let silence = [0.0; SILENCE_PIECE_IN_FRAMES * STEREO_CHANNEL_COUNT];
    let mut frames_left = frame_count;
    while frames_left > 0 {
        let piece_frames = frames_left.min(SILENCE_PIECE_IN_FRAMES);
        if give(&silence[..piece_frames * STEREO_CHANNEL_COUNT]).is_break() {
            return;
        }
        frames_left -= piece_frames;
    }
}

/// Where a segment's sound goes, cut or padded with silence to its exact length.
pub(crate) struct ExactLengthOutput<'receiver> {
    /// Samples per channel still to give; none once `on_samples` stopped.
    frames_left: usize,
    is_stopped: bool,
    on_samples: &'receiver mut dyn FnMut(&[f32]) -> ControlFlow<()>,
}

impl<'receiver> ExactLengthOutput<'receiver> {
    /// Gives `frame_count` samples per channel to `on_samples`, in all, until it
    /// stops.
    pub(crate) fn new(
        frame_count: usize,
        on_samples: &'receiver mut dyn FnMut(&[f32]) -> ControlFlow<()>,
    ) -> Self {
        Self {
            frames_left: frame_count,
            is_stopped: false,
            on_samples,
        }
    }

    /// Whether whoever receives the sound wants no more of it.
    pub(crate) fn is_stopped(&self) -> bool {
        self.is_stopped
    }

    /// Hands over the next interleaved stereo samples, those past the end left out.
    pub(crate) fn give(&mut self, interleaved_samples: &[f32]) {
        let frame_count = (interleaved_samples.len() / STEREO_CHANNEL_COUNT).min(self.frames_left);
        if frame_count == 0 {
            return;
        }
        let answer = (self.on_samples)(&interleaved_samples[..frame_count * STEREO_CHANNEL_COUNT]);
        self.is_stopped = answer.is_break();
        self.frames_left = if self.is_stopped {
            0
        } else {
            self.frames_left - frame_count
        };
    }

    /// Pads a sound that ended early with silence.
    pub(crate) fn finish(self) {
        give_silence(self.frames_left, self.on_samples);
    }
}

/// Samples per channel between the first decoded sample and the start of a
/// range at `source_start`; negative when the sound starts after it.
///
/// `first_sample_time_in_microseconds` comes from a container that rounds it
/// down to the microsecond: the sample it names is the closest one. Counted this
/// way, two ranges whose starts are whole seconds apart fall on samples exactly
/// as far apart, wherever each was decoded from. Taking the difference of the
/// two times instead could move one of them by a sample, a click where the two
/// sounds meet.
#[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
pub(crate) fn samples_before_range(
    source_start: Timestamp,
    first_sample_time_in_microseconds: i64,
    sample_rate_in_hertz: u32,
) -> i64 {
    let scaled_time =
        i128::from(first_sample_time_in_microseconds) * i128::from(sample_rate_in_hertz);
    let first_decoded_sample =
        (scaled_time + MICROSECONDS_PER_SECOND / 2).div_euclid(MICROSECONDS_PER_SECOND);
    let first_range_sample = sample_index_at(source_start, sample_rate_in_hertz) as i128;
    i64::try_from(first_range_sample - first_decoded_sample).unwrap_or(i64::MAX)
}

/// Fits sound decoded a little at a time to the range asked for, at normal
/// speed: what comes before the range is left out, or the silence before the
/// sound's first sample added, and the sample rate changed. The first sample
/// given stands exactly on the range's first one, however much was decoded
/// before it. The MediaCodec backend's: FFmpeg's filters do this for the other
/// one.
#[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
pub(crate) struct SoundFitter {
    resampler: StreamingResampler,
}

#[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
impl SoundFitter {
    /// Starts a range that begins `lead_in_in_samples` source samples after the
    /// first decoded one (negative: before it).
    pub(crate) fn start(
        lead_in_in_samples: i64,
        source_rate_in_hertz: u32,
        output_rate_in_hertz: u32,
        output: &mut ExactLengthOutput<'_>,
    ) -> Self {
        let frames_before_range = u64::try_from(lead_in_in_samples).unwrap_or(0);
        let mut fitter = Self {
            resampler: StreamingResampler::new(source_rate_in_hertz, output_rate_in_hertz)
                .starting_at(frames_before_range),
        };
        if lead_in_in_samples < 0 {
            let silent_frames = usize::try_from(lead_in_in_samples.unsigned_abs());
            give_silence(silent_frames.unwrap_or(usize::MAX), |silence| {
                fitter.push(silence, output);
                if output.is_stopped() {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            });
        }
        fitter
    }

    /// Fits the next decoded samples and hands them to `output`.
    pub(crate) fn push(&mut self, interleaved_samples: &[f32], output: &mut ExactLengthOutput<'_>) {
        output.give(&self.resampler.push(interleaved_samples));
    }

    /// Hands the last samples over, once everything is decoded.
    pub(crate) fn finish(self, output: &mut ExactLengthOutput<'_>) {
        output.give(&self.resampler.finish());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_buffer::AudioBuffer;
    use crate::sound_processing::resampling::StereoResampler;
    use kadr_core::time::{TICKS_PER_SECOND, TimeSpan};

    const OUTPUT_RATE: u32 = 8_000;
    /// Samples per channel of one AAC frame.
    const AAC_FRAME_LENGTH: i64 = 1_024;

    fn sound(frame_count: usize) -> Vec<f32> {
        (0..frame_count * STEREO_CHANNEL_COUNT)
            .map(|index| ((index * index % 7_919) as f32 / 7_919.0 - 0.5) * 1.6)
            .collect()
    }

    /// The same fitting on the whole sound at once.
    fn fitted_whole(decoded: &[f32], lead_in: i64, source_rate: u32, length: usize) -> Vec<f32> {
        let mut samples = vec![0.0; lead_in.min(0).unsigned_abs() as usize * STEREO_CHANNEL_COUNT];
        samples.extend_from_slice(decoded);
        let resampled = StereoResampler::new(source_rate, OUTPUT_RATE)
            .starting_at(lead_in.max(0) as u64)
            .resample(&samples);
        let mut fitted = AudioBuffer::from_interleaved_stereo(OUTPUT_RATE, resampled);
        fitted.resize(length);
        fitted.interleaved_samples().to_vec()
    }

    #[test]
    fn a_sound_fitted_piece_by_piece_is_the_whole_one_fitted_at_once() {
        // 44.1 kHz, as most music; the compressed frames of an MP3.
        let (source_rate, compressed_frame) = (44_100, 1_152);
        let decoded = sound(30_007);
        let whole_length = 30_007 * 8_000 / 44_100;
        for lead_in in [0, 4_410, 1_105, -3, -13_001, 40_000] {
            // Cut before the end, about right, and padded.
            for length in [whole_length / 2, whole_length, whole_length + 9_000] {
                let mut given = Vec::new();
                let mut longest_piece = 0;
                let mut on_samples = |samples: &[f32]| {
                    given.extend_from_slice(samples);
                    longest_piece = longest_piece.max(samples.len());
                    ControlFlow::Continue(())
                };
                let mut output = ExactLengthOutput::new(length, &mut on_samples);
                let mut fitter = SoundFitter::start(lead_in, source_rate, OUTPUT_RATE, &mut output);
                for piece in decoded.chunks(compressed_frame * STEREO_CHANNEL_COUNT) {
                    fitter.push(piece, &mut output);
                }
                fitter.finish(&mut output);
                output.finish();

                assert!(
                    given == fitted_whole(&decoded, lead_in, source_rate, length),
                    "lead-in {lead_in}, length {length}"
                );
                assert!(longest_piece <= SILENCE_PIECE_IN_FRAMES * STEREO_CHANNEL_COUNT);
            }
        }
    }

    #[test]
    fn ranges_whole_seconds_apart_fall_on_samples_as_far_apart() {
        // A third of a second is no whole number of microseconds; AAC frames
        // of 1 024 samples start on none either at these rates.
        let clip_start = Timestamp::from_ticks(TICKS_PER_SECOND / 3);
        for rate in [44_100_u32, 48_000, 22_050] {
            let frame_time = |frame: i64| frame * AAC_FRAME_LENGTH * 1_000_000 / i64::from(rate);
            let mut positions = Vec::new();
            for seconds in 0..60 {
                let start = clip_start + TimeSpan::from_whole_seconds(seconds);
                // Decoding starts on the frame at least 100 ms before, or the first.
                let decoded_from =
                    (i64::try_from(seconds).unwrap() * i64::from(rate) / AAC_FRAME_LENGTH).max(5)
                        - 5;
                let before = samples_before_range(start, frame_time(decoded_from), rate);
                positions.push(decoded_from * AAC_FRAME_LENGTH + before);
            }
            for (seconds, position) in positions.iter().enumerate() {
                assert_eq!(
                    *position,
                    positions[0] + seconds as i64 * i64::from(rate),
                    "{seconds} s at {rate} Hz"
                );
            }
        }
        // The sound may start after the range, or before the file's zero.
        assert_eq!(
            samples_before_range(Timestamp::ZERO, 21_333, 48_000),
            -1_024
        );
        assert_eq!(
            samples_before_range(Timestamp::ZERO, -21_334, 48_000),
            1_024
        );
    }

    #[test]
    fn nothing_decoded_gives_silence_of_the_exact_length() {
        let mut given = Vec::new();
        let mut on_samples = |samples: &[f32]| {
            given.extend_from_slice(samples);
            ControlFlow::Continue(())
        };
        ExactLengthOutput::new(10_001, &mut on_samples).finish();
        assert_eq!(given, vec![0.0; 10_001 * STEREO_CHANNEL_COUNT]);
    }

    #[test]
    fn nothing_more_is_given_once_the_receiver_stopped() {
        let mut call_count = 0;
        let mut stop_at_the_second = |_: &[f32]| {
            call_count += 1;
            if call_count == 2 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let mut output = ExactLengthOutput::new(100_000, &mut stop_at_the_second);
        for is_stopped_after in [false, true, true] {
            output.give(&[0.5; 64]);
            assert_eq!(output.is_stopped(), is_stopped_after);
        }
        // Neither the rest nor the silence that would pad it.
        output.finish();
        assert_eq!(call_count, 2);

        // Stopped in the middle of the silence.
        let mut silent_pieces = 0;
        let mut stop_at_once = |_: &[f32]| {
            silent_pieces += 1;
            ControlFlow::Break(())
        };
        ExactLengthOutput::new(100_000, &mut stop_at_once).finish();
        assert_eq!(silent_pieces, 1);
    }
}
