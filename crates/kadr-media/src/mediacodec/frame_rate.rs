//! Finding a video's exact frame rate on Android.
//!
//! Android's file reader announces the frame rate as a whole number (`frame-rate`
//! = 30 for a 29.97 fps phone video), which would make every frame of a long
//! video drift. So the rate is measured instead, from the presentation times of
//! the first frames, and snapped to the standard rate it matches (29.97 is really
//! 30000/1001). The announced rate is the fallback when there are too few frames.
//!
//! Files store frames in decoding order: with B-frames, the first frames read are
//! not the first frames shown, and a frame shown among them may not be read yet.
//! The rate is therefore measured from the durations between neighbouring frames,
//! leaving out the longer gaps where a frame is missing.

use kadr_core::time::FrameRate;

/// How many frames are measured. Two seconds at 30 fps: enough to average out
/// the rounding of microsecond timestamps, few enough to read instantly.
pub(crate) const FRAMES_MEASURED_FOR_FRAME_RATE: usize = 60;

/// The rates cameras, phones and editors produce, as exact fractions.
const STANDARD_FRAME_RATES: [(u32, u32); 14] = [
    (24_000, 1_001),
    (24, 1),
    (25, 1),
    (30_000, 1_001),
    (30, 1),
    (48, 1),
    (50, 1),
    (60_000, 1_001),
    (60, 1),
    (90, 1),
    (100, 1),
    (120_000, 1_001),
    (120, 1),
    (240, 1),
];

/// A measured rate within this relative distance of a standard rate is that rate.
/// 29.97 and 30 are 0.1 % apart, so this stays well below.
const STANDARD_RATE_RELATIVE_TOLERANCE: f64 = 0.000_3;

/// Rates that are not standard are kept to this precision (1/1000 fps).
const NON_STANDARD_RATE_DENOMINATOR: u32 = 1_000;

/// Highest believable rate, like the FFmpeg backend.
const MAXIMUM_PLAUSIBLE_FRAMES_PER_SECOND: f64 = 240.0;

/// A gap between two neighbouring frame starts this many times the typical one
/// has a frame missing in it (one not read yet, or dropped by the camera).
const MISSING_FRAME_GAP_RATIO: f64 = 1.5;

/// The frame rate of a video whose first frames start at
/// `frame_starts_in_microseconds` (in any order: files store frames in decoding
/// order). `announced_frames_per_second` is the file's own claim, used when fewer
/// than two frames are known.
pub(crate) fn measure_frame_rate(
    frame_starts_in_microseconds: &[i64],
    announced_frames_per_second: Option<f64>,
) -> Option<FrameRate> {
    let mut sorted_starts = frame_starts_in_microseconds.to_vec();
    sorted_starts.sort_unstable();
    sorted_starts.dedup();
    let frames_per_second =
        measured_frames_per_second(&sorted_starts).or(announced_frames_per_second)?;
    frame_rate_closest_to(frames_per_second)
}

/// The average rate of the frames starting at `sorted_starts` (increasing, all
/// different), counting only the gaps of one frame. `None` with fewer than two.
fn measured_frames_per_second(sorted_starts: &[i64]) -> Option<f64> {
    let mut gaps: Vec<i64> = sorted_starts
        .windows(2)
        .map(|neighbours| neighbours[1] - neighbours[0])
        .collect();
    gaps.sort_unstable();
    let typical_gap = *gaps.get(gaps.len() / 2)? as f64;
    let one_frame_gaps: Vec<i64> = gaps
        .into_iter()
        .filter(|gap| (*gap as f64) < typical_gap * MISSING_FRAME_GAP_RATIO)
        .collect();
    let total_in_microseconds: i64 = one_frame_gaps.iter().sum();
    (total_in_microseconds > 0)
        .then_some(one_frame_gaps.len() as f64 * 1_000_000.0 / total_in_microseconds as f64)
}

/// The standard rate within tolerance of `frames_per_second`, or that rate to the
/// nearest thousandth. `None` when it is not a believable video rate.
fn frame_rate_closest_to(frames_per_second: f64) -> Option<FrameRate> {
    if !frames_per_second.is_finite()
        || frames_per_second <= 0.0
        || frames_per_second > MAXIMUM_PLAUSIBLE_FRAMES_PER_SECOND
    {
        return None;
    }
    let standard_rate = STANDARD_FRAME_RATES
        .iter()
        .find(|(numerator, denominator)| {
            let standard = f64::from(*numerator) / f64::from(*denominator);
            ((frames_per_second - standard) / standard).abs() < STANDARD_RATE_RELATIVE_TOLERANCE
        });
    let (numerator, denominator) = match standard_rate {
        Some(&rate) => rate,
        None => (
            (frames_per_second * f64::from(NON_STANDARD_RATE_DENOMINATOR)).round() as u32,
            NON_STANDARD_RATE_DENOMINATOR,
        ),
    };
    FrameRate::new(numerator, denominator).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mediacodec::media_time::frame_start_in_microseconds;

    fn starts(frame_rate: FrameRate, count: u64) -> Vec<i64> {
        (0..count)
            .map(|index| frame_start_in_microseconds(index, frame_rate))
            .collect()
    }

    #[test]
    fn ntsc_rates_are_told_apart_from_whole_ones() {
        assert_eq!(
            measure_frame_rate(&starts(FrameRate::FPS_29_97, 60), Some(30.0)),
            Some(FrameRate::FPS_29_97)
        );
        assert_eq!(
            measure_frame_rate(&starts(FrameRate::FPS_30, 60), Some(30.0)),
            Some(FrameRate::FPS_30)
        );
    }

    #[test]
    fn decoding_order_does_not_matter() {
        // B-frames: stored as 0, 3, 1, 2, 6, 4, 5…
        let mut shuffled = starts(FrameRate::FPS_25, 30);
        shuffled.swap(1, 3);
        shuffled.swap(4, 6);

        assert_eq!(measure_frame_rate(&shuffled, None), Some(FrameRate::FPS_25));
    }

    #[test]
    fn frames_not_read_yet_are_not_counted_as_long_frames() {
        // B-frames stored as 0, 3, 1, 2, 6, 4, 5…: the first 60 frames read are
        // the frames shown 0 to 58, and 60, but not 59.
        let shown_order = starts(FrameRate::FPS_30, 63);
        let mut decoding_order = vec![shown_order[0]];
        for group_start in (1..61).step_by(3) {
            decoding_order.extend([
                shown_order[group_start + 2],
                shown_order[group_start],
                shown_order[group_start + 1],
            ]);
        }
        decoding_order.truncate(FRAMES_MEASURED_FOR_FRAME_RATE);

        assert_eq!(
            measure_frame_rate(&decoding_order, Some(30.0)),
            Some(FrameRate::FPS_30)
        );
    }

    #[test]
    fn a_dropped_frame_does_not_change_the_rate() {
        let mut frame_starts = starts(FrameRate::FPS_29_97, 60);
        frame_starts.remove(20);

        assert_eq!(
            measure_frame_rate(&frame_starts, Some(30.0)),
            Some(FrameRate::FPS_29_97)
        );
    }

    #[test]
    fn unusual_rates_keep_three_decimals() {
        let rate = measure_frame_rate(&[0, 80_000, 160_000], None).unwrap();
        assert_eq!(rate, FrameRate::new(12_500, 1_000).unwrap());
    }

    #[test]
    fn the_announced_rate_is_used_when_frames_are_missing() {
        assert_eq!(
            measure_frame_rate(&[0], Some(24.0)),
            Some(FrameRate::FPS_24)
        );
        assert_eq!(measure_frame_rate(&[], None), None);
    }

    #[test]
    fn unbelievable_rates_are_ignored() {
        assert_eq!(measure_frame_rate(&[], Some(90_000.0)), None);
        assert_eq!(measure_frame_rate(&[], Some(0.0)), None);
    }
}
