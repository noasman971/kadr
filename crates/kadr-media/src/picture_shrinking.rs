//! Shrinking pictures by averaging: each output pixel is the **average of the
//! source pixels it covers** (a box filter).
//!
//! Unlike sampling one source pixel per output pixel, it keeps fine detail
//! (text, foliage) from turning into shimmering noise when a 1080p or 4K frame
//! is made smaller, and it costs one addition per source value. The source rows
//! an output row covers are added up first, then the columns: adding whole rows is
//! what a processor does fastest. The sums are whole numbers, so the order of the
//! additions changes nothing. Rows are computed in parallel.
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
    /// The largest value a sample can take.
    const LARGEST: u32;

    /// The sample of an average, which never exceeds the averaged samples.
    fn from_average(average: u32) -> Self;
}

impl PlaneSample for u8 {
    const LARGEST: u32 = u8::MAX as u32;

    fn from_average(average: u32) -> Self {
        average as u8
    }
}

impl PlaneSample for u16 {
    const LARGEST: u32 = u16::MAX as u32;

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
#[cfg(any(
    feature = "ffmpeg",
    all(feature = "mediacodec", target_os = "android"),
    test
))]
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

/// The fewest source positions an output position covers
/// ([`covered_source_ranges`]): each covers that many, or one more.
fn fewest_covered_positions(source_length: u32, target_length: u32) -> usize {
    (source_length / target_length.max(1)).max(1) as usize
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

/// Like [`shrink_plane`] for a plane of bytes, one channel, whose rows start
/// `row_step` bytes apart: where a decoder left it.
#[cfg(feature = "ffmpeg")]
pub(crate) fn shrink_stored_plane(
    bytes: &[u8],
    row_step: usize,
    source_size: (u32, u32),
    target_size: (u32, u32),
) -> Vec<u8> {
    let row_length = source_size.0 as usize;
    let row = |row: usize| {
        let row_start = row * row_step;
        &bytes[row_start..row_start + row_length]
    };
    if source_size == (target_size.0 * 2, target_size.1 * 2) && row_length > 0 {
        return halve_rows(row, target_size);
    }
    shrink_rows(
        source_size,
        target_size,
        1,
        || (),
        |(), index, add_samples| add_samples(row(index)),
    )
}

/// What [`shrink_rows`] gives for a plane of bytes twice as wide and as high as its
/// target, as a 4K picture is for its proxy's size: the average of each 2 × 2 block,
/// rounded to the nearest value. Knowing the ratio, sums of 16 bits are enough, and the
/// processor makes many at once.
#[cfg(feature = "ffmpeg")]
fn halve_rows<'plane>(
    source_row: impl Fn(usize) -> &'plane [u8] + Sync,
    (target_width, target_height): (u32, u32),
) -> Vec<u8> {
    let target_row_length = target_width as usize;
    let mut target = vec![0; target_row_length * target_height as usize];
    target
        .par_chunks_exact_mut(target_row_length)
        .enumerate()
        .for_each(|(index, target_row)| {
            let (upper_pairs, _) = source_row(index * 2).as_chunks::<2>();
            let (lower_pairs, _) = source_row(index * 2 + 1).as_chunks::<2>();
            let blocks = upper_pairs.iter().zip(lower_pairs);
            for (sample, (upper, lower)) in target_row.iter_mut().zip(blocks) {
                let total = [upper[0], upper[1], lower[0], lower[1]]
                    .into_iter()
                    .map(u16::from)
                    .sum::<u16>();
                *sample = ((total + 2) / 4) as u8;
            }
        });
    target
}

/// Like [`shrink_plane`] for a plane of one channel whose rows are not numbers
/// side by side: `read_row` writes the samples of the row it is given, as many as
/// the plane is wide. Each row is read once, just before it is averaged, so the
/// whole plane is never copied.
#[cfg(any(
    feature = "ffmpeg",
    all(feature = "mediacodec", target_os = "android"),
    test
))]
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
/// row, with a workspace `new_workspace` makes for a run of target rows.
fn shrink_rows<Sample: PlaneSample, Workspace>(
    (source_width, source_height): (u32, u32),
    (target_width, target_height): (u32, u32),
    channel_count: usize,
    new_workspace: impl Fn() -> Workspace + Sync + Send,
    visit_row: impl Fn(&mut Workspace, usize, &mut dyn FnMut(&[Sample])) + Sync + Send,
) -> Vec<Sample> {
    let target_row_length = target_width as usize * channel_count;
    let mut target = vec![Sample::default(); target_row_length * target_height as usize];
    if source_width == 0 || source_height == 0 || target_row_length == 0 {
        return target;
    }
    let columns = TargetColumns::covering(source_width, target_width, channel_count);
    let row_ranges = covered_source_ranges(source_height, target_height);
    let fewest_rows = fewest_covered_positions(source_height, target_height);
    let averages_by_row_count = [fewest_rows, fewest_rows + 1]
        .map(|row_count| ColumnAverages::over_rows(&columns, row_count, Sample::LARGEST));

    target
        .par_chunks_exact_mut(target_row_length)
        .zip(row_ranges.par_iter())
        .for_each_init(
            || {
                (
                    new_workspace(),
                    vec![0_u32; columns.length_of_row_sums(source_width)],
                    vec![0_u32; target_row_length],
                )
            },
            |(workspace, row_sums, totals), (target_row, &(first_row, end_row))| {
                row_sums.fill(0);
                for source_row in first_row..end_row {
                    visit_row(workspace, source_row, &mut |row_samples| {
                        add_samples(row_sums, row_samples);
                    });
                }
                columns.add_up(row_sums, totals);
                averages_by_row_count[end_row - first_row - fewest_rows].write(totals, target_row);
            },
        );
    target
}

/// Adds each sample of a row to the sum of its place.
fn add_samples<Sample: PlaneSample>(row_sums: &mut [u32], row_samples: &[Sample]) {
    for (sum, &sample) in row_sums.iter_mut().zip(row_samples) {
        *sum += sample.into();
    }
}

/// Where the output columns take their samples from, in the sums of the source rows
/// an output row covers.
struct TargetColumns {
    /// The source columns each output column covers.
    ranges: Vec<(usize, usize)>,
    channel_count: usize,
    /// The fewest source columns an output column covers; the others cover one more.
    fewest_columns: usize,
    /// How many source columns each output column covers, when all cover as many.
    whole_ratio: Option<usize>,
    /// The same as `ranges`, for [`add_uneven_columns`].
    windows: Vec<ColumnWindow>,
}

/// The source columns an output column covers: the fewest from `first_column` on, then
/// one more when `mask_of_last` lets it through.
#[derive(Clone, Copy)]
struct ColumnWindow {
    first_column: usize,
    /// All ones when the last column counts, zero otherwise.
    mask_of_last: u32,
}

impl TargetColumns {
    fn covering(source_width: u32, target_width: u32, channel_count: usize) -> Self {
        let ranges = covered_source_ranges(source_width, target_width);
        let fewest_columns = fewest_covered_positions(source_width, target_width);
        let windows = ranges
            .iter()
            .map(|&(first_column, end_column)| ColumnWindow {
                first_column,
                mask_of_last: if end_column - first_column > fewest_columns {
                    u32::MAX
                } else {
                    0
                },
            })
            .collect();
        Self {
            ranges,
            channel_count,
            fewest_columns,
            whole_ratio: source_width
                .is_multiple_of(target_width)
                .then_some(fewest_columns),
            windows,
        }
    }

    /// How many sums a source row gives: one per sample, and one more, always zero, for
    /// the last window of [`add_uneven_columns`].
    fn length_of_row_sums(&self, source_width: u32) -> usize {
        source_width as usize * self.channel_count + 1
    }

    /// Adds up in `totals` the sums each output column covers, channel by channel. The
    /// usual ratios (a 4K picture is twice as wide as its proxy) take loops the compiler
    /// turns into vector instructions, or without any jump that depends on the column.
    fn add_up(&self, row_sums: &[u32], totals: &mut [u32]) {
        match (self.channel_count, self.whole_ratio, self.fewest_columns) {
            (1, Some(2), _) => add_groups_of_columns::<2>(row_sums, totals),
            (1, Some(3), _) => add_groups_of_columns::<3>(row_sums, totals),
            (1, Some(4), _) => add_groups_of_columns::<4>(row_sums, totals),
            (1, None, 1) => add_uneven_columns::<2>(row_sums, &self.windows, totals),
            (1, None, 2) => add_uneven_columns::<3>(row_sums, &self.windows, totals),
            (1, None, 3) => add_uneven_columns::<4>(row_sums, &self.windows, totals),
            (1, ..) => {
                for (total, &(first_column, end_column)) in totals.iter_mut().zip(&self.ranges) {
                    *total = row_sums[first_column..end_column].iter().sum();
                }
            }
            (4, ..) => self.add_up_channels::<4>(row_sums, totals),
            _ => self.add_up_any_channels(row_sums, totals),
        }
    }

    /// [`Self::add_up`] for pictures of `CHANNELS` channels, a number the compiler knows.
    fn add_up_channels<const CHANNELS: usize>(&self, row_sums: &[u32], totals: &mut [u32]) {
        let (pixel_sums, _) = row_sums.as_chunks::<CHANNELS>();
        let (pixel_totals, _) = totals.as_chunks_mut::<CHANNELS>();
        for (total, &(first_column, end_column)) in pixel_totals.iter_mut().zip(&self.ranges) {
            *total = [0; CHANNELS];
            for sums in &pixel_sums[first_column..end_column] {
                for (total, sum) in total.iter_mut().zip(sums) {
                    *total += sum;
                }
            }
        }
    }

    fn add_up_any_channels(&self, row_sums: &[u32], totals: &mut [u32]) {
        let pixel_totals = totals.chunks_exact_mut(self.channel_count);
        for (pixel_total, &(first_column, end_column)) in pixel_totals.zip(&self.ranges) {
            for (channel, total) in pixel_total.iter_mut().enumerate() {
                *total = (first_column..end_column)
                    .map(|column| row_sums[column * self.channel_count + channel])
                    .sum();
            }
        }
    }
}

/// Adds up each group of `RATIO` sums.
fn add_groups_of_columns<const RATIO: usize>(row_sums: &[u32], totals: &mut [u32]) {
    let (groups, _) = row_sums.as_chunks::<RATIO>();
    for (total, group) in totals.iter_mut().zip(groups) {
        *total = group.iter().sum();
    }
}

/// Adds up the sums of columns that cover `WIDEST - 1` or `WIDEST` source columns.
fn add_uneven_columns<const WIDEST: usize>(
    row_sums: &[u32],
    windows: &[ColumnWindow],
    totals: &mut [u32],
) {
    for (total, window) in totals.iter_mut().zip(windows) {
        let sums = row_sums
            .get(window.first_column..)
            .and_then(|sums| sums.first_chunk::<WIDEST>());
        // The sums hold one more than the source row, so no window ends past them.
        if let Some(sums) = sums {
            let without_last: u32 = sums[..WIDEST - 1].iter().sum();
            *total = without_last + (sums[WIDEST - 1] & window.mask_of_last);
        }
    }
}

/// What turns the totals of an output row into averages, rounded to the nearest value.
///
/// Dividing by the number of pixels covered is what costs the most, and processors have
/// no instruction dividing several whole numbers at once. Multiplying by
/// `2³¹ / count + 1`, then dividing by 2³¹, gives the exact same number as long as
/// `(total + count / 2) × count < 2³¹`: the multiplier is above the true one by at most
/// 1, which adds less than `1 / count` to the result, too little to reach the next whole
/// number. Larger counts are divided.
struct ColumnAverages {
    /// Half the number of pixels each total covers, which rounds to the nearest.
    halves: Vec<u32>,
    factors: AverageFactors,
}

enum AverageFactors {
    /// `2³¹ / count + 1` for each total.
    Multipliers(Vec<u32>),
    /// The count itself, too large for the above.
    Divisors(Vec<u32>),
}

/// The power of two of [`ColumnAverages`]: 2³² / 1 would not fit in a `u32`.
const MULTIPLIER_BITS: u32 = 31;

impl ColumnAverages {
    /// The averages of `columns` over `row_count` source rows, for samples of at most
    /// `largest_sample`.
    fn over_rows(columns: &TargetColumns, row_count: usize, largest_sample: u32) -> Self {
        let counts: Vec<u32> = columns
            .ranges
            .iter()
            .map(|&(first_column, end_column)| (row_count * (end_column - first_column)) as u32)
            .flat_map(|count| std::iter::repeat_n(count, columns.channel_count))
            .collect();
        let can_multiply = |&count: &u32| {
            let count = u64::from(count);
            let largest_total = u64::from(largest_sample) * count + count / 2;
            largest_total * count < 1 << MULTIPLIER_BITS
        };
        Self {
            halves: counts.iter().map(|count| count / 2).collect(),
            factors: if counts.iter().all(can_multiply) {
                AverageFactors::Multipliers(
                    counts
                        .iter()
                        .map(|count| (1 << MULTIPLIER_BITS) / count + 1)
                        .collect(),
                )
            } else {
                AverageFactors::Divisors(counts)
            },
        }
    }

    /// Writes the average of each total.
    fn write<Sample: PlaneSample>(&self, totals: &[u32], target_row: &mut [Sample]) {
        let rounded_totals = totals.iter().zip(&self.halves);
        match &self.factors {
            AverageFactors::Multipliers(multipliers) => {
                for ((sample, (total, half)), multiplier) in
                    target_row.iter_mut().zip(rounded_totals).zip(multipliers)
                {
                    let product = u64::from(total + half) * u64::from(*multiplier);
                    *sample = Sample::from_average((product >> MULTIPLIER_BITS) as u32);
                }
            }
            AverageFactors::Divisors(counts) => {
                for ((sample, (total, half)), count) in
                    target_row.iter_mut().zip(rounded_totals).zip(counts)
                {
                    *sample = Sample::from_average((total + half) / count);
                }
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

    #[cfg(feature = "ffmpeg")]
    #[test]
    fn a_plane_halved_where_its_decoder_left_it_is_the_same_as_any_other() {
        // Rows further apart than they are long, with the largest values among them.
        let (width, height, row_step) = (134_u32, 78_u32, 160_usize);
        let bytes: Vec<u8> = (0..row_step * height as usize)
            .map(|index| match index * index % 97 {
                0..12 => 255,
                12..20 => 0,
                other => (other * 5 + index / 7) as u8,
            })
            .collect();
        let samples: Vec<u8> = bytes
            .chunks(row_step)
            .flat_map(|row| row[..width as usize].to_vec())
            .collect();
        let plane = PlaneSamples {
            samples: &samples,
            width,
            height,
            channel_count: 1,
        };
        // Exactly half, then sizes the quick way must leave alone.
        for (target_width, target_height) in [(67, 39), (67, 38), (66, 39), (134, 39), (40, 20)] {
            assert_eq!(
                shrink_stored_plane(
                    &bytes,
                    row_step,
                    (width, height),
                    (target_width, target_height)
                ),
                shrink_plane(&plane, target_width, target_height),
                "{target_width} x {target_height}"
            );
        }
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
    fn averages_of_eight_bits_and_several_channels_are_exact_too() {
        // Columns covering 1 to 9 pixels, more than the loops written for few, and
        // blocks so large that they are divided.
        for (source_size, target_size) in [
            ((48, 24), (31, 17)),
            ((48, 24), (5, 3)),
            ((200, 90), (7, 1)),
            ((300, 60), (1, 1)),
            // Larger: pixels are repeated.
            ((48, 24), (100, 31)),
        ] {
            let samples = uneven_samples(source_size.0, source_size.1, 255);
            let expected = averaged_pixel_by_pixel(&samples, source_size, target_size);
            for channel_count in [1, 3, 4] {
                // Each channel holds the same plane, turned upside down in value for
                // every other one.
                let value_in = |channel: usize, value: u16| {
                    if channel.is_multiple_of(2) {
                        value
                    } else {
                        255 - value
                    }
                };
                let interleaved: Vec<u8> = samples
                    .iter()
                    .flat_map(|&value| {
                        (0..channel_count).map(move |channel| value_in(channel, value) as u8)
                    })
                    .collect();
                let shrunk = shrink_plane(
                    &PlaneSamples {
                        samples: &interleaved,
                        width: source_size.0,
                        height: source_size.1,
                        channel_count,
                    },
                    target_size.0,
                    target_size.1,
                );
                for channel in 0..channel_count {
                    let plane: Vec<u16> = samples
                        .iter()
                        .map(|&value| value_in(channel, value))
                        .collect();
                    let expected = averaged_pixel_by_pixel(&plane, source_size, target_size);
                    let given: Vec<u16> = shrunk
                        .iter()
                        .skip(channel)
                        .step_by(channel_count)
                        .map(|&value| value.into())
                        .collect();
                    assert_eq!(
                        given, expected,
                        "{source_size:?} to {target_size:?}, channel {channel} of {channel_count}"
                    );
                }
            }
            assert_eq!(expected.len(), (target_size.0 * target_size.1) as usize);
        }
    }

    #[test]
    fn multiplying_gives_the_same_averages_as_dividing() {
        // Every total of blocks of up to 40 pixels, then the totals around each
        // multiple of the largest counts that are multiplied.
        for largest_sample in [u32::from(u8::MAX), u32::from(u16::MAX)] {
            for count in (1..=40).chain([64, 181, 1_000, 2_896]) {
                let columns = TargetColumns::covering(1, 1, 1);
                let averages = ColumnAverages::over_rows(&columns, count as usize, largest_sample);
                let largest_total = largest_sample * count;
                let is_multiplied = matches!(averages.factors, AverageFactors::Multipliers(_));
                assert_eq!(
                    is_multiplied,
                    u64::from(largest_total + count / 2) * u64::from(count) < 1 << 31
                );
                let average_of = |total: u32| {
                    let mut average = [0_u16];
                    averages.write(&[total], &mut average);
                    u32::from(average[0])
                };
                let step = if largest_total < 20_000 { 1 } else { count };
                for multiple in (0..=largest_total).step_by(step as usize) {
                    for total in [
                        multiple.saturating_sub(count / 2 + 1),
                        multiple.saturating_sub(count / 2),
                        (multiple + count / 2).min(largest_total),
                        multiple,
                    ] {
                        let expected = (total + count / 2) / count;
                        assert_eq!(average_of(total), expected, "{total} / {count}");
                    }
                }
            }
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
