//! The two passes of a tracking analysis, run at the same time: forwards from
//! the selected frame to the last one, and backwards to the first one.
//!
//! Each pass has a thread that decodes its frames ahead of the one that
//! tracks; the forward pass, usually the long one, shrinks them on a third
//! thread. Decoding, shrinking and tracking overlap, and so do the passes: an
//! analysis takes about as long as its slowest part, not the sum of all of
//! them. On a 4K phone video, decoding is that part; on a small video,
//! tracking is.
//!
//! The calling thread only reports the progress, so `on_progress` needs not
//! be `Send`. A video source is not `Send` either: each decoding thread opens
//! its own.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread::{self, Scope, ScopedJoinHandle};
use std::time::Duration;

use std::sync::Arc;

use kadr_media::{MediaBackend, VideoFrame};
use kadr_vision::{GreyImage, Region, TrackedRegion};

use super::{
    BACKWARD_CHUNK_IN_FRAMES, FrameRange, ProgressCounter, RegionTrackingError,
    RegionTrackingRequest, TrackingCancellation, TrackingStart, from_tracking_error,
};
use crate::frame_reading::{FrameReader, shrunk_grey_image};

/// How many frames a decoding thread may have ready ahead of its tracker:
/// enough to absorb uneven decoding times (a jump, a large frame), few enough
/// to keep the memory small (a shrunk frame is under a megabyte).
const FRAMES_DECODED_AHEAD: usize = 8;

/// How many decoded pictures the forward pass's decoding thread may have
/// ready ahead of its shrinking thread: few, since a 4K picture takes 12 MB.
const PICTURES_DECODED_AHEAD: usize = 2;

/// How often the calling thread reports the progress while the passes run.
const PROGRESS_REPORT_INTERVAL: Duration = Duration::from_millis(50);

/// What a decoding thread hands its tracker: a shrunk frame, or why the next
/// one could not be read (and then nothing more).
type DecodedFrame = Result<GreyImage, RegionTrackingError>;

/// What the forward pass's decoding thread hands its shrinking thread.
type DecodedPicture = Result<Arc<VideoFrame>, RegionTrackingError>;

/// The answers of both passes.
pub(super) struct PassAnswers {
    /// The frames before the selected one, nearest first (reverse time).
    pub(super) backward: Vec<TrackedRegion>,
    /// The frames after the selected one, in order.
    pub(super) forward: Vec<TrackedRegion>,
}

/// What every thread of an analysis shares.
struct SharedProgress<'a> {
    /// Frames analysed so far, the selected one included.
    analysed_frame_count: AtomicU64,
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

    fn count_one_frame(&self) {
        self.analysed_frame_count.fetch_add(1, Ordering::Relaxed);
    }

    fn analysed_frame_count(&self) -> u64 {
        self.analysed_frame_count.load(Ordering::Relaxed)
    }
}

/// Where the passes read their frames.
#[derive(Clone, Copy)]
struct FrameSource<'a> {
    backend: &'a dyn MediaBackend,
    request: &'a RegionTrackingRequest,
    shrink_factor: usize,
}

impl FrameSource<'_> {
    fn open_reader(&self) -> Result<FrameReader, RegionTrackingError> {
        Ok(FrameReader::open(
            self.backend,
            &self.request.video_path,
            self.request.frame_rate,
            self.request.picture_size,
            self.shrink_factor,
        )?)
    }
}

/// Follows `selection` (in shrunk pixels) through `frames`, both ways from
/// the selected frame at once, and counts every frame in `counter`, the
/// selected one first.
pub(super) fn track_both_ways(
    backend: &dyn MediaBackend,
    request: &RegionTrackingRequest,
    frames: FrameRange,
    selection: Region,
    shrink_factor: usize,
    counter: &mut ProgressCounter<'_>,
) -> Result<PassAnswers, RegionTrackingError> {
    counter.check_cancellation()?;
    let source = FrameSource {
        backend,
        request,
        shrink_factor,
    };
    let shared = SharedProgress {
        analysed_frame_count: AtomicU64::new(counter.progress.analysed_frame_count),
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
    let (picture_sender, forward_pictures) = mpsc::sync_channel(PICTURES_DECODED_AHEAD);
    let (forward_sender, forward_frames) = mpsc::sync_channel(FRAMES_DECODED_AHEAD);
    let (backward_sender, backward_frames) = mpsc::sync_channel(FRAMES_DECODED_AHEAD);
    // The forward pass reads the selected frame first: both trackers start
    // from it.
    scope.spawn(move || decode_forwards(source, frames, &picture_sender, shared));
    scope.spawn(move || {
        shrink_pictures(
            &forward_pictures,
            source.shrink_factor,
            &forward_sender,
            shared,
        );
    });
    scope.spawn(move || decode_backwards(source, frames, &backward_sender, shared));
    let selected_image = match forward_frames.recv() {
        Ok(image) => image?,
        // The decoding thread stopped before it: the analysis was cancelled.
        Err(_) => return Err(RegionTrackingError::Cancelled),
    };
    shared.count_one_frame();
    counter.report_analysed_frame_count(shared.analysed_frame_count());
    let start = TrackingStart {
        request: source.request,
        image: selected_image,
        selection,
    };
    // The trackers borrow `start`: they run in a scope that ends here.
    thread::scope(|trackers| {
        let (finished_sender, finished) = mpsc::channel();
        let start = &start;
        let track = |frames_to_track: Receiver<DecodedFrame>, frame_count: u64| {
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
    frames_to_track: &Receiver<DecodedFrame>,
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
        // A decoding thread only stops early when asked to.
        let image = frames_to_track
            .recv()
            .map_err(|_| RegionTrackingError::Cancelled)??;
        answers.push(
            tracker
                .track(image)
                .map_err(|error| from_tracking_error(error, start.request))?,
        );
        shared.count_one_frame();
    }
    Ok(answers)
}

/// Reads the selected frame and the ones after it, in order, and hands them
/// over through `sender`, to be shrunk.
fn decode_forwards(
    source: FrameSource<'_>,
    frames: FrameRange,
    sender: &SyncSender<DecodedPicture>,
    shared: &SharedProgress<'_>,
) {
    let mut reader = match source.open_reader() {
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
        // The next thread is gone (a pass failed, or the analysis stopped).
        if sender.send(picture).is_err() || !could_be_read {
            return;
        }
    }
}

/// Shrinks the pictures `pictures` hands over, in order, and hands them on
/// through `sender`, until the last one, an error (handed on too), a stop, or
/// the tracker gone.
fn shrink_pictures(
    pictures: &Receiver<DecodedPicture>,
    shrink_factor: usize,
    sender: &SyncSender<DecodedFrame>,
    shared: &SharedProgress<'_>,
) {
    for picture in pictures {
        if shared.should_stop() {
            return;
        }
        let image = picture.and_then(|picture| Ok(shrunk_grey_image(&picture, shrink_factor)?));
        let could_be_shrunk = image.is_ok();
        if sender.send(image).is_err() || !could_be_shrunk {
            return;
        }
    }
}

/// Reads the frames before the selected one and hands them over nearest
/// first, through `sender`. A decoder is fast forwards and slow backwards:
/// frames are read in chunks of [`BACKWARD_CHUNK_IN_FRAMES`], each read
/// forwards and handed over in reverse.
fn decode_backwards(
    source: FrameSource<'_>,
    frames: FrameRange,
    sender: &SyncSender<DecodedFrame>,
    shared: &SharedProgress<'_>,
) {
    if frames.selected == frames.first {
        return;
    }
    let mut reader = match source.open_reader() {
        Ok(reader) => reader,
        Err(error) => {
            let _ = sender.send(Err(error));
            return;
        }
    };
    let mut chunk_end = frames.selected;
    while chunk_end > frames.first {
        let chunk_start = chunk_end
            .saturating_sub(BACKWARD_CHUNK_IN_FRAMES)
            .max(frames.first);
        let mut chunk = Vec::new();
        for frame_index in chunk_start..chunk_end {
            if shared.should_stop() {
                return;
            }
            match reader.grey_frame(frame_index) {
                Ok(image) => chunk.push(image),
                Err(error) => {
                    let _ = sender.send(Err(error.into()));
                    return;
                }
            }
        }
        for image in chunk.into_iter().rev() {
            if sender.send(Ok(image)).is_err() {
                return;
            }
        }
        chunk_end = chunk_start;
    }
}
