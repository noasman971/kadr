//! Grey-level images and image pyramids.
//!
//! The tracker only needs brightness: it reads a video's Y (luma) plane, usually
//! shrunk to about 640 pixels wide, which is plenty to follow a face and makes
//! the analysis several times faster. Values are `f32` from 0 to 255.
//!
//! Coordinates follow the convention of [`crate::geometry`]: pixel
//! `(column, row)` covers the square from `(column, row)` to
//! `(column + 1, row + 1)`.
//!
//! An [`ImagePyramid`] holds the image at full, half, quarter… size. A large
//! window is read from a smaller level, so that resampling it into the tracker's
//! small working window does not alias, and the optical flow follows large
//! motions from coarse to fine.

/// Weights of the four pixels averaged along each side when halving an image.
const HALVING_WEIGHTS: [f32; 4] = [1.0 / 8.0, 3.0 / 8.0, 3.0 / 8.0, 1.0 / 8.0];

/// A grey-level image. The default one has no pixel: it is there to be filled.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GreyImage {
    width: usize,
    height: usize,
    values: Vec<f32>,
}

impl GreyImage {
    /// Builds an image from 8-bit brightness values, row after row, `row_stride`
    /// bytes apart (`row_stride >= width`).
    ///
    /// Returns `None` if `luma` is too short or a side is zero.
    pub fn from_luma(width: usize, height: usize, row_stride: usize, luma: &[u8]) -> Option<Self> {
        Self::from_luma_shrunk(width, height, row_stride, luma, 1)
    }

    /// Builds an image `shrink_factor` times smaller than the 8-bit brightness
    /// values given, each pixel the average of a `shrink_factor × shrink_factor`
    /// block. Columns and rows left over at the right and bottom edges are
    /// ignored, so every coordinate is divided by exactly `shrink_factor`.
    ///
    /// Returns `None` if `luma` is too short, `shrink_factor` is zero, or the
    /// result would be empty.
    pub fn from_luma_shrunk(
        width: usize,
        height: usize,
        row_stride: usize,
        luma: &[u8],
        shrink_factor: usize,
    ) -> Option<Self> {
        let mut image = Self::default();
        image
            .refill_from_luma_shrunk(width, height, row_stride, luma, shrink_factor)
            .then_some(image)
    }

    /// [`Self::from_luma_shrunk`] in the memory of this image, whatever it
    /// showed: an analysis goes through thousands of images of the same size,
    /// and memory just given back costs more to get again than to fill (the
    /// system hands it out page by page).
    ///
    /// Returns `false`, leaving the image as it is, where `from_luma_shrunk`
    /// returns `None`.
    #[must_use]
    pub fn refill_from_luma_shrunk(
        &mut self,
        width: usize,
        height: usize,
        row_stride: usize,
        luma: &[u8],
        shrink_factor: usize,
    ) -> bool {
        let blocks = PixelBlocks {
            width,
            height,
            row_stride,
            luma,
            side: shrink_factor,
        };
        let Some((shrunk_width, shrunk_height)) = blocks.count_along_sides() else {
            return false;
        };
        let normalization = averaging_factor(shrink_factor);
        let values = self.cleared_for(shrunk_width, shrunk_height);
        blocks.for_each_row(|column_sums| {
            values.extend(
                column_sums
                    .chunks_exact(shrink_factor)
                    .map(|block| block.iter().sum::<u32>() as f32 * normalization),
            );
        });
        true
    }

    /// Makes this an image of `width × height` pixels whose values are still to
    /// be added, and returns them, empty, with room for every one.
    fn cleared_for(&mut self, width: usize, height: usize) -> &mut Vec<f32> {
        (self.width, self.height) = (width, height);
        self.values.clear();
        self.values.reserve_exact(width * height);
        &mut self.values
    }

    /// Builds an image from a function giving the value of pixel `(column, row)`.
    pub fn from_fn(width: usize, height: usize, value_at: impl Fn(usize, usize) -> f32) -> Self {
        let values = (0..height)
            .flat_map(|row| (0..width).map(move |column| (column, row)))
            .map(|(column, row)| value_at(column, row))
            .collect();
        Self {
            width,
            height,
            values,
        }
    }

    /// Width in pixels.
    pub fn width(&self) -> usize {
        self.width
    }

    /// Height in pixels.
    pub fn height(&self) -> usize {
        self.height
    }

    /// The value of one pixel.
    pub fn value(&self, column: usize, row: usize) -> f32 {
        self.values[row * self.width + column]
    }

    /// Every pixel's value, row after row.
    pub(crate) fn values(&self) -> &[f32] {
        &self.values
    }

    /// The value at any point, interpolated between the four nearest pixel
    /// centres. Points outside the image take the value of the nearest edge pixel.
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        let (left, weight_right) = pixel_before_and_weight_after(x, self.width);
        let (top, weight_bottom) = pixel_before_and_weight_after(y, self.height);
        let right = (left + 1).min(self.width - 1);
        let bottom = (top + 1).min(self.height - 1);
        let top_mix =
            self.value(left, top) * (1.0 - weight_right) + self.value(right, top) * weight_right;
        let bottom_mix = self.value(left, bottom) * (1.0 - weight_right)
            + self.value(right, bottom) * weight_right;
        top_mix * (1.0 - weight_bottom) + bottom_mix * weight_bottom
    }

    /// The values at every crossing of the columns at `x_positions` and the rows
    /// at `y_positions`, row after row: what [`Self::sample`] gives there, to the
    /// bit. Each position is looked up once.
    pub(crate) fn sample_crossings(
        &self,
        x_positions: impl Iterator<Item = f32>,
        y_positions: impl ExactSizeIterator<Item = f32>,
    ) -> Vec<f32> {
        let columns: Vec<(usize, usize, f32)> = x_positions
            .map(|x| {
                let (left, weight_right) = pixel_before_and_weight_after(x, self.width);
                (left, (left + 1).min(self.width - 1), weight_right)
            })
            .collect();
        let mut values = Vec::with_capacity(columns.len() * y_positions.len());
        for y in y_positions {
            let (top, weight_bottom) = pixel_before_and_weight_after(y, self.height);
            let (top_row, bottom_row) = (self.row(top), self.row((top + 1).min(self.height - 1)));
            values.extend(columns.iter().map(|&(left, right, weight_right)| {
                let top_mix = top_row[left] * (1.0 - weight_right) + top_row[right] * weight_right;
                let bottom_mix =
                    bottom_row[left] * (1.0 - weight_right) + bottom_row[right] * weight_right;
                top_mix * (1.0 - weight_bottom) + bottom_mix * weight_bottom
            }));
        }
        values
    }

    /// The pixels of one row.
    fn row(&self, row: usize) -> &[f32] {
        &self.values[row * self.width..(row + 1) * self.width]
    }

    /// Where `positions`, horizontal ones, fall between the columns of the image.
    pub(crate) fn columns_at<const COUNT: usize>(
        &self,
        positions: [f32; COUNT],
    ) -> AxisPositions<COUNT> {
        AxisPositions::new(positions, self.width)
    }

    /// Where `positions`, vertical ones, fall between the rows of the image.
    pub(crate) fn rows_at<const COUNT: usize>(
        &self,
        positions: [f32; COUNT],
    ) -> AxisPositions<COUNT> {
        AxisPositions::new(positions, self.height)
    }

    /// The values at every crossing of `rows` and `columns` (made for this image
    /// by [`Self::rows_at`] and [`Self::columns_at`]), row after row. Each one is
    /// exactly what [`Self::sample`] gives there, to the bit: the same
    /// operations, whose shared parts (the weights of a column, the pixels of a
    /// row mixed along it) are worked out once.
    pub(crate) fn sample_grid<const COLUMNS: usize, const ROWS: usize>(
        &self,
        columns: &AxisPositions<COLUMNS>,
        rows: &AxisPositions<ROWS>,
    ) -> [[f32; COLUMNS]; ROWS] {
        // The row under one line of points is usually the row above the next one.
        let mut lower_row = rows.before[0];
        let mut lower_mix = self.mixed_along_row(columns, lower_row);
        std::array::from_fn(|index| {
            let (top, bottom) = (rows.before[index], rows.after[index]);
            let top_mix = if top == lower_row {
                lower_mix
            } else {
                self.mixed_along_row(columns, top)
            };
            let bottom_mix = if bottom == top {
                top_mix
            } else {
                self.mixed_along_row(columns, bottom)
            };
            (lower_row, lower_mix) = (bottom, bottom_mix);
            let weight_bottom = rows.weights_after[index];
            std::array::from_fn(|column| {
                top_mix[column] * (1.0 - weight_bottom) + bottom_mix[column] * weight_bottom
            })
        })
    }

    /// The pixels of `row` mixed at each of `columns`, along the row only.
    fn mixed_along_row<const COUNT: usize>(
        &self,
        columns: &AxisPositions<COUNT>,
        row: usize,
    ) -> [f32; COUNT] {
        let pixels = self.row(row);
        let weights = &columns.weights_after;
        // Points a pixel apart, away from the edges: their pixels follow each
        // other in memory, which the compiler reads and mixes several at a time.
        if let Some(first) = columns.first_of_consecutive
            && let Some(lefts) = pixels[first..].first_chunk::<COUNT>()
            && let Some(rights) = pixels[first + 1..].first_chunk::<COUNT>()
        {
            return std::array::from_fn(|index| {
                lefts[index] * (1.0 - weights[index]) + rights[index] * weights[index]
            });
        }
        std::array::from_fn(|index| {
            pixels[columns.before[index]] * (1.0 - weights[index])
                + pixels[columns.after[index]] * weights[index]
        })
    }

    /// The horizontal and vertical brightness slopes at a point, per pixel
    /// (central differences).
    pub fn gradient(&self, x: f32, y: f32) -> (f32, f32) {
        (
            (self.sample(x + 1.0, y) - self.sample(x - 1.0, y)) / 2.0,
            (self.sample(x, y + 1.0) - self.sample(x, y - 1.0)) / 2.0,
        )
    }

    /// The image at half size. Each pixel is a weighted average of the 4 × 4
    /// pixels around its 2 × 2 block (weights 1, 3, 3, 1 along each side): a
    /// gentle blur that removes the details too fine for the smaller image, which
    /// would otherwise turn into false patterns (aliasing). An odd last column or
    /// row is dropped, so coordinates are halved exactly.
    ///
    /// Every tracked frame is halved several times: the passes read rows
    /// directly (a pixel at a time through a function took 2.4 ms per
    /// 640 × 360 frame), and the vertical one works on whole rows, which the
    /// compiler vectorises. Each pixel is still the same four products added
    /// in the same order.
    pub fn half_size(&self) -> GreyImage {
        let mut half = Self::default();
        self.write_half_size(&mut half, &mut Vec::new());
        half
    }

    /// Makes `half` this image at half size, in the memory it has.
    /// `horizontally` holds the rows halved along their length, on the way.
    fn write_half_size(&self, half: &mut GreyImage, horizontally: &mut Vec<f32>) {
        let (half_width, half_height) = ((self.width / 2).max(1), (self.height / 2).max(1));
        // Horizontal pass on every row, then vertical pass on the result.
        horizontally.clear();
        horizontally.reserve_exact(half_width * self.height);
        for row in self.values.chunks_exact(self.width) {
            push_halved_line(horizontally, row, half_width);
        }
        let line_at = |row: isize| {
            let row = row.clamp(0, self.height as isize - 1) as usize;
            &horizontally[row * half_width..(row + 1) * half_width]
        };
        let values = half.cleared_for(half_width, half_height);
        for half_row in 0..half_height {
            let top = 2 * half_row as isize;
            let lines = (
                line_at(top - 1),
                line_at(top),
                line_at(top + 1),
                line_at(top + 2),
            );
            values.extend(lines.0.iter().zip(lines.1).zip(lines.2).zip(lines.3).map(
                |(((&above, &upper), &lower), &below)| {
                    weighted_for_halving([above, upper, lower, below])
                },
            ));
        }
    }
}

/// What the sum of a block of `side × side` pixels is multiplied by to give their
/// average.
fn averaging_factor(side: usize) -> f32 {
    1.0 / (side * side) as f32
}

/// A plane of 8-bit brightness values, seen as blocks of `side × side` pixels.
/// Those left over at the right and bottom edges are in no block.
struct PixelBlocks<'a> {
    width: usize,
    height: usize,
    row_stride: usize,
    luma: &'a [u8],
    side: usize,
}

impl PixelBlocks<'_> {
    /// How many blocks there are along the width and the height; `None` when there
    /// is no whole block, or when the plane is shorter than it should be.
    fn count_along_sides(&self) -> Option<(usize, usize)> {
        let has_a_block = self.side > 0 && self.width >= self.side && self.height >= self.side;
        let is_whole = self.row_stride >= self.width
            && self.luma.len() >= self.row_stride * self.height.saturating_sub(1) + self.width;
        (has_a_block && is_whole).then(|| (self.width / self.side, self.height / self.side))
    }

    /// Gives `on_row` the sums of the columns of each row of blocks, in order: the
    /// sum of a block is that of its `side` columns.
    ///
    /// Whole rows of pixels are added first, then each block's columns: adding a
    /// row to another vectorises, where adding a few pixels per block did not (7 ms
    /// per 4K frame, a third of its decoding on a laptop).
    fn for_each_row(&self, mut on_row: impl FnMut(&[u32])) {
        let Some((blocks_across, blocks_down)) = self.count_along_sides() else {
            return;
        };
        let used_width = blocks_across * self.side;
        let mut column_sums = vec![0_u32; used_width];
        for block_row in 0..blocks_down {
            column_sums.fill(0);
            for row in block_row * self.side..(block_row + 1) * self.side {
                let start = row * self.row_stride;
                add_line(&mut column_sums, &self.luma[start..start + used_width]);
            }
            on_row(&column_sums);
        }
    }
}

/// A shrunk image in half the memory of a [`GreyImage`], for keeping many of them:
/// it holds the sum of each block of pixels, which fits 16 bits, instead of its
/// average. [`Self::write_into`] gives the same image back, to the bit.
///
/// The default one has no pixel: it is there to be filled.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CompactGreyImage(CompactPixels);

#[derive(Debug, Clone, PartialEq)]
enum CompactPixels {
    /// The sums of blocks of `side × side` pixels, row after row.
    BlockSums {
        width: usize,
        height: usize,
        side: usize,
        sums: Vec<u16>,
    },
    /// The image itself, when the blocks are too large for their sums to fit.
    Averages(GreyImage),
}

impl Default for CompactPixels {
    fn default() -> Self {
        Self::BlockSums {
            width: 0,
            height: 0,
            side: 1,
            sums: Vec::new(),
        }
    }
}

/// The sum of 16 × 16 pixels at their brightest (255) still fits 16 bits. Larger
/// blocks are for videos over 10,000 pixels wide.
const LARGEST_BLOCK_SIDE_WITH_COMPACT_SUMS: usize = 16;

impl CompactGreyImage {
    /// Makes this the image [`GreyImage::from_luma_shrunk`] would make, in the
    /// memory it has. Returns `false`, leaving it as it is, where that function
    /// returns `None`.
    #[must_use]
    pub fn refill_from_luma_shrunk(
        &mut self,
        width: usize,
        height: usize,
        row_stride: usize,
        luma: &[u8],
        shrink_factor: usize,
    ) -> bool {
        let blocks = PixelBlocks {
            width,
            height,
            row_stride,
            luma,
            side: shrink_factor,
        };
        let Some((shrunk_width, shrunk_height)) = blocks.count_along_sides() else {
            return false;
        };
        if shrink_factor > LARGEST_BLOCK_SIDE_WITH_COMPACT_SUMS {
            let mut image = GreyImage::default();
            let is_filled =
                image.refill_from_luma_shrunk(width, height, row_stride, luma, shrink_factor);
            self.0 = CompactPixels::Averages(image);
            return is_filled;
        }
        let mut sums = match std::mem::take(&mut self.0) {
            CompactPixels::BlockSums { sums, .. } => sums,
            CompactPixels::Averages(_) => Vec::new(),
        };
        sums.clear();
        sums.reserve_exact(shrunk_width * shrunk_height);
        blocks.for_each_row(|column_sums| {
            sums.extend(
                column_sums
                    .chunks_exact(shrink_factor)
                    .map(|block| block.iter().sum::<u32>() as u16),
            );
        });
        self.0 = CompactPixels::BlockSums {
            width: shrunk_width,
            height: shrunk_height,
            side: shrink_factor,
            sums,
        };
        true
    }

    /// Makes `image` this one, in the memory it has.
    pub fn write_into(&self, image: &mut GreyImage) {
        match &self.0 {
            CompactPixels::BlockSums {
                width,
                height,
                side,
                sums,
            } => {
                let normalization = averaging_factor(*side);
                image
                    .cleared_for(*width, *height)
                    .extend(sums.iter().map(|&sum| f32::from(sum) * normalization));
            }
            CompactPixels::Averages(averages) => image.clone_from(averages),
        }
    }

    /// The memory an image of `width × height` pixels takes when it was shrunk by
    /// `shrink_factor`, in bytes.
    pub fn size_in_bytes(width: usize, height: usize, shrink_factor: usize) -> usize {
        let bytes_per_pixel = if shrink_factor > LARGEST_BLOCK_SIDE_WITH_COMPACT_SUMS {
            size_of::<f32>()
        } else {
            size_of::<u16>()
        };
        width * height * bytes_per_pixel
    }
}

/// The last pixel whose centre is at or before `position` along a side of `side`
/// pixels, and how much the pixel after it weighs in the value there. Positions
/// before the first centre or after the last one are brought back to it.
fn pixel_before_and_weight_after(position: f32, side: usize) -> (usize, f32) {
    let from_first_centre = (position - 0.5).clamp(0.0, (side - 1) as f32);
    // Never negative: dropping the decimals rounds down, without the function
    // call `floor` needs on the oldest processors Kadr runs on. An image's side
    // fits an `i32`, whose conversions are the ones processors do the fastest.
    let pixel_before = from_first_centre as i32;
    (
        pixel_before as usize,
        from_first_centre - pixel_before as f32,
    )
}

/// Where `COUNT` positions along one side of an image fall between its pixels
/// (see [`GreyImage::sample_grid`]).
#[derive(Debug, Clone)]
pub(crate) struct AxisPositions<const COUNT: usize> {
    /// The pixel before each position.
    before: [usize; COUNT],
    /// The pixel after it (the same one at the image's last pixel).
    after: [usize; COUNT],
    /// How much the pixel after weighs in the value at the position.
    weights_after: [f32; COUNT],
    /// The first `before`, when each position's two pixels are one pixel further
    /// than the previous position's, with no edge pixel repeated.
    first_of_consecutive: Option<usize>,
}

impl<const COUNT: usize> AxisPositions<COUNT> {
    /// Where `positions` fall along a side of `side` pixels.
    fn new(positions: [f32; COUNT], side: usize) -> Self {
        let pixels_and_weights =
            positions.map(|position| pixel_before_and_weight_after(position, side));
        let before = pixels_and_weights.map(|(pixel_before, _)| pixel_before);
        let first = before[0];
        // Rounding can skip a pixel between two positions one pixel apart: each
        // one is checked.
        let are_consecutive = first + COUNT < side
            && before
                .iter()
                .enumerate()
                .all(|(index, &pixel)| pixel == first + index);
        Self {
            before,
            after: before.map(|pixel| (pixel + 1).min(side - 1)),
            weights_after: pixels_and_weights.map(|(_, weight)| weight),
            first_of_consecutive: are_consecutive.then_some(first),
        }
    }
}

/// Halves `row` horizontally into `half_width` values pushed onto `halved`
/// (see [`GreyImage::half_size`]): pixels past either end of the row repeat
/// its first or last one.
fn push_halved_line(halved: &mut Vec<f32>, row: &[f32], half_width: usize) {
    let last_column = row.len() as isize - 1;
    let clamped_at = |column: usize| {
        let left = 2 * column as isize;
        weighted_for_halving(std::array::from_fn(|index| {
            row[(left - 1 + index as isize).clamp(0, last_column) as usize]
        }))
    };
    // Half column `column` reads columns 2·column − 1 to 2·column + 2: all
    // inside the row from column 1 to `inside_end` (excluded).
    let inside_end = (row.len().saturating_sub(1) / 2).clamp(1, half_width);
    halved.push(clamped_at(0));
    let mut column = 1;
    while column + PIXELS_HALVED_AT_ONCE <= inside_end
        && let Some(pixels) = row[2 * column - 1..].first_chunk()
    {
        halved.extend(halved_group(pixels));
        column += PIXELS_HALVED_AT_ONCE;
    }
    halved.extend((column..half_width).map(clamped_at));
}

/// Pixels [`push_halved_line`] makes at once: a fixed count, so that the
/// compiler uses vector instructions.
const PIXELS_HALVED_AT_ONCE: usize = 8;

/// The [`PIXELS_HALVED_AT_ONCE`] pixels made from `pixels`, each from four of
/// them, two further than the one before. Pixels of even and odd rank are set
/// apart first: every product then takes neighbours from one of the two groups.
fn halved_group(pixels: &[f32; 2 * PIXELS_HALVED_AT_ONCE + 2]) -> [f32; PIXELS_HALVED_AT_ONCE] {
    let even: [f32; PIXELS_HALVED_AT_ONCE + 1] = std::array::from_fn(|index| pixels[2 * index]);
    let odd: [f32; PIXELS_HALVED_AT_ONCE + 1] = std::array::from_fn(|index| pixels[2 * index + 1]);
    std::array::from_fn(|index| {
        weighted_for_halving([even[index], odd[index], even[index + 1], odd[index + 1]])
    })
}

/// The weighted average of four pixels in a line, added in their order.
fn weighted_for_halving(pixels: [f32; 4]) -> f32 {
    let [first_weight, second_weight, third_weight, fourth_weight] = HALVING_WEIGHTS;
    first_weight * pixels[0]
        + second_weight * pixels[1]
        + third_weight * pixels[2]
        + fourth_weight * pixels[3]
}

/// An image at full, half, quarter… size.
#[derive(Debug, Clone)]
pub(crate) struct ImagePyramid {
    /// The image, then its smaller sizes: never empty.
    levels: Vec<GreyImage>,
    /// Working memory of the halving.
    rows_halved_horizontally: Vec<f32>,
}

impl ImagePyramid {
    /// Halves the image until its shorter side would drop below `smallest_side`.
    pub(crate) fn new(image: GreyImage, smallest_side: usize) -> Self {
        let mut pyramid = Self {
            levels: vec![image],
            rows_halved_horizontally: Vec::new(),
        };
        pyramid.write_smaller_levels(smallest_side);
        pyramid
    }

    /// Makes this the pyramid of another image, which `fill` writes over the
    /// full-size one, in the memory it has.
    ///
    /// # Errors
    ///
    /// `fill`'s: the pyramid then shows nothing in particular, and can be filled
    /// again.
    pub(crate) fn refill<Error>(
        &mut self,
        smallest_side: usize,
        fill: impl FnOnce(&mut GreyImage) -> Result<(), Error>,
    ) -> Result<(), Error> {
        fill(&mut self.levels[0])?;
        self.write_smaller_levels(smallest_side);
        Ok(())
    }

    /// Halves the full-size image until its shorter side would drop below
    /// `smallest_side`, over the smaller levels there are.
    fn write_smaller_levels(&mut self, smallest_side: usize) {
        let mut level_count = 1;
        loop {
            let last = &self.levels[level_count - 1];
            if last.width().min(last.height()) / 2 < smallest_side {
                break;
            }
            if self.levels.len() == level_count {
                self.levels.push(GreyImage::default());
            }
            let (larger, smaller) = self.levels.split_at_mut(level_count);
            larger[level_count - 1]
                .write_half_size(&mut smaller[0], &mut self.rows_halved_horizontally);
            level_count += 1;
        }
        self.levels.truncate(level_count);
    }

    /// Number of levels (1 = only the full-size image).
    pub(crate) fn level_count(&self) -> usize {
        self.levels.len()
    }

    /// The image at `level` (0 = full size), clamped to the smallest level.
    pub(crate) fn level(&self, level: usize) -> &GreyImage {
        &self.levels[self.clamped(level)]
    }

    /// How many full-size pixels one pixel of `level` spans (1, 2, 4…).
    pub(crate) fn scale_of_level(&self, level: usize) -> f32 {
        (1_u32 << self.clamped(level)) as f32
    }

    /// The smallest level that still has at least one pixel per `step_in_pixels`
    /// full-size pixels: sampling it every `step_in_pixels` skips no detail it holds.
    pub(crate) fn level_for_step(&self, step_in_pixels: f32) -> usize {
        if step_in_pixels < 2.0 {
            return 0;
        }
        self.clamped(step_in_pixels.log2().floor() as usize)
    }

    fn clamped(&self, level: usize) -> usize {
        level.min(self.levels.len() - 1)
    }
}

/// Pixels added at once by [`add_line`]: a fixed count, so that the compiler
/// turns each group into vector instructions.
const PIXELS_ADDED_AT_ONCE: usize = 16;

/// Adds each brightness value of `line` to the sum of its column.
fn add_line(column_sums: &mut [u32], line: &[u8]) {
    let (sum_groups, other_sums) = column_sums.as_chunks_mut::<PIXELS_ADDED_AT_ONCE>();
    let (value_groups, other_values) = line.as_chunks::<PIXELS_ADDED_AT_ONCE>();
    for (sums, values) in sum_groups.iter_mut().zip(value_groups) {
        for (sum, &value) in sums.iter_mut().zip(values) {
            *sum += u32::from(value);
        }
    }
    for (sum, &value) in other_sums.iter_mut().zip(other_values) {
        *sum += u32::from(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luma_rows_are_read_without_their_padding() {
        let luma = [1, 2, 99, 3, 4, 99];
        let image = GreyImage::from_luma(2, 2, 3, &luma).unwrap();
        assert_eq!(image.value(1, 1), 4.0);
        assert!(GreyImage::from_luma(4, 2, 3, &luma).is_none());
    }

    #[test]
    fn shrinking_averages_blocks_and_drops_leftovers() {
        // 5 × 2 pixels, shrunk by 2: one row of two blocks, the fifth column dropped.
        let luma = [0, 2, 10, 10, 200, 4, 6, 20, 20, 200];
        let image = GreyImage::from_luma_shrunk(5, 2, 5, &luma, 2).unwrap();
        assert_eq!((image.width(), image.height()), (2, 1));
        assert_eq!((image.value(0, 0), image.value(1, 0)), (3.0, 15.0));
        assert!(GreyImage::from_luma_shrunk(5, 2, 5, &luma, 0).is_none());
        assert!(GreyImage::from_luma_shrunk(5, 2, 5, &luma, 3).is_none());
    }

    #[test]
    fn shrinking_gives_every_block_its_exact_average() {
        // Padded rows, sides that are not multiples of the factor, and values
        // up to 255, against a block-by-block average.
        let (width, height, row_stride) = (47, 29, 53);
        let luma: Vec<u8> = (0..row_stride * height)
            .map(|index| ((index * 7919 + index / 13) % 256) as u8)
            .collect();
        for shrink_factor in [1, 2, 3, 6, 7] {
            let image =
                GreyImage::from_luma_shrunk(width, height, row_stride, &luma, shrink_factor)
                    .unwrap();
            for row in 0..height / shrink_factor {
                for column in 0..width / shrink_factor {
                    let block_sum: u32 = (0..shrink_factor * shrink_factor)
                        .map(|index| {
                            let y = row * shrink_factor + index / shrink_factor;
                            let x = column * shrink_factor + index % shrink_factor;
                            u32::from(luma[y * row_stride + x])
                        })
                        .sum();
                    let expected =
                        block_sum as f32 * (1.0 / (shrink_factor * shrink_factor) as f32);
                    assert_eq!(image.value(column, row), expected);
                }
            }
        }
    }

    #[test]
    fn halving_gives_each_pixel_its_weighted_average_exactly() {
        // Against the definition, pixel by pixel, edges included: odd and even
        // sides, and images too small for any pixel to be away from an edge.
        let reference_half = |image: &GreyImage| {
            let clamped = |column: isize, row: isize| {
                image.value(
                    column.clamp(0, image.width() as isize - 1) as usize,
                    row.clamp(0, image.height() as isize - 1) as usize,
                )
            };
            let horizontally =
                GreyImage::from_fn((image.width() / 2).max(1), image.height(), |column, row| {
                    HALVING_WEIGHTS
                        .iter()
                        .zip(-1..)
                        .map(|(weight, offset)| {
                            weight * clamped(2 * column as isize + offset, row as isize)
                        })
                        .sum()
                });
            GreyImage::from_fn(
                horizontally.width(),
                (image.height() / 2).max(1),
                |column, row| {
                    HALVING_WEIGHTS
                        .iter()
                        .zip(-1..)
                        .map(|(weight, offset)| {
                            let row = (2 * row as isize + offset)
                                .clamp(0, horizontally.height() as isize - 1);
                            weight * horizontally.value(column, row as usize)
                        })
                        .sum()
                },
            )
        };
        for (width, height) in [
            (640, 9),
            (51, 4),
            (37, 22),
            (64, 36),
            (5, 5),
            (4, 3),
            (2, 2),
            (1, 1),
            (3, 7),
        ] {
            let image = GreyImage::from_fn(width, height, |column, row| {
                ((column * 37 + row * 101) % 251) as f32 + 0.25
            });
            assert_eq!(
                image.half_size(),
                reference_half(&image),
                "{width} × {height}"
            );
        }
    }

    #[test]
    fn sampling_interpolates_between_pixel_centres_and_clamps() {
        let image = GreyImage::from_fn(2, 1, |column, _| if column == 0 { 0.0 } else { 100.0 });
        assert_eq!(image.sample(0.5, 0.5), 0.0, "centre of the first pixel");
        assert_eq!(image.sample(0.75, 0.5), 25.0);
        assert_eq!(image.sample(-5.0, 3.0), 0.0);
        assert_eq!(image.gradient(1.0, 0.5).0, 50.0);
    }

    #[test]
    fn a_grid_of_points_gives_the_same_values_as_each_point_alone() {
        const COUNT: usize = 5;
        // `sample` against its definition too: the pixel before a point is the
        // largest whole number under it.
        let defined_sample = |image: &GreyImage, x: f32, y: f32| {
            let column = (x - 0.5).clamp(0.0, (image.width() - 1) as f32);
            let row = (y - 0.5).clamp(0.0, (image.height() - 1) as f32);
            let (weight_right, weight_bottom) = (column - column.floor(), row - row.floor());
            let (left, top) = (column.floor() as usize, row.floor() as usize);
            let right = (left + 1).min(image.width() - 1);
            let bottom = (top + 1).min(image.height() - 1);
            let mixed_along = |row: usize| {
                image.value(left, row) * (1.0 - weight_right)
                    + image.value(right, row) * weight_right
            };
            mixed_along(top) * (1.0 - weight_bottom) + mixed_along(bottom) * weight_bottom
        };
        for (width, height) in [(1, 1), (4, 3), (6, 7), (640, 40)] {
            let image = GreyImage::from_fn(width, height, |column, row| {
                ((column * 37 + row * 101) % 251) as f32 + 0.3
            });
            // Inside, across each edge, far outside, upwards and by other steps
            // than a pixel, and just under whole numbers, where rounding makes
            // neighbouring points skip a pixel.
            for start in [
                -9.0_f32,
                -0.5,
                0.5,
                1.37,
                2.999_999_8,
                511.499_97,
                634.7,
                900.0,
            ] {
                for step in [1.0_f32, 0.6, 2.5, -1.0] {
                    let positions = |start: f32| -> [f32; COUNT] {
                        std::array::from_fn(|index| start + index as f32 * step)
                    };
                    let (xs, ys) = (positions(start), positions(start * 0.05 + 0.2));
                    let grid = image.sample_grid(&image.columns_at(xs), &image.rows_at(ys));
                    for (y, row) in ys.into_iter().zip(grid) {
                        for (x, value) in xs.into_iter().zip(row) {
                            let expected = defined_sample(&image, x, y).to_bits();
                            assert_eq!(value.to_bits(), expected, "({x}, {y})");
                            assert_eq!(image.sample(x, y).to_bits(), expected, "({x}, {y})");
                        }
                    }
                }
            }
        }
        // A position that is not a number stays one, without a panic.
        let image = GreyImage::from_fn(6, 4, |_, _| 3.0);
        assert!(image.sample(f32::NAN, 1.0).is_nan());
        let nowhere = image.sample_grid(&image.columns_at([f32::NAN]), &image.rows_at([1.0]));
        assert!(nowhere[0][0].is_nan());
    }

    #[test]
    fn a_pyramid_halves_until_the_smallest_side() {
        let image = GreyImage::from_fn(320, 240, |column, row| (column + row) as f32);
        let pyramid = ImagePyramid::new(image, 32);
        // 240 → 120 → 60 → stop (30 < 32).
        assert_eq!(pyramid.level_count(), 3);
        assert_eq!(pyramid.level(2).width(), 80);
        assert_eq!(
            pyramid.level(9).width(),
            80,
            "clamped to the smallest level"
        );
        assert_eq!(pyramid.scale_of_level(9), 4.0);
        assert_eq!(pyramid.level_for_step(1.5), 0);
        assert_eq!(pyramid.level_for_step(3.0), 1);
        assert_eq!(pyramid.level_for_step(100.0), 2);
    }

    #[test]
    fn a_pyramid_filled_again_is_the_one_of_the_new_image() {
        let image = |width: usize, height: usize, seed: usize| {
            GreyImage::from_fn(width, height, |column, row| {
                ((column * 37 + row * 101 + seed) % 251) as f32
            })
        };
        let mut pyramid = ImagePyramid::new(image(160, 120, 1), 16);
        // The same size, a larger one, a smaller one, and one too small to halve.
        for (width, height) in [(160, 120), (320, 240), (90, 70), (20, 20)] {
            let new_image = image(width, height, 7);
            pyramid
                .refill(16, |full_size| {
                    *full_size = new_image.clone();
                    Ok::<(), ()>(())
                })
                .unwrap();
            let expected = ImagePyramid::new(new_image, 16);
            assert_eq!(pyramid.levels, expected.levels, "{width} × {height}");
        }
        assert_eq!(pyramid.refill(16, |_| Err("unreadable")), Err("unreadable"));
    }

    #[test]
    fn an_image_is_refilled_with_another_frame_or_left_alone() {
        let luma: Vec<u8> = (0..96).map(|index| (index * 5 % 256) as u8).collect();
        let mut image = GreyImage::from_luma(12, 8, 12, &luma).unwrap();
        assert!(image.refill_from_luma_shrunk(10, 8, 12, &luma, 2));
        assert_eq!(
            Some(&image),
            GreyImage::from_luma_shrunk(10, 8, 12, &luma, 2).as_ref()
        );
        let before = image.clone();
        assert!(
            !image.refill_from_luma_shrunk(12, 9, 12, &luma, 2),
            "too short"
        );
        assert!(!image.refill_from_luma_shrunk(12, 8, 12, &luma, 0));
        assert_eq!(image, before);
    }

    #[test]
    fn a_compact_image_gives_the_same_image_back_to_the_bit() {
        let mut compact = CompactGreyImage::default();
        let mut image = GreyImage::default();
        compact.write_into(&mut image);
        assert_eq!((image.width(), image.height()), (0, 0));
        // The brightest pixels fill the 16 bits at the largest side they are used
        // for; a larger side keeps the averages. The memory goes from one to the
        // other.
        for shrink_factor in [1, 3, 16, 17, 2] {
            for darkest in [0, 255] {
                let (width, height, row_stride) = (53, 40, 60);
                let luma: Vec<u8> = (0..row_stride * height)
                    .map(|index| (index * 7919 % 256) as u8 | darkest)
                    .collect();
                assert!(compact.refill_from_luma_shrunk(
                    width,
                    height,
                    row_stride,
                    &luma,
                    shrink_factor
                ));
                compact.write_into(&mut image);
                let expected =
                    GreyImage::from_luma_shrunk(width, height, row_stride, &luma, shrink_factor);
                assert_eq!(Some(&image), expected.as_ref(), "{shrink_factor}");
            }
        }
        let before = compact.clone();
        assert!(!compact.refill_from_luma_shrunk(53, 40, 53, &[0; 100], 2));
        assert_eq!(compact, before);
        assert_eq!(CompactGreyImage::size_in_bytes(640, 360, 6), 460_800);
        assert_eq!(CompactGreyImage::size_in_bytes(640, 360, 17), 921_600);
    }

    #[test]
    fn halving_keeps_flat_images_flat_and_removes_fine_stripes() {
        let flat = GreyImage::from_fn(9, 7, |_, _| 42.0).half_size();
        assert_eq!((flat.width(), flat.height()), (4, 3));
        assert!((0..4).all(|column| (flat.value(column, 1) - 42.0).abs() < 1e-4));
        // Stripes one pixel wide cannot be shown at half size: they become grey.
        let stripes = GreyImage::from_fn(
            16,
            16,
            |column, _| if column % 2 == 0 { 0.0 } else { 200.0 },
        );
        let halved = stripes.half_size();
        assert!((halved.value(3, 3) - 100.0).abs() < 1e-3);
    }

    #[test]
    fn every_level_shows_the_same_point_at_the_same_coordinates() {
        // A brightness ramp: every level must agree on the value at a given point
        // (away from the borders, where the halving blur sees clamped pixels).
        let image = GreyImage::from_fn(128, 128, |column, row| (column * 3 + row) as f32);
        let pyramid = ImagePyramid::new(image, 8);
        for (x, y) in [(40.0, 50.0), (63.5, 47.25), (80.0, 70.0)] {
            let full_size = pyramid.level(0).sample(x, y);
            for level in 1..pyramid.level_count() {
                let scale = pyramid.scale_of_level(level);
                let at_level = pyramid.level(level).sample(x / scale, y / scale);
                assert!(
                    (at_level - full_size).abs() < 1e-3,
                    "level {level} at ({x}, {y})"
                );
            }
        }
    }
}
