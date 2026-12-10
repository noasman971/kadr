//! Colour adjustment: exposure, contrast, highlights and shadows, saturation,
//! hue, temperature and tint.
//!
//! The same formula runs on the CPU ([`adjust_color`]) and on the GPU
//! (`adjust_color` in `gpu/layers.wgsl`), on gamma-encoded colours from 0 to 1,
//! after the picture is sampled (and keyed) and before the LUT (decision
//! record 0108):
//!
//! 1. exposure: multiply by 2^stops;
//! 2. contrast: stretch around mid-grey (0.5);
//! 3. highlights and shadows: add light where the pixel's brightness is in the
//!    light or dark tones, never at pure black or white;
//! 4. saturation: move away from (or towards) the pixel's brightness;
//! 5. hue: turn the pixel's chroma (BT.709 Cb, Cr) around grey, keeping its
//!    brightness;
//! 6. temperature: add red and remove blue (warmer), or the reverse (cooler);
//! 7. tint: remove green and add red and blue (magenta), or the reverse;
//! 8. clamp to 0–1.

use kadr_core::effect::ColorAdjustment;

/// How many colour adjustments one layer can have; further ones are ignored
/// (and reported by the export).
pub const MAXIMUM_COLOR_ADJUSTMENTS_PER_LAYER: usize = 4;

/// Contribution of red, green and blue to brightness (BT.709).
pub(crate) const BRIGHTNESS_WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];
/// Red added and blue removed at temperature +1.
const TEMPERATURE_STRENGTH: f32 = 0.1;
/// Green removed at tint +1; red and blue each get half of it.
const TINT_STRENGTH: f32 = 0.1;
/// The light added at highlights or shadows +1, where their tone is strongest.
const TONE_STRENGTH: f32 = 0.25;
/// Scales `b·(1 − b)²` and `b²·(1 − b)` to 1 at their peaks (b = 1/3 and 2/3).
const TONE_CURVE_PEAK_SCALE: f32 = 27.0 / 4.0;
/// The grey contrast pivots around.
const MID_GREY: f32 = 0.5;

/// Brightness of a colour (BT.709 weights).
pub(crate) fn brightness_of(rgb: [f32; 3]) -> f32 {
    rgb.iter()
        .zip(BRIGHTNESS_WEIGHTS)
        .map(|(channel, weight)| channel * weight)
        .sum()
}

/// BT.709 chroma of a gamma-encoded colour: Cb and Cr, each from −0.5 to 0.5.
pub(crate) fn chroma_of(rgb: [f32; 3]) -> [f32; 2] {
    let brightness = brightness_of(rgb);
    [
        (rgb[2] - brightness) / CHROMA_BLUE_SCALE,
        (rgb[0] - brightness) / CHROMA_RED_SCALE,
    ]
}

/// `2·(1 − Kb)` and `2·(1 − Kr)` of BT.709: Cb = (B − Y) / 1.8556.
pub(crate) const CHROMA_BLUE_SCALE: f32 = 2.0 * (1.0 - BRIGHTNESS_WEIGHTS[2]);
/// Cr = (R − Y) / 1.5748.
pub(crate) const CHROMA_RED_SCALE: f32 = 2.0 * (1.0 - BRIGHTNESS_WEIGHTS[0]);

/// The colour with the same brightness as `rgb` and the chroma changed by
/// (`cb_change`, `cr_change`).
pub(crate) fn with_chroma_changed(rgb: [f32; 3], cb_change: f32, cr_change: f32) -> [f32; 3] {
    let red_change = CHROMA_RED_SCALE * cr_change;
    let blue_change = CHROMA_BLUE_SCALE * cb_change;
    let green_change = -(BRIGHTNESS_WEIGHTS[0] * red_change + BRIGHTNESS_WEIGHTS[2] * blue_change)
        / BRIGHTNESS_WEIGHTS[1];
    [
        rgb[0] + red_change,
        rgb[1] + green_change,
        rgb[2] + blue_change,
    ]
}

/// Applies one adjustment to a colour (each channel from 0 to 1).
pub fn adjust_color(rgb: [f32; 3], adjustment: &ColorAdjustment) -> [f32; 3] {
    let exposure_multiplier = adjustment.exposure_in_stops.exp2();
    let exposed = rgb.map(|channel| channel * exposure_multiplier);
    let contrasted =
        exposed.map(|channel| (channel - MID_GREY) * adjustment.contrast_multiplier + MID_GREY);
    let toned = with_tones_shifted(
        contrasted,
        adjustment.shadows_shift,
        adjustment.highlights_shift,
    );
    let brightness = brightness_of(toned);
    let saturated =
        toned.map(|channel| brightness + (channel - brightness) * adjustment.saturation_multiplier);
    let turned = with_hue_turned(saturated, adjustment.hue_shift_in_degrees.to_radians());
    let temperature_shift = TEMPERATURE_STRENGTH * adjustment.temperature_shift;
    let tint_shift = TINT_STRENGTH * adjustment.tint_shift;
    [
        turned[0] + temperature_shift + tint_shift / 2.0,
        turned[1] - tint_shift,
        turned[2] - temperature_shift + tint_shift / 2.0,
    ]
    .map(|channel| channel.clamp(0.0, 1.0))
}

/// Adds light to the dark tones (`shadows_shift`) and the light tones
/// (`highlights_shift`), weighted by curves that are 0 at black and white.
fn with_tones_shifted(rgb: [f32; 3], shadows_shift: f32, highlights_shift: f32) -> [f32; 3] {
    if shadows_shift == 0.0 && highlights_shift == 0.0 {
        return rgb;
    }
    let tone = brightness_of(rgb).clamp(0.0, 1.0);
    let shadow_weight = TONE_CURVE_PEAK_SCALE * tone * (1.0 - tone) * (1.0 - tone);
    let highlight_weight = TONE_CURVE_PEAK_SCALE * tone * tone * (1.0 - tone);
    let light_added =
        TONE_STRENGTH * (shadows_shift * shadow_weight + highlights_shift * highlight_weight);
    rgb.map(|channel| channel + light_added)
}

/// Turns the colour's chroma by `angle_in_radians` (positive: red towards
/// yellow), keeping its brightness.
fn with_hue_turned(rgb: [f32; 3], angle_in_radians: f32) -> [f32; 3] {
    if angle_in_radians == 0.0 {
        return rgb;
    }
    let [cb, cr] = chroma_of(rgb);
    let (sine, cosine) = angle_in_radians.sin_cos();
    let turned_cb = cb * cosine - cr * sine;
    let turned_cr = cb * sine + cr * cosine;
    with_chroma_changed(rgb, turned_cb - cb, turned_cr - cr)
}

/// Applies several adjustments in order.
pub fn adjust_color_in_sequence(rgb: [f32; 3], adjustments: &[ColorAdjustment]) -> [f32; 3] {
    adjustments
        .iter()
        .take(MAXIMUM_COLOR_ADJUSTMENTS_PER_LAYER)
        .fold(rgb, adjust_color)
}

/// The twelve numbers the GPU shader reads for one adjustment, as three rows:
/// exposure multiplier, contrast, saturation, temperature; tint, cosine and
/// sine of the hue angle, unused; shadows, highlights, unused, unused.
pub(crate) fn shader_values(adjustment: &ColorAdjustment) -> [[f32; 4]; 3] {
    let (sine, cosine) = adjustment.hue_shift_in_degrees.to_radians().sin_cos();
    [
        [
            adjustment.exposure_in_stops.exp2(),
            adjustment.contrast_multiplier,
            adjustment.saturation_multiplier,
            adjustment.temperature_shift,
        ],
        [adjustment.tint_shift, cosine, sine, 0.0],
        [
            adjustment.shadows_shift,
            adjustment.highlights_shift,
            0.0,
            0.0,
        ],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(first: [f32; 3], second: [f32; 3]) -> bool {
        first.iter().zip(second).all(|(a, b)| (a - b).abs() < 1e-5)
    }

    #[test]
    fn the_neutral_adjustment_changes_nothing() {
        let colour = [0.2, 0.5, 0.9];
        assert!(close(
            adjust_color(colour, &ColorAdjustment::NEUTRAL),
            colour
        ));
    }

    #[test]
    fn one_stop_of_exposure_doubles_the_light() {
        let brighter = ColorAdjustment {
            exposure_in_stops: 1.0,
            ..ColorAdjustment::NEUTRAL
        };
        assert!(close(
            adjust_color([0.1, 0.2, 0.3], &brighter),
            [0.2, 0.4, 0.6]
        ));
        assert!(
            close(adjust_color([0.8, 0.8, 0.8], &brighter), [1.0, 1.0, 1.0]),
            "clamped"
        );
    }

    #[test]
    fn zero_saturation_gives_grey() {
        let black_and_white = ColorAdjustment {
            saturation_multiplier: 0.0,
            ..ColorAdjustment::NEUTRAL
        };
        let [red, green, blue] = adjust_color([1.0, 0.0, 0.0], &black_and_white);
        assert!((red - green).abs() < 1e-6 && (green - blue).abs() < 1e-6);
        assert!((red - 0.2126).abs() < 1e-5);
    }

    #[test]
    fn contrast_pivots_around_mid_grey_and_warmth_shifts_red_and_blue() {
        let flat = ColorAdjustment {
            contrast_multiplier: 0.0,
            ..ColorAdjustment::NEUTRAL
        };
        assert!(close(adjust_color([0.1, 0.9, 0.3], &flat), [0.5, 0.5, 0.5]));
        let warm = ColorAdjustment {
            temperature_shift: 1.0,
            ..ColorAdjustment::NEUTRAL
        };
        assert!(close(adjust_color([0.5, 0.5, 0.5], &warm), [0.6, 0.5, 0.4]));
    }

    #[test]
    fn tint_moves_between_green_and_magenta() {
        let magenta = ColorAdjustment {
            tint_shift: 1.0,
            ..ColorAdjustment::NEUTRAL
        };
        assert!(close(
            adjust_color([0.5, 0.5, 0.5], &magenta),
            [0.55, 0.4, 0.55]
        ));
        let green = ColorAdjustment {
            tint_shift: -1.0,
            ..ColorAdjustment::NEUTRAL
        };
        assert!(close(
            adjust_color([0.5, 0.5, 0.5], &green),
            [0.45, 0.6, 0.45]
        ));
    }

    #[test]
    fn turning_the_hue_keeps_brightness_and_leaves_grey_alone() {
        let turned = ColorAdjustment {
            hue_shift_in_degrees: 120.0,
            ..ColorAdjustment::NEUTRAL
        };
        let grey = [0.4, 0.4, 0.4];
        assert!(close(adjust_color(grey, &turned), grey));
        let orange = [0.8, 0.5, 0.2];
        let result = adjust_color(orange, &turned);
        assert!((brightness_of(result) - brightness_of(orange)).abs() < 1e-4);
        // A third of a turn takes an orange towards green-cyan: less red, more
        // green and blue.
        assert!(result[0] < orange[0] && result[2] > orange[2]);
        // Two half turns make a whole one, which changes nothing.
        let half_turn = ColorAdjustment {
            hue_shift_in_degrees: 180.0,
            ..ColorAdjustment::NEUTRAL
        };
        let whole_turn = adjust_color(adjust_color([0.3, 0.5, 0.4], &half_turn), &half_turn);
        assert!(close(whole_turn, [0.3, 0.5, 0.4]));
        // A small positive turn moves red towards yellow.
        let slightly = ColorAdjustment {
            hue_shift_in_degrees: 20.0,
            ..ColorAdjustment::NEUTRAL
        };
        let [red, green, _] = adjust_color([0.8, 0.1, 0.1], &slightly);
        assert!(green > 0.1 && red < 0.8, "{red} {green}");
    }

    #[test]
    fn shadows_and_highlights_spare_black_and_white() {
        let lifted = ColorAdjustment {
            shadows_shift: 1.0,
            highlights_shift: -1.0,
            ..ColorAdjustment::NEUTRAL
        };
        assert!(close(adjust_color([0.0; 3], &lifted), [0.0; 3]));
        assert!(close(adjust_color([1.0; 3], &lifted), [1.0; 3]));
        // At a third, the shadows' curve peaks (1) and the highlights' is at
        // half its peak: the grey gains half the strength.
        let third = 1.0 / 3.0;
        let lifted_shadow = adjust_color([third; 3], &lifted)[0];
        let expected = third + TONE_STRENGTH * (1.0 - 0.5);
        assert!((lifted_shadow - expected).abs() < 1e-5, "{lifted_shadow}");
        // A light grey is darkened.
        assert!(adjust_color([0.7; 3], &lifted)[0] < 0.7);
    }
}
