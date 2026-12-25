//! Conversions between FFmpeg timestamps and Kadr time.
//!
//! FFmpeg counts time in "time base" units, a fraction of a second that differs
//! per stream (for example 1/15360 or 1/48000). Kadr counts in ticks. All
//! conversions use 128-bit integers, so they are exact up to rounding down.

use ffmpeg_next::Rational;
use kadr_core::time::{FrameRate, TICKS_PER_SECOND, TimeSpan, Timestamp};

/// FFmpeg's own time base for container-level timestamps: microseconds.
const FFMPEG_TICKS_PER_SECOND: i128 = 1_000_000;

/// The largest [`frame_time_rounding`]: in a stream counting in coarse units
/// (whole milliseconds in WebM), a frame time is still only put back on the
/// frame grid when it is within a millisecond of it.
const MAXIMUM_FRAME_TIME_ROUNDING: TimeSpan = TimeSpan::from_milliseconds(1);

/// The frame rate assumed when the file gives none.
pub(super) const FALLBACK_FRAMES_PER_SECOND: i64 = 30;

/// How far from its exact time a frame time stored in `time_base` units may
/// be, from rounding alone: one unit (rounded up to whole ticks), at most
/// [`MAXIMUM_FRAME_TIME_ROUNDING`].
pub(crate) fn frame_time_rounding(time_base: Rational) -> TimeSpan {
    let (numerator, denominator) = (
        u128::from(time_base.numerator().unsigned_abs()),
        u128::from(time_base.denominator().unsigned_abs()),
    );
    if numerator == 0 || denominator == 0 {
        return TimeSpan::ZERO;
    }
    let ticks = (numerator * u128::from(TICKS_PER_SECOND)).div_ceil(denominator);
    let one_unit = TimeSpan::from_ticks(u64::try_from(ticks).unwrap_or(u64::MAX));
    one_unit.min(MAXIMUM_FRAME_TIME_ROUNDING)
}

/// `time`, a decoded frame's time, put back on the frame grid of
/// `frame_rate` when it is within `rounding` of a frame start.
///
/// Files store each frame's time rounded to a whole unit. At 30 fps in
/// microseconds (phone apps' files, CapCut's exports), frame 2 is stored at
/// 66 667 µs, a third of a microsecond after its exact time: asking for its
/// exact time then gave frame 1, and one exported frame in three repeated the
/// one before it. Putting the time back on the grid keeps both the frame's
/// exact start and the moment just before it right. A frame further from the
/// grid (a variable frame rate) keeps its own time.
pub(crate) fn frame_time_on_grid(
    time: Timestamp,
    frame_rate: Option<FrameRate>,
    rounding: TimeSpan,
) -> Timestamp {
    let Some(frame_rate) = frame_rate else {
        return time;
    };
    let frame_index = frame_rate.frame_index_at(time);
    let next_frame_start = frame_rate.timestamp_of_frame(frame_index.saturating_add(1));
    if next_frame_start
        .span_since(time)
        .is_some_and(|distance| distance <= rounding)
    {
        return next_frame_start;
    }
    let frame_start = frame_rate.timestamp_of_frame(frame_index);
    let distance_after_start = time
        .span_since(frame_start)
        .or_else(|| frame_start.span_since(time));
    if distance_after_start.is_some_and(|distance| distance <= rounding) {
        return frame_start;
    }
    time
}

/// Converts `value` (counted in `time_base` units) into a Kadr timestamp.
/// Negative values become zero.
pub(crate) fn timestamp_from_stream_units(value: i64, time_base: Rational) -> Timestamp {
    let (numerator, denominator) = (
        i128::from(time_base.numerator()),
        i128::from(time_base.denominator()),
    );
    if value <= 0 || numerator <= 0 || denominator <= 0 {
        return Timestamp::ZERO;
    }
    let ticks = i128::from(value) * numerator * i128::from(TICKS_PER_SECOND) / denominator;
    Timestamp::from_ticks(u64::try_from(ticks).unwrap_or(u64::MAX))
}

/// Converts a Kadr timestamp into microseconds, FFmpeg's container time unit.
pub(crate) fn microseconds_from_timestamp(time: Timestamp) -> i64 {
    let microseconds =
        i128::from(time.ticks()) * FFMPEG_TICKS_PER_SECOND / i128::from(TICKS_PER_SECOND);
    i64::try_from(microseconds).unwrap_or(i64::MAX)
}

/// Writes a timestamp as decimal seconds for FFmpeg filter arguments
/// (microsecond precision).
pub(crate) fn seconds_for_filter_argument(time: Timestamp) -> String {
    let microseconds = microseconds_from_timestamp(time);
    format!(
        "{}.{:06}",
        microseconds / 1_000_000,
        microseconds % 1_000_000
    )
}

/// A frame rate as FFmpeg writes it.
pub(super) fn rational_from_frame_rate(frame_rate: FrameRate) -> Rational {
    Rational::new(
        frame_rate.numerator() as i32,
        frame_rate.denominator() as i32,
    )
}

/// One frame period in `time_base` units (at least one unit).
pub(super) fn frame_duration_in_units(time_base: Rational, frame_rate: Option<Rational>) -> i64 {
    let (frames, seconds) = frame_rate
        .filter(|rate| rate.numerator() > 0 && rate.denominator() > 0)
        .map_or((FALLBACK_FRAMES_PER_SECOND, 1), |rate| {
            (i64::from(rate.numerator()), i64::from(rate.denominator()))
        });
    let (units_numerator, units_denominator) = (
        i64::from(time_base.numerator()).max(1),
        i64::from(time_base.denominator()).max(1),
    );
    // seconds per frame / seconds per unit = (seconds / frames) × (denominator / numerator).
    ((seconds * units_denominator) / (frames * units_numerator)).max(1)
}

/// The times of a stream's decoded frames, counted from the stream's start in its units.
///
/// The last frames of an AVI or MPEG-PS file whose frames are out of order come out of
/// the decoder with no time at all: each then follows the one before it.
#[derive(Debug, Clone, Copy)]
pub(super) struct FrameTimes {
    stream_start: i64,
    frame_duration: i64,
    /// The time of the frame decoded last, unless the reading went elsewhere since.
    previous: Option<i64>,
}

impl FrameTimes {
    /// The times of a stream that starts at `stream_start`, in `time_base` units, and has
    /// `nominal_frame_rate` frames per second when the file says so.
    pub(super) fn new(
        stream_start: i64,
        time_base: Rational,
        nominal_frame_rate: Option<FrameRate>,
    ) -> Self {
        let frame_rate = nominal_frame_rate.map(rational_from_frame_rate);
        Self {
            stream_start,
            frame_duration: frame_duration_in_units(time_base, frame_rate),
            previous: None,
        }
    }

    /// The time of the frame just decoded, which the decoder says starts at `timestamp`.
    pub(super) fn time_of_next(&mut self, timestamp: Option<i64>) -> i64 {
        let time = match (timestamp, self.previous) {
            (Some(timestamp), _) => timestamp - self.stream_start,
            (None, Some(previous)) => previous + self.frame_duration,
            (None, None) => 0,
        };
        self.previous = Some(time);
        time
    }

    /// The next frame decoded does not follow the last one.
    pub(super) fn forget_previous(&mut self) {
        self.previous = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_durations_follow_the_time_base() {
        let thirty = Some(Rational::new(30, 1));
        assert_eq!(
            frame_duration_in_units(Rational::new(1, 15_360), thirty),
            512
        );
        assert_eq!(
            frame_duration_in_units(Rational::new(1, 90_000), thirty),
            3_000
        );
        let ntsc = Some(Rational::new(30_000, 1_001));
        assert_eq!(
            frame_duration_in_units(Rational::new(1, 30_000), ntsc),
            1_001
        );
        assert_eq!(frame_duration_in_units(Rational::new(1, 600), None), 20);
    }

    #[test]
    fn a_frame_without_a_time_follows_the_one_before() {
        let time_base = Rational::new(1, 15_360);
        let mut times = FrameTimes::new(1_024, time_base, Some(FrameRate::FPS_30));
        assert_eq!(times.time_of_next(None), 0);
        assert_eq!(times.time_of_next(Some(6_144)), 5_120);
        assert_eq!(times.time_of_next(None), 5_632);
        assert_eq!(times.time_of_next(None), 6_144);
        times.forget_previous();
        assert_eq!(times.time_of_next(None), 0);
    }

    #[test]
    fn stream_units_convert_exactly() {
        let time_base = Rational::new(1, 15_360);
        assert_eq!(
            timestamp_from_stream_units(23_040, time_base),
            Timestamp::from_milliseconds(1_500)
        );
    }

    #[test]
    fn frame_times_are_rounded_by_one_stream_unit_at_most_a_millisecond() {
        assert_eq!(
            frame_time_rounding(Rational::new(1, 1_000_000)),
            TimeSpan::from_ticks(706)
        );
        assert_eq!(
            frame_time_rounding(Rational::new(1, 15_360)),
            TimeSpan::from_ticks(45_938)
        );
        assert_eq!(
            frame_time_rounding(Rational::new(1, 1_000)),
            TimeSpan::from_milliseconds(1)
        );
        assert_eq!(
            frame_time_rounding(Rational::new(1, 25)),
            TimeSpan::from_milliseconds(1)
        );
        assert_eq!(frame_time_rounding(Rational::new(0, 0)), TimeSpan::ZERO);
    }

    #[test]
    fn frame_times_rounded_to_microseconds_go_back_on_the_frame_grid() {
        let microseconds = Rational::new(1, 1_000_000);
        let rounding = frame_time_rounding(microseconds);
        let on_grid = |stored_microseconds: i64| {
            frame_time_on_grid(
                timestamp_from_stream_units(stored_microseconds, microseconds),
                Some(FrameRate::FPS_30),
                rounding,
            )
        };
        // Rounded up (frame 2) and down (frame 1) by a fraction of a microsecond.
        assert_eq!(on_grid(66_667), FrameRate::FPS_30.timestamp_of_frame(2));
        assert_eq!(on_grid(33_333), FrameRate::FPS_30.timestamp_of_frame(1));
        assert_eq!(on_grid(0), Timestamp::ZERO);
        // Off the grid by more than the rounding: a variable frame rate.
        assert_eq!(
            on_grid(66_700),
            timestamp_from_stream_units(66_700, microseconds)
        );
        // No frame rate known: the time stays.
        assert_eq!(
            frame_time_on_grid(
                timestamp_from_stream_units(66_667, microseconds),
                None,
                rounding
            ),
            timestamp_from_stream_units(66_667, microseconds)
        );
    }

    #[test]
    fn ntsc_frame_times_go_back_on_their_grid() {
        // 29.97 fps in milliseconds (WebM): 1001/30 ms per frame.
        let milliseconds = Rational::new(1, 1_000);
        let rounding = frame_time_rounding(milliseconds);
        for frame_index in [1_u64, 2, 3, 1_000, 10_000] {
            let exact = FrameRate::FPS_29_97.timestamp_of_frame(frame_index);
            let stored = i64::try_from((frame_index * 1001 + 15) / 30).unwrap();
            assert_eq!(
                frame_time_on_grid(
                    timestamp_from_stream_units(stored, milliseconds),
                    Some(FrameRate::FPS_29_97),
                    rounding
                ),
                exact,
                "frame {frame_index}"
            );
        }
    }

    #[test]
    fn negative_or_invalid_values_become_zero() {
        assert_eq!(
            timestamp_from_stream_units(-5, Rational::new(1, 1_000)),
            Timestamp::ZERO
        );
        assert_eq!(
            timestamp_from_stream_units(5, Rational::new(0, 0)),
            Timestamp::ZERO
        );
    }

    #[test]
    fn filter_arguments_use_microseconds() {
        assert_eq!(
            seconds_for_filter_argument(Timestamp::from_milliseconds(2_005)),
            "2.005000"
        );
        assert_eq!(
            microseconds_from_timestamp(Timestamp::from_whole_seconds(3)),
            3_000_000
        );
    }
}
