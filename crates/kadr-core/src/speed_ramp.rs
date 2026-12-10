//! Speed curves (ramps): a media clip whose speed changes along it (decision
//! record 0115).
//!
//! Instead of one constant [`PlaybackSpeed`], a clip may follow **speed
//! keyframes** ([`SpeedKeyframe`]): each one sets the speed at a moment, and
//! between two of them the speed follows the first one's
//! [`SpeedInterpolation`], the keyframe curves of decision record 0054 whose
//! integral is a polynomial (linear, eased, hold). Before the first keyframe
//! the speed is the first one's, after the last one the last one's.
//!
//! The moment of the file a clip shows is the **exact integral** of its speed:
//! how much of the file has played since the clip started. It is computed with
//! integers of any size (an eased stretch gives a polynomial of degree four in
//! ticks, too large for 128 bits), never with floating-point numbers, then
//! rounded down to a tick. Every interface, the export and Android agree to the
//! tick, and nothing drifts along a long clip.
//!
//! The keyframes live in **curve time**, and a clip shows a window of its curve
//! ([`SpeedRamp`]): splitting a clip gives both parts the same curve, each with
//! its own window, so each part shows exactly what the clip showed, even in the
//! middle of an eased stretch, which no new keyframe could describe exactly.
//! The source moment is always counted from the curve's start, so the rounding
//! to ticks happens at the same places in every part.

use std::cmp::Ordering;
use std::fmt;
use std::sync::Arc;

use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{One, Signed};
use serde::{Deserialize, Serialize};

use crate::clip::PlaybackSpeed;
use crate::time::TimeSpan;

/// Speed keyframes hold whole thousandths: `1.5` is 1500.
const THOUSANDTHS_PER_UNIT: i128 = 1_000;

/// The most speed keyframes a curve may have: enough for any hand-made curve,
/// and it bounds the cost of finding a moment on it.
pub const MAXIMUM_SPEED_KEYFRAMES: usize = 64;

/// The latest moment of curve time a keyframe or a clip may reach: a day.
pub const LATEST_CURVE_TIME: TimeSpan = TimeSpan::from_whole_seconds(24 * 60 * 60);

/// How the speed travels from one speed keyframe to the next. The keyframe
/// curves whose integral is a polynomial (decision record 0115); Bézier curves
/// are left out, since the source moment shown would then come from a
/// numerical search instead of an exact sum.
///
/// Saved as `"linear"`, `"ease_in"`, `"ease_out"`, `"ease_in_out"` or `"hold"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedInterpolation {
    /// The speed changes at a steady rate.
    #[default]
    Linear,
    /// The speed starts changing slowly (p²).
    EaseIn,
    /// The speed changes fast, then settles (1 − (1 − p)²).
    EaseOut,
    /// Slowly, then fast, then slowly (3p² − 2p³).
    EaseInOut,
    /// The speed stays, then jumps to the next keyframe's.
    Hold,
}

impl SpeedInterpolation {
    /// Every curve, in display order.
    pub const ALL: [SpeedInterpolation; 5] = [
        SpeedInterpolation::Linear,
        SpeedInterpolation::EaseIn,
        SpeedInterpolation::EaseOut,
        SpeedInterpolation::EaseInOut,
        SpeedInterpolation::Hold,
    ];

    /// The name used in files and tools, for example `"ease_in"`.
    pub fn name(self) -> &'static str {
        match self {
            SpeedInterpolation::Linear => "linear",
            SpeedInterpolation::EaseIn => "ease_in",
            SpeedInterpolation::EaseOut => "ease_out",
            SpeedInterpolation::EaseInOut => "ease_in_out",
            SpeedInterpolation::Hold => "hold",
        }
    }

    /// The share of the speed change done when `progress` (0 to 1) of the time
    /// between the keyframes has passed. **For display only**: the source
    /// moment comes from the exact integral.
    pub fn eased_progress(self, progress: f64) -> f64 {
        let p = progress.clamp(0.0, 1.0);
        match self {
            SpeedInterpolation::Linear => p,
            SpeedInterpolation::EaseIn => p * p,
            SpeedInterpolation::EaseOut => 1.0 - (1.0 - p) * (1.0 - p),
            SpeedInterpolation::EaseInOut => p * p * (3.0 - 2.0 * p),
            SpeedInterpolation::Hold => 0.0,
        }
    }
}

/// The speed at one moment of a speed curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpeedKeyframe {
    /// When: curve time in a stored curve ([`SpeedCurve`]), clip time in what
    /// [`SpeedRamp::keyframes_in_clip`] gives.
    pub time_offset: TimeSpan,
    /// The speed there, a whole number of thousandths from 0.1 to 16.
    pub speed: PlaybackSpeed,
    /// How the speed reaches the next keyframe.
    pub interpolation_to_next: SpeedInterpolation,
}

/// Speed keyframes, sorted by time, with at most one per moment. The rules
/// (at least one keyframe, at most [`MAXIMUM_SPEED_KEYFRAMES`], strictly
/// increasing times up to [`LATEST_CURVE_TIME`], whole thousandths) are
/// checked by [`SpeedCurve::new`] and, for loaded files, by the project
/// validation ([`SpeedCurve::problem`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpeedCurve {
    keyframes: Vec<SpeedKeyframe>,
}

/// Why a speed curve or the shape asked for one is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{reason}")]
pub struct SpeedCurveError {
    /// What is wrong, for people and for Claude.
    pub reason: String,
}

impl SpeedCurveError {
    fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

impl SpeedCurve {
    /// A curve through `keyframes`, sorted by time.
    ///
    /// # Errors
    ///
    /// When the keyframes break a rule (see [`SpeedCurve`]).
    pub fn new(mut keyframes: Vec<SpeedKeyframe>) -> Result<Self, SpeedCurveError> {
        keyframes.sort_by_key(|keyframe| keyframe.time_offset);
        let curve = Self { keyframes };
        match curve.problem() {
            Some(problem) => Err(SpeedCurveError::new(problem)),
            None => Ok(curve),
        }
    }

    /// The keyframes, sorted by time.
    pub fn keyframes(&self) -> &[SpeedKeyframe] {
        &self.keyframes
    }

    /// What breaks the rules of a speed curve, if anything.
    pub fn problem(&self) -> Option<String> {
        if self.keyframes.is_empty() {
            return Some("a speed curve needs at least one speed keyframe".to_string());
        }
        if self.keyframes.len() > MAXIMUM_SPEED_KEYFRAMES {
            return Some(format!(
                "a speed curve has at most {MAXIMUM_SPEED_KEYFRAMES} speed keyframes, not {}",
                self.keyframes.len()
            ));
        }
        if let Some(pair) = self
            .keyframes
            .windows(2)
            .find(|pair| pair[0].time_offset >= pair[1].time_offset)
        {
            return Some(format!(
                "two speed keyframes are at the same moment ({})",
                pair[1].time_offset
            ));
        }
        if let Some(late) = self
            .keyframes
            .iter()
            .find(|keyframe| keyframe.time_offset > LATEST_CURVE_TIME)
        {
            return Some(format!(
                "a speed keyframe is at {}, later than the {} a speed curve covers",
                late.time_offset, LATEST_CURVE_TIME
            ));
        }
        self.keyframes
            .iter()
            .find(|keyframe| keyframe.speed.in_thousandths().is_none())
            .map(|keyframe| {
                format!(
                    "the speed {} is not a whole number of thousandths",
                    keyframe.speed
                )
            })
    }

    /// The speed at `curve_time`, **for display only**.
    pub fn speed_at(&self, curve_time: TimeSpan) -> f64 {
        let (Some(first), Some(last)) = (self.keyframes.first(), self.keyframes.last()) else {
            return 1.0;
        };
        if curve_time <= first.time_offset {
            return first.speed.as_multiplier();
        }
        if curve_time >= last.time_offset {
            return last.speed.as_multiplier();
        }
        let next_index = self
            .keyframes
            .partition_point(|keyframe| keyframe.time_offset <= curve_time);
        let (previous, next) = (self.keyframes[next_index - 1], self.keyframes[next_index]);
        let elapsed = curve_time
            .checked_sub(previous.time_offset)
            .unwrap_or(TimeSpan::ZERO);
        let length = next
            .time_offset
            .checked_sub(previous.time_offset)
            .unwrap_or(TimeSpan::ZERO);
        let progress = previous
            .interpolation_to_next
            .eased_progress(elapsed.fraction_of(length));
        let (from, to) = (previous.speed.as_multiplier(), next.speed.as_multiplier());
        from + (to - from) * progress
    }

    /// The interpolation in effect at `curve_time`: the last keyframe's at or
    /// before it, or the first keyframe's before the curve starts.
    fn interpolation_at(&self, curve_time: TimeSpan) -> SpeedInterpolation {
        self.keyframes
            .iter()
            .rev()
            .find(|keyframe| keyframe.time_offset <= curve_time)
            .or(self.keyframes.first())
            .map_or(SpeedInterpolation::Linear, |keyframe| {
                keyframe.interpolation_to_next
            })
    }

    /// How much of the file plays from curve time 0 to `curve_time`, in exact
    /// ticks. Before curve time 0 (a negative `curve_time`, for a clip shown
    /// past its start), the file goes back at the first keyframe's speed.
    fn distance_to(&self, curve_time: i128) -> ExactTicks {
        let Some(first) = self.keyframes.first() else {
            return ExactTicks::whole(curve_time);
        };
        let first_time = i128::from(first.time_offset.ticks());
        let first_speed = thousandths_of(first.speed);
        if curve_time <= first_time {
            return ExactTicks::new(
                BigInt::from(first_speed) * BigInt::from(curve_time),
                BigInt::from(THOUSANDTHS_PER_UNIT),
            );
        }
        // Whole stretches before `curve_time`, in sixths of thousandths of a
        // tick: every stretch's integral is a whole number of those.
        let mut sixths = 6 * first_speed * first_time;
        for pair in self.keyframes.windows(2) {
            let (start, end) = (pair[0], pair[1]);
            let start_time = i128::from(start.time_offset.ticks());
            let end_time = i128::from(end.time_offset.ticks());
            let stretch = Stretch {
                start_speed: thousandths_of(start.speed),
                speed_change: thousandths_of(end.speed) - thousandths_of(start.speed),
                length: end_time - start_time,
                interpolation: start.interpolation_to_next,
            };
            if curve_time < end_time {
                let (numerator, denominator) = stretch.partial_integral(curve_time - start_time);
                return ExactTicks::new(
                    BigInt::from(sixths) * &denominator + BigInt::from(6) * numerator,
                    BigInt::from(6 * THOUSANDTHS_PER_UNIT) * denominator,
                );
            }
            sixths += stretch.whole_integral_in_sixths();
        }
        let last = self.keyframes[self.keyframes.len() - 1];
        let after_last = curve_time - i128::from(last.time_offset.ticks());
        ExactTicks::new(
            BigInt::from(sixths) + BigInt::from(6 * thousandths_of(last.speed) * after_last),
            BigInt::from(6 * THOUSANDTHS_PER_UNIT),
        )
    }
}

/// A speed in thousandths (1.5 is 1500). The rules require whole thousandths;
/// anything else is rounded, which never happens in a valid project.
fn thousandths_of(speed: PlaybackSpeed) -> i128 {
    speed.in_thousandths().map_or_else(
        || (speed.as_multiplier() * THOUSANDTHS_PER_UNIT as f64).round() as i128,
        i128::from,
    )
}

/// One stretch of a speed curve, between two keyframes, in thousandths of a
/// speed and in ticks.
struct Stretch {
    start_speed: i128,
    speed_change: i128,
    length: i128,
    interpolation: SpeedInterpolation,
}

impl Stretch {
    /// The file played over the whole stretch, in sixths of thousandths of a
    /// tick (always whole).
    fn whole_integral_in_sixths(&self) -> i128 {
        let (speed, change, length) = (self.start_speed, self.speed_change, self.length);
        let base = 6 * speed * length;
        match self.interpolation {
            SpeedInterpolation::Hold => base,
            SpeedInterpolation::Linear => base + 3 * change * length,
            SpeedInterpolation::EaseIn => base + 2 * change * length,
            SpeedInterpolation::EaseOut => base + 4 * change * length,
            SpeedInterpolation::EaseInOut => base + 3 * change * length,
        }
    }

    /// The file played over the first `elapsed` ticks of the stretch, in
    /// thousandths of a tick, as a numerator and a positive denominator.
    ///
    /// With `L` the stretch's length, `u` the time elapsed, `k` the start speed
    /// and `Δk` the change, the speed is `k + Δk·e(u/L)` and its integral
    /// `k·u + Δk·L·E(u/L)`, where `E` is the integral of the curve `e`:
    /// `p²/2` (linear), `p³/3` (ease in), `p² − p³/3` (ease out),
    /// `p³ − p⁴/2` (ease in-out), 0 (hold).
    fn partial_integral(&self, elapsed: i128) -> (BigInt, BigInt) {
        let speed = BigInt::from(self.start_speed);
        let change = BigInt::from(self.speed_change);
        let length = BigInt::from(self.length);
        let u = BigInt::from(elapsed);
        let steady = &speed * &u;
        match self.interpolation {
            SpeedInterpolation::Hold => (steady, BigInt::one()),
            SpeedInterpolation::Linear => {
                let denominator = BigInt::from(2) * &length;
                (&steady * &denominator + change * &u * &u, denominator)
            }
            SpeedInterpolation::EaseIn => {
                let denominator = BigInt::from(3) * &length * &length;
                (&steady * &denominator + change * &u * &u * &u, denominator)
            }
            SpeedInterpolation::EaseOut => {
                let denominator = BigInt::from(3) * &length * &length;
                let curve = &u * &u * (BigInt::from(3) * &length - &u);
                (&steady * &denominator + change * curve, denominator)
            }
            SpeedInterpolation::EaseInOut => {
                let denominator = BigInt::from(2) * &length * &length * &length;
                let curve = &u * &u * &u * (BigInt::from(2) * &length - &u);
                (&steady * &denominator + change * curve, denominator)
            }
        }
    }
}

/// A number of ticks as an exact fraction (positive denominator).
struct ExactTicks {
    numerator: BigInt,
    denominator: BigInt,
}

impl ExactTicks {
    fn new(numerator: BigInt, denominator: BigInt) -> Self {
        if denominator.is_negative() {
            Self {
                numerator: -numerator,
                denominator: -denominator,
            }
        } else {
            Self {
                numerator,
                denominator,
            }
        }
    }

    fn whole(ticks: i128) -> Self {
        Self::new(BigInt::from(ticks), BigInt::one())
    }

    /// Rounded down to a whole tick.
    fn floor(&self) -> i128 {
        saturated(&self.numerator.div_floor(&self.denominator))
    }

    /// Rounded up to a whole tick.
    fn ceil(&self) -> i128 {
        saturated(&-((-&self.numerator).div_floor(&self.denominator)))
    }

    /// How this compares with a whole number of ticks.
    fn compare_with(&self, ticks: i128) -> Ordering {
        self.numerator
            .cmp(&(BigInt::from(ticks) * &self.denominator))
    }
}

/// `value` as an `i128`, saturating (never reached with real curves).
fn saturated(value: &BigInt) -> i128 {
    i128::try_from(value).unwrap_or(if value.is_negative() {
        i128::MIN
    } else {
        i128::MAX
    })
}

/// The ticks of a span, as a signed number.
fn signed_ticks(span: TimeSpan) -> i128 {
    i128::from(span.ticks())
}

/// `ticks` as a span: negative values give zero, too large ones the largest span.
pub(crate) fn span_of_signed_ticks(ticks: i128) -> TimeSpan {
    TimeSpan::from_ticks(u64::try_from(ticks.max(0)).unwrap_or(u64::MAX))
}

/// The part of a speed curve a clip shows: from `curve_time_at_clip_start`, for
/// `timeline_duration` (decision record 0115). The clip's length is stored, so
/// splitting and trimming keep it exact; its source range is derived from it
/// (the project validation checks it matches, [`SpeedRamp::source_span`]).
///
/// Parts of a split clip share their curve without copying it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpeedRamp {
    /// The speed keyframes, in curve time.
    pub curve: Arc<SpeedCurve>,
    /// The moment of the curve at the clip's start.
    pub curve_time_at_clip_start: TimeSpan,
    /// How long the clip lasts on the timeline.
    pub timeline_duration: TimeSpan,
}

impl SpeedRamp {
    /// A ramp following `curve` from its start, for a clip playing
    /// `source_span` of its file: it lasts as long as the curve takes to play
    /// that much, rounded down to a tick, so its [`Self::source_span`] may be a
    /// little shorter than asked (never longer).
    pub fn playing_source_span(curve: SpeedCurve, source_span: TimeSpan) -> Self {
        let mut ramp = Self {
            curve: Arc::new(curve),
            curve_time_at_clip_start: TimeSpan::ZERO,
            timeline_duration: TimeSpan::ZERO,
        };
        ramp.timeline_duration = ramp.duration_playing(source_span);
        ramp
    }

    /// The curve's distance (exact) at `time_in_clip` ticks from the clip's start.
    fn distance_at(&self, time_in_clip: i128) -> ExactTicks {
        self.curve
            .distance_to(signed_ticks(self.curve_time_at_clip_start) + time_in_clip)
    }

    /// The file played before the clip's start, counted from the curve's start,
    /// rounded down: the origin of the clip's own source offsets.
    fn distance_at_clip_start(&self) -> i128 {
        self.distance_at(0).floor()
    }

    /// How much of the file has played `time_in_clip` ticks after the clip's
    /// start, rounded down: negative before the start, and going on past the
    /// end at the curve's last speed. The source moment shown is the clip's
    /// first source moment plus this (forwards).
    pub fn source_offset_continued_at(&self, time_in_clip: i128) -> i128 {
        self.distance_at(time_in_clip).floor() - self.distance_at_clip_start()
    }

    /// How much of the file has played `time_in_clip` after the clip's start,
    /// rounded down.
    pub fn source_offset_at(&self, time_in_clip: TimeSpan) -> TimeSpan {
        span_of_signed_ticks(self.source_offset_continued_at(signed_ticks(time_in_clip)))
    }

    /// How much of the file the first `time_in_clip` of the clip plays, rounded
    /// up: the source range of a part of the clip ending there.
    pub fn source_span_until(&self, time_in_clip: TimeSpan) -> TimeSpan {
        span_of_signed_ticks(
            self.distance_at(signed_ticks(time_in_clip)).ceil() - self.distance_at_clip_start(),
        )
    }

    /// How much of the file the whole clip plays: its source range's length.
    pub fn source_span(&self) -> TimeSpan {
        self.source_span_until(self.timeline_duration)
    }

    /// The longest time from the clip's start (and from this ramp's curve
    /// moment) that plays at most `source_span` of the file.
    fn duration_playing(&self, source_span: TimeSpan) -> TimeSpan {
        let limit = signed_ticks(source_span) + self.distance_at_clip_start();
        span_of_signed_ticks(self.last_time_in_clip_within(limit))
    }

    /// The latest moment from the clip's start (ticks, maybe negative) whose
    /// exact distance from the curve's start is at most `distance_limit`.
    fn last_time_in_clip_within(&self, distance_limit: i128) -> i128 {
        // The speed is at least 0.1, so the distance changes by at least a
        // tick every ten ticks: the answer is within ten times the gap.
        let gap = (distance_limit - self.distance_at_clip_start()).abs();
        let reach = gap.saturating_mul(10).saturating_add(10);
        let (mut low, mut high) = (-reach, reach);
        // Invariant: distance(low) ≤ limit < distance(high).
        while self.distance_at(low).compare_with(distance_limit) == Ordering::Greater {
            low = low.saturating_mul(2);
        }
        while self.distance_at(high).compare_with(distance_limit) != Ordering::Greater {
            high = high.saturating_mul(2);
        }
        while high - low > 1 {
            let middle = low + (high - low) / 2;
            if self.distance_at(middle).compare_with(distance_limit) == Ordering::Greater {
                high = middle;
            } else {
                low = middle;
            }
        }
        low
    }

    /// The last moment from the clip's start (ticks, maybe negative or past
    /// its end) whose source offset ([`Self::source_offset_continued_at`],
    /// before rounding) is at most `source_offset`: the moment that starts
    /// showing it, as [`PlaybackSpeed::timeline_span_for_source_span`] does for
    /// a constant speed.
    pub fn time_in_clip_reaching(&self, source_offset: i128) -> i128 {
        self.last_time_in_clip_within(source_offset + self.distance_at_clip_start())
    }

    /// The ramp of the part of the clip from `start` (clip time) lasting
    /// `duration`: the same curve, another window.
    pub fn window(&self, start: TimeSpan, duration: TimeSpan) -> Self {
        Self {
            curve: Arc::clone(&self.curve),
            curve_time_at_clip_start: self.curve_time_at_clip_start + start,
            timeline_duration: duration,
        }
    }

    /// The ramp of the clip once its start moved `added` earlier, the end
    /// staying: the window grows into the curve. Before the curve's start, the
    /// curve is moved later and the speed there is its first keyframe's; it
    /// moves by a whole number of steps of that speed's fraction, so the file
    /// moments shown stay exactly the same.
    pub fn extended_earlier(&self, added: TimeSpan) -> Self {
        let duration = self.timeline_duration + added;
        if let Some(start) = self.curve_time_at_clip_start.checked_sub(added) {
            return Self {
                curve: Arc::clone(&self.curve),
                curve_time_at_clip_start: start,
                timeline_duration: duration,
            };
        }
        let missing = added.ticks() - self.curve_time_at_clip_start.ticks();
        let first_speed = self.curve.keyframes.first().map_or(1, |keyframe| {
            u64::try_from(thousandths_of(keyframe.speed)).unwrap_or(1)
        });
        let step = 1_000 / first_speed.gcd(&1_000);
        let shift = missing.div_ceil(step) * step;
        let shifted_keyframes = self
            .curve
            .keyframes
            .iter()
            .map(|keyframe| SpeedKeyframe {
                time_offset: keyframe.time_offset + TimeSpan::from_ticks(shift),
                ..*keyframe
            })
            .collect();
        Self {
            curve: Arc::new(SpeedCurve {
                keyframes: shifted_keyframes,
            }),
            curve_time_at_clip_start: TimeSpan::from_ticks(shift - missing),
            timeline_duration: duration,
        }
    }

    /// The speed `time_in_clip` after the clip's start, **for display only**.
    pub fn speed_at(&self, time_in_clip: TimeSpan) -> f64 {
        self.curve
            .speed_at(self.curve_time_at_clip_start + time_in_clip)
    }

    /// The speed keyframes as the clip shows them, in clip time: those inside
    /// the clip, and at its two edges the speed there (to the thousandth) when
    /// no keyframe is, so that editing them changes nothing else.
    pub fn keyframes_in_clip(&self) -> Vec<SpeedKeyframe> {
        let clip_start = self.curve_time_at_clip_start;
        let clip_end = clip_start + self.timeline_duration;
        let edge = |curve_time: TimeSpan| SpeedKeyframe {
            time_offset: curve_time.checked_sub(clip_start).unwrap_or(TimeSpan::ZERO),
            speed: PlaybackSpeed::from_multiplier(self.curve.speed_at(curve_time).clamp(
                PlaybackSpeed::SLOWEST_MULTIPLIER,
                PlaybackSpeed::FASTEST_MULTIPLIER,
            ))
            .unwrap_or(PlaybackSpeed::NORMAL),
            interpolation_to_next: self.curve.interpolation_at(curve_time),
        };
        let inside: Vec<SpeedKeyframe> = self
            .curve
            .keyframes
            .iter()
            .filter(|keyframe| {
                clip_start <= keyframe.time_offset && keyframe.time_offset <= clip_end
            })
            .map(|keyframe| SpeedKeyframe {
                time_offset: keyframe
                    .time_offset
                    .checked_sub(clip_start)
                    .unwrap_or(TimeSpan::ZERO),
                ..*keyframe
            })
            .collect();
        let mut keyframes = Vec::with_capacity(inside.len() + 2);
        if inside
            .first()
            .is_none_or(|first| !first.time_offset.is_zero())
        {
            keyframes.push(edge(clip_start));
        }
        keyframes.extend(inside);
        if keyframes
            .last()
            .is_none_or(|last| last.time_offset < self.timeline_duration)
        {
            keyframes.push(edge(clip_end));
        }
        keyframes
    }

    /// The slowest and fastest speeds of the curve inside the clip, **for
    /// display**.
    pub fn speed_range(&self) -> (f64, f64) {
        self.keyframes_in_clip().iter().fold(
            (f64::INFINITY, f64::NEG_INFINITY),
            |(slowest, fastest), keyframe| {
                let speed = keyframe.speed.as_multiplier();
                (slowest.min(speed), fastest.max(speed))
            },
        )
    }
}

/// A speed keyframe placed by its share of the clip, for shapes given before
/// the clip's length is known (presets, the app's curve editor, Claude).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeedShapePoint {
    /// Where, from 0 (the clip's start) to 1 (its end).
    pub position: f64,
    /// The speed there.
    pub speed: PlaybackSpeed,
    /// How the speed reaches the next point.
    pub interpolation_to_next: SpeedInterpolation,
}

/// Ticks given to each unit of a shape's positions to measure its mean speed.
const SHAPE_MEASURING_TICKS: u64 = 1_000_000_000;

/// The speed curve following `shape` over a clip that plays `source_span` of
/// its file: each point is placed at its share of the length the clip will
/// have at those speeds.
///
/// # Errors
///
/// When the shape is empty, has more than [`MAXIMUM_SPEED_KEYFRAMES`] points, or
/// positions that are not increasing numbers from 0 to 1.
pub fn speed_curve_fitting(
    shape: &[SpeedShapePoint],
    source_span: TimeSpan,
) -> Result<SpeedCurve, SpeedCurveError> {
    check_shape(shape)?;
    // The mean speed, from a curve laid over a known length.
    let measuring_curve = curve_over(shape, TimeSpan::from_ticks(SHAPE_MEASURING_TICKS))?;
    let measured_distance = measuring_curve
        .distance_to(i128::from(SHAPE_MEASURING_TICKS))
        .floor()
        .max(1);
    let mean_speed = measured_distance as f64 / SHAPE_MEASURING_TICKS as f64;
    let estimated_length = (source_span.ticks() as f64 / mean_speed)
        .round()
        .min(LATEST_CURVE_TIME.ticks() as f64);
    curve_over(shape, TimeSpan::from_ticks(estimated_length as u64))
}

/// The curve with `shape`'s points placed along `length`.
fn curve_over(shape: &[SpeedShapePoint], length: TimeSpan) -> Result<SpeedCurve, SpeedCurveError> {
    let mut keyframes: Vec<SpeedKeyframe> = Vec::with_capacity(shape.len());
    for point in shape {
        let time_offset =
            TimeSpan::from_ticks((length.ticks() as f64 * point.position).round() as u64);
        // Points closer than a tick (a very short clip) keep the later one.
        if keyframes
            .last()
            .is_some_and(|last| last.time_offset >= time_offset)
        {
            keyframes.pop();
        }
        keyframes.push(SpeedKeyframe {
            time_offset,
            speed: point.speed,
            interpolation_to_next: point.interpolation_to_next,
        });
    }
    SpeedCurve::new(keyframes)
}

/// Checks a shape's points.
fn check_shape(shape: &[SpeedShapePoint]) -> Result<(), SpeedCurveError> {
    if shape.is_empty() {
        return Err(SpeedCurveError::new(
            "a speed curve needs at least one point",
        ));
    }
    if shape.len() > MAXIMUM_SPEED_KEYFRAMES {
        return Err(SpeedCurveError::new(format!(
            "a speed curve has at most {MAXIMUM_SPEED_KEYFRAMES} points, not {}",
            shape.len()
        )));
    }
    if let Some(point) = shape
        .iter()
        .find(|point| !(point.position.is_finite() && (0.0..=1.0).contains(&point.position)))
    {
        return Err(SpeedCurveError::new(format!(
            "a point's position must be from 0 (the clip's start) to 1 (its end), not {}",
            point.position
        )));
    }
    if shape
        .windows(2)
        .any(|pair| pair[0].position >= pair[1].position)
    {
        return Err(SpeedCurveError::new(
            "the points' positions must increase, each point after the previous one",
        ));
    }
    if let Some(point) = shape
        .iter()
        .find(|point| point.speed.in_thousandths().is_none())
    {
        return Err(SpeedCurveError::new(format!(
            "the speed {} is not a whole number of thousandths",
            point.speed
        )));
    }
    Ok(())
}

/// Ready-made speed curves, like those of other editors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedRampPreset {
    /// Fast and slow by turns, for a lively sequence of shots.
    Montage,
    /// Fast, a long slow-motion moment in the middle, fast again.
    Hero,
    /// Normal, then nearly frozen for a long while, then normal ("bullet time").
    Bullet,
    /// Starts very fast and settles to normal speed.
    FlashIn,
    /// Normal speed, then very fast at the end.
    FlashOut,
}

impl SpeedRampPreset {
    /// Every preset, in display order.
    pub const ALL: [SpeedRampPreset; 5] = [
        SpeedRampPreset::Montage,
        SpeedRampPreset::Hero,
        SpeedRampPreset::Bullet,
        SpeedRampPreset::FlashIn,
        SpeedRampPreset::FlashOut,
    ];

    /// The name used in tools, for example `"flash_in"`.
    pub fn name(self) -> &'static str {
        match self {
            SpeedRampPreset::Montage => "montage",
            SpeedRampPreset::Hero => "hero",
            SpeedRampPreset::Bullet => "bullet",
            SpeedRampPreset::FlashIn => "flash_in",
            SpeedRampPreset::FlashOut => "flash_out",
        }
    }

    /// The preset's points (position from 0 to 1, speed, curve to the next).
    pub fn shape(self) -> Vec<SpeedShapePoint> {
        use SpeedInterpolation::{EaseIn, EaseInOut, EaseOut, Linear};
        let points: &[(f64, u32, SpeedInterpolation)] = match self {
            SpeedRampPreset::Montage => &[
                (0.0, 1_000, EaseInOut),
                (0.2, 3_000, EaseInOut),
                (0.45, 500, EaseInOut),
                (0.7, 3_000, EaseInOut),
                (1.0, 1_000, Linear),
            ],
            SpeedRampPreset::Hero => &[
                (0.0, 2_500, EaseInOut),
                (0.35, 300, Linear),
                (0.65, 300, EaseInOut),
                (1.0, 2_500, Linear),
            ],
            SpeedRampPreset::Bullet => &[
                (0.0, 1_000, EaseOut),
                (0.25, 200, Linear),
                (0.75, 200, EaseIn),
                (1.0, 1_000, Linear),
            ],
            SpeedRampPreset::FlashIn => &[
                (0.0, 5_000, EaseOut),
                (0.4, 1_000, Linear),
                (1.0, 1_000, Linear),
            ],
            SpeedRampPreset::FlashOut => &[
                (0.0, 1_000, Linear),
                (0.6, 1_000, EaseIn),
                (1.0, 5_000, Linear),
            ],
        };
        points
            .iter()
            .map(
                |&(position, thousandths, interpolation_to_next)| SpeedShapePoint {
                    position,
                    speed: PlaybackSpeed::from_fraction(thousandths, 1_000)
                        .unwrap_or(PlaybackSpeed::NORMAL),
                    interpolation_to_next,
                },
            )
            .collect()
    }
}

impl fmt::Display for SpeedRampPreset {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::TICKS_PER_SECOND;

    fn seconds(value: u64) -> TimeSpan {
        TimeSpan::from_whole_seconds(value)
    }

    fn speed(multiplier: f64) -> PlaybackSpeed {
        PlaybackSpeed::from_multiplier(multiplier).unwrap()
    }

    fn keyframe(at: TimeSpan, multiplier: f64, interpolation: SpeedInterpolation) -> SpeedKeyframe {
        SpeedKeyframe {
            time_offset: at,
            speed: speed(multiplier),
            interpolation_to_next: interpolation,
        }
    }

    /// 1× at 0 s rising to 3× at 2 s, then steady.
    fn rising(interpolation: SpeedInterpolation) -> SpeedCurve {
        SpeedCurve::new(vec![
            keyframe(TimeSpan::ZERO, 1.0, interpolation),
            keyframe(seconds(2), 3.0, SpeedInterpolation::Linear),
        ])
        .unwrap()
    }

    /// The exact distance, in seconds, as a fraction for the assertions.
    fn distance_in_seconds(curve: &SpeedCurve, at: TimeSpan) -> (i128, i128) {
        let distance = curve.distance_to(signed_ticks(at));
        (distance.floor(), distance.ceil())
    }

    #[test]
    fn the_integral_of_each_curve_is_exact() {
        let second = i128::from(TICKS_PER_SECOND);
        // Over the 2 s stretch from 1× to 3×, the mean speed is
        // 1 + 2·∫e: linear 2, ease in 1 + 2/3, ease out 1 + 4/3, ease in-out 2, hold 1.
        let expected = [
            (SpeedInterpolation::Linear, 4 * second),
            (SpeedInterpolation::EaseIn, 2 * second + 4 * second / 3),
            (SpeedInterpolation::EaseOut, 2 * second + 8 * second / 3),
            (SpeedInterpolation::EaseInOut, 4 * second),
            (SpeedInterpolation::Hold, 2 * second),
        ];
        for (interpolation, ticks) in expected {
            let (floor, ceil) = distance_in_seconds(&rising(interpolation), seconds(2));
            assert_eq!((floor, ceil), (ticks, ticks), "{interpolation:?}");
        }
        // Past the last keyframe, 3× steady.
        let (floor, _) = distance_in_seconds(&rising(SpeedInterpolation::Linear), seconds(3));
        assert_eq!(floor, 7 * second);
    }

    #[test]
    fn a_moment_inside_an_eased_stretch_is_exact() {
        let curve = rising(SpeedInterpolation::EaseInOut);
        // At 1 s (p = ½): ∫₀¹ (1 + 2(3p² − 2p³)) over 2 s… = 1 s + 2·2 s·(p³ − p⁴/2)
        // = 1 + 4·(1/8 − 1/32) = 1 + 3/8 s.
        let expected = i128::from(TICKS_PER_SECOND) * 11 / 8;
        let distance = curve.distance_to(signed_ticks(seconds(1)));
        assert_eq!((distance.floor(), distance.ceil()), (expected, expected));
        // A moment giving a fraction of a tick rounds down and up.
        let odd = curve.distance_to(1);
        assert_eq!((odd.floor(), odd.ceil()), (1, 2));
    }

    #[test]
    fn a_ramp_lasts_as_long_as_its_curve_takes_to_play_its_range() {
        // 1× → 3× linearly over 2 s plays 4 s of the file.
        let ramp = SpeedRamp::playing_source_span(rising(SpeedInterpolation::Linear), seconds(4));
        assert_eq!(ramp.timeline_duration, seconds(2));
        assert_eq!(ramp.source_span(), seconds(4));
        assert_eq!(
            ramp.source_offset_at(seconds(1)),
            TimeSpan::from_milliseconds(1_500)
        );
        assert_eq!(
            ramp.time_in_clip_reaching(signed_ticks(TimeSpan::from_milliseconds(1_500))),
            signed_ticks(seconds(1))
        );
    }

    #[test]
    fn a_range_the_curve_cannot_end_on_exactly_is_rounded_down() {
        // At 3×, each tick plays three: a range of 10 ticks lasts 3 ticks and plays 9.
        let fast = SpeedCurve::new(vec![keyframe(
            TimeSpan::ZERO,
            3.0,
            SpeedInterpolation::Hold,
        )])
        .unwrap();
        let ramp = SpeedRamp::playing_source_span(fast, TimeSpan::from_ticks(10));
        assert_eq!(ramp.timeline_duration, TimeSpan::from_ticks(3));
        assert_eq!(ramp.source_span(), TimeSpan::from_ticks(9));
    }

    #[test]
    fn the_parts_of_a_window_show_exactly_what_the_whole_showed() {
        let ramp =
            SpeedRamp::playing_source_span(rising(SpeedInterpolation::EaseInOut), seconds(4));
        let cut = TimeSpan::from_ticks(signed_ticks(seconds(1)) as u64 + 12_345);
        let first = ramp.window(TimeSpan::ZERO, cut);
        let second = ramp.window(cut, ramp.timeline_duration.checked_sub(cut).unwrap());
        let start_of_second = ramp.source_offset_continued_at(signed_ticks(cut));
        for offset in [0_i128, 1, 7_777, 100_000_000, 600_000_000] {
            let whole = ramp.source_offset_continued_at(signed_ticks(cut) + offset);
            assert_eq!(
                start_of_second + second.source_offset_continued_at(offset),
                whole,
                "{offset}"
            );
        }
        // The first part's range ends where the second part's starts, give or
        // take the tick the rounding falls in.
        let first_end = signed_ticks(first.source_span());
        assert!(
            first_end - start_of_second <= 1,
            "{first_end} {start_of_second}"
        );
        assert_eq!(
            first.timeline_duration + second.timeline_duration,
            ramp.timeline_duration
        );
    }

    #[test]
    fn extending_before_the_curve_start_keeps_every_moment_shown() {
        let curve = SpeedCurve::new(vec![
            keyframe(TimeSpan::ZERO, 0.7, SpeedInterpolation::EaseIn),
            keyframe(seconds(1), 2.0, SpeedInterpolation::Linear),
        ])
        .unwrap();
        let ramp = SpeedRamp::playing_source_span(curve, seconds(3));
        let added = TimeSpan::from_ticks(1_234_567);
        let extended = ramp.extended_earlier(added);
        assert_eq!(extended.timeline_duration, ramp.timeline_duration + added);
        let shift = signed_ticks(added);
        let origin = extended.source_offset_continued_at(shift);
        // Before the old start, the first keyframe's speed: 0.7 tick a tick.
        assert!((origin - 864_197).abs() <= 1, "{origin}");
        for offset in [0_i128, 5, 99_999, 700_000_000] {
            assert_eq!(
                extended.source_offset_continued_at(shift + offset) - origin,
                ramp.source_offset_continued_at(offset),
                "{offset}"
            );
        }
    }

    #[test]
    fn curves_break_no_rule() {
        assert!(SpeedCurve::new(Vec::new()).is_err());
        let same_moment = SpeedCurve::new(vec![
            keyframe(seconds(1), 1.0, SpeedInterpolation::Linear),
            keyframe(seconds(1), 2.0, SpeedInterpolation::Linear),
        ]);
        assert!(same_moment.is_err());
        let third = SpeedCurve::new(vec![SpeedKeyframe {
            time_offset: TimeSpan::ZERO,
            speed: PlaybackSpeed::from_fraction(1, 3).unwrap(),
            interpolation_to_next: SpeedInterpolation::Linear,
        }]);
        assert!(third.is_err());
    }

    #[test]
    fn a_shape_is_fitted_to_the_length_it_gives() {
        for preset in SpeedRampPreset::ALL {
            let curve = speed_curve_fitting(&preset.shape(), seconds(10)).unwrap();
            let ramp = SpeedRamp::playing_source_span(curve, seconds(10));
            let last = ramp.curve.keyframes().last().unwrap().time_offset;
            let gap = last.ticks().abs_diff(ramp.timeline_duration.ticks());
            // The last point lands on the clip's end, within the rounding of
            // the mean speed.
            assert!(gap < TICKS_PER_SECOND / 1_000, "{preset}: {gap}");
            assert!(ramp.source_span() <= seconds(10));
            assert!(
                seconds(10).ticks() - ramp.source_span().ticks() < 20,
                "{preset}"
            );
        }
        let backwards = [
            SpeedShapePoint {
                position: 0.5,
                speed: speed(1.0),
                interpolation_to_next: SpeedInterpolation::Linear,
            },
            SpeedShapePoint {
                position: 0.2,
                speed: speed(2.0),
                interpolation_to_next: SpeedInterpolation::Linear,
            },
        ];
        assert!(speed_curve_fitting(&backwards, seconds(1)).is_err());
    }

    #[test]
    fn the_keyframes_shown_in_a_window_include_its_edges() {
        let ramp = SpeedRamp::playing_source_span(rising(SpeedInterpolation::Linear), seconds(4));
        let part = ramp.window(seconds(1), seconds(1));
        let shown = part.keyframes_in_clip();
        let summary: Vec<(TimeSpan, f64)> = shown
            .iter()
            .map(|keyframe| (keyframe.time_offset, keyframe.speed.as_multiplier()))
            .collect();
        assert_eq!(summary, vec![(TimeSpan::ZERO, 2.0), (seconds(1), 3.0)]);
    }
}
