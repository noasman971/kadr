//! The two sides of a transition on the CPU: each a picture of the canvas's
//! size with premultiplied alpha, and its reduced copies.

use std::borrow::Cow;

use image::RgbaImage;
use rayon::prelude::*;

use super::small_vectors::{Vec2, Vec4, vec2};

/// Bytes in one RGBA pixel.
const BYTES_PER_PIXEL: usize = 4;
/// Largest 8-bit channel value.
const FULL_CHANNEL: f32 = 255.0;

/// A side and its reduced copies, each half the size of the one before (like the
/// levels of the GPU's textures).
pub(crate) struct SidePicture<'side> {
    levels: Vec<Cow<'side, RgbaImage>>,
}

impl<'side> SidePicture<'side> {
    /// `side` with `level_count` levels in all (1: no reduced copy).
    pub(crate) fn new(side: &'side RgbaImage, level_count: u32) -> Self {
        let mut levels = vec![Cow::Borrowed(side)];
        while (levels.len() as u32) < level_count {
            let Some(reduced) = levels.last().map(|level| halved(level)) else {
                break;
            };
            levels.push(Cow::Owned(reduced));
        }
        Self { levels }
    }

    /// The pixel at `column`, `row`.
    pub(crate) fn pixel(&self, column: u32, row: u32) -> Vec4 {
        let level = &self.levels[0];
        let start = (row as usize * level.width() as usize + column as usize) * BYTES_PER_PIXEL;
        let bytes = &level.as_raw()[start..start + BYTES_PER_PIXEL];
        Vec4([bytes[0], bytes[1], bytes[2], bytes[3]].map(|byte| f32::from(byte) / FULL_CHANNEL))
    }

    /// The colour at `place` (0 to 1 across the canvas), read in the copy of
    /// `level` (0: the side itself, 1: half its size…), between two of them
    /// when it is not whole: `textureSampleLevel` with a trilinear sampler.
    /// Places outside read the nearest edge.
    pub(crate) fn sample(&self, place: Vec2, level: f32) -> Vec4 {
        let last_level = self.levels.len() - 1;
        let level = level.clamp(0.0, last_level as f32);
        let lower = level.floor();
        let fraction = level - lower;
        let lower = lower as usize;
        let sampled = sample_bilinear(&self.levels[lower], place);
        if fraction <= 0.0 || lower >= last_level {
            return sampled;
        }
        sampled * (1.0 - fraction) + sample_bilinear(&self.levels[lower + 1], place) * fraction
    }
}

/// `place` (0 to 1) read with bilinear interpolation, edges repeated.
fn sample_bilinear(picture: &RgbaImage, place: Vec2) -> Vec4 {
    let (width, height) = picture.dimensions();
    let position_x = place.x * width as f32 - 0.5;
    let position_y = place.y * height as f32 - 0.5;
    let (left, top) = (position_x.floor(), position_y.floor());
    let (weight_right, weight_bottom) = (position_x - left, position_y - top);
    let column = |value: f32| value.clamp(0.0, (width - 1) as f32) as usize;
    let row = |value: f32| value.clamp(0.0, (height - 1) as f32) as usize;
    let pixels = picture.as_raw();
    let row_length = width as usize * BYTES_PER_PIXEL;
    let pixel_at = |x: usize, y: usize| {
        let start = y * row_length + x * BYTES_PER_PIXEL;
        &pixels[start..start + BYTES_PER_PIXEL]
    };
    let (left_column, right_column) = (column(left), column(left + 1.0));
    let (top_row, bottom_row) = (row(top), row(top + 1.0));
    let corners = [
        (
            pixel_at(left_column, top_row),
            (1.0 - weight_right) * (1.0 - weight_bottom),
        ),
        (
            pixel_at(right_column, top_row),
            weight_right * (1.0 - weight_bottom),
        ),
        (
            pixel_at(left_column, bottom_row),
            (1.0 - weight_right) * weight_bottom,
        ),
        (
            pixel_at(right_column, bottom_row),
            weight_right * weight_bottom,
        ),
    ];
    let mut sampled = [0.0; 4];
    for (pixel, weight) in corners {
        for (channel, byte) in sampled.iter_mut().zip(pixel) {
            *channel += f32::from(*byte) * weight;
        }
    }
    Vec4(sampled.map(|channel| channel / FULL_CHANNEL))
}

/// `picture` at half its size (rounded down, at least one pixel): each pixel
/// reads the middle of its place in the larger one, as the GPU's pass does,
/// which is the mean of four pixels when the sizes are even.
fn halved(picture: &RgbaImage) -> RgbaImage {
    let (width, height) = picture.dimensions();
    let (half_width, half_height) = ((width / 2).max(1), (height / 2).max(1));
    let is_exact = half_width * 2 == width && half_height * 2 == height;
    let row_length = width as usize * BYTES_PER_PIXEL;
    let pixels = picture.as_raw();
    let mut reduced = RgbaImage::new(half_width, half_height);
    reduced
        .as_mut()
        .par_chunks_exact_mut(half_width as usize * BYTES_PER_PIXEL)
        .enumerate()
        .for_each(|(row, row_bytes)| {
            let (reduced_pixels, _) = row_bytes.as_chunks_mut::<BYTES_PER_PIXEL>();
            for (column, reduced_pixel) in reduced_pixels.iter_mut().enumerate() {
                if is_exact {
                    let start = 2 * row * row_length + 2 * column * BYTES_PER_PIXEL;
                    let below = start + row_length;
                    for (channel, value) in reduced_pixel.iter_mut().enumerate() {
                        let sum = u16::from(pixels[start + channel])
                            + u16::from(pixels[start + BYTES_PER_PIXEL + channel])
                            + u16::from(pixels[below + channel])
                            + u16::from(pixels[below + BYTES_PER_PIXEL + channel]);
                        *value = ((sum + 2) / 4) as u8;
                    }
                } else {
                    let place = vec2(
                        (column as f32 + 0.5) / half_width as f32,
                        (row as f32 + 0.5) / half_height as f32,
                    );
                    *reduced_pixel = sample_bilinear(picture, place)
                        .0
                        .map(|channel| (channel * FULL_CHANNEL).round() as u8);
                }
            }
        });
    reduced
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn a_sample_at_a_pixel_centre_is_that_pixel() {
        let picture = RgbaImage::from_fn(6, 4, |x, y| Rgba([x as u8 * 40, y as u8 * 60, 9, 255]));
        let side = SidePicture::new(&picture, 1);
        for (column, row) in [(0, 0), (3, 2), (5, 3)] {
            let place = vec2((column as f32 + 0.5) / 6.0, (row as f32 + 0.5) / 4.0);
            let difference = side.sample(place, 0.0) + side.pixel(column, row) * -1.0;
            assert!(difference.0.iter().all(|channel| channel.abs() < 1e-5));
        }
    }

    #[test]
    fn reduced_copies_are_means_of_the_larger_ones() {
        let picture = RgbaImage::from_fn(8, 8, |x, _| {
            let value = if x % 2 == 0 { 0 } else { 200 };
            Rgba([value, value, value, 255])
        });
        let side = SidePicture::new(&picture, 4);
        assert_eq!(side.levels.len(), 4);
        assert_eq!(side.levels[3].dimensions(), (1, 1));
        let middle = side.sample(vec2(0.5, 0.5), 1.0);
        assert!((middle.0[0] - 100.0 / 255.0).abs() < 0.01);
    }
}
