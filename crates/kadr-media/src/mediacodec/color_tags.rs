//! What Android says about a video's colours (`MediaFormat`'s `color-standard`,
//! `color-range` and `color-transfer` entries), what its decoded pictures' values
//! then mean ([`picture_colors_for`]), and which videos are decoded with their 10
//! bits to be converted to SDR (decision record 0072).

use super::stream_details::{TEN_BITS, sample_layout_for};
use crate::compressed_video::{ColourDescription, SequenceSettings};
use crate::dynamic_range::{ColorTags, SourceColors, SourceMatrix, SourcePrimaries, TransferCurve};
use crate::video_frame::{YuvColorSpace, YuvMatrix, YuvRange};

/// `MediaFormat.COLOR_STANDARD_BT709`.
pub(crate) const COLOR_STANDARD_BT709: i32 = 1;
/// `MediaFormat.COLOR_STANDARD_BT601_PAL`.
pub(crate) const COLOR_STANDARD_BT601_PAL: i32 = 2;
/// `MediaFormat.COLOR_STANDARD_BT601_NTSC`.
pub(crate) const COLOR_STANDARD_BT601_NTSC: i32 = 4;
/// `MediaFormat.COLOR_STANDARD_BT2020`.
const COLOR_STANDARD_BT2020: i32 = 6;
/// BT.601 (625 lines) primaries with BT.709's matrix. Like the next ones, a number
/// Android uses without documenting it in `MediaFormat` (AOSP, `ColorUtils.h`).
const COLOR_STANDARD_BT601_625_UNADJUSTED: i32 = 3;
/// BT.601 (525 lines) primaries with the SMPTE 240M matrix, very close to BT.709's.
const COLOR_STANDARD_BT601_525_UNADJUSTED: i32 = 5;
/// BT.2020 with constant luminance.
const COLOR_STANDARD_BT2020_CONSTANT: i32 = 7;
/// BT.470 (system M), whose matrix is BT.601's but for a rounding.
const COLOR_STANDARD_BT470M: i32 = 8;
/// Display P3 primaries with BT.601's matrix.
const COLOR_STANDARD_DISPLAY_P3: i32 = 10;
/// First of the numbers Android makes up for the pairs of primaries and matrix no
/// standard has: `start + primaries + matrix × count of primaries`
/// (`ColorUtils::wrapColorAspectsIntoColorStandard`).
const COLOR_STANDARD_EXTENDED_START: i32 = 64;
/// How many primaries, and how many matrices, the extended numbers count.
const EXTENDED_PRIMARIES_AND_MATRICES: i32 = 7;
/// First of the numbers for pairs with values Android does not know:
/// `start + primaries + matrix × 256`.
const COLOR_STANDARD_VENDOR_START: i32 = 0x1_0000;
/// How many primaries, and how many matrices, the vendor numbers count.
const VENDOR_PRIMARIES_AND_MATRICES: i32 = 0x100;
/// The least width, or height, of the pictures Android takes to be BT.2020 when
/// nothing says their colours (AOSP, `setDefaultCodecColorAspectsIfNeeded`).
const LEAST_SIDE_GUESSED_AS_BT2020: usize = 3_840;
/// Their least area, for those less wide: a film's in 4K.
const LEAST_AREA_GUESSED_AS_BT2020: usize = 3_840 * 1_634;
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

/// What a `color-standard` number stands for, as far as Kadr knows its parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct StandardColors {
    matrix: Option<SourceMatrix>,
    primaries: Option<SourcePrimaries>,
}

impl StandardColors {
    /// Whether the matrix or the primaries are BT.2020's.
    fn is_bt2020(self) -> bool {
        self.matrix == Some(SourceMatrix::Bt2020) || self.primaries == Some(SourcePrimaries::Bt2020)
    }
}

/// What the `color-standard` number `standard` stands for; `None` when it says
/// nothing (0) or nothing Kadr knows.
fn standard_colors_of(standard: i32) -> Option<StandardColors> {
    let (matrix, primaries) = match standard {
        COLOR_STANDARD_BT709 => (Some(SourceMatrix::Bt709), Some(SourcePrimaries::Bt709)),
        COLOR_STANDARD_BT601_PAL
        | COLOR_STANDARD_BT601_NTSC
        | COLOR_STANDARD_BT470M
        | COLOR_STANDARD_DISPLAY_P3 => (Some(SourceMatrix::Bt601), None),
        COLOR_STANDARD_BT601_625_UNADJUSTED | COLOR_STANDARD_BT601_525_UNADJUSTED => {
            (Some(SourceMatrix::Bt709), None)
        }
        COLOR_STANDARD_BT2020 | COLOR_STANDARD_BT2020_CONSTANT => {
            (Some(SourceMatrix::Bt2020), Some(SourcePrimaries::Bt2020))
        }
        _ => paired_standard_colors_of(standard)?,
    };
    (matrix.is_some() || primaries.is_some()).then_some(StandardColors { matrix, primaries })
}

/// The matrix and primaries of a number Android made up for a pair no standard
/// has, for example BT.709 primaries with BT.601's matrix.
fn paired_standard_colors_of(
    standard: i32,
) -> Option<(Option<SourceMatrix>, Option<SourcePrimaries>)> {
    let (start, count) = if standard >= COLOR_STANDARD_VENDOR_START {
        (COLOR_STANDARD_VENDOR_START, VENDOR_PRIMARIES_AND_MATRICES)
    } else {
        (
            COLOR_STANDARD_EXTENDED_START,
            EXTENDED_PRIMARIES_AND_MATRICES,
        )
    };
    let pair = standard.checked_sub(start)?;
    if !(0..count * count).contains(&pair) {
        return None;
    }
    // The numbers of AOSP's `ColorAspects::Primaries` and `MatrixCoeffs`.
    let primaries = match pair % count {
        1 => Some(SourcePrimaries::Bt709),
        6 => Some(SourcePrimaries::Bt2020),
        _ => None,
    };
    let matrix = match pair / count {
        // SMPTE 240M (4) is very close to BT.709.
        1 | 4 => Some(SourceMatrix::Bt709),
        // BT.470 (2) is BT.601 but for a rounding.
        2 | 3 => Some(SourceMatrix::Bt601),
        5 | 6 => Some(SourceMatrix::Bt2020),
        _ => None,
    };
    Some((matrix, primaries))
}

impl ColorEntries {
    /// These entries, each one that says nothing Kadr knows taken from `fallback`.
    /// The standard names the matrix and the primaries together: they are never
    /// taken one from each side.
    fn or(self, fallback: Self) -> Self {
        let says_a_standard = self.standard_colors().is_some();
        let tags = self.tags();
        Self {
            standard: if says_a_standard {
                self.standard
            } else {
                fallback.standard
            },
            range: tags.range.and(self.range).or(fallback.range),
            transfer: tags.transfer.and(self.transfer).or(fallback.transfer),
        }
    }

    /// What the `color-standard` entry stands for, when it says something.
    fn standard_colors(self) -> Option<StandardColors> {
        self.standard.and_then(standard_colors_of)
    }

    /// Whether the `color-standard` entry says BT.2020.
    fn says_bt2020(self) -> bool {
        self.standard_colors()
            .is_some_and(StandardColors::is_bt2020)
    }

    /// The entries in Kadr's words. Android gives 0 for "not said".
    pub(crate) fn tags(self) -> ColorTags {
        let standard = self.standard_colors().unwrap_or_default();
        ColorTags {
            matrix: standard.matrix,
            range: match self.range {
                Some(COLOR_RANGE_FULL) => Some(YuvRange::Full),
                Some(COLOR_RANGE_LIMITED) => Some(YuvRange::Limited),
                _ => None,
            },
            primaries: standard.primaries,
            transfer: match self.transfer {
                Some(COLOR_TRANSFER_HLG) => Some(TransferCurve::Hlg),
                Some(COLOR_TRANSFER_ST2084) => Some(TransferCurve::Pq),
                Some(0) | None => None,
                Some(_) => Some(TransferCurve::Sdr),
            },
        }
    }
}

/// What the values of a video's decoded pictures mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PictureColors {
    /// Those of an ordinary picture.
    pub(crate) color_space: YuvColorSpace,
    /// Those of an HDR or BT.2020 picture, to convert it to SDR.
    pub(crate) to_convert: Option<SourceColors>,
}

/// What the values of pictures of `width` × `height` mean, from what the decoder
/// says of its `output`, else from what the file says of its `track`, entry by
/// entry, else as video players assume. `has_ten_bits`: whether the file's
/// pictures, or the decoded ones, have 10 bits per sample.
///
/// Two answers of a decoder are not taken as they come:
///
/// - BT.2020 without an HDR curve, for a video whose track does not say it: Android
///   takes untagged 4K videos to be BT.2020, whatever their depth, and converting
///   an ordinary one would redden it. The standard then counts as not said. A
///   10-bit video too small for that guess is believed: the decoder read it in the
///   video itself. One of 8 bits is not: it is hardly ever BT.2020;
/// - another standard than the track's, with no curve: the decoder converted the
///   pictures, so the track's HDR curve is no longer theirs. The curve is SDR.
pub(crate) fn picture_colors_for(
    output: ColorEntries,
    track: ColorEntries,
    has_ten_bits: bool,
    (width, height): (usize, usize),
) -> PictureColors {
    let has_hdr_curve = matches!(
        output.or(track).tags().transfer,
        Some(TransferCurve::Hlg | TransferCurve::Pq)
    );
    let may_be_a_guess = !has_ten_bits || is_guessed_as_bt2020(width, height);
    let is_doubtful_bt2020 =
        output.says_bt2020() && !has_hdr_curve && may_be_a_guess && !track.says_bt2020();
    let output = ColorEntries {
        standard: output.standard.filter(|_| !is_doubtful_bt2020),
        ..output
    };
    let mut entries = output.or(track);
    if was_converted_by_the_decoder(output, track) {
        entries.transfer = Some(COLOR_TRANSFER_SDR_VIDEO);
    }
    let tags = entries.tags();
    PictureColors {
        color_space: ordinary_color_space(tags, width, height),
        to_convert: tags.colors_to_convert(),
    }
}

/// Whether Android takes pictures of `width` × `height` to be BT.2020 when nothing
/// says their colours.
fn is_guessed_as_bt2020(width: usize, height: usize) -> bool {
    width >= LEAST_SIDE_GUESSED_AS_BT2020
        || height >= LEAST_SIDE_GUESSED_AS_BT2020
        || width.saturating_mul(height) >= LEAST_AREA_GUESSED_AS_BT2020
}

/// Whether the decoder names an ordinary standard that is not the track's, and no
/// curve: it gave up the track's colours, and its HDR curve with them.
fn was_converted_by_the_decoder(output: ColorEntries, track: ColorEntries) -> bool {
    let (Some(output_colors), Some(track_colors)) =
        (output.standard_colors(), track.standard_colors())
    else {
        return false;
    };
    output_colors != track_colors && !output_colors.is_bt2020() && output.tags().transfer.is_none()
}

/// The colour space of a picture that is shown as it is. What the entries leave
/// out is what video players assume: limited range, and a matrix that depends on
/// the picture's size.
fn ordinary_color_space(tags: ColorTags, width: usize, height: usize) -> YuvColorSpace {
    let in_pixels = |side: usize| u32::try_from(side).unwrap_or(u32::MAX);
    YuvColorSpace {
        matrix: match tags.matrix {
            Some(SourceMatrix::Bt709) => YuvMatrix::Bt709,
            Some(SourceMatrix::Bt601) => YuvMatrix::Bt601,
            Some(SourceMatrix::Bt2020) | None => {
                YuvMatrix::assumed_for_size(in_pixels(width), in_pixels(height))
            }
        },
        range: tags.range.unwrap_or(YuvRange::Limited),
    }
}

/// Whether the pictures of a stream with these `settings`, in a track of these entries,
/// have the colours of an export, once decoded and before: 8-bit YUV 4:2:0, BT.709,
/// limited range, and not HDR.
///
/// A decoder follows what the stream says, else what the track says, else what Android
/// supposes. Where that last one is not what Kadr supposes, the decoder's answer cannot
/// be told without starting it: these pictures are not taken.
pub(crate) fn has_export_colors(settings: &SequenceSettings, track: ColorEntries) -> bool {
    let (width, height) = (
        settings.picture_size.width_in_pixels as usize,
        settings.picture_size.height_in_pixels as usize,
    );
    let stream = tags_of_description(settings.colour_description);
    let track = track.tags();
    let says_colors = stream.matrix.or(track.matrix).is_some();
    let tags = ColorTags {
        matrix: stream.matrix.or(track.matrix),
        range: if settings.is_full_range {
            Some(YuvRange::Full)
        } else {
            track.range
        },
        primaries: stream.primaries.or(track.primaries),
        transfer: stream.transfer.or(track.transfer),
    };
    settings.is_eight_bit_yuv420
        && tags.colors_to_convert().is_none()
        && ordinary_color_space(tags, width, height) == YuvColorSpace::BT709_LIMITED
        && (says_colors || !is_guessed_as_bt601(width, height))
}

/// What a stream's own description says, in Kadr's words (ITU-T H.273).
fn tags_of_description(description: Option<ColourDescription>) -> ColorTags {
    let Some(description) = description else {
        return ColorTags::default();
    };
    ColorTags {
        matrix: match description.matrix {
            1 => Some(SourceMatrix::Bt709),
            // SMPTE 170M and 240M, FCC and BT.470: none is BT.709's.
            4..=7 => Some(SourceMatrix::Bt601),
            9 | 10 => Some(SourceMatrix::Bt2020),
            _ => None,
        },
        range: None,
        primaries: match description.primaries {
            1 => Some(SourcePrimaries::Bt709),
            9 => Some(SourcePrimaries::Bt2020),
            _ => None,
        },
        transfer: match description.transfer {
            16 => Some(TransferCurve::Pq),
            18 => Some(TransferCurve::Hlg),
            1 | 4..=15 | 17 => Some(TransferCurve::Sdr),
            _ => None,
        },
    }
}

/// Whether Android takes pictures of `width` × `height` to be BT.601 when nothing says
/// their colours: those of a television before high definition, lying or upright (AOSP,
/// `setDefaultCodecColorAspectsIfNeeded`).
fn is_guessed_as_bt601(width: usize, height: usize) -> bool {
    let (shorter, longer) = (width.min(height), width.max(height));
    longer <= 720 && shorter <= 576
}

/// Whether a track's pictures are asked of the decoder with 10 bits: those to
/// convert to SDR, when the track has them. Other videos are decoded as before.
pub(crate) fn is_decoded_with_ten_bits(
    mime_type: &str,
    profile: Option<i32>,
    entries: ColorEntries,
) -> bool {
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

    /// Settings of a stream of ordinary pictures of `width` × `height`, whose colours are
    /// described by `description` (primaries, curve, matrix).
    fn stream_settings(
        (width_in_pixels, height_in_pixels): (u32, u32),
        description: Option<[u32; 3]>,
    ) -> SequenceSettings {
        SequenceSettings {
            picture_size: kadr_core::media_asset::PictureSize {
                width_in_pixels,
                height_in_pixels,
            },
            is_eight_bit_yuv420: true,
            is_progressive: true,
            has_square_pixels: true,
            is_full_range: false,
            colour_description: description.map(|[primaries, transfer, matrix]| {
                ColourDescription {
                    primaries,
                    transfer,
                    matrix,
                }
            }),
            reorder_depth: None,
        }
    }

    #[test]
    fn pictures_in_bt709_can_be_copied_whoever_says_it() {
        let nothing = ColorEntries::default();
        let bt709 = entries(
            COLOR_STANDARD_BT709,
            COLOR_RANGE_LIMITED,
            COLOR_TRANSFER_SDR_VIDEO,
        );
        let small = (320, 192);
        assert!(has_export_colors(
            &stream_settings(small, Some([1, 1, 1])),
            nothing
        ));
        assert!(has_export_colors(&stream_settings(small, None), bt709));
        // Nobody says it: as every player supposes, at these sizes.
        for size in [(1_280, 720), (1_080, 1_920), (3_840, 2_160)] {
            assert!(has_export_colors(&stream_settings(size, None), nothing));
            let not_said = stream_settings(size, Some([2, 2, 2]));
            assert!(has_export_colors(&not_said, ColorEntries::default()));
        }
        // Small pictures are BT.601 for all, or for Android alone.
        for size in [small, (720, 576), (480, 720)] {
            assert!(!has_export_colors(&stream_settings(size, None), nothing));
        }
    }

    #[test]
    fn pictures_of_other_colors_are_not_copied() {
        let size = (1_920, 1_080);
        let nothing = ColorEntries::default();
        // HLG and PQ, BT.2020 without them, and BT.601.
        for description in [[9, 18, 9], [9, 16, 9], [9, 14, 9], [6, 6, 6], [1, 1, 5]] {
            let settings = stream_settings(size, Some(description));
            assert!(!has_export_colors(&settings, nothing), "{description:?}");
        }
        let track = |standard, range, transfer| {
            has_export_colors(
                &stream_settings(size, None),
                entries(standard, range, transfer),
            )
        };
        assert!(!track(
            COLOR_STANDARD_BT2020,
            COLOR_RANGE_LIMITED,
            COLOR_TRANSFER_HLG
        ));
        assert!(!track(
            COLOR_STANDARD_BT709,
            COLOR_RANGE_FULL,
            COLOR_TRANSFER_SDR_VIDEO
        ));
        let full_range = SequenceSettings {
            is_full_range: true,
            ..stream_settings(size, None)
        };
        let ten_bits = SequenceSettings {
            is_eight_bit_yuv420: false,
            ..stream_settings(size, None)
        };
        assert!(!has_export_colors(&full_range, nothing));
        assert!(!has_export_colors(&ten_bits, nothing));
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
        assert_eq!(output.or(track), track);
        // A decoder that already gives SDR pictures is believed.
        let sdr_output = entries(
            COLOR_STANDARD_BT709,
            COLOR_RANGE_LIMITED,
            COLOR_TRANSFER_SDR_VIDEO,
        );
        assert_eq!(sdr_output.or(track), sdr_output);
        assert_eq!(colors_to_convert(sdr_output, track, true), None);
    }

    /// The size of a Full HD picture.
    const FULL_HD: (usize, usize) = (1920, 1080);

    /// A `color-standard` alone.
    fn only_standard(standard: i32) -> ColorEntries {
        ColorEntries {
            standard: Some(standard),
            ..ColorEntries::default()
        }
    }

    fn colors_to_convert(
        output: ColorEntries,
        track: ColorEntries,
        has_ten_bits: bool,
    ) -> Option<SourceColors> {
        picture_colors_for(output, track, has_ten_bits, FULL_HD).to_convert
    }

    fn ordinary(matrix: YuvMatrix, range: YuvRange) -> PictureColors {
        PictureColors {
            color_space: YuvColorSpace { matrix, range },
            to_convert: None,
        }
    }

    #[test]
    fn a_silent_decoder_leaves_the_tracks_matrix_and_range() {
        let track = entries(
            COLOR_STANDARD_BT601_NTSC,
            COLOR_RANGE_FULL,
            COLOR_TRANSFER_SDR_VIDEO,
        );
        let full_range_bt601 = ordinary(YuvMatrix::Bt601, YuvRange::Full);
        for silent_output in [ColorEntries::default(), entries(0, 0, 0)] {
            assert_eq!(
                picture_colors_for(silent_output, track, false, FULL_HD),
                full_range_bt601
            );
        }
        // Entry by entry: a decoder that only leaves out the range.
        assert_eq!(
            picture_colors_for(
                only_standard(COLOR_STANDARD_BT601_PAL),
                track,
                false,
                FULL_HD
            ),
            full_range_bt601
        );
        // What the decoder says comes first.
        assert_eq!(
            picture_colors_for(
                entries(COLOR_STANDARD_BT709, COLOR_RANGE_LIMITED, 0),
                track,
                false,
                FULL_HD
            ),
            ordinary(YuvMatrix::Bt709, YuvRange::Limited)
        );
    }

    #[test]
    fn a_video_nothing_describes_is_read_as_players_do() {
        let silent = ColorEntries::default();
        for (size, matrix) in [
            (FULL_HD, YuvMatrix::Bt709),
            ((1280, 534), YuvMatrix::Bt709),
            ((640, 480), YuvMatrix::Bt601),
        ] {
            assert_eq!(
                picture_colors_for(silent, silent, false, size),
                ordinary(matrix, YuvRange::Limited),
                "{size:?}"
            );
        }
    }

    #[test]
    fn a_decoder_alone_does_not_make_an_ordinary_video_bt2020() {
        let silent = ColorEntries::default();
        let bt709 = entries(
            COLOR_STANDARD_BT709,
            COLOR_RANGE_LIMITED,
            COLOR_TRANSFER_SDR_VIDEO,
        );
        for bt2020 in [
            only_standard(COLOR_STANDARD_BT2020),
            entries(
                COLOR_STANDARD_BT2020,
                COLOR_RANGE_LIMITED,
                COLOR_TRANSFER_SDR_VIDEO,
            ),
        ] {
            for track in [silent, bt709] {
                assert_eq!(
                    picture_colors_for(bt2020, track, false, (3840, 2160)),
                    ordinary(YuvMatrix::Bt709, YuvRange::Limited)
                );
            }
            // The track says it too.
            assert!(colors_to_convert(bt2020, bt2020, false).is_some());
        }
        // HDR curves are believed, whoever says them.
        let hlg = entries(COLOR_STANDARD_BT2020, 0, COLOR_TRANSFER_HLG);
        assert!(colors_to_convert(hlg, silent, false).is_some());
    }

    #[test]
    fn a_ten_bit_video_is_bt2020_on_the_decoders_word_unless_android_guesses_it() {
        let silent = ColorEntries::default();
        let bt2020 = entries(
            COLOR_STANDARD_BT2020,
            COLOR_RANGE_LIMITED,
            COLOR_TRANSFER_SDR_VIDEO,
        );
        // Guessed for any untagged video this large, lying or standing.
        for size in [(3840, 2160), (2160, 3840), (3840, 1600), (3414, 1920)] {
            assert_eq!(
                picture_colors_for(bt2020, silent, true, size),
                ordinary(YuvMatrix::Bt709, YuvRange::Limited),
                "{size:?}"
            );
            let is_converted = |output, track| {
                picture_colors_for(output, track, true, size)
                    .to_convert
                    .is_some()
            };
            assert!(is_converted(bt2020, bt2020), "the track says it, {size:?}");
            let hlg = entries(COLOR_STANDARD_BT2020, 0, COLOR_TRANSFER_HLG);
            assert!(is_converted(hlg, silent), "an HDR curve, {size:?}");
        }
        for size in [FULL_HD, (2560, 1440), (3200, 1800)] {
            assert!(
                picture_colors_for(bt2020, silent, true, size)
                    .to_convert
                    .is_some(),
                "{size:?}"
            );
        }
    }

    #[test]
    fn pictures_the_decoder_converted_are_not_converted_again() {
        let track = entries(
            COLOR_STANDARD_BT2020,
            COLOR_RANGE_LIMITED,
            COLOR_TRANSFER_HLG,
        );
        for (standard, matrix) in [
            (COLOR_STANDARD_BT709, YuvMatrix::Bt709),
            (COLOR_STANDARD_BT601_PAL, YuvMatrix::Bt601),
        ] {
            assert_eq!(
                picture_colors_for(only_standard(standard), track, true, FULL_HD),
                ordinary(matrix, YuvRange::Limited)
            );
        }
        // One that names the same standard only left the curve out.
        let hlg = colors_to_convert(only_standard(COLOR_STANDARD_BT2020), track, true);
        assert_eq!(hlg.map(|colors| colors.transfer), Some(TransferCurve::Hlg));
        // So did one with a curve of its own beside another standard.
        let own_curve = entries(COLOR_STANDARD_BT709, 0, COLOR_TRANSFER_HLG);
        assert!(colors_to_convert(own_curve, track, true).is_some());
    }

    #[test]
    fn numbers_android_makes_up_for_mixed_standards_tell_the_matrix() {
        let colors = |matrix, primaries| Some(StandardColors { matrix, primaries });
        // BT.709 primaries (1) with BT.601's matrix (3).
        assert_eq!(
            standard_colors_of(64 + 1 + 3 * 7),
            colors(Some(SourceMatrix::Bt601), Some(SourcePrimaries::Bt709))
        );
        // BT.2020 primaries (6) with BT.709's matrix (1).
        assert_eq!(
            standard_colors_of(64 + 6 + 7),
            colors(Some(SourceMatrix::Bt709), Some(SourcePrimaries::Bt2020))
        );
        // The same, as a phone maker's number.
        assert_eq!(
            standard_colors_of(0x1_0000 + 6 + 0x100),
            colors(Some(SourceMatrix::Bt709), Some(SourcePrimaries::Bt2020))
        );
        // PAL primaries with BT.709's matrix have a number of their own.
        assert_eq!(
            standard_colors_of(3),
            colors(Some(SourceMatrix::Bt709), None)
        );
        for says_nothing in [i32::MIN, -1, 0, 9, 63, 64, 64 + 49, 0x2_0000, i32::MAX] {
            assert_eq!(standard_colors_of(says_nothing), None, "{says_nothing}");
        }
        assert_eq!(
            picture_colors_for(only_standard(86), ColorEntries::default(), false, FULL_HD),
            ordinary(YuvMatrix::Bt601, YuvRange::Limited)
        );
    }
}
