//! How far an export has gone, and how long it still takes.

use std::time::Duration;

/// An export is timed once so many frames are done: the first ones wait for the encoder to
/// start.
const FEWEST_FRAMES_TO_GO_BY: u64 = 10;

/// How far the export has gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportProgress {
    /// Frames written so far.
    pub encoded_frame_count: u64,
    /// Frames in the whole export.
    pub total_frame_count: u64,
    /// How many of those written were copied from a video, not encoded.
    pub copied_frame_count: u64,
    /// How many are to be copied in the whole export.
    pub total_copied_frame_count: u64,
    /// The time spent so far on anything else than encoding: looking for what can be
    /// copied, copying it, or trying to.
    pub time_not_encoding: Duration,
}

impl ExportProgress {
    /// Progress of an export that copies nothing.
    pub fn new(encoded_frame_count: u64, total_frame_count: u64) -> Self {
        Self {
            encoded_frame_count,
            total_frame_count,
            copied_frame_count: 0,
            total_copied_frame_count: 0,
            time_not_encoding: Duration::ZERO,
        }
    }

    /// Progress from 0 to 1.
    pub fn fraction(&self) -> f64 {
        if self.total_frame_count == 0 {
            return 1.0;
        }
        self.encoded_frame_count as f64 / self.total_frame_count as f64
    }

    /// The time left, when the export started `elapsed` ago; `None` until there is a pace to
    /// go by. A frame is copied a hundred times quicker than it is encoded: only those left
    /// to encode count, at the pace of those encoded so far.
    pub fn time_left(&self, elapsed: Duration) -> Option<Duration> {
        let to_encode = self
            .total_frame_count
            .saturating_sub(self.total_copied_frame_count);
        let (done, total, time) = if to_encode == 0 {
            (self.encoded_frame_count, self.total_frame_count, elapsed)
        } else {
            let encoded = self
                .encoded_frame_count
                .saturating_sub(self.copied_frame_count);
            let time_encoding = elapsed.saturating_sub(self.time_not_encoding);
            (encoded, to_encode, time_encoding)
        };
        if done < FEWEST_FRAMES_TO_GO_BY {
            return None;
        }
        let frames_left = total.saturating_sub(done) as f64;
        Duration::try_from_secs_f64(time.as_secs_f64() * frames_left / done as f64).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds_left(progress: ExportProgress, elapsed_seconds: u64) -> Option<u64> {
        progress
            .time_left(Duration::from_secs(elapsed_seconds))
            .map(|time| time.as_secs())
    }

    #[test]
    fn the_time_left_goes_by_the_pace_so_far() {
        assert_eq!(seconds_left(ExportProgress::new(0, 100), 5), None);
        assert_eq!(seconds_left(ExportProgress::new(9, 100), 5), None);
        assert_eq!(seconds_left(ExportProgress::new(25, 100), 5), Some(15));
        assert_eq!(seconds_left(ExportProgress::new(100, 100), 5), Some(0));
        assert_eq!(seconds_left(ExportProgress::new(0, 0), 5), None);
    }

    #[test]
    fn copied_frames_say_nothing_of_the_pace_of_the_others() {
        // Ten minutes, of which nine are copied in 15 s; then 300 frames encoded in 10 s.
        let progress = |encoded: u64, seconds_not_encoding| ExportProgress {
            encoded_frame_count: 16_200 + encoded,
            total_frame_count: 18_000,
            copied_frame_count: 16_200,
            total_copied_frame_count: 16_200,
            time_not_encoding: Duration::from_secs(seconds_not_encoding),
        };
        assert_eq!(seconds_left(progress(0, 15), 15), None);
        assert_eq!(seconds_left(progress(300, 15), 25), Some(50));
        // The part to encode comes first.
        let copies_to_come = ExportProgress {
            copied_frame_count: 0,
            encoded_frame_count: 300,
            ..progress(0, 0)
        };
        assert_eq!(seconds_left(copies_to_come, 10), Some(50));
    }

    #[test]
    fn a_file_only_made_of_copies_has_a_pace_too() {
        let progress = ExportProgress {
            encoded_frame_count: 6_000,
            total_frame_count: 18_000,
            copied_frame_count: 6_000,
            total_copied_frame_count: 18_000,
            time_not_encoding: Duration::from_secs(4),
        };
        assert_eq!(seconds_left(progress, 5), Some(10));
    }
}
