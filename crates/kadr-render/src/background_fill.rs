//! The picture that fills the canvas behind a clip smaller than it (decision
//! record 0106): a blurred, enlarged copy of the clip, or a plain colour.
//!
//! The fill is drawn as a layer of its own, just under its clip, covering the
//! whole canvas ([`LayerSizing::FillCanvas`]). It keeps the clip's crop and
//! source correction (stabilisation), so it shows what the clip shows,
//! enlarged; it follows the clip's transition motion but not the clip's own
//! position, scale, rotation or opacity.
//!
//! The blurred copy is made here, once per frame, on the CPU, and both
//! renderers draw the same small picture, so they agree by construction:
//!
//! 1. The blur radius is `blur_strength` × a tenth of the canvas's shorter side.
//! 2. The canvas is divided into cells of a third of that radius; each cell
//!    becomes one pixel of a small picture, the average of up to 8 × 8 points
//!    of the clip's picture inside it (in the clip's enlarged, cropped and
//!    steadied placement).
//! 3. Three box blurs of three small pixels in each direction approach a
//!    Gaussian blur of about the radius.
//! 4. The small picture is drawn enlarged over the canvas; the renderers'
//!    bilinear interpolation smooths it further.
//!
//! Colours are averaged with their transparency (premultiplied), so a
//! transparent image's fill is transparent where the image is.

use image::{Rgba, RgbaImage};
use kadr_core::compositing::{BackgroundFill, BlendMode};
use kadr_core::media_asset::PictureSize;
use kadr_media::{VideoFrame, YuvPicture};
use rayon::prelude::*;

use crate::cpu_compositor::VisiblePixels;
use crate::layers::{LayerGeometry, LayerPlacement, LayerSizing};
use crate::transitions::LayerMotion;

/// The blur radius at the strongest blur, as a fraction of the canvas's
/// shorter side.
const STRONGEST_BLUR_RADIUS_FRACTION: f32 = 0.1;
/// Below this radius, in canvas pixels, the copy is drawn enlarged but not
/// blurred.
const SMALLEST_BLUR_RADIUS_IN_PIXELS: f32 = 1.0;
/// How many pixels of the small picture one blur radius spans.
const SMALL_PIXELS_PER_BLUR_RADIUS: f32 = 3.0;
/// How many box blurs approach the Gaussian blur.
const BOX_BLUR_PASSES: usize = 3;
/// The most points read in each direction for one pixel of the small picture.
const MAXIMUM_SAMPLES_PER_SIDE: usize = 8;
/// The largest 8-bit channel value.
const FULL_CHANNEL: f32 = 255.0;

/// The picture a background fill draws.
#[derive(Debug, Clone, PartialEq)]
pub enum BackgroundFillPicture {
    /// The clip's own picture, enlarged (a blur strength of 0).
    ClipPicture,
    /// A picture made for the fill: the small blurred copy, or one pixel of
    /// the fill's colour.
    Made(VideoFrame),
}

/// A clip's background fill, ready to be drawn just under the clip.
#[derive(Debug, Clone, PartialEq)]
pub struct BackgroundFillLayer {
    /// What to draw.
    pub picture: BackgroundFillPicture,
    /// Where: covering the canvas, moved by the clip's transition.
    pub placement: LayerPlacement,
}

/// The fill `fill` draws behind a clip whose picture is `clip_picture` (as the
/// clip shows it: tracked blurs already applied), placed with
/// `clip_placement` (its crop and source correction are kept, its position,
/// scale, rotation, opacity and blend mode are not) on a canvas of
/// `canvas_size`, moved by `motion` (the clip's transition).
///
/// `None` when the clip's crop keeps nothing to copy.
pub fn background_fill_layer(
    fill: &BackgroundFill,
    clip_picture: &VideoFrame,
    clip_placement: &LayerPlacement,
    motion: LayerMotion,
    canvas_size: PictureSize,
) -> Option<BackgroundFillLayer> {
    let covering = |placement: LayerPlacement| LayerPlacement {
        offset_x_in_pixels: 0.0,
        offset_y_in_pixels: 0.0,
        sizing: LayerSizing::FillCanvas,
        scale_factor: 1.0,
        rotation_in_degrees: 0.0,
        opacity: 1.0,
        blend_mode: BlendMode::Normal,
        ..placement
    };
    let clip_cover = covering(*clip_placement);
    let made_picture_cover = covering(LayerPlacement::FITTED);
    match *fill {
        BackgroundFill::Color { color } => Some(BackgroundFillLayer {
            picture: BackgroundFillPicture::Made(VideoFrame::Rgba(RgbaImage::from_pixel(
                1,
                1,
                Rgba([color.red, color.green, color.blue, u8::MAX]),
            ))),
            placement: made_picture_cover.moved_by(motion),
        }),
        BackgroundFill::BlurredCopy { blur_strength } => {
            let cover_geometry = LayerGeometry::new(
                canvas_size,
                clip_picture.width(),
                clip_picture.height(),
                &clip_cover,
            )?;
            let shorter_side = canvas_size
                .width_in_pixels
                .min(canvas_size.height_in_pixels) as f32;
            let blur_radius =
                blur_strength.clamp(0.0, 1.0) * STRONGEST_BLUR_RADIUS_FRACTION * shorter_side;
            if blur_radius < SMALLEST_BLUR_RADIUS_IN_PIXELS {
                return Some(BackgroundFillLayer {
                    picture: BackgroundFillPicture::ClipPicture,
                    placement: clip_cover.moved_by(motion),
                });
            }
            let small_picture =
                blurred_small_copy(clip_picture, &cover_geometry, canvas_size, blur_radius)?;
            Some(BackgroundFillLayer {
                picture: BackgroundFillPicture::Made(VideoFrame::Rgba(small_picture)),
                placement: made_picture_cover.moved_by(motion),
            })
        }
    }
}

/// The small blurred picture covering a canvas of `canvas_size` (drawn with
/// [`LayerSizing::FillCanvas`]), made from `clip_picture` seen through
/// `cover_geometry`, blurred by about `blur_radius` canvas pixels.
fn blurred_small_copy(
    clip_picture: &VideoFrame,
    cover_geometry: &LayerGeometry,
    canvas_size: PictureSize,
    blur_radius: f32,
) -> Option<RgbaImage> {
    let cell_size = (blur_radius / SMALL_PIXELS_PER_BLUR_RADIUS).max(1.0);
    let (canvas_width, canvas_height) = (
        canvas_size.width_in_pixels as f32,
        canvas_size.height_in_pixels as f32,
    );
    let small_width = (canvas_width / cell_size).ceil().max(1.0) as u32;
    let small_height = (canvas_height / cell_size).ceil().max(1.0) as u32;
    let small_geometry = LayerGeometry::new(
        canvas_size,
        small_width,
        small_height,
        &LayerPlacement {
            sizing: LayerSizing::FillCanvas,
            ..LayerPlacement::FITTED
        },
    )?;
    let canvas_pixels_per_small_pixel = 1.0 / small_geometry.source_pixels_per_canvas_pixel;
    let samples_per_side = (canvas_pixels_per_small_pixel
        * cover_geometry.source_pixels_per_canvas_pixel)
        .ceil()
        .clamp(1.0, MAXIMUM_SAMPLES_PER_SIDE as f32) as usize;
    let sampler = PictureSampler::new(clip_picture, VisiblePixels::of(cover_geometry));
    // The canvas point at small picture point (x, y), with no rotation.
    let canvas_point_of = |small_x: f32, small_y: f32| {
        (
            small_geometry.canvas_center_x
                + (small_x - small_geometry.source_center_x) * canvas_pixels_per_small_pixel,
            small_geometry.canvas_center_y
                + (small_y - small_geometry.source_center_y) * canvas_pixels_per_small_pixel,
        )
    };
    let (width, height) = (small_width as usize, small_height as usize);
    let mut pixels = vec![[0.0_f32; 4]; width * height];
    pixels
        .par_chunks_exact_mut(width)
        .enumerate()
        .for_each(|(row, row_pixels)| {
            for (column, pixel) in row_pixels.iter_mut().enumerate() {
                let mut sum = [0.0_f32; 4];
                for sample_row in 0..samples_per_side {
                    for sample_column in 0..samples_per_side {
                        let small_x =
                            column as f32 + (sample_column as f32 + 0.5) / samples_per_side as f32;
                        let small_y =
                            row as f32 + (sample_row as f32 + 0.5) / samples_per_side as f32;
                        let (canvas_x, canvas_y) = canvas_point_of(small_x, small_y);
                        let (source_x, source_y) =
                            cover_geometry.source_point_at(canvas_x, canvas_y);
                        let sample = sampler.premultiplied_at(source_x, source_y);
                        for (total, value) in sum.iter_mut().zip(sample) {
                            *total += value;
                        }
                    }
                }
                let count = (samples_per_side * samples_per_side) as f32;
                *pixel = sum.map(|total| total / count);
            }
        });
    let box_radius = (blur_radius / cell_size).round().max(1.0) as usize;
    for _ in 0..BOX_BLUR_PASSES {
        box_blur_rows(&mut pixels, width, box_radius);
        pixels = transposed(&pixels, width, height);
        box_blur_rows(&mut pixels, height, box_radius);
        pixels = transposed(&pixels, height, width);
    }
    let bytes = pixels
        .iter()
        .flat_map(|premultiplied| straight_rgba_bytes(*premultiplied))
        .collect();
    RgbaImage::from_raw(small_width, small_height, bytes)
}

/// Reads a picture's colour at a point (the pixel holding it, kept inside the
/// visible pixels), premultiplied by its transparency, each channel 0–1.
struct PictureSampler<'picture> {
    picture: &'picture VideoFrame,
    visible: VisiblePixels,
}

impl<'picture> PictureSampler<'picture> {
    fn new(picture: &'picture VideoFrame, visible: VisiblePixels) -> Self {
        Self { picture, visible }
    }

    fn premultiplied_at(&self, source_x: f32, source_y: f32) -> [f32; 4] {
        let column = (source_x.floor() as i64)
            .clamp(self.visible.first_column, self.visible.last_column)
            as usize;
        let row =
            (source_y.floor() as i64).clamp(self.visible.first_row, self.visible.last_row) as usize;
        match self.picture {
            VideoFrame::Rgba(image) => {
                let Rgba([red, green, blue, alpha]) = *image.get_pixel(column as u32, row as u32);
                let opacity = f32::from(alpha) / FULL_CHANNEL;
                [
                    f32::from(red) / FULL_CHANNEL * opacity,
                    f32::from(green) / FULL_CHANNEL * opacity,
                    f32::from(blue) / FULL_CHANNEL * opacity,
                    opacity,
                ]
            }
            VideoFrame::Yuv420(picture) => {
                let [red, green, blue] = yuv_pixel_as_rgb(picture, column, row);
                [red, green, blue, 1.0]
            }
        }
    }
}

/// The colour of a YUV picture's pixel, each channel 0–1.
fn yuv_pixel_as_rgb(picture: &YuvPicture, column: usize, row: usize) -> [f32; 3] {
    let chroma_width = YuvPicture::chroma_width(picture.width()) as usize;
    let chroma_index = (row / 2) * chroma_width + column / 2;
    let brightness = picture.y_plane()[row * picture.width() as usize + column];
    picture.color_space().yuv_to_rgb().apply([
        f32::from(brightness) / FULL_CHANNEL,
        f32::from(picture.u_plane()[chroma_index]) / FULL_CHANNEL,
        f32::from(picture.v_plane()[chroma_index]) / FULL_CHANNEL,
    ])
}

/// Replaces every pixel of each row (of `width` pixels) with the average of
/// the pixels within `radius` of it, the row's edge pixels repeating past its
/// ends.
fn box_blur_rows(pixels: &mut [[f32; 4]], width: usize, radius: usize) {
    let window = (2 * radius + 1) as f32;
    pixels.par_chunks_exact_mut(width).for_each(|row| {
        let original = row.to_vec();
        let at = |index: isize| original[index.clamp(0, width as isize - 1) as usize];
        let mut sum = [0.0_f32; 4];
        for index in -(radius as isize)..=(radius as isize) {
            add_to(&mut sum, at(index), 1.0);
        }
        for (index, pixel) in row.iter_mut().enumerate() {
            *pixel = sum.map(|total| total / window);
            let index = index as isize;
            add_to(&mut sum, at(index + radius as isize + 1), 1.0);
            add_to(&mut sum, at(index - radius as isize), -1.0);
        }
    });
}

/// Adds `value` × `weight` to `sum`, channel by channel.
fn add_to(sum: &mut [f32; 4], value: [f32; 4], weight: f32) {
    for (total, channel) in sum.iter_mut().zip(value) {
        *total += channel * weight;
    }
}

/// The picture of `width` × `height` pixels with rows and columns swapped.
fn transposed(pixels: &[[f32; 4]], width: usize, height: usize) -> Vec<[f32; 4]> {
    let mut swapped = vec![[0.0_f32; 4]; pixels.len()];
    for row in 0..height {
        for column in 0..width {
            swapped[column * height + row] = pixels[row * width + column];
        }
    }
    swapped
}

/// A premultiplied colour (0–1) as straight-alpha RGBA bytes.
fn straight_rgba_bytes([red, green, blue, alpha]: [f32; 4]) -> [u8; 4] {
    let to_byte = |value: f32| (value.clamp(0.0, 1.0) * FULL_CHANNEL).round() as u8;
    if alpha <= 0.0 {
        return [0; 4];
    }
    [
        to_byte(red / alpha),
        to_byte(green / alpha),
        to_byte(blue / alpha),
        to_byte(alpha),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu_compositor::composite_layers_to_rgba;
    use crate::layers::{CanvasDescription, VisualLayer};
    use crate::picture_effects::PictureEffects;
    use kadr_core::clip::CropInsets;
    use kadr_core::color::Color;

    fn vertical_canvas() -> PictureSize {
        PictureSize {
            width_in_pixels: 90,
            height_in_pixels: 160,
        }
    }

    /// A landscape picture, red on its left half and blue on its right half.
    fn red_left_blue_right() -> VideoFrame {
        VideoFrame::Rgba(RgbaImage::from_fn(160, 90, |column, _| {
            if column < 80 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 255, 255])
            }
        }))
    }

    fn blurred(strength: f32) -> BackgroundFill {
        BackgroundFill::BlurredCopy {
            blur_strength: strength,
        }
    }

    fn made_picture(layer: &BackgroundFillLayer) -> &RgbaImage {
        match &layer.picture {
            BackgroundFillPicture::Made(VideoFrame::Rgba(image)) => image,
            other => panic!("expected a made RGBA picture, got {other:?}"),
        }
    }

    /// The canvas with the fill drawn on a black background.
    fn drawn(layer: &BackgroundFillLayer, clip_picture: &VideoFrame) -> RgbaImage {
        let picture = std::sync::Arc::new(match &layer.picture {
            BackgroundFillPicture::ClipPicture => clip_picture.clone(),
            BackgroundFillPicture::Made(picture) => picture.clone(),
        });
        composite_layers_to_rgba(
            &CanvasDescription {
                size: vertical_canvas(),
                background: Color::BLACK,
            },
            &[VisualLayer {
                picture: &picture,
                placement: layer.placement,
                color_adjustments: &[],
                color_lut: None,
                picture_effects: PictureEffects::NONE,
                covered_by: None,
            }],
        )
    }

    #[test]
    fn a_colour_fill_is_one_opaque_pixel_covering_the_canvas() {
        let fill = BackgroundFill::Color {
            color: Color {
                red: 10,
                green: 200,
                blue: 30,
                alpha: 40,
            },
        };
        let layer = background_fill_layer(
            &fill,
            &red_left_blue_right(),
            &LayerPlacement::FITTED,
            LayerMotion::NONE,
            vertical_canvas(),
        )
        .unwrap();
        assert_eq!(made_picture(&layer).as_raw(), &vec![10, 200, 30, 255]);
        assert_eq!(layer.placement.sizing, LayerSizing::FillCanvas);
        let canvas = drawn(&layer, &red_left_blue_right());
        assert!(canvas.pixels().all(|pixel| pixel.0 == [10, 200, 30, 255]));
    }

    #[test]
    fn a_zero_strength_copy_is_the_clip_enlarged_without_its_own_placement() {
        let crop = CropInsets {
            left_fraction: 0.1,
            ..CropInsets::default()
        };
        let clip_placement = LayerPlacement {
            offset_x_in_pixels: 30.0,
            scale_factor: 0.5,
            rotation_in_degrees: 20.0,
            opacity: 0.4,
            blend_mode: BlendMode::Screen,
            crop,
            ..LayerPlacement::FITTED
        };
        let layer = background_fill_layer(
            &blurred(0.0),
            &red_left_blue_right(),
            &clip_placement,
            LayerMotion::NONE,
            vertical_canvas(),
        )
        .unwrap();
        assert_eq!(layer.picture, BackgroundFillPicture::ClipPicture);
        assert_eq!(
            layer.placement,
            LayerPlacement {
                sizing: LayerSizing::FillCanvas,
                crop,
                ..LayerPlacement::FITTED
            }
        );
    }

    #[test]
    fn the_fill_follows_the_transition_motion() {
        let motion = LayerMotion {
            opacity_multiplier: 0.5,
            offset_x_in_pixels: 12.0,
            offset_y_in_pixels: -4.0,
            scale_multiplier: 1.5,
            rotation_in_degrees: 0.0,
        };
        let layer = background_fill_layer(
            &blurred(0.5),
            &red_left_blue_right(),
            &LayerPlacement::FITTED,
            motion,
            vertical_canvas(),
        )
        .unwrap();
        assert_eq!(layer.placement.opacity, 0.5);
        assert_eq!(layer.placement.offset_x_in_pixels, 12.0);
        assert_eq!(layer.placement.offset_y_in_pixels, -4.0);
        assert_eq!(layer.placement.scale_factor, 1.5);
    }

    #[test]
    fn a_blurred_copy_keeps_the_sides_and_mixes_the_middle() {
        let clip_picture = red_left_blue_right();
        let layer = background_fill_layer(
            &blurred(0.5),
            &clip_picture,
            &LayerPlacement::FITTED,
            LayerMotion::NONE,
            vertical_canvas(),
        )
        .unwrap();
        // Radius 4.5 canvas pixels: cells of 1.5 pixels.
        assert_eq!(made_picture(&layer).dimensions(), (60, 107));
        let canvas = drawn(&layer, &clip_picture);
        let [left_red, _, left_blue, left_alpha] = canvas.get_pixel(2, 80).0;
        let [right_red, _, right_blue, _] = canvas.get_pixel(87, 80).0;
        let [middle_red, _, middle_blue, _] = canvas.get_pixel(45, 80).0;
        assert_eq!(left_alpha, 255);
        assert!(
            left_red > 240 && left_blue < 15,
            "left {left_red} {left_blue}"
        );
        assert!(
            right_blue > 240 && right_red < 15,
            "right {right_red} {right_blue}"
        );
        assert!(
            (100..156).contains(&middle_red) && (100..156).contains(&middle_blue),
            "middle {middle_red} {middle_blue}"
        );
    }

    #[test]
    fn a_blurred_copy_has_no_sharp_steps() {
        let clip_picture = red_left_blue_right();
        let layer = background_fill_layer(
            &blurred(1.0),
            &clip_picture,
            &LayerPlacement::FITTED,
            LayerMotion::NONE,
            vertical_canvas(),
        )
        .unwrap();
        let canvas = drawn(&layer, &clip_picture);
        let largest_step = (1..90)
            .map(|column| {
                let red = |x: u32| i32::from(canvas.get_pixel(x, 80).0[0]);
                (red(column) - red(column - 1)).abs()
            })
            .max()
            .unwrap();
        assert!(largest_step < 20, "a step of {largest_step}");
    }

    #[test]
    fn a_uniform_yuv_picture_gives_a_uniform_copy_of_its_colour() {
        let gray = VideoFrame::Rgba(RgbaImage::from_pixel(64, 36, Rgba([90, 120, 150, 255])));
        let yuv = VideoFrame::Yuv420(
            gray.to_yuv420(kadr_media::YuvColorSpace::BT709_LIMITED)
                .into_owned(),
        );
        let layer = background_fill_layer(
            &blurred(0.7),
            &yuv,
            &LayerPlacement::FITTED,
            LayerMotion::NONE,
            vertical_canvas(),
        )
        .unwrap();
        let expected = yuv.to_rgba().get_pixel(0, 0).0;
        for pixel in made_picture(&layer).pixels() {
            for channel in 0..3 {
                assert!(
                    pixel.0[channel].abs_diff(expected[channel]) <= 1,
                    "{pixel:?} vs {expected:?}"
                );
            }
            assert_eq!(pixel.0[3], 255);
        }
    }

    #[test]
    fn a_transparent_image_gives_a_transparent_copy_where_it_is_transparent() {
        let half_transparent = VideoFrame::Rgba(RgbaImage::from_fn(160, 90, |column, _| {
            if column < 80 {
                Rgba([0, 255, 0, 255])
            } else {
                Rgba([255, 0, 0, 0])
            }
        }));
        let layer = background_fill_layer(
            &blurred(0.3),
            &half_transparent,
            &LayerPlacement::FITTED,
            LayerMotion::NONE,
            vertical_canvas(),
        )
        .unwrap();
        let picture = made_picture(&layer);
        let middle_row = picture.height() / 2;
        let [_, green, _, alpha] = picture.get_pixel(1, middle_row).0;
        assert!(green > 240 && alpha > 240);
        let [red, _, _, alpha] = picture.get_pixel(picture.width() - 2, middle_row).0;
        assert!(alpha < 10, "alpha {alpha}");
        assert_eq!(red, 0, "the hidden colour must not bleed in");
    }

    #[test]
    fn a_crop_keeping_nothing_gives_no_fill() {
        let placement = LayerPlacement {
            crop: CropInsets {
                left_fraction: 0.6,
                right_fraction: 0.6,
                ..CropInsets::default()
            },
            ..LayerPlacement::FITTED
        };
        assert!(
            background_fill_layer(
                &blurred(0.5),
                &red_left_blue_right(),
                &placement,
                LayerMotion::NONE,
                vertical_canvas(),
            )
            .is_none()
        );
    }
}
