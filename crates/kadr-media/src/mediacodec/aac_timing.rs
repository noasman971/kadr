//! When each AAC frame that the export's encoder gives back is heard.
//!
//! An AAC encoder starts with frames that only prime the decoder: its output
//! begins `AAC_ENCODER_DELAY_IN_SAMPLES` before the first sound it was given.
//! Android's encoders do not say so (their output format has no
//! `encoder-delay`) and stamp each frame with the time of the sound it starts
//! reading, so a file written with their times plays its sound 43 ms late at
//! 48 kHz. The export sink stamps the frames itself instead: frame `n` starts at
//! `n × 1024 − delay` samples.
//!
//! The priming frames then start before zero, and what happens to them depends
//! on the phone's Android version ([`AacPriming`]):
//!
//! - **Android 11 and later** take a track's first samples at negative times and
//!   write an edit list, as FFmpeg's writer does; the extractor then reports the
//!   delay and the decoder skips it. Checked on the API 36 emulator.
//! - **Android 9 and 10**'s MP4 writer would stop the whole app on a track
//!   starting before zero (`CHECK_GE(timeUs, 0)` in
//!   `MPEG4Writer::setStartTimestampUs`, which `AMediaMuxer` runs inside the
//!   app's process), so the priming frames are left out and the first frame of
//!   real sound is written at zero. The sound stays in time; its first frame
//!   (21 ms at 48 kHz) is decoded without the frame before it, so it is not
//!   exactly the original. Not run on those versions yet.
//!
//! Counting frames also keeps the last ones in place: the encoder stamped the
//! frame after a shorter last piece of sound 10.7 ms late.
//!
//! At the other end, the encoder pads the last frame to 1 024 samples, and
//! Android's MP4 writer writes it whole, with no way to say that its end is
//! padding (FFmpeg's writer shortens the last packet). A file whose sound ends
//! inside its last frame would last up to 1 023 samples longer than its pictures
//! (5.3 ms for 2 s at 48 kHz, 20 ms at 44.1 kHz), and clips made of such files,
//! put end to end, would each hold their last picture that long. So the sound's
//! last, partial frame is left out when it would end after the pictures
//! ([`final_samples_to_encode`]): the file lasts exactly as long as its pictures,
//! as the FFmpeg backend's files do, and loses at most 1 023 samples (21 ms at
//! 48 kHz) at its very end.

/// Samples per channel in one AAC Low Complexity frame.
pub(crate) const AAC_SAMPLES_PER_FRAME: u64 = 1_024;

/// The delay of the AAC Low Complexity encoder Android ships (Fraunhofer FDK:
/// `c2.android.aac.encoder`, `OMX.google.aac.encoder`), in samples per channel.
/// The decoded beeps of an exported file were 42.7 ms late at 48 kHz without
/// it, and FFmpeg reports the same value for the FDK encoder (`initial_padding`).
pub(crate) const AAC_ENCODER_DELAY_IN_SAMPLES: u64 = 2_048;

/// How many frames the encoder's delay lasts: the priming frames.
const AAC_PRIMING_FRAME_COUNT: u64 = AAC_ENCODER_DELAY_IN_SAMPLES / AAC_SAMPLES_PER_FRAME;
// Leaving the priming out keeps the sound in time only if it is whole frames.
const _: () = assert!(AAC_ENCODER_DELAY_IN_SAMPLES.is_multiple_of(AAC_SAMPLES_PER_FRAME));

/// The first Android version whose MP4 writer takes samples before zero:
/// Android 11. Until then the Java `MediaMuxer.writeSampleData` refused negative
/// times ("must specify a valid buffer offset, size and presentation time"),
/// and Android's compatibility tests check a negative start time from Android
/// 11 on (`MediaMuxerTest`).
const FIRST_API_LEVEL_WITH_TIMES_BEFORE_ZERO: u32 = 30;

/// Whether the MP4 writer of an Android at `api_level` (`None`: unknown) takes
/// samples at negative times. When unsure, it is assumed not to: a negative
/// time there stops the whole app.
pub(crate) fn mp4_writer_takes_times_before_zero(api_level: Option<u32>) -> bool {
    api_level.is_some_and(|level| level >= FIRST_API_LEVEL_WITH_TIMES_BEFORE_ZERO)
}

/// What the export does with the encoder's priming frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AacPriming {
    /// Written before zero, where an edit list tells players to skip them.
    BeforeZero,
    /// Not written: the first frame of real sound starts the track, at zero.
    LeftOut,
}

impl AacPriming {
    /// The handling an MP4 writer can take.
    pub(crate) fn for_writer(writer_takes_times_before_zero: bool) -> Self {
        if writer_takes_times_before_zero {
            Self::BeforeZero
        } else {
            Self::LeftOut
        }
    }

    /// When the encoder's `frame_index`-th frame (from 0, setup data not
    /// counted) is written, in microseconds, rounded down; `None` when it is not
    /// written. Negative for the priming frames written before zero.
    pub(crate) fn frame_start_in_microseconds(
        self,
        frame_index: u64,
        sample_rate_in_hertz: u32,
    ) -> Option<i64> {
        if self == Self::LeftOut && frame_index < AAC_PRIMING_FRAME_COUNT {
            return None;
        }
        Some(aac_frame_start_in_microseconds(
            frame_index,
            sample_rate_in_hertz,
        ))
    }
}

/// How many of the `remaining` samples (per channel) still to encode when an
/// export finishes are given to the encoder, `encoded` samples having been given
/// already: all of them, unless the padded last frame would end after the end of
/// the pictures (`None`: no pictures); then only those that fill whole frames
/// before it.
pub(crate) fn final_samples_to_encode(
    encoded: u64,
    remaining: u64,
    pictures_end_in_samples: Option<u64>,
) -> u64 {
    let Some(pictures_end) = pictures_end_in_samples else {
        return remaining;
    };
    let padded_end = (encoded + remaining).next_multiple_of(AAC_SAMPLES_PER_FRAME);
    if padded_end <= pictures_end {
        return remaining;
    }
    let whole_frames_end = (pictures_end / AAC_SAMPLES_PER_FRAME * AAC_SAMPLES_PER_FRAME)
        .max(encoded.next_multiple_of(AAC_SAMPLES_PER_FRAME));
    whole_frames_end.saturating_sub(encoded).min(remaining)
}

/// When the encoder's `frame_index`-th frame (from 0, setup data not counted)
/// starts, in microseconds, rounded down. Negative for the priming frames.
fn aac_frame_start_in_microseconds(frame_index: u64, sample_rate_in_hertz: u32) -> i64 {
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

    #[test]
    fn a_last_frame_ending_after_the_pictures_is_left_out() {
        // 2 s at 48 kHz: 93 whole frames, then 768 samples whose padded frame
        // would end 5.3 ms after the pictures.
        assert_eq!(final_samples_to_encode(95_232, 768, Some(96_000)), 0);
        // A last frame that ends by the pictures' end is kept, padding included.
        assert_eq!(final_samples_to_encode(95_232, 768, Some(96_256)), 768);
        assert_eq!(final_samples_to_encode(0, 500, Some(96_000)), 500);
        // Exactly whole frames: nothing is padded, nothing is left out.
        assert_eq!(final_samples_to_encode(94_208, 1_024, Some(95_232)), 1_024);
        // Pieces not on frame edges: the samples that complete the started frame
        // are kept when it ends by the pictures' end.
        assert_eq!(final_samples_to_encode(1_000, 100, Some(1_050)), 24);
        // Sound already longer than the pictures: nothing more is added.
        assert_eq!(final_samples_to_encode(4_096, 300, Some(2_000)), 0);
        // No pictures: the sound is the file.
        assert_eq!(final_samples_to_encode(4_096, 300, None), 300);
    }

    #[test]
    fn only_android_11_and_later_get_samples_before_zero() {
        for (api_level, expected) in [
            (None, false),
            (Some(28), false),
            (Some(29), false),
            (Some(30), true),
            (Some(36), true),
        ] {
            assert_eq!(
                mp4_writer_takes_times_before_zero(api_level),
                expected,
                "API level {api_level:?}"
            );
        }
    }

    #[test]
    fn priming_written_before_zero_keeps_every_frame() {
        let priming = AacPriming::for_writer(true);

        assert_eq!(priming, AacPriming::BeforeZero);
        assert_eq!(
            priming.frame_start_in_microseconds(0, 48_000),
            Some(-42_667)
        );
        assert_eq!(
            priming.frame_start_in_microseconds(1, 48_000),
            Some(-21_334)
        );
        assert_eq!(priming.frame_start_in_microseconds(2, 48_000), Some(0));
    }

    #[test]
    fn priming_left_out_starts_the_track_with_the_first_sound_at_zero() {
        let priming = AacPriming::for_writer(false);

        assert_eq!(priming, AacPriming::LeftOut);
        assert_eq!(priming.frame_start_in_microseconds(0, 48_000), None);
        assert_eq!(priming.frame_start_in_microseconds(1, 48_000), None);
        assert_eq!(priming.frame_start_in_microseconds(2, 48_000), Some(0));
        assert_eq!(priming.frame_start_in_microseconds(3, 48_000), Some(21_333));
        // No frame written is ever before zero, at any rate.
        for sample_rate in [8_000, 16_000, 44_100, 48_000, 96_000] {
            for frame_index in 0..10 {
                let start = priming.frame_start_in_microseconds(frame_index, sample_rate);
                assert!(start.is_none_or(|start| start >= 0), "{start:?}");
            }
        }
    }
}
