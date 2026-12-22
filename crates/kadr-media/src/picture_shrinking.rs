//! Shrinking pictures by averaging: each output pixel is the **average of the
//! source pixels it covers** (a box filter).
//!
//! Unlike sampling one source pixel per output pixel, it keeps fine detail
//! (text, foliage) from turning into shimmering noise when a 1080p or 4K frame
//! is made smaller, and it costs one addition per source value. Rows are
//! computed in parallel.
//!
//! The engine shrinks preview frames and thumbnails with it
//! (`kadr-engine`'s `picture_scaling`), and the MediaCodec backend its proxies'
//! pictures (decision record 0046): Android has no picture scaler such as
//! FFmpeg's swscale.

use kadr_core::media_asset::PictureSize;
use rayon::prelude::*;

use crate::video_frame::YuvPicture;

/// A number a plane is made of: 8 bits, or up to 16 for the pictures of 10-bit
/// videos that are shrunk before their conversion (decision record 0072).
pub trait PlaneSample: Copy + Default + Send + Sync + Into<u32> {
    /// The sample of an average, which never exceeds the averaged samples.
    fn from_average(average: u32) -> Self;
}

impl PlaneSample for u8 {
    fn from_average(average: u32) -> Self {
        average as u8
    }
}

impl PlaneSample for u16 {
    fn from_average(average: u32) -> Self {
        average as u16
    }
}

/// One picture plane: rows of `width` pixels, `channel_count` samples each,
/// tightly packed.
#[derive(Debug, Clone, Copy)]
pub struct PlaneSamples<'plane, Sample = u8> {
    /// The plane's samples, `width × height × channel_count` of them.
    pub samples: &'plane [Sample],
    /// Pixels per row.
    pub width: u32,
    /// Rows.
    pub height: u32,
    /// Samples per pixel: 1 for a YUV plane, 4 for RGBA.
    pub channel_count: usize,
}

/// For each output position, the range of source positions it covers.
///
/// Output position `index` covers `[index × source / target, (index + 1) × source / target)`,
/// rounded to whole pixels, and always at least one source pixel.
fn covered_source_ranges(source_length: u32, target_length: u32) -> Vec<(usize, usize)> {
    let (source_length, target_length) = (source_length as usize, target_length as usize);
    (0..target_length)
        .map(|index| {
            let start = (index * source_length / target_length).min(source_length - 1);
            let end = ((index + 1) * source_length / target_length).clamp(start + 1, source_length);
            (start, end)
        })
        .collect()
}

/// The plane `source` at `target_width × target_height`: each pixel is the
/// average of the source pixels it covers, channel by channel, rounded to the
/// nearest value. A larger target repeats source pixels (nearest neighbour).
pub fn shrink_plane<Sample: PlaneSample>(
    source: &PlaneSamples<'_, Sample>,
    target_width: u32,
    target_height: u32,
) -> Vec<Sample> {
    let channel_count = source.channel_count;
    let source_row_length = source.width as usize * channel_count;
    let target_row_length = target_width as usize * channel_count;
    let mut target = vec![Sample::default(); target_row_length * target_height as usize];
    if source.width == 0 || source.height == 0 || target_row_length == 0 {
        return target;
    }
    let column_ranges = covered_source_ranges(source.width, target_width);
    let row_ranges = covered_source_ranges(source.height, target_height);

    target
        .par_chunks_exact_mut(target_row_length)
        .zip(row_ranges.par_iter())
        .for_each(|(target_row, &(first_row, end_row))| {
            let mut totals = vec![0_u32; target_row_length];
            for source_row in first_row..end_row {
                let row_start = source_row * source_row_length;
                let row_samples = &source.samples[row_start..row_start + source_row_length];
                for (target_column, &(first_column, end_column)) in column_ranges.iter().enumerate()
                {
                    for source_column in first_column..end_column {
                        for channel in 0..channel_count {
                            let sample: u32 =
                                row_samples[source_column * channel_count + channel].into();
                            totals[target_column * channel_count + channel] += sample;
                        }
                    }
                }
            }
            let row_count = (end_row - first_row) as u32;
            for (target_column, &(first_column, end_column)) in column_ranges.iter().enumerate() {
                let covered_pixel_count = row_count * (end_column - first_column) as u32;
                for channel in 0..channel_count {
                    let index = target_column * channel_count + channel;
                    // Rounded to the nearest value.
                    target_row[index] = Sample::from_average(
                        (totals[index] + covered_pixel_count / 2) / covered_pixel_count,
                    );
                }
            }
        });
    target
}

/// `picture` at exactly `size` (see [`shrink_plane`]), in the same colour
/// space. A picture already at that size is copied unchanged.
pub fn shrink_yuv_picture_to(picture: &YuvPicture, size: PictureSize) -> YuvPicture {
    let PictureSize {
        width_in_pixels: width,
        height_in_pixels: height,
    } = size;
    if width == picture.width() && height == picture.height() {
        return picture.clone();
    }
    let shrink_chroma_plane = |plane: &[u8]| {
        shrink_plane(
            &PlaneSamples {
                samples: plane,
                width: YuvPicture::chroma_width(picture.width()),
                height: YuvPicture::chroma_height(picture.height()),
                channel_count: 1,
            },
            YuvPicture::chroma_width(width),
            YuvPicture::chroma_height(height),
        )
    };
    let y_plane = shrink_plane(
        &PlaneSamples {
            samples: picture.y_plane(),
            width: picture.width(),
            height: picture.height(),
            channel_count: 1,
        },
        width,
        height,
    );
    let u_plane = shrink_chroma_plane(picture.u_plane());
    let v_plane = shrink_chroma_plane(picture.v_plane());
    YuvPicture::from_planes(
        width,
        height,
        y_plane,
        u_plane,
        v_plane,
        picture.color_space(),
    )
    // The planes were computed for exactly these sizes; this cannot fail.
    .unwrap_or_else(|_| picture.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_frame::{YuvColorSpace, YuvMatrix, YuvRange};

    fn size(width_in_pixels: u32, height_in_pixels: u32) -> PictureSize {
        PictureSize {
            width_in_pixels,
            height_in_pixels,
        }
    }

    #[test]
    fn shrinking_averages_the_covered_pixels() {
        // Black and white columns, one pixel wide each: halving gives grey.
        let samples: Vec<u8> = (0..8 * 4)
            .map(|index| if index % 2 == 0 { 0 } else { 255 })
            .collect();
        let shrunk = shrink_plane(
            &PlaneSamples {
                samples: &samples,
                width: 8,
                height: 4,
                channel_count: 1,
            },
            4,
            2,
        );
        assert_eq!(shrunk, vec![128; 4 * 2]);
    }

    #[test]
    fn a_yuv_picture_takes_the_exact_size_and_keeps_its_colour_space() {
        let color_space = YuvColorSpace {
            matrix: YuvMatrix::Bt601,
            range: YuvRange::Limited,
        };
        let picture = YuvPicture::from_planes(
            1920,
            1080,
            vec![100; 1920 * 1080],
            vec![90; 960 * 540],
            vec![200; 960 * 540],
            color_space,
        )
        .unwrap();
        let shrunk = shrink_yuv_picture_to(&picture, size(1280, 720));
        assert_eq!((shrunk.width(), shrunk.height()), (1280, 720));
        assert_eq!(shrunk.color_space(), color_space);
        assert!(shrunk.y_plane().iter().all(|&value| value == 100));
        assert_eq!(shrunk.u_plane().len(), 640 * 360);
        assert!(shrunk.u_plane().iter().all(|&value| value == 90));
        assert!(shrunk.v_plane().iter().all(|&value| value == 200));
    }

    #[test]
    fn uneven_ratios_cover_every_source_pixel_once() {
        let ranges = covered_source_ranges(1080, 302);
        assert_eq!(ranges.first(), Some(&(0, 3)));
        assert_eq!(ranges.last().map(|range| range.1), Some(1080));
        for pair in ranges.windows(2) {
            assert_eq!(pair[0].1, pair[1].0);
        }
    }
}
