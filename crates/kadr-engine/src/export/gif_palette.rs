//! The 255 colours of an animated GIF, and its pictures turned into indices
//! (decision record 0101).
//!
//! - **One palette for the whole GIF**, learnt by NeuQuant (Dekker's neural
//!   network quantiser, made for GIF palettes) from frames spread over the
//!   export. A palette per frame would shift colours from one frame to the
//!   next, which flickers.
//! - **Ordered (Bayer 8 × 8) dithering**, as FFmpeg's `paletteuse` does with
//!   `dither=bayer`: it hides the steps between palette colours, and a part
//!   of the picture that does not move keeps exactly the same dots from one
//!   frame to the next, so the GIF writer can leave it out of the next frame.
//!   Error diffusion (Floyd–Steinberg) looks finer on a single picture but
//!   makes still parts crawl and every frame differ.
//! - Index 255 is kept for "unchanged since the previous frame" (the GIF's
//!   transparent colour, see `animated_gif`).

use color_quant::NeuQuant;
use image::RgbaImage;

/// Colours the palette learns; index 255 is the transparent colour.
pub(super) const GIF_PALETTE_COLOR_COUNT: usize = 255;
/// The palette index of pixels left unchanged.
pub(super) const TRANSPARENT_INDEX: u8 = 255;
/// NeuQuant's sampling factor: 1 is the slowest and finest, 30 the fastest;
/// 10 is its authors' compromise.
const NEUQUANT_SAMPLING_FACTOR: i32 = 10;
/// The most pixels the palette learns from: past that, sample frames are
/// thinned out evenly.
pub(super) const MAXIMUM_PALETTE_SAMPLE_PIXELS: usize = 1 << 20;

/// The 8 × 8 Bayer matrix: thresholds 0 to 63 spread so that every 2 × 2,
/// 4 × 4 and 8 × 8 block covers its range evenly.
const BAYER_MATRIX: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];
/// How far dithering moves a colour, in levels, from its lowest to its
/// highest offset: FFmpeg's `bayer_scale` 2.
const DITHER_SPREAD_IN_LEVELS: f32 = 32.0;
/// Bits of each channel the nearest-colour cache tells apart.
const CACHE_BITS_PER_CHANNEL: u32 = 6;
/// Marks a cache entry not computed yet.
const EMPTY_CACHE_ENTRY: u16 = u16::MAX;

/// A GIF's palette and what turns pictures into its indices.
pub(super) struct GifPalette {
    colors: Vec<[u8; 3]>,
    /// The nearest palette colour of each colour, by its top six bits per
    /// channel, filled as colours are met.
    nearest_index_cache: Vec<u16>,
    /// The offset dithering adds at each place of the 8 × 8 pattern.
    dither_offsets: [[i16; 8]; 8],
}

impl GifPalette {
    /// Learns 255 colours from `rgba_samples` (RGBA bytes, alpha ignored).
    pub(super) fn learn_from(rgba_samples: &[u8]) -> Self {
        let opaque: Vec<u8> = rgba_samples
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|[red, green, blue, _]| [*red, *green, *blue, u8::MAX])
            .collect();
        let quantizer = NeuQuant::new(NEUQUANT_SAMPLING_FACTOR, GIF_PALETTE_COLOR_COUNT, &opaque);
        let colors = quantizer
            .color_map_rgb()
            .as_chunks::<3>()
            .0
            .iter()
            .copied()
            .collect();
        Self::with_colors(colors)
    }

    /// A palette of exactly these colours (at most 255).
    fn with_colors(colors: Vec<[u8; 3]>) -> Self {
        let mut dither_offsets = [[0_i16; 8]; 8];
        for (row, thresholds) in BAYER_MATRIX.iter().enumerate() {
            for (column, threshold) in thresholds.iter().enumerate() {
                let fraction = (f32::from(*threshold) + 0.5) / 64.0 - 0.5;
                dither_offsets[row][column] = (fraction * DITHER_SPREAD_IN_LEVELS).round() as i16;
            }
        }
        Self {
            colors,
            nearest_index_cache: vec![EMPTY_CACHE_ENTRY; 1 << (3 * CACHE_BITS_PER_CHANNEL)],
            dither_offsets,
        }
    }

    /// The GIF's global colour table: 256 RGB triplets, the transparent one
    /// (index 255) black.
    pub(super) fn color_table(&self) -> Vec<u8> {
        let mut table: Vec<u8> = self.colors.iter().flatten().copied().collect();
        table.resize(3 * 256, 0);
        table
    }

    /// The palette index of every pixel of `picture`, dithered, row by row.
    pub(super) fn indices_of(&mut self, picture: &RgbaImage) -> Vec<u8> {
        let width = picture.width() as usize;
        let mut indices = Vec::with_capacity(width * picture.height() as usize);
        for (row, pixels) in picture.as_raw().chunks_exact(width * 4).enumerate() {
            let offsets = self.dither_offsets[row % 8];
            for (column, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                let offset = offsets[column % 8];
                let dithered = [
                    shifted_level(pixel[0], offset),
                    shifted_level(pixel[1], offset),
                    shifted_level(pixel[2], offset),
                ];
                indices.push(self.nearest_index(dithered));
            }
        }
        indices
    }

    /// The index of the palette colour nearest to `color`.
    fn nearest_index(&mut self, color: [u8; 3]) -> u8 {
        let drop = 8 - CACHE_BITS_PER_CHANNEL;
        let key = (usize::from(color[0] >> drop) << (2 * CACHE_BITS_PER_CHANNEL))
            | (usize::from(color[1] >> drop) << CACHE_BITS_PER_CHANNEL)
            | usize::from(color[2] >> drop);
        let cached = self.nearest_index_cache[key];
        if cached != EMPTY_CACHE_ENTRY {
            return cached as u8;
        }
        // The middle of the cell the key stands for.
        let half_cell = 1_u8 << (drop - 1);
        let center = color.map(|level| (level >> drop << drop) | half_cell);
        let nearest = self.search_nearest_index(center);
        self.nearest_index_cache[key] = u16::from(nearest);
        nearest
    }

    fn search_nearest_index(&self, color: [u8; 3]) -> u8 {
        let distance = |candidate: &[u8; 3]| -> u32 {
            candidate
                .iter()
                .zip(color)
                .map(|(channel, wanted)| {
                    let difference = i32::from(*channel) - i32::from(wanted);
                    (difference * difference) as u32
                })
                .sum()
        };
        self.colors
            .iter()
            .enumerate()
            .min_by_key(|(_, candidate)| distance(candidate))
            .map_or(0, |(index, _)| index as u8)
    }
}

/// `level` moved by `offset`, kept within 0–255.
fn shifted_level(level: u8, offset: i16) -> u8 {
    (i16::from(level) + offset).clamp(0, 255) as u8
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    #[test]
    fn a_picture_of_palette_colours_keeps_them() {
        let colors = vec![[0, 0, 0], [255, 255, 255], [200, 30, 40], [20, 90, 220]];
        let mut palette = GifPalette::with_colors(colors.clone());
        let mut picture = RgbaImage::new(16, 16);
        for (x, _, pixel) in picture.enumerate_pixels_mut() {
            let [red, green, blue] = colors[x as usize % 4];
            *pixel = Rgba([red, green, blue, 255]);
        }

        let indices = palette.indices_of(&picture);

        // Dithering moves colours by at most 16 levels: far from the others.
        for (position, index) in indices.iter().enumerate() {
            assert_eq!(usize::from(*index), position % 16 % 4, "pixel {position}");
        }
    }

    #[test]
    fn a_gradient_between_two_colours_is_dithered_with_both() {
        let mut palette = GifPalette::with_colors(vec![[100, 100, 100], [132, 132, 132]]);
        let picture = RgbaImage::from_pixel(8, 8, Rgba([116, 116, 116, 255]));

        let indices = palette.indices_of(&picture);

        // Halfway between the two: about half the dots of each.
        let bright = indices.iter().filter(|index| **index == 1).count();
        assert!((28..=36).contains(&bright), "{bright} bright dots of 64");
    }

    #[test]
    fn the_same_picture_gives_the_same_indices() {
        let mut picture = RgbaImage::new(40, 30);
        for (x, y, pixel) in picture.enumerate_pixels_mut() {
            *pixel = Rgba([(x * 6) as u8, (y * 8) as u8, ((x + y) * 3) as u8, 255]);
        }
        let mut palette = GifPalette::learn_from(picture.as_raw());
        assert_eq!(palette.colors.len(), GIF_PALETTE_COLOR_COUNT);
        let first = palette.indices_of(&picture);
        let second = palette.indices_of(&picture);
        assert_eq!(first, second);
        assert!(first.iter().all(|index| *index != TRANSPARENT_INDEX));
        assert_eq!(palette.color_table().len(), 768);
    }
}
