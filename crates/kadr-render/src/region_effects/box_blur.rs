//! Three box blurs in a row, several lines at a time.
//!
//! A box blur along a line keeps a running sum: each value depends on the one
//! before it, so the processor cannot compute a line's values together. Lines
//! are independent of each other, though: they are taken [`LANES`] at a time,
//! side by side in memory, which lets the compiler compute them together. Each
//! pass writes its lines in the same layout, and the next pass, across them,
//! gathers its own lines from there.
//!
//! The sums are the ones of a plain loop over one line at a time, in the same
//! order: the result is the same to the bit (`plain_reference.rs` keeps that
//! loop, for the tests).

/// How many lines are blurred together.
pub(super) const LANES: usize = 8;

/// One value of each of [`LANES`] neighbouring lines.
pub(super) type Lanes = [f32; LANES];

/// A grid of values, stored as groups of [`LANES`] neighbouring lines: a
/// group's values at the first position of its lines, then at the second…
struct LineGroups {
    values: Vec<Lanes>,
    line_length: usize,
}

impl LineGroups {
    fn new(line_count: usize, line_length: usize) -> Self {
        Self {
            values: vec![[0.0; LANES]; line_count.div_ceil(LANES) * line_length],
            line_length,
        }
    }

    /// Reads into `lines` the [`LANES`] lines that cross these, from the one at
    /// `first_position` on: the values at that position of every line, and at the
    /// positions after it. Lines past the last position stay as they are.
    fn read_crossing_lines(&self, first_position: usize, lines: &mut [Lanes]) {
        let end_position = (first_position + LANES).min(self.line_length);
        let groups = self.values.chunks_exact(self.line_length);
        for (tile, group) in lines.chunks_mut(LANES).zip(groups) {
            for (lane, values) in group[first_position..end_position].iter().enumerate() {
                for (line_values, &value) in tile.iter_mut().zip(values) {
                    line_values[lane] = value;
                }
            }
        }
    }
}

/// Blurs a `width × height` picture with `pass_count` box blurs of `radius`,
/// each along the rows, then along the columns. `read_rows(first row, rows)`
/// gives the picture's rows, [`LANES`] at a time (fewer at the end).
pub(super) fn box_blur(
    (width, height): (usize, usize),
    radius: usize,
    pass_count: usize,
    read_rows: impl Fn(usize, &mut [Lanes]),
) -> BlurredPicture {
    let mut rows = LineGroups::new(height, width);
    let mut columns = LineGroups::new(width, height);
    for pass in 0..pass_count {
        blur_lines(&mut rows, radius, |first_row, lines| {
            if pass == 0 {
                read_rows(first_row, lines);
            } else {
                columns.read_crossing_lines(first_row, lines);
            }
        });
        blur_lines(&mut columns, radius, |first_column, lines| {
            rows.read_crossing_lines(first_column, lines);
        });
    }
    BlurredPicture { columns }
}

/// The result of [`box_blur`].
pub(super) struct BlurredPicture {
    columns: LineGroups,
}

impl BlurredPicture {
    /// The blurred values of a row, from `first_column` on.
    pub(super) fn read_row(&self, row: usize, first_column: usize, values: &mut [f32]) {
        let line_length = self.columns.line_length;
        // The groups of columns, from the one `first_column` is in.
        let groups = self
            .columns
            .values
            .chunks_exact(line_length)
            .skip(first_column / LANES);
        let row_values = groups.flat_map(|columns| columns[row]);
        for (value, blurred) in values.iter_mut().zip(row_values.skip(first_column % LANES)) {
            *value = blurred;
        }
    }
}

/// Fills `blurred` with the box blur of the lines `read_lines(first line, lines)`
/// gives, a group at a time.
fn blur_lines(blurred: &mut LineGroups, radius: usize, read_lines: impl Fn(usize, &mut [Lanes])) {
    let line_length = blurred.line_length;
    let mut lines = vec![[0.0; LANES]; line_length];
    let groups = blurred.values.chunks_exact_mut(line_length);
    for (group, blurred_lines) in groups.enumerate() {
        read_lines(group * LANES, &mut lines);
        box_blur_lines(&lines, radius, blurred_lines);
    }
}

/// Each line averaged over a sliding window of `2 × radius + 1` values (its ends
/// repeat its first and last value).
fn box_blur_lines(lines: &[Lanes], radius: usize, blurred: &mut [Lanes]) {
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
        return;
    };
    let window_length = (2 * radius + 1) as f32;
    // The window of the first value: `radius` repeats of it, itself, and the
    // `radius` values after it.
    let mut window_sums = *first;
    for _ in 0..radius {
        add(&mut window_sums, first);
    }
    for position in 1..=radius {
        add(&mut window_sums, lines.get(position).unwrap_or(last));
    }
    for (position, averages) in blurred.iter_mut().enumerate() {
        let leaving = &lines[position.saturating_sub(radius)];
        let entering = lines.get(position + radius + 1).unwrap_or(last);
        for lane in 0..LANES {
            averages[lane] = window_sums[lane] / window_length;
            window_sums[lane] += entering[lane] - leaving[lane];
        }
    }
}

fn add(sums: &mut Lanes, values: &Lanes) {
    for (sum, value) in sums.iter_mut().zip(values) {
        *sum += value;
    }
}
