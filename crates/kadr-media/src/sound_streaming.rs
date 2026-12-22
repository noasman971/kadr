//! Handing a range of decoded sound over piece by piece, in the exact length
//! asked for: what the backends' `stream_audio_segment` share.

use crate::audio_buffer::STEREO_CHANNEL_COUNT;
#[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
use crate::sound_processing::resampling::StreamingResampler;

/// Silence is handed over in pieces of this many samples per channel, however
/// long it lasts.
pub(crate) const SILENCE_PIECE_IN_FRAMES: usize = 4_096;

/// Calls `give` with `frame_count` samples per channel of silence, in pieces.
fn give_silence(frame_count: usize, mut give: impl FnMut(&[f32])) {
    let silence = [0.0; SILENCE_PIECE_IN_FRAMES * STEREO_CHANNEL_COUNT];
    let mut frames_left = frame_count;
    while frames_left > 0 {
        let piece_frames = frames_left.min(SILENCE_PIECE_IN_FRAMES);
        give(&silence[..piece_frames * STEREO_CHANNEL_COUNT]);
        frames_left -= piece_frames;
    }
}

/// Where a segment's sound goes, cut or padded with silence to its exact length.
pub(crate) struct ExactLengthOutput<'receiver> {
    /// Samples per channel still to give.
    frames_left: usize,
    on_samples: &'receiver mut dyn FnMut(&[f32]),
}

impl<'receiver> ExactLengthOutput<'receiver> {
    /// Gives `frame_count` samples per channel to `on_samples`, in all.
    pub(crate) fn new(frame_count: usize, on_samples: &'receiver mut dyn FnMut(&[f32])) -> Self {
        Self {
            frames_left: frame_count,
            on_samples,
        }
    }

    /// Hands over the next interleaved stereo samples, those past the end left out.
    pub(crate) fn give(&mut self, interleaved_samples: &[f32]) {
        let frame_count = (interleaved_samples.len() / STEREO_CHANNEL_COUNT).min(self.frames_left);
        if frame_count > 0 {
            (self.on_samples)(&interleaved_samples[..frame_count * STEREO_CHANNEL_COUNT]);
            self.frames_left -= frame_count;
        }
    }

    /// Pads a sound that ended early with silence.
    pub(crate) fn finish(self) {
        give_silence(self.frames_left, self.on_samples);
    }
}

/// Fits sound decoded a little at a time to the range asked for, at normal
/// speed: what comes before the range is left out, or the silence before the
/// sound's first sample added, and the sample rate changed. The MediaCodec
/// backend's: FFmpeg's filters do this for the other one.
#[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
pub(crate) struct SoundFitter {
    resampler: StreamingResampler,
    /// Converted samples per channel still to leave out, before the range.
    frames_to_skip: usize,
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
        let frames_to_skip = lead_in_in_samples.max(0) as f64 * f64::from(output_rate_in_hertz)
            / f64::from(source_rate_in_hertz);
        let mut fitter = Self {
            resampler: StreamingResampler::new(source_rate_in_hertz, output_rate_in_hertz),
            frames_to_skip: frames_to_skip.round() as usize,
        };
        if lead_in_in_samples < 0 {
            let silent_frames = usize::try_from(lead_in_in_samples.unsigned_abs());
            give_silence(silent_frames.unwrap_or(usize::MAX), |silence| {
                fitter.push(silence, output);
            });
        }
        fitter
    }

    /// Fits the next decoded samples and hands them to `output`.
    pub(crate) fn push(&mut self, interleaved_samples: &[f32], output: &mut ExactLengthOutput<'_>) {
        let converted = self.resampler.push(interleaved_samples);
        give_without_the_first(&converted, &mut self.frames_to_skip, output);
    }

    /// Hands the last samples over, once everything is decoded.
    pub(crate) fn finish(self, output: &mut ExactLengthOutput<'_>) {
        let mut frames_to_skip = self.frames_to_skip;
        give_without_the_first(&self.resampler.finish(), &mut frames_to_skip, output);
    }
}

/// Hands `samples` to `output` without the first `frames_to_skip` (samples per
/// channel), which counts those left out.
#[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
fn give_without_the_first(
    samples: &[f32],
    frames_to_skip: &mut usize,
    output: &mut ExactLengthOutput<'_>,
) {
    let skipped = (*frames_to_skip).min(samples.len() / STEREO_CHANNEL_COUNT);
    *frames_to_skip -= skipped;
    output.give(&samples[skipped * STEREO_CHANNEL_COUNT..]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_buffer::AudioBuffer;
    use crate::sound_processing::resampling::StereoResampler;

    const OUTPUT_RATE: u32 = 8_000;

    fn sound(frame_count: usize) -> Vec<f32> {
        (0..frame_count * STEREO_CHANNEL_COUNT)
            .map(|index| ((index * index % 7_919) as f32 / 7_919.0 - 0.5) * 1.6)
            .collect()
    }

    /// The same fitting on the whole sound at once.
    fn fitted_whole(decoded: &[f32], lead_in: i64, source_rate: u32, length: usize) -> Vec<f32> {
        let mut samples = vec![0.0; lead_in.min(0).unsigned_abs() as usize * STEREO_CHANNEL_COUNT];
        samples.extend_from_slice(decoded);
        let resampled = StereoResampler::new(source_rate, OUTPUT_RATE).resample(&samples);
        let skipped = (lead_in.max(0) as f64 * f64::from(OUTPUT_RATE) / f64::from(source_rate))
            .round() as usize;
        let start = (skipped * STEREO_CHANNEL_COUNT).min(resampled.len());
        let mut fitted =
            AudioBuffer::from_interleaved_stereo(OUTPUT_RATE, resampled[start..].to_vec());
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
    fn nothing_decoded_gives_silence_of_the_exact_length() {
        let mut given = Vec::new();
        let mut on_samples = |samples: &[f32]| given.extend_from_slice(samples);
        ExactLengthOutput::new(10_001, &mut on_samples).finish();
        assert_eq!(given, vec![0.0; 10_001 * STEREO_CHANNEL_COUNT]);
    }
}
