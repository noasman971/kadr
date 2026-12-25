//! The frames of a video just passed, to step back to them.
//!
//! A decoder only goes forwards: stepping back by one frame means jumping to the
//! keyframe before it, up to several seconds back, and decoding everything since. Once
//! someone has stepped back in the preview, the frames decoded that way are kept, up to
//! [`PASSED_FRAMES_LIMIT_IN_BYTES`] for all the videos open: the next steps back show
//! them at once (decision record 0078). They are let go at the next jump, and as soon as
//! the reading goes on past where it was before the step back. Playing keeps none, nor
//! does an export or an analysis, which never go back.
//!
//! The frames are kept as the decoder gave them: keeping the converted pictures would
//! take as much memory again. That memory is the decoder's. Once let go, it serves its
//! next frames, and only closing the video gives it back to the system.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};

use ffmpeg_next as ffmpeg;
use kadr_core::time::Timestamp;

use super::video_source::DecodedFrame;

/// The most memory the passed frames of all videos may take, shared equally between those
/// that keep some: for one, about two seconds of 1080p at 30 frames per second, 15 frames
/// of 4K.
const PASSED_FRAMES_LIMIT_IN_BYTES: usize = 192 * 1024 * 1024;
/// The most frames kept, whatever their size: nobody steps back further one by one.
const PASSED_FRAMES_LIMIT: usize = 120;

/// How many videos keep frames now.
static KEEPING_VIDEO_COUNT: AtomicUsize = AtomicUsize::new(0);

/// The frames passed last, in order and without a gap up to the current one.
pub(super) struct PassedFrames {
    frames: VecDeque<DecodedFrame>,
    size_in_bytes: usize,
    /// How many videos share the memory, this one included while it keeps frames.
    keeping_video_count: &'static AtomicUsize,
}

impl Default for PassedFrames {
    fn default() -> Self {
        Self::sharing_with(&KEEPING_VIDEO_COUNT)
    }
}

impl Drop for PassedFrames {
    fn drop(&mut self) {
        self.clear();
    }
}

/// The memory a decoded picture takes.
fn size_in_bytes(picture: &ffmpeg::frame::Video) -> usize {
    (0..picture.planes())
        .map(|plane| picture.data(plane).len())
        .sum()
}

impl PassedFrames {
    fn sharing_with(keeping_video_count: &'static AtomicUsize) -> Self {
        Self {
            frames: VecDeque::new(),
            size_in_bytes: 0,
            keeping_video_count,
        }
    }

    /// Lets every frame go.
    pub(super) fn clear(&mut self) {
        if !self.frames.is_empty() {
            self.keeping_video_count.fetch_sub(1, Ordering::Relaxed);
        }
        self.frames.clear();
        self.size_in_bytes = 0;
    }

    /// Lets the oldest frames go until the others fit this video's share: always at
    /// least the last one.
    fn trim(&mut self) {
        let keeping_video_count = self.keeping_video_count.load(Ordering::Relaxed);
        let limit_in_bytes = PASSED_FRAMES_LIMIT_IN_BYTES / keeping_video_count.max(1);
        while self.frames.len() > 1
            && (self.size_in_bytes > limit_in_bytes || self.frames.len() > PASSED_FRAMES_LIMIT)
        {
            if let Some(oldest) = self.frames.pop_front() {
                self.size_in_bytes -= size_in_bytes(&oldest.raw_picture);
            }
        }
    }

    /// Keeps `passed`, the frame just before `next`, and lets the oldest ones go when
    /// they are too many.
    pub(super) fn keep(&mut self, mut passed: DecodedFrame, next: &DecodedFrame) {
        if passed.source_time > next.source_time {
            // Times that go back: which frame is on screen when then depends on where
            // the reading started, so only decoding again tells.
            self.clear();
            return;
        }
        if passed.source_time == next.source_time {
            // Never on screen.
            return;
        }
        passed.converted_picture = None;
        if self.frames.is_empty() {
            self.keeping_video_count.fetch_add(1, Ordering::Relaxed);
        }
        self.size_in_bytes += size_in_bytes(&passed.raw_picture);
        self.frames.push_back(passed);
        self.trim();
    }

    /// Whether [`frame_on_screen_at`](Self::frame_on_screen_at) has a frame for this
    /// moment before the current frame.
    pub(super) fn has_frame_on_screen_at(&self, source_time: Timestamp) -> bool {
        self.frames
            .front()
            .is_some_and(|oldest| oldest.source_time <= source_time)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.frames.len()
    }

    /// The frame on screen at `source_time`, a moment before the current frame; `None`
    /// when it is not kept. It alone may hold on to its converted picture.
    pub(super) fn frame_on_screen_at(
        &mut self,
        source_time: Timestamp,
    ) -> Option<&mut DecodedFrame> {
        // Another video may have started keeping frames since.
        self.trim();
        let position = self
            .frames
            .iter()
            .rposition(|frame| frame.source_time <= source_time)?;
        for (index, frame) in self.frames.iter_mut().enumerate() {
            if index != position {
                frame.converted_picture = None;
            }
        }
        self.frames.get_mut(position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ffmpeg_next::format::Pixel;

    fn frame(milliseconds: u64, width: u32, height: u32) -> DecodedFrame {
        DecodedFrame {
            source_time: Timestamp::from_milliseconds(milliseconds),
            raw_picture: ffmpeg::frame::Video::new(Pixel::YUV420P, width, height),
            converted_picture: None,
        }
    }

    /// Passes `count` frames, 40 ms apart.
    fn pass(passed: &mut PassedFrames, count: u64, width: u32, height: u32) {
        for index in 0..count {
            passed.keep(
                frame(index * 40, width, height),
                &frame((index + 1) * 40, 16, 16),
            );
        }
    }

    fn time_shown_at(passed: &mut PassedFrames, milliseconds: u64) -> Option<Timestamp> {
        passed
            .frame_on_screen_at(Timestamp::from_milliseconds(milliseconds))
            .map(|frame| frame.source_time)
    }

    /// Frames that share their memory with no other test's.
    fn passed_frames_alone() -> PassedFrames {
        PassedFrames::sharing_with(Box::leak(Box::default()))
    }

    #[test]
    fn the_frame_on_screen_is_the_last_one_started() {
        let mut passed = passed_frames_alone();
        pass(&mut passed, 5, 64, 36);
        for (asked, shown) in [(0, 0), (39, 0), (40, 40), (119, 80), (160, 160), (199, 160)] {
            assert_eq!(
                time_shown_at(&mut passed, asked),
                Some(Timestamp::from_milliseconds(shown)),
                "at {asked} ms"
            );
        }
        passed.clear();
        assert_eq!(time_shown_at(&mut passed, 40), None);
        assert_eq!(passed.size_in_bytes, 0);
    }

    #[test]
    fn frames_of_4k_stay_under_the_limit_and_the_oldest_go_first() {
        let mut passed = passed_frames_alone();
        pass(&mut passed, 40, 3840, 2160);
        let total: usize = passed
            .frames
            .iter()
            .map(|frame| size_in_bytes(&frame.raw_picture))
            .sum();
        assert_eq!(passed.size_in_bytes, total);
        assert!(total <= PASSED_FRAMES_LIMIT_IN_BYTES, "{total} bytes kept");
        assert!((12..=16).contains(&passed.frames.len()));
        assert_eq!(
            time_shown_at(&mut passed, 39 * 40),
            Some(Timestamp::from_milliseconds(1_560))
        );
        // The first ones are gone: they must be decoded again, not replaced.
        assert_eq!(time_shown_at(&mut passed, 400), None);
    }

    #[test]
    fn videos_stepped_back_in_together_share_the_memory() {
        let mut first = passed_frames_alone();
        let count = first.keeping_video_count;
        let mut second = PassedFrames::sharing_with(count);
        pass(&mut first, 20, 3840, 2160);
        let alone = first.len();
        pass(&mut second, 20, 3840, 2160);
        assert_eq!(count.load(Ordering::Relaxed), 2);
        // The next step back brings the first one down to its half.
        assert!(time_shown_at(&mut first, 19 * 40).is_some());
        assert!((alone / 2..=alone / 2 + 1).contains(&first.len()));
        assert_eq!(first.len(), second.len());
        assert!(first.size_in_bytes + second.size_in_bytes <= PASSED_FRAMES_LIMIT_IN_BYTES);
        // Each gives its share back when it lets its frames go, or is closed.
        first.clear();
        first.clear();
        assert_eq!(count.load(Ordering::Relaxed), 1);
        drop(second);
        assert_eq!(count.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn small_frames_are_limited_in_number() {
        let mut passed = passed_frames_alone();
        pass(&mut passed, 200, 32, 16);
        assert_eq!(passed.frames.len(), PASSED_FRAMES_LIMIT);
    }

    #[test]
    fn frames_never_on_screen_or_out_of_order_are_not_trusted() {
        let mut passed = passed_frames_alone();
        pass(&mut passed, 2, 32, 16);
        // Two frames at the same time: the later one is shown.
        passed.keep(frame(80, 32, 16), &frame(80, 32, 16));
        assert_eq!(passed.frames.len(), 2);
        // A time that goes back.
        passed.keep(frame(120, 32, 16), &frame(100, 32, 16));
        assert!(passed.frames.is_empty());
        assert_eq!(passed.size_in_bytes, 0);
    }
}
