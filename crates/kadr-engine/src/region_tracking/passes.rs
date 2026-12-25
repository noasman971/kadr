//! The two passes of a tracking analysis, run at the same time: forwards from
//! the selected frame to the last one, and backwards to the first one.
//!
//! Each pass has three threads: one decodes its frames, one makes them ready to
//! be tracked (their smaller sizes; the forward pass, usually the long one,
//! shrinks them there too), one tracks. The three overlap, and so do the passes:
//! an analysis takes about as long as its slowest part, not the sum of all of
//! them. On a 4K phone video, decoding is that part.
//!
//! A tracker gives each frame back once it no longer needs it, and the thread
//! that prepares them fills it again: the frames in flight are the only ones
//! there are.
//!
//! A decoder is fast forwards and slow backwards: the backward pass reads long
//! chunks of frames forwards, each while the one after it in the video is
//! tracked in reverse. Two chunks at most are in memory, their length bounded by
//! the memory they take ([`backward_chunk_length`]).
//!
//! The calling thread only reports the progress, so `on_progress` needs not
//! be `Send`. A video source is not `Send` either: each decoding thread opens
//! its own.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::thread::{self, Scope, ScopedJoinHandle};
use std::time::Duration;

use kadr_core::media_asset::PictureSize;
use kadr_media::{MediaBackend, VideoFrame};
use kadr_vision::{CompactGreyImage, GreyImage, Region, TrackedRegion, TrackingFrame};

use super::{
    FrameRange, ProgressCounter, RegionTrackingError, RegionTrackingRequest, TrackingCancellation,
    TrackingStart, from_tracking_error,
};
use crate::frame_reading::{
    FrameReader, shrink_brightness_compactly, shrink_brightness_into, threads_of_this_processor,
};

/// How many frames a pass may have ready ahead of its tracker: enough to absorb
/// uneven decoding times (a jump, a large frame), few enough to keep the memory
/// small: a frame made ready takes 1.7 MB for a 16:9 video, and 3.8 MB for a
/// portrait one, whose shrunk pictures are larger (only their width is bounded).
const FRAMES_READY_AHEAD: usize = 8;

/// How many decoded pictures the forward pass's decoding thread may have
/// ready ahead of the one that shrinks them: few, since a 4K picture takes
/// 12 MB.
const PICTURES_DECODED_AHEAD: usize = 2;

/// The memory a chunk of the backward pass may take. Before each chunk, the
/// decoder jumps to the keyframe before it and decodes again what lies between:
/// long chunks jump less often. 64 MiB are 145 frames of a 16:9 video, about 5
/// seconds, and 64 frames of a portrait one. A phone has less memory to spare: 72
/// frames of a 16:9 video, 32 of a portrait one.
const BACKWARD_CHUNK_IN_BYTES: usize = if cfg!(target_os = "android") {
    32 << 20
} else {
    64 << 20
};

/// The most frames in a chunk, however small they are: nothing is tracked before
/// a chunk is whole, and encoders rarely put more frames between two keyframes.
const LONGEST_BACKWARD_CHUNK_IN_FRAMES: usize = 300;

/// What the progress counts for each frame: that it was decoded, and that it was
/// tracked.
const STEPS_PER_FRAME: u64 = 2;

/// How often the calling thread reports the progress while the passes run.
const PROGRESS_REPORT_INTERVAL: Duration = Duration::from_millis(50);

/// What a tracker is handed: a frame made ready, or why the next one could not
/// be read (and then nothing more).
type PreparedFrame = Result<TrackingFrame, RegionTrackingError>;

/// What the forward pass's decoding thread hands over, in order.
type DecodedPicture = Result<Arc<VideoFrame>, RegionTrackingError>;

/// What the backward pass's decoding thread hands over, the chunk nearest to the
/// selected frame first: shrunk images, each chunk's in the video's order.
type DecodedChunk = Result<Vec<CompactGreyImage>, RegionTrackingError>;

/// Where the backward pass's decoding thread puts its chunks, and takes back the
/// memory of those that were tracked.
struct ChunkSender {
    chunks: SyncSender<DecodedChunk>,
    spent_chunks: Receiver<Vec<CompactGreyImage>>,
}

/// The other side of [`ChunkSender`].
struct DecodedChunks {
    chunks: Receiver<DecodedChunk>,
    spent_chunks: Sender<Vec<CompactGreyImage>>,
}

/// Both sides of the backward pass's chunks. A chunk is handed over when the one
/// before it is spent, never ahead: two at most are in memory.
fn chunks_decoded_ahead() -> (ChunkSender, DecodedChunks) {
    let (chunk_sender, chunks) = mpsc::sync_channel(0);
    let (spent_sender, spent_chunks) = mpsc::channel();
    (
        ChunkSender {
            chunks: chunk_sender,
            spent_chunks,
        },
        DecodedChunks {
            chunks,
            spent_chunks: spent_sender,
        },
    )
}

/// Where a tracker takes its frames, and gives back those it no longer needs.
struct PreparedFrames {
    frames: Receiver<PreparedFrame>,
    spent_frames: Sender<TrackingFrame>,
}

/// The other side of [`PreparedFrames`]: makes frames ready, over the spent ones.
struct FramePreparer {
    frames: SyncSender<PreparedFrame>,
    spent_frames: Receiver<TrackingFrame>,
}

/// Both sides of the frames made ready for a tracker.
fn frames_made_ready_ahead() -> (FramePreparer, PreparedFrames) {
    let (frame_sender, frames) = mpsc::sync_channel(FRAMES_READY_AHEAD);
    let (spent_sender, spent_frames) = mpsc::channel();
    (
        FramePreparer {
            frames: frame_sender,
            spent_frames,
        },
        PreparedFrames {
            frames,
            spent_frames: spent_sender,
        },
    )
}

impl FramePreparer {
    /// Makes ready the frame whose image `fill` writes, and hands it over, or
    /// `fill`'s error. Returns whether another one is worth preparing: not after
    /// an error, nor when the tracker is gone.
    fn hand_over(
        &self,
        fill: impl FnOnce(&mut GreyImage) -> Result<(), RegionTrackingError>,
    ) -> bool {
        let mut frame = self.spent_frames.try_recv().unwrap_or_default();
        let prepared = frame.refill(fill).map(|()| frame);
        let could_be_prepared = prepared.is_ok();
        self.frames.send(prepared).is_ok() && could_be_prepared
    }
}

/// The answers of both passes.
pub(super) struct PassAnswers {
    /// The frames before the selected one, nearest first (reverse time).
    pub(super) backward: Vec<TrackedRegion>,
    /// The frames after the selected one, in order.
    pub(super) forward: Vec<TrackedRegion>,
}

/// What every thread of an analysis shares.
struct SharedProgress<'a> {
    /// The steps done so far, [`STEPS_PER_FRAME`] for each frame.
    ///
    /// Counting only frames tracked, the progress stood still for seconds on a 4K
    /// video while the backward pass decoded a long chunk, then jumped. Counting
    /// only frames decoded, it was complete for seconds while two chunks were still
    /// to be tracked.
    steps_done: AtomicU64,
    /// Set when a pass fails, so the other threads stop early.
    has_stopped: AtomicBool,
    cancellation: &'a TrackingCancellation,
}

impl SharedProgress<'_> {
    /// Whether the threads should stop: the analysis was cancelled, or a pass
    /// failed.
    fn should_stop(&self) -> bool {
        self.cancellation.is_cancelled() || self.has_stopped.load(Ordering::Relaxed)
    }

    fn stop(&self) {
        self.has_stopped.store(true, Ordering::Relaxed);
    }

    /// Counts one of the steps of a frame: decoded, or tracked.
    fn count_one_step(&self) {
        self.steps_done.fetch_add(1, Ordering::Relaxed);
    }

    /// The steps done so far, as whole frames: all of them only once the last one
    /// is tracked.
    fn analysed_frame_count(&self) -> u64 {
        self.steps_done.load(Ordering::Relaxed) / STEPS_PER_FRAME
    }
}

/// Where the passes read their frames.
#[derive(Clone, Copy)]
pub(super) struct FrameSource<'a> {
    backend: &'a dyn MediaBackend,
    request: &'a RegionTrackingRequest,
    shrink_factor: usize,
    /// How many frames the backward pass reads at once.
    backward_chunk_in_frames: usize,
    /// How many threads the decoders of both passes share: as many as the processor
    /// runs. When each one started that many, the preview's slowest frames came a
    /// third later (decision record 0079).
    decoding_threads: usize,
}

impl<'a> FrameSource<'a> {
    /// The frames of `request`'s video, shrunk by `shrink_factor`.
    pub(super) fn new(
        backend: &'a dyn MediaBackend,
        request: &'a RegionTrackingRequest,
        shrink_factor: usize,
    ) -> Self {
        Self {
            backend,
            request,
            shrink_factor,
            backward_chunk_in_frames: backward_chunk_length(request.picture_size, shrink_factor),
            decoding_threads: threads_of_this_processor(),
        }
    }

    fn open_reader(&self, most_threads: NonZeroUsize) -> Result<FrameReader, RegionTrackingError> {
        Ok(FrameReader::open(
            self.backend,
            &self.request.video_path,
            self.request.frame_rate,
            self.request.picture_size,
            most_threads,
        )?)
    }
}

/// How many threads the decoder of each pass may start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DecodingThreads {
    forward: NonZeroUsize,
    backward: NonZeroUsize,
}

impl DecodingThreads {
    /// Shares `thread_count` between the passes by how many of `frames` each one
    /// reads: with a selection near an end of the clip, one of them has nearly
    /// everything to read.
    ///
    /// Each one gets half of them at least. A pass with few frames ends soon, and
    /// its decoder still has to jump: it reads all the frames from the keyframe
    /// before, during which a stop is not answered.
    fn shared_by(thread_count: usize, frames: FrameRange) -> Self {
        let backward_frame_count = frames.selected - frames.first;
        let backward = (thread_count as u64 * backward_frame_count / frames.count()) as usize;
        let half_at_least = |share: usize| {
            NonZeroUsize::new(share.max(thread_count / 2)).unwrap_or(NonZeroUsize::MIN)
        };
        Self {
            forward: half_at_least(thread_count - backward),
            backward: half_at_least(backward),
        }
    }
}

/// Follows `selection` (in shrunk pixels) through `frames`, both ways from
/// the selected frame at once, and counts every frame in `counter`, the
/// selected one first.
pub(super) fn track_both_ways(
    source: FrameSource<'_>,
    frames: FrameRange,
    selection: Region,
    counter: &mut ProgressCounter<'_>,
) -> Result<PassAnswers, RegionTrackingError> {
    counter.check_cancellation()?;
    let shared = SharedProgress {
        steps_done: AtomicU64::new(counter.progress.analysed_frame_count * STEPS_PER_FRAME),
        has_stopped: AtomicBool::new(false),
        cancellation: counter.cancellation,
    };
    let answers = thread::scope(|scope| {
        let answers = run_passes(scope, source, frames, selection, &shared, counter);
        // Threads still running (after a failure) stop at their next frame,
        // before the scope waits for them.
        shared.stop();
        answers
    })?;
    counter.report_analysed_frame_count(shared.analysed_frame_count());
    Ok(answers)
}

/// Starts the threads of both passes in `scope` and reports the progress
/// until they end.
fn run_passes<'scope>(
    scope: &'scope Scope<'scope, '_>,
    source: FrameSource<'scope>,
    frames: FrameRange,
    selection: Region,
    shared: &'scope SharedProgress<'scope>,
    counter: &mut ProgressCounter<'_>,
) -> Result<PassAnswers, RegionTrackingError> {
    let (picture_sender, pictures) = mpsc::sync_channel(PICTURES_DECODED_AHEAD);
    let (chunk_sender, chunks) = chunks_decoded_ahead();
    let (forward_preparer, forward_frames) = frames_made_ready_ahead();
    let (backward_preparer, backward_frames) = frames_made_ready_ahead();
    let threads = DecodingThreads::shared_by(source.decoding_threads, frames);
    // The forward pass reads the selected frame first: both trackers start
    // from it.
    scope.spawn(move || {
        decode_forwards(source, threads.forward, frames, &picture_sender, shared);
    });
    scope.spawn(move || {
        prepare_pictures(&pictures, source.shrink_factor, &forward_preparer, shared);
    });
    scope.spawn(move || {
        decode_backwards(source, threads.backward, frames, &chunk_sender, shared);
    });
    scope.spawn(move || prepare_chunks(&chunks, &backward_preparer, shared));
    let selected_frame = match forward_frames.frames.recv() {
        Ok(frame) => frame?,
        // The decoding thread stopped before it: the analysis was cancelled.
        Err(_) => return Err(RegionTrackingError::Cancelled),
    };
    // Nothing is left to do for the selected frame: it is where the tracking
    // starts from.
    shared.count_one_step();
    // That frame alone: both passes may have decoded others by now.
    counter.report_analysed_frame_count(counter.progress.analysed_frame_count + 1);
    let start = TrackingStart {
        request: source.request,
        frame: selected_frame,
        selection,
    };
    // The trackers borrow `start`: they run in a scope that ends here.
    thread::scope(|trackers| {
        let (finished_sender, finished) = mpsc::channel();
        let start = &start;
        let track = |frames_to_track: PreparedFrames, frame_count: u64| {
            let finished_sender = finished_sender.clone();
            move || {
                let answers = track_frames(start, &frames_to_track, frame_count, shared);
                if answers.is_err() {
                    shared.stop();
                }
                // Nobody may be waiting any more; that is fine.
                let _ = finished_sender.send(());
                answers
            }
        };
        let forward = trackers.spawn(track(forward_frames, frames.last - frames.selected));
        let backward = trackers.spawn(track(backward_frames, frames.selected - frames.first));
        drop(finished_sender);
        report_progress_until_both_finish(&finished, shared, counter);
        first_failure_or_answers(joined(forward), joined(backward))
    })
}

/// Reports the frames analysed so far every [`PROGRESS_REPORT_INTERVAL`],
/// until both trackers have said they finished (or ended without saying so,
/// by panicking).
fn report_progress_until_both_finish(
    finished: &Receiver<()>,
    shared: &SharedProgress<'_>,
    counter: &mut ProgressCounter<'_>,
) {
    let mut finished_passes = 0;
    while finished_passes < 2 {
        counter.report_analysed_frame_count(shared.analysed_frame_count());
        match finished.recv_timeout(PROGRESS_REPORT_INTERVAL) {
            Ok(()) => finished_passes += 1,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Both passes' answers, or the error of the pass that failed first: the
/// other one then only stopped, which it reports as a cancellation.
fn first_failure_or_answers(
    forward: Result<Vec<TrackedRegion>, RegionTrackingError>,
    backward: Result<Vec<TrackedRegion>, RegionTrackingError>,
) -> Result<PassAnswers, RegionTrackingError> {
    match (forward, backward) {
        (Ok(forward), Ok(backward)) => Ok(PassAnswers { backward, forward }),
        (Err(RegionTrackingError::Cancelled), Err(error))
        | (Err(error), Err(_) | Ok(_))
        | (Ok(_), Err(error)) => Err(error),
    }
}

/// What a thread returned; its panic goes on in the calling thread.
fn joined<T>(handle: ScopedJoinHandle<'_, T>) -> T {
    match handle.join() {
        Ok(value) => value,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Tracks the `frame_count` frames that `frames_to_track` hands over, in
/// that order, from the selected frame.
fn track_frames(
    start: &TrackingStart<'_>,
    frames_to_track: &PreparedFrames,
    frame_count: u64,
    shared: &SharedProgress<'_>,
) -> Result<Vec<TrackedRegion>, RegionTrackingError> {
    let mut answers = Vec::with_capacity(usize::try_from(frame_count).unwrap_or_default());
    if frame_count == 0 {
        return Ok(answers);
    }
    let mut tracker = start.start_tracker()?;
    while (answers.len() as u64) < frame_count {
        if shared.should_stop() {
            return Err(RegionTrackingError::Cancelled);
        }
        // The threads before this one only stop early when asked to.
        let frame = frames_to_track
            .frames
            .recv()
            .map_err(|_| RegionTrackingError::Cancelled)??;
        let (answer, spent_frame) = tracker
            .track_prepared(frame)
            .map_err(|error| from_tracking_error(error, start.request))?;
        answers.push(answer);
        shared.count_one_step();
        // Nobody takes it once the last frame is ready; that is fine.
        let _ = frames_to_track.spent_frames.send(spent_frame);
    }
    Ok(answers)
}

/// Reads the selected frame and the ones after it, in order, decoded on
/// `most_threads` threads at most, and hands them over through `sender`, to be
/// shrunk.
fn decode_forwards(
    source: FrameSource<'_>,
    most_threads: NonZeroUsize,
    frames: FrameRange,
    sender: &SyncSender<DecodedPicture>,
    shared: &SharedProgress<'_>,
) {
    let mut reader = match source.open_reader(most_threads) {
        Ok(reader) => reader,
        Err(error) => {
            let _ = sender.send(Err(error));
            return;
        }
    };
    for frame_index in frames.selected..=frames.last {
        if shared.should_stop() {
            return;
        }
        let picture = reader.picture(frame_index).map_err(Into::into);
        let could_be_read = picture.is_ok();
        shared.count_one_step();
        // The next thread is gone (a pass failed, or the analysis stopped).
        if sender.send(picture).is_err() || !could_be_read {
            return;
        }
    }
}

/// Shrinks the pictures `pictures` hands over and makes them ready for the
/// tracker, in order, until the last one, an error (handed on too), a stop, or
/// the tracker gone.
fn prepare_pictures(
    pictures: &Receiver<DecodedPicture>,
    shrink_factor: usize,
    preparer: &FramePreparer,
    shared: &SharedProgress<'_>,
) {
    for picture in pictures {
        let goes_on = !shared.should_stop()
            && preparer
                .hand_over(|image| Ok(shrink_brightness_into(image, &*picture?, shrink_factor)?));
        if !goes_on {
            return;
        }
    }
}

/// Makes the images of each chunk ready for the tracker, the last one first,
/// until the last chunk, an error (handed on too), a stop, or the tracker gone.
fn prepare_chunks(decoded: &DecodedChunks, preparer: &FramePreparer, shared: &SharedProgress<'_>) {
    for chunk in &decoded.chunks {
        let chunk = match chunk {
            Ok(chunk) => chunk,
            Err(error) => {
                preparer.hand_over(|_| Err(error));
                return;
            }
        };
        for compact_image in chunk.iter().rev() {
            let goes_on = !shared.should_stop()
                && preparer.hand_over(|image| {
                    compact_image.write_into(image);
                    Ok(())
                });
            if !goes_on {
                return;
            }
        }
        // Nobody takes it once the last chunk is decoded; that is fine.
        let _ = decoded.spent_chunks.send(chunk);
    }
}

/// How many frames the backward pass reads at once, for a video of `picture_size`
/// shrunk by `shrink_factor` (see [`BACKWARD_CHUNK_IN_BYTES`]).
fn backward_chunk_length(picture_size: PictureSize, shrink_factor: usize) -> usize {
    let side = |side_in_pixels: u32| side_in_pixels as usize / shrink_factor.max(1);
    let image_in_bytes = CompactGreyImage::size_in_bytes(
        side(picture_size.width_in_pixels),
        side(picture_size.height_in_pixels),
        shrink_factor,
    );
    (BACKWARD_CHUNK_IN_BYTES / image_in_bytes.max(1)).clamp(1, LONGEST_BACKWARD_CHUNK_IN_FRAMES)
}

/// Reads the frames before the selected one, decoded on `most_threads` threads at
/// most, in chunks each read forwards, the nearest chunk first, and hands them over
/// through `sender`.
fn decode_backwards(
    source: FrameSource<'_>,
    most_threads: NonZeroUsize,
    frames: FrameRange,
    sender: &ChunkSender,
    shared: &SharedProgress<'_>,
) {
    if frames.selected == frames.first {
        return;
    }
    let mut reader = match source.open_reader(most_threads) {
        Ok(reader) => reader,
        Err(error) => {
            let _ = sender.chunks.send(Err(error));
            return;
        }
    };
    let mut chunk_end = frames.selected;
    while chunk_end > frames.first {
        let chunk_start = chunk_end
            .saturating_sub(source.backward_chunk_in_frames as u64)
            .max(frames.first);
        let mut chunk = sender.spent_chunks.try_recv().unwrap_or_default();
        chunk.resize_with((chunk_end - chunk_start) as usize, Default::default);
        let read = read_chunk(&mut reader, &mut chunk, chunk_start, source, shared);
        let could_be_read = read.is_ok();
        // The next thread is gone (a pass failed, or the analysis stopped).
        if sender.chunks.send(read.map(|()| chunk)).is_err() || !could_be_read {
            return;
        }
        chunk_end = chunk_start;
    }
}

/// Reads the frames from `first_frame` on into the images of `chunk`, or stops
/// with [`RegionTrackingError::Cancelled`] when the analysis does.
fn read_chunk(
    reader: &mut FrameReader,
    chunk: &mut [CompactGreyImage],
    first_frame: u64,
    source: FrameSource<'_>,
    shared: &SharedProgress<'_>,
) -> Result<(), RegionTrackingError> {
    for (frame_index, image) in (first_frame..).zip(chunk) {
        if shared.should_stop() {
            return Err(RegionTrackingError::Cancelled);
        }
        let picture = reader.picture(frame_index)?;
        shrink_brightness_compactly(image, &picture, source.shrink_factor)?;
        shared.count_one_step();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};
    use kadr_core::effect::{PixelRegion, RegionSampleOrigin};
    use kadr_core::time::{FrameRate, Timestamp};
    use kadr_media::MediaError;
    use kadr_vision::synthetic_scenes::{SceneFrame, SceneObject};
    use kadr_vision::{RegionTracker, TrackingState, shrink_factor_for_tracking};

    use super::super::TrackingProgress;
    use super::*;
    use crate::frame_reading::shrunk_grey_image;
    use crate::test_media::DrawnVideo;

    const WIDTH: usize = 240;
    const HEIGHT: usize = 160;

    /// Fewer frames than the backward pass goes through: it reads several chunks,
    /// the last one shorter.
    const BACKWARD_CHUNK_IN_FRAMES: usize = 30;

    /// The threads both decoders may start together in the tests.
    const DECODING_THREADS: usize = 8;

    const FRAMES: FrameRange = FrameRange {
        first: 3,
        selected: 75,
        last: 96,
    };

    /// Where the object is in frame `index`: it goes to and fro.
    fn object_region(index: u64) -> Region {
        let swing = (index as f32 * 0.11).sin();
        Region::from_top_left(90.0 + 60.0 * swing, 50.0 + 12.0 * swing, 40.0, 48.0)
    }

    /// Frame `index`: the object over a background, hidden for a while on each
    /// side of the selected frame.
    fn scene_picture(index: u64) -> VideoFrame {
        let object = object_region(index);
        let is_hidden = (30..40).contains(&index) || (82..88).contains(&index);
        let image = SceneFrame {
            width: WIDTH,
            height: HEIGHT,
            background_seed: 3,
            background_offset_in_pixels: 0.0,
            object: Some(SceneObject {
                region: object,
                texture_seed: 4,
            }),
            obstacle: is_hidden.then(|| object.scaled_by(1.4)),
        }
        .render();
        VideoFrame::Rgba(RgbaImage::from_fn(
            WIDTH as u32,
            HEIGHT as u32,
            |column, row| {
                let value = image.value(column as usize, row as usize).round() as u8;
                Rgba([value, value, value, 255])
            },
        ))
    }

    fn request() -> RegionTrackingRequest {
        RegionTrackingRequest {
            video_path: "drawn.mp4".into(),
            frame_rate: FrameRate::FPS_30,
            picture_size: PictureSize {
                width_in_pixels: WIDTH as u32,
                height_in_pixels: HEIGHT as u32,
            },
            source_start: Timestamp::ZERO,
            source_end: Timestamp::ZERO,
            selection_time: Timestamp::ZERO,
            selection: PixelRegion {
                left_in_pixels: 0.0,
                top_in_pixels: 0.0,
                width_in_pixels: 0.0,
                height_in_pixels: 0.0,
            },
            selection_origin: RegionSampleOrigin::UserSelection,
        }
    }

    /// Runs both passes on `video`, stopping them once `cancel_after` frames are
    /// analysed. Every thread has closed the video by then.
    fn track(
        video: &DrawnVideo,
        frames: FrameRange,
        cancel_after: Option<u64>,
    ) -> Result<PassAnswers, RegionTrackingError> {
        let cancellation = TrackingCancellation::new();
        let mut last_count = 0;
        let mut on_progress = |progress: TrackingProgress| {
            assert!(progress.analysed_frame_count > last_count);
            last_count = progress.analysed_frame_count;
            if cancel_after.is_some_and(|count| last_count >= count) {
                cancellation.cancel();
            }
        };
        let mut counter = ProgressCounter {
            progress: TrackingProgress {
                analysed_frame_count: 0,
                total_frame_count: frames.count(),
            },
            on_progress: &mut on_progress,
            cancellation: &cancellation,
        };
        let request = request();
        let source = FrameSource {
            backward_chunk_in_frames: BACKWARD_CHUNK_IN_FRAMES,
            decoding_threads: DECODING_THREADS,
            ..FrameSource::new(video, &request, 1)
        };
        let answers = track_both_ways(source, frames, object_region(frames.selected), &mut counter);
        assert!(!video.is_open(), "every thread has ended");
        if answers.is_ok() {
            assert_eq!(last_count, frames.count());
        }
        answers
    }

    /// The answers of a tracker given the same frames one after the other.
    fn tracked_one_at_a_time(
        selected: u64,
        frame_indices: impl Iterator<Item = u64>,
    ) -> Vec<TrackedRegion> {
        let image_of = |index| shrunk_grey_image(&scene_picture(index), 1).unwrap();
        let mut tracker =
            RegionTracker::start(image_of(selected), object_region(selected)).unwrap();
        frame_indices
            .map(|index| tracker.track(image_of(index)).unwrap())
            .collect()
    }

    #[test]
    fn both_passes_answer_what_a_tracker_alone_does_to_the_bit() {
        let video = DrawnVideo::new(|index| Ok(scene_picture(index)));
        let answers = track(&video, FRAMES, None).unwrap();
        let backward = tracked_one_at_a_time(FRAMES.selected, (3..75).rev());
        let forward = tracked_one_at_a_time(FRAMES.selected, 76..=96);
        assert_eq!(answers.backward, backward);
        assert_eq!(answers.forward, forward);
        let was_lost = |answers: &[TrackedRegion]| {
            answers
                .iter()
                .any(|answer| answer.state == TrackingState::Lost)
        };
        assert!(was_lost(&backward) && was_lost(&forward));
        assert_eq!(video.frames_read(), 94, "each frame is read once");
    }

    #[test]
    fn both_decoders_share_the_threads_of_the_processor() {
        let video = DrawnVideo::new(|index| Ok(scene_picture(index)));
        track(&video, FRAMES, None).unwrap();
        // 22 frames to read forwards, 72 backwards.
        assert_eq!(video.decoding_threads(), [4, 6]);

        let threads_of = |processor: usize, selected: u64| {
            let frames = FrameRange {
                first: 100,
                selected,
                last: 399,
            };
            let threads = DecodingThreads::shared_by(processor, frames);
            (threads.forward.get(), threads.backward.get())
        };
        for (processor, selected, expected) in [
            (12, 250, (6, 6)),
            // Only one pass has frames to read, or nearly.
            (12, 100, (12, 6)),
            (12, 101, (12, 6)),
            (12, 399, (6, 11)),
            // A small processor: one each at least.
            (4, 250, (2, 2)),
            (2, 250, (1, 1)),
            (1, 250, (1, 1)),
            (0, 250, (1, 1)),
        ] {
            assert_eq!(threads_of(processor, selected), expected, "{processor}");
        }
    }

    #[test]
    fn backward_chunks_are_as_long_as_their_memory_allows() {
        // The figures of decision record 0079.
        let (landscape, portrait) = if cfg!(target_os = "android") {
            (72, 32)
        } else {
            (145, 64)
        };
        for (width_in_pixels, height_in_pixels, expected_length) in [
            (1920, 1080, landscape),
            (3840, 2160, landscape),
            (1080, 1920, portrait),
            (2160, 3840, portrait),
        ] {
            let size = PictureSize {
                width_in_pixels,
                height_in_pixels,
            };
            let shrink_factor = shrink_factor_for_tracking(width_in_pixels as usize);
            assert_eq!(
                backward_chunk_length(size, shrink_factor),
                expected_length,
                "{size:?}"
            );
        }
    }

    #[test]
    fn backward_chunks_are_bounded_by_their_memory_and_their_length() {
        let size = |width_in_pixels, height_in_pixels| PictureSize {
            width_in_pixels,
            height_in_pixels,
        };
        for (picture_size, shrink_factor) in [
            (size(1920, 1080), 3),
            (size(3840, 2160), 6),
            (size(1080, 1920), 2),
            (size(12_000, 9_000), 19),
            (size(320, 240), 1),
        ] {
            let length = backward_chunk_length(picture_size, shrink_factor);
            let (width, height) = (
                picture_size.width_in_pixels as usize / shrink_factor,
                picture_size.height_in_pixels as usize / shrink_factor,
            );
            let image_in_bytes = CompactGreyImage::size_in_bytes(width, height, shrink_factor);
            assert!((25..=LONGEST_BACKWARD_CHUNK_IN_FRAMES).contains(&length));
            assert!(length * image_in_bytes <= BACKWARD_CHUNK_IN_BYTES);
        }
        // Never none, whatever the sizes say.
        assert_eq!(backward_chunk_length(size(100_000, 100_000), 1), 1);
        assert_eq!(
            backward_chunk_length(size(0, 0), 0),
            LONGEST_BACKWARD_CHUNK_IN_FRAMES
        );
    }

    #[test]
    fn the_progress_is_complete_only_once_every_frame_is_tracked() {
        // One long chunk, decoded whole before its first frame is tracked. Stopping
        // when the progress says that all is done stops nothing: all is done.
        let frames = FrameRange {
            first: 0,
            selected: BACKWARD_CHUNK_IN_FRAMES as u64,
            last: BACKWARD_CHUNK_IN_FRAMES as u64,
        };
        let video = DrawnVideo::new(|index| Ok(scene_picture(index)));
        let answers = track(&video, frames, Some(frames.count())).unwrap();
        assert_eq!(answers.backward.len(), BACKWARD_CHUNK_IN_FRAMES);
    }

    #[test]
    fn a_pass_without_frames_has_no_answer() {
        for (first, last) in [(20, 24), (14, 20), (20, 20)] {
            let video = DrawnVideo::new(|index| Ok(scene_picture(index)));
            let frames = FrameRange {
                first,
                selected: 20,
                last,
            };
            let answers = track(&video, frames, None).unwrap();
            assert_eq!(answers.backward.len() as u64, 20 - first);
            assert_eq!(answers.forward.len() as u64, last - 20);
        }
    }

    #[test]
    fn a_broken_frame_of_either_pass_ends_both() {
        // Before, at and after the selected frame.
        for broken_frame in [20, 75, 90] {
            let video = DrawnVideo::new(move |index| match index {
                _ if index == broken_frame => Err(DrawnVideo::broken_frame()),
                _ => Ok(scene_picture(index)),
            });
            assert!(
                matches!(
                    track(&video, FRAMES, None),
                    Err(RegionTrackingError::Media(
                        MediaError::DecodingFailed { .. }
                    ))
                ),
                "frame {broken_frame}"
            );
        }
    }

    #[test]
    fn pictures_of_another_size_end_the_analysis() {
        for smaller_frame in [20, 90] {
            for smaller_side in [100, 0] {
                let video = DrawnVideo::new(move |index| match index {
                    _ if index == smaller_frame => {
                        Ok(VideoFrame::Rgba(RgbaImage::new(smaller_side, smaller_side)))
                    }
                    _ => Ok(scene_picture(index)),
                });
                assert!(matches!(
                    track(&video, FRAMES, None),
                    Err(RegionTrackingError::VideoSizeChanged)
                ));
            }
        }
    }

    #[test]
    fn a_video_that_cannot_be_opened_is_an_error() {
        assert!(matches!(
            track(&DrawnVideo::missing(), FRAMES, None),
            Err(RegionTrackingError::Media(MediaError::NoVideoStream { .. }))
        ));
    }

    #[test]
    fn a_stop_ends_every_thread() {
        let endless = FrameRange {
            first: 0,
            selected: 100_000,
            last: 200_000,
        };
        // As soon as the selected frame is read, then in the middle of the passes.
        for stop_after in [1, 40] {
            let video = DrawnVideo::new(|index| Ok(scene_picture(index)));
            assert!(matches!(
                track(&video, endless, Some(stop_after)),
                Err(RegionTrackingError::Cancelled)
            ));
        }
    }
}
