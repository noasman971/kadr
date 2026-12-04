//! When each AAC frame that the export's encoder gives back is heard.
//!
//! An AAC encoder starts with frames that only prime the decoder: its output
//! begins `AAC_ENCODER_DELAY_IN_SAMPLES` before the first sound it was given.
//! Android's encoders do not say so (their output format has no
//! `encoder-delay`) and stamp each frame with the time of the sound it starts
//! reading, so a file written with their times plays its sound 43 ms late at
//! 48 kHz. The export sink stamps the frames itself instead: frame `n` starts at
//! `n × 1024 − delay` samples. The first frames get negative times, which
//! Android's MP4 writer turns into an edit list, as FFmpeg's writer does; the
//! extractor then reports the delay and the decoder skips it.
//!
//! Counting frames also keeps the last ones in place: the encoder stamped the
//! frame after a shorter last piece of sound 10.7 ms late.

/// Samples per channel in one AAC Low Complexity frame.
pub(crate) const AAC_SAMPLES_PER_FRAME: u64 = 1_024;

/// The delay of the AAC Low Complexity encoder Android ships (Fraunhofer FDK:
/// `c2.android.aac.encoder`, `OMX.google.aac.encoder`), in samples per channel.
/// The decoded beeps of an exported file were 42.7 ms late at 48 kHz without
/// it, and FFmpeg reports the same value for the FDK encoder (`initial_padding`).
pub(crate) const AAC_ENCODER_DELAY_IN_SAMPLES: u64 = 2_048;

/// When the encoder's `frame_index`-th frame (from 0, setup data not counted)
/// starts, in microseconds, rounded down. Negative for the priming frames.
pub(crate) fn aac_frame_start_in_microseconds(frame_index: u64, sample_rate_in_hertz: u32) -> i64 {
    let start_in_samples = i128::from(frame_index) * i128::from(AAC_SAMPLES_PER_FRAME)
        - i128::from(AAC_ENCODER_DELAY_IN_SAMPLES);
    let microseconds =
        (start_in_samples * 1_000_000).div_euclid(i128::from(sample_rate_in_hertz.max(1)));
    i64::try_from(microseconds).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_priming_frames_come_before_zero_and_the_sound_starts_at_zero() {
        assert_eq!(aac_frame_start_in_microseconds(0, 48_000), -42_667);
        assert_eq!(aac_frame_start_in_microseconds(1, 48_000), -21_334);
        assert_eq!(aac_frame_start_in_microseconds(2, 48_000), 0);
    }

    #[test]
    fn frames_follow_each_other_without_drifting() {
        // Frame 1 877 starts 1 875 frames (exactly 40 s) after the first sound.
        assert_eq!(aac_frame_start_in_microseconds(1_877, 48_000), 40_000_000);
        // Frame 131 starts 129 × 1 024 samples after it: 2.995 374 1 s at 44.1 kHz.
        assert_eq!(aac_frame_start_in_microseconds(131, 44_100), 2_995_374);
    }
}
