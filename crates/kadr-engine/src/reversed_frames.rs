//! Reading a video's frames backwards (decision record 0116).
//!
//! Decoders read forwards: from a keyframe on, each frame needs the ones before
//! it. Asked for the frames of a clip played backwards one at a time, in
//! decreasing order, a decoder would seek back to the keyframe and decode the
//! whole group of pictures again for every frame shown: with a keyframe every
//! two seconds at 30 fps, up to 60 frames decoded per frame shown.
//!
//! [`ReversedFrameSource`] reads a **window** of frames forwards at once (one
//! seek), keeps them, and hands them out in any order. Played backwards, each
//! frame is then decoded about once, plus one group of pictures per window. The
//! window holds as many frames as half of a memory budget allows (about 60 frames
//! of 1080p video, 15 of 4K), and frames far from the one asked for are
//! forgotten past the budget. When the times asked for go up again (the user
//! scrubs the other way), windows are read from the frame asked for onwards.
//!
//! Frames are read at the nominal start of their frame (the file's nominal frame
//! rate), as the blur and stabilisation analyses read them, so a clip played
//! backwards shows exactly the frames they analysed. The same wrapper serves the
//! export, the preview (around a proxy too) and Android, whatever the backend.

use std::collections::BTreeMap;
use std::sync::Arc;

use kadr_core::media_asset::PictureSize;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_media::{MediaError, VideoFrame, VideoFrameSource};

/// The most memory the frames kept may take (decoded pictures).
const MEMORY_BUDGET_IN_BYTES: usize = 384 * 1024 * 1024;
/// The most frames read in one window, whatever their size.
const MAXIMUM_WINDOW_FRAME_COUNT: u64 = 120;
/// Frames read in one window when the size of a frame is not known.
const FIRST_WINDOW_FRAME_COUNT: u64 = 30;
/// Bytes per pixel of a YUV 4:2:0 picture, as a fraction: 3 / 2.
const YUV_420_BYTES_PER_PIXEL: (usize, usize) = (3, 2);
/// The fewest frames read in one window, even for very large pictures.
const MINIMUM_WINDOW_FRAME_COUNT: u64 = 2;

/// A video source for a clip played backwards: reads windows of frames forwards
/// and hands them out in any order (see the module documentation).
pub(crate) struct ReversedFrameSource {
    /// The decoder reading the file (or its proxy) forwards.
    inner: Box<dyn VideoFrameSource>,
    /// The file's nominal frame rate: frames are numbered and read with it.
    frame_rate: FrameRate,
    /// The number of the file's last frame, when its duration is known.
    last_frame_index: Option<u64>,
    /// The frames kept, by number.
    frames: BTreeMap<u64, Arc<VideoFrame>>,
    /// The memory the frames kept take.
    kept_bytes: usize,
    /// The memory one frame takes: the last frame read's, or expected from the
    /// picture size before the first one.
    frame_bytes: Option<usize>,
    /// The frame asked for last, to tell which way the reading goes.
    last_index_asked: Option<u64>,
    /// The most memory the frames kept may take.
    budget_in_bytes: usize,
}

impl ReversedFrameSource {
    /// Reads `inner`, a video at `frame_rate` lasting `file_duration` and
    /// showing pictures of `picture_size` (when known), in windows.
    pub(crate) fn new(
        inner: Box<dyn VideoFrameSource>,
        frame_rate: FrameRate,
        file_duration: Option<TimeSpan>,
        picture_size: Option<PictureSize>,
    ) -> Self {
        let expected_frame_bytes = picture_size.map(|size| {
            let pixel_count = size.width_in_pixels as usize * size.height_in_pixels as usize;
            pixel_count * YUV_420_BYTES_PER_PIXEL.0 / YUV_420_BYTES_PER_PIXEL.1
        });
        Self::with_budget(
            inner,
            frame_rate,
            file_duration,
            MEMORY_BUDGET_IN_BYTES,
            expected_frame_bytes,
        )
    }

    /// Like [`Self::new`], keeping at most `budget_in_bytes` of frames, each
    /// expected to take `expected_frame_bytes`.
    fn with_budget(
        mut inner: Box<dyn VideoFrameSource>,
        frame_rate: FrameRate,
        file_duration: Option<TimeSpan>,
        budget_in_bytes: usize,
        expected_frame_bytes: Option<usize>,
    ) -> Self {
        // The frames are kept here: the decoder needs not keep them too.
        inner.expect_no_step_back();
        let last_frame_index = file_duration
            .map(|duration| frame_rate.frame_count_covering(duration).saturating_sub(1));
        Self {
            inner,
            frame_rate,
            last_frame_index,
            frames: BTreeMap::new(),
            kept_bytes: 0,
            frame_bytes: expected_frame_bytes,
            last_index_asked: None,
            budget_in_bytes,
        }
    }

    /// How many frames one window reads: half the budget's worth, so the window
    /// read last can stay while the next one is read.
    fn window_frame_count(&self) -> u64 {
        let Some(frame_bytes) = self.frame_bytes else {
            return FIRST_WINDOW_FRAME_COUNT;
        };
        let fitting = (self.budget_in_bytes / 2 / frame_bytes.max(1)) as u64;
        fitting.clamp(MINIMUM_WINDOW_FRAME_COUNT, MAXIMUM_WINDOW_FRAME_COUNT)
    }

    /// The frames to read around frame `index`: ending there when reading goes
    /// backwards (or at first), starting there when it goes forwards.
    fn window_around(&self, index: u64, goes_forwards: bool) -> (u64, u64) {
        let length = self.window_frame_count();
        if goes_forwards {
            let last = index + length - 1;
            (
                index,
                self.last_frame_index.map_or(last, |end| last.min(end)),
            )
        } else {
            (index.saturating_sub(length - 1), index)
        }
    }

    /// Reads frames `first` to `last` (included) forwards, skipping those kept,
    /// for frame `asked_index`: the frames farthest from it are forgotten as
    /// soon as the frames kept go past the budget.
    fn read_frames(&mut self, first: u64, last: u64, asked_index: u64) -> Result<(), MediaError> {
        for index in first..=last {
            if self.frames.contains_key(&index) {
                continue;
            }
            let frame = self
                .inner
                .frame_at(self.frame_rate.timestamp_of_frame(index))?;
            let frame_bytes = byte_size_of(&frame);
            self.frame_bytes = Some(frame_bytes);
            self.kept_bytes += frame_bytes;
            self.frames.insert(index, frame);
            self.forget_frames_far_from(asked_index);
        }
        Ok(())
    }

    /// Forgets the frames farthest from frame `index` until the rest fit the
    /// budget (never frame `index` itself).
    fn forget_frames_far_from(&mut self, index: u64) {
        while self.kept_bytes > self.budget_in_bytes {
            let (Some(first), Some(last)) = (
                self.frames.keys().next().copied(),
                self.frames.keys().next_back().copied(),
            ) else {
                return;
            };
            let farthest = if index.abs_diff(first) >= index.abs_diff(last) {
                first
            } else {
                last
            };
            if farthest == index {
                return;
            }
            if let Some(frame) = self.frames.remove(&farthest) {
                self.kept_bytes = self.kept_bytes.saturating_sub(byte_size_of(&frame));
            }
        }
    }
}

impl VideoFrameSource for ReversedFrameSource {
    fn frame_at(&mut self, source_time: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
        let mut index = self.frame_rate.frame_index_at(source_time);
        if let Some(last) = self.last_frame_index {
            index = index.min(last);
        }
        let goes_forwards = self
            .last_index_asked
            .is_some_and(|previous| index > previous);
        self.last_index_asked = Some(index);
        if let Some(frame) = self.frames.get(&index) {
            return Ok(Arc::clone(frame));
        }
        let (first, last) = self.window_around(index, goes_forwards);
        self.read_frames(first, last, index)?;
        match self.frames.get(&index) {
            Some(frame) => Ok(Arc::clone(frame)),
            None => self
                .inner
                .frame_at(self.frame_rate.timestamp_of_frame(index)),
        }
    }
}

/// The memory a decoded picture takes.
fn byte_size_of(frame: &VideoFrame) -> usize {
    match frame {
        VideoFrame::Rgba(image) => image.as_raw().len(),
        VideoFrame::Yuv420(picture) => {
            picture.y_plane().len() + picture.u_plane().len() + picture.v_plane().len()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use image::RgbaImage;
    use kadr_media::MediaBackend;

    use super::*;

    /// A video whose frame `n` is a 4 × 4 picture of grey level `n`, counting
    /// the times it is asked for.
    struct NumberedFrames {
        frame_rate: FrameRate,
        times_asked: Rc<RefCell<Vec<u64>>>,
    }

    impl VideoFrameSource for NumberedFrames {
        fn frame_at(&mut self, source_time: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
            let index = self.frame_rate.frame_index_at(source_time);
            self.times_asked.borrow_mut().push(index);
            let level = u8::try_from(index % 256).unwrap();
            Ok(Arc::new(VideoFrame::Rgba(RgbaImage::from_pixel(
                4,
                4,
                image::Rgba([level, level, level, 255]),
            ))))
        }
    }

    /// 64 bytes per frame.
    const FRAME_BYTES: usize = 4 * 4 * 4;

    fn numbered_source(budget_in_frames: usize) -> (ReversedFrameSource, Rc<RefCell<Vec<u64>>>) {
        let times_asked = Rc::new(RefCell::new(Vec::new()));
        let source = ReversedFrameSource::with_budget(
            Box::new(NumberedFrames {
                frame_rate: FrameRate::FPS_30,
                times_asked: Rc::clone(&times_asked),
            }),
            FrameRate::FPS_30,
            Some(TimeSpan::from_whole_seconds(10)),
            budget_in_frames * FRAME_BYTES,
            Some(FRAME_BYTES),
        );
        (source, times_asked)
    }

    fn level_of(frame: &VideoFrame) -> u64 {
        u64::from(frame.to_rgba().get_pixel(0, 0).0[0])
    }

    /// The grey level of frame `index` (it counts modulo 256).
    fn level_of_frame(index: u64) -> u64 {
        index % 256
    }

    fn time_of_frame(index: u64) -> Timestamp {
        FrameRate::FPS_30.timestamp_of_frame(index) + TimeSpan::from_ticks(5)
    }

    #[test]
    fn frames_asked_backwards_come_from_windows_read_forwards() {
        // A budget of 20 frames: windows of 10.
        let (mut source, times_asked) = numbered_source(20);

        for index in (0..=99).rev() {
            let frame = source.frame_at(time_of_frame(index)).unwrap();
            assert_eq!(level_of(&frame), index);
        }

        // Every frame read exactly once, in ten windows each read forwards.
        let asked = times_asked.borrow();
        assert_eq!(asked.len(), 100);
        for (window, indices) in asked.chunks(10).enumerate() {
            let first = 90 - 10 * window as u64;
            assert_eq!(indices, (first..first + 10).collect::<Vec<_>>());
        }
        assert!(source.kept_bytes <= 20 * FRAME_BYTES);
    }

    #[test]
    fn the_decoder_is_told_not_to_keep_frames_of_its_own() {
        let backend = crate::test_media::UnreliableVideos::default();
        let video = backend.open_video_source("video.mp4".as_ref()).unwrap();
        assert_eq!(backend.decoders_without_steps_back(), 0);
        let _reversed = ReversedFrameSource::new(video, FrameRate::FPS_30, None, None);
        assert_eq!(backend.decoders_without_steps_back(), 1);
    }

    #[test]
    fn going_forwards_again_reads_windows_forwards() {
        let (mut source, times_asked) = numbered_source(20);

        for index in [50, 49, 48, 51, 52, 53, 54] {
            let frame = source.frame_at(time_of_frame(index)).unwrap();
            assert_eq!(level_of(&frame), index);
        }

        // 41–50 for the first frame, then 51–60 once the times go up.
        let asked = times_asked.borrow();
        assert_eq!(*asked, (41..=60).collect::<Vec<_>>());
    }

    #[test]
    fn times_past_the_end_give_the_last_frame_and_memory_stays_bounded() {
        let (mut source, times_asked) = numbered_source(6);

        let frame = source.frame_at(Timestamp::from_whole_seconds(20)).unwrap();
        assert_eq!(level_of(&frame), level_of_frame(299));
        assert_eq!(*times_asked.borrow(), (297..=299).collect::<Vec<_>>());

        for index in (200..299).rev() {
            assert_eq!(
                level_of(&source.frame_at(time_of_frame(index)).unwrap()),
                level_of_frame(index)
            );
            assert!(source.kept_bytes <= 6 * FRAME_BYTES);
        }
    }
}
