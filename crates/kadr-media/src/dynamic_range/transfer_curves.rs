//! The curves and matrices that turn an HDR or wide-gamut signal into light, and
//! that light into what an ordinary (SDR) screen shows.
//!
//! Light is counted in *reference whites*: 1.0 is 203 cd/m² ("nits"), the white
//! of a page or of an interface shown beside HDR video (ITU-R BT.2408). Phones
//! show their HDR videos so, next to a user interface whose white is 1.0: the
//! middle greys and faces come out as in the phone's gallery, and only what is
//! brighter than half the reference white is compressed, to keep the highlights.

use super::source_colors::{SourcePrimaries, TransferCurve};

/// The light of 1.0, in cd/m² (ITU-R BT.2408's reference white).
pub(super) const REFERENCE_WHITE_IN_NITS: f64 = 203.0;
/// The light of the brightest HLG signal on the screen HLG is defined for.
const HLG_PEAK_IN_NITS: f64 = 1000.0;
/// The exponent HLG applies to a scene's luminance on that screen (BT.2100's
/// system gamma), less one: each colour is multiplied by `luminance^0.2`.
pub(super) const HLG_LUMINANCE_EXPONENT: f64 = 0.2;
/// Reference whites the brightest scene light becomes on an HLG screen.
pub(super) const HLG_PEAK: f64 = HLG_PEAK_IN_NITS / REFERENCE_WHITE_IN_NITS;
/// The gamma of ordinary screens, which writes the converted pictures.
pub(super) const SDR_GAMMA: f64 = 2.2;

/// Light up to here is shown as it is; brighter light is compressed.
pub(super) const TONE_MAPPING_KNEE: f64 = 0.5;
/// The light shown as an SDR screen's white: 1000 cd/m², the peak of phones'
/// HDR videos. Anything brighter is white too.
const TONE_MAPPING_PEAK: f64 = 1000.0 / REFERENCE_WHITE_IN_NITS;
/// [`TONE_MAPPING_PEAK`] measured from the knee, the knee-to-white distance
/// being 1.
pub(super) const TONE_MAPPING_RELATIVE_PEAK: f64 =
    (TONE_MAPPING_PEAK - TONE_MAPPING_KNEE) / (1.0 - TONE_MAPPING_KNEE);

/// BT.2020 light to BT.709 light, both with the D65 white (ITU-R BT.2087). The
/// luminance does not change.
const BT2020_TO_BT709: [[f64; 3]; 3] = [
    [1.660_491, -0.587_641, -0.072_850],
    [-0.124_550, 1.132_900, -0.008_350],
    [-0.018_151, -0.100_579, 1.118_730],
];
/// Light that needs no change.
const IDENTITY: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The matrix from `primaries` light to BT.709 light.
pub(super) fn matrix_to_bt709(primaries: SourcePrimaries) -> [[f64; 3]; 3] {
    match primaries {
        SourcePrimaries::Bt709 => IDENTITY,
        SourcePrimaries::Bt2020 => BT2020_TO_BT709,
    }
}

/// How much each colour of `primaries` light counts in its luminance.
pub(super) fn luminance_weights(primaries: SourcePrimaries) -> [f64; 3] {
    match primaries {
        SourcePrimaries::Bt709 => [0.2126, 0.7152, 0.0722],
        SourcePrimaries::Bt2020 => [0.2627, 0.6780, 0.0593],
    }
}

/// The light one colour of a signal (0 to 1) stands for: of the filmed scene for
/// HLG (0 to 1), of the screen for the others (in reference whites).
pub(super) fn light_of_signal(signal: f64, transfer: TransferCurve) -> f64 {
    match transfer {
        TransferCurve::Sdr => signal.powf(SDR_GAMMA),
        TransferCurve::Hlg => hlg_scene_light(signal),
        TransferCurve::Pq => pq_light_in_nits(signal) / REFERENCE_WHITE_IN_NITS,
    }
}

/// BT.2100's constants of the HLG curve.
const HLG_A: f64 = 0.178_832_77;
const HLG_B: f64 = 0.284_668_92;
const HLG_C: f64 = 0.559_910_73;

/// The scene light (0 to 1) of an HLG signal: the inverse of BT.2100's HLG OETF.
fn hlg_scene_light(signal: f64) -> f64 {
    if signal <= 0.5 {
        signal * signal / 3.0
    } else {
        (((signal - HLG_C) / HLG_A).exp() + HLG_B) / 12.0
    }
}

/// SMPTE ST 2084's constants of the PQ curve.
const PQ_M1: f64 = 2610.0 / 16384.0;
const PQ_M2: f64 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f64 = 3424.0 / 4096.0;
const PQ_C2: f64 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f64 = 2392.0 / 4096.0 * 32.0;
/// The light of the largest PQ signal.
const PQ_PEAK_IN_NITS: f64 = 10_000.0;

/// The light of a PQ signal, in cd/m² (SMPTE ST 2084's EOTF).
fn pq_light_in_nits(signal: f64) -> f64 {
    let power = signal.powf(1.0 / PQ_M2);
    let ratio = (power - PQ_C1).max(0.0) / (PQ_C2 - PQ_C3 * power);
    PQ_PEAK_IN_NITS * ratio.powf(1.0 / PQ_M1)
}

/// The same conversion as `picture_conversion`, for one colour, computed step by
/// step with exact powers: what its fast version is checked against.
#[cfg(test)]
pub(super) mod exact {
    use super::super::source_colors::SourceColors;
    use super::*;
    use crate::video_frame::YuvRange;

    /// `light` (in reference whites) as an SDR screen shows it, 0 to 1:
    /// unchanged up to the knee, then compressed so that the peak is white.
    pub(crate) fn tone_mapped(light: f64) -> f64 {
        if light <= TONE_MAPPING_KNEE {
            return light;
        }
        let headroom = 1.0 - TONE_MAPPING_KNEE;
        let above = (light - TONE_MAPPING_KNEE) / headroom;
        let peak = TONE_MAPPING_RELATIVE_PEAK;
        let compressed = above * (1.0 + above / (peak * peak)) / (1.0 + above);
        (TONE_MAPPING_KNEE + headroom * compressed).min(1.0)
    }

    pub(crate) fn weighted_sum(weights: [f64; 3], values: [f64; 3]) -> f64 {
        weights[0] * values[0] + weights[1] * values[1] + weights[2] * values[2]
    }

    /// The light a signal (each colour 0 to 1) shows, in reference whites, in
    /// the source's primaries.
    pub(crate) fn shown_light(signal: [f64; 3], colors: SourceColors) -> [f64; 3] {
        let light = signal.map(|value| light_of_signal(value.clamp(0.0, 1.0), colors.transfer));
        if colors.transfer != TransferCurve::Hlg {
            return light;
        }
        let luminance = weighted_sum(luminance_weights(colors.primaries), light);
        light.map(|value| HLG_PEAK * luminance.powf(HLG_LUMINANCE_EXPONENT) * value)
    }

    /// The SDR R'G'B' colour (0 to 1) of a signal.
    pub(crate) fn sdr_color_of(signal: [f64; 3], colors: SourceColors) -> [f64; 3] {
        let light = shown_light(signal, colors);
        let light = matrix_to_bt709(colors.primaries).map(|row| weighted_sum(row, light));
        let luminance = weighted_sum(luminance_weights(SourcePrimaries::Bt709), light);
        let lowest = light[0].min(light[1]).min(light[2]);
        let light = if lowest < 0.0 {
            // Outside what BT.709 can show: just enough grey to bring it back.
            let kept = luminance / (luminance - lowest);
            light.map(|value| (luminance + kept * (value - luminance)).max(0.0))
        } else {
            light
        };
        let brightest = light[0].max(light[1]).max(light[2]);
        if brightest <= 0.0 {
            return [0.0; 3];
        }
        let shown = if colors.transfer == TransferCurve::Sdr {
            brightest.min(1.0)
        } else {
            tone_mapped(brightest)
        };
        light.map(|value| (value * shown / brightest).min(1.0).powf(1.0 / SDR_GAMMA))
    }

    /// The R'G'B' signal (unclamped) of stored Y, U and V samples.
    pub(crate) fn signal_of(yuv: [f64; 3], bit_depth: u32, colors: SourceColors) -> [f64; 3] {
        let depth_scale = f64::from(1_u32 << (bit_depth - 8));
        let (black, luma_span, chroma_span) = match colors.range {
            YuvRange::Limited => (16.0 * depth_scale, 219.0 * depth_scale, 224.0 * depth_scale),
            YuvRange::Full => {
                let largest = f64::from((1_u32 << bit_depth) - 1);
                (0.0, largest, largest)
            }
        };
        let neutral = 128.0 * depth_scale;
        let luma = (yuv[0] - black) / luma_span;
        let (cb, cr) = (
            (yuv[1] - neutral) / chroma_span,
            (yuv[2] - neutral) / chroma_span,
        );
        let (red_weight, blue_weight) = colors.matrix.red_and_blue_weights();
        let red = luma + 2.0 * (1.0 - red_weight) * cr;
        let blue = luma + 2.0 * (1.0 - blue_weight) * cb;
        let green =
            (luma - red_weight * red - blue_weight * blue) / (1.0 - red_weight - blue_weight);
        [red, green, blue]
    }

    /// The signal of a light in reference whites, in the source's primaries: the
    /// inverse of [`shown_light`].
    pub(crate) fn signal_showing(light: [f64; 3], colors: SourceColors) -> [f64; 3] {
        match colors.transfer {
            TransferCurve::Sdr => light.map(|value| value.max(0.0).powf(1.0 / SDR_GAMMA)),
            TransferCurve::Pq => light.map(|value| {
                let power =
                    (value.max(0.0) * REFERENCE_WHITE_IN_NITS / PQ_PEAK_IN_NITS).powf(PQ_M1);
                ((PQ_C1 + PQ_C2 * power) / (1.0 + PQ_C3 * power)).powf(PQ_M2)
            }),
            TransferCurve::Hlg => {
                let light = light.map(|value| value.max(0.0) / HLG_PEAK);
                let luminance = weighted_sum(luminance_weights(colors.primaries), light);
                if luminance <= 0.0 {
                    return [0.0; 3];
                }
                let scene_gain =
                    luminance.powf(-HLG_LUMINANCE_EXPONENT / (1.0 + HLG_LUMINANCE_EXPONENT));
                light.map(|value| {
                    let scene_light = value * scene_gain;
                    if scene_light <= 1.0 / 12.0 {
                        (3.0 * scene_light).sqrt()
                    } else {
                        HLG_A * (12.0 * scene_light - HLG_B).ln() + HLG_C
                    }
                })
            }
        }
    }

    /// Stored Y, U and V samples (not rounded) of an R'G'B' signal: the inverse of
    /// [`signal_of`], in limited range.
    pub(crate) fn limited_samples_of(
        signal: [f64; 3],
        bit_depth: u32,
        colors: SourceColors,
    ) -> [f64; 3] {
        let depth_scale = f64::from(1_u32 << (bit_depth - 8));
        let (red_weight, blue_weight) = colors.matrix.red_and_blue_weights();
        let green_weight = 1.0 - red_weight - blue_weight;
        let luma = weighted_sum([red_weight, green_weight, blue_weight], signal);
        let cb = (signal[2] - luma) / (2.0 * (1.0 - blue_weight));
        let cr = (signal[0] - luma) / (2.0 * (1.0 - red_weight));
        [
            (16.0 + 219.0 * luma) * depth_scale,
            (128.0 + 224.0 * cb) * depth_scale,
            (128.0 + 224.0 * cr) * depth_scale,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::super::source_colors::{SourceColors, SourceMatrix};
    use super::exact::{sdr_color_of, shown_light, signal_showing, tone_mapped, weighted_sum};
    use super::*;
    use crate::video_frame::YuvRange;

    fn bt2020(transfer: TransferCurve) -> SourceColors {
        SourceColors {
            matrix: SourceMatrix::Bt2020,
            range: YuvRange::Limited,
            primaries: SourcePrimaries::Bt2020,
            transfer,
        }
    }

    fn nits_of_grey(signal: f64, transfer: TransferCurve) -> f64 {
        shown_light([signal; 3], bt2020(transfer))[0] * REFERENCE_WHITE_IN_NITS
    }

    #[test]
    fn the_curves_give_the_standards_reference_levels() {
        // BT.2408: the reference white is 75 % HLG and 58 % PQ, 203 cd/m²; the
        // 18 % grey card is 38 % in both, 26 cd/m².
        let checks = [
            (TransferCurve::Hlg, 0.75, 203.0, 1.0),
            (TransferCurve::Hlg, 1.0, 1000.0, 0.5),
            (TransferCurve::Hlg, 0.38, 26.0, 1.0),
            (TransferCurve::Pq, 0.58, 203.0, 2.0),
            (TransferCurve::Pq, 0.38, 26.0, 1.0),
            (TransferCurve::Pq, 1.0, 10_000.0, 0.5),
        ];
        for (transfer, signal, expected_nits, tolerance) in checks {
            let nits = nits_of_grey(signal, transfer);
            assert!(
                (nits - expected_nits).abs() <= tolerance,
                "{transfer:?} at {signal}: {nits} cd/m²"
            );
        }
        for transfer in [TransferCurve::Sdr, TransferCurve::Hlg, TransferCurve::Pq] {
            assert_eq!(nits_of_grey(0.0, transfer), 0.0, "{transfer:?} black");
        }
    }

    #[test]
    fn tone_mapping_keeps_mid_tones_and_makes_the_peak_white() {
        assert_eq!(tone_mapped(0.1), 0.1);
        assert_eq!(tone_mapped(TONE_MAPPING_KNEE), TONE_MAPPING_KNEE);
        // The slope does not jump at the knee.
        let step = 1e-6;
        let slope = (tone_mapped(TONE_MAPPING_KNEE + step) - TONE_MAPPING_KNEE) / step;
        assert!((slope - 1.0).abs() < 1e-4, "{slope}");
        assert!((tone_mapped(TONE_MAPPING_PEAK) - 1.0).abs() < 1e-9);
        assert_eq!(tone_mapped(50.0), 1.0);
        let mut previous = 0.0;
        for index in 0..=1000 {
            let shown = tone_mapped(f64::from(index) * 0.005);
            assert!(shown >= previous, "at {index}");
            previous = shown;
        }
    }

    #[test]
    fn the_gamut_matrix_keeps_white_and_luminance() {
        for row in BT2020_TO_BT709 {
            assert!((row.iter().sum::<f64>() - 1.0).abs() < 1e-9, "{row:?}");
        }
        for light in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
            let converted = BT2020_TO_BT709.map(|row| weighted_sum(row, light));
            let before = weighted_sum(luminance_weights(SourcePrimaries::Bt2020), light);
            let after = weighted_sum(luminance_weights(SourcePrimaries::Bt709), converted);
            assert!((before - after).abs() < 1e-3, "{light:?}");
        }
    }

    #[test]
    fn a_signal_and_its_light_are_inverse() {
        for transfer in [TransferCurve::Sdr, TransferCurve::Hlg, TransferCurve::Pq] {
            let colors = bt2020(transfer);
            for light in [[0.3, 0.2, 0.1], [0.9, 0.9, 0.9], [0.02, 0.4, 0.7]] {
                let shown = shown_light(signal_showing(light, colors), colors);
                for (value, expected) in shown.iter().zip(light) {
                    assert!((value - expected).abs() < 1e-9, "{transfer:?} {light:?}");
                }
            }
        }
    }

    #[test]
    fn colours_bt709_cannot_show_stay_within_it() {
        for transfer in [TransferCurve::Sdr, TransferCurve::Hlg, TransferCurve::Pq] {
            for signal in [
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [0.0, 0.7, 0.7],
                [1.0, 1.0, 0.0],
            ] {
                let color = sdr_color_of(signal, bt2020(transfer));
                assert!(
                    color.iter().all(|value| (0.0..=1.0).contains(value)),
                    "{transfer:?} {signal:?} gives {color:?}"
                );
                // The strongest colours stay the strongest, however much grey was
                // needed (a pure BT.2020 green is far outside BT.709).
                let weakest_lit = (0..3)
                    .filter(|&index| signal[index] > 0.0)
                    .map(|index| color[index])
                    .fold(1.0, f64::min);
                for index in (0..3).filter(|&index| signal[index] == 0.0) {
                    assert!(
                        color[index] < weakest_lit,
                        "{transfer:?} {signal:?} gives {color:?}"
                    );
                }
            }
        }
    }
}
