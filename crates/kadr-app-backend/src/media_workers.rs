//! The threads that own decoders: one for preview frames, one for thumbnails.
//! The desktop starts both; the mobile app starts the thumbnail thread for its
//! touch timeline (decision record 0049) and has its own preview thread.
//!
//! Video decoders cannot move between threads (see `CLAUDE.md`), so each kind of
//! picture work has a thread of its own, created once, that keeps its decoders
//! open between requests. Commands send a job and wait for the answer on a
//! channel, from a blocking task so the interface's thread never waits.
//!
//! The preview thread renders two kinds of frames (decision record 0131). A
//! **still** frame (the playhead moved by hand, an edit, a pause) replaces every
//! frame still waiting: while the user drags the playhead, older positions are
//! answered "superseded" instead of piling up. **Playback** frames, asked a few
//! frames ahead while the edit plays, are rendered in the order asked, so the
//! next frames are ready before their time comes.
//!
//! The preview thread runs its parallel loops (shrinking the picture, converting
//! it, composing on the CPU) on itself alone, not on rayon's pool of one thread
//! per core: a loop over the cores ends with its slowest piece, and while other
//! programs keep cores busy, one piece waiting for its turn held up whole frames
//! (decision record 0131).
//!
//! Both read the proxies of heavy videos when they are ready (decision record
//! 0055), listed in [`ReadyProxies`]. Both can be asked to close every file
//! they hold, so the proxy cache can be cleared.
//!
//! Dropping a worker ends its thread and waits for it: nothing the thread holds
//! (decoders, a GPU device) outlives its owner.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};

use kadr_core::media_asset::PictureSize;
use kadr_core::project::Project;
use kadr_core::time::Timestamp;
use kadr_engine::RendererPreference;
use kadr_engine::media_overview::ThumbnailMaker;
use kadr_engine::preview::PreviewRenderer;
use kadr_engine::proxies::ReadyProxies;
use kadr_media::MediaBackend;

use crate::binary_messages::{encode_rgba_picture, encode_yuv_picture};
use crate::command_error::{CommandError, CommandResult, ErrorCode};

/// The answer to a picture job: the encoded picture.
pub type PictureReply = CommandResult<Vec<u8>>;

/// The largest side of a thumbnail: the front ends ask for the size they draw.
pub const LARGEST_THUMBNAIL_SIDE_IN_PIXELS: u32 = 640;

/// A picture size asked by a front end, kept between 16 pixels and
/// `largest_side` on each side.
pub fn bounded_size(width: u32, height: u32, largest_side: u32) -> PictureSize {
    const SMALLEST_SIDE_IN_PIXELS: u32 = 16;
    PictureSize {
        width_in_pixels: width.clamp(SMALLEST_SIDE_IN_PIXELS, largest_side),
        height_in_pixels: height.clamp(SMALLEST_SIDE_IN_PIXELS, largest_side),
    }
}

/// What a preview frame is for, which decides how it waits for its turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewFrameKind {
    /// The frame under the playhead, shown as soon as it comes: it replaces
    /// every frame still waiting, which is answered "superseded".
    Still,
    /// One of the next frames of playback, asked ahead of its time: rendered
    /// after the frames asked before it, never superseded by another one.
    Playback,
}

/// A request for a preview frame.
pub struct PreviewJob {
    /// The project as it was when the frame was asked for.
    pub project: Arc<Project>,
    /// Where on the timeline.
    pub timeline_time: Timestamp,
    /// The largest size the interface can show.
    pub maximum_size: PictureSize,
    /// How the frame waits for its turn.
    pub kind: PreviewFrameKind,
    /// Where the encoded frame goes.
    pub reply: Sender<PictureReply>,
}

/// A request for a thumbnail.
pub struct ThumbnailJob {
    /// The video or picture file.
    pub file_path: PathBuf,
    /// Time from the start of the file.
    pub source_time: Timestamp,
    /// The largest thumbnail size.
    pub maximum_size: PictureSize,
    /// Where the encoded thumbnail goes.
    pub reply: Sender<PictureReply>,
}

/// What a picture thread is asked.
enum WorkerRequest<Job> {
    /// A picture.
    Picture(Job),
    /// Close every open file, then answer.
    CloseFiles(Sender<()>),
}

/// How long [`PreviewWorker::close_files`] and [`ThumbnailWorker::close_files`]
/// wait for the thread, which may be busy with a picture.
const CLOSE_FILES_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// A picture thread and where its requests go.
struct WorkerThread<Job> {
    jobs: Sender<WorkerRequest<Job>>,
    /// `None` once joined.
    thread: Option<JoinHandle<()>>,
}

impl<Job: Send + 'static> WorkerThread<Job> {
    /// Starts the thread `name`, which runs `work` on the requests sent to it.
    fn start(
        name: &str,
        work: impl FnOnce(&Receiver<WorkerRequest<Job>>) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (jobs, received_jobs) = mpsc::channel();
        let thread = thread::Builder::new()
            .name(name.to_string())
            .spawn(move || work(&received_jobs))?;
        Ok(Self {
            jobs,
            thread: Some(thread),
        })
    }

    /// Asks the thread to close its files and waits for it.
    fn close_files(&self) {
        let (answer, answered) = mpsc::channel();
        if self.jobs.send(WorkerRequest::CloseFiles(answer)).is_ok() {
            let _ = answered.recv_timeout(CLOSE_FILES_TIMEOUT);
        }
    }
}

impl<Job> Drop for WorkerThread<Job> {
    /// Ends the thread, which stops once no request can come, and waits for it
    /// (it may be finishing a picture, or still opening the GPU). A thread left
    /// running crashed a test program, which exited while lavapipe was still
    /// compiling the preview's shaders (CLAUDE.md, "Pitfalls").
    fn drop(&mut self) {
        let (no_more_jobs, _) = mpsc::channel();
        drop(std::mem::replace(&mut self.jobs, no_more_jobs));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Sends jobs to the preview thread.
pub struct PreviewWorker {
    worker: WorkerThread<PreviewJob>,
}

impl PreviewWorker {
    /// Starts the preview thread, which draws with the GPU or the CPU as
    /// `renderer` says, and shows videos from the proxies listed in `proxies`
    /// when there are some.
    ///
    /// # Errors
    ///
    /// When the system cannot start a thread.
    pub fn start(
        backend: Arc<dyn MediaBackend>,
        proxies: Arc<ReadyProxies>,
        renderer: RendererPreference,
    ) -> std::io::Result<Self> {
        let worker = WorkerThread::start("kadr-preview", move |jobs| {
            run_preview_thread(backend.as_ref(), renderer, proxies, jobs);
        })?;
        Ok(Self { worker })
    }

    /// Closes every file the preview holds open (they reopen on the next frame).
    /// Blocks for a moment: call it off the interface's thread.
    pub fn close_files(&self) {
        self.worker.close_files();
    }

    /// Asks for a frame; the answer arrives on the returned channel.
    pub fn request_frame(
        &self,
        project: Arc<Project>,
        timeline_time: Timestamp,
        maximum_size: PictureSize,
        kind: PreviewFrameKind,
    ) -> Receiver<PictureReply> {
        let (reply, answer) = mpsc::channel();
        let job = PreviewJob {
            project,
            timeline_time,
            maximum_size,
            kind,
            reply,
        };
        if let Err(mpsc::SendError(WorkerRequest::Picture(job))) =
            self.worker.jobs.send(WorkerRequest::Picture(job))
        {
            let _ = job.reply.send(Err(worker_stopped("preview")));
        }
        answer
    }
}

/// Sends jobs to the thumbnail thread.
pub struct ThumbnailWorker {
    worker: WorkerThread<ThumbnailJob>,
}

impl ThumbnailWorker {
    /// Starts the thumbnail thread, which reads videos from the proxies listed
    /// in `proxies` when there are some.
    ///
    /// # Errors
    ///
    /// When the system cannot start a thread.
    pub fn start(
        backend: Arc<dyn MediaBackend>,
        proxies: Arc<ReadyProxies>,
    ) -> std::io::Result<Self> {
        let worker = WorkerThread::start("kadr-thumbnails", move |jobs| {
            run_thumbnail_thread(backend.as_ref(), proxies, jobs);
        })?;
        Ok(Self { worker })
    }

    /// Closes every file the thumbnail thread holds open. Blocks for a moment:
    /// call it off the interface's thread.
    pub fn close_files(&self) {
        self.worker.close_files();
    }

    /// Asks for a thumbnail; the answer arrives on the returned channel.
    pub fn request_thumbnail(
        &self,
        file_path: PathBuf,
        source_time: Timestamp,
        maximum_size: PictureSize,
    ) -> Receiver<PictureReply> {
        let (reply, answer) = mpsc::channel();
        let job = ThumbnailJob {
            file_path,
            source_time,
            maximum_size,
            reply,
        };
        if let Err(mpsc::SendError(WorkerRequest::Picture(job))) =
            self.worker.jobs.send(WorkerRequest::Picture(job))
        {
            let _ = job.reply.send(Err(worker_stopped("thumbnail")));
        }
        answer
    }
}

fn worker_stopped(worker_name: &str) -> CommandError {
    CommandError::internal(format!("the {worker_name} thread has stopped"))
}

fn run_preview_thread(
    backend: &dyn MediaBackend,
    renderer: RendererPreference,
    proxies: Arc<ReadyProxies>,
    jobs: &Receiver<WorkerRequest<PreviewJob>>,
) {
    // Kept until the thread ends: dropping it ends the pool.
    let _parallel_loops_on_this_thread = run_parallel_loops_on_this_thread();
    // `GpuIfAvailable` falls back to the CPU instead of failing.
    let mut renderer = match PreviewRenderer::new(renderer) {
        Ok(renderer) => renderer,
        Err(error) => {
            answer_every_job_with_error(jobs, &error.to_string());
            return;
        }
    };
    renderer.use_proxies(proxies);
    let mut waiting_jobs = VecDeque::new();
    loop {
        if waiting_jobs.is_empty() {
            let Ok(request) = jobs.recv() else {
                return;
            };
            take_preview_request(request, &mut waiting_jobs, &mut renderer);
        }
        while let Ok(newer_request) = jobs.try_recv() {
            take_preview_request(newer_request, &mut waiting_jobs, &mut renderer);
        }
        let Some(job) = waiting_jobs.pop_front() else {
            continue;
        };
        let result = renderer
            .render_frame(&job.project, backend, job.timeline_time, job.maximum_size)
            .map(|picture| encode_yuv_picture(&picture))
            .map_err(|error| CommandError::new(ErrorCode::PreviewFailed, error));
        let _ = job.reply.send(result);
    }
}

/// Makes the parallel loops this thread starts run on this thread alone. The
/// returned pool must live as long as the thread renders; `None` (never seen)
/// leaves them on rayon's global pool.
///
/// On the owner's laptop with ten of its 22 cores kept busy by another program,
/// a 1080 × 1920 preview frame took 64 ms in the middle (95 %: 390 ms) with
/// rayon's global pool and 21 to 30 ms on one thread; with every core free, 8 ms
/// and 14 ms. Rayon then leaves a small record allocated for this thread, once
/// per preview thread.
fn run_parallel_loops_on_this_thread() -> Option<rayon::ThreadPool> {
    rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .use_current_thread()
        .build()
        .ok()
}

/// Closes the files at once when asked, or puts a frame in line.
fn take_preview_request(
    request: WorkerRequest<PreviewJob>,
    waiting_jobs: &mut VecDeque<PreviewJob>,
    renderer: &mut PreviewRenderer,
) {
    match request {
        WorkerRequest::Picture(job) => put_preview_job_in_line(job, waiting_jobs),
        WorkerRequest::CloseFiles(answer) => {
            renderer.close_open_files();
            let _ = answer.send(());
        }
    }
}

/// Puts `job` at the end of the line; a still frame first answers every frame
/// waiting before it "superseded".
fn put_preview_job_in_line(job: PreviewJob, waiting_jobs: &mut VecDeque<PreviewJob>) {
    if job.kind == PreviewFrameKind::Still {
        for older_job in waiting_jobs.drain(..) {
            let _ = older_job.reply.send(Err(CommandError::new(
                ErrorCode::Superseded,
                "a newer frame was asked for",
            )));
        }
    }
    waiting_jobs.push_back(job);
}

fn answer_every_job_with_error(jobs: &Receiver<WorkerRequest<PreviewJob>>, details: &str) {
    while let Ok(request) = jobs.recv() {
        match request {
            WorkerRequest::Picture(job) => {
                let _ = job
                    .reply
                    .send(Err(CommandError::new(ErrorCode::PreviewFailed, details)));
            }
            WorkerRequest::CloseFiles(answer) => {
                let _ = answer.send(());
            }
        }
    }
}

/// The next thing to do on the thumbnail thread, waiting for one when there is
/// nothing: closing the files as soon as it is asked, otherwise the thumbnail
/// asked last. On a timeline sliding under a finger, the last ones asked are
/// the ones in sight; the others wait. `None` once nobody can ask any more.
fn take_newest_thumbnail_request(
    jobs: &Receiver<WorkerRequest<ThumbnailJob>>,
    waiting_jobs: &mut Vec<ThumbnailJob>,
) -> Option<WorkerRequest<ThumbnailJob>> {
    loop {
        let request = if waiting_jobs.is_empty() {
            jobs.recv().ok()?
        } else {
            match jobs.try_recv() {
                Ok(request) => request,
                Err(TryRecvError::Empty) => return waiting_jobs.pop().map(WorkerRequest::Picture),
                // The owner is gone, and waits for this thread to end.
                Err(TryRecvError::Disconnected) => return None,
            }
        };
        match request {
            WorkerRequest::Picture(job) => waiting_jobs.push(job),
            close_files @ WorkerRequest::CloseFiles(_) => return Some(close_files),
        }
    }
}

fn run_thumbnail_thread(
    backend: &dyn MediaBackend,
    proxies: Arc<ReadyProxies>,
    jobs: &Receiver<WorkerRequest<ThumbnailJob>>,
) {
    let mut thumbnail_maker = ThumbnailMaker::new();
    thumbnail_maker.use_proxies(proxies);
    let mut waiting_jobs = Vec::new();
    while let Some(request) = take_newest_thumbnail_request(jobs, &mut waiting_jobs) {
        let job = match request {
            WorkerRequest::Picture(job) => job,
            WorkerRequest::CloseFiles(answer) => {
                thumbnail_maker.close_open_files();
                let _ = answer.send(());
                continue;
            }
        };
        let result = thumbnail_maker
            .thumbnail_at(backend, &job.file_path, job.source_time, job.maximum_size)
            .map(|thumbnail| {
                encode_rgba_picture(thumbnail.width(), thumbnail.height(), thumbnail.as_raw())
            })
            .map_err(|error| {
                CommandError::new(ErrorCode::PreviewFailed, error).about_file(&job.file_path)
            });
        let _ = job.reply.send(result);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use kadr_core::project::ProjectSettings;
    use rayon::iter::{IntoParallelIterator, ParallelIterator};

    use super::*;

    /// A job for frame `frame_index` (at one tick per frame) and where its answer comes.
    fn preview_job(
        frame_index: u64,
        kind: PreviewFrameKind,
    ) -> (PreviewJob, Receiver<PictureReply>) {
        let (reply, answer) = mpsc::channel();
        let job = PreviewJob {
            project: Arc::new(Project::new(ProjectSettings::landscape_1080p())),
            timeline_time: Timestamp::from_ticks(frame_index),
            maximum_size: PictureSize {
                width_in_pixels: 64,
                height_in_pixels: 36,
            },
            kind,
            reply,
        };
        (job, answer)
    }

    fn frames_in_line(waiting_jobs: &VecDeque<PreviewJob>) -> Vec<u64> {
        waiting_jobs
            .iter()
            .map(|job| job.timeline_time.ticks())
            .collect()
    }

    fn was_superseded(answer: &Receiver<PictureReply>) -> bool {
        matches!(answer.try_recv(), Ok(Err(error)) if error.code == ErrorCode::Superseded)
    }

    #[test]
    fn playback_frames_wait_in_the_order_asked() {
        let mut waiting_jobs = VecDeque::new();
        let mut answers = Vec::new();
        for frame_index in 1..=4 {
            let (job, answer) = preview_job(frame_index, PreviewFrameKind::Playback);
            put_preview_job_in_line(job, &mut waiting_jobs);
            answers.push(answer);
        }
        assert_eq!(frames_in_line(&waiting_jobs), [1, 2, 3, 4]);
        assert!(answers.iter().all(|answer| answer.try_recv().is_err()));
    }

    #[test]
    fn a_still_frame_supersedes_every_frame_waiting_before_it() {
        let mut waiting_jobs = VecDeque::new();
        let (first_still, first_still_answer) = preview_job(1, PreviewFrameKind::Still);
        put_preview_job_in_line(first_still, &mut waiting_jobs);
        let (playback, playback_answer) = preview_job(2, PreviewFrameKind::Playback);
        put_preview_job_in_line(playback, &mut waiting_jobs);
        let (still, still_answer) = preview_job(9, PreviewFrameKind::Still);
        put_preview_job_in_line(still, &mut waiting_jobs);
        assert_eq!(frames_in_line(&waiting_jobs), [9]);
        assert!(was_superseded(&first_still_answer));
        assert!(was_superseded(&playback_answer));
        assert!(still_answer.try_recv().is_err());

        // Playback frames asked after it wait behind it.
        let (next, _next_answer) = preview_job(10, PreviewFrameKind::Playback);
        put_preview_job_in_line(next, &mut waiting_jobs);
        assert_eq!(frames_in_line(&waiting_jobs), [9, 10]);
    }

    #[test]
    fn the_preview_threads_parallel_loops_run_on_it_alone() {
        let threads_seen = thread::spawn(|| {
            let _pool = run_parallel_loops_on_this_thread();
            let this_thread = thread::current().id();
            let threads: std::collections::HashSet<_> = (0..1_000)
                .into_par_iter()
                .map(|_| thread::current().id())
                .collect();
            (
                rayon::current_num_threads(),
                threads.len(),
                threads.contains(&this_thread),
            )
        })
        .join()
        .unwrap();
        assert_eq!(threads_seen, (1, 1, true));
    }

    fn thumbnail_job(second: i64) -> (ThumbnailJob, Receiver<PictureReply>) {
        let (reply, answer) = mpsc::channel();
        let job = ThumbnailJob {
            file_path: PathBuf::from("a.mp4"),
            source_time: Timestamp::from_whole_seconds(second),
            maximum_size: bounded_size(64, 64, LARGEST_THUMBNAIL_SIDE_IN_PIXELS),
            reply,
        };
        (job, answer)
    }

    #[test]
    fn the_thumbnail_asked_last_is_made_first_and_closing_files_does_not_wait() {
        let (sender, jobs) = mpsc::channel();
        let mut waiting_jobs = Vec::new();
        for second in [1, 2, 3] {
            sender
                .send(WorkerRequest::Picture(thumbnail_job(second).0))
                .unwrap();
        }
        let second_taken = |request: Option<WorkerRequest<ThumbnailJob>>| match request {
            Some(WorkerRequest::Picture(job)) => Some(job.source_time),
            _ => None,
        };
        assert_eq!(
            second_taken(take_newest_thumbnail_request(&jobs, &mut waiting_jobs)),
            Some(Timestamp::from_whole_seconds(3))
        );
        sender
            .send(WorkerRequest::Picture(thumbnail_job(4).0))
            .unwrap();
        sender
            .send(WorkerRequest::CloseFiles(mpsc::channel().0))
            .unwrap();
        assert!(matches!(
            take_newest_thumbnail_request(&jobs, &mut waiting_jobs),
            Some(WorkerRequest::CloseFiles(_))
        ));
        for expected in [4, 2, 1] {
            assert_eq!(
                second_taken(take_newest_thumbnail_request(&jobs, &mut waiting_jobs)),
                Some(Timestamp::from_whole_seconds(expected))
            );
        }
        drop(sender);
        assert!(take_newest_thumbnail_request(&jobs, &mut waiting_jobs).is_none());
    }

    #[test]
    fn dropping_a_worker_waits_for_its_thread_to_end() {
        let has_ended = Arc::new(AtomicBool::new(false));
        let thread_has_ended = Arc::clone(&has_ended);
        let worker = WorkerThread::<ThumbnailJob>::start("kadr-test-worker", move |jobs| {
            while jobs.recv().is_ok() {}
            // Still busy (opening the GPU, say) when its owner goes.
            thread::sleep(Duration::from_millis(100));
            thread_has_ended.store(true, Ordering::SeqCst);
        })
        .unwrap();
        drop(worker);
        assert!(
            has_ended.load(Ordering::SeqCst),
            "the thread outlived its worker"
        );
    }
}
