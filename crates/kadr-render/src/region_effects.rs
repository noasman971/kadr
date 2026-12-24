//! Hiding regions of a picture: blur, pixelate or fill, inside a rectangle or an
//! ellipse with soft edges.
//!
//! This works in the **source picture's own space**, before the picture is placed
//! on the canvas: the tracked regions are measured in source pixels, and the
//! result is the same whichever renderer draws it afterwards. YUV pictures are
//! processed plane by plane (blurring and averaging are linear, so blurring Y, U
//! and V separately equals blurring the colours); RGBA pictures channel by
//! channel, alpha untouched.
//!
//! The gaussian blur is approximated by three box blurs in a row, which costs the
//! same whatever the radius (`box_blur.rs`).
//!
//! Several pixels are computed at a time, with the arithmetic of a plain loop
//! over the pixels: the bytes are the same (`plain_reference.rs`, in the tests).
//! One picture stays on one core. Sharing it among them made each of the blur's
//! steps wait for the slowest core, which took longer than one core alone while
//! other programs kept the computer busy; an export hides the regions of several
//! frames at once instead (decision record 0075).

mod box_blur;
#[cfg(test)]
mod plain_reference;

use std::ops::Range;

use kadr_core::color::Color;
use kadr_core::effect::{BlurShape, BlurStyle, PixelRegion};
use kadr_media::{VideoFrame, YuvColorSpace, YuvPicture};

use box_blur::{BlurredPicture, LANES, Lanes, box_blur};

/// One area to hide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HiddenRegion {
    /// The area, in source picture pixels (margin already included).
    pub area: PixelRegion,
    /// Blur, pixelate or fill.
    pub style: BlurStyle,
    /// Rectangle or ellipse.
    pub shape: BlurShape,
    /// Width of the soft transition at the edge, in source pixels (0 = hard edge).
    pub edge_softness_in_pixels: f32,
}

/// Number of box blurs approximating one gaussian blur.
const BOX_BLUR_PASSES: usize = 3;

/// A copy of `picture` with every region hidden.
pub fn hide_regions(picture: &VideoFrame, regions: &[HiddenRegion]) -> VideoFrame {
    let mut hidden = picture.clone();
    for region in regions {
        match &mut hidden {
            VideoFrame::Yuv420(yuv_picture) => hide_region_in_yuv(yuv_picture, region),
            VideoFrame::Rgba(image) => {
                let fill = region_fill_color(region);
                let (width, height) = image.dimensions();
                for (channel, fill_value) in
                    [fill.red, fill.green, fill.blue].into_iter().enumerate()
                {
                    let mut plane = PlaneView {
                        values: image.as_mut(),
                        width,
                        height,
                        step: 4,
                        offset: channel,
                    };
                    hide_region_in_plane(&mut plane, region, 1.0, fill_value);
                }
            }
        }
    }
    hidden
}

/// The colour of a solid fill (black for the other styles, unused).
fn region_fill_color(region: &HiddenRegion) -> Color {
    match region.style {
        BlurStyle::SolidFill { color } => color,
        BlurStyle::GaussianBlur { .. } | BlurStyle::Pixelate { .. } => Color::BLACK,
    }
}

fn hide_region_in_yuv(picture: &mut YuvPicture, region: &HiddenRegion) {
    let color_space = picture.color_space();
    let fill_values = fill_color_as_yuv(region_fill_color(region), color_space);
    let (width, height) = (picture.width(), picture.height());
    let (chroma_width, chroma_height) = (
        YuvPicture::chroma_width(width),
        YuvPicture::chroma_height(height),
    );
    let (y_plane, u_plane, v_plane) = picture.planes_mut();
    let planes: [(&mut [u8], u32, u32, f32, u8); 3] = [
        (y_plane, width, height, 1.0, fill_values[0]),
        (u_plane, chroma_width, chroma_height, 0.5, fill_values[1]),
        (v_plane, chroma_width, chroma_height, 0.5, fill_values[2]),
    ];
    for (values, plane_width, plane_height, scale, fill_value) in planes {
        let mut plane = PlaneView {
            values,
            width: plane_width,
            height: plane_height,
            step: 1,
            offset: 0,
        };
        hide_region_in_plane(&mut plane, region, scale, fill_value);
    }
}

/// The stored Y, U, V values of a colour in `color_space`.
fn fill_color_as_yuv(color: Color, color_space: YuvColorSpace) -> [u8; 3] {
    let rgb = [color.red, color.green, color.blue].map(|value| f32::from(value) / 255.0);
    color_space
        .rgb_to_yuv()
        .apply(rgb)
        .map(|value| (value * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// One channel of a picture: values at `offset + (row * width + column) * step`.
struct PlaneView<'values> {
    values: &'values mut [u8],
    width: u32,
    height: u32,
    step: usize,
    offset: usize,
}

impl PlaneView<'_> {
    /// How many bytes a row takes, the other channels included.
    fn row_length(&self) -> usize {
        self.width as usize * self.step
    }

    /// The values of `columns` in one row.
    fn row(&self, row: u32, columns: &Range<u32>) -> impl Iterator<Item = u8> {
        let start = row as usize * self.row_length();
        self.values[start..start + self.row_length()][self.bytes_of(columns)]
            .iter()
            .step_by(self.step)
            .copied()
    }

    /// Where the values of `columns` are in a row.
    fn bytes_of(&self, columns: &Range<u32>) -> Range<usize> {
        let end = columns.end as usize * self.step;
        (columns.start as usize * self.step + self.offset).min(end)..end
    }
}

/// An area in a plane's own pixels, as whole-pixel bounds clamped to the plane.
#[derive(Debug, Clone, Copy)]
struct PlaneBox {
    first_column: u32,
    end_column: u32,
    first_row: u32,
    end_row: u32,
}

impl PlaneBox {
    fn around(left: f32, top: f32, right: f32, bottom: f32, plane: &PlaneView<'_>) -> Self {
        let clamp_column = |value: f32| value.clamp(0.0, plane.width as f32) as u32;
        let clamp_row = |value: f32| value.clamp(0.0, plane.height as f32) as u32;
        Self {
            first_column: clamp_column(left.floor()),
            end_column: clamp_column(right.ceil()),
            first_row: clamp_row(top.floor()),
            end_row: clamp_row(bottom.ceil()),
        }
    }

    fn columns(&self) -> Range<u32> {
        self.first_column..self.end_column
    }

    fn width(&self) -> usize {
        self.end_column.saturating_sub(self.first_column) as usize
    }

    fn height(&self) -> usize {
        self.end_row.saturating_sub(self.first_row) as usize
    }
}

/// Where an effect shows: inside a shape, with soft edges.
struct Mask {
    /// The box around the shape, in the plane's pixels.
    area: PixelRegion,
    shape: BlurShape,
    /// Width of the soft transition at the edge (0 = hard edge).
    softness: f32,
}

impl Mask {
    /// How much of the effect shows at the centres of the pixels of a row, from
    /// `first_column` on: 1 inside, 0 outside, a ramp of `softness` pixels
    /// across the edge.
    fn read_row(&self, row: u32, first_column: u32, coverages: &mut [f32]) {
        let center_y = row as f32 + 0.5;
        let PixelRegion {
            left_in_pixels: left,
            top_in_pixels: top,
            width_in_pixels: width,
            height_in_pixels: height,
        } = self.area;
        let center_of = |column: usize| (first_column + column as u32) as f32 + 0.5;
        match self.shape {
            BlurShape::Rectangle => {
                for (column, coverage) in coverages.iter_mut().enumerate() {
                    let center_x = center_of(column);
                    let distance_inside = (center_x - left)
                        .min(left + width - center_x)
                        .min(center_y - top)
                        .min(top + height - center_y);
                    *coverage = self.coverage_at_distance(distance_inside);
                }
            }
            BlurShape::Ellipse => {
                let (radius_x, radius_y) = (width / 2.0, height / 2.0);
                let normalized_y = (center_y - (top + radius_y)) / radius_y;
                for (column, coverage) in coverages.iter_mut().enumerate() {
                    let normalized_x = (center_of(column) - (left + radius_x)) / radius_x;
                    let normalized_distance =
                        (normalized_x * normalized_x + normalized_y * normalized_y).sqrt();
                    *coverage = self
                        .coverage_at_distance((1.0 - normalized_distance) * radius_x.min(radius_y));
                }
            }
        }
    }

    fn coverage_at_distance(&self, distance_inside: f32) -> f32 {
        if self.softness <= 0.0 {
            return if distance_inside >= 0.0 { 1.0 } else { 0.0 };
        }
        (distance_inside / self.softness + 0.5).clamp(0.0, 1.0)
    }
}

/// Hides `region` in one plane. `scale` converts source pixels to plane pixels
/// (0.5 for the U and V planes of YUV 4:2:0).
fn hide_region_in_plane(
    plane: &mut PlaneView<'_>,
    region: &HiddenRegion,
    scale: f32,
    fill_value: u8,
) {
    let area = PixelRegion {
        left_in_pixels: region.area.left_in_pixels * scale,
        top_in_pixels: region.area.top_in_pixels * scale,
        width_in_pixels: region.area.width_in_pixels * scale,
        height_in_pixels: region.area.height_in_pixels * scale,
    };
    let softness = region.edge_softness_in_pixels * scale;
    let affected = PlaneBox::around(
        area.left_in_pixels - softness,
        area.top_in_pixels - softness,
        area.left_in_pixels + area.width_in_pixels + softness,
        area.top_in_pixels + area.height_in_pixels + softness,
        plane,
    );
    if affected.width() == 0 || affected.height() == 0 {
        return;
    }
    let mask = Mask {
        area,
        shape: region.shape,
        softness,
    };
    match region.style {
        BlurStyle::GaussianBlur { radius_in_pixels } => {
            let blurred = BlurredBox::of(plane, &affected, radius_in_pixels * scale);
            show_hidden_values(plane, &affected, &mask, |row, values| {
                blurred.read_row(row, values);
            });
        }
        BlurStyle::Pixelate {
            block_size_in_pixels,
        } => {
            let block_size = ((block_size_in_pixels as f32 * scale).round() as u32).max(1);
            let blocks = PixelBlocks::averaged(plane, &affected, &mask.area, block_size);
            show_hidden_values(plane, &affected, &mask, |row, values| {
                blocks.read_row(row, values);
            });
        }
        BlurStyle::SolidFill { .. } => {
            show_hidden_values(plane, &affected, &mask, |_, values| {
                values.fill(f32::from(fill_value));
            });
        }
    }
}

/// Replaces the pixels of `affected` by the hidden values, as much as `mask`
/// says. `read_hidden_row(row, values)` gives the hidden values of a row of the
/// plane, between the box's columns: whole numbers.
fn show_hidden_values(
    plane: &mut PlaneView<'_>,
    affected: &PlaneBox,
    mask: &Mask,
    read_hidden_row: impl Fn(u32, &mut [f32]),
) {
    let (row_length, step) = (plane.row_length(), plane.step);
    let bytes = plane.bytes_of(&affected.columns());
    let first_byte = affected.first_row as usize * row_length;
    let end_byte = affected.end_row as usize * row_length;
    let mut coverages = vec![0.0; affected.width()];
    let mut hidden_values = vec![0.0; affected.width()];
    for (row_bytes, row) in plane.values[first_byte..end_byte]
        .chunks_exact_mut(row_length)
        .zip(affected.first_row..)
    {
        mask.read_row(row, affected.first_column, &mut coverages);
        read_hidden_row(row, &mut hidden_values);
        let shown = coverages.iter().zip(&hidden_values);
        for (value, (&coverage, &hidden)) in
            row_bytes[bytes.clone()].iter_mut().step_by(step).zip(shown)
        {
            let original = f32::from(*value);
            // Where nothing shows, this is the original exactly.
            *value = rounded(original + (hidden - original) * coverage) as u8;
        }
    }
}

/// `value` rounded to the nearest whole number, halves away from zero, as
/// [`f32::round`] does, for the values of pixels (a little below 0 included,
/// where both end at 0 once stored). Processors without an instruction for
/// `round` call a function for each value; this, they compute on several at once.
fn rounded(value: f32) -> i32 {
    // Exact: a value has no more than 24 significant bits, and neither has what
    // is left of it without its whole part.
    let whole = value as i32;
    whole + i32::from(value - whole as f32 >= 0.5)
}

/// A box of a plane after a gaussian-like blur.
struct BlurredBox {
    blurred: BlurredPicture,
    /// Where the box starts in the blurred picture, which goes further on every
    /// side.
    first_column: usize,
    /// The plane's row at the blurred picture's first one.
    first_row: u32,
}

impl BlurredBox {
    /// Blurs `affected` with a `radius` in plane pixels. Pixels around the box
    /// (up to the radius) are read so the edges blur naturally.
    fn of(plane: &PlaneView<'_>, affected: &PlaneBox, radius: f32) -> Self {
        // Three box blurs of radius ≈ sigma give a gaussian of standard deviation sigma.
        let box_radius = ((radius / 2.0).round() as usize).max(1);
        let reach = (box_radius * BOX_BLUR_PASSES) as f32;
        let source = PlaneBox::around(
            affected.first_column as f32 - reach,
            affected.first_row as f32 - reach,
            affected.end_column as f32 + reach,
            affected.end_row as f32 + reach,
            plane,
        );
        let read_rows = |first_row: usize, rows: &mut [Lanes]| {
            let first_row = source.first_row + first_row as u32;
            let end_row = (first_row + LANES as u32).min(source.end_row);
            for (lane, row) in (first_row..end_row).enumerate() {
                for (values, value) in rows.iter_mut().zip(plane.row(row, &source.columns())) {
                    values[lane] = f32::from(value);
                }
            }
        };
        Self {
            blurred: box_blur(
                (source.width(), source.height()),
                box_radius,
                BOX_BLUR_PASSES,
                read_rows,
            ),
            first_column: (affected.first_column - source.first_column) as usize,
            first_row: source.first_row,
        }
    }

    /// The whole values of a row of the plane, between the box's columns.
    fn read_row(&self, row: u32, values: &mut [f32]) {
        self.blurred
            .read_row((row - self.first_row) as usize, self.first_column, values);
        for value in values {
            *value = rounded(*value).clamp(0, 255) as f32;
        }
    }
}

/// The squares of a pixelated box, each with its average.
struct PixelBlocks {
    /// The average of each block that touches the box, row after row.
    averages: Vec<f32>,
    blocks_per_row: usize,
    /// How many of the box's columns each block of a row covers.
    columns_covered: Vec<usize>,
    /// The rows of the plane where a row of blocks starts, and its end.
    row_starts: Vec<u32>,
}

/// The positions where the blocks between `start` and `end` start (`start`
/// itself first, wherever its block starts), then `end`. Blocks are
/// `block_size` long, one of them starting at `origin`.
fn block_bounds(start: u32, end: u32, origin: i64, block_size: u32) -> Vec<u32> {
    let block_size = i64::from(block_size);
    let first_block = (i64::from(start) - origin).div_euclid(block_size);
    let mut bounds = vec![start];
    bounds.extend(
        (first_block + 1..)
            .map(|block| origin + block * block_size)
            .take_while(|&position| position < i64::from(end))
            .map(|position| position as u32),
    );
    bounds.push(end);
    bounds
}

impl PixelBlocks {
    /// The blocks of `block_size` pixels (aligned on the area's top-left corner)
    /// covering `affected`. A block sticking out of the box is averaged whole,
    /// within the plane.
    fn averaged(
        plane: &PlaneView<'_>,
        affected: &PlaneBox,
        area: &PixelRegion,
        block_size: u32,
    ) -> Self {
        let origin_column = area.left_in_pixels.floor() as i64;
        let origin_row = area.top_in_pixels.floor() as i64;
        let column_bounds = block_bounds(
            affected.first_column,
            affected.end_column,
            origin_column,
            block_size,
        );
        let row_starts = block_bounds(affected.first_row, affected.end_row, origin_row, block_size);
        // The whole block a position of the box is in, within the plane.
        let block_around = |position: u32, origin: i64, limit: u32| {
            let size = i64::from(block_size);
            let start = origin + (i64::from(position) - origin).div_euclid(size) * size;
            let clamp = |position: i64| position.clamp(0, i64::from(limit)) as u32;
            clamp(start)..clamp(start + size)
        };
        let columns: Vec<Range<u32>> = column_bounds[..column_bounds.len() - 1]
            .iter()
            .map(|&column| block_around(column, origin_column, plane.width))
            .collect();
        let averages = row_starts[..row_starts.len() - 1]
            .iter()
            .flat_map(|&row| {
                let rows = block_around(row, origin_row, plane.height);
                averages_of_blocks(plane, &columns, rows)
            })
            .collect();
        Self {
            averages,
            blocks_per_row: columns.len(),
            columns_covered: column_bounds
                .windows(2)
                .map(|bounds| (bounds[1] - bounds[0]) as usize)
                .collect(),
            row_starts,
        }
    }

    /// The values of a row of the plane, between the box's columns.
    fn read_row(&self, row: u32, values: &mut [f32]) {
        let row_of_blocks = self.row_starts.partition_point(|&start| start <= row) - 1;
        let averages = &self.averages[row_of_blocks * self.blocks_per_row..];
        let mut values = values.iter_mut();
        for (&average, &column_count) in averages.iter().zip(&self.columns_covered) {
            for value in values.by_ref().take(column_count) {
                *value = average;
            }
        }
    }
}

/// The average of the blocks covering `columns`, all of them over `rows`.
fn averages_of_blocks(plane: &PlaneView<'_>, columns: &[Range<u32>], rows: Range<u32>) -> Vec<f32> {
    let mut totals = vec![0_u64; columns.len()];
    for row in rows.clone() {
        for (total, block_columns) in totals.iter_mut().zip(columns) {
            // A row of a block fits in 32 bits: planes are narrower than 2^24.
            let row_total: u32 = plane.row(row, block_columns).map(u32::from).sum();
            *total += u64::from(row_total);
        }
    }
    totals
        .into_iter()
        .zip(columns)
        .map(|(total, block_columns)| {
            let count = u64::from(block_columns.end - block_columns.start)
                * u64::from(rows.end - rows.start);
            // Rounded to the nearest value; an empty block (never happens) gives 0.
            let average = (total + count / 2).checked_div(count).unwrap_or(0) as u8;
            f32::from(average)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    /// A black and white checkerboard of 4-pixel squares.
    fn checkerboard(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            if (x / 4 + y / 4) % 2 == 0 {
                Rgba([255, 255, 255, 255])
            } else {
                Rgba([0, 0, 0, 255])
            }
        })
    }

    fn region(style: BlurStyle, shape: BlurShape) -> HiddenRegion {
        HiddenRegion {
            area: PixelRegion {
                left_in_pixels: 16.0,
                top_in_pixels: 16.0,
                width_in_pixels: 32.0,
                height_in_pixels: 32.0,
            },
            style,
            shape,
            edge_softness_in_pixels: 0.0,
        }
    }

    fn red_values(
        frame: &VideoFrame,
        columns: std::ops::Range<u32>,
        rows: std::ops::Range<u32>,
    ) -> Vec<u8> {
        let image = frame.to_rgba();
        rows.flat_map(|row| columns.clone().map(move |column| (column, row)))
            .map(|(column, row)| image.get_pixel(column, row)[0])
            .collect()
    }

    fn spread(values: &[u8]) -> u8 {
        values.iter().max().unwrap() - values.iter().min().unwrap()
    }

    #[test]
    fn a_blur_smooths_the_inside_and_leaves_the_outside_alone() {
        let original = VideoFrame::Rgba(checkerboard(64, 64));
        let hidden = hide_regions(
            &original,
            &[region(
                BlurStyle::GaussianBlur {
                    radius_in_pixels: 16.0,
                },
                BlurShape::Rectangle,
            )],
        );
        assert!(
            spread(&red_values(&hidden, 24..40, 24..40)) < 40,
            "the inside is smooth"
        );
        assert_eq!(
            red_values(&hidden, 0..12, 0..12),
            red_values(&original, 0..12, 0..12)
        );
    }

    #[test]
    fn pixelation_makes_uniform_blocks() {
        let original = VideoFrame::Rgba(RgbaImage::from_fn(64, 64, |x, y| {
            Rgba([(x * 4) as u8, (y * 4) as u8, 0, 255])
        }));
        let hidden = hide_regions(
            &original,
            &[region(
                BlurStyle::Pixelate {
                    block_size_in_pixels: 8,
                },
                BlurShape::Rectangle,
            )],
        );
        // The block from (16, 16) to (24, 24) has one colour.
        assert_eq!(spread(&red_values(&hidden, 16..24, 16..24)), 0);
        assert_ne!(
            red_values(&hidden, 16..17, 16..17),
            red_values(&hidden, 24..25, 16..17),
            "neighbouring blocks differ"
        );
    }

    #[test]
    fn a_solid_fill_on_yuv_uses_the_exact_colour() {
        let original = VideoFrame::Yuv420(YuvPicture::from_rgba(
            &checkerboard(64, 64),
            YuvColorSpace::BT709_LIMITED,
        ));
        let red_fill = BlurStyle::SolidFill {
            color: Color::from_rgb(255, 0, 0),
        };
        let hidden = hide_regions(&original, &[region(red_fill, BlurShape::Rectangle)]);
        let VideoFrame::Yuv420(picture) = &hidden else {
            panic!("YUV stays YUV");
        };
        assert_eq!(picture.y_plane()[32 * 64 + 32], 63);
        assert_eq!(picture.v_plane()[16 * 32 + 16], 240);
    }

    #[test]
    fn an_ellipse_leaves_the_corners_of_its_box_alone() {
        let original = VideoFrame::Rgba(checkerboard(64, 64));
        let black_fill = BlurStyle::SolidFill {
            color: Color::BLACK,
        };
        let hidden = hide_regions(&original, &[region(black_fill, BlurShape::Ellipse)]);
        assert_eq!(
            red_values(&hidden, 16..18, 16..18),
            red_values(&original, 16..18, 16..18),
            "corner untouched"
        );
        assert_eq!(
            red_values(&hidden, 32..33, 32..33),
            vec![0],
            "centre filled"
        );
    }

    #[test]
    fn soft_edges_blend_gradually() {
        let original = VideoFrame::Rgba(RgbaImage::from_pixel(64, 64, Rgba([255, 255, 255, 255])));
        let mut soft_region = region(
            BlurStyle::SolidFill {
                color: Color::BLACK,
            },
            BlurShape::Rectangle,
        );
        soft_region.edge_softness_in_pixels = 8.0;
        let hidden = hide_regions(&original, &[soft_region]);
        let across_the_edge = red_values(&hidden, 10..24, 32..33);
        assert!(
            across_the_edge.windows(2).all(|pair| pair[1] <= pair[0]),
            "{across_the_edge:?}"
        );
        assert!(
            across_the_edge
                .iter()
                .any(|&value| value > 20 && value < 235),
            "{across_the_edge:?}"
        );
    }

    #[test]
    fn regions_outside_the_picture_change_nothing() {
        let original = VideoFrame::Rgba(checkerboard(32, 32));
        let mut far_away = region(
            BlurStyle::GaussianBlur {
                radius_in_pixels: 10.0,
            },
            BlurShape::Ellipse,
        );
        far_away.area.left_in_pixels = 500.0;
        assert_eq!(hide_regions(&original, &[far_away]), original);
    }

    /// A repeatable sequence of numbers that look random.
    struct Dice(u64);

    impl Dice {
        fn throw(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, limit: u64) -> u32 {
            (self.throw() % limit) as u32
        }

        /// From `start` to `end`, with fractions of a pixel half of the time.
        fn between(&mut self, start: f32, end: f32) -> f32 {
            let value = start + (end - start) * (self.below(100_001) as f32 / 100_000.0);
            if self.below(2) == 0 {
                value.round()
            } else {
                value
            }
        }

        /// Noise, gradients or flat blocks, by turns.
        fn picture(&mut self, width: u32, height: u32) -> RgbaImage {
            let kind = self.below(3);
            RgbaImage::from_fn(width, height, |x, y| match kind {
                0 => Rgba(self.throw().to_le_bytes()[..4].try_into().unwrap()),
                1 => Rgba([(x * 3) as u8, (y * 5) as u8, (x + y) as u8, 255]),
                _ => Rgba([((x / 9 + y / 7) % 2 * 255) as u8, 255, 0, 200]),
            })
        }

        fn style(&mut self) -> BlurStyle {
            match self.below(5) {
                0 => BlurStyle::Pixelate {
                    block_size_in_pixels: 1 + self.below(40),
                },
                1 => BlurStyle::SolidFill {
                    color: Color::from_rgb(
                        self.below(256) as u8,
                        self.below(256) as u8,
                        self.below(256) as u8,
                    ),
                },
                _ => BlurStyle::GaussianBlur {
                    radius_in_pixels: self.between(0.0, 60.0),
                },
            }
        }

        /// A region somewhere in a picture, over its edges, or outside it.
        fn region(&mut self, width: u32, height: u32) -> HiddenRegion {
            let (width, height) = (width as f32, height as f32);
            HiddenRegion {
                area: PixelRegion {
                    left_in_pixels: self.between(-0.5 * width, 1.1 * width),
                    top_in_pixels: self.between(-0.5 * height, 1.1 * height),
                    width_in_pixels: self.between(0.0, 1.5 * width),
                    height_in_pixels: self.between(0.0, 1.5 * height),
                },
                style: self.style(),
                shape: if self.below(2) == 0 {
                    BlurShape::Rectangle
                } else {
                    BlurShape::Ellipse
                },
                edge_softness_in_pixels: if self.below(3) == 0 {
                    0.0
                } else {
                    self.between(0.0, 30.0)
                },
            }
        }
    }

    #[test]
    fn regions_are_hidden_exactly_as_one_pixel_at_a_time() {
        let mut dice = Dice(0x5EED_CAFE_F00D_1234);
        for trial in 0..400 {
            let (width, height) = (1 + dice.below(150), 1 + dice.below(110));
            let image = dice.picture(width, height);
            let picture = if trial % 3 == 0 {
                VideoFrame::Rgba(image)
            } else {
                VideoFrame::Yuv420(YuvPicture::from_rgba(&image, YuvColorSpace::BT709_LIMITED))
            };
            let regions: Vec<HiddenRegion> = (0..=trial % 3)
                .map(|_| dice.region(width, height))
                .collect();
            assert!(
                hide_regions(&picture, &regions)
                    == plain_reference::hide_regions(&picture, &regions),
                "trial {trial}: {width} × {height}, {regions:?}"
            );
        }
    }

    #[test]
    fn a_large_region_is_hidden_the_same_too() {
        let mut dice = Dice(42);
        let image = dice.picture(1_283, 721);
        let picture =
            VideoFrame::Yuv420(YuvPicture::from_rgba(&image, YuvColorSpace::BT709_LIMITED));
        for style in [
            BlurStyle::GaussianBlur {
                radius_in_pixels: 41.0,
            },
            BlurStyle::Pixelate {
                block_size_in_pixels: 23,
            },
        ] {
            let mut large = region(style, BlurShape::Ellipse);
            large.area = PixelRegion {
                left_in_pixels: 100.3,
                top_in_pixels: 41.7,
                width_in_pixels: 1_100.0,
                height_in_pixels: 640.0,
            };
            large.edge_softness_in_pixels = 12.0;
            let regions = [large];
            assert!(
                hide_regions(&picture, &regions)
                    == plain_reference::hide_regions(&picture, &regions),
                "{style:?}"
            );
        }
    }

    #[test]
    fn rounding_is_the_one_of_the_standard_library() {
        // Every quarter, and the closest values on both sides of each.
        for quarter in 0..=(256 * 4) {
            let value = quarter as f32 / 4.0;
            for value in [value.next_down().max(0.0), value, value.next_up()] {
                assert_eq!(rounded(value), value.round() as i32, "{value}");
            }
        }
        assert_eq!(rounded(-0.0), 0);
        assert_eq!(rounded(f32::NAN), 0, "as an undefined coverage was stored");
    }
}
