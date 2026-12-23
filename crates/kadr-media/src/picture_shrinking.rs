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

/// The size with the proportions of `own_size` whose longer side has
/// `longer_side` pixels, with even sides (colours are stored for blocks of
/// 2 × 2 pixels); `None` when `own_size` is no larger.
#[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
pub(crate) fn size_with_longer_side(
    own_size: PictureSize,
    longer_side: u32,
) -> Option<PictureSize> {
    let own_longer_side = own_size.width_in_pixels.max(own_size.height_in_pixels);
    if own_longer_side <= longer_side || longer_side == 0 {
        return None;
    }
    let reduced = |side: u32| {
        let exact = u64::from(side) * u64::from(longer_side) / u64::from(own_longer_side);
        // Never larger than `side`, a `u32`.
        let whole = u32::try_from(exact).unwrap_or(u32::MAX);
        (whole - whole % 2).max(2)
    };
    Some(PictureSize {
        width_in_pixels: reduced(own_size.width_in_pixels),
        height_in_pixels: reduced(own_size.height_in_pixels),
    })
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
    let source_row_length = source.width as usize * source.channel_count;
    shrink_rows(
        (source.width, source.height),
        (target_width, target_height),
        source.channel_count,
        || (),
        |(), row, add_samples| {
            let row_start = row * source_row_length;
            add_samples(&source.samples[row_start..row_start + source_row_length]);
        },
    )
}

/// Like [`shrink_plane`] for a plane of one channel whose rows are not numbers
/// side by side: `read_row` writes the samples of the row it is given, as many as
/// the plane is wide. Each row is read once, just before it is averaged, so the
/// whole plane is never copied.
#[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
pub(crate) fn shrink_plane_read_by_rows<Sample: PlaneSample>(
    source_size: (u32, u32),
    target_size: (u32, u32),
    read_row: impl Fn(usize, &mut [Sample]) + Sync,
) -> Vec<Sample> {
    shrink_rows(
        source_size,
        target_size,
        1,
        || vec![Sample::default(); source_size.0 as usize],
        |row_samples, row, add_samples| {
            read_row(row, row_samples);
            add_samples(row_samples);
        },
    )
}

/// The loops of [`shrink_plane`]: `visit_row` hands over the samples of a source
/// row, with a workspace `new_workspace` makes for each target row.
fn shrink_rows<Sample: PlaneSample, Workspace>(
    (source_width, source_height): (u32, u32),
    (target_width, target_height): (u32, u32),
    channel_count: usize,
    new_workspace: impl Fn() -> Workspace + Sync,
    visit_row: impl Fn(&mut Workspace, usize, &mut dyn FnMut(&[Sample])) + Sync,
) -> Vec<Sample> {
    let target_row_length = target_width as usize * channel_count;
    let mut target = vec![Sample::default(); target_row_length * target_height as usize];
    if source_width == 0 || source_height == 0 || target_row_length == 0 {
        return target;
    }
    let column_ranges = covered_source_ranges(source_width, target_width);
    let row_ranges = covered_source_ranges(source_height, target_height);
    let whole_ratio = (channel_count == 1 && source_width.is_multiple_of(target_width))
        .then_some(source_width / target_width);

    target
        .par_chunks_exact_mut(target_row_length)
        .zip(row_ranges.par_iter())
        .for_each(|(target_row, &(first_row, end_row))| {
            let mut totals = vec![0_u32; target_row_length];
            let mut workspace = new_workspace();
            for source_row in first_row..end_row {
                visit_row(
                    &mut workspace,
                    source_row,
                    &mut |row_samples| match whole_ratio {
                        Some(2) => add_row_by::<2, Sample>(&mut totals, row_samples),
                        Some(3) => add_row_by::<3, Sample>(&mut totals, row_samples),
                        Some(4) => add_row_by::<4, Sample>(&mut totals, row_samples),
                        _ => add_row(&mut totals, row_samples, &column_ranges, channel_count),
                    },
                );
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

/// Adds each group of `RATIO` samples of a row to its total: the usual ratios (a
/// 4K picture is three times as wide as its proxy) in loops the compiler turns into
/// vector instructions.
fn add_row_by<const RATIO: usize, Sample: PlaneSample>(totals: &mut [u32], row_samples: &[Sample]) {
    let (groups, _) = row_samples.as_chunks::<RATIO>();
    for (total, group) in totals.iter_mut().zip(groups) {
        for &sample in group {
            *total += sample.into();
        }
    }
}

/// Adds the samples of a row to the totals of the columns that cover them.
fn add_row<Sample: PlaneSample>(
    totals: &mut [u32],
    row_samples: &[Sample],
    column_ranges: &[(usize, usize)],
    channel_count: usize,
) {
    for (target_column, &(first_column, end_column)) in column_ranges.iter().enumerate() {
        for source_column in first_column..end_column {
            for channel in 0..channel_count {
                let sample: u32 = row_samples[source_column * channel_count + channel].into();
                totals[target_column * channel_count + channel] += sample;
            }
        }
    }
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

    /// A plane whose neighbouring samples differ by uneven steps, up to
    /// `largest`.
    fn uneven_samples(width: u32, height: u32, largest: u32) -> Vec<u16> {
        (0..width * height)
            .map(|index| ((index * 7919 + index / width * 31) % (largest + 1)) as u16)
            .collect()
    }

    /// The plane averaged pixel by pixel, straight from the definition.
    fn averaged_pixel_by_pixel(
        samples: &[u16],
        (width, height): (u32, u32),
        (target_width, target_height): (u32, u32),
    ) -> Vec<u16> {
        let columns = covered_source_ranges(width, target_width);
        let rows = covered_source_ranges(height, target_height);
        let mut target = Vec::new();
        for &(first_row, end_row) in &rows {
            for &(first_column, end_column) in &columns {
                let covered: Vec<u32> = (first_row..end_row)
                    .flat_map(|row| (first_column..end_column).map(move |column| (row, column)))
                    .map(|(row, column)| samples[row * width as usize + column].into())
                    .collect();
                let count = covered.len() as u32;
                target.push(((covered.iter().sum::<u32>() + count / 2) / count) as u16);
            }
        }
        target
    }

    #[test]
    fn every_ratio_gives_the_average_and_reading_by_rows_changes_nothing() {
        let source_size = (48, 24);
        let samples = uneven_samples(source_size.0, source_size.1, 1023);
        // Twice, three and four times smaller, uneven ratios, the same size.
        for target_size in [(24, 12), (16, 8), (12, 6), (31, 17), (7, 5), (48, 24)] {
            let expected = averaged_pixel_by_pixel(&samples, source_size, target_size);
            let from_a_plane = shrink_plane(
                &PlaneSamples {
                    samples: &samples,
                    width: source_size.0,
                    height: source_size.1,
                    channel_count: 1,
                },
                target_size.0,
                target_size.1,
            );
            assert_eq!(from_a_plane, expected, "{target_size:?}");
            let row_length = source_size.0 as usize;
            let from_rows = shrink_plane_read_by_rows(source_size, target_size, |row, read| {
                read.copy_from_slice(&samples[row * row_length..(row + 1) * row_length]);
            });
            assert_eq!(from_rows, expected, "{target_size:?} read by rows");
        }
    }

    #[test]
    fn a_reduced_size_keeps_the_proportions_with_even_sides() {
        assert_eq!(
            size_with_longer_side(size(3840, 2160), 1280),
            Some(size(1280, 720))
        );
        assert_eq!(
            size_with_longer_side(size(2160, 3840), 1280),
            Some(size(720, 1280))
        );
        // 2252 × 1280 / 4000 is 720.64.
        assert_eq!(
            size_with_longer_side(size(2252, 4000), 1280),
            Some(size(720, 1280))
        );
        assert_eq!(
            size_with_longer_side(size(4000, 1), 1280),
            Some(size(1280, 2))
        );
        assert_eq!(size_with_longer_side(size(1280, 720), 1280), None);
        assert_eq!(size_with_longer_side(size(640, 360), 1280), None);
        assert_eq!(size_with_longer_side(size(640, 360), 0), None);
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
