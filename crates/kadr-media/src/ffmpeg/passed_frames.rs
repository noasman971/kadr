//! The frames of a video just passed, to step back to them.
//!
//! A decoder only goes forwards: stepping back by one frame means jumping to the
//! keyframe before it, up to several seconds back, and decoding everything since. Once
//! someone has stepped back in the preview, the frames decoded that way are kept, up to
//! [`PASSED_FRAMES_LIMIT_IN_BYTES`]: the next steps back show them at once (decision
//! record 0078). A jump gives them back. Playing keeps none, nor does an export or an
//! analysis, which never go back.
//!
//! The frames are kept as the decoder gave them. Their memory is the decoder's, which
//! uses it again for the next ones: keeping the converted pictures would take as much
//! again.

use std::collections::VecDeque;

use ffmpeg_next as ffmpeg;
use kadr_core::time::Timestamp;

use super::video_source::DecodedFrame;

/// The most memory the passed frames of one video may take: about two seconds of 1080p
/// at 30 frames per second, 15 frames of 4K.
const PASSED_FRAMES_LIMIT_IN_BYTES: usize = 192 * 1024 * 1024;
/// The most frames kept, whatever their size: nobody steps back further one by one.
const PASSED_FRAMES_LIMIT: usize = 120;

/// The frames passed last, in order and without a gap up to the current one.
#[derive(Default)]
pub(super) struct PassedFrames {
    frames: VecDeque<DecodedFrame>,
    size_in_bytes: usize,
}

/// The memory a decoded picture takes.
fn size_in_bytes(picture: &ffmpeg::frame::Video) -> usize {
    (0..picture.planes())
        .map(|plane| picture.data(plane).len())
        .sum()
}

impl PassedFrames {
    /// Gives back every frame: the ones decoded next do not follow them.
    pub(super) fn clear(&mut self) {
        self.frames.clear();
        self.size_in_bytes = 0;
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
        self.size_in_bytes += size_in_bytes(&passed.raw_picture);
        self.frames.push_back(passed);
        while self.size_in_bytes > PASSED_FRAMES_LIMIT_IN_BYTES
            || self.frames.len() > PASSED_FRAMES_LIMIT
        {
            let Some(oldest) = self.frames.pop_front() else {
                return;
            };
            self.size_in_bytes -= size_in_bytes(&oldest.raw_picture);
        }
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

    #[test]
    fn the_frame_on_screen_is_the_last_one_started() {
        let mut passed = PassedFrames::default();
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
        let mut passed = PassedFrames::default();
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
    fn small_frames_are_limited_in_number() {
        let mut passed = PassedFrames::default();
        pass(&mut passed, 200, 32, 16);
        assert_eq!(passed.frames.len(), PASSED_FRAMES_LIMIT);
    }

    #[test]
    fn frames_never_on_screen_or_out_of_order_are_not_trusted() {
        let mut passed = PassedFrames::default();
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
