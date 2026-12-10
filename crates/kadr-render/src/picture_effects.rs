//! The chroma key, the sharpening and the vignette of a layer (decision
//! records 0107 and 0108).
//!
//! The same formulas run on the CPU (here) and on the GPU (`layers.wgsl`), on
//! gamma-encoded colours from 0 to 1. For each canvas pixel a layer covers:
//!
//! 1. the picture is sampled, and **sharpened**: the difference between the
//!    brightness there and the mean brightness one source pixel away (left,
//!    right, above, below) is added to every channel, so colours do not
//!    fringe and the chroma, which the key reads, stays the same;
//! 2. the **chroma key** makes the pixel transparent by how close its BT.709
//!    chroma is to the key's, and removes the key's colour from the chroma of
//!    pixels near it (spill);
//! 3. the colour adjustments and the LUT apply (`color_adjustment.rs`,
//!    `color_lookup_table.rs`);
//! 4. the **vignette** darkens towards the corners of the layer's window.

use kadr_core::effect::{ChromaKey, Sharpen, Vignette};

use crate::color_adjustment::{brightness_of, chroma_of, with_chroma_changed};

/// How strongly an amount of 1 sharpens: the brightness difference with the
/// neighbours is added this many times.
const SHARPEN_STRENGTH: f32 = 2.0;
/// How wide the band of colours past the key that loses its spill is, at a
/// spill suppression of 1, in chroma distance.
const MAXIMUM_SPILL_RANGE: f32 = 0.5;
/// A key colour closer to grey than this has no hue to remove from its spill.
const SMALLEST_KEY_CHROMA: f32 = 1e-3;
/// Where a vignette's darkening ends: the window's corners, whose distance
/// from the centre is √2 when the edges' middles are at 1.
const VIGNETTE_OUTER_RADIUS: f32 = std::f32::consts::SQRT_2;

/// The chroma key, sharpening and vignette a layer applies (each at most once).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PictureEffects {
    /// Makes one colour transparent.
    pub chroma_key: Option<ChromaKey>,
    /// Makes details crisper.
    pub sharpen: Option<Sharpen>,
    /// Darkens the window's corners.
    pub vignette: Option<Vignette>,
}

impl PictureEffects {
    /// No chroma key, no sharpening, no vignette.
    pub const NONE: Self = Self {
        chroma_key: None,
        sharpen: None,
        vignette: None,
    };

    /// Whether any of them changes the picture.
    pub fn changes_picture(&self) -> bool {
        self.chroma_key.is_some()
            || self.sharpen_amount() > 0.0
            || self.vignette.is_some_and(|vignette| vignette.amount > 0.0)
    }

    /// The sharpening's amount, 0 without one.
    pub(crate) fn sharpen_amount(&self) -> f32 {
        self.sharpen.map_or(0.0, |sharpen| sharpen.amount.max(0.0))
    }

    /// The numbers the GPU shader reads, as four rows:
    /// key Cb, key Cr, similarity, softness;
    /// spill range, key direction Cb, key direction Cr, 1 with a key (0 without);
    /// sharpening strength, unused (the texel steps are added by the renderer);
    /// vignette amount, inner radius, outer radius, unused.
    pub(crate) fn shader_rows(&self) -> [[f32; 4]; 4] {
        let key_rows = self.chroma_key.map_or([[0.0; 4]; 2], |chroma_key| {
            let key = KeyChroma::of(&chroma_key);
            [
                [key.cb, key.cr, chroma_key.similarity, chroma_key.softness],
                [key.spill_range, key.direction[0], key.direction[1], 1.0],
            ]
        });
        let vignette_row = self.vignette.map_or([0.0; 4], |vignette| {
            [
                vignette.amount,
                vignette_inner_radius(&vignette),
                VIGNETTE_OUTER_RADIUS,
                0.0,
            ]
        });
        [
            key_rows[0],
            key_rows[1],
            [SHARPEN_STRENGTH * self.sharpen_amount(), 0.0, 0.0, 0.0],
            vignette_row,
        ]
    }
}

/// The key's chroma and what the shader and the CPU derive from it.
#[derive(Debug, Clone, Copy)]
struct KeyChroma {
    cb: f32,
    cr: f32,
    /// The key's chroma as a unit vector, (0, 0) for a grey key.
    direction: [f32; 2],
    spill_range: f32,
}

impl KeyChroma {
    fn of(chroma_key: &ChromaKey) -> Self {
        let color = chroma_key.key_color;
        let [cb, cr] = chroma_of(
            [color.red, color.green, color.blue].map(|channel| f32::from(channel) / 255.0),
        );
        let length = cb.hypot(cr);
        let direction = if length < SMALLEST_KEY_CHROMA {
            [0.0, 0.0]
        } else {
            [cb / length, cr / length]
        };
        Self {
            cb,
            cr,
            direction,
            spill_range: MAXIMUM_SPILL_RANGE * chroma_key.spill_suppression,
        }
    }
}

/// The colour and the opacity (0 transparent, 1 kept) a chroma key leaves of
/// a colour (channels from 0 to 1).
pub fn apply_chroma_key(rgb: [f32; 3], chroma_key: &ChromaKey) -> ([f32; 3], f32) {
    let key = KeyChroma::of(chroma_key);
    let [cb, cr] = chroma_of(rgb);
    let distance = (cb - key.cb).hypot(cr - key.cr);
    let past_the_key = distance - chroma_key.similarity;
    let opacity = if chroma_key.softness > 0.0 {
        (past_the_key / chroma_key.softness).clamp(0.0, 1.0)
    } else if past_the_key > 0.0 {
        1.0
    } else {
        0.0
    };
    if key.spill_range <= 0.0 {
        return (rgb, opacity);
    }
    // 1 at the key's edge, 0 a spill range past it.
    let spill = 1.0 - (past_the_key / key.spill_range).clamp(0.0, 1.0);
    let along_key = (cb * key.direction[0] + cr * key.direction[1]).max(0.0);
    let removed = spill * along_key;
    let despilled = with_chroma_changed(
        rgb,
        -removed * key.direction[0],
        -removed * key.direction[1],
    );
    (despilled.map(|channel| channel.clamp(0.0, 1.0)), opacity)
}

/// The colour sharpened by `strength` times the difference between its
/// brightness and the mean of its four neighbours'.
pub(crate) fn sharpened(center: [f32; 3], neighbours: [[f32; 3]; 4], strength: f32) -> [f32; 3] {
    let neighbours_brightness = neighbours
        .iter()
        .map(|rgb| brightness_of(*rgb))
        .sum::<f32>()
        / 4.0;
    let detail = brightness_of(center) - neighbours_brightness;
    center.map(|channel| (channel + strength * detail).clamp(0.0, 1.0))
}

/// Where a vignette's darkening starts, in the same units as
/// [`VIGNETTE_OUTER_RADIUS`]: 1 (the edges' middles) at softness 0, the
/// centre at softness 1.
fn vignette_inner_radius(vignette: &Vignette) -> f32 {
    (1.0 - vignette.softness).clamp(0.0, 1.0)
}

/// How much a vignette keeps of the light at a window point (`horizontal`,
/// `vertical`), each from −1 (left or top edge) to 1 (right or bottom edge).
pub(crate) fn vignette_factor(vignette: &Vignette, horizontal: f32, vertical: f32) -> f32 {
    let distance = horizontal.hypot(vertical);
    let darkening = smoothstep(
        vignette_inner_radius(vignette),
        VIGNETTE_OUTER_RADIUS,
        distance,
    );
    1.0 - vignette.amount * darkening
}

/// The classic Hermite step: 0 below `edge_start`, 1 above `edge_end`, smooth
/// between (WGSL's `smoothstep`).
fn smoothstep(edge_start: f32, edge_end: f32, value: f32) -> f32 {
    let fraction = ((value - edge_start) / (edge_end - edge_start)).clamp(0.0, 1.0);
    fraction * fraction * (3.0 - 2.0 * fraction)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::color::Color;

    fn green_key() -> ChromaKey {
        ChromaKey::for_color(Color::from_rgb(0, 177, 64))
    }

    #[test]
    fn the_key_colour_becomes_transparent_and_others_stay() {
        let key = green_key();
        let (_, opacity) = apply_chroma_key([0.0, 177.0 / 255.0, 64.0 / 255.0], &key);
        assert_eq!(opacity, 0.0);
        // A darker shade of the same screen (a shadow) is keyed too.
        let (_, opacity) = apply_chroma_key([0.0, 0.45, 0.16], &key);
        assert!(opacity < 0.5, "{opacity}");
        for kept in [
            [0.9, 0.7, 0.6],
            [0.2, 0.2, 0.2],
            [1.0, 1.0, 1.0],
            [0.8, 0.1, 0.1],
        ] {
            let (_, opacity) = apply_chroma_key(kept, &key);
            assert_eq!(opacity, 1.0, "{kept:?}");
        }
    }

    #[test]
    fn softness_makes_a_gradual_edge_and_zero_a_hard_one() {
        let hard = ChromaKey {
            softness: 0.0,
            ..green_key()
        };
        let soft = ChromaKey {
            softness: 0.5,
            ..green_key()
        };
        // Half way between the screen and a skin tone.
        let between = [0.45, 0.6, 0.38];
        let (_, hard_opacity) = apply_chroma_key(between, &hard);
        let (_, soft_opacity) = apply_chroma_key(between, &soft);
        assert!(hard_opacity == 0.0 || hard_opacity == 1.0);
        assert!(soft_opacity > 0.0 && soft_opacity < 1.0, "{soft_opacity}");
    }

    #[test]
    fn spill_suppression_removes_green_from_the_edges_but_keeps_brightness() {
        let without_spill_removal = ChromaKey {
            spill_suppression: 0.0,
            ..green_key()
        };
        // Hair lit by the screen: a little green.
        let greenish_hair = [0.5, 0.58, 0.48];
        let (kept, _) = apply_chroma_key(greenish_hair, &without_spill_removal);
        assert_eq!(kept, greenish_hair);
        let (cleaned, opacity) = apply_chroma_key(greenish_hair, &green_key());
        assert_eq!(opacity, 1.0);
        assert!(cleaned[1] < greenish_hair[1], "{cleaned:?}");
        assert!((brightness_of(cleaned) - brightness_of(greenish_hair)).abs() < 1e-4);
        // A colour far from the key keeps its colour.
        let (red, _) = apply_chroma_key([0.8, 0.1, 0.1], &green_key());
        assert!((red[0] - 0.8).abs() < 1e-6 && (red[1] - 0.1).abs() < 1e-6);
    }

    #[test]
    fn sharpening_strengthens_differences_without_changing_flat_areas() {
        let grey = [0.5; 3];
        assert_eq!(sharpened(grey, [grey; 4], 2.0), grey);
        let brighter_than_around = sharpened([0.6; 3], [[0.5; 3]; 4], 2.0);
        assert!((brighter_than_around[0] - 0.8).abs() < 1e-5);
    }

    #[test]
    fn the_vignette_darkens_the_corners_and_spares_the_centre() {
        let vignette = Vignette {
            amount: 0.5,
            softness: 0.5,
        };
        assert_eq!(vignette_factor(&vignette, 0.0, 0.0), 1.0);
        assert!((vignette_factor(&vignette, 1.0, 1.0) - 0.5).abs() < 1e-6);
        let edge = vignette_factor(&vignette, 1.0, 0.0);
        assert!(edge > 0.5 && edge < 1.0, "{edge}");
        let hard = Vignette {
            amount: 1.0,
            softness: 0.0,
        };
        assert_eq!(vignette_factor(&hard, 0.9, 0.0), 1.0);
        assert_eq!(vignette_factor(&hard, 1.0, 1.0), 0.0);
    }
}
