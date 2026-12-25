//! How the camera moved between two frames: its shift, its roll and its change of
//! size (video stabilisation).
//!
//! A shaky camera moves the whole picture: everything slides, turns a little and
//! grows or shrinks a little together. [`CameraMotionEstimator`] measures that
//! common motion from one frame to the next, as a [`SimilarityTransform`] about the
//! frame's centre. `camera_path.rs` then adds these motions up into the camera's
//! path, smooths it, and works out how to move each frame so that it follows the
//! smoothed path instead.
//!
//! References:
//! - J. Shi and C. Tomasi, "Good Features to Track", CVPR 1994;
//! - J.-Y. Bouguet, "Pyramidal Implementation of the Lucas Kanade Feature Tracker",
//!   Intel, 2001;
//! - Z. Kalal, K. Mikolajczyk and J. Matas, "Forward-Backward Error: Automatic
//!   Detection of Tracking Failures", ICPR 2010;
//! - S. Umeyama, "Least-Squares Estimation of Transformation Parameters Between Two
//!   Point Patterns", IEEE PAMI 1991;
//! - M. J. Swain and D. H. Ballard, "Color Indexing", IJCV 1991.
//!
//! # How it works
//!
//! 1. **Points worth following.** Each frame is divided into a grid of 16 cells
//!    along its longer side and 9 along its shorter one, inside a 16-pixel border
//!    (outside the image, [`GreyImage::sample`] repeats the edge pixels, which do
//!    not move like the picture). In each cell, the point kept is the pixel whose
//!    surroundings are the most textured: the one whose 7 × 7 structure tensor
//!    `[ΣIx² ΣIxIy; ΣIxIy ΣIy²]` (`Ix`, `Iy` the brightness slopes) has the largest
//!    smallest eigenvalue. That is Shi and Tomasi's score: it is small on a uniform
//!    area and along a straight edge, whose motion is ambiguous, and large on
//!    corners and textures. A cell keeps its point only when the score is at least
//!    half a grey level² per window pixel and at least 0.1 % of the frame's best
//!    cell, so flat cells (sky, a wall) give no point. The second limit is low on
//!    purpose: a very contrasted object in the frame must not remove the
//!    background's points, which tell the camera's motion. One point per cell spreads
//!    the points over the whole picture, which makes the roll and the change of
//!    size measurable.
//! 2. **Following them.** Each point found in the previous frame is followed into
//!    the current one by pyramidal Lucas-Kanade optical flow (`optical_flow.rs`),
//!    starting from the previous frame's measured shift (a camera moving steadily
//!    keeps moving the same way), then followed back. A point that does not come
//!    back within a pixel of where it started was badly followed and is dropped.
//! 3. **First guesses that ignore what moves on its own.** The median shift of the
//!    points, on each axis, is the shift of the majority; the previous frame's
//!    motion is the camera's if it kept moving the same way. For each of these two
//!    seeds, the points moving like it (within 1 pixel, plus a fraction of their
//!    distance to the centre, which is what a roll or a change of size explains:
//!    0.7 % and 2 % are both tried) are a first guess; a person walking across the
//!    frame or a passing car is left out. Each guess is refined (steps 4 and 5)
//!    into a group of points agreeing on one motion. The largest group wins,
//!    unless another one with nearly as many points (80 %) is spread wider over
//!    the picture: a camera's motion moves the whole picture, an object moving on
//!    its own only a part of it. A large, very textured object crossing a steady
//!    shot can hold as many points as the background; the previous frame's motion
//!    then still finds the background, and its spread chooses it.
//! 4. **The best similarity.** On those points, the least-squares similarity has a
//!    closed form (Umeyama). With `p` the points in the previous frame and `q` in
//!    the current one, `p̃` and `q̃` measured from their centroids:
//!    `α = Σ(p̃·q̃) / Σ|p̃|²` and `β = Σ(p̃ × q̃) / Σ|p̃|²`; the change of size is
//!    `hypot(α, β)`, the roll `atan2(β, α)` (clockwise, as y points down), and the
//!    shift what is left to bring the centroids together.
//! 5. **Refined.** The first similarity can be bent by a group of points moving
//!    together at one side of the picture (a large object entering the frame),
//!    which the tolerant test of step 3 lets through. It is fitted again on the
//!    points it explains within 3 pixels, which leaves such a group out. Then the
//!    points that this second similarity explains within 1 pixel are taken (they
//!    decide whether enough points agree), the similarity is fitted on them, and
//!    a last time on those it explains within half a pixel, when there are enough:
//!    a point followed less precisely still lands within a pixel and bends the
//!    roll. When they are
//!    bunched together (their spread is under 15 % of the frame's diagonal), they
//!    cannot tell a roll from a shift: only the median shift is kept, with no roll
//!    and no change of size.
//! 6. **Not measured.** The motion is reported as unknown when too few points were
//!    followed (fewer than 8, or under a quarter of those tried), when too few agree
//!    with the result (fewer than 8, or under a quarter of the followed ones: the
//!    median shift of the followed points is then kept, without roll or change of
//!    size, rather than nothing), when the
//!    result is implausible for one frame (a roll over 5°, a change of size over
//!    5 %), or when the two frames do not show the same scene: a cut. A cut is
//!    recognised by the brightness histograms of the two frames (32 levels): the
//!    share of pixels they have in common, `Σ min(h₁, h₂) / N`, is under one half
//!    (Swain and Ballard's histogram intersection). Missing a cut would be the worst
//!    mistake (a huge correction around it), while an unmeasured frame only
//!    restarts the smoothing.
//!
//! The camera's own motion is the largest group's (or a nearly as large one spread
//! wider): a subject holding most of the frame's textured points becomes the
//! reference. Rolling-shutter wobble, parallax and motion blur
//! are not modelled.

use std::ops::Range;
use std::sync::Arc;

use thiserror::Error;

use crate::geometry::{Point, SimilarityTransform};
use crate::grey_image::{GreyImage, ImagePyramid};
use crate::optical_flow::{MINIMUM_TEXTURE_PER_PIXEL, follow_points_both_ways, median};

/// Pyramids stop before a level's shorter side drops below this (5 levels for a
/// 640 × 360 frame).
const PYRAMID_SMALLEST_SIDE_IN_PIXELS: usize = 16;

/// Coarsest pyramid level used to follow points. Level 3 shrinks motions eight
/// times, so a 40-pixel pan is a 5-pixel motion there.
const COARSEST_LEVEL: usize = 3;

/// Cells of the point grid along the frame's longer side…
const CELLS_ALONG_LONGER_SIDE: usize = 16;

/// …and along its shorter side.
const CELLS_ALONG_SHORTER_SIDE: usize = 9;

/// No point is taken closer than this to the frame's edges.
const POINT_BORDER_IN_PIXELS: usize = 16;

/// Half-side of the window whose structure tensor scores a point (7 × 7 pixels).
const SCORE_WINDOW_HALF_SIDE_IN_PIXELS: usize = 3;

/// Side of that window.
const SCORE_WINDOW_SIDE_IN_PIXELS: usize = 2 * SCORE_WINDOW_HALF_SIDE_IN_PIXELS + 1;

/// A cell's point is dropped when its score is under this fraction of the
/// frame's best cell. At 1 %, a test pattern crossing the stabilisation
/// benchmark's picture removed most of the background's points.
const MINIMUM_SCORE_FRACTION_OF_BEST: f32 = 0.001;

/// Fewest followed points for the motion to be measured…
const MINIMUM_FOLLOWED_POINTS: usize = 8;

/// …and the smallest share of the points tried they must be.
const MINIMUM_FOLLOWED_FRACTION: f32 = 0.25;

/// The first guess keeps the points whose motion is within this of the median…
const MEDIAN_TOLERANCE_IN_PIXELS: f32 = 1.0;

/// …plus a fraction of their distance to the frame's centre. Two fractions are
/// tried. The strict one (what a roll of 0.4° or a change of size of 0.7 % in
/// one frame explains) keeps out an object moving at one side of the picture,
/// which the tolerant one would take for a part of the camera's motion. The
/// tolerant one (a roll of about a degree, a change of size of 2 %) is needed
/// for fast rolls and zooms.
const MEDIAN_TOLERANCES_PER_DISTANCE: [f32; 2] = [0.007, 0.02];

/// A point agrees with a fitted similarity when it lands within this of it.
const MODEL_TOLERANCE_IN_PIXELS: f32 = 1.0;

/// The last fit uses only the agreeing points it explains within this, when there
/// are enough of them. A point followed less precisely, or on something moving
/// slowly on its own, still lands within a pixel and bends the roll: on the
/// stabilisation benchmark, the roll's 95th percentile error went from 0.032° to
/// 0.008° on the frames fitted this way.
const FINE_MODEL_TOLERANCE_IN_PIXELS: f32 = 0.5;

/// Points within this distance of the first fit are used for the second one. Wide
/// enough to keep the background when the first fit is bent by an object moving
/// at one side of the picture, narrow enough to leave that object out.
const ROUGH_MODEL_TOLERANCE_IN_PIXELS: f32 = 3.0;

/// Fewest points agreeing with the result for the motion to be measured…
const MINIMUM_AGREEING_POINTS: usize = 8;

/// …and the smallest share of the followed points they must be. A large object
/// moving across the frame takes many points, and others are lost on what
/// changes inside it: on the stabilisation benchmark, 38 % of the points agreed on
/// the camera's motion while it crossed, and 28 % once that video was steadied
/// (at 40 %, those frames fell back to a shift and jumped by 4.5 px at the
/// corners).
const MINIMUM_AGREEING_FRACTION: f32 = 0.25;

/// Groups with at least this fraction of the largest group's points are close
/// enough in size for the widest to win: a camera's motion moves the whole
/// picture, an object moving on its own only a part of it. On the stabilisation
/// benchmark, the background of the steadied video had about 90 % of the points
/// of a crossing object; a group bent by a wrong fit, wide too, won once at 70 %.
const NEARLY_AS_MANY_FRACTION: f32 = 0.8;

/// Points whose spread (root mean square distance to their centroid) is under
/// this fraction of the frame's diagonal only give a shift.
const SMALL_SPREAD_FRACTION_OF_DIAGONAL: f32 = 0.15;

/// Largest roll accepted from one frame to the next.
const MAXIMUM_ROLL_PER_FRAME_IN_DEGREES: f32 = 5.0;

/// Largest change of size accepted from one frame to the next (5 %, either way).
const MAXIMUM_SCALE_CHANGE_PER_FRAME: f32 = 1.05;

/// Brightness levels of the histograms compared to recognise a cut.
const HISTOGRAM_BIN_COUNT: usize = 32;

/// Neighbouring pixels a histogram counts in separate places.
const PIXELS_COUNTED_APART: usize = 8;

/// Two frames whose histograms share less than this are a cut.
const MINIMUM_HISTOGRAM_INTERSECTION: f32 = 0.5;

/// Brightest grey level (values go from 0 to this).
const BRIGHTEST_GREY_LEVEL: f32 = 255.0;

/// Why a frame cannot be compared with the previous one.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum CameraMotionError {
    /// A frame does not have the size of the first one.
    #[error(
        "the frame is {width} × {height} pixels, but the analysis started on a {expected_width} × {expected_height} frame"
    )]
    FrameSizeChanged {
        /// The frame's width.
        width: usize,
        /// The frame's height.
        height: usize,
        /// The first frame's width.
        expected_width: usize,
        /// The first frame's height.
        expected_height: usize,
    },
}

/// Measures the camera's motion from each frame to the next.
///
/// Frames are given in order with [`CameraMotionEstimator::push_frame`], usually
/// shrunk to about 640 pixels wide
/// ([`shrink_factor_for_tracking`](crate::shrink_factor_for_tracking)). Only the
/// previous frame is kept. A program with several threads makes the frames ready
/// ahead ([`CameraMotionFrame`]) and splits the points to follow
/// ([`PointsToFollow`]) between them.
///
/// ```
/// use kadr_vision::camera_motion::CameraMotionEstimator;
/// use kadr_vision::synthetic_scenes::ShakenCameraFrame;
/// use kadr_vision::{Point, SimilarityTransform};
///
/// let center = Point { x: 160.0, y: 120.0 };
/// let frame_with = |camera| {
///     ShakenCameraFrame {
///         width: 320,
///         height: 240,
///         background_seed: 7,
///         camera,
///         moving_object: None,
///         noise_amplitude: 0.0,
///         noise_seed: 0,
///     }
///     .render()
/// };
/// let shaken = SimilarityTransform {
///     shift_x_in_pixels: 2.5,
///     shift_y_in_pixels: -1.0,
///     ..SimilarityTransform::identity_about(center)
/// };
///
/// let mut estimator = CameraMotionEstimator::new();
/// assert_eq!(estimator.push_frame(frame_with(SimilarityTransform::identity_about(center)))?, None);
/// let motion = estimator.push_frame(frame_with(shaken))?.expect("measured");
/// assert!((motion.shift_x_in_pixels - 2.5).abs() < 0.1);
/// assert!((motion.shift_y_in_pixels + 1.0).abs() < 0.1);
/// # Ok::<(), kadr_vision::camera_motion::CameraMotionError>(())
/// ```
#[derive(Debug, Clone, Default)]
pub struct CameraMotionEstimator {
    previous_frame: Option<Arc<CameraMotionFrame>>,
    /// The frame before the previous one, until its memory is taken back.
    spent_frame: Option<Arc<CameraMotionFrame>>,
    /// The last measured shift, where the following starts from.
    expected_motion: (f32, f32),
}

/// A frame made ready for the [`CameraMotionEstimator`]: its smaller sizes, the
/// points worth following in it and its brightness histogram.
///
/// None of this depends on the other frames, and it takes about a third of the
/// time: several frames can be made ready at once, each on its own thread, then
/// compared in order ([`CameraMotionEstimator::push_prepared_frame`]). An
/// analysis goes through thousands of frames: filling one again
/// ([`Self::refill`]) is much faster than making a new one, whose memory the
/// system has to hand out.
#[derive(Debug, Clone)]
pub struct CameraMotionFrame {
    pyramid: ImagePyramid,
    points: Vec<Point>,
    histogram: BrightnessHistogram,
}

impl Default for CameraMotionFrame {
    /// A frame with no pixel, to be filled.
    fn default() -> Self {
        Self::new(GreyImage::default())
    }
}

impl CameraMotionFrame {
    /// Makes `image` ready.
    pub fn new(image: GreyImage) -> Self {
        let histogram = BrightnessHistogram::of(&image);
        let points = points_worth_following(&image);
        Self {
            pyramid: ImagePyramid::new(image, PYRAMID_SMALLEST_SIDE_IN_PIXELS),
            points,
            histogram,
        }
    }

    /// Makes another image ready in this frame's memory: `fill` writes it over
    /// the one there.
    ///
    /// # Errors
    ///
    /// `fill`'s. The frame then shows nothing in particular, and can be filled
    /// again.
    pub fn refill<Error>(
        &mut self,
        fill: impl FnOnce(&mut GreyImage) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.pyramid.refill(PYRAMID_SMALLEST_SIDE_IN_PIXELS, fill)?;
        self.histogram = BrightnessHistogram::of(self.image());
        self.points = points_worth_following(self.image());
        Ok(())
    }

    fn image(&self) -> &GreyImage {
        self.pyramid.level(0)
    }
}

/// Points of a frame and where the next frame shows them, in the order of the
/// points.
type FollowedPoints = Vec<(Point, Point)>;

/// The points of a frame to follow into the next one: most of the work left once
/// both frames are ready.
///
/// Each point is followed on its own: [`Self::split`] makes parts that several
/// threads can follow at once. Their answers, one after the other in the order of
/// the parts, are the answer of the whole.
#[derive(Debug, Clone)]
pub struct PointsToFollow {
    previous: Arc<CameraMotionFrame>,
    current: Arc<CameraMotionFrame>,
    /// Which points of `previous`.
    range: Range<usize>,
    expected_motion: (f32, f32),
}

impl PointsToFollow {
    /// These points in `part_count` parts of about the same size (at least one),
    /// in order. Some are empty when there are fewer points than parts.
    pub fn split(&self, part_count: usize) -> Vec<Self> {
        let part_count = part_count.max(1);
        let bound = |part: usize| self.range.start + self.range.len() * part / part_count;
        (0..part_count)
            .map(|part| Self {
                range: bound(part)..bound(part + 1),
                ..self.clone()
            })
            .collect()
    }

    /// Follows the points into the next frame and back. Those that could not be
    /// followed are left out.
    pub fn follow(&self) -> Vec<(Point, Point)> {
        let (previous, current) = (&self.previous.pyramid, &self.current.pyramid);
        let coarsest_level = COARSEST_LEVEL
            .min(previous.level_count() - 1)
            .min(current.level_count() - 1);
        follow_points_both_ways(
            previous,
            current,
            &self.previous.points[self.range.clone()],
            self.expected_motion,
            coarsest_level,
        )
    }
}

impl CameraMotionEstimator {
    /// An estimator that has seen no frame yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Compares `frame` with the previous one.
    ///
    /// Returns how the camera moved: the transform maps a point of the previous
    /// frame's content to where it is in `frame`, about the frame's centre
    /// (`(width / 2, height / 2)`), in this frame's pixels. Returns `None` for the
    /// first frame and when the motion cannot be measured (a cut, a uniform or
    /// blurred frame, too much changing at once).
    ///
    /// # Errors
    ///
    /// The frame does not have the size of the first one.
    pub fn push_frame(
        &mut self,
        frame: GreyImage,
    ) -> Result<Option<SimilarityTransform>, CameraMotionError> {
        self.push_prepared_frame(CameraMotionFrame::new(frame), PointsToFollow::follow)
    }

    /// [`Self::push_frame`] with a frame made ready beforehand. `follow` answers
    /// what [`PointsToFollow::follow`] does, from the parts of the points it had
    /// followed at once if it likes: the motion is the same to the bit.
    ///
    /// # Errors
    ///
    /// The frame does not have the size of the first one.
    pub fn push_prepared_frame(
        &mut self,
        frame: CameraMotionFrame,
        follow: impl FnOnce(&PointsToFollow) -> Vec<(Point, Point)>,
    ) -> Result<Option<SimilarityTransform>, CameraMotionError> {
        let current = Arc::new(frame);
        let motion = match &self.previous_frame {
            Some(previous) => {
                check_same_size(previous.image(), current.image())?;
                measure_motion(previous, &current, self.expected_motion, follow)
            }
            None => None,
        };
        self.expected_motion = motion.map_or((0.0, 0.0), |motion| {
            (motion.shift_x_in_pixels, motion.shift_y_in_pixels)
        });
        self.spent_frame = self.previous_frame.replace(current);
        Ok(motion)
    }

    /// The frame the last ones no longer need, to be filled again; `None` when
    /// there is none, or when it was taken already.
    pub fn take_spent_frame(&mut self) -> Option<CameraMotionFrame> {
        self.spent_frame.take().and_then(Arc::into_inner)
    }
}

/// Refuses a frame that does not have the size of the one before it.
fn check_same_size(previous: &GreyImage, frame: &GreyImage) -> Result<(), CameraMotionError> {
    if (frame.width(), frame.height()) == (previous.width(), previous.height()) {
        return Ok(());
    }
    Err(CameraMotionError::FrameSizeChanged {
        width: frame.width(),
        height: frame.height(),
        expected_width: previous.width(),
        expected_height: previous.height(),
    })
}

/// The camera's motion from `previous` to `current`, if it can be measured.
fn measure_motion(
    previous: &Arc<CameraMotionFrame>,
    current: &Arc<CameraMotionFrame>,
    expected_motion: (f32, f32),
    follow: impl FnOnce(&PointsToFollow) -> FollowedPoints,
) -> Option<SimilarityTransform> {
    if previous.histogram.intersection_with(&current.histogram) < MINIMUM_HISTOGRAM_INTERSECTION {
        return None;
    }
    let followed = follow(&PointsToFollow {
        previous: Arc::clone(previous),
        current: Arc::clone(current),
        range: 0..previous.points.len(),
        expected_motion,
    });
    let (width, height) = (
        current.image().width() as f32,
        current.image().height() as f32,
    );
    fit_camera_motion(
        &followed,
        previous.points.len(),
        Point {
            x: width / 2.0,
            y: height / 2.0,
        },
        width.hypot(height),
        expected_motion,
    )
}

/// The similarity that best explains how most `followed` points moved, about
/// `center`, out of `tried_point_count` points tried, the previous frame's
/// motion being `expected_shift`; `None` when the motion cannot be trusted
/// (steps 3 to 6 of the module documentation).
fn fit_camera_motion(
    followed: &[(Point, Point)],
    tried_point_count: usize,
    center: Point,
    diagonal_in_pixels: f32,
    expected_shift: (f32, f32),
) -> Option<SimilarityTransform> {
    if followed.len() < MINIMUM_FOLLOWED_POINTS
        || (followed.len() as f32) < MINIMUM_FOLLOWED_FRACTION * tried_point_count as f32
    {
        return None;
    }
    let median_shift = median_shift_of(followed);
    // First guesses from two seeds (the median shift, and the previous frame's
    // motion), each with a strict and a tolerant tolerance, each refined the same
    // way. Of the groups agreeing with enough points, the one spread the most over
    // the picture wins.
    let agreeing = [median_shift, expected_shift]
        .into_iter()
        .flat_map(|seed| {
            MEDIAN_TOLERANCES_PER_DISTANCE
                .iter()
                .map(move |&tolerance_per_distance| (seed, tolerance_per_distance))
        })
        .filter_map(|(seed, tolerance_per_distance)| {
            let moving_like_the_seed =
                points_moving_like(followed, seed, center, tolerance_per_distance);
            points_agreeing_on_a_similarity(followed, &moving_like_the_seed, center)
        })
        .filter(|agreeing| is_enough_of(agreeing.len(), followed.len()))
        .collect::<Vec<_>>();
    let agreeing = widest_of_the_largest(agreeing);
    let is_spread = |points: &[(Point, Point)]| {
        spread_of(points) >= SMALL_SPREAD_FRACTION_OF_DIAGONAL * diagonal_in_pixels
    };
    let similarity = agreeing.and_then(|agreeing| {
        if !is_spread(&agreeing) {
            return Some(shift_only(&agreeing, center));
        }
        let fit = least_squares_similarity(&agreeing, center)?;
        let closest = points_within(&agreeing, &fit, FINE_MODEL_TOLERANCE_IN_PIXELS);
        if closest.len() >= MINIMUM_AGREEING_POINTS && is_spread(&closest) {
            least_squares_similarity(&closest, center)
        } else {
            Some(fit)
        }
    });
    if let Some(motion) = similarity {
        // Enough points agree on it: it is the camera's motion, unless it is too
        // large for one frame to be a shake.
        return is_plausible_for_one_frame(&motion).then_some(motion);
    }
    // No similarity explains enough points, yet the frames show the same scene and
    // enough points were followed. Their shift is then a better answer than "not
    // measured", which would let the whole shake through at this frame and start
    // the smoothing again: the shift of those moving together if they are enough,
    // or else the median shift of all.
    let majority = points_moving_like(
        followed,
        median_shift,
        center,
        MEDIAN_TOLERANCES_PER_DISTANCE[0],
    );
    Some(if is_enough_of(majority.len(), followed.len()) {
        shift_only(&majority, center)
    } else {
        shift_only(followed, center)
    })
}

/// Whether `agreeing_count` points out of `followed_count` are enough to trust
/// what they say.
fn is_enough_of(agreeing_count: usize, followed_count: usize) -> bool {
    agreeing_count >= MINIMUM_AGREEING_POINTS
        && agreeing_count as f32 >= MINIMUM_AGREEING_FRACTION * followed_count as f32
}

/// The `followed` points whose motion is within 1 pixel of `median_shift`, plus
/// `tolerance_per_distance` times their distance to `center`.
fn points_moving_like(
    followed: &[(Point, Point)],
    median_shift: (f32, f32),
    center: Point,
    tolerance_per_distance: f32,
) -> Vec<(Point, Point)> {
    followed
        .iter()
        .copied()
        .filter(|(from, to)| {
            let deviation = (to.x - from.x - median_shift.0).hypot(to.y - from.y - median_shift.1);
            let distance_to_center = (from.x - center.x).hypot(from.y - center.y);
            deviation <= MEDIAN_TOLERANCE_IN_PIXELS + tolerance_per_distance * distance_to_center
        })
        .collect()
}

/// From a first guess of the points that follow the camera, the `followed`
/// points that agree within 1 pixel on one similarity (steps 4 and 5 of the
/// module documentation); `None` when the guess is too small to fit one.
fn points_agreeing_on_a_similarity(
    followed: &[(Point, Point)],
    first_guess: &[(Point, Point)],
    center: Point,
) -> Option<Vec<(Point, Point)>> {
    if first_guess.len() < MINIMUM_AGREEING_POINTS {
        return None;
    }
    let first_fit = least_squares_similarity(first_guess, center)?;
    // A first fit can still be bent by points that do not follow the camera. A
    // second fit on the points roughly agreeing with it leaves them out, before
    // the strict selection.
    let roughly_agreeing = points_within(followed, &first_fit, ROUGH_MODEL_TOLERANCE_IN_PIXELS);
    if roughly_agreeing.len() < MINIMUM_AGREEING_POINTS {
        return None;
    }
    let second_fit = least_squares_similarity(&roughly_agreeing, center)?;
    Some(points_within(
        followed,
        &second_fit,
        MODEL_TOLERANCE_IN_PIXELS,
    ))
}

/// The `followed` points that `motion` brings within `tolerance_in_pixels` of
/// where they were found.
fn points_within(
    followed: &[(Point, Point)],
    motion: &SimilarityTransform,
    tolerance_in_pixels: f32,
) -> Vec<(Point, Point)> {
    followed
        .iter()
        .copied()
        .filter(|(from, to)| {
            let landing = motion.apply_to(*from);
            (landing.x - to.x).hypot(landing.y - to.y) <= tolerance_in_pixels
        })
        .collect()
}

/// The median motion on each axis.
fn median_shift_of(followed: &[(Point, Point)]) -> (f32, f32) {
    let mut horizontal: Vec<f32> = followed.iter().map(|(from, to)| to.x - from.x).collect();
    let mut vertical: Vec<f32> = followed.iter().map(|(from, to)| to.y - from.y).collect();
    (median(&mut horizontal), median(&mut vertical))
}

/// The pure shift that moves the points the most like they moved: the median
/// motion, with no roll and no change of size.
fn shift_only(followed: &[(Point, Point)], center: Point) -> SimilarityTransform {
    let (shift_x, shift_y) = median_shift_of(followed);
    SimilarityTransform {
        shift_x_in_pixels: shift_x,
        shift_y_in_pixels: shift_y,
        ..SimilarityTransform::identity_about(center)
    }
}

/// The similarity that maps the starting points closest to their arrivals, in the
/// least-squares sense (Umeyama), about `center`. `None` when the starting points
/// all coincide.
fn least_squares_similarity(
    followed: &[(Point, Point)],
    center: Point,
) -> Option<SimilarityTransform> {
    let count = followed.len() as f64;
    if followed.is_empty() {
        return None;
    }
    let (mut from_x, mut from_y, mut to_x, mut to_y) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    for (from, to) in followed {
        from_x += f64::from(from.x);
        from_y += f64::from(from.y);
        to_x += f64::from(to.x);
        to_y += f64::from(to.y);
    }
    let (from_x, from_y, to_x, to_y) = (from_x / count, from_y / count, to_x / count, to_y / count);
    let (mut dot_sum, mut cross_sum, mut square_sum) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (from, to) in followed {
        let (px, py) = (f64::from(from.x) - from_x, f64::from(from.y) - from_y);
        let (qx, qy) = (f64::from(to.x) - to_x, f64::from(to.y) - to_y);
        dot_sum += px * qx + py * qy;
        cross_sum += px * qy - py * qx;
        square_sum += px * px + py * py;
    }
    if square_sum <= f64::EPSILON {
        return None;
    }
    let (alpha, beta) = (dot_sum / square_sum, cross_sum / square_sum);
    // q = c + [α −β; β α](p − c) + t, so t = q̄ − c − [α −β; β α](p̄ − c).
    let (centroid_x, centroid_y) = (from_x - f64::from(center.x), from_y - f64::from(center.y));
    let shift_x = to_x - f64::from(center.x) - (alpha * centroid_x - beta * centroid_y);
    let shift_y = to_y - f64::from(center.y) - (beta * centroid_x + alpha * centroid_y);
    Some(SimilarityTransform {
        center,
        shift_x_in_pixels: shift_x as f32,
        shift_y_in_pixels: shift_y as f32,
        rotation_in_degrees: beta.atan2(alpha).to_degrees() as f32,
        scale_factor: alpha.hypot(beta) as f32,
    })
}

/// Of `groups` of points each agreeing on one motion, the one spread the widest
/// among those with nearly as many points as the largest.
fn widest_of_the_largest(groups: Vec<Vec<(Point, Point)>>) -> Option<Vec<(Point, Point)>> {
    let largest = groups.iter().map(Vec::len).max()?;
    groups
        .into_iter()
        .filter(|group| group.len() as f32 >= NEARLY_AS_MANY_FRACTION * largest as f32)
        .max_by(|first, second| spread_of(first).total_cmp(&spread_of(second)))
}

/// Root mean square distance of the starting points to their centroid.
fn spread_of(followed: &[(Point, Point)]) -> f32 {
    let count = followed.len().max(1) as f32;
    let centroid_x = followed.iter().map(|(from, _)| from.x).sum::<f32>() / count;
    let centroid_y = followed.iter().map(|(from, _)| from.y).sum::<f32>() / count;
    let square_sum: f32 = followed
        .iter()
        .map(|(from, _)| (from.x - centroid_x).powi(2) + (from.y - centroid_y).powi(2))
        .sum();
    (square_sum / count).sqrt()
}

/// Whether a camera can turn and change size this much in one frame.
fn is_plausible_for_one_frame(motion: &SimilarityTransform) -> bool {
    motion.rotation_in_degrees.abs() <= MAXIMUM_ROLL_PER_FRAME_IN_DEGREES
        && motion.scale_factor.ln().abs() <= MAXIMUM_SCALE_CHANGE_PER_FRAME.ln()
        && motion.shift_x_in_pixels.is_finite()
        && motion.shift_y_in_pixels.is_finite()
}

/// The most textured point of each cell of the grid (step 1 of the module
/// documentation), at the centre of its pixel.
fn points_worth_following(image: &GreyImage) -> Vec<Point> {
    let border = 2 * POINT_BORDER_IN_PIXELS;
    let (columns_of_cells, rows_of_cells) = if image.width() >= image.height() {
        (CELLS_ALONG_LONGER_SIDE, CELLS_ALONG_SHORTER_SIDE)
    } else {
        (CELLS_ALONG_SHORTER_SIDE, CELLS_ALONG_LONGER_SIDE)
    };
    // The pixels scored are those inside the border.
    let (width, height) = (
        image.width().saturating_sub(border),
        image.height().saturating_sub(border),
    );
    if width < columns_of_cells || height < rows_of_cells {
        return Vec::new();
    }
    let mut best_of_each_cell: Vec<Option<(f32, Point)>> =
        vec![None; columns_of_cells * rows_of_cells];
    let mut cell_row = 0;
    for_each_row_of_corner_scores(image, |row, scores| {
        while row >= (cell_row + 1) * height / rows_of_cells {
            cell_row += 1;
        }
        let best_of_this_row =
            &mut best_of_each_cell[cell_row * columns_of_cells..(cell_row + 1) * columns_of_cells];
        for (cell_column, best) in best_of_this_row.iter_mut().enumerate() {
            let first_column = cell_column * width / columns_of_cells;
            let end_column = (cell_column + 1) * width / columns_of_cells;
            keep_best_score(best, &scores[first_column..end_column], first_column, row);
        }
    });
    let best_score = best_of_each_cell
        .iter()
        .flatten()
        .map(|(score, _)| *score)
        .fold(0.0_f32, f32::max);
    let minimum_score = (MINIMUM_TEXTURE_PER_PIXEL
        * (SCORE_WINDOW_SIDE_IN_PIXELS * SCORE_WINDOW_SIDE_IN_PIXELS) as f32)
        .max(MINIMUM_SCORE_FRACTION_OF_BEST * best_score);
    best_of_each_cell
        .into_iter()
        .flatten()
        .filter(|(score, _)| *score >= minimum_score)
        .map(|(_, point)| point)
        .collect()
}

/// Puts in `best` the best of itself and `scores`, those of the pixels of row
/// `row` from column `first_column` on (inside the border), with the centre of
/// its pixel in the image. The first of two equal scores is kept.
fn keep_best_score(
    best: &mut Option<(f32, Point)>,
    scores: &[f32],
    first_column: usize,
    row: usize,
) {
    for (offset, &score) in scores.iter().enumerate() {
        if best.is_none_or(|(best_score, _)| score > best_score) {
            *best = Some((
                score,
                Point {
                    x: (POINT_BORDER_IN_PIXELS + first_column + offset) as f32 + 0.5,
                    y: (POINT_BORDER_IN_PIXELS + row) as f32 + 0.5,
                },
            ));
        }
    }
}

/// `Ix²`, `IxIy` and `Iy²`, or their sums over a window, for a row of pixels:
/// each kind in its own line, which the compiler adds up several at a time.
type StructureTensorRow<Value> = [Vec<Value>; 3];

/// Gives `on_row` Shi and Tomasi's score of every pixel of `image` inside the
/// border, one row at a time, with the row's number inside the border: the
/// smallest eigenvalue of the pixel's 7 × 7 structure tensor.
///
/// Only the last seven rows are kept, in the same memory from one row to the
/// next: writing the products, the sums and the scores of the whole picture
/// down took most of the time, in memory the system had to hand out for every
/// frame.
fn for_each_row_of_corner_scores(image: &GreyImage, mut on_row: impl FnMut(usize, &[f32])) {
    const SIDE: usize = SCORE_WINDOW_SIDE_IN_PIXELS;
    let border = POINT_BORDER_IN_PIXELS;
    if image.width() <= 2 * border || image.height() <= 2 * border {
        return;
    }
    let (width, height) = (image.width() - 2 * border, image.height() - 2 * border);
    // Slope products are needed `half` pixels around the scored area.
    let first = border - SCORE_WINDOW_HALF_SIDE_IN_PIXELS;
    let mut products: StructureTensorRow<f32> =
        std::array::from_fn(|_| vec![0.0; width + 2 * SCORE_WINDOW_HALF_SIDE_IN_PIXELS]);
    // The sums along the rows of the window, the oldest first replaced…
    let mut sums_along_rows: [StructureTensorRow<f32>; SIDE] =
        std::array::from_fn(|_| std::array::from_fn(|_| vec![0.0; width]));
    let mut entering: StructureTensorRow<f32> = std::array::from_fn(|_| vec![0.0; width]);
    // …and the running sums of those down the columns, in f64 so that adding and
    // removing rows leaves no rounding behind.
    let mut sums: StructureTensorRow<f64> = std::array::from_fn(|_| vec![0.0; width]);
    let mut scores = vec![0.0_f32; width];
    for row in 0..height + SIDE - 1 {
        write_slope_products(image, first + row, first, &mut products);
        write_window_sums_along_row(&products, &mut entering);
        let leaving = &mut sums_along_rows[row % SIDE];
        for ((sums, entering), leaving) in sums.iter_mut().zip(&entering).zip(&*leaving) {
            if row < SIDE {
                add_row(sums, entering);
            } else {
                add_and_remove_row(sums, entering, leaving);
            }
        }
        std::mem::swap(leaving, &mut entering);
        if let Some(scored_row) = (row + 1).checked_sub(SIDE) {
            write_smallest_eigenvalues(&sums, &mut scores);
            on_row(scored_row, &scores);
        }
    }
}

/// The products of the brightness slopes (central differences) of the pixels of
/// row `row` of `image`, from column `first_column` on.
fn write_slope_products(
    image: &GreyImage,
    row: usize,
    first_column: usize,
    products: &mut StructureTensorRow<f32>,
) {
    let [products_xx, products_xy, products_yy] = products;
    let count = products_xx.len();
    let pixels_from = |row: usize, column: usize| {
        let start = row * image.width() + column;
        &image.values()[start..start + count]
    };
    let neighbours = pixels_from(row, first_column + 1)
        .iter()
        .zip(pixels_from(row, first_column - 1))
        .zip(pixels_from(row + 1, first_column))
        .zip(pixels_from(row - 1, first_column));
    let products = products_xx.iter_mut().zip(products_xy).zip(products_yy);
    for (((xx, xy), yy), (((right, left), below), above)) in products.zip(neighbours) {
        let slope_x = (right - left) / 2.0;
        let slope_y = (below - above) / 2.0;
        *xx = slope_x * slope_x;
        *xy = slope_x * slope_y;
        *yy = slope_y * slope_y;
    }
}

/// For each column of `sums`, the sums of the 7 neighbouring `products` whose
/// first one has the same number: running sums, in f64.
fn write_window_sums_along_row(
    products: &StructureTensorRow<f32>,
    sums: &mut StructureTensorRow<f32>,
) {
    const SIDE: usize = SCORE_WINDOW_SIDE_IN_PIXELS;
    let mut running = [0.0_f64; 3];
    for (running, products) in running.iter_mut().zip(products) {
        for &product in &products[..SIDE] {
            *running += f64::from(product);
        }
    }
    for (sums, running) in sums.iter_mut().zip(running) {
        sums[0] = running as f32;
    }
    let moves = sums[0].len() - 1;
    let entering = products.each_ref().map(|row| &row[SIDE..SIDE + moves]);
    let leaving = products.each_ref().map(|row| &row[..moves]);
    let later_sums = sums.each_mut().map(|row| &mut row[1..=moves]);
    // The three kinds go on side by side: each addition waits for the one before
    // it in its own sum only.
    for index in 0..moves {
        for kind in 0..3 {
            running[kind] += f64::from(entering[kind][index]);
            running[kind] -= f64::from(leaving[kind][index]);
            later_sums[kind][index] = running[kind] as f32;
        }
    }
}

fn add_row(sums: &mut [f64], entering: &[f32]) {
    for (sum, &entering) in sums.iter_mut().zip(entering) {
        *sum += f64::from(entering);
    }
}

fn add_and_remove_row(sums: &mut [f64], entering: &[f32], leaving: &[f32]) {
    for ((sum, &entering), &leaving) in sums.iter_mut().zip(entering).zip(leaving) {
        *sum += f64::from(entering);
        *sum -= f64::from(leaving);
    }
}

/// The smallest eigenvalue of each structure tensor of `sums`.
fn write_smallest_eigenvalues(sums: &StructureTensorRow<f64>, eigenvalues: &mut [f32]) {
    let [sums_xx, sums_xy, sums_yy] = sums;
    let tensors = sums_xx.iter().zip(sums_xy).zip(sums_yy);
    for (eigenvalue, ((xx, xy), yy)) in eigenvalues.iter_mut().zip(tensors) {
        *eigenvalue = ((xx + yy - ((xx - yy).powi(2) + 4.0 * xy * xy).sqrt()) / 2.0) as f32;
    }
}

/// How many pixels of a frame have each brightness level.
#[derive(Debug, Clone, PartialEq)]
struct BrightnessHistogram {
    counts: [u32; HISTOGRAM_BIN_COUNT],
    pixel_count: u32,
}

impl BrightnessHistogram {
    fn of(image: &GreyImage) -> Self {
        let bins_per_level = HISTOGRAM_BIN_COUNT as f32 / (BRIGHTEST_GREY_LEVEL + 1.0);
        let last_bin = HISTOGRAM_BIN_COUNT as f32 - 1.0;
        let bin_of = |value: f32| (value * bins_per_level).clamp(0.0, last_bin) as i32;
        // Neighbouring pixels usually fall in the same bin: counted in the same
        // place, each would wait for the count before it to be written. They are
        // counted apart, then added.
        let mut partial_counts = [[0_u32; HISTOGRAM_BIN_COUNT]; PIXELS_COUNTED_APART];
        let (groups, others) = image.values().as_chunks::<PIXELS_COUNTED_APART>();
        for group in groups {
            let bins = group.map(bin_of);
            for (counts, bin) in partial_counts.iter_mut().zip(bins) {
                counts[bin as usize % HISTOGRAM_BIN_COUNT] += 1;
            }
        }
        for &value in others {
            partial_counts[0][bin_of(value) as usize] += 1;
        }
        let counts = std::array::from_fn(|bin| partial_counts.iter().map(|part| part[bin]).sum());
        Self {
            counts,
            pixel_count: image.values().len() as u32,
        }
    }

    /// The share of pixels the two histograms have in common, from 0 (nothing
    /// alike) to 1 (the same brightness distribution).
    fn intersection_with(&self, other: &BrightnessHistogram) -> f32 {
        let common: u32 = self
            .counts
            .iter()
            .zip(&other.counts)
            .map(|(first, second)| *first.min(second))
            .sum();
        common as f32 / self.pixel_count.max(other.pixel_count).max(1) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic_scenes::textured_value;

    fn textured_image(width: usize, height: usize) -> GreyImage {
        GreyImage::from_fn(width, height, |column, row| {
            30.0 + 190.0 * textured_value(column as f32 + 0.5, row as f32 + 0.5, 12.0, 5)
        })
    }

    /// Point pairs on a grid over a 640 × 360 frame, moved by `motion`.
    fn pairs_moved_by(motion: &SimilarityTransform) -> Vec<(Point, Point)> {
        (0..12)
            .flat_map(|row| (0..16).map(move |column| (column, row)))
            .map(|(column, row)| {
                let from = Point {
                    x: 30.0 + 38.0 * column as f32,
                    y: 25.0 + 28.0 * row as f32,
                };
                (from, motion.apply_to(from))
            })
            .collect()
    }

    const CENTER: Point = Point { x: 320.0, y: 180.0 };

    fn assert_close(measured: &SimilarityTransform, truth: &SimilarityTransform) {
        assert!(
            (measured.shift_x_in_pixels - truth.shift_x_in_pixels).abs() < 1e-3
                && (measured.shift_y_in_pixels - truth.shift_y_in_pixels).abs() < 1e-3
                && (measured.rotation_in_degrees - truth.rotation_in_degrees).abs() < 1e-4
                && (measured.scale_factor - truth.scale_factor).abs() < 1e-5,
            "measured {measured:?}, truth {truth:?}"
        );
    }

    #[test]
    fn corner_points_are_spread_and_avoid_the_border() {
        let image = textured_image(640, 360);
        let points = points_worth_following(&image);
        assert!(points.len() >= 140, "{} points", points.len());
        assert!(points.len() <= CELLS_ALONG_LONGER_SIDE * CELLS_ALONG_SHORTER_SIDE);
        let border = POINT_BORDER_IN_PIXELS as f32;
        assert!(points.iter().all(|point| point.x > border
            && point.x < 640.0 - border
            && point.y > border
            && point.y < 360.0 - border));
        // One point per cell: no two points share a cell of the 16 × 9 grid.
        let cell_along = |position: f32, side: usize, cells: usize| {
            let pixel = (position - border) as usize;
            (0..cells)
                .find(|cell| pixel < (cell + 1) * side / cells)
                .unwrap()
        };
        let cell_of = |point: &Point| (cell_along(point.x, 608, 16), cell_along(point.y, 328, 9));
        let mut cells: Vec<(usize, usize)> = points.iter().map(cell_of).collect();
        cells.sort_unstable();
        cells.dedup();
        assert_eq!(cells.len(), points.len());
        // A portrait frame gets 9 cells across and 16 down.
        let portrait = points_worth_following(&textured_image(360, 640));
        assert!(portrait.len() >= 140, "{} points", portrait.len());
        let mut portrait_cells: Vec<(usize, usize)> = portrait
            .iter()
            .map(|point| (cell_along(point.x, 328, 9), cell_along(point.y, 608, 16)))
            .collect();
        portrait_cells.sort_unstable();
        portrait_cells.dedup();
        assert_eq!(portrait_cells.len(), portrait.len());
    }

    /// The scores of the pixels inside the border, row after row, as their
    /// definition says: the slope products of the whole picture, their running
    /// sums along the rows, then down the columns. Slow, and the reference.
    fn scores_from_whole_pictures(image: &GreyImage) -> Vec<Vec<f32>> {
        const SIDE: usize = SCORE_WINDOW_SIDE_IN_PIXELS;
        let border = POINT_BORDER_IN_PIXELS;
        let (width, height) = (image.width() - 2 * border, image.height() - 2 * border);
        let running_sums = |products: Vec<[f64; 3]>, count: usize| -> Vec<[f64; 3]> {
            let mut sums = [0.0_f64; 3];
            let mut add = |product: [f64; 3], sign: f64| {
                sums = std::array::from_fn(|kind| sums[kind] + sign * product[kind]);
                sums
            };
            let first = (0..SIDE).map(|index| add(products[index], 1.0)).last();
            let others = (1..count).map(|index| {
                add(products[index + SIDE - 1], 1.0);
                add(products[index - 1], -1.0)
            });
            first.into_iter().chain(others).collect()
        };
        let first = border - SCORE_WINDOW_HALF_SIDE_IN_PIXELS;
        let along_rows: Vec<Vec<[f64; 3]>> = (0..height + SIDE - 1)
            .map(|row| {
                let products = (0..width + SIDE - 1)
                    .map(|column| {
                        let (x, y) = (first + column, first + row);
                        let slope_x = (image.value(x + 1, y) - image.value(x - 1, y)) / 2.0;
                        let slope_y = (image.value(x, y + 1) - image.value(x, y - 1)) / 2.0;
                        [slope_x * slope_x, slope_x * slope_y, slope_y * slope_y].map(f64::from)
                    })
                    .collect();
                running_sums(products, width)
            })
            .collect();
        let mut scores = vec![vec![0.0; width]; height];
        for column in 0..width {
            let sums_along_rows = along_rows
                .iter()
                .map(|row| row[column].map(|sum| f64::from(sum as f32)))
                .collect();
            for (row, [xx, xy, yy]) in running_sums(sums_along_rows, height)
                .into_iter()
                .enumerate()
            {
                let root = ((xx - yy).powi(2) + 4.0 * xy * xy).sqrt();
                scores[row][column] = ((xx + yy - root) / 2.0) as f32;
            }
        }
        scores
    }

    /// A picture with noise in every pixel, flat stretches and hard edges.
    fn detailed_image(width: usize, height: usize) -> GreyImage {
        GreyImage::from_fn(width, height, |column, row| {
            let noise = ((column * 7919 + row * 104_729) % 509) as f32 / 9.0;
            match (column / 23 + row / 17) % 4 {
                0 => 90.0,
                1 => 210.0 - noise / 7.0,
                2 => 30.0 + noise,
                _ => 60.0 + textured_value(column as f32, row as f32, 9.0, 3) * 100.0,
            }
        })
    }

    #[test]
    fn corners_scored_row_by_row_are_those_of_the_whole_picture_to_the_bit() {
        for (width, height) in [(160, 97), (97, 160), (49, 42), (41, 48), (34, 33)] {
            let image = detailed_image(width, height);
            let expected = scores_from_whole_pictures(&image);
            let mut scored_rows = 0;
            for_each_row_of_corner_scores(&image, |row, scores| {
                assert_eq!(row, scored_rows);
                let bits = |scores: &[f32]| scores.iter().map(|s| s.to_bits()).collect::<Vec<_>>();
                assert_eq!(
                    bits(scores),
                    bits(&expected[row]),
                    "{width} × {height}, row {row}"
                );
                scored_rows += 1;
            });
            assert_eq!(scored_rows, expected.len());
        }
        for_each_row_of_corner_scores(&detailed_image(32, 60), |_, _| {
            panic!("nothing is inside the border");
        });
    }

    #[test]
    fn each_cell_gives_the_first_of_its_best_pixels() {
        for (width, height) in [(160, 97), (97, 160), (48, 42), (47, 60)] {
            let image = detailed_image(width, height);
            let points = points_worth_following(&image);
            let (columns_of_cells, rows_of_cells) = if width >= height { (16, 9) } else { (9, 16) };
            let scores = scores_from_whole_pictures(&image);
            let (scored_width, scored_height) = (scores[0].len(), scores.len());
            if scored_width < columns_of_cells || scored_height < rows_of_cells {
                assert!(points.is_empty());
                continue;
            }
            let mut best_of_each_cell = Vec::new();
            for cell in 0..columns_of_cells * rows_of_cells {
                let (cell_row, cell_column) = (cell / columns_of_cells, cell % columns_of_cells);
                let part = |index: usize, side: usize, count: usize| {
                    index * side / count..(index + 1) * side / count
                };
                let mut best = (f32::MIN, 0, 0);
                for row in part(cell_row, scored_height, rows_of_cells) {
                    let columns = part(cell_column, scored_width, columns_of_cells);
                    let first_column = columns.start;
                    for (offset, &score) in scores[row][columns].iter().enumerate() {
                        if score > best.0 {
                            best = (score, first_column + offset, row);
                        }
                    }
                }
                best_of_each_cell.push(best);
            }
            let best_score = best_of_each_cell
                .iter()
                .map(|best| best.0)
                .fold(0.0, f32::max);
            let minimum_score = (0.5 * 49.0_f32).max(0.001 * best_score);
            let expected: Vec<Point> = best_of_each_cell
                .into_iter()
                .filter(|best| best.0 >= minimum_score)
                .map(|(_, column, row)| Point {
                    x: (16 + column) as f32 + 0.5,
                    y: (16 + row) as f32 + 0.5,
                })
                .collect();
            assert_eq!(points, expected, "{width} × {height}");
            assert!(!points.is_empty());
        }
    }

    #[test]
    fn a_histogram_counts_every_pixel_once() {
        // Out of range values too, and a number of pixels that is not a multiple
        // of those counted together.
        let image = GreyImage::from_fn(13, 11, |column, row| {
            [-3.0, 0.0, 7.99, 8.0, 254.9, 255.0, 300.0, f32::NAN][(column + row) % 8]
        });
        let mut expected = [0_u32; HISTOGRAM_BIN_COUNT];
        for value in image.values() {
            expected[((value.max(0.0) / 8.0) as usize).min(31)] += 1;
        }
        let histogram = BrightnessHistogram::of(&image);
        assert_eq!(histogram.counts, expected);
        assert_eq!(histogram.pixel_count, 143);
    }

    #[test]
    fn frames_made_ready_and_followed_in_parts_give_the_same_motions() {
        let frame_at = |index: usize| {
            GreyImage::from_fn(320, 200, |column, row| {
                let (x, y) = (
                    column as f32 + 1.7 * index as f32,
                    row as f32 - 0.6 * index as f32,
                );
                // A cut in the middle.
                let brightness = if index < 4 { 20.0 } else { 150.0 };
                brightness + 90.0 * textured_value(x, y, 12.0, 5)
            })
        };
        let mut whole = CameraMotionEstimator::new();
        let mut in_parts = CameraMotionEstimator::new();
        let mut spent_frames = Vec::new();
        for index in 0..8 {
            let mut frame: CameraMotionFrame = spent_frames.pop().unwrap_or_default();
            frame
                .refill(|image| {
                    *image = frame_at(index);
                    Ok::<(), ()>(())
                })
                .unwrap();
            let motion = in_parts
                .push_prepared_frame(frame, |points| {
                    // More parts than a phone or a computer would use.
                    let parts = points.split(5);
                    assert_eq!(parts.len(), 5);
                    parts.iter().flat_map(PointsToFollow::follow).collect()
                })
                .unwrap();
            assert_eq!(motion, whole.push_frame(frame_at(index)).unwrap());
            assert_eq!(motion.is_some(), index != 0 && index != 4, "frame {index}");
            // Once a frame is compared with the one before, that one is given back.
            let spent = in_parts.take_spent_frame();
            assert_eq!(spent.is_some(), index >= 1, "frame {index}");
            assert!(in_parts.take_spent_frame().is_none(), "taken once");
            spent_frames.extend(spent);
        }
    }

    #[test]
    fn frames_of_another_size_or_without_pixels_are_refused() {
        let mut estimator = CameraMotionEstimator::new();
        estimator.push_frame(textured_image(160, 90)).unwrap();
        let refused = estimator.push_frame(textured_image(90, 160));
        assert!(matches!(
            refused,
            Err(CameraMotionError::FrameSizeChanged {
                expected_width: 160,
                ..
            })
        ));
        // A frame never filled shows nothing: refused too, not a panic.
        let empty =
            estimator.push_prepared_frame(CameraMotionFrame::default(), |points| points.follow());
        assert!(empty.is_err());
    }

    #[test]
    fn flat_cells_give_no_point() {
        // The left half is uniform, the right half textured.
        let image = GreyImage::from_fn(640, 360, |column, row| {
            if column < 320 {
                100.0
            } else {
                30.0 + 190.0 * textured_value(column as f32 + 0.5, row as f32 + 0.5, 12.0, 5)
            }
        });
        let points = points_worth_following(&image);
        // The cells straddling the middle may keep a point on the textured side.
        assert!(
            points.iter().all(|point| point.x > 320.0 - 3.0),
            "{points:?}"
        );
        assert!(points.len() >= 70, "{} points", points.len());
        assert!(points_worth_following(&GreyImage::from_fn(640, 360, |_, _| 80.0)).is_empty());
        assert!(points_worth_following(&GreyImage::from_fn(20, 20, |_, _| 80.0)).is_empty());
    }

    #[test]
    fn the_similarity_fit_recovers_a_known_transform() {
        let truth = SimilarityTransform {
            center: CENTER,
            shift_x_in_pixels: 4.25,
            shift_y_in_pixels: -2.5,
            rotation_in_degrees: 0.8,
            scale_factor: 1.012,
        };
        let pairs = pairs_moved_by(&truth);
        let fitted = least_squares_similarity(&pairs, CENTER).unwrap();
        assert_close(&fitted, &truth);
        let measured = fit_camera_motion(&pairs, pairs.len(), CENTER, 734.0, (0.0, 0.0)).unwrap();
        assert_close(&measured, &truth);
        // The same motion about another centre.
        let elsewhere = Point { x: 100.0, y: 50.0 };
        assert_close(
            &least_squares_similarity(&pairs, elsewhere).unwrap(),
            &truth.about(elsewhere),
        );
    }

    #[test]
    fn the_fit_ignores_a_third_of_outliers() {
        let truth = SimilarityTransform {
            center: CENTER,
            shift_x_in_pixels: -3.0,
            shift_y_in_pixels: 1.5,
            rotation_in_degrees: -0.6,
            scale_factor: 0.99,
        };
        let pairs: Vec<(Point, Point)> = pairs_moved_by(&truth)
            .into_iter()
            .enumerate()
            .map(|(index, (from, to))| {
                if index % 3 == 0 {
                    // Something moving on its own, a different way at each point.
                    let wander = (index as f32 * 1.7).sin() * 9.0;
                    (
                        from,
                        Point {
                            x: to.x + 12.0 + wander,
                            y: to.y - 7.0 + wander * 0.5,
                        },
                    )
                } else {
                    (from, to)
                }
            })
            .collect();
        let measured = fit_camera_motion(&pairs, pairs.len(), CENTER, 734.0, (0.0, 0.0)).unwrap();
        assert_close(&measured, &truth);
    }

    #[test]
    fn bunched_inliers_give_a_translation_only() {
        // Every point is in a small patch: a roll there looks like a shift.
        let truth = SimilarityTransform {
            center: CENTER,
            shift_x_in_pixels: 2.0,
            shift_y_in_pixels: 1.0,
            rotation_in_degrees: 0.3,
            scale_factor: 1.0,
        };
        let pairs: Vec<(Point, Point)> = (0..36)
            .map(|index| {
                let from = Point {
                    x: 500.0 + 6.0 * (index % 6) as f32,
                    y: 80.0 + 6.0 * (index / 6) as f32,
                };
                (from, truth.apply_to(from))
            })
            .collect();
        let measured = fit_camera_motion(&pairs, pairs.len(), CENTER, 734.0, (0.0, 0.0)).unwrap();
        assert_eq!(measured.rotation_in_degrees, 0.0);
        assert_eq!(measured.scale_factor, 1.0);
        let (expected_x, expected_y) = median_shift_of(&pairs);
        assert_eq!(
            (measured.shift_x_in_pixels, measured.shift_y_in_pixels),
            (expected_x, expected_y)
        );
    }

    #[test]
    fn a_wide_group_beats_a_slightly_larger_compact_one() {
        // A steady shot (the background drifts by -0.7 px) while a textured object,
        // holding a few more points than the background, crosses it at 5.5 px.
        let background = SimilarityTransform {
            shift_x_in_pixels: -0.7,
            ..SimilarityTransform::identity_about(CENTER)
        };
        // The background's points are on a ring around the object.
        let ring_points = (0..30).map(|index| {
            let angle = std::f32::consts::TAU * index as f32 / 30.0;
            Point {
                x: CENTER.x + 160.0 * angle.cos(),
                y: CENTER.y + 160.0 * angle.sin(),
            }
        });
        let mut pairs: Vec<(Point, Point)> = ring_points
            .map(|from| (from, background.apply_to(from)))
            .collect();
        pairs.extend((0..36).map(|index| {
            let from = Point {
                x: 280.0 + 12.0 * (index % 6) as f32,
                y: 140.0 + 12.0 * (index / 6) as f32,
            };
            (
                from,
                Point {
                    x: from.x + 5.5,
                    y: from.y,
                },
            )
        }));
        // The median follows the object; the previous frame's motion finds the
        // background, nearly as large and much wider.
        let measured = fit_camera_motion(&pairs, pairs.len(), CENTER, 734.0, (-0.7, 0.0)).unwrap();
        assert_close(&measured, &background);
    }

    #[test]
    fn too_few_or_disagreeing_points_give_no_motion() {
        let truth = SimilarityTransform::identity_about(CENTER);
        let pairs = pairs_moved_by(&truth);
        assert!(fit_camera_motion(&pairs[..7], 7, CENTER, 734.0, (0.0, 0.0)).is_none());
        // Most points tried were lost.
        assert!(fit_camera_motion(&pairs[..40], 200, CENTER, 734.0, (0.0, 0.0)).is_none());
        // A roll of 8° in one frame is not a shake: no similarity is trusted, and
        // only the shift of the followed points is kept (none here).
        let rolled = SimilarityTransform {
            rotation_in_degrees: 8.0,
            ..truth
        };
        let kept =
            fit_camera_motion(&pairs_moved_by(&rolled), 192, CENTER, 734.0, (0.0, 0.0)).unwrap();
        assert_eq!(kept.rotation_in_degrees, 0.0);
        assert_eq!(kept.scale_factor, 1.0);
        assert!(kept.shift_x_in_pixels.hypot(kept.shift_y_in_pixels) < 1.0);
    }

    #[test]
    fn a_change_of_brightness_everywhere_is_a_cut() {
        let image = textured_image(320, 180);
        let darker = GreyImage::from_fn(320, 180, |column, row| image.value(column, row) * 0.4);
        let same = BrightnessHistogram::of(&image);
        assert_eq!(same.intersection_with(&same), 1.0);
        assert!(same.intersection_with(&BrightnessHistogram::of(&darker)) < 0.5);
    }
}
