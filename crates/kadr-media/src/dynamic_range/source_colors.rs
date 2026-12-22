//! What a file says about the colours of its pictures, and whether they must be
//! converted to be shown like ordinary (SDR, BT.709) ones.

use crate::video_frame::YuvRange;

/// Which formula links a picture's YUV values and its R'G'B' signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum SourceMatrix {
    /// Standard-definition video.
    Bt601,
    /// High-definition video.
    Bt709,
    /// Ultra-high-definition and HDR video (non-constant luminance).
    Bt2020,
}

impl SourceMatrix {
    /// Contribution of red and blue to brightness (Kr, Kb); green gets the rest.
    pub(super) fn red_and_blue_weights(self) -> (f64, f64) {
        match self {
            Self::Bt601 => (0.299, 0.114),
            Self::Bt709 => (0.2126, 0.0722),
            Self::Bt2020 => (0.2627, 0.0593),
        }
    }
}

/// Which red, green and blue lights a picture's values stand for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum SourcePrimaries {
    /// Those of ordinary screens and videos.
    Bt709,
    /// The more saturated ones of HDR video.
    Bt2020,
}

/// How a picture's signal relates to light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum TransferCurve {
    /// An ordinary video's curve.
    Sdr,
    /// Hybrid log-gamma (ARIB STD-B67): the HDR of most phones' cameras.
    Hlg,
    /// Perceptual quantizer (SMPTE ST 2084): HDR10 and HDR10+.
    Pq,
}

/// The colour entries of a file or a decoded picture: `None` for one that says
/// nothing, or something Kadr does not know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ColorTags {
    /// The YUV formula.
    pub matrix: Option<SourceMatrix>,
    /// The range of the YUV values.
    pub range: Option<YuvRange>,
    /// The red, green and blue lights.
    pub primaries: Option<SourcePrimaries>,
    /// The curve.
    pub transfer: Option<TransferCurve>,
}

impl ColorTags {
    /// These entries, each missing one taken from `fallback`.
    #[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
    pub(crate) fn or(self, fallback: Self) -> Self {
        Self {
            matrix: self.matrix.or(fallback.matrix),
            range: self.range.or(fallback.range),
            primaries: self.primaries.or(fallback.primaries),
            transfer: self.transfer.or(fallback.transfer),
        }
    }

    /// The colours to convert, or `None` for an ordinary picture, which is shown
    /// as it is: one with an SDR curve and without BT.2020 colours.
    ///
    /// Entries an HDR or BT.2020 picture leaves out are taken to be BT.2020 and
    /// limited range, as every such video is.
    pub(crate) fn colors_to_convert(self) -> Option<SourceColors> {
        let transfer = self.transfer.unwrap_or(TransferCurve::Sdr);
        let is_wide_gamut = self.primaries == Some(SourcePrimaries::Bt2020)
            || self.matrix == Some(SourceMatrix::Bt2020);
        if transfer == TransferCurve::Sdr && !is_wide_gamut {
            return None;
        }
        Some(SourceColors {
            matrix: self.matrix.unwrap_or(SourceMatrix::Bt2020),
            range: self.range.unwrap_or(YuvRange::Limited),
            primaries: self.primaries.unwrap_or(SourcePrimaries::Bt2020),
            transfer,
        })
    }
}

/// The colours of a picture to convert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct SourceColors {
    /// The YUV formula.
    pub matrix: SourceMatrix,
    /// The range of the YUV values.
    pub range: YuvRange,
    /// The red, green and blue lights.
    pub primaries: SourcePrimaries,
    /// The curve.
    pub transfer: TransferCurve,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_videos_need_no_conversion() {
        assert_eq!(ColorTags::default().colors_to_convert(), None);
        for matrix in [SourceMatrix::Bt601, SourceMatrix::Bt709] {
            let tags = ColorTags {
                matrix: Some(matrix),
                range: Some(YuvRange::Full),
                primaries: Some(SourcePrimaries::Bt709),
                transfer: Some(TransferCurve::Sdr),
            };
            assert_eq!(tags.colors_to_convert(), None, "{matrix:?}");
        }
    }

    #[test]
    fn hdr_curves_and_bt2020_colours_are_converted() {
        for transfer in [TransferCurve::Hlg, TransferCurve::Pq] {
            let tags = ColorTags {
                transfer: Some(transfer),
                ..ColorTags::default()
            };
            assert_eq!(
                tags.colors_to_convert(),
                Some(SourceColors {
                    matrix: SourceMatrix::Bt2020,
                    range: YuvRange::Limited,
                    primaries: SourcePrimaries::Bt2020,
                    transfer,
                }),
                "what an HDR file leaves out is BT.2020"
            );
        }
        let wide_gamut = ColorTags {
            primaries: Some(SourcePrimaries::Bt2020),
            ..ColorTags::default()
        };
        assert_eq!(
            wide_gamut.colors_to_convert().map(|colors| colors.transfer),
            Some(TransferCurve::Sdr)
        );
        let only_the_matrix = ColorTags {
            matrix: Some(SourceMatrix::Bt2020),
            ..ColorTags::default()
        };
        assert!(only_the_matrix.colors_to_convert().is_some());
    }

    #[test]
    fn what_a_file_says_is_kept_beside_an_hdr_curve() {
        let tags = ColorTags {
            matrix: Some(SourceMatrix::Bt709),
            range: Some(YuvRange::Full),
            primaries: Some(SourcePrimaries::Bt709),
            transfer: Some(TransferCurve::Hlg),
        };
        assert_eq!(
            tags.colors_to_convert(),
            Some(SourceColors {
                matrix: SourceMatrix::Bt709,
                range: YuvRange::Full,
                primaries: SourcePrimaries::Bt709,
                transfer: TransferCurve::Hlg,
            })
        );
    }

    #[test]
    fn missing_entries_come_from_the_fallback_one_by_one() {
        let output = ColorTags {
            transfer: Some(TransferCurve::Sdr),
            ..ColorTags::default()
        };
        let track = ColorTags {
            transfer: Some(TransferCurve::Hlg),
            primaries: Some(SourcePrimaries::Bt2020),
            ..ColorTags::default()
        };
        assert_eq!(
            output.or(track),
            ColorTags {
                transfer: Some(TransferCurve::Sdr),
                primaries: Some(SourcePrimaries::Bt2020),
                ..ColorTags::default()
            }
        );
    }
}
