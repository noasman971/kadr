//! What titles and subtitles draw around their letters: outline, shadow,
//! glow and background box (decision record 0090).
//!
//! Everything works on a **coverage plane**: how much of each pixel the
//! letters cover, from 0 to 1, whatever their colour. Effects are computed
//! from it and painted under the letters, from the bottom: box, shadow, glow,
//! outline. The pictures are made on the CPU and drawn as layers, so the GPU
//! and CPU renderers show the same effects.
//!
//! - The **outline** (and the thickening of a synthesised bold) is the exact
//!   distance to the letters' ink (Felzenszwalb and Huttenlocher's distance
//!   transform), anti-aliased over one pixel.
//! - The **shadow** and the **glow** are the letters (with their outline)
//!   blurred by three box blurs, which together are within a few percent of a
//!   Gaussian and cost the same whatever the radius. The glow is brightened
//!   as if drawn several times (`1 − (1 − blurred)^n`), so it is strong near
//!   the letters and fades smoothly: never a hard halo.
//! - The **box** is a rounded rectangle, anti-aliased by its exact distance.

use image::{Rgba, RgbaImage};
use kadr_core::color::Color;

/// How much of each pixel of a picture something covers, from 0 to 1.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CoveragePlane {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) values: Vec<f32>,
}

impl CoveragePlane {
    /// Nothing covered.
    pub(crate) fn empty(width: u32, height: u32) -> Self {
        let (width, height) = (width as usize, height as usize);
        Self {
            width,
            height,
            values: vec![0.0; width * height],
        }
    }

    /// Adds `coverage` at a pixel, as if drawn over what is there; pixels
    /// outside the plane are ignored.
    pub(crate) fn add_at(&mut self, column: i32, row: i32, coverage: f32) {
        let (Ok(column), Ok(row)) = (usize::try_from(column), usize::try_from(row)) else {
            return;
        };
        if column >= self.width || row >= self.height || coverage <= 0.0 {
            return;
        }
        let value = &mut self.values[row * self.width + column];
        *value = 1.0 - (1.0 - *value) * (1.0 - coverage.min(1.0));
    }

    /// The coverage at a point between pixel centres (pixel centres are at
    /// whole coordinates here), interpolated; 0 outside the plane.
    fn sampled_at(&self, column: f32, row: f32) -> f32 {
        let (left, top) = (column.floor(), row.floor());
        let (right_weight, bottom_weight) = (column - left, row - top);
        let value_at = |x: f32, y: f32| {
            if x < 0.0 || y < 0.0 || x >= self.width as f32 || y >= self.height as f32 {
                0.0
            } else {
                self.values[y as usize * self.width + x as usize]
            }
        };
        let top_row =
            value_at(left, top) * (1.0 - right_weight) + value_at(left + 1.0, top) * right_weight;
        let bottom_row = value_at(left, top + 1.0) * (1.0 - right_weight)
            + value_at(left + 1.0, top + 1.0) * right_weight;
        top_row * (1.0 - bottom_weight) + bottom_row * bottom_weight
    }

    /// The coverage moved by a whole or fractional number of pixels.
    pub(crate) fn shifted_by(&self, offset_x: f32, offset_y: f32) -> Self {
        let mut values = Vec::with_capacity(self.values.len());
        for row in 0..self.height {
            for column in 0..self.width {
                values.push(self.sampled_at(column as f32 - offset_x, row as f32 - offset_y));
            }
        }
        Self { values, ..*self }
    }
}

/// The coverage of a line reaching `width_in_pixels` beyond the ink (pixels
/// covered at least halfway), with an anti-aliased edge, the letters included.
/// Also used to thicken letters for a synthesised bold.
pub(crate) fn outline_coverage(letters: &CoveragePlane, width_in_pixels: f32) -> CoveragePlane {
    let is_ink: Vec<bool> = letters.values.iter().map(|value| *value >= 0.5).collect();
    let squared_distances = squared_distances_to_ink(&is_ink, letters.width, letters.height);
    let values = letters
        .values
        .iter()
        .zip(squared_distances)
        .map(|(letter, squared_distance)| {
            let reach = (width_in_pixels + 0.5 - squared_distance.sqrt() as f32).clamp(0.0, 1.0);
            reach.max(*letter)
        })
        .collect();
    CoveragePlane { values, ..*letters }
}

/// The coverage blurred so that it fades out `reach_in_pixels` away: three box
/// blurs of a third of that reach each, horizontally then vertically.
pub(crate) fn blurred(coverage: &CoveragePlane, reach_in_pixels: f32) -> CoveragePlane {
    let box_radius = reach_in_pixels.max(0.0) / 3.0;
    if box_radius <= 0.0 {
        return coverage.clone();
    }
    let (width, height) = (coverage.width, coverage.height);
    let mut values = coverage.values.clone();
    let mut line = Vec::new();
    let mut blurred_line = Vec::new();
    for _ in 0..3 {
        for row in 0..height {
            line.clear();
            line.extend_from_slice(&values[row * width..(row + 1) * width]);
            box_blur_line(&line, box_radius, &mut blurred_line);
            values[row * width..(row + 1) * width].copy_from_slice(&blurred_line);
        }
        for column in 0..width {
            line.clear();
            line.extend((0..height).map(|row| values[row * width + column]));
            box_blur_line(&line, box_radius, &mut blurred_line);
            for (row, value) in blurred_line.iter().enumerate() {
                values[row * width + column] = *value;
            }
        }
    }
    CoveragePlane {
        values,
        ..*coverage
    }
}

/// The mean of `values` over a window of `radius` on each side (a fractional
/// radius weighs the two outermost values by its fraction), 0 outside.
fn box_blur_line(values: &[f32], radius: f32, result: &mut Vec<f32>) {
    let whole = radius.floor() as usize;
    let fraction = radius - radius.floor();
    let count = values.len();
    // prefix[i] is the sum of the first i values.
    let mut prefix = Vec::with_capacity(count + 1);
    prefix.push(0.0_f64);
    for value in values {
        let last = *prefix.last().unwrap_or(&0.0);
        prefix.push(last + f64::from(*value));
    }
    let value_at = |index: isize| {
        usize::try_from(index)
            .ok()
            .and_then(|index| values.get(index))
            .map_or(0.0, |value| f64::from(*value))
    };
    let normalisation = 2.0 * f64::from(radius) + 1.0;
    result.clear();
    for index in 0..count {
        let first = index.saturating_sub(whole);
        let last = (index + whole).min(count - 1);
        let inner = prefix[last + 1] - prefix[first];
        let outer_distance = whole as isize + 1;
        let outer =
            value_at(index as isize - outer_distance) + value_at(index as isize + outer_distance);
        result.push(((inner + f64::from(fraction) * outer) / normalisation) as f32);
    }
}

/// The glow's opacity from the blurred letters: as if the blur were drawn
/// [`GLOW_LAYERS_AT_FULL_STRENGTH`] times at full strength.
pub(crate) fn glow_coverage(blurred_letters: &CoveragePlane, strength: f32) -> CoveragePlane {
    let layer_count = GLOW_LAYERS_AT_FULL_STRENGTH * strength.clamp(0.0, 1.0);
    CoveragePlane {
        values: blurred_letters
            .values
            .iter()
            .map(|value| 1.0 - (1.0 - value.clamp(0.0, 1.0)).powf(layer_count))
            .collect(),
        ..*blurred_letters
    }
}

/// How many times the blurred letters are drawn for a glow at strength 1.
const GLOW_LAYERS_AT_FULL_STRENGTH: f32 = 6.0;

/// A box from `(left, top)` to `(right, bottom)`, with corners rounded to
/// `corner_radius`, anti-aliased by the distance of each pixel's centre to
/// its edge.
pub(crate) fn rounded_box_coverage(
    width: u32,
    height: u32,
    (left, top, right, bottom): (f32, f32, f32, f32),
    corner_radius: f32,
) -> CoveragePlane {
    let mut plane = CoveragePlane::empty(width, height);
    let half_width = ((right - left) / 2.0).max(0.0);
    let half_height = ((bottom - top) / 2.0).max(0.0);
    let radius = corner_radius.clamp(0.0, half_width.min(half_height));
    let (centre_x, centre_y) = ((left + right) / 2.0, (top + bottom) / 2.0);
    for row in 0..plane.height {
        for column in 0..plane.width {
            let distance_x = (column as f32 + 0.5 - centre_x).abs() - (half_width - radius);
            let distance_y = (row as f32 + 0.5 - centre_y).abs() - (half_height - radius);
            let outside = (distance_x.max(0.0).powi(2) + distance_y.max(0.0).powi(2)).sqrt();
            let inside = distance_x.max(distance_y).min(0.0);
            let signed_distance = outside + inside - radius;
            plane.values[row * plane.width + column] = (0.5 - signed_distance).clamp(0.0, 1.0);
        }
    }
    plane
}

/// Draws `color` where `coverage` says, over what `picture` already holds.
pub(crate) fn paint_over(picture: &mut RgbaImage, coverage: &CoveragePlane, color: Color) {
    for (pixel, value) in picture.pixels_mut().zip(&coverage.values) {
        let alpha = (f32::from(color.alpha) * value.clamp(0.0, 1.0)).round() as u8;
        if alpha > 0 {
            *pixel = over(Rgba([color.red, color.green, color.blue, alpha]), *pixel);
        }
    }
}

/// Draws `top` over `bottom`, pixel by pixel.
pub(crate) fn draw_picture_over(bottom: &mut RgbaImage, top: &RgbaImage) {
    for (destination, source) in bottom.pixels_mut().zip(top.pixels()) {
        *destination = over(*source, *destination);
    }
}

/// For every pixel, the squared distance to the nearest ink pixel (exact
/// Euclidean distance transform of Felzenszwalb and Huttenlocher, one pass per
/// column then one per row).
pub(crate) fn squared_distances_to_ink(is_ink: &[bool], width: usize, height: usize) -> Vec<f64> {
    /// Stands for "no ink on this line" (large but finite, so differences stay numbers).
    const FAR: f64 = 1e20;
    let mut distances: Vec<f64> = is_ink
        .iter()
        .map(|&ink| if ink { 0.0 } else { FAR })
        .collect();
    let longest_side = width.max(height);
    let mut line = vec![0.0; longest_side];
    let mut transformed = vec![0.0; longest_side];
    let mut parabola_vertices = vec![0_usize; longest_side];
    let mut boundaries = vec![0.0; longest_side + 1];
    for column in 0..width {
        for row in 0..height {
            line[row] = distances[row * width + column];
        }
        distance_transform_of_line(
            &line[..height],
            &mut transformed[..height],
            &mut parabola_vertices,
            &mut boundaries,
        );
        for row in 0..height {
            distances[row * width + column] = transformed[row];
        }
    }
    for row in 0..height {
        let row_values = &mut distances[row * width..(row + 1) * width];
        line[..width].copy_from_slice(row_values);
        distance_transform_of_line(
            &line[..width],
            &mut transformed[..width],
            &mut parabola_vertices,
            &mut boundaries,
        );
        row_values.copy_from_slice(&transformed[..width]);
    }
    distances
}

/// The 1D squared distance transform of `values` into `result`: the lower
/// envelope of the parabolas `(q − p)² + values[p]`.
fn distance_transform_of_line(
    values: &[f64],
    result: &mut [f64],
    parabola_vertices: &mut [usize],
    boundaries: &mut [f64],
) {
    let count = values.len();
    if count == 0 {
        return;
    }
    let intersection = |p: usize, q: usize| {
        let (p_float, q_float) = (p as f64, q as f64);
        ((values[q] + q_float * q_float) - (values[p] + p_float * p_float))
            / (2.0 * q_float - 2.0 * p_float)
    };
    let mut envelope_size = 0;
    parabola_vertices[0] = 0;
    boundaries[0] = f64::NEG_INFINITY;
    boundaries[1] = f64::INFINITY;
    for q in 1..count {
        let mut crossing = intersection(parabola_vertices[envelope_size], q);
        while crossing <= boundaries[envelope_size] && envelope_size > 0 {
            envelope_size -= 1;
            crossing = intersection(parabola_vertices[envelope_size], q);
        }
        envelope_size += 1;
        parabola_vertices[envelope_size] = q;
        boundaries[envelope_size] = crossing;
        boundaries[envelope_size + 1] = f64::INFINITY;
    }
    let mut segment = 0;
    for (q, value) in result.iter_mut().enumerate() {
        while boundaries[segment + 1] < q as f64 {
            segment += 1;
        }
        let vertex = parabola_vertices[segment];
        let offset = q as f64 - vertex as f64;
        *value = offset * offset + values[vertex];
    }
}

/// `source` drawn over `destination` (straight alpha).
pub(crate) fn over(source: Rgba<u8>, destination: Rgba<u8>) -> Rgba<u8> {
    let source_alpha = f32::from(source[3]) / 255.0;
    if source_alpha <= 0.0 {
        return destination;
    }
    let destination_alpha = f32::from(destination[3]) / 255.0;
    let result_alpha = source_alpha + destination_alpha * (1.0 - source_alpha);
    let mix = |source_channel: u8, destination_channel: u8| {
        let mixed = f32::from(source_channel) * source_alpha
            + f32::from(destination_channel) * destination_alpha * (1.0 - source_alpha);
        (mixed / result_alpha).round().clamp(0.0, 255.0) as u8
    };
    Rgba([
        mix(source[0], destination[0]),
        mix(source[1], destination[1]),
        mix(source[2], destination[2]),
        (result_alpha * 255.0).round() as u8,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plane_with_dot(width: u32, height: u32, column: usize, row: usize) -> CoveragePlane {
        let mut plane = CoveragePlane::empty(width, height);
        plane.values[row * plane.width + column] = 1.0;
        plane
    }

    #[test]
    fn distances_to_ink_are_exact() {
        // A single ink pixel in the middle of a 7 × 5 picture.
        let mut is_ink = vec![false; 35];
        is_ink[2 * 7 + 3] = true;
        let distances = squared_distances_to_ink(&is_ink, 7, 5);
        assert_eq!(distances[2 * 7 + 3], 0.0);
        assert_eq!(distances[0], 13.0, "3 across and 2 down");
        assert_eq!(distances[4 * 7 + 6], 13.0);
        assert_eq!(distances[2 * 7], 9.0);
    }

    #[test]
    fn a_blur_keeps_the_total_and_fades_out_at_its_reach() {
        let dot = plane_with_dot(61, 61, 30, 30);
        let soft = blurred(&dot, 12.0);
        let total: f32 = soft.values.iter().sum();
        assert!((total - 1.0).abs() < 1e-3, "{total}");
        let at = |column: usize, row: usize| soft.values[row * 61 + column];
        assert!(at(30, 30) > at(33, 30) && at(33, 30) > at(36, 30));
        assert_eq!(at(30 + 13, 30), 0.0, "nothing beyond the reach");
        assert!(at(30 + 11, 30) > 0.0);
        // Symmetric.
        assert!((at(25, 30) - at(35, 30)).abs() < 1e-6);
        assert!((at(30, 25) - at(30, 35)).abs() < 1e-6);
    }

    #[test]
    fn a_glow_is_soft_and_brighter_with_strength() {
        let mut bar = CoveragePlane::empty(81, 21);
        for column in 30..51 {
            bar.values[10 * 81 + column] = 1.0;
        }
        let soft = blurred(&bar, 9.0);
        let weak = glow_coverage(&soft, 0.2);
        let strong = glow_coverage(&soft, 1.0);
        let row_of = |plane: &CoveragePlane| -> Vec<f32> {
            (0..21).map(|row| plane.values[row * 81 + 40]).collect()
        };
        let (weak_column, strong_column) = (row_of(&weak), row_of(&strong));
        for row in 0..21 {
            assert!(strong_column[row] >= weak_column[row]);
        }
        // It fades row after row: no hard edge (no jump larger than a third).
        for pair in strong_column[..11].windows(2) {
            assert!(pair[1] >= pair[0], "{strong_column:?}");
            assert!(pair[1] - pair[0] < 0.34, "{strong_column:?}");
        }
        assert_eq!(glow_coverage(&soft, 0.0).values.iter().sum::<f32>(), 0.0);
    }

    #[test]
    fn a_rounded_box_has_soft_round_corners() {
        let plane = rounded_box_coverage(40, 30, (5.0, 5.0, 35.0, 25.0), 8.0);
        let at = |column: usize, row: usize| plane.values[row * 40 + column];
        assert_eq!(at(20, 15), 1.0);
        assert_eq!(at(2, 15), 0.0);
        assert_eq!(at(5, 5), 0.0, "the corner is cut");
        assert_eq!(at(20, 5), 1.0, "the top edge is straight");
        let square = rounded_box_coverage(40, 30, (5.0, 5.0, 35.0, 25.0), 0.0);
        assert_eq!(square.values[5 * 40 + 5], 1.0);
    }

    #[test]
    fn a_shift_moves_coverage_by_fractions_of_pixels() {
        let dot = plane_with_dot(10, 10, 4, 4);
        let moved = dot.shifted_by(2.0, 1.0);
        assert_eq!(moved.values[5 * 10 + 6], 1.0);
        let half = dot.shifted_by(0.5, 0.0);
        assert!((half.values[4 * 10 + 4] - 0.5).abs() < 1e-6);
        assert!((half.values[4 * 10 + 5] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn an_outline_reaches_its_width_with_a_soft_edge() {
        let dot = plane_with_dot(21, 21, 10, 10);
        let outlined = outline_coverage(&dot, 3.0);
        let at = |column: usize| outlined.values[10 * 21 + column];
        assert_eq!(at(10), 1.0);
        assert_eq!(at(13), 0.5, "the edge is half covered");
        assert_eq!(at(12), 1.0);
        assert_eq!(at(14), 0.0);
    }
}
