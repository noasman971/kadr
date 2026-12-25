//! Measuring the camera's motion from each frame of a video to the next, on
//! several threads.
//!
//! Only the comparison of two frames needs the one before it: it stays in
//! order, on the calling thread. Everything around it overlaps:
//!
//! ```text
//! decoding ──pictures──▶ preparing (each its turn) ──frames──▶ calling thread
//!                             ▲                                  │  ▲ points of a
//!                             └──────── frames to fill again ◀───┘  ▼ frame, in parts
//!                                                              following
//! ```
//!
//! - One thread decodes the pictures, in order.
//! - The preparing threads take them in turn (the first picture for the first
//!   thread, the second for the second, and so on round): they shrink a picture
//!   and make it ready to be compared. The calling thread takes the frames in the
//!   same turn, so they come back in order without being sorted.
//! - The calling thread follows the points of each frame into the next one,
//!   sharing them with the following threads, and works out the motion.
//!
//! Every thread does what the analysis did alone, on the same values and in the
//! same order: the motions are the same to the bit. Frames go back to the
//! preparing threads, which write the next ones over them, so the memory stays
//! small and is not asked from the system again for every frame.
//!
//! **Stopping.** The channels hold a few frames only, and a thread whose neighbour
//! is gone ends: when the calling thread returns (the end, an error, a stop asked
//! by the user), the others end after the frame they are on, and the scope waits
//! for them.

use std::num::NonZeroUsize;
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread::{self, Scope};

use kadr_media::{MediaBackend, VideoFrame};
use kadr_vision::camera_motion::{CameraMotionEstimator, CameraMotionFrame, PointsToFollow};
use kadr_vision::{Point, SimilarityTransform};

use super::{StabilizationError, StabilizationRequest};
use crate::frame_reading::{FrameReader, shrink_brightness_into, threads_of_this_processor};
use crate::region_tracking::TrackingCancellation;

/// How many frames each preparing thread may have ready ahead of the calling
/// thread: enough to absorb uneven times, few enough to keep the memory small (a
/// frame made ready takes 1.7 MB for a 16:9 video, 3.8 MB for a portrait one).
const FRAMES_READY_AHEAD: usize = 2;

/// A processor that runs at least this many threads at once gets several for each
/// kind of work. On 4 or 8, the preview's frames took up to twice as long beside
/// them, for an analysis that ended 10 % sooner (decision record 0079).
const MANY_THREADS: usize = 12;

/// A decoded picture, or why it could not be read (and then nothing more).
type DecodedPicture = Result<Arc<VideoFrame>, StabilizationError>;

/// A frame made ready, or why there is none (and then nothing more).
type PreparedFrame = Result<CameraMotionFrame, StabilizationError>;

/// How many threads share the work, besides the calling one and the one that
/// reads the video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AnalysisThreads {
    /// Threads the video's decoder may start.
    pub(super) decoding: NonZeroUsize,
    /// Threads making frames ready, each on its own frame (at least one).
    pub(super) preparing: usize,
    /// Threads following a part of each frame's points.
    pub(super) following: usize,
}

impl AnalysisThreads {
    /// For the processor Kadr runs on.
    pub(super) fn for_this_processor() -> Self {
        Self::for_processor_running(threads_of_this_processor())
    }

    /// For a processor that runs `thread_count` threads at once.
    ///
    /// The decoder starts half as many: with more, the preview's frames came late
    /// while the user went on editing. More of the other threads gained nothing
    /// measurable on a computer that runs 12, where the decoding is what takes the
    /// time (decision record 0079).
    fn for_processor_running(thread_count: usize) -> Self {
        let has_many_threads = thread_count >= MANY_THREADS;
        Self {
            decoding: NonZeroUsize::new(thread_count / 2).unwrap_or(NonZeroUsize::MIN),
            preparing: if has_many_threads { 2 } else { 1 },
            following: usize::from(has_many_threads),
        }
    }
}

/// Where the frames come from.
#[derive(Clone, Copy)]
pub(super) struct MotionSource<'a> {
    pub(super) backend: &'a dyn MediaBackend,
    pub(super) request: &'a StabilizationRequest,
    pub(super) shrink_factor: usize,
}

/// The calling thread's side of a preparing thread.
struct PreparingThread {
    prepared_frames: Receiver<PreparedFrame>,
    spent_frames: Sender<CameraMotionFrame>,
}

/// The calling thread's side of a following thread.
struct FollowingThread {
    parts: Sender<PointsToFollow>,
    answers: Receiver<Vec<(Point, Point)>>,
}

/// Compares each frame of `frame_indices` with the one before it and gives
/// `on_motion` the camera's motion between them, in the pixels of the shrunk
/// frames, in order (`None` for the first frame, and where it could not be
/// measured). `cancellation` is checked before every frame.
///
/// # Errors
///
/// The first thing that went wrong, in the order of the frames; every thread has
/// ended by then.
pub(super) fn measure_frame_motions(
    source: MotionSource<'_>,
    frame_indices: RangeInclusive<u64>,
    threads: AnalysisThreads,
    cancellation: &TrackingCancellation,
    on_motion: &mut dyn FnMut(u64, Option<SimilarityTransform>),
) -> Result<(), StabilizationError> {
    thread::scope(|scope| {
        let preparing_threads = start_decoding_and_preparing(
            scope,
            source,
            frame_indices.clone(),
            threads,
            cancellation,
        );
        let following_threads = start_following_threads(scope, threads.following);
        let mut estimator = CameraMotionEstimator::new();
        for (frame_index, thread) in frame_indices.zip(preparing_threads.iter().cycle()) {
            if cancellation.is_cancelled() {
                return Err(StabilizationError::Cancelled);
            }
            // The other threads only stop early when asked to.
            let frame = thread
                .prepared_frames
                .recv()
                .map_err(|_| StabilizationError::Cancelled)??;
            let motion = estimator
                .push_prepared_frame(frame, |points| follow_together(points, &following_threads))
                .map_err(|_| StabilizationError::VideoSizeChanged)?;
            if let Some(spent_frame) = estimator.take_spent_frame() {
                // The thread may have finished its last frame: nothing to fill.
                let _ = thread.spent_frames.send(spent_frame);
            }
            on_motion(frame_index, motion);
        }
        Ok(())
    })
}

/// Starts the decoding thread and the preparing ones in `scope`.
fn start_decoding_and_preparing<'scope>(
    scope: &'scope Scope<'scope, '_>,
    source: MotionSource<'scope>,
    frame_indices: RangeInclusive<u64>,
    threads: AnalysisThreads,
    cancellation: &'scope TrackingCancellation,
) -> Vec<PreparingThread> {
    let (picture_senders, preparing_threads): (Vec<_>, Vec<_>) = (0..threads.preparing.max(1))
        .map(|_| {
            // Handed over directly: a picture of a 4K video takes 12 MB.
            let (picture_sender, pictures) = mpsc::sync_channel(0);
            let (frame_sender, prepared_frames) = mpsc::sync_channel(FRAMES_READY_AHEAD);
            let (spent_sender, spent_frames) = mpsc::channel();
            scope.spawn(move || {
                prepare_frames(
                    &pictures,
                    source.shrink_factor,
                    &spent_frames,
                    &frame_sender,
                );
            });
            let thread = PreparingThread {
                prepared_frames,
                spent_frames: spent_sender,
            };
            (picture_sender, thread)
        })
        .unzip();
    scope.spawn(move || {
        decode_pictures(
            source,
            threads.decoding,
            frame_indices,
            &picture_senders,
            cancellation,
        );
    });
    preparing_threads
}

/// Reads the frames in order, decoded on `most_threads` threads at most, and hands
/// them over to each of `senders` in turn.
fn decode_pictures(
    source: MotionSource<'_>,
    most_threads: NonZeroUsize,
    frame_indices: RangeInclusive<u64>,
    senders: &[SyncSender<DecodedPicture>],
    cancellation: &TrackingCancellation,
) {
    let request = source.request;
    let opened = FrameReader::open(
        source.backend,
        &request.video_path,
        request.frame_rate,
        request.picture_size,
        most_threads,
    );
    let mut reader = match opened {
        Ok(reader) => reader,
        Err(error) => {
            // Whoever waits for the first frame hears about it.
            if let Some(sender) = senders.first() {
                let _ = sender.send(Err(error.into()));
            }
            return;
        }
    };
    for (frame_index, sender) in frame_indices.zip(senders.iter().cycle()) {
        if cancellation.is_cancelled() {
            return;
        }
        let picture = reader.picture(frame_index).map_err(Into::into);
        let could_be_read = picture.is_ok();
        // The next thread is gone: the analysis stopped.
        if sender.send(picture).is_err() || !could_be_read {
            return;
        }
    }
}

/// Shrinks the pictures `pictures` hands over and makes them ready to be
/// compared, over the `spent_frames` that came back, until the last one, an error
/// (handed on too), or nobody to hand them to.
fn prepare_frames(
    pictures: &Receiver<DecodedPicture>,
    shrink_factor: usize,
    spent_frames: &Receiver<CameraMotionFrame>,
    sender: &SyncSender<PreparedFrame>,
) {
    for picture in pictures {
        let prepared = picture.and_then(|picture| {
            let mut frame = spent_frames.try_recv().unwrap_or_default();
            frame.refill(|image| shrink_brightness_into(image, &picture, shrink_factor))?;
            Ok(frame)
        });
        let could_be_prepared = prepared.is_ok();
        if sender.send(prepared).is_err() || !could_be_prepared {
            return;
        }
    }
}

/// Starts `thread_count` threads in `scope` that follow the points they are
/// handed.
fn start_following_threads<'scope>(
    scope: &'scope Scope<'scope, '_>,
    thread_count: usize,
) -> Vec<FollowingThread> {
    (0..thread_count)
        .map(|_| {
            let (part_sender, parts) = mpsc::channel::<PointsToFollow>();
            let (answer_sender, answers) = mpsc::channel();
            scope.spawn(move || {
                for part in parts {
                    let followed = part.follow();
                    // Before the answer: the calling thread then holds the frames
                    // alone, and can have them filled again.
                    drop(part);
                    if answer_sender.send(followed).is_err() {
                        return;
                    }
                }
            });
            FollowingThread {
                parts: part_sender,
                answers,
            }
        })
        .collect()
}

/// Follows `points` on the calling thread and on `threads`, a part each, and puts
/// the answers together in the order of the points.
fn follow_together(points: &PointsToFollow, threads: &[FollowingThread]) -> Vec<(Point, Point)> {
    let mut parts = points.split(threads.len() + 1).into_iter();
    let own_part = parts.next();
    let handed_over: Vec<(&FollowingThread, PointsToFollow)> = threads.iter().zip(parts).collect();
    for (thread, part) in &handed_over {
        // A thread that is gone panicked: see below.
        let _ = thread.parts.send(part.clone());
    }
    let mut followed = own_part.map_or_else(Vec::new, |part| part.follow());
    for (thread, part) in handed_over {
        // Without an answer (the thread panicked, which the scope passes on when
        // it ends), the part is followed here.
        followed.extend(thread.answers.recv().unwrap_or_else(|_| part.follow()));
    }
    followed
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};
    use kadr_core::media_asset::PictureSize;
    use kadr_core::time::{FrameRate, Timestamp};
    use kadr_media::MediaError;

    use super::*;
    use crate::frame_reading::shrunk_grey_image;
    use crate::test_media::DrawnVideo;

    const WIDTH: u32 = 160;
    const HEIGHT: u32 = 96;

    /// Every way to share the work the tests go through: none of it, what the
    /// program uses, and more threads than frames ready.
    const THREADS: [AnalysisThreads; 4] = [
        AnalysisThreads {
            decoding: NonZeroUsize::MIN,
            preparing: 1,
            following: 0,
        },
        AnalysisThreads {
            decoding: NonZeroUsize::new(6).unwrap(),
            preparing: 2,
            following: 1,
        },
        AnalysisThreads {
            decoding: NonZeroUsize::new(2).unwrap(),
            preparing: 3,
            following: 4,
        },
        AnalysisThreads {
            decoding: NonZeroUsize::MIN,
            preparing: 9,
            following: 2,
        },
    ];

    /// A frame of a picture with details, filmed by a camera that shakes. The
    /// brightness jumps at frame 12, as at a cut.
    fn shaken_frame(index: u64) -> VideoFrame {
        let shake = (index as f32 * 1.9).sin() * 3.0;
        let base = if index < 12 { 20.0 } else { 140.0 };
        VideoFrame::Rgba(RgbaImage::from_fn(WIDTH, HEIGHT, |column, row| {
            let (x, y) = (column as f32 + shake, row as f32 - 0.5 * shake);
            let detail = (x * 0.31).sin() * (y * 0.23).cos() + (x * 0.07 + y * 0.11).sin();
            let value = (base + 25.0 * (detail + 2.0)) as u8;
            Rgba([value, value, value, 255])
        }))
    }

    fn request() -> StabilizationRequest {
        StabilizationRequest {
            video_path: "drawn.mp4".into(),
            frame_rate: FrameRate::FPS_30,
            picture_size: PictureSize {
                width_in_pixels: WIDTH,
                height_in_pixels: HEIGHT,
            },
            source_start: Timestamp::ZERO,
            source_end: Timestamp::ZERO,
        }
    }

    type Motions = Vec<(u64, Option<SimilarityTransform>)>;

    /// The motions measured before the end, and how the measure ended.
    fn measure(
        video: &DrawnVideo,
        frame_indices: RangeInclusive<u64>,
        threads: AnalysisThreads,
        cancel_after: Option<u64>,
    ) -> (Motions, Result<(), StabilizationError>) {
        let cancellation = TrackingCancellation::new();
        let request = request();
        let source = MotionSource {
            backend: video,
            request: &request,
            shrink_factor: 1,
        };
        let mut motions = Vec::new();
        let result = measure_frame_motions(
            source,
            frame_indices,
            threads,
            &cancellation,
            &mut |index, motion| {
                motions.push((index, motion));
                if cancel_after == Some(index) {
                    cancellation.cancel();
                }
            },
        );
        assert!(!video.is_open(), "every thread has ended");
        (motions, result)
    }

    /// The motions of the same frames, each made ready and compared in turn on
    /// one thread.
    fn motions_one_at_a_time(frame_indices: RangeInclusive<u64>) -> Motions {
        let mut estimator = CameraMotionEstimator::new();
        frame_indices
            .map(|index| {
                let image = shrunk_grey_image(&shaken_frame(index), 1).unwrap();
                (index, estimator.push_frame(image).unwrap())
            })
            .collect()
    }

    #[test]
    fn several_threads_measure_what_one_does_to_the_bit() {
        let expected = motions_one_at_a_time(5..=29);
        let measured_count = expected.iter().filter(|(_, motion)| motion.is_some());
        assert_eq!(
            measured_count.count(),
            23,
            "all but the first frame and the cut"
        );
        for threads in THREADS {
            let video = DrawnVideo::new(|index| Ok(shaken_frame(index)));
            let (motions, result) = measure(&video, 5..=29, threads, None);
            result.unwrap();
            assert_eq!(motions, expected, "{threads:?}");
            assert_eq!(video.frames_read(), 25, "each frame is read once");
            assert_eq!(video.decoding_threads(), [threads.decoding.get()]);
        }
    }

    #[test]
    fn a_single_frame_has_no_motion() {
        for threads in THREADS {
            let video = DrawnVideo::new(|index| Ok(shaken_frame(index)));
            let (motions, result) = measure(&video, 7..=7, threads, None);
            result.unwrap();
            assert_eq!(motions, [(7, None)]);
        }
    }

    #[test]
    fn a_broken_frame_ends_the_measure_after_the_frames_before_it() {
        for threads in THREADS {
            let video = DrawnVideo::new(|index| match index {
                20 => Err(DrawnVideo::broken_frame()),
                _ => Ok(shaken_frame(index)),
            });
            let (motions, result) = measure(&video, 5..=40, threads, None);
            assert!(matches!(
                result,
                Err(StabilizationError::Media(MediaError::DecodingFailed { .. }))
            ));
            assert_eq!(motions, motions_one_at_a_time(5..=19), "{threads:?}");
            assert_eq!(video.frames_read(), 16, "nothing is read after it");
        }
    }

    #[test]
    fn a_video_that_cannot_be_opened_is_an_error() {
        for threads in THREADS {
            let (motions, result) = measure(&DrawnVideo::missing(), 0..=9, threads, None);
            assert!(matches!(
                result,
                Err(StabilizationError::Media(MediaError::NoVideoStream { .. }))
            ));
            assert!(motions.is_empty());
        }
    }

    #[test]
    fn pictures_of_another_size_end_the_measure() {
        // Smaller ones are found when they are compared; too small to be shrunk,
        // when they are prepared.
        for smaller_side in [64, 0] {
            for threads in THREADS {
                let video = DrawnVideo::new(move |index| match index {
                    8 => Ok(VideoFrame::Rgba(RgbaImage::new(smaller_side, smaller_side))),
                    _ => Ok(shaken_frame(index)),
                });
                let (motions, result) = measure(&video, 0..=20, threads, None);
                assert!(matches!(result, Err(StabilizationError::VideoSizeChanged)));
                assert_eq!(motions.len(), 8, "{threads:?}");
            }
        }
    }

    #[test]
    fn a_stop_is_answered_after_the_frame_being_measured() {
        for threads in THREADS {
            let video = DrawnVideo::new(|index| Ok(shaken_frame(index)));
            let (motions, result) = measure(&video, 0..=100_000, threads, Some(6));
            assert!(matches!(result, Err(StabilizationError::Cancelled)));
            assert_eq!(motions.len(), 7, "{threads:?}");
            // Those in the channels, and those each thread was working on.
            let most_ahead = threads.preparing * (FRAMES_READY_AHEAD + 2) + 1;
            assert!(video.frames_read() <= 7 + most_ahead, "{threads:?}");
        }
    }

    #[test]
    fn the_preview_keeps_a_share_of_every_processor() {
        // The threads the processor runs, then those the analysis starts to
        // decode, prepare and follow.
        for (processor, decoding, preparing, following) in [
            (0, 1, 1, 0),
            (1, 1, 1, 0),
            (2, 1, 1, 0),
            (4, 2, 1, 0),
            (8, 4, 1, 0),
            (12, 6, 2, 1),
            (22, 11, 2, 1),
        ] {
            assert_eq!(
                AnalysisThreads::for_processor_running(processor),
                AnalysisThreads {
                    decoding: NonZeroUsize::new(decoding).unwrap(),
                    preparing,
                    following,
                },
                "{processor} threads"
            );
        }
    }
}
