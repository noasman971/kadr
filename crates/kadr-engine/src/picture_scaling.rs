//! Shrinking pictures for the interface: preview frames and thumbnails.
//!
//! Each output pixel is the **average of the source pixels it covers** (a box
//! filter, `kadr_media::picture_shrinking`, which the MediaCodec backend's
//! proxies use too). Unlike sampling one source pixel per output pixel, it keeps
//! fine detail (text, foliage) from turning into shimmering noise when a 1080p or
//! 4K frame is shown in a small panel, and it costs one addition per source value.
//!
//! Pictures are only ever shrunk here, never enlarged: the interface scales the
//! result up on screen if it must.

use image::RgbaImage;
use kadr_core::media_asset::PictureSize;
use kadr_media::picture_shrinking::{PlaneSamples, shrink_plane, shrink_yuv_picture_to};
use kadr_media::{VideoFrame, YuvPicture};

/// Bytes per pixel of an RGBA picture.
const RGBA_CHANNEL_COUNT: usize = 4;

/// The largest size with the proportions of a `picture_width × picture_height`
/// picture that fits inside `maximum_size`.
///
/// - A picture that already fits keeps its size.
/// - A shrunk size has **even** sides (YUV 4:2:0 pictures and video encoders
///   prefer them), at least 2 × 2.
pub fn size_fitting_inside(
    picture_width: u32,
    picture_height: u32,
    maximum_size: PictureSize,
) -> PictureSize {
    let fits = picture_width <= maximum_size.width_in_pixels
        && picture_height <= maximum_size.height_in_pixels;
    if fits || picture_width == 0 || picture_height == 0 {
        return PictureSize {
            width_in_pixels: picture_width,
            height_in_pixels: picture_height,
        };
    }
    let scale = f64::min(
        f64::from(maximum_size.width_in_pixels) / f64::from(picture_width),
        f64::from(maximum_size.height_in_pixels) / f64::from(picture_height),
    );
    let even_side = |side: u32| {
        let scaled = (f64::from(side) * scale).floor() as u32;
        (scaled - scaled % 2).max(2)
    };
    PictureSize {
        width_in_pixels: even_side(picture_width),
        height_in_pixels: even_side(picture_height),
    }
}

/// `picture` shrunk to fit inside `maximum_size` (see [`size_fitting_inside`]),
/// in the same colour space. A picture that already fits is copied unchanged.
pub fn shrink_yuv_picture_to_fit(picture: &YuvPicture, maximum_size: PictureSize) -> YuvPicture {
    let target = size_fitting_inside(picture.width(), picture.height(), maximum_size);
    shrink_yuv_picture_to(picture, target)
}

/// `image` shrunk to fit inside `maximum_size`. Transparency is averaged like the
/// colours. An image that already fits is copied unchanged.
pub fn shrink_rgba_image_to_fit(image: &RgbaImage, maximum_size: PictureSize) -> RgbaImage {
    let target = size_fitting_inside(image.width(), image.height(), maximum_size);
    if target.width_in_pixels == image.width() && target.height_in_pixels == image.height() {
        return image.clone();
    }
    let pixels = shrink_plane(
        &PlaneSamples {
            samples: image.as_raw(),
            width: image.width(),
            height: image.height(),
            channel_count: RGBA_CHANNEL_COUNT,
        },
        target.width_in_pixels,
        target.height_in_pixels,
    );
    RgbaImage::from_raw(target.width_in_pixels, target.height_in_pixels, pixels)
        .unwrap_or_else(|| image.clone())
}

/// Any frame as an RGBA picture fitting inside `maximum_size`, for thumbnails.
/// YUV frames are shrunk before being converted, so only the small picture is
/// converted.
pub fn shrink_frame_to_rgba(frame: &VideoFrame, maximum_size: PictureSize) -> RgbaImage {
    match frame {
        VideoFrame::Rgba(image) => shrink_rgba_image_to_fit(image, maximum_size),
        VideoFrame::Yuv420(picture) => shrink_yuv_picture_to_fit(picture, maximum_size).to_rgba(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use kadr_media::YuvColorSpace;

    fn size(width_in_pixels: u32, height_in_pixels: u32) -> PictureSize {
        PictureSize {
            width_in_pixels,
            height_in_pixels,
        }
    }

    #[test]
    fn fitting_keeps_proportions_and_even_sides() {
        assert_eq!(
            size_fitting_inside(1920, 1080, size(960, 960)),
            size(960, 540)
        );
        assert_eq!(
            size_fitting_inside(1080, 1920, size(960, 540)),
            size(302, 540)
        );
        assert_eq!(
            size_fitting_inside(3840, 2160, size(1001, 1001)),
            size(1000, 562)
        );
    }

    #[test]
    fn fitting_never_enlarges() {
        assert_eq!(
            size_fitting_inside(640, 360, size(1920, 1080)),
            size(640, 360)
        );
        assert_eq!(size_fitting_inside(1, 1, size(1, 1)), size(1, 1));
    }

    #[test]
    fn shrinking_averages_the_covered_pixels() {
        // Black and white columns, two pixels wide each: halving gives grey.
        let mut image = RgbaImage::new(8, 4);
        for (column, _, pixel) in image.enumerate_pixels_mut() {
            let value = if column % 2 == 0 { 0 } else { 255 };
            *pixel = Rgba([value, value, value, 255]);
        }
        let shrunk = shrink_rgba_image_to_fit(&image, size(4, 2));
        assert_eq!(shrunk.dimensions(), (4, 2));
        for pixel in shrunk.pixels() {
            assert_eq!(pixel.0, [128, 128, 128, 255]);
        }
    }

    #[test]
    fn shrinking_a_yuv_picture_keeps_flat_colours_and_colour_space() {
        let color_space = YuvColorSpace::BT709_LIMITED;
        let picture = YuvPicture::from_planes(
            64,
            36,
            vec![100; 64 * 36],
            vec![90; 32 * 18],
            vec![200; 32 * 18],
            color_space,
        )
        .unwrap();
        let shrunk = shrink_yuv_picture_to_fit(&picture, size(20, 20));
        assert_eq!((shrunk.width(), shrunk.height()), (20, 10));
        assert_eq!(shrunk.color_space(), color_space);
        assert!(shrunk.y_plane().iter().all(|&value| value == 100));
        assert_eq!(shrunk.u_plane().len(), 10 * 5);
        assert!(shrunk.u_plane().iter().all(|&value| value == 90));
        assert!(shrunk.v_plane().iter().all(|&value| value == 200));
    }
}
