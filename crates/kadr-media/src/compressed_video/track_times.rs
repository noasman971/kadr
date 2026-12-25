//! When the pictures of a joined track are shown, and when they are decoded.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use kadr_core::time::{FrameRate, TICKS_PER_SECOND, Timestamp};

/// The track counts at least so many units in a second: copied pictures keep times of
/// their own, between those of the frames.
const LEAST_UNITS_PER_SECOND: u32 = 90_000;

/// The unit a joined track counts its times in: a whole number of them for each frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackClock {
    units_per_second: u32,
    units_per_frame: u32,
}

impl TrackClock {
    /// The clock of a video of `frame_rate`.
    pub fn for_frame_rate(frame_rate: FrameRate) -> Self {
        let factor = LEAST_UNITS_PER_SECOND
            .div_ceil(frame_rate.numerator())
            .max(1);
        Self {
            units_per_second: frame_rate.numerator() * factor,
            units_per_frame: frame_rate.denominator() * factor,
        }
    }

    /// How many units there are in a second.
    pub fn units_per_second(self) -> u32 {
        self.units_per_second
    }

    /// How many units a frame lasts.
    pub fn units_per_frame(self) -> i64 {
        i64::from(self.units_per_frame)
    }

    /// When frame `frame_index` is shown.
    pub fn time_of_frame(self, frame_index: u64) -> i64 {
        i64::try_from(frame_index)
            .unwrap_or(i64::MAX)
            .saturating_mul(self.units_per_frame())
    }

    /// `time`, to the nearest unit.
    pub fn units_at(self, time: Timestamp) -> i64 {
        let ticks_per_second = u128::from(TICKS_PER_SECOND);
        let units = (u128::from(time.ticks()) * u128::from(self.units_per_second)
            + ticks_per_second / 2)
            / ticks_per_second;
        i64::try_from(units).unwrap_or(i64::MAX)
    }
}

/// Gives each picture of a track, in decoding order, the time it is decoded at.
///
/// These times must grow from one picture to the next, and none may come after the
/// picture is shown. The pictures come from several streams, each more or less out of
/// order, whose own decoding times do not follow each other. New ones are taken from
/// the times the pictures are shown at, put in order and delayed by as many pictures
/// as may be out of order: the first ones are decoded before the video starts.
#[derive(Debug)]
pub struct DecodingTimes {
    reorder_depth: usize,
    units_per_frame: i64,
    given_count: usize,
    /// When the pictures given are shown, those not used as a decoding time yet.
    shown_times: BinaryHeap<Reverse<i64>>,
    last_given: Option<i64>,
}

impl DecodingTimes {
    /// For a track where up to `reorder_depth` pictures are decoded before one shown
    /// ahead of them.
    pub fn new(clock: TrackClock, reorder_depth: usize) -> Self {
        Self {
            reorder_depth,
            units_per_frame: clock.units_per_frame(),
            given_count: 0,
            shown_times: BinaryHeap::new(),
            last_given: None,
        }
    }

    /// When the next picture is decoded, which is shown at `shown_at`.
    ///
    /// # Errors
    ///
    /// Fails when the pictures are more out of order than was said.
    pub fn time_of_next(&mut self, shown_at: i64) -> Result<i64, String> {
        self.shown_times.push(Reverse(shown_at));
        let missing = self.reorder_depth.saturating_sub(self.given_count);
        self.given_count += 1;
        let decoded_at = if missing > 0 {
            -(i64::try_from(missing).unwrap_or(i64::MAX)).saturating_mul(self.units_per_frame)
        } else {
            self.shown_times
                .pop()
                .map_or(shown_at, |Reverse(time)| time)
        };
        if decoded_at > shown_at || self.last_given.is_some_and(|last| decoded_at <= last) {
            return Err("the video's pictures are more out of order than it says".to_string());
        }
        self.last_given = Some(decoded_at);
        Ok(decoded_at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_lasts_a_whole_number_of_units() {
        let clock = |frame_rate| {
            let clock = TrackClock::for_frame_rate(frame_rate);
            (clock.units_per_second(), clock.units_per_frame())
        };
        assert_eq!(clock(FrameRate::FPS_30), (90_000, 3_000));
        assert_eq!(clock(FrameRate::FPS_25), (90_000, 3_600));
        assert_eq!(clock(FrameRate::FPS_29_97), (90_000, 3_003));
        let clock = TrackClock::for_frame_rate(FrameRate::FPS_29_97);
        for frame_index in [0, 1, 2, 3, 1_000, 100_001] {
            let start = FrameRate::FPS_29_97.timestamp_of_frame(frame_index);
            assert_eq!(clock.units_at(start), clock.time_of_frame(frame_index));
        }
    }

    fn decoding_times(reorder_depth: usize, shown: &[i64]) -> Result<Vec<i64>, String> {
        let clock = TrackClock {
            units_per_second: 100,
            units_per_frame: 10,
        };
        let mut times = DecodingTimes::new(clock, reorder_depth);
        shown.iter().map(|time| times.time_of_next(*time)).collect()
    }

    #[test]
    fn pictures_in_order_are_decoded_when_they_are_shown() {
        assert_eq!(
            decoding_times(0, &[0, 10, 21, 30]).unwrap(),
            [0, 10, 21, 30]
        );
    }

    #[test]
    fn pictures_out_of_order_are_decoded_ahead() {
        // Two groups, the second less out of order than the first.
        let shown = [0, 40, 20, 10, 30, 50, 71, 60, 80];
        assert_eq!(
            decoding_times(2, &shown).unwrap(),
            [-20, -10, 0, 10, 20, 30, 40, 50, 60]
        );
    }

    #[test]
    fn pictures_more_out_of_order_than_said_are_refused() {
        assert!(decoding_times(1, &[0, 40, 20, 10]).is_err());
        assert!(decoding_times(0, &[0, 20, 10]).is_err());
        assert!(decoding_times(0, &[0, 0]).is_err());
    }
}
