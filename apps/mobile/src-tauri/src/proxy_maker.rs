//! The thread that makes the open project's proxies (decisions 0055, 0046 and
//! 0146).
//!
//! On a phone, every opaque video gets a small proxy with a keyframe every few
//! frames, so a jump decodes those instead of up to a second of the original
//! (decision 0074). The preview reads it through the shared
//! [`ReadyProxies`]; a measurement can turn proxies off to compare.
//!
//! The thread has a media backend of its own: making a proxy decodes the whole
//! video, and the preview thread must go on answering meanwhile. It makes one
//! proxy after the other ([`ProxyQueue`]), the video under the playhead first,
//! and slows down while the preview is asked for frames ([`PreviewUse`]):
//! both decode with the phone's one video chip. Its loops over a picture
//! (shrinking it, turning HDR into SDR) run on a few threads of its own, so a
//! preview frame never waits behind them, and it stops for an export
//! ([`ProxyMaker::pause`]). Proxies stay in the app's
//! `Proxies` folder, so a video's proxy is made once and found again when the
//! app starts next. The folder is trimmed to a size, but never of a proxy the
//! open project uses. None is made that would fill the phone's storage: when it
//! is nearly full, the other projects' proxies make room first, the least
//! recently used going first.
//!
//! The preview reads the open project's proxies only: another project's are found
//! again in the folder when it is opened.

use std::collections::{HashMap, HashSet};
use std::io;
use std::num::NonZeroUsize;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use kadr_core::media_asset::{MediaAssetDescription, PictureSize};
use kadr_engine::proxies::{ProxyCache, ProxyMakingOutcome, ReadyProxies, ReadyProxy};
use kadr_engine::{MediaBackend, create_platform_media_backend};
use kadr_media::VideoStreamDetails;
use serde::Serialize;

use crate::proxy_queue::ProxyQueue;
use crate::report_log::log_text;

/// How long after a frame was asked the preview still counts as in use: longer
/// than the time between two frames of a finger sliding the timeline.
const PREVIEW_IN_USE_FOR: Duration = Duration::from_millis(400);
/// How long the proxy being made waits after each of its frames while the
/// preview is in use: a third of a second for each second of a 30 fps video. The
/// proxies are what makes the preview quick, so it must not be long: with 60 ms, a
/// project of 15 000 frames waited fifteen minutes for its own (decision record
/// 0073).
const WAIT_PER_FRAME_WHILE_PREVIEW_IN_USE: Duration = Duration::from_millis(10);

/// The waits before a proxy that could not be made is tried again: the phone may
/// have had too many videos open, or have taken a decoder back for another app.
const WAITS_BEFORE_ANOTHER_TRY: [Duration; 2] =
    [Duration::from_millis(500), Duration::from_secs(3)];
/// How often a wait looks whether the proxy is still wanted.
const LONGEST_WAIT_BETWEEN_LOOKS: Duration = Duration::from_millis(100);

/// The threads that work on the pictures of the proxy being made, the proxy
/// thread included: more where the processor has many cores.
const FEWEST_PROXY_THREADS: usize = 2;
const MOST_PROXY_THREADS: usize = 3;
/// From this many cores on, a proxy takes [`MOST_PROXY_THREADS`] of them.
const CORES_FOR_MOST_PROXY_THREADS: usize = 8;

/// How long [`ProxyMaker::pause`] waits for the proxy being made to stop: it
/// does between two frames.
const LONGEST_WAIT_FOR_A_STOP: Duration = Duration::from_secs(2);

/// The most the proxies folder keeps, the open project's proxies aside; the
/// least recently used go first.
const PROXY_FOLDER_LIMIT_IN_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// The storage a proxy always leaves free: the app still has projects to save
/// and videos to export, and the phone slows down and warns below it.
const FREE_SPACE_LEFT_IN_BYTES: u64 = 1024 * 1024 * 1024;
/// About what the phone's encoder writes for a proxy (`BITS_PER_PIXEL` in kadr-media).
const PROXY_BITS_PER_PIXEL: f64 = 0.3;
/// Frame rate assumed when a file gives none.
const ASSUMED_FRAMES_PER_SECOND: f64 = 30.0;

/// Reads the free space, in bytes, of the storage a folder is on; `None` when
/// it cannot be known (the computer), and then proxies are made.
type FreeSpaceReader = Box<dyn Fn(&Path) -> Option<u64> + Send>;

/// Where a video's proxy stands, as the front end sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ProxyStatus {
    /// Being made: `fraction` of the video is done (0 to 1).
    Making {
        /// How much of the video is done.
        fraction: f64,
    },
    /// Ready, and read instead of the video while proxies are on.
    Ready {
        /// Width of the proxy's pictures.
        width_in_pixels: u32,
        /// Height of the proxy's pictures.
        height_in_pixels: u32,
    },
    /// The video gets none: on a phone, one that may be transparent (a proxy
    /// would lose it); on a computer, one quick enough to jump in.
    NotNeeded,
    /// It could not be made; the preview reads the video itself.
    Failed {
        /// Why.
        message: String,
    },
}

/// How far the proxies of the open project are.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoPreparation {
    /// How many videos the project uses.
    pub video_count: usize,
    /// How many of them need nothing more.
    pub prepared_count: usize,
    /// How much of all of them is done (0 to 1).
    pub fraction: f64,
    /// Whether the preview is slower until they are all made, which the editor then
    /// says: not on a phone whose GPU reads the videos (decision record 0074).
    pub is_preview_slower: bool,
}

/// When the preview was last asked for a frame: the proxies give way to it.
#[derive(Debug)]
struct PreviewActivity {
    started: Instant,
    /// Milliseconds after `started`, plus one; 0 when never asked.
    last_asked: AtomicU64,
}

impl Default for PreviewActivity {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            last_asked: AtomicU64::new(0),
        }
    }
}

impl PreviewActivity {
    /// The preview is asked for a frame, or has just made one.
    fn note(&self) {
        let milliseconds = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.last_asked
            .store(milliseconds.saturating_add(1), Ordering::Relaxed);
    }

    /// Whether the preview was asked for a frame a moment ago.
    fn is_in_use(&self) -> bool {
        let last_asked = self.last_asked.load(Ordering::Relaxed);
        last_asked > 0
            && self
                .started
                .elapsed()
                .saturating_sub(Duration::from_millis(last_asked - 1))
                < PREVIEW_IN_USE_FOR
    }
}

/// What the proxy thread and the commands share.
struct SharedProxies {
    /// The proxies the preview may read.
    ready: Arc<ReadyProxies>,
    /// Where each video's proxy stands, by the video's path.
    statuses: Mutex<HashMap<PathBuf, ProxyStatus>>,
    /// The videos whose proxies are wanted.
    queue: Mutex<ProxyQueue>,
    /// Wakes the thread when a video is wanted, or when the app closes.
    has_changed: Condvar,
    /// Whether the app is closing: the thread ends.
    is_closing: AtomicBool,
    preview_activity: PreviewActivity,
}

impl SharedProxies {
    fn new() -> Self {
        Self {
            ready: Arc::new(ReadyProxies::new()),
            statuses: Mutex::new(HashMap::new()),
            queue: Mutex::new(ProxyQueue::default()),
            has_changed: Condvar::new(),
            is_closing: AtomicBool::new(false),
            preview_activity: PreviewActivity::default(),
        }
    }

    fn statuses(&self) -> MutexGuard<'_, HashMap<PathBuf, ProxyStatus>> {
        self.statuses.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn queue(&self) -> MutexGuard<'_, ProxyQueue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_status(&self, file_path: &Path, status: ProxyStatus) {
        self.statuses().insert(file_path.to_path_buf(), status);
    }

    /// Says where a video's proxy ended up, unless the open project does not use
    /// that video: it was left meanwhile.
    fn settle(&self, file_path: &Path, status: ProxyStatus) {
        let queue = self.queue();
        if queue.is_of_the_project(file_path) {
            self.set_status(file_path, status);
        }
    }

    /// Keeps the videos `file_paths` only, those of the project just opened: the
    /// proxies of the last one are neither wanted, read, nor kept from the
    /// folder's trimming any more.
    fn open_project_of(&self, file_paths: &[PathBuf]) {
        // Under the queue's lock: a proxy finished meanwhile is listed before it,
        // or not at all ([`Self::use_proxy`]).
        let mut queue = self.queue();
        queue.replace(file_paths);
        self.ready.keep_only(file_paths);
        self.statuses()
            .retain(|file_path, _| file_paths.contains(file_path));
        self.announce(file_paths);
    }

    /// Says that the proxies of `file_paths` are coming, except those already
    /// ready or not needed.
    fn announce(&self, file_paths: &[PathBuf]) {
        let mut statuses = self.statuses();
        for file_path in file_paths {
            let is_settled = matches!(
                statuses.get(file_path),
                Some(ProxyStatus::Ready { .. } | ProxyStatus::NotNeeded)
            );
            if !is_settled {
                statuses.insert(file_path.clone(), ProxyStatus::Making { fraction: 0.0 });
            }
        }
    }

    /// Forgets the status of a video whose proxy will not be made.
    fn forget_unfinished(&self, file_path: &Path) {
        let mut statuses = self.statuses();
        if matches!(statuses.get(file_path), Some(ProxyStatus::Making { .. })) {
            statuses.remove(file_path);
        }
    }

    /// Whether the proxy being made should stop.
    fn should_stop_making(&self) -> bool {
        self.is_closing.load(Ordering::Relaxed) || self.queue().should_stop_making()
    }

    /// Waits for `duration`, unless the proxy being made should stop: returns
    /// whether it is still wanted.
    fn is_still_wanted_after(&self, duration: Duration) -> bool {
        let started = Instant::now();
        loop {
            if self.should_stop_making() {
                return false;
            }
            let left = duration.saturating_sub(started.elapsed());
            if left.is_zero() {
                return true;
            }
            thread::sleep(left.min(LONGEST_WAIT_BETWEEN_LOOKS));
        }
    }

    /// How far the proxies of the open project's videos are.
    fn preparation(&self) -> VideoPreparation {
        let statuses = self.statuses();
        let done = |status: &ProxyStatus| match status {
            ProxyStatus::Making { fraction } => *fraction,
            // One that cannot be made is not waited for.
            ProxyStatus::Ready { .. } | ProxyStatus::NotNeeded | ProxyStatus::Failed { .. } => 1.0,
        };
        let is_done = |status: &&ProxyStatus| !matches!(status, ProxyStatus::Making { .. });
        VideoPreparation {
            video_count: statuses.len(),
            prepared_count: statuses.values().filter(is_done).count(),
            fraction: if statuses.is_empty() {
                1.0
            } else {
                statuses.values().map(done).sum::<f64>() / statuses.len() as f64
            },
            is_preview_slower: create_platform_media_backend()
                .map_or(true, |backend| backend.preview_waits_for_proxies()),
        }
    }

    /// Waits for the next video whose proxy is wanted; `None` when the app closes.
    fn wait_for_next(&self) -> Option<PathBuf> {
        let mut queue = self.queue();
        loop {
            if self.is_closing.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(file_path) = queue.start_next() {
                return Some(file_path);
            }
            queue = self
                .has_changed
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// The proxy being made is finished, or stopped: whoever waits for its
    /// codecs goes on.
    fn finish_making(&self) {
        self.queue().finish();
        self.has_changed.notify_all();
    }

    /// Lists `proxy` for the preview and says it is ready; `None` when the
    /// project that uses its video was left meanwhile.
    fn use_proxy(&self, proxy: ReadyProxy) -> Option<ProxyStatus> {
        let queue = self.queue();
        if !queue.is_of_the_project(&proxy.source_path) {
            return None;
        }
        let status = ProxyStatus::Ready {
            width_in_pixels: proxy.picture_size.width_in_pixels,
            height_in_pixels: proxy.picture_size.height_in_pixels,
        };
        self.ready.add(proxy);
        Some(status)
    }
}

/// Tells the proxy thread what the preview does, from the preview's threads.
#[derive(Clone)]
pub struct PreviewUse {
    shared: Arc<SharedProxies>,
}

impl PreviewUse {
    /// The preview is asked for a frame, or has just made one: the proxy being
    /// made slows down for a moment.
    pub fn note_frame(&self) {
        self.shared.preview_activity.note();
    }

    /// The preview shows the video `file_path`: its proxy is the next one made,
    /// if it is still waiting.
    pub fn note_video_shown(&self, file_path: &Path) {
        self.shared.queue().put_first(file_path);
    }
}

/// Holds the proxies back until it is dropped ([`ProxyMaker::pause`]).
pub struct ProxyPause {
    shared: Arc<SharedProxies>,
}

impl Drop for ProxyPause {
    fn drop(&mut self) {
        self.shared.queue().resume();
        self.shared.has_changed.notify_all();
    }
}

/// Makes proxies on a thread of its own and keeps the list the preview reads.
pub struct ProxyMaker {
    shared: Arc<SharedProxies>,
    /// `None` once joined.
    thread: Option<JoinHandle<()>>,
}

impl ProxyMaker {
    /// Starts the proxy thread, with its proxies in `folder` (created when the
    /// first one is made). `free_space_in` reads the free space, in bytes, of
    /// the storage a folder is on, on the proxy thread; `None` when it cannot
    /// be known.
    ///
    /// # Errors
    ///
    /// When the system cannot start a thread.
    pub fn start(
        folder: PathBuf,
        free_space_in: impl Fn(&Path) -> Option<u64> + Send + 'static,
    ) -> io::Result<Self> {
        let shared = Arc::new(SharedProxies::new());
        let thread_shared = Arc::clone(&shared);
        let store = ProxyStore {
            cache: ProxyCache::new(folder),
            free_space_in: Box::new(free_space_in),
        };
        let thread = thread::Builder::new()
            .name("kadr-proxies".to_string())
            .spawn(move || run_proxy_thread(&thread_shared, &store))?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// The proxies the preview reads (see [`ReadyProxies`]).
    pub fn ready_proxies(&self) -> Arc<ReadyProxies> {
        Arc::clone(&self.shared.ready)
    }

    /// What the preview tells the proxies: when it is in use, and which videos
    /// it shows.
    pub fn preview_use(&self) -> PreviewUse {
        PreviewUse {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Finds or makes the proxies of the videos `file_paths`, in that order, and
    /// of no other: another project is open, and what only the last one needed
    /// stops. Their statuses are said at once, so the front end never sees a video
    /// it opened without one.
    pub fn make_only_proxies_of(&self, file_paths: &[PathBuf]) {
        self.shared.open_project_of(file_paths);
        self.shared.has_changed.notify_all();
    }

    /// Finds or makes the proxies of videos added to the open project, after
    /// the ones it waits for.
    pub fn make_proxies_of_too(&self, file_paths: &[PathBuf]) {
        self.shared.announce(file_paths);
        self.shared.queue().add(file_paths);
        self.shared.has_changed.notify_all();
    }

    /// Makes no proxy while the answer is kept: an export needs the phone's
    /// codecs. The proxy being made stops, and starts again afterwards; waits a
    /// moment for its decoder and encoder to close. Call it off the interface's
    /// thread.
    pub fn pause(&self) -> ProxyPause {
        let mut queue = self.shared.queue();
        queue.pause();
        let pause = ProxyPause {
            shared: Arc::clone(&self.shared),
        };
        drop(
            self.shared
                .has_changed
                .wait_timeout_while(queue, LONGEST_WAIT_FOR_A_STOP, |queue| queue.is_making()),
        );
        pause
    }

    /// Where the proxy of `file_path` stands (`None`: not a video of the project
    /// opened last).
    pub fn status_of(&self, file_path: &Path) -> Option<ProxyStatus> {
        self.shared.statuses().get(file_path).cloned()
    }

    /// How far the proxies of the open project's videos are.
    pub fn preparation(&self) -> VideoPreparation {
        self.shared.preparation()
    }

    /// Turns the preview's use of proxies on or off; they stay listed.
    pub fn set_enabled(&self, are_enabled: bool) {
        self.shared.ready.set_enabled(are_enabled);
    }
}

impl Drop for ProxyMaker {
    /// Ends the thread and waits for it: it holds decoders, and must not
    /// outlive its owner (CLAUDE.md, "Pitfalls").
    fn drop(&mut self) {
        {
            // Set under the queue's lock, or the thread could miss it between
            // its check and its wait.
            let _queue = self.shared.queue();
            self.shared.is_closing.store(true, Ordering::Relaxed);
        }
        self.shared.has_changed.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Where the proxies are kept, and the room there is for more.
struct ProxyStore {
    cache: ProxyCache,
    free_space_in: FreeSpaceReader,
}

impl ProxyStore {
    /// Whether the proxy of the video `description` describes leaves the phone
    /// enough room, once other projects' proxies are deleted if that is what it
    /// takes. True when the free space is not known.
    fn makes_room_for(
        &self,
        shared: &SharedProxies,
        description: &MediaAssetDescription,
        details: &VideoStreamDetails,
    ) -> bool {
        let needed = FREE_SPACE_LEFT_IN_BYTES.saturating_add(expected_proxy_size_in_bytes(
            self.cache.format().picture_size_for(details.picture_size),
            details,
            description,
        ));
        let free_space = || (self.free_space_in)(self.cache.folder());
        let missing = free_space().map_or(0, |free| needed.saturating_sub(free));
        if missing == 0 {
            return true;
        }
        let freed = self
            .cache
            .free_space(missing, &self.proxies_of_the_project(shared));
        if freed == 0 {
            return false;
        }
        log_text(&format!(
            "deleted {freed} bytes of other projects' proxies: the storage is nearly full"
        ));
        // Read again: a file still open somewhere gives its room back later.
        free_space().is_none_or(|free| free >= needed)
    }

    /// Deletes the least recently used proxies until the folder takes at most
    /// `largest_size_in_bytes`, but none of the open project's.
    fn trim(&self, shared: &SharedProxies, largest_size_in_bytes: u64) {
        self.cache
            .trim_to_size(largest_size_in_bytes, &self.proxies_of_the_project(shared));
    }

    /// The proxies made of the open project's videos, those still waiting for
    /// their turn included: the preview does not read these yet.
    fn proxies_of_the_project(&self, shared: &SharedProxies) -> HashSet<PathBuf> {
        let project_videos = shared.queue().project_videos().to_vec();
        project_videos
            .iter()
            .filter_map(|video| self.cache.ready_proxy_of(video))
            .map(|proxy| proxy.proxy_path)
            .collect()
    }
}

/// About how large the proxy of a video will be, its pictures `proxy_size`.
fn expected_proxy_size_in_bytes(
    proxy_size: PictureSize,
    details: &VideoStreamDetails,
    description: &MediaAssetDescription,
) -> u64 {
    let frames_per_second = details
        .frame_rate
        .map_or(ASSUMED_FRAMES_PER_SECOND, |rate| {
            rate.as_frames_per_second()
        });
    let pixels = f64::from(proxy_size.width_in_pixels) * f64::from(proxy_size.height_in_pixels);
    let seconds = description
        .duration
        .map_or(0.0, |duration| duration.as_seconds());
    (pixels * frames_per_second * seconds * PROXY_BITS_PER_PIXEL / 8.0) as u64
}

/// How many threads a proxy's pictures are worked on by, of `core_count`.
fn proxy_thread_count(core_count: usize) -> usize {
    if core_count >= CORES_FOR_MOST_PROXY_THREADS {
        MOST_PROXY_THREADS
    } else {
        FEWEST_PROXY_THREADS
    }
}

/// Makes the parallel loops this thread starts run on a few threads of its own,
/// which end with the answer: the preview's run on rayon's shared threads, and
/// would wait behind them (decision record 0131 measured such waits on the
/// computer). `None` (never seen) leaves them on the shared threads.
fn run_parallel_loops_on_few_threads() -> Option<rayon::ThreadPool> {
    let core_count = thread::available_parallelism().map_or(1, NonZeroUsize::get);
    rayon::ThreadPoolBuilder::new()
        .num_threads(proxy_thread_count(core_count))
        .thread_name(|index| format!("kadr-proxies-{index}"))
        .use_current_thread()
        .build()
        .ok()
}

fn run_proxy_thread(shared: &SharedProxies, store: &ProxyStore) {
    // Kept until the thread ends: dropping it ends the pool.
    let _few_threads = run_parallel_loops_on_few_threads();
    let backend = match create_platform_media_backend() {
        Ok(backend) => backend,
        Err(error) => {
            let message = format!("no media backend to make proxies with: {error}");
            log_text(&message);
            while let Some(file_path) = shared.wait_for_next() {
                shared.settle(
                    &file_path,
                    ProxyStatus::Failed {
                        message: message.clone(),
                    },
                );
                shared.finish_making();
            }
            return;
        }
    };
    while let Some(file_path) = shared.wait_for_next() {
        match proxy_status_after_making(backend.as_ref(), store, shared, &file_path) {
            Some(status) => shared.settle(&file_path, status),
            // Stopped: the project that needed it was left, or an export runs.
            None => {
                if !shared.queue().is_waiting(&file_path) {
                    shared.forget_unfinished(&file_path);
                }
            }
        }
        shared.finish_making();
    }
}

/// Finds the proxy of the requested video in the cache or makes it; `None`
/// when it was stopped.
fn proxy_status_after_making(
    backend: &dyn MediaBackend,
    store: &ProxyStore,
    shared: &SharedProxies,
    file_path: &Path,
) -> Option<ProxyStatus> {
    let cache = &store.cache;
    if let Some(proxy) = cache.ready_proxy_of(file_path) {
        return shared.use_proxy(proxy);
    }
    let failed = |error: &dyn std::fmt::Display| ProxyStatus::Failed {
        message: error.to_string(),
    };
    let description = match backend.probe(file_path) {
        Ok(description) => description,
        Err(error) => return Some(failed(&error)),
    };
    let details = match backend.describe_video_stream(file_path) {
        Ok(details) => details,
        Err(error) => return Some(failed(&error)),
    };
    if cache.format().need_of(&details).is_none() {
        return Some(ProxyStatus::NotNeeded);
    }
    if !store.makes_room_for(shared, &description, &details) {
        let message = "the storage is nearly full".to_string();
        log_text(&format!("no proxy of {}: {message}", file_path.display()));
        return Some(ProxyStatus::Failed { message });
    }
    let started = Instant::now();
    let mut waits = WAITS_BEFORE_ANOTHER_TRY.into_iter();
    let outcome = loop {
        let outcome = cache.make_proxy(backend, &description, |progress| {
            if shared.should_stop_making() {
                return ControlFlow::Break(());
            }
            if shared.preview_activity.is_in_use() {
                thread::sleep(WAIT_PER_FRAME_WHILE_PREVIEW_IN_USE);
            }
            shared.set_status(
                file_path,
                ProxyStatus::Making {
                    fraction: progress.fraction(),
                },
            );
            ControlFlow::Continue(())
        });
        let (Err(error), Some(wait)) = (&outcome, waits.next()) else {
            break outcome;
        };
        log_text(&format!(
            "the proxy of {} failed, trying again in {} ms: {error}",
            file_path.display(),
            wait.as_millis()
        ));
        if !shared.is_still_wanted_after(wait) {
            return None;
        }
    };
    match outcome {
        Ok(ProxyMakingOutcome::Ready(proxy)) => {
            log_text(&format!(
                "made the proxy of {} in {} ms ({}x{})",
                file_path.display(),
                started.elapsed().as_millis(),
                proxy.picture_size.width_in_pixels,
                proxy.picture_size.height_in_pixels
            ));
            let status = shared.use_proxy(proxy);
            store.trim(shared, PROXY_FOLDER_LIMIT_IN_BYTES);
            status
        }
        Ok(ProxyMakingOutcome::Cancelled) => None,
        Err(error) => {
            log_text(&format!(
                "could not make the proxy of {}: {error}",
                file_path.display()
            ));
            Some(failed(&error))
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use kadr_core::time::{FrameRate, TimeSpan};
    use kadr_engine::proxies::ProxyFormat;
    use kadr_media::test_patterns::{BeepPattern, TestVideoDescription, write_test_video};

    use super::*;

    /// A half-second video called `name` in `folder`.
    fn short_video(backend: &dyn MediaBackend, folder: &Path, name: &str) -> PathBuf {
        let output_path = folder.join(name);
        let duration = TimeSpan::from_milliseconds(500);
        write_test_video(
            backend,
            &TestVideoDescription {
                output_path: output_path.clone(),
                width_in_pixels: 320,
                height_in_pixels: 240,
                frame_rate: FrameRate::FPS_30,
                duration,
                audio_sample_rate_in_hertz: 48_000,
                sound: BeepPattern::every_second(
                    1_000.0,
                    0.5,
                    duration,
                    TimeSpan::from_milliseconds(100),
                ),
            },
        )
        .unwrap();
        output_path
    }

    /// The phone's proxies in `folder`, on a storage with `free_space` left.
    fn phone_store(folder: &Path, free_space: Option<u64>) -> ProxyStore {
        ProxyStore {
            cache: ProxyCache::with_format(folder.join("Proxies"), ProxyFormat::PHONE),
            free_space_in: Box::new(move |_| free_space),
        }
    }

    /// A half-second video called `name` in `folder`, its proxy made in `store`.
    fn video_with_a_proxy(
        backend: &dyn MediaBackend,
        store: &ProxyStore,
        folder: &Path,
        name: &str,
    ) -> PathBuf {
        let video = short_video(backend, folder, name);
        let description = backend.probe(&video).unwrap();
        store
            .cache
            .make_proxy(backend, &description, |_| ControlFlow::Continue(()))
            .unwrap();
        assert!(store.cache.ready_proxy_of(&video).is_some());
        video
    }

    /// The room `folder`'s files take.
    fn size_of_files_in(folder: &Path) -> u64 {
        std::fs::read_dir(folder).map_or(0, |files| {
            files
                .map(|file| file.unwrap().metadata().unwrap().len())
                .sum()
        })
    }

    #[test]
    fn trimming_leaves_the_open_project_s_proxies_their_turn_come_or_not() {
        let folder = tempfile::tempdir().unwrap();
        let backend = create_platform_media_backend().unwrap();
        let store = phone_store(folder.path(), None);
        let [being_made, waiting, of_another_project] = ["a.mp4", "b.mp4", "c.mp4"]
            .map(|name| video_with_a_proxy(backend.as_ref(), &store, folder.path(), name));
        // The project has just opened: the preview has none of its proxies yet.
        let shared = SharedProxies::new();
        shared
            .queue()
            .replace(&[being_made.clone(), waiting.clone()]);
        shared.queue().start_next();

        store.trim(&shared, 0);

        assert!(store.cache.ready_proxy_of(&being_made).is_some());
        assert!(store.cache.ready_proxy_of(&waiting).is_some());
        assert!(store.cache.ready_proxy_of(&of_another_project).is_none());
    }

    #[test]
    fn no_proxy_is_made_that_would_fill_the_storage() {
        let folder = tempfile::tempdir().unwrap();
        let backend = create_platform_media_backend().unwrap();
        let video = short_video(backend.as_ref(), folder.path(), "a.mp4");
        let shared = SharedProxies::new();
        shared.open_project_of(std::slice::from_ref(&video));
        let status_with = |free_space| {
            let store = phone_store(folder.path(), free_space);
            proxy_status_after_making(backend.as_ref(), &store, &shared, &video)
        };

        // Room for what is always left free, but not for the proxy too.
        assert!(matches!(
            status_with(Some(FREE_SPACE_LEFT_IN_BYTES)),
            Some(ProxyStatus::Failed { .. })
        ));
        let proxies_folder = folder.path().join("Proxies");
        assert_eq!(ProxyCache::new(proxies_folder).size_in_bytes(), 0);
        assert!(matches!(
            status_with(Some(2 * FREE_SPACE_LEFT_IN_BYTES)),
            Some(ProxyStatus::Ready { .. })
        ));
        // Once made it is used, however little room is left.
        assert!(matches!(
            status_with(Some(0)),
            Some(ProxyStatus::Ready { .. })
        ));
    }

    #[test]
    fn a_nearly_full_phone_deletes_other_projects_proxies_when_that_makes_enough_room() {
        let folder = tempfile::tempdir().unwrap();
        let backend = create_platform_media_backend().unwrap();
        let backend = backend.as_ref();
        let mut store = phone_store(folder.path(), None);
        let [ready, of_another_project] =
            ["a.mp4", "b.mp4"].map(|name| video_with_a_proxy(backend, &store, folder.path(), name));
        let opened = short_video(backend, folder.path(), "c.mp4");
        let shared = SharedProxies::new();
        shared.open_project_of(&[ready.clone(), opened.clone()]);
        let expected_size = expected_proxy_size_in_bytes(
            PictureSize {
                width_in_pixels: 320,
                height_in_pixels: 240,
            },
            &backend.describe_video_stream(&opened).unwrap(),
            &backend.probe(&opened).unwrap(),
        );
        let used_before = size_of_files_in(store.cache.folder());
        // A storage that lacks `missing` bytes for the proxy, until files go.
        let storage_lacking = |missing: u64| -> FreeSpaceReader {
            Box::new(move |proxies| {
                let free_before = FREE_SPACE_LEFT_IN_BYTES + expected_size - missing;
                Some(free_before + used_before - size_of_files_in(proxies))
            })
        };

        // All the other project's proxies would not be enough: they stay.
        store.free_space_in = storage_lacking(used_before);
        assert!(matches!(
            proxy_status_after_making(backend, &store, &shared, &opened),
            Some(ProxyStatus::Failed { .. })
        ));
        assert!(store.cache.ready_proxy_of(&of_another_project).is_some());

        store.free_space_in = storage_lacking(1);
        assert!(matches!(
            proxy_status_after_making(backend, &store, &shared, &opened),
            Some(ProxyStatus::Ready { .. })
        ));
        assert!(store.cache.ready_proxy_of(&of_another_project).is_none());
        assert!(store.cache.ready_proxy_of(&ready).is_some());
    }

    #[test]
    fn the_preview_reads_the_open_project_s_proxies_only() {
        let folder = tempfile::tempdir().unwrap();
        let backend = create_platform_media_backend().unwrap();
        let backend = backend.as_ref();
        let store = phone_store(folder.path(), None);
        let [of_both, of_the_first] =
            ["a.mp4", "b.mp4"].map(|name| video_with_a_proxy(backend, &store, folder.path(), name));
        let shared = SharedProxies::new();
        let find = |video: &Path| proxy_status_after_making(backend, &store, &shared, video);
        shared.open_project_of(&[of_both.clone(), of_the_first.clone()]);
        for video in [&of_both, &of_the_first] {
            let status = find(video).unwrap();
            shared.settle(video, status);
        }
        assert!(shared.ready.proxy_for(&of_the_first).is_some());

        shared.open_project_of(std::slice::from_ref(&of_both));
        assert!(shared.ready.proxy_for(&of_both).is_some());
        assert!(shared.ready.proxy_for(&of_the_first).is_none());
        assert!(matches!(
            shared.statuses().get(&of_both),
            Some(ProxyStatus::Ready { .. })
        ));

        // The first project's proxy, found or finished too late, is not listed.
        assert_eq!(find(&of_the_first), None);
        shared.settle(&of_the_first, ProxyStatus::NotNeeded);
        assert!(shared.ready.proxy_for(&of_the_first).is_none());
        assert!(!shared.statuses().contains_key(&of_the_first));
        // Nor kept: only the open project's proxies are.
        store.trim(&shared, 0);
        assert!(store.cache.ready_proxy_of(&of_both).is_some());
        assert!(store.cache.ready_proxy_of(&of_the_first).is_none());
    }

    #[test]
    fn a_phone_s_proxy_is_expected_to_take_a_megabyte_a_second() {
        let folder = tempfile::tempdir().unwrap();
        let backend = create_platform_media_backend().unwrap();
        let video = short_video(backend.as_ref(), folder.path(), "a.mp4");
        let details = backend.describe_video_stream(&video).unwrap();
        let mut description = backend.probe(&video).unwrap();
        description.duration = Some(TimeSpan::from_whole_seconds(600));
        let size = PictureSize {
            width_in_pixels: 1280,
            height_in_pixels: 720,
        };
        // 1280 x 720 x 30 x 0.3 bits a second, for ten minutes.
        assert_eq!(
            expected_proxy_size_in_bytes(size, &details, &description),
            622_080_000
        );
    }

    #[test]
    fn the_preview_counts_as_in_use_for_a_moment_after_each_frame() {
        let activity = PreviewActivity::default();
        assert!(!activity.is_in_use());
        activity.note();
        assert!(activity.is_in_use());
        thread::sleep(PREVIEW_IN_USE_FOR + Duration::from_millis(50));
        assert!(!activity.is_in_use());
    }

    #[test]
    fn every_video_asked_at_once_gets_an_answer_and_dropping_the_maker_ends_its_thread() {
        let folder = tempfile::tempdir().unwrap();
        let maker = ProxyMaker::start(folder.path().join("Proxies"), |_| None).unwrap();
        // Files that do not exist: each fails, none is forgotten.
        let videos: Vec<PathBuf> = (0..5)
            .map(|number| folder.path().join(format!("missing-{number}.mp4")))
            .collect();
        maker.make_only_proxies_of(&videos[..3]);
        maker.make_proxies_of_too(&videos[3..]);
        let deadline = Instant::now() + Duration::from_secs(20);
        while videos
            .iter()
            .any(|video| !matches!(maker.status_of(video), Some(ProxyStatus::Failed { .. })))
        {
            assert!(Instant::now() < deadline, "a video got no answer");
            thread::sleep(Duration::from_millis(5));
        }
        drop(maker);
    }

    #[test]
    fn proxies_wait_for_the_end_of_a_pause() {
        let folder = tempfile::tempdir().unwrap();
        let maker = ProxyMaker::start(folder.path().join("Proxies"), |_| None).unwrap();
        let video = folder.path().join("missing.mp4");
        let has_failed = || matches!(maker.status_of(&video), Some(ProxyStatus::Failed { .. }));

        let pause = maker.pause();
        maker.make_only_proxies_of(std::slice::from_ref(&video));
        thread::sleep(Duration::from_millis(100));
        assert_eq!(
            maker.status_of(&video),
            Some(ProxyStatus::Making { fraction: 0.0 })
        );
        drop(pause);
        let deadline = Instant::now() + Duration::from_secs(20);
        while !has_failed() {
            assert!(Instant::now() < deadline, "the pause never ended");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_proxy_works_on_a_few_threads_of_its_own() {
        assert_eq!(proxy_thread_count(1), 2);
        assert_eq!(proxy_thread_count(6), 2);
        assert_eq!(proxy_thread_count(8), 3);
        assert_eq!(proxy_thread_count(22), 3);
        let threads_of_loops = thread::spawn(|| {
            let _few_threads = run_parallel_loops_on_few_threads();
            rayon::current_num_threads()
        });
        let core_count = thread::available_parallelism().map_or(1, NonZeroUsize::get);
        assert_eq!(
            threads_of_loops.join().unwrap(),
            proxy_thread_count(core_count)
        );
    }

    #[test]
    fn statuses_reach_the_front_end_in_the_shape_it_reads() {
        let as_json = |status: ProxyStatus| serde_json::to_value(status).unwrap();
        assert_eq!(
            as_json(ProxyStatus::Making { fraction: 0.5 }),
            serde_json::json!({ "state": "making", "fraction": 0.5 })
        );
        assert_eq!(
            as_json(ProxyStatus::Ready {
                width_in_pixels: 1280,
                height_in_pixels: 720
            }),
            serde_json::json!({ "state": "ready", "widthInPixels": 1280, "heightInPixels": 720 })
        );
        assert_eq!(
            as_json(ProxyStatus::NotNeeded),
            serde_json::json!({ "state": "notNeeded" })
        );
        assert_eq!(
            as_json(ProxyStatus::Failed {
                message: "no".to_string()
            }),
            serde_json::json!({ "state": "failed", "message": "no" })
        );
    }
}
