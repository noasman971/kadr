//! What Android says about a video's colours (`MediaFormat`'s `color-standard`,
//! `color-range` and `color-transfer` entries), and which videos are decoded with
//! their 10 bits to be converted to SDR (decision record 0072).

use super::stream_details::sample_layout_for;
use crate::dynamic_range::{ColorTags, SourceMatrix, SourcePrimaries, TransferCurve};
use crate::video_frame::YuvRange;

/// `MediaFormat.COLOR_STANDARD_BT709`.
pub(crate) const COLOR_STANDARD_BT709: i32 = 1;
/// `MediaFormat.COLOR_STANDARD_BT601_PAL`.
pub(crate) const COLOR_STANDARD_BT601_PAL: i32 = 2;
/// `MediaFormat.COLOR_STANDARD_BT601_NTSC`.
pub(crate) const COLOR_STANDARD_BT601_NTSC: i32 = 4;
/// `MediaFormat.COLOR_STANDARD_BT2020`.
const COLOR_STANDARD_BT2020: i32 = 6;
/// `MediaFormat.COLOR_RANGE_FULL`.
pub(crate) const COLOR_RANGE_FULL: i32 = 1;
/// `MediaFormat.COLOR_RANGE_LIMITED`.
pub(crate) const COLOR_RANGE_LIMITED: i32 = 2;
/// `MediaFormat.COLOR_TRANSFER_SDR_VIDEO`: the BT.709 transfer curve.
pub(crate) const COLOR_TRANSFER_SDR_VIDEO: i32 = 3;
/// `MediaFormat.COLOR_TRANSFER_ST2084` (PQ, the curve of HDR10 and HDR10+).
pub(crate) const COLOR_TRANSFER_ST2084: i32 = 6;
/// `MediaFormat.COLOR_TRANSFER_HLG` (hybrid log-gamma).
pub(crate) const COLOR_TRANSFER_HLG: i32 = 7;

/// The colour entries of a track's or a decoder's format, when present.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ColorEntries {
    /// `color-standard`.
    pub(crate) standard: Option<i32>,
    /// `color-range`.
    pub(crate) range: Option<i32>,
    /// `color-transfer`.
    pub(crate) transfer: Option<i32>,
}

impl ColorEntries {
    /// The entries in Kadr's words. Android gives 0 for "not said".
    pub(crate) fn tags(self) -> ColorTags {
        let (matrix, primaries) = match self.standard {
            Some(COLOR_STANDARD_BT709) => (Some(SourceMatrix::Bt709), Some(SourcePrimaries::Bt709)),
            Some(COLOR_STANDARD_BT601_PAL | COLOR_STANDARD_BT601_NTSC) => {
                (Some(SourceMatrix::Bt601), None)
            }
            Some(COLOR_STANDARD_BT2020) => {
                (Some(SourceMatrix::Bt2020), Some(SourcePrimaries::Bt2020))
            }
            _ => (None, None),
        };
        ColorTags {
            matrix,
            range: match self.range {
                Some(COLOR_RANGE_FULL) => Some(YuvRange::Full),
                Some(COLOR_RANGE_LIMITED) => Some(YuvRange::Limited),
                _ => None,
            },
            primaries,
            transfer: match self.transfer {
                Some(COLOR_TRANSFER_HLG) => Some(TransferCurve::Hlg),
                Some(COLOR_TRANSFER_ST2084) => Some(TransferCurve::Pq),
                Some(0) | None => None,
                Some(_) => Some(TransferCurve::Sdr),
            },
        }
    }
}

/// Whether a track's pictures are asked of the decoder with 10 bits: those to
/// convert to SDR, when the track has them. Other videos are decoded as before.
pub(crate) fn is_decoded_with_ten_bits(
    mime_type: &str,
    profile: Option<i32>,
    entries: ColorEntries,
) -> bool {
    const TEN_BITS: u8 = 10;
    let (bits_per_sample, _) = sample_layout_for(mime_type, profile, entries.transfer);
    bits_per_sample == TEN_BITS && entries.tags().colors_to_convert().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEVC: &str = "video/hevc";
    const HEVC_PROFILE_MAIN: i32 = 0x1;
    const HEVC_PROFILE_MAIN_10: i32 = 0x2;

    fn entries(standard: i32, range: i32, transfer: i32) -> ColorEntries {
        ColorEntries {
            standard: Some(standard),
            range: Some(range),
            transfer: Some(transfer),
        }
    }

    #[test]
    fn a_phones_hdr_videos_are_recognised() {
        for (transfer, curve) in [
            (COLOR_TRANSFER_HLG, TransferCurve::Hlg),
            (COLOR_TRANSFER_ST2084, TransferCurve::Pq),
        ] {
            let entries = entries(COLOR_STANDARD_BT2020, COLOR_RANGE_LIMITED, transfer);
            let colors = entries.tags().colors_to_convert().unwrap();
            assert_eq!(colors.matrix, SourceMatrix::Bt2020);
            assert_eq!(colors.primaries, SourcePrimaries::Bt2020);
            assert_eq!(colors.range, YuvRange::Limited);
            assert_eq!(colors.transfer, curve);
            assert!(is_decoded_with_ten_bits(
                HEVC,
                Some(HEVC_PROFILE_MAIN_10),
                entries
            ));
        }
    }

    #[test]
    fn ordinary_videos_are_decoded_as_before() {
        for standard in [
            COLOR_STANDARD_BT709,
            COLOR_STANDARD_BT601_PAL,
            COLOR_STANDARD_BT601_NTSC,
        ] {
            let entries = entries(standard, COLOR_RANGE_LIMITED, COLOR_TRANSFER_SDR_VIDEO);
            assert_eq!(entries.tags().colors_to_convert(), None, "{standard}");
            // Even one of 10 bits: only what is converted needs them.
            assert!(!is_decoded_with_ten_bits(
                HEVC,
                Some(HEVC_PROFILE_MAIN_10),
                entries
            ));
        }
        assert!(!is_decoded_with_ten_bits(
            HEVC,
            None,
            ColorEntries::default()
        ));
    }

    #[test]
    fn bt2020_colours_without_hdr_are_converted_from_the_bits_they_have() {
        let entries = entries(
            COLOR_STANDARD_BT2020,
            COLOR_RANGE_LIMITED,
            COLOR_TRANSFER_SDR_VIDEO,
        );
        assert!(entries.tags().colors_to_convert().is_some());
        assert!(is_decoded_with_ten_bits(
            HEVC,
            Some(HEVC_PROFILE_MAIN_10),
            entries
        ));
        assert!(!is_decoded_with_ten_bits(
            HEVC,
            Some(HEVC_PROFILE_MAIN),
            entries
        ));
    }

    #[test]
    fn entries_that_say_nothing_leave_the_word_to_the_track() {
        let output = entries(0, 0, 0);
        let track = entries(
            COLOR_STANDARD_BT2020,
            COLOR_RANGE_LIMITED,
            COLOR_TRANSFER_HLG,
        );
        assert_eq!(output.tags(), ColorTags::default());
        assert_eq!(output.tags().or(track.tags()), track.tags());
        // A decoder that already gives SDR pictures is believed.
        let sdr_output = entries(
            COLOR_STANDARD_BT709,
            COLOR_RANGE_LIMITED,
            COLOR_TRANSFER_SDR_VIDEO,
        );
        assert_eq!(sdr_output.tags().or(track.tags()).colors_to_convert(), None);
    }
}
