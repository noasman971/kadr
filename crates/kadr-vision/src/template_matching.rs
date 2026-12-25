//! Recognising the region by its appearance: to find it again when it is lost,
//! and to keep the tracker from drifting away from the selection.
//!
//! The tracker keeps small pictures of the region: an [`AppearanceTemplate`] of
//! the user's selection, and one taken recently while tracking was sure. To
//! compare one with a frame, it slides the picture over an area and measures the
//! normalised cross-correlation (NCC) at every offset:
//!
//! `NCC = Σ (T − T̄)(P − P̄) / (‖T − T̄‖ · ‖P − P̄‖)`
//!
//! where `T` is the template and `P` the patch of the frame under it. NCC goes from
//! −1 to 1 and ignores brightness and contrast changes: 1 means the same picture.
//!
//! - **Lost region** ([`AppearanceTemplate::search`]): when the correlation filter
//!   loses the region (a hand in front of the face, a person walking past), both
//!   pictures are searched over a wide area around the last known position, in one
//!   go ([`AppearanceTemplate::search_for_either`]). The best offset is only a
//!   candidate: the tracker confirms it with the correlation filter before saying
//!   the region is found.
//! - **Anchor** ([`AppearanceTemplate::best_match_near`]): on every frame the
//!   filter is sure of, the selection's picture is searched a few cells around
//!   the answer, at three sizes, and refined between cells. The filter keeps
//!   learning the region's appearance, so its small errors add up; the
//!   selection's picture never changes, so it cannot drift.
//!
//! Reference: J. P. Lewis, "Fast Normalized Cross-Correlation", Vision Interface 1995.
//!
//! The template is coarse on purpose ([`TEMPLATE_LONGER_SIDE_IN_CELLS`] cells
//! along the longer side): it tolerates small changes of pose, and searching a
//! wide area stays cheap.

use crate::correlation_filter::parabolic_peak_offset;
use crate::geometry::{Point, Region};
use crate::grey_image::{GreyImage, ImagePyramid};

/// Cells along the template's longer side.
const TEMPLATE_LONGER_SIDE_IN_CELLS: usize = 16;

/// Fewest cells along the template's shorter side (for very elongated regions).
const TEMPLATE_MINIMUM_SIDE_IN_CELLS: usize = 4;

/// Largest search radius, in cells: three times the template's longer side.
const MAXIMUM_SEARCH_RADIUS_IN_CELLS: usize = 3 * TEMPLATE_LONGER_SIDE_IN_CELLS;

/// Below this spread of brightness, a patch is uniform and cannot match anything.
const MINIMUM_PATCH_SPREAD: f32 = 1.0;

/// Neighbouring offsets of a row whose similarities are computed together.
/// Each offset's sums are added in the same order as alone, so the answers do
/// not change; but the processor works on several sums at once instead of
/// waiting for each addition, and the compiler uses vector instructions. The
/// wide search of a lost region became several times faster.
const OFFSETS_COMPUTED_TOGETHER: usize = 8;

/// A coarse picture of the region, zero-mean and of unit norm.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AppearanceTemplate {
    width_in_cells: usize,
    height_in_cells: usize,
    values: Vec<f32>,
}

/// The best place found for a template.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct AppearanceMatch {
    /// Where the region's centre would be.
    pub(crate) center: Point,
    /// Normalised cross-correlation, from −1 to 1.
    pub(crate) similarity: f32,
}

/// The best place found for a template close to a region.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NearbyMatch {
    /// The region, moved and resized to where the template matches best.
    pub(crate) region: Region,
    /// Normalised cross-correlation there, from −1 to 1.
    pub(crate) similarity: f32,
}

/// The similarities of a template at every offset of a square around a region.
#[derive(Debug, Clone)]
struct SimilarityGrid {
    /// Offsets along each side (an odd number: the region's centre is the middle).
    side: usize,
    /// Row after row; −1 where the patch is uniform.
    similarities: Vec<f32>,
    best_index: usize,
    best_similarity: f32,
}

impl SimilarityGrid {
    /// The best offset from the middle, in cells, refined between cells.
    fn refined_best_offset_in_cells(&self) -> (f32, f32) {
        let (row, column) = (self.best_index / self.side, self.best_index % self.side);
        let at = |row: usize, column: usize| self.similarities[row * self.side + column];
        let refined = |position: usize, before: Option<f32>, after: Option<f32>| {
            let offset = match (before, after) {
                (Some(before), Some(after)) => {
                    parabolic_peak_offset(before, self.best_similarity, after)
                }
                _ => 0.0,
            };
            position as f32 + offset - (self.side / 2) as f32
        };
        let last = self.side - 1;
        (
            refined(
                column,
                (column > 0).then(|| at(row, column - 1)),
                (column < last).then(|| at(row, column + 1)),
            ),
            refined(
                row,
                (row > 0).then(|| at(row - 1, column)),
                (row < last).then(|| at(row + 1, column)),
            ),
        )
    }
}

/// The scale factor between the best one and its neighbours, from a parabola
/// through their best similarities (on a logarithmic scale, since scale steps
/// multiply).
fn refined_scale_factor(
    per_scale: &[Option<SimilarityGrid>],
    scale_factors: &[f32],
    best_index: usize,
) -> f32 {
    let best = scale_factors[best_index];
    let similarity_of = |index: usize| {
        per_scale
            .get(index)
            .and_then(Option::as_ref)
            .map(|grid| grid.best_similarity)
    };
    let Some(before_index) = best_index.checked_sub(1) else {
        return best;
    };
    let after_index = best_index + 1;
    let (Some(before), Some(peak), Some(after)) = (
        similarity_of(before_index),
        similarity_of(best_index),
        similarity_of(after_index),
    ) else {
        return best;
    };
    // Equal steps on a logarithmic scale: interpolate the exponent.
    let step = (scale_factors[after_index] / best).ln();
    best * (parabolic_peak_offset(before, peak, after) * step).exp()
}

/// The cells of a template laid over a region: their number and size.
#[derive(Debug, Clone, Copy)]
struct CellGrid {
    width_in_cells: usize,
    height_in_cells: usize,
    cell_size_in_pixels: f32,
}

impl CellGrid {
    fn covering(region: &Region) -> Self {
        let cell_size_in_pixels = region.longer_side() / TEMPLATE_LONGER_SIDE_IN_CELLS as f32;
        let cells_along = |side: f32| {
            ((side / cell_size_in_pixels).round() as usize).max(TEMPLATE_MINIMUM_SIDE_IN_CELLS)
        };
        Self {
            width_in_cells: cells_along(region.width),
            height_in_cells: cells_along(region.height),
            cell_size_in_pixels,
        }
    }
}

impl AppearanceTemplate {
    /// Takes a picture of `region`.
    ///
    /// Returns `None` if the region is uniform.
    pub(crate) fn capture(pyramid: &ImagePyramid, region: &Region) -> Option<Self> {
        let grid = CellGrid::covering(region);
        let mut values = sample_cells(
            pyramid,
            grid.cell_size_in_pixels,
            Point {
                x: region.center_x - grid.width_in_cells as f32 * grid.cell_size_in_pixels / 2.0,
                y: region.center_y - grid.height_in_cells as f32 * grid.cell_size_in_pixels / 2.0,
            },
            grid.width_in_cells,
            grid.height_in_cells,
        );
        let count = values.len() as f32;
        let mean = values.iter().sum::<f32>() / count;
        values.iter_mut().for_each(|value| *value -= mean);
        let norm = values.iter().map(|value| value * value).sum::<f32>().sqrt();
        if norm < MINIMUM_PATCH_SPREAD {
            return None;
        }
        values.iter_mut().for_each(|value| *value /= norm);
        Some(Self {
            width_in_cells: grid.width_in_cells,
            height_in_cells: grid.height_in_cells,
            values,
        })
    }

    /// Looks for the template within `search_radius_in_pixels` of `region`'s
    /// centre, assuming the region still has `region`'s size.
    ///
    /// Returns `None` if every place searched is uniform.
    pub(crate) fn search(
        &self,
        pyramid: &ImagePyramid,
        region: &Region,
        search_radius_in_pixels: f32,
    ) -> Option<AppearanceMatch> {
        let area = SearchArea::around(pyramid, region, search_radius_in_pixels, self);
        let mut best = None;
        for row in 0..area.offsets_per_side {
            keep_best_offset(&mut best, self.similarities_along_row(&area, row), row);
        }
        best.map(|best| area.match_at(&best))
    }

    /// The best match of two [searches](Self::search), the first template's and
    /// the second's; the second's when they are equal.
    ///
    /// Two pictures of a region that kept its shape have the same cells: both are
    /// then compared with the area in one go, which reads it once and adds up its
    /// own sums once.
    pub(crate) fn search_for_either(
        first: &Self,
        second: &Self,
        pyramid: &ImagePyramid,
        region: &Region,
        search_radius_in_pixels: f32,
    ) -> Option<AppearanceMatch> {
        let found = if first.has_the_cells_of(second) {
            Self::search_for_both(first, second, pyramid, region, search_radius_in_pixels)
        } else {
            [first, second]
                .map(|template| template.search(pyramid, region, search_radius_in_pixels))
        };
        found
            .into_iter()
            .flatten()
            .max_by(|first, second| first.similarity.total_cmp(&second.similarity))
    }

    /// The [searches](Self::search) of two templates that have the same cells.
    fn search_for_both(
        first: &Self,
        second: &Self,
        pyramid: &ImagePyramid,
        region: &Region,
        search_radius_in_pixels: f32,
    ) -> [Option<AppearanceMatch>; 2] {
        let area = SearchArea::around(pyramid, region, search_radius_in_pixels, first);
        let (mut best_of_first, mut best_of_second) = (None, None);
        for row in 0..area.offsets_per_side {
            let (of_first, of_second): (Vec<_>, Vec<_>) =
                Self::similarities_of_both_along_row(first, second, &area, row)
                    .into_iter()
                    .unzip();
            keep_best_offset(&mut best_of_first, of_first, row);
            keep_best_offset(&mut best_of_second, of_second, row);
        }
        [best_of_first, best_of_second].map(|best| best.map(|best| area.match_at(&best)))
    }

    /// The similarities at every offset of row `offset_row` of `area`, in order,
    /// [`OFFSETS_COMPUTED_TOGETHER`] at a time where they fit.
    fn similarities_along_row(&self, area: &SearchArea, offset_row: usize) -> Vec<Option<f32>> {
        let mut similarities = Vec::with_capacity(area.offsets_per_side);
        while similarities.len() + OFFSETS_COMPUTED_TOGETHER <= area.offsets_per_side {
            let first_column = similarities.len();
            similarities.extend(self.similarities_at_neighbouring_offsets(
                &area.cells,
                area.width_in_cells,
                first_column,
                offset_row,
            ));
        }
        similarities.extend((similarities.len()..area.offsets_per_side).map(|column| {
            self.similarity_at(&area.cells, area.width_in_cells, column, offset_row)
        }));
        similarities
    }

    /// [`Self::similarities_along_row`] of two templates that have the same cells.
    fn similarities_of_both_along_row(
        first: &Self,
        second: &Self,
        area: &SearchArea,
        offset_row: usize,
    ) -> Vec<(Option<f32>, Option<f32>)> {
        let mut similarities = Vec::with_capacity(area.offsets_per_side);
        while similarities.len() + OFFSETS_COMPUTED_TOGETHER <= area.offsets_per_side {
            let first_column = similarities.len();
            similarities.extend(Self::similarities_of_both_at_neighbouring_offsets(
                first,
                second,
                area,
                first_column,
                offset_row,
            ));
        }
        similarities.extend((similarities.len()..area.offsets_per_side).map(|column| {
            let of = |template: &Self| {
                template.similarity_at(&area.cells, area.width_in_cells, column, offset_row)
            };
            (of(first), of(second))
        }));
        similarities
    }

    /// [`Self::similarity_at`] for the [`OFFSETS_COMPUTED_TOGETHER`] offsets
    /// starting at (`first_offset_column`, `offset_row`), which must all fit
    /// in `area`. Each one is computed exactly as alone.
    fn similarities_at_neighbouring_offsets(
        &self,
        area: &[f32],
        area_width: usize,
        first_offset_column: usize,
        offset_row: usize,
    ) -> [Option<f32>; OFFSETS_COMPUTED_TOGETHER] {
        const COUNT: usize = OFFSETS_COMPUTED_TOGETHER;
        let mut dot_products = [0.0_f32; COUNT];
        let mut sums = [0.0_f32; COUNT];
        let mut sums_of_squares = [0.0_f32; COUNT];
        for row in 0..self.height_in_cells {
            let template_row = self.row(row);
            let area_start = (offset_row + row) * area_width + first_offset_column;
            let area_row = &area[area_start..area_start + self.width_in_cells + COUNT - 1];
            // Window `column` holds the area value under template column
            // `column` for each of the offsets.
            for (&template_value, area_values) in
                template_row.iter().zip(area_row.array_windows::<COUNT>())
            {
                for index in 0..COUNT {
                    let area_value = area_values[index];
                    dot_products[index] += template_value * area_value;
                    sums[index] += area_value;
                    sums_of_squares[index] += area_value * area_value;
                }
            }
        }
        std::array::from_fn(|index| {
            self.similarity_from_sums(dot_products[index], sums[index], sums_of_squares[index])
        })
    }

    /// [`Self::similarities_at_neighbouring_offsets`] of two templates that have
    /// the same cells.
    fn similarities_of_both_at_neighbouring_offsets(
        first: &Self,
        second: &Self,
        area: &SearchArea,
        first_offset_column: usize,
        offset_row: usize,
    ) -> [(Option<f32>, Option<f32>); OFFSETS_COMPUTED_TOGETHER] {
        let sums = SumsOfBoth::at(first, second, area, first_offset_column, offset_row);
        let similarity = |template: &Self, products: &[f32], index: usize| {
            template.similarity_from_sums(
                products[index],
                sums.of_area[index],
                sums.of_squares[index],
            )
        };
        std::array::from_fn(|index| {
            (
                similarity(first, &sums.of_products_with_first, index),
                similarity(second, &sums.of_products_with_second, index),
            )
        })
    }

    /// Whether `other` has as many cells along each side.
    fn has_the_cells_of(&self, other: &Self) -> bool {
        (self.width_in_cells, self.height_in_cells) == (other.width_in_cells, other.height_in_cells)
    }

    /// The template's cells of row `row`.
    fn row(&self, row: usize) -> &[f32] {
        &self.values[row * self.width_in_cells..(row + 1) * self.width_in_cells]
    }

    /// Finds where the template matches best close to `region`: within
    /// `radius_in_cells` template cells of its centre, at its size multiplied by
    /// each of `scale_factors`. The position and the size are refined to a
    /// fraction of a cell and of a scale step (a parabola through the best answer
    /// and its neighbours), so that small corrections are not rounded away.
    ///
    /// Returns `None` if every place searched is uniform.
    pub(crate) fn best_match_near(
        &self,
        pyramid: &ImagePyramid,
        region: &Region,
        radius_in_cells: usize,
        scale_factors: &[f32],
    ) -> Option<NearbyMatch> {
        let per_scale: Vec<Option<SimilarityGrid>> = scale_factors
            .iter()
            .map(|&scale_factor| {
                self.similarity_grid(pyramid, &region.scaled_by(scale_factor), radius_in_cells)
            })
            .collect();
        let (best_scale_index, best_grid) = per_scale
            .iter()
            .enumerate()
            .filter_map(|(index, grid)| grid.as_ref().map(|grid| (index, grid)))
            .max_by(|first, second| first.1.best_similarity.total_cmp(&second.1.best_similarity))?;
        let (offset_column, offset_row) = best_grid.refined_best_offset_in_cells();
        let cell_size_in_pixels = region
            .scaled_by(scale_factors[best_scale_index])
            .longer_side()
            / TEMPLATE_LONGER_SIDE_IN_CELLS as f32;
        let scale_factor = refined_scale_factor(&per_scale, scale_factors, best_scale_index);
        Some(NearbyMatch {
            region: region
                .moved_by(
                    offset_column * cell_size_in_pixels,
                    offset_row * cell_size_in_pixels,
                )
                .scaled_by(scale_factor),
            similarity: best_grid.best_similarity,
        })
    }

    /// The similarity at every offset of up to `radius_in_cells` cells around
    /// `region`, at `region`'s size.
    fn similarity_grid(
        &self,
        pyramid: &ImagePyramid,
        region: &Region,
        radius_in_cells: usize,
    ) -> Option<SimilarityGrid> {
        let cell_size_in_pixels = region.longer_side() / TEMPLATE_LONGER_SIDE_IN_CELLS as f32;
        let area_width = 2 * radius_in_cells + self.width_in_cells;
        let area_height = 2 * radius_in_cells + self.height_in_cells;
        let area = sample_cells(
            pyramid,
            cell_size_in_pixels,
            Point {
                x: region.center_x
                    - (radius_in_cells as f32 + self.width_in_cells as f32 / 2.0)
                        * cell_size_in_pixels,
                y: region.center_y
                    - (radius_in_cells as f32 + self.height_in_cells as f32 / 2.0)
                        * cell_size_in_pixels,
            },
            area_width,
            area_height,
        );
        let side = 2 * radius_in_cells + 1;
        let similarities: Vec<f32> = (0..side * side)
            .map(|index| {
                self.similarity_at(&area, area_width, index % side, index / side)
                    .unwrap_or(-1.0)
            })
            .collect();
        let (best_index, best_similarity) = similarities
            .iter()
            .copied()
            .enumerate()
            .max_by(|first, second| first.1.total_cmp(&second.1))?;
        (best_similarity > -1.0).then_some(SimilarityGrid {
            side,
            similarities,
            best_index,
            best_similarity,
        })
    }

    /// NCC between the template and the patch of `area` whose top-left cell is
    /// at (`offset_column`, `offset_row`). `None` if the patch is uniform.
    fn similarity_at(
        &self,
        area: &[f32],
        area_width: usize,
        offset_column: usize,
        offset_row: usize,
    ) -> Option<f32> {
        let (mut dot_product, mut sum, mut sum_of_squares) = (0.0_f32, 0.0_f32, 0.0_f32);
        for row in 0..self.height_in_cells {
            let template_row = self.row(row);
            let area_start = (offset_row + row) * area_width + offset_column;
            let area_row = &area[area_start..area_start + self.width_in_cells];
            for (&template_value, &area_value) in template_row.iter().zip(area_row) {
                dot_product += template_value * area_value;
                sum += area_value;
                sum_of_squares += area_value * area_value;
            }
        }
        self.similarity_from_sums(dot_product, sum, sum_of_squares)
    }

    /// The NCC of a patch, from Σ T·P, Σ P and Σ P² over it. `None` if the
    /// patch is uniform.
    fn similarity_from_sums(&self, dot_product: f32, sum: f32, sum_of_squares: f32) -> Option<f32> {
        // The template has a mean of 0, so Σ T·(P − P̄) = Σ T·P.
        let spread = (sum_of_squares - sum * sum / self.values.len() as f32)
            .max(0.0)
            .sqrt();
        (spread >= MINIMUM_PATCH_SPREAD).then_some(dot_product / spread)
    }
}

/// The part of a frame a search goes over, sampled in cells of the template's size
/// at the region's size.
struct SearchArea {
    /// The cells, row after row.
    cells: Vec<f32>,
    width_in_cells: usize,
    /// Places the template is tried at along each side, the region's own in the
    /// middle.
    offsets_per_side: usize,
    radius_in_cells: usize,
    cell_size_in_pixels: f32,
    region_center: Point,
}

impl SearchArea {
    /// What `template` covers at every offset within `search_radius_in_pixels` of
    /// `region`'s centre.
    fn around(
        pyramid: &ImagePyramid,
        region: &Region,
        search_radius_in_pixels: f32,
        template: &AppearanceTemplate,
    ) -> Self {
        let cell_size_in_pixels = region.longer_side() / TEMPLATE_LONGER_SIDE_IN_CELLS as f32;
        let radius_in_cells = ((search_radius_in_pixels / cell_size_in_pixels).ceil() as usize)
            .min(MAXIMUM_SEARCH_RADIUS_IN_CELLS);
        let first_cell = |center: f32, template_side: usize| {
            center - (radius_in_cells as f32 + template_side as f32 / 2.0) * cell_size_in_pixels
        };
        let width_in_cells = 2 * radius_in_cells + template.width_in_cells;
        Self {
            cells: sample_cells(
                pyramid,
                cell_size_in_pixels,
                Point {
                    x: first_cell(region.center_x, template.width_in_cells),
                    y: first_cell(region.center_y, template.height_in_cells),
                },
                width_in_cells,
                2 * radius_in_cells + template.height_in_cells,
            ),
            width_in_cells,
            offsets_per_side: 2 * radius_in_cells + 1,
            radius_in_cells,
            cell_size_in_pixels,
            region_center: region.center(),
        }
    }

    /// Where the region's centre would be with the template at `best`.
    fn match_at(&self, best: &BestOffset) -> AppearanceMatch {
        let position = |center: f32, offset: usize| {
            center + (offset as f32 - self.radius_in_cells as f32) * self.cell_size_in_pixels
        };
        AppearanceMatch {
            center: Point {
                x: position(self.region_center.x, best.column),
                y: position(self.region_center.y, best.row),
            },
            similarity: best.similarity,
        }
    }
}

/// What the similarities of two templates come from, at
/// [`OFFSETS_COMPUTED_TOGETHER`] neighbouring offsets: Σ T·P for each template,
/// and the sums over the area alone (Σ P and Σ P²), which do not depend on the
/// template and are added up once for both.
struct SumsOfBoth {
    of_products_with_first: [f32; OFFSETS_COMPUTED_TOGETHER],
    of_products_with_second: [f32; OFFSETS_COMPUTED_TOGETHER],
    of_area: [f32; OFFSETS_COMPUTED_TOGETHER],
    of_squares: [f32; OFFSETS_COMPUTED_TOGETHER],
}

impl SumsOfBoth {
    /// The sums for `first` and `second`, which have the same cells, at the offsets
    /// starting at (`first_offset_column`, `offset_row`), which must all fit in
    /// `area`.
    ///
    /// Never inlined: beside the square roots of the similarities, the compiler
    /// gave up vector instructions for the whole loop, which took three times as
    /// long.
    #[inline(never)]
    fn at(
        first: &AppearanceTemplate,
        second: &AppearanceTemplate,
        area: &SearchArea,
        first_offset_column: usize,
        offset_row: usize,
    ) -> Self {
        const COUNT: usize = OFFSETS_COMPUTED_TOGETHER;
        let mut products_with_first = [0.0_f32; COUNT];
        let mut products_with_second = [0.0_f32; COUNT];
        let mut sums = [0.0_f32; COUNT];
        let mut sums_of_squares = [0.0_f32; COUNT];
        for row in 0..first.height_in_cells {
            let area_start = (offset_row + row) * area.width_in_cells + first_offset_column;
            let area_row = &area.cells[area_start..area_start + first.width_in_cells + COUNT - 1];
            let template_values = first.row(row).iter().zip(second.row(row));
            for ((&first_value, &second_value), area_values) in
                template_values.zip(area_row.array_windows::<COUNT>())
            {
                for index in 0..COUNT {
                    let area_value = area_values[index];
                    products_with_first[index] += first_value * area_value;
                    products_with_second[index] += second_value * area_value;
                    sums[index] += area_value;
                    sums_of_squares[index] += area_value * area_value;
                }
            }
        }
        Self {
            of_products_with_first: products_with_first,
            of_products_with_second: products_with_second,
            of_area: sums,
            of_squares: sums_of_squares,
        }
    }
}

/// The best offset of a search so far.
#[derive(Debug, Clone, Copy)]
struct BestOffset {
    column: usize,
    row: usize,
    similarity: f32,
}

/// Puts in `best` the best of itself and the `similarities` of the offsets of row
/// `row`, in order. The first best offset, row after row, wins a tie.
fn keep_best_offset(best: &mut Option<BestOffset>, similarities: Vec<Option<f32>>, row: usize) {
    for (column, similarity) in similarities.into_iter().enumerate() {
        if let Some(similarity) = similarity
            && best.is_none_or(|best| similarity > best.similarity)
        {
            *best = Some(BestOffset {
                column,
                row,
                similarity,
            });
        }
    }
}

/// Samples `width × height` cell centres, row after row, starting from the
/// top-left corner `top_left`, from the pyramid level that suits the cell size.
fn sample_cells(
    pyramid: &ImagePyramid,
    cell_size_in_pixels: f32,
    top_left: Point,
    width_in_cells: usize,
    height_in_cells: usize,
) -> Vec<f32> {
    let level = pyramid.level_for_step(cell_size_in_pixels);
    let (image, level_scale): (&GreyImage, f32) =
        (pyramid.level(level), pyramid.scale_of_level(level));
    let positions = |start: f32, count: usize| {
        (0..count)
            .map(move |cell| (start + (cell as f32 + 0.5) * cell_size_in_pixels) / level_scale)
    };
    image.sample_crossings(
        positions(top_left.x, width_in_cells),
        positions(top_left.y, height_in_cells),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic_scenes::{SceneFrame, SceneObject};

    fn scene_pyramid(object_left: f32, object_top: f32) -> ImagePyramid {
        pyramid_with_object(Region::from_top_left(object_left, object_top, 40.0, 48.0))
    }

    fn pyramid_with_object(object: Region) -> ImagePyramid {
        let frame = SceneFrame {
            width: 320,
            height: 240,
            background_seed: 11,
            background_offset_in_pixels: 0.0,
            object: Some(SceneObject {
                region: object,
                texture_seed: 5,
            }),
            obstacle: None,
        };
        ImagePyramid::new(frame.render(), 16)
    }

    #[test]
    fn a_small_shift_and_change_of_size_are_measured_between_cells() {
        let selection = Region::from_top_left(100.0, 80.0, 40.0, 48.0);
        let template =
            AppearanceTemplate::capture(&pyramid_with_object(selection), &selection).unwrap();
        // A cell is 3 pixels here: the object moved by a fraction of a cell and grew by 3 %.
        let moved = Region {
            center_x: selection.center_x + 4.4,
            center_y: selection.center_y - 2.3,
            ..selection.scaled_by(1.03)
        };
        let found = template
            .best_match_near(
                &pyramid_with_object(moved),
                &selection,
                3,
                &[1.0 / 1.04, 1.0, 1.04],
            )
            .unwrap();
        // The texture's details are about two cells wide: cells that do not line
        // up with them lower the similarity, not the accuracy.
        assert!(found.similarity > 0.75, "{found:?}");
        assert!(found.region.center_distance_to(&moved) < 0.5, "{found:?}");
        assert!(
            (found.region.width / moved.width - 1.0).abs() < 0.015,
            "{found:?}"
        );
    }

    #[test]
    fn where_nothing_moved_the_region_is_kept() {
        let selection = Region::from_top_left(100.0, 80.0, 40.0, 48.0);
        let pyramid = pyramid_with_object(selection);
        let template = AppearanceTemplate::capture(&pyramid, &selection).unwrap();
        let found = template
            .best_match_near(&pyramid, &selection, 3, &[1.0 / 1.04, 1.0, 1.04])
            .unwrap();
        assert!(found.similarity > 0.99, "{found:?}");
        assert!(
            found.region.center_distance_to(&selection) < 0.3,
            "{found:?}"
        );
        assert!(
            (found.region.width / selection.width - 1.0).abs() < 0.01,
            "{found:?}"
        );
    }

    #[test]
    fn the_template_is_found_where_the_object_went() {
        let region = Region::from_top_left(100.0, 80.0, 40.0, 48.0);
        let template = AppearanceTemplate::capture(&scene_pyramid(100.0, 80.0), &region).unwrap();
        let found = template
            .search(&scene_pyramid(160.0, 60.0), &region, 100.0)
            .unwrap();
        let expected = Region::from_top_left(160.0, 60.0, 40.0, 48.0);
        // The template's corners show the background, which changed: not a perfect 1.
        assert!(found.similarity > 0.75, "{found:?}");
        assert!(
            (found.center.x - expected.center_x).hypot(found.center.y - expected.center_y) < 3.0,
            "{found:?}"
        );
    }

    #[test]
    fn offsets_computed_together_give_the_same_similarities_as_alone() {
        let region = Region::from_top_left(100.0, 80.0, 40.0, 48.0);
        let template = AppearanceTemplate::capture(&scene_pyramid(100.0, 80.0), &region).unwrap();
        let pyramid = scene_pyramid(150.0, 70.0);
        // The side is not a multiple of the group: the last offsets of each row
        // are computed alone.
        let area = SearchArea::around(&pyramid, &region, 27.0, &template);
        let side = area.offsets_per_side;
        assert_eq!(side, 2 * OFFSETS_COMPUTED_TOGETHER + 3);
        for offset_row in 0..side {
            let together = template.similarities_along_row(&area, offset_row);
            let alone: Vec<Option<f32>> = (0..side)
                .map(|column| {
                    template.similarity_at(&area.cells, area.width_in_cells, column, offset_row)
                })
                .collect();
            // Exactly equal, not close: the search must not change its answers.
            assert_eq!(together, alone, "row {offset_row}");
        }
    }

    #[test]
    fn two_templates_searched_together_are_found_where_they_are_alone() {
        let region = Region::from_top_left(100.0, 80.0, 40.0, 48.0);
        let selection = AppearanceTemplate::capture(&scene_pyramid(100.0, 80.0), &region).unwrap();
        // The background only: another picture with as many cells.
        let other = AppearanceTemplate::capture(&scene_pyramid(220.0, 150.0), &region).unwrap();
        let wider = AppearanceTemplate::capture(
            &scene_pyramid(100.0, 80.0),
            &Region {
                width: 60.0,
                ..region
            },
        )
        .unwrap();
        assert!(selection.has_the_cells_of(&other) && !selection.has_the_cells_of(&wider));
        // Near the edges too, and with a radius cut to the largest one.
        for (left, top, radius) in [
            (160.0, 60.0, 100.0),
            (4.0, 190.0, 31.0),
            (90.0, 70.0, 900.0),
        ] {
            let pyramid = scene_pyramid(left, top);
            for (first, second) in [
                (&selection, &other),
                (&other, &selection),
                (&selection, &wider),
                (&wider, &other),
                // A tie: the same place either way.
                (&selection, &selection),
            ] {
                let either =
                    AppearanceTemplate::search_for_either(first, second, &pyramid, &region, radius);
                let one_after_the_other = [first, second]
                    .into_iter()
                    .filter_map(|template| template.search(&pyramid, &region, radius))
                    .max_by(|first, second| first.similarity.total_cmp(&second.similarity));
                assert_eq!(either, one_after_the_other);
                assert!(either.is_some());
            }
        }
        let uniform = ImagePyramid::new(GreyImage::from_fn(320, 240, |_, _| 90.0), 16);
        let nothing =
            AppearanceTemplate::search_for_either(&selection, &other, &uniform, &region, 50.0);
        assert_eq!(nothing, None);
    }

    #[test]
    fn cells_are_sampled_as_points_are() {
        let pyramid = scene_pyramid(100.0, 80.0);
        // Partly outside the image.
        for (cell_size, x, y) in [(3.0, 60.3, 30.7), (0.8, -7.0, 228.0), (9.5, 250.0, -40.0)] {
            let cells = sample_cells(&pyramid, cell_size, Point { x, y }, 21, 13);
            let level = pyramid.level_for_step(cell_size);
            let (image, scale) = (pyramid.level(level), pyramid.scale_of_level(level));
            let expected: Vec<f32> = (0..21 * 13)
                .map(|index| {
                    let (column, row) = ((index % 21) as f32, (index / 21) as f32);
                    image.sample(
                        (x + (column + 0.5) * cell_size) / scale,
                        (y + (row + 0.5) * cell_size) / scale,
                    )
                })
                .collect();
            assert_eq!(cells, expected);
        }
    }

    #[test]
    fn a_uniform_region_has_no_template() {
        let pyramid = ImagePyramid::new(GreyImage::from_fn(100, 100, |_, _| 90.0), 16);
        let region = Region::from_top_left(30.0, 30.0, 20.0, 20.0);
        assert!(AppearanceTemplate::capture(&pyramid, &region).is_none());
    }
}
