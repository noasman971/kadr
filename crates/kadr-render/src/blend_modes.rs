//! Blend modes: how a layer's colours combine with the canvas below it
//! (decision record 0105).
//!
//! The formulas are those of the W3C's "Compositing and Blending Level 1",
//! on gamma-encoded channels from 0 to 1, as image editors apply them. The
//! layer's coverage (its transparency times its opacity) then mixes the
//! blended colour with the backdrop:
//! `result = backdrop × (1 − coverage) + blend(backdrop, layer) × coverage`,
//! which is the usual "over" for [`BlendMode::Normal`]. The canvas below is
//! always opaque, so the backdrop's own transparency never comes into it.
//!
//! The GPU applies the same formulas in `blended` (`gpu/blend_modes.wgsl`),
//! reading the canvas below from a copy taken just before the layer is drawn.

use kadr_core::compositing::BlendMode;

/// Largest 8-bit channel value.
const FULL_CHANNEL: f32 = 255.0;

/// The number the GPU shader reads for a blend mode.
pub(crate) fn shader_index(mode: BlendMode) -> f32 {
    match mode {
        BlendMode::Normal => 0.0,
        BlendMode::Multiply => 1.0,
        BlendMode::Screen => 2.0,
        BlendMode::Overlay => 3.0,
        BlendMode::Add => 4.0,
        BlendMode::Darken => 5.0,
        BlendMode::Lighten => 6.0,
        BlendMode::SoftLight => 7.0,
        BlendMode::Difference => 8.0,
    }
}

/// One channel of `source` blended over `backdrop` (both from 0 to 1).
pub fn blend_channel(mode: BlendMode, backdrop: f32, source: f32) -> f32 {
    match mode {
        BlendMode::Normal => source,
        BlendMode::Multiply => backdrop * source,
        BlendMode::Screen => screen(backdrop, source),
        BlendMode::Overlay => hard_light(source, backdrop),
        BlendMode::Add => (backdrop + source).min(1.0),
        BlendMode::Darken => backdrop.min(source),
        BlendMode::Lighten => backdrop.max(source),
        BlendMode::SoftLight => soft_light(backdrop, source),
        BlendMode::Difference => (backdrop - source).abs(),
    }
}

fn screen(backdrop: f32, source: f32) -> f32 {
    backdrop + source - backdrop * source
}

/// Hard light of `source` over `backdrop`; overlay is hard light with the two
/// swapped.
fn hard_light(backdrop: f32, source: f32) -> f32 {
    if source <= 0.5 {
        backdrop * 2.0 * source
    } else {
        screen(backdrop, 2.0 * source - 1.0)
    }
}

fn soft_light(backdrop: f32, source: f32) -> f32 {
    if source <= 0.5 {
        backdrop - (1.0 - 2.0 * source) * backdrop * (1.0 - backdrop)
    } else {
        let lifted = if backdrop <= 0.25 {
            ((16.0 * backdrop - 12.0) * backdrop + 4.0) * backdrop
        } else {
            backdrop.sqrt()
        };
        backdrop + (2.0 * source - 1.0) * (lifted - backdrop)
    }
}

/// Blends a straight-alpha colour (0–255 channels) onto a canvas pixel with
/// `mode`, `coverage` (0 to 1) of the way. The canvas is opaque, or the side of a
/// transition: transparent where nothing is drawn, with premultiplied alpha.
pub(crate) fn blend_onto(destination: &mut [u8], source: [f32; 3], coverage: f32, mode: BlendMode) {
    if coverage <= 0.0 {
        return;
    }
    for (channel, source_value) in source.into_iter().enumerate() {
        let backdrop = f32::from(destination[channel]);
        let blended = match mode {
            BlendMode::Normal => source_value,
            _ => {
                FULL_CHANNEL
                    * blend_channel(
                        mode,
                        backdrop / FULL_CHANNEL,
                        (source_value / FULL_CHANNEL).clamp(0.0, 1.0),
                    )
            }
        };
        let mixed = blended * coverage + backdrop * (1.0 - coverage);
        destination[channel] = mixed.round().clamp(0.0, FULL_CHANNEL) as u8;
    }
    let alpha = FULL_CHANNEL * coverage + f32::from(destination[3]) * (1.0 - coverage);
    destination[3] = alpha.round().clamp(0.0, FULL_CHANNEL) as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mode_gives_its_textbook_values() {
        let cases = [
            (BlendMode::Normal, 0.2, 0.6, 0.6),
            (BlendMode::Multiply, 0.5, 0.5, 0.25),
            (BlendMode::Screen, 0.5, 0.5, 0.75),
            (BlendMode::Overlay, 0.25, 0.8, 0.4),
            (BlendMode::Overlay, 0.75, 0.2, 0.6),
            (BlendMode::Add, 0.7, 0.6, 1.0),
            (BlendMode::Darken, 0.3, 0.6, 0.3),
            (BlendMode::Lighten, 0.3, 0.6, 0.6),
            (BlendMode::SoftLight, 0.5, 0.5, 0.5),
            (BlendMode::SoftLight, 0.5, 1.0, 0.5f32.sqrt()),
            (BlendMode::SoftLight, 0.5, 0.0, 0.25),
            (BlendMode::Difference, 0.3, 0.8, 0.5),
        ];
        for (mode, backdrop, source, expected) in cases {
            let blended = blend_channel(mode, backdrop, source);
            assert!(
                (blended - expected).abs() < 1e-6,
                "{mode}: {backdrop} with {source} gave {blended}, not {expected}"
            );
        }
    }

    #[test]
    fn neutral_colours_leave_the_backdrop_unchanged() {
        for backdrop in [0.0, 0.3, 0.8, 1.0] {
            assert_eq!(blend_channel(BlendMode::Multiply, backdrop, 1.0), backdrop);
            assert_eq!(blend_channel(BlendMode::Screen, backdrop, 0.0), backdrop);
            assert_eq!(blend_channel(BlendMode::Add, backdrop, 0.0), backdrop);
            assert_eq!(
                blend_channel(BlendMode::Difference, backdrop, 0.0),
                backdrop
            );
            assert!((blend_channel(BlendMode::Overlay, backdrop, 0.5) - backdrop).abs() < 1e-6);
            assert!((blend_channel(BlendMode::SoftLight, backdrop, 0.5) - backdrop).abs() < 1e-6);
        }
    }

    #[test]
    fn coverage_mixes_the_blended_colour_with_the_backdrop() {
        let mut pixel = [200, 100, 50, 255];
        blend_onto(&mut pixel, [0.0, 0.0, 0.0], 0.5, BlendMode::Multiply);
        assert_eq!(pixel, [100, 50, 25, 255]);
        let mut untouched = [200, 100, 50, 255];
        blend_onto(&mut untouched, [255.0; 3], 0.0, BlendMode::Difference);
        assert_eq!(untouched, [200, 100, 50, 255]);
    }
}
