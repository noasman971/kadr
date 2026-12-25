//! The threads that own decoders: one for preview frames, one for thumbnails.
//! The desktop starts both; the mobile app starts the thumbnail thread for its
//! touch timeline (decision record 0049) and has its own preview thread.
//!
//! Video decoders cannot move between threads (see `CLAUDE.md`), so each kind of
//! picture work has a thread of its own, created once, that keeps its decoders
//! open between requests. Commands send a job and wait for the answer on a
//! channel, from a blocking task so the interface's thread never waits. A
//! thumbnail can be told to a function instead ([`TellPicture`]), so that no
//! thread waits: a timeline asks for tens of them at once.
//!
//! The preview thread renders two kinds of frames (decision record 0131). A
//! **still** frame (the playhead moved by hand, an edit, a pause) replaces every
//! frame still waiting: while the user drags the playhead, older positions are
//! answered "superseded" instead of piling up. A **quick** still frame, asked while
//! the playhead is dragged, may show a video without a proxy a little early (decision
//! record 0077); the exact one follows. **Playback** frames, asked a few
//! frames ahead while the edit plays, are rendered in the order asked, so the
//! next frames are ready before their time comes.
//!
//! The thumbnail thread makes two kinds of pictures too (`ThumbnailLine`): the
//! timeline's, the last asked first, then the home screen's covers, the first
//! asked first. The thumbnails of one file asked together (a clip coming into
//! sight) are made in the order of their times: read backwards, each one would
//! decode again what the one before it did. The timeline's line can be kept short
//! ([`ThumbnailWorker::start_with_short_line`]): on a timeline sliding fast, the
//! first ones asked are out of sight long before their turn comes.
//!
//! Given an [`OverviewCache`] ([`ThumbnailWorker::start_keeping_thumbnails`]), the
//! thumbnail thread answers what it finds there as soon as it is asked, before
//! making any other, and keeps there what it makes (decision record 0077). It looks
//! there again when a thumbnail's turn comes: one asked several times is made once.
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

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use kadr_core::media_asset::PictureSize;
use kadr_core::project::Project;
use kadr_core::time::Timestamp;
use kadr_engine::RendererPreference;
use kadr_engine::media_overview::ThumbnailMaker;
use kadr_engine::overview_cache::OverviewCache;
use kadr_engine::preview::{PreviewError, PreviewRenderer};
use kadr_engine::proxies::ReadyProxies;
use kadr_media::{MediaBackend, YuvPicture};
use serde::Deserialize;

use crate::binary_messages::{encode_rgba_picture, encode_yuv_picture};
use crate::command_error::{CommandError, CommandResult, ErrorCode};

/// The answer to a picture job: the encoded picture.
pub type PictureReply = CommandResult<Vec<u8>>;

/// Hears the answer to a thumbnail job, on the thread that made it: it must not
/// wait for anything. Dropped without a word if the thread ends first.
pub type TellPicture = Box<dyn FnOnce(PictureReply) + Send>;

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PreviewFrameKind {
    /// The frame under the playhead, shown as soon as it comes: it replaces
    /// every frame still waiting, which is answered "superseded".
    Still,
    /// The same for a moment, while the playhead is dragged: a video read from its
    /// original may show the keyframe a little before, which comes much sooner
    /// ([`PreviewRenderer::render_quick_frame`]). Whoever asks for it asks for the
    /// exact frame next.
    QuickStill,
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

/// A cover's place among the covers: the first asked is made first
/// ([`ThumbnailWorker::take_cover_turn`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CoverTurn(u64);

/// What a thumbnail is for, which decides how it waits for its turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbnailUse {
    /// A tile of the timeline: the last asked is made first. On a timeline
    /// sliding under a finger, the last ones asked are the ones in sight.
    Timeline,
    /// A project's cover on the home screen: made once no tile waits, in the
    /// order of the turns. They are all asked at once, the ones in sight first.
    Cover(CoverTurn),
}

/// A request for a thumbnail.
pub struct ThumbnailJob {
    /// What it is for.
    pub shown_in: ThumbnailUse,
    /// The video or picture file.
    pub file_path: PathBuf,
    /// Time from the start of the file.
    pub source_time: Timestamp,
    /// The largest thumbnail size.
    pub maximum_size: PictureSize,
    /// When it was asked for.
    pub asked_at: Instant,
    /// Hears the encoded thumbnail.
    pub tell: TellPicture,
}

impl ThumbnailJob {
    /// Answers that nobody waits for this thumbnail any more, and why.
    fn supersede(self, reason: &str) {
        (self.tell)(Err(CommandError::new(ErrorCode::Superseded, reason)));
    }
}

/// What a picture thread is asked.
enum WorkerRequest<Job> {
    /// A picture.
    Picture(Job),
    /// The project is left: answer the pictures of it still waiting
    /// "superseded".
    ProjectLeft,
    /// Close every open file, then answer.
    CloseFiles(Sender<()>),
}

/// How long [`PreviewWorker::close_files`] and [`ThumbnailWorker::close_files`]
/// wait for the thread, which may be busy with a picture.
const CLOSE_FILES_TIMEOUT: Duration = Duration::from_secs(10);

/// How long the preview keeps open the files of clips that are not shown, once no
/// frame is asked any more. Longer than any pause of playback or of a hand that
/// moves the playhead.
const IDLE_FILES_STAY_OPEN_FOR: Duration = Duration::from_secs(2);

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

    /// Has the pictures of the project waiting forgotten, then the files closed,
    /// without waiting for it: what is asked next comes after.
    fn leave_project(&self) {
        // A thread that stopped has nothing waiting and no file open.
        let _ = self.jobs.send(WorkerRequest::ProjectLeft);
        let (nobody_waits, _) = mpsc::channel();
        let _ = self.jobs.send(WorkerRequest::CloseFiles(nobody_waits));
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

    /// Leaves the project: answers the frames still waiting "superseded", which
    /// would open its files again, then closes them. Their decoders are free for
    /// other uses, of which a phone has few. Does not wait for it: the frames
    /// asked from now on, for another project, are not concerned.
    pub fn leave_project(&self) {
        self.worker.leave_project();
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
    /// Counts the covers' turns.
    next_cover_turn: AtomicU64,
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
        Self::start_with_line(backend, proxies, None, ThumbnailLine::default())
    }

    /// Starts the thumbnail thread as [`Self::start`] does, which looks for each
    /// thumbnail in `overviews` first, and keeps the ones it makes there.
    ///
    /// # Errors
    ///
    /// When the system cannot start a thread.
    pub fn start_keeping_thumbnails(
        backend: Arc<dyn MediaBackend>,
        proxies: Arc<ReadyProxies>,
        overviews: Arc<OverviewCache>,
    ) -> std::io::Result<Self> {
        Self::start_with_line(backend, proxies, Some(overviews), ThumbnailLine::default())
    }

    /// Starts the thumbnail thread as [`Self::start_keeping_thumbnails`] does, with
    /// at most `longest_timeline_line` of the timeline's thumbnails waiting: one more
    /// takes the place of the first asked, answered [`ErrorCode::Superseded`]. A
    /// front end asks for it again if it is still in sight.
    ///
    /// # Errors
    ///
    /// When the system cannot start a thread.
    pub fn start_with_short_line(
        backend: Arc<dyn MediaBackend>,
        proxies: Arc<ReadyProxies>,
        overviews: Arc<OverviewCache>,
        longest_timeline_line: usize,
    ) -> std::io::Result<Self> {
        Self::start_with_line(
            backend,
            proxies,
            Some(overviews),
            ThumbnailLine::of_at_most(longest_timeline_line),
        )
    }

    fn start_with_line(
        backend: Arc<dyn MediaBackend>,
        proxies: Arc<ReadyProxies>,
        overviews: Option<Arc<OverviewCache>>,
        line: ThumbnailLine,
    ) -> std::io::Result<Self> {
        let worker = WorkerThread::start("kadr-thumbnails", move |jobs| {
            let mut thumbnail_maker = ThumbnailMaker::new();
            thumbnail_maker.use_proxies(proxies);
            if let Some(overviews) = overviews {
                thumbnail_maker.keep_thumbnails_in(overviews);
            }
            run_thumbnail_thread(backend.as_ref(), &mut thumbnail_maker, jobs, line);
        })?;
        Ok(Self {
            worker,
            next_cover_turn: AtomicU64::new(0),
        })
    }

    /// Closes every file the thumbnail thread holds open. Blocks for a moment:
    /// call it off the interface's thread.
    pub fn close_files(&self) {
        self.worker.close_files();
    }

    /// Leaves the project: drops its thumbnails still waiting
    /// ([`Self::forget_timeline_thumbnails`]), then closes every open file, those
    /// of covers too (they reopen). Does not wait for it: the thumbnails asked
    /// from now on, for another project, are not concerned.
    pub fn leave_project(&self) {
        self.worker.leave_project();
    }

    /// Drops the timeline's thumbnails still waiting, answered "superseded":
    /// the project is left, and another one's pictures are waited for. Covers
    /// stay in line: the home screen may be showing.
    pub fn forget_timeline_thumbnails(&self) {
        // A thread that stopped has nothing waiting.
        let _ = self.worker.jobs.send(WorkerRequest::ProjectLeft);
    }

    /// Asks for a thumbnail of the timeline; the answer arrives on the returned
    /// channel.
    pub fn request_thumbnail(
        &self,
        file_path: PathBuf,
        source_time: Timestamp,
        maximum_size: PictureSize,
    ) -> Receiver<PictureReply> {
        let (reply, answer) = mpsc::channel();
        self.tell_thumbnail(
            ThumbnailUse::Timeline,
            file_path,
            source_time,
            maximum_size,
            Box::new(move |picture| {
                // Nobody waits for it any more.
                let _ = reply.send(picture);
            }),
        );
        answer
    }

    /// The next cover's turn. Taken as soon as a cover is asked for: what it
    /// shows is read from its project first, which takes longer for some.
    pub fn take_cover_turn(&self) -> CoverTurn {
        CoverTurn(self.next_cover_turn.fetch_add(1, Ordering::Relaxed))
    }

    /// Asks for a thumbnail or a cover, as `shown_in` says, and has the answer
    /// told to `tell`.
    pub fn tell_thumbnail(
        &self,
        shown_in: ThumbnailUse,
        file_path: PathBuf,
        source_time: Timestamp,
        maximum_size: PictureSize,
        tell: TellPicture,
    ) {
        let job = ThumbnailJob {
            shown_in,
            file_path,
            source_time,
            maximum_size,
            asked_at: Instant::now(),
            tell,
        };
        if let Err(mpsc::SendError(WorkerRequest::Picture(job))) =
            self.worker.jobs.send(WorkerRequest::Picture(job))
        {
            (job.tell)(Err(worker_stopped("thumbnail")));
        }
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
            let request = wait_for_preview_request(jobs, &mut renderer, IDLE_FILES_STAY_OPEN_FOR);
            let Some(request) = request else {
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
        let result = rendered_for(&job, &mut renderer, backend)
            .map(|picture| encode_yuv_picture(&picture))
            .map_err(|error| CommandError::new(ErrorCode::PreviewFailed, error));
        let _ = job.reply.send(result);
    }
}

/// The frame `job` asks for: the exact one, but for a quick still frame.
fn rendered_for(
    job: &PreviewJob,
    renderer: &mut PreviewRenderer,
    backend: &dyn MediaBackend,
) -> Result<YuvPicture, PreviewError> {
    let (project, time, size) = (&job.project, job.timeline_time, job.maximum_size);
    match job.kind {
        PreviewFrameKind::Still | PreviewFrameKind::Playback => {
            renderer.render_frame(project, backend, time, size)
        }
        PreviewFrameKind::QuickStill => renderer.render_quick_frame(project, backend, time, size),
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
        WorkerRequest::ProjectLeft => supersede_waiting_frames(waiting_jobs),
        WorkerRequest::CloseFiles(answer) => {
            renderer.close_open_files();
            let _ = answer.send(());
        }
    }
}

/// The next request, waited for; `None` once none can come. When none comes for
/// `idle_files_stay_open_for`, the files kept open for the clips shown next are
/// closed: the project may have been closed, and the user wants to move or delete
/// its files.
fn wait_for_preview_request(
    jobs: &Receiver<WorkerRequest<PreviewJob>>,
    renderer: &mut PreviewRenderer,
    idle_files_stay_open_for: Duration,
) -> Option<WorkerRequest<PreviewJob>> {
    if renderer.has_idle_files() {
        match jobs.recv_timeout(idle_files_stay_open_for) {
            Ok(request) => return Some(request),
            Err(RecvTimeoutError::Timeout) => renderer.close_idle_files(),
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
    jobs.recv().ok()
}

/// Puts `job` at the end of the line; a still frame first answers every frame
/// waiting before it "superseded".
fn put_preview_job_in_line(job: PreviewJob, waiting_jobs: &mut VecDeque<PreviewJob>) {
    if job.kind != PreviewFrameKind::Playback {
        supersede_waiting_frames(waiting_jobs);
    }
    waiting_jobs.push_back(job);
}

fn supersede_waiting_frames(waiting_jobs: &mut VecDeque<PreviewJob>) {
    for older_job in waiting_jobs.drain(..) {
        let _ = older_job.reply.send(Err(CommandError::new(
            ErrorCode::Superseded,
            "a newer frame was asked for",
        )));
    }
}

fn answer_every_job_with_error(jobs: &Receiver<WorkerRequest<PreviewJob>>, details: &str) {
    while let Ok(request) = jobs.recv() {
        match request {
            WorkerRequest::Picture(job) => {
                let _ = job
                    .reply
                    .send(Err(CommandError::new(ErrorCode::PreviewFailed, details)));
            }
            WorkerRequest::ProjectLeft => {}
            WorkerRequest::CloseFiles(answer) => {
                let _ = answer.send(());
            }
        }
    }
}

/// The thumbnails of one file asked within this time of the last one are made
/// together, in the order of their times: long enough for a front end to ask for a
/// whole strip, too short for a timeline sliding fast to leave them behind.
const ASKED_TOGETHER_WITHIN: Duration = Duration::from_millis(100);

/// The thumbnails waiting for their turn (see [`ThumbnailUse`]).
#[derive(Default)]
struct ThumbnailLine {
    /// The timeline's, the last asked at the end.
    for_the_timeline: VecDeque<ThumbnailJob>,
    /// How many of the timeline's wait at most; `None`: as many as are asked.
    longest_for_the_timeline: Option<usize>,
    covers: BTreeMap<CoverTurn, ThumbnailJob>,
}

impl ThumbnailLine {
    /// An empty line, where at most `longest` of the timeline's thumbnails wait.
    fn of_at_most(longest: usize) -> Self {
        Self {
            longest_for_the_timeline: Some(longest),
            ..Self::default()
        }
    }

    fn add(&mut self, job: ThumbnailJob) {
        match job.shown_in {
            ThumbnailUse::Timeline => {
                self.for_the_timeline.push_back(job);
                let is_too_long = self
                    .longest_for_the_timeline
                    .is_some_and(|longest| self.for_the_timeline.len() > longest);
                if is_too_long && let Some(first_asked) = self.for_the_timeline.pop_front() {
                    first_asked.supersede("many thumbnails were asked for after it");
                }
            }
            ThumbnailUse::Cover(turn) => {
                self.covers.insert(turn, job);
            }
        }
    }

    fn is_empty(&self) -> bool {
        self.for_the_timeline.is_empty() && self.covers.is_empty()
    }

    /// Takes the next thumbnail to make out of the line.
    fn take_next(&mut self) -> Option<ThumbnailJob> {
        self.take_next_for_the_timeline()
            .or_else(|| self.covers.pop_first().map(|(_, job)| job))
    }

    /// Takes the last thumbnail asked for the timeline, or the one of the same file
    /// asked with it that comes first in the file.
    fn take_next_for_the_timeline(&mut self) -> Option<ThumbnailJob> {
        let last_asked = self.for_the_timeline.back()?;
        let is_asked_with_the_last = |job: &ThumbnailJob| {
            job.file_path == last_asked.file_path
                && last_asked.asked_at.saturating_duration_since(job.asked_at)
                    <= ASKED_TOGETHER_WITHIN
        };
        let (index, _) = self
            .for_the_timeline
            .iter()
            .enumerate()
            .filter(|(_, job)| is_asked_with_the_last(job))
            .min_by_key(|(_, job)| job.source_time)?;
        self.for_the_timeline.remove(index)
    }

    /// Answers the timeline's thumbnails "superseded".
    fn forget_the_timeline(&mut self) {
        for job in self.for_the_timeline.drain(..) {
            job.supersede("the project this thumbnail was for is left");
        }
    }
}

/// How long the thumbnail thread keeps its files open once it has nothing to do:
/// always on a computer, a moment on a phone, which has few video decoders for the
/// preview, the proxies and the other apps (decision record 0073).
const THUMBNAIL_FILES_STAY_OPEN_FOR: Option<Duration> = if cfg!(target_os = "android") {
    Some(Duration::from_secs(1))
} else {
    None
};

/// What the thumbnail thread does next.
enum ThumbnailWork {
    /// Makes a thumbnail.
    Make(ThumbnailJob),
    /// Closes every open file: nothing was asked for a while.
    Rest,
    /// Closes every open file, then answers.
    CloseFiles(Sender<()>),
}

/// The next thing to do on the thumbnail thread, waiting for one when there is
/// nothing: closing the files as soon as it is asked, otherwise the next
/// thumbnail of the line, or a rest after `longest_wait` without any. `None` once
/// nobody can ask any more. Each thumbnail asked for goes through
/// `answer_if_kept` before it joins the line, which gives back the ones it could
/// not answer.
fn next_thumbnail_work(
    jobs: &Receiver<WorkerRequest<ThumbnailJob>>,
    line: &mut ThumbnailLine,
    longest_wait: Option<Duration>,
    answer_if_kept: impl Fn(ThumbnailJob) -> Option<ThumbnailJob>,
) -> Option<ThumbnailWork> {
    loop {
        let request = if line.is_empty() {
            match longest_wait.map(|longest_wait| jobs.recv_timeout(longest_wait)) {
                None => jobs.recv().ok()?,
                Some(Ok(request)) => request,
                Some(Err(RecvTimeoutError::Timeout)) => return Some(ThumbnailWork::Rest),
                Some(Err(RecvTimeoutError::Disconnected)) => return None,
            }
        } else {
            match jobs.try_recv() {
                Ok(request) => request,
                Err(TryRecvError::Empty) => return line.take_next().map(ThumbnailWork::Make),
                // The owner is gone, and waits for this thread to end.
                Err(TryRecvError::Disconnected) => return None,
            }
        };
        match request {
            WorkerRequest::Picture(job) => {
                if let Some(job) = answer_if_kept(job) {
                    line.add(job);
                }
            }
            WorkerRequest::ProjectLeft => line.forget_the_timeline(),
            WorkerRequest::CloseFiles(answer) => return Some(ThumbnailWork::CloseFiles(answer)),
        }
    }
}

/// Answers `job` when its thumbnail is kept, on disk or in memory; gives it back
/// otherwise.
fn answer_from_cache(thumbnail_maker: &ThumbnailMaker, job: ThumbnailJob) -> Option<ThumbnailJob> {
    let kept = thumbnail_maker.kept_thumbnail(&job.file_path, job.source_time, job.maximum_size);
    let Some(thumbnail) = kept else {
        return Some(job);
    };
    let picture = encode_rgba_picture(thumbnail.width(), thumbnail.height(), thumbnail.as_raw());
    (job.tell)(Ok(picture));
    None
}

fn run_thumbnail_thread(
    backend: &dyn MediaBackend,
    thumbnail_maker: &mut ThumbnailMaker,
    jobs: &Receiver<WorkerRequest<ThumbnailJob>>,
    mut line: ThumbnailLine,
) {
    loop {
        let longest_wait =
            THUMBNAIL_FILES_STAY_OPEN_FOR.filter(|_| thumbnail_maker.has_open_files());
        let work = next_thumbnail_work(jobs, &mut line, longest_wait, |job| {
            answer_from_cache(thumbnail_maker, job)
        });
        let Some(work) = work else {
            return;
        };
        let job = match work {
            ThumbnailWork::Make(job) => job,
            ThumbnailWork::Rest => {
                thumbnail_maker.close_open_files();
                continue;
            }
            ThumbnailWork::CloseFiles(answer) => {
                thumbnail_maker.close_open_files();
                let _ = answer.send(());
                continue;
            }
        };
        // The same one may have been made while it waited.
        let Some(job) = answer_from_cache(thumbnail_maker, job) else {
            continue;
        };
        let result = thumbnail_maker
            .thumbnail_at(backend, &job.file_path, job.source_time, job.maximum_size)
            .map(|thumbnail| {
                encode_rgba_picture(thumbnail.width(), thumbnail.height(), thumbnail.as_raw())
            })
            .map_err(|error| {
                CommandError::new(ErrorCode::PreviewFailed, error).about_file(&job.file_path)
            });
        (job.tell)(result);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    use kadr_core::media_asset::MediaAssetDescription;
    use kadr_core::project::ProjectSettings;
    use kadr_media::{
        AudioBuffer, AudioSegmentRequest, ExportSink, ExportSinkSettings, MediaError, VideoFrame,
        VideoFrameSource, YuvColorSpace,
    };
    use rayon::iter::{IntoParallelIterator, ParallelIterator};

    use super::*;

    /// Far longer than any step of these tests takes.
    const TIMEOUT: Duration = Duration::from_secs(30);

    /// Videos of plain grey pictures, as bright as the first byte of their file when
    /// it is opened. The first picture read waits for the test.
    struct GreyVideos {
        reading: Arc<PictureReading>,
    }

    struct PictureReading {
        picture_count: AtomicUsize,
        first_started: Sender<()>,
        first_may_end: Mutex<Receiver<()>>,
    }

    /// The backend, what tells that its first picture is being read, and what ends it.
    fn grey_videos() -> (Arc<GreyVideos>, Receiver<()>, Sender<()>) {
        let (first_started, started) = mpsc::channel();
        let (end_first, first_may_end) = mpsc::channel();
        let reading = Arc::new(PictureReading {
            picture_count: AtomicUsize::new(0),
            first_started,
            first_may_end: Mutex::new(first_may_end),
        });
        (Arc::new(GreyVideos { reading }), started, end_first)
    }

    impl GreyVideos {
        fn pictures_read(&self) -> usize {
            self.reading.picture_count.load(Ordering::SeqCst)
        }
    }

    struct GreyVideo {
        brightness: u8,
        reading: Arc<PictureReading>,
    }

    impl VideoFrameSource for GreyVideo {
        fn frame_at(&mut self, _: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
            let reading = &self.reading;
            if reading.picture_count.fetch_add(1, Ordering::SeqCst) == 0 {
                reading.first_started.send(()).unwrap();
                let first_may_end = reading.first_may_end.lock().unwrap();
                first_may_end.recv_timeout(TIMEOUT).unwrap();
            }
            let picture = YuvPicture::from_planes(
                32,
                18,
                vec![self.brightness; 32 * 18],
                vec![128; 16 * 9],
                vec![128; 16 * 9],
                YuvColorSpace::BT709_LIMITED,
            );
            Ok(Arc::new(VideoFrame::Yuv420(picture.unwrap())))
        }
    }

    impl MediaBackend for GreyVideos {
        fn probe(&self, _: &Path) -> Result<MediaAssetDescription, MediaError> {
            unreachable!("a thumbnail needs no description")
        }

        fn open_video_source(
            &self,
            file_path: &Path,
        ) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            Ok(Box::new(GreyVideo {
                brightness: std::fs::read(file_path).unwrap()[0],
                reading: Arc::clone(&self.reading),
            }))
        }

        fn decode_audio_segment(&self, _: &AudioSegmentRequest) -> Result<AudioBuffer, MediaError> {
            unreachable!("pictures only")
        }

        fn create_export_sink(
            &self,
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            unreachable!("nothing is exported")
        }
    }

    /// A thumbnail thread keeping its pictures in `cache_folder`.
    fn worker_keeping_in(cache_folder: PathBuf, backend: Arc<GreyVideos>) -> ThumbnailWorker {
        let cache = OverviewCache::start(cache_folder, 10_000_000).unwrap();
        ThumbnailWorker::start_keeping_thumbnails(
            backend,
            Arc::new(ReadyProxies::new()),
            Arc::new(cache),
        )
        .unwrap()
    }

    #[test]
    fn a_strip_asked_again_and_again_while_it_waits_is_made_once() {
        const STRIP_LENGTH: usize = 20;
        let folder = tempfile::tempdir().unwrap();
        let video = folder.path().join("video.mp4");
        std::fs::write(&video, [60]).unwrap();
        // Then with a cache that cannot write anything: a file is where its folder
        // would be.
        for cache_folder in [folder.path().join("overviews"), video.clone()] {
            let (backend, started, end_first) = grey_videos();
            let worker = worker_keeping_in(cache_folder, Arc::clone(&backend));
            let ask_for_the_strip = || -> Vec<Receiver<PictureReply>> {
                (0..STRIP_LENGTH as u64)
                    .map(|second| {
                        worker.request_thumbnail(
                            video.clone(),
                            Timestamp::from_whole_seconds(second),
                            bounded_size(32, 18, LARGEST_THUMBNAIL_SIDE_IN_PIXELS),
                        )
                    })
                    .collect()
            };
            let mut answers = ask_for_the_strip();
            started.recv_timeout(TIMEOUT).unwrap();
            for _ in 0..3 {
                answers.extend(ask_for_the_strip());
            }
            end_first.send(()).unwrap();
            for answer in answers {
                assert!(answer.recv_timeout(TIMEOUT).unwrap().is_ok());
            }
            assert_eq!(backend.pictures_read(), STRIP_LENGTH);
        }
    }

    #[test]
    fn a_file_replaced_while_its_thumbnail_is_made_is_shown_as_it_is_now() {
        let folder = tempfile::tempdir().unwrap();
        let video = folder.path().join("video.mp4");
        std::fs::write(&video, [60]).unwrap();
        let (backend, started, end_first) = grey_videos();
        let worker = worker_keeping_in(folder.path().join("overviews"), Arc::clone(&backend));
        let ask = || {
            let size = bounded_size(32, 18, LARGEST_THUMBNAIL_SIDE_IN_PIXELS);
            worker.request_thumbnail(video.clone(), Timestamp::ZERO, size)
        };
        let first = ask();
        started.recv_timeout(TIMEOUT).unwrap();
        std::fs::write(&video, [200, 0]).unwrap();
        end_first.send(()).unwrap();
        let shown = first.recv_timeout(TIMEOUT).unwrap().unwrap();
        // After the width and the height, the first pixel's red.
        assert!(shown[8] > 180, "the old picture: {}", shown[8]);
        assert_eq!(backend.pictures_read(), 2);
        assert_eq!(ask().recv_timeout(TIMEOUT).unwrap().unwrap(), shown);
        assert_eq!(backend.pictures_read(), 2, "kept as the new version's");
    }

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
        let (next, next_answer) = preview_job(10, PreviewFrameKind::Playback);
        put_preview_job_in_line(next, &mut waiting_jobs);
        assert_eq!(frames_in_line(&waiting_jobs), [9, 10]);

        // So does a quick one.
        let (quick, _quick_answer) = preview_job(20, PreviewFrameKind::QuickStill);
        put_preview_job_in_line(quick, &mut waiting_jobs);
        assert_eq!(frames_in_line(&waiting_jobs), [20]);
        assert!(was_superseded(&still_answer) && was_superseded(&next_answer));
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

    /// A job for the picture at `second` of its file, asked now.
    fn thumbnail_job(
        shown_in: ThumbnailUse,
        second: u64,
    ) -> (ThumbnailJob, Receiver<PictureReply>) {
        thumbnail_job_asked_at(Instant::now(), shown_in, second)
    }

    fn thumbnail_job_asked_at(
        asked_at: Instant,
        shown_in: ThumbnailUse,
        second: u64,
    ) -> (ThumbnailJob, Receiver<PictureReply>) {
        let (reply, answer) = mpsc::channel();
        let job = ThumbnailJob {
            shown_in,
            file_path: PathBuf::from("a.mp4"),
            source_time: Timestamp::from_whole_seconds(second),
            maximum_size: bounded_size(64, 64, LARGEST_THUMBNAIL_SIDE_IN_PIXELS),
            asked_at,
            tell: Box::new(move |picture| {
                let _ = reply.send(picture);
            }),
        };
        (job, answer)
    }

    /// The second of its file the next thumbnail made shows, or `None` when
    /// the thread has something else to do.
    fn second_made_next(
        jobs: &Receiver<WorkerRequest<ThumbnailJob>>,
        line: &mut ThumbnailLine,
    ) -> Option<u64> {
        match next_thumbnail_work(jobs, line, None, Some) {
            Some(ThumbnailWork::Make(job)) => {
                Some(job.source_time.ticks() / Timestamp::from_whole_seconds(1).ticks())
            }
            _ => None,
        }
    }

    #[test]
    fn the_timeline_s_thumbnail_asked_last_is_made_first_and_closing_files_does_not_wait() {
        let (sender, jobs) = mpsc::channel();
        let mut line = ThumbnailLine::default();
        let start = Instant::now();
        // One second between two asks.
        let ask = |second| {
            let asked_at = start + Duration::from_secs(second);
            let (job, _) = thumbnail_job_asked_at(asked_at, ThumbnailUse::Timeline, second);
            sender.send(WorkerRequest::Picture(job)).unwrap();
        };
        for second in [1, 2, 3] {
            ask(second);
        }
        assert_eq!(second_made_next(&jobs, &mut line), Some(3));
        ask(4);
        sender
            .send(WorkerRequest::CloseFiles(mpsc::channel().0))
            .unwrap();
        assert!(matches!(
            next_thumbnail_work(&jobs, &mut line, None, Some),
            Some(ThumbnailWork::CloseFiles(_))
        ));
        for expected in [4, 2, 1] {
            assert_eq!(second_made_next(&jobs, &mut line), Some(expected));
        }
        drop(sender);
        assert!(next_thumbnail_work(&jobs, &mut line, None, Some).is_none());
    }

    #[test]
    fn the_thumbnails_of_a_file_asked_together_are_made_in_the_order_of_their_times() {
        let mut line = ThumbnailLine::default();
        let start = Instant::now();
        let mut ask = |file: &str, second, milliseconds| {
            let asked_at = start + Duration::from_millis(milliseconds);
            let (mut job, _) = thumbnail_job_asked_at(asked_at, ThumbnailUse::Timeline, second);
            job.file_path = PathBuf::from(file);
            line.add(job);
        };
        // A strip scrolled past, then two clips coming into sight together, their
        // thumbnails asked in any order.
        for (second, milliseconds) in [(1, 0), (2, 1)] {
            ask("a.mp4", second, milliseconds);
        }
        for (file, second) in [
            ("b.mp4", 21),
            ("a.mp4", 12),
            ("a.mp4", 10),
            ("b.mp4", 20),
            ("a.mp4", 13),
            ("a.mp4", 11),
        ] {
            ask(file, second, 500);
        }
        let mut made = Vec::new();
        while let Some(job) = line.take_next() {
            let second = job.source_time.ticks() / Timestamp::from_whole_seconds(1).ticks();
            made.push((job.file_path.to_string_lossy().into_owned(), second));
        }
        let of = |file: &str, seconds: &[u64]| -> Vec<(String, u64)> {
            seconds
                .iter()
                .map(|second| (file.to_string(), *second))
                .collect()
        };
        let expected = [
            of("a.mp4", &[10, 11, 12, 13]),
            of("b.mp4", &[20, 21]),
            of("a.mp4", &[1, 2]),
        ];
        assert_eq!(made, expected.concat());
    }

    #[test]
    fn a_thumbnail_kept_on_disk_does_not_wait_behind_the_ones_to_make() {
        let (sender, jobs) = mpsc::channel();
        let mut line = ThumbnailLine::default();
        for second in [1, 2, 3] {
            let (job, _) = thumbnail_job(ThumbnailUse::Timeline, second);
            sender.send(WorkerRequest::Picture(job)).unwrap();
        }
        let kept = Timestamp::from_whole_seconds(3);
        let answered = std::cell::Cell::new(0);
        let work = next_thumbnail_work(&jobs, &mut line, None, |job| {
            if job.source_time == kept {
                answered.set(answered.get() + 1);
                return None;
            }
            Some(job)
        });
        assert!(matches!(work, Some(ThumbnailWork::Make(_))));
        assert_eq!(answered.get(), 1, "answered before the first one is made");
        assert_eq!(second_made_next(&jobs, &mut line), Some(2));
        assert!(line.is_empty());
    }

    #[test]
    fn the_thumbnail_thread_rests_once_nothing_is_asked_for_a_while() {
        let (sender, jobs) = mpsc::channel();
        let mut line = ThumbnailLine::default();
        let moment = Some(Duration::from_millis(1));
        assert!(matches!(
            next_thumbnail_work(&jobs, &mut line, moment, Some),
            Some(ThumbnailWork::Rest)
        ));
        let (job, _) = thumbnail_job(ThumbnailUse::Timeline, 7);
        sender.send(WorkerRequest::Picture(job)).unwrap();
        assert!(matches!(
            next_thumbnail_work(&jobs, &mut line, moment, Some),
            Some(ThumbnailWork::Make(_))
        ));
        drop(sender);
        assert!(next_thumbnail_work(&jobs, &mut line, moment, Some).is_none());
    }

    #[test]
    fn covers_are_made_in_the_order_asked_once_no_timeline_thumbnail_waits() {
        let (sender, jobs) = mpsc::channel();
        let mut line = ThumbnailLine::default();
        let ask = |shown_in, second| {
            let (job, _) = thumbnail_job(shown_in, second);
            sender.send(WorkerRequest::Picture(job)).unwrap();
        };
        // The covers' projects were read in another order than asked: the
        // second one's took longer.
        for turn in [1, 3, 4, 2] {
            ask(ThumbnailUse::Cover(CoverTurn(turn)), turn);
        }
        assert_eq!(second_made_next(&jobs, &mut line), Some(1));
        ask(ThumbnailUse::Timeline, 10);
        ask(ThumbnailUse::Timeline, 11);
        for expected in [10, 11, 2, 3, 4] {
            assert_eq!(second_made_next(&jobs, &mut line), Some(expected));
        }
    }

    #[test]
    fn a_project_left_has_its_thumbnails_answered_at_once_and_not_made() {
        let (sender, jobs) = mpsc::channel();
        let mut line = ThumbnailLine::default();
        let ask = |shown_in, second| {
            let (job, answer) = thumbnail_job(shown_in, second);
            sender.send(WorkerRequest::Picture(job)).unwrap();
            answer
        };
        let left = [1, 2, 3].map(|second| ask(ThumbnailUse::Timeline, second));
        let cover = ask(ThumbnailUse::Cover(CoverTurn(0)), 20);
        sender.send(WorkerRequest::ProjectLeft).unwrap();
        let next_project_s = ask(ThumbnailUse::Timeline, 4);

        assert_eq!(second_made_next(&jobs, &mut line), Some(4));
        assert!(left.iter().all(was_superseded));
        assert_eq!(second_made_next(&jobs, &mut line), Some(20));
        // Their pictures were made, not superseded: nothing was answered here.
        assert!(!was_superseded(&next_project_s) && !was_superseded(&cover));
    }

    #[test]
    fn a_short_line_gives_up_the_timeline_s_first_asked_and_never_a_cover() {
        let mut line = ThumbnailLine::of_at_most(2);
        let mut ask = |shown_in, second| {
            let (job, answer) = thumbnail_job(shown_in, second);
            line.add(job);
            answer
        };
        let covers = [0, 1, 2].map(|turn| ask(ThumbnailUse::Cover(CoverTurn(turn)), turn));
        let tiles = [10, 11, 12, 13].map(|second| ask(ThumbnailUse::Timeline, second));
        assert_eq!(
            tiles.each_ref().map(was_superseded),
            [true, true, false, false]
        );
        assert!(!covers.iter().any(was_superseded));
        assert_eq!(line.covers.len(), 3);
        assert_eq!(
            line.take_next().map(|job| job.source_time),
            Some(Timestamp::from_whole_seconds(12))
        );
        assert_eq!(line.for_the_timeline.len(), 1);
    }

    #[test]
    fn leaving_a_project_does_not_wait_and_closes_its_files_before_the_next_one_s() {
        let (may_go_on, waits) = mpsc::channel::<()>();
        let (seen, requests) = mpsc::channel();
        let worker = WorkerThread::<ThumbnailJob>::start("kadr-test-worker", move |jobs| {
            // Busy with a picture of the project left.
            let _ = waits.recv();
            while let Ok(request) = jobs.recv() {
                let _ = seen.send(match request {
                    WorkerRequest::Picture(_) => "picture",
                    WorkerRequest::ProjectLeft => "left",
                    WorkerRequest::CloseFiles(_) => "close",
                });
            }
        })
        .unwrap();
        worker.leave_project();
        let (next_project_s, _answer) = thumbnail_job(ThumbnailUse::Timeline, 1);
        worker
            .jobs
            .send(WorkerRequest::Picture(next_project_s))
            .unwrap();
        may_go_on.send(()).unwrap();
        drop(worker);
        assert_eq!(
            requests.iter().collect::<Vec<_>>(),
            ["left", "close", "picture"]
        );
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

/// What the preview does with the files of clips it does not show.
#[cfg(test)]
mod idle_files_tests {
    use std::path::Path;

    use kadr_core::commands::{AddClip, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition};
    use kadr_core::history::EditSession;
    use kadr_core::media_asset::{MediaAssetDescription, MediaKind};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{FrameRate, TimeSpan};
    use kadr_core::timeline::TrackKind;
    use kadr_media::{
        AudioBuffer, AudioSegmentRequest, ExportSink, ExportSinkSettings, MediaError, VideoFrame,
        VideoFrameSource, YuvColorSpace, YuvPicture,
    };

    use super::*;

    /// Videos of black pictures.
    struct BlackVideos;

    struct BlackVideo;

    impl VideoFrameSource for BlackVideo {
        fn frame_at(&mut self, _: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
            let black = YuvPicture::from_planes(
                16,
                8,
                vec![16; 16 * 8],
                vec![128; 8 * 4],
                vec![128; 8 * 4],
                YuvColorSpace::BT709_LIMITED,
            );
            Ok(Arc::new(VideoFrame::Yuv420(black.unwrap())))
        }
    }

    impl MediaBackend for BlackVideos {
        fn probe(&self, file_path: &Path) -> Result<MediaAssetDescription, MediaError> {
            Ok(MediaAssetDescription {
                file_path: file_path.to_path_buf(),
                display_name: "a video".to_string(),
                kind: MediaKind::Video,
                duration: Some(TimeSpan::from_whole_seconds(60)),
                picture_size: Some(PictureSize {
                    width_in_pixels: 16,
                    height_in_pixels: 8,
                }),
                frame_rate: Some(FrameRate::FPS_30),
                audio_format: None,
            })
        }

        fn open_video_source(&self, _: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            Ok(Box::new(BlackVideo))
        }

        fn decode_audio_segment(&self, _: &AudioSegmentRequest) -> Result<AudioBuffer, MediaError> {
            unreachable!("pictures only")
        }

        fn create_export_sink(
            &self,
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            unreachable!("nothing is exported")
        }
    }

    /// `files` played end to end, a second each.
    fn project_playing(files: &[&str]) -> Project {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        for (second, file) in (0..).zip(files) {
            let media_id = session
                .execute(ImportMedia::new(
                    BlackVideos.probe(Path::new(file)).unwrap(),
                ))
                .unwrap()
                .first_media_asset_id()
                .unwrap();
            session
                .execute(AddClip::media(
                    track_id,
                    media_id,
                    Timestamp::ZERO,
                    Timestamp::from_whole_seconds(1),
                    Timestamp::from_whole_seconds(second),
                ))
                .unwrap();
        }
        session.into_project()
    }

    #[test]
    fn files_waiting_for_a_later_clip_are_closed_once_no_frame_is_asked_for_a_while() {
        let project = Arc::new(project_playing(&["a.mp4", "b.mp4", "a.mp4"]));
        let mut renderer = PreviewRenderer::new(RendererPreference::CpuOnly).unwrap();
        let small = bounded_size(64, 36, 64);
        for second in [0, 1] {
            let time = Timestamp::from_whole_seconds(second);
            renderer
                .render_frame(&project, &BlackVideos, time, small)
                .unwrap();
        }
        assert!(renderer.has_idle_files(), "a.mp4 is shown again later");

        // Asked in time, a frame finds them open.
        let (sender, jobs) = mpsc::channel();
        let ask = |sender: &Sender<_>| {
            sender
                .send(WorkerRequest::Picture(PreviewJob {
                    project: Arc::clone(&project),
                    timeline_time: Timestamp::ZERO,
                    maximum_size: small,
                    kind: PreviewFrameKind::Playback,
                    reply: mpsc::channel().0,
                }))
                .unwrap();
        };
        ask(&sender);
        let long = Duration::from_secs(60);
        assert!(wait_for_preview_request(&jobs, &mut renderer, long).is_some());
        assert!(renderer.has_idle_files());

        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(200));
                ask(&sender);
            });
            let moment = Duration::from_millis(10);
            assert!(wait_for_preview_request(&jobs, &mut renderer, moment).is_some());
        });
        assert!(!renderer.has_idle_files());

        drop(sender);
        assert!(wait_for_preview_request(&jobs, &mut renderer, long).is_none());
    }
}
