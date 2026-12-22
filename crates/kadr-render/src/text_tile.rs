//! A small picture of a title at one moment of its animations, on a transparent
//! ground: what an interface shows for a template, a look, an animation or a
//! font it offers (decision record 0155).
//!
//! The letters are drawn by the export's own code ([`TextRasterizer`]); only
//! the moves of the whole picture (a fade, a slide, a zoom…), which a renderer
//! applies to a layer, are applied here, on the processor: a tile is small.

use image::{Rgba, RgbaImage};
use kadr_core::clip::TextStyle;
use kadr_core::media_asset::PictureSize;
use kadr_core::text_animation::TextAnimationMoment;

use crate::text::TextRasterizer;
use crate::text_motion::text_animation_frame;
use crate::transitions::LayerMotion;

/// Draws `text` in `style` at `moment` in the middle of a transparent picture of
/// `tile_size`. What leaves the tile is cut.
pub fn draw_text_tile(
    rasterizer: &mut TextRasterizer,
    text: &str,
    style: &TextStyle,
    moment: TextAnimationMoment,
    tile_size: PictureSize,
) -> RgbaImage {
    let (motion, pose) = text_animation_frame(moment, style.font_size_in_pixels);
    let picture = rasterizer.rasterize_posed(text, style, pose);
    let mut tile = RgbaImage::new(tile_size.width_in_pixels, tile_size.height_in_pixels);
    if motion.opacity_multiplier > 0.0 && motion.scale_multiplier > 0.0 {
        place(&picture, motion, &mut tile);
    }
    tile
}

/// Draws `picture` on the empty `tile`, its middle on the tile's, moved by
/// `motion`.
fn place(picture: &RgbaImage, motion: LayerMotion, tile: &mut RgbaImage) {
    let opacity = motion.opacity_multiplier.min(1.0);
    let (sine, cosine) = motion.rotation_in_degrees.to_radians().sin_cos();
    let middle_of = |length: u32| length as f32 / 2.0;
    let mut middle = (
        middle_of(tile.width()) + motion.offset_x_in_pixels,
        middle_of(tile.height()) + motion.offset_y_in_pixels,
    );
    let is_only_moved = motion.scale_multiplier == 1.0 && motion.rotation_in_degrees == 0.0;
    if is_only_moved && motion.offset_x_in_pixels == 0.0 && motion.offset_y_in_pixels == 0.0 {
        // A still text on whole pixels stays sharp.
        middle.0 -= (middle.0 - middle_of(picture.width())).fract();
        middle.1 -= (middle.1 - middle_of(picture.height())).fract();
    }
    for (column, row, pixel) in tile.enumerate_pixels_mut() {
        let (x, y) = (column as f32 + 0.5 - middle.0, row as f32 + 0.5 - middle.1);
        let source_x =
            (x * cosine + y * sine) / motion.scale_multiplier + middle_of(picture.width());
        let source_y =
            (y * cosine - x * sine) / motion.scale_multiplier + middle_of(picture.height());
        *pixel = pixel_between(picture, source_x - 0.5, source_y - 0.5, opacity);
    }
}

/// The picture's colour between four pixels, each counting as much as it is
/// opaque; nothing around the picture.
fn pixel_between(picture: &RgbaImage, x: f32, y: f32, opacity: f32) -> Rgba<u8> {
    let (width, height) = (picture.width() as i32, picture.height() as i32);
    let (left, top) = (x.floor(), y.floor());
    let (weight_x, weight_y) = (x - left, y - top);
    let (left, top) = (left as i32, top as i32);
    if left < -1 || top < -1 || left >= width || top >= height {
        return Rgba([0; 4]);
    }
    let mut sum = [0.0_f32; 4];
    for (column, row, weight) in [
        (left, top, (1.0 - weight_x) * (1.0 - weight_y)),
        (left + 1, top, weight_x * (1.0 - weight_y)),
        (left, top + 1, (1.0 - weight_x) * weight_y),
        (left + 1, top + 1, weight_x * weight_y),
    ] {
        if weight <= 0.0 || column < 0 || row < 0 || column >= width || row >= height {
            continue;
        }
        let Rgba([red, green, blue, alpha]) = *picture.get_pixel(column as u32, row as u32);
        let share = weight * f32::from(alpha);
        for (total, channel) in sum.iter_mut().zip([red, green, blue]) {
            *total += share * f32::from(channel);
        }
        sum[3] += share;
    }
    if sum[3] <= 0.0 {
        return Rgba([0; 4]);
    }
    let channel = |total: f32| (total / sum[3]).round() as u8;
    Rgba([
        channel(sum[0]),
        channel(sum[1]),
        channel(sum[2]),
        (sum[3] * opacity).round() as u8,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::text_animation::TextAnimationStyle;
    use kadr_core::transition::EdgePhase;

    const TILE: PictureSize = PictureSize {
        width_in_pixels: 240,
        height_in_pixels: 120,
    };

    fn drawn(style: &TextStyle, moment: TextAnimationMoment) -> RgbaImage {
        draw_text_tile(&mut TextRasterizer::new(), "Kadr", style, moment, TILE)
    }

    fn entering(style: TextAnimationStyle, progress: f32) -> TextAnimationMoment {
        TextAnimationMoment::Edge {
            style,
            phase: EdgePhase::Entering { progress },
        }
    }

    fn ink_of(picture: &RgbaImage) -> u64 {
        picture.pixels().map(|pixel| u64::from(pixel[3])).sum()
    }

    #[test]
    fn a_still_tile_is_the_titles_own_picture() {
        let style = TextStyle {
            font_size_in_pixels: 48.0,
            ..TextStyle::default()
        };
        let tile = drawn(&style, TextAnimationMoment::Still);
        assert_eq!(tile.dimensions(), (240, 120));
        let picture = TextRasterizer::new().rasterize("Kadr", &style);
        assert_eq!(ink_of(&tile), ink_of(&picture));
    }

    #[test]
    fn whole_picture_moves_show_on_a_tile() {
        let style = TextStyle {
            font_size_in_pixels: 48.0,
            ..TextStyle::default()
        };
        let still = ink_of(&drawn(&style, TextAnimationMoment::Still));
        let half_faded = ink_of(&drawn(&style, entering(TextAnimationStyle::Fade, 0.5)));
        assert!(half_faded.abs_diff(still / 2) < still / 50);
        let small = ink_of(&drawn(&style, entering(TextAnimationStyle::Pop, 0.3)));
        assert!(small > 0 && small != still);
        assert_eq!(
            ink_of(&drawn(&style, entering(TextAnimationStyle::Pop, 0.0))),
            0
        );
    }
}
