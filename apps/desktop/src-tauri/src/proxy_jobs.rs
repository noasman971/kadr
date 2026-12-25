//! Proxies of heavy videos, made in the background (decision record 0055,
//! docs/desktop-app.md "Proxies").
//!
//! When a project is opened or media are imported (by the user or by Claude),
//! the app *notices* its videos. Two threads then share the work, so that a proxy
//! made in another session is used at once, even while one is being made, which
//! takes minutes (decision record 0077):
//!
//! 1. the checking thread uses the proxy of each new video the cache already has
//!    one of, for the file as it is now;
//! 2. then, if automatic proxies are on and the rule says a video is heavy
//!    ([`proxy_need_of`]), it queues a proxy;
//! 3. the making thread makes them, one at a time, with their progress sent to the
//!    front end (`proxy-changed` events). Once made, a proxy is listed in
//!    [`ReadyProxies`], which the preview and thumbnail threads read, and the cache
//!    is trimmed to [`PROXY_CACHE_LIMIT_IN_BYTES`].
//!
//! Both take the videos under the playhead first, then the open project's, then
//! those of the projects left (`VideoPreference`). The proxy being made is never
//! stopped for another one.
//!
//! The user can stop a proxy, make it again, turn automatic proxies off (then
//! none is made or used) and clear the cache. Nothing of this goes into the
//! project file. The setting lives in `proxy-settings.json` in the app's
//! configuration folder; proxies in the app's cache folder.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use kadr_core::media_asset::{MediaAssetDescription, MediaKind};
use kadr_core::project::Project;
use kadr_core::time::Timestamp;
use kadr_engine::proxies::{
    ProxyCache, ProxyMakingOutcome, ProxyReason, ReadyProxies, ReadyProxy, proxy_need_of,
};
use kadr_media::MediaBackend;
use serde::{Deserialize, Serialize};

use crate::app_state::lock_shared;
use crate::command_error::{CommandError, CommandResult};

/// The cache is trimmed to this size after each new proxy, least recently used
/// first (proxies of the session are kept). 1080p proxies take about 80 MB
/// per minute: this is about two hours of video.
pub const PROXY_CACHE_LIMIT_IN_BYTES: u64 = 10_000_000_000;
/// Progress is sent at most this often.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
/// The file holding the setting, in the app's configuration folder.
const SETTINGS_FILE_NAME: &str = "proxy-settings.json";

/// Where a video stands, as the media library shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ProxyState {
    /// Waiting for the proxies before it.
    Queued {
        /// Why it gets one; `None` when the user asked for it.
        reason: Option<ProxyReason>,
    },
    /// Being made.
    Making {
        /// Why it gets one; `None` when the user asked for it.
        reason: Option<ProxyReason>,
        /// From 0 to 1.
        fraction: f64,
    },
    /// The preview shows the proxy.
    Ready {
        /// Width of the proxy's pictures.
        width: u32,
        /// Height of the proxy's pictures.
        height: u32,
    },
    /// The user stopped it; it can be made again.
    Stopped,
    /// It could not be made; it can be tried again.
    Failed {
        /// Why, in the engine's words.
        details: String,
    },
}

/// One video's proxy state, as sent to the front end.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyStatus {
    /// The video, as the project names it (`MediaView::file_path`).
    pub file_path: String,
    /// Its proxy's state; `None` when it has none and gets none.
    pub proxy: Option<ProxyState>,
}

/// Everything the settings and the library need at once.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyOverview {
    /// Whether heavy videos get proxies automatically (and proxies are used).
    pub is_automatic: bool,
    /// The space the proxies take on disk.
    pub cache_size_in_bytes: u64,
    /// Where they are.
    pub cache_folder: String,
    /// The state of every video known in this session.
    pub statuses: Vec<ProxyStatus>,
}

/// The stored setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProxySettings {
    is_automatic: bool,
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self { is_automatic: true }
    }
}

/// Which videos go first among those waiting.
#[derive(Default)]
struct VideoPreference {
    /// The videos under the playhead.
    shown: Vec<PathBuf>,
    /// The open project's videos.
    in_open_project: HashSet<PathBuf>,
}

impl VideoPreference {
    /// 0 for a video under the playhead, 1 for another one of the open project, 2
    /// for one of a project left.
    fn rank_of(&self, description: &MediaAssetDescription) -> u8 {
        if self.shown.contains(&description.file_path) {
            0
        } else if self.in_open_project.contains(&description.file_path) {
            1
        } else {
            2
        }
    }

    /// Takes out of `line` the first one of the best rank.
    fn take_next_of<Waiting>(
        &self,
        line: &mut VecDeque<Waiting>,
        description_of: impl Fn(&Waiting) -> &MediaAssetDescription,
    ) -> Option<Waiting> {
        let (position, _) = line
            .iter()
            .enumerate()
            .min_by_key(|(_, waiting)| self.rank_of(description_of(waiting)))?;
        line.remove(position)
    }
}

/// A proxy waiting to be made, with why (`None`: the user asked).
type QueuedProxy = (MediaAssetDescription, Option<ProxyReason>);

/// What the two threads share with the commands.
#[derive(Default)]
struct ProxyBoard {
    is_automatic: bool,
    /// Whether the app is closing: both threads end.
    is_closing: bool,
    /// Videos already looked at in this session.
    noticed: HashSet<PathBuf>,
    /// Videos whose proxy is to be looked for in the cache.
    to_find: VecDeque<MediaAssetDescription>,
    /// Videos without a proxy in the cache, to compare with the rule: once none is
    /// left to find, since each of them is opened.
    to_judge: VecDeque<MediaAssetDescription>,
    /// Proxies waiting to be made.
    queue: VecDeque<QueuedProxy>,
    /// The proxy being made, and what stops it.
    current: Option<(PathBuf, Arc<AtomicBool>)>,
    /// What the library shows, by video.
    states: HashMap<PathBuf, ProxyState>,
    /// The states recorded and not told yet ([`ProxyShared::change_board`]).
    to_tell: Vec<ProxyStatus>,
    /// Which of the videos waiting go first.
    preference: VideoPreference,
}

impl ProxyBoard {
    /// Records `state` for `file_path`, to be told to the front end (`None`: it has
    /// no proxy and gets none). Nobody listens once the app closes.
    fn set_state(&mut self, file_path: &Path, state: Option<ProxyState>) {
        if self.is_closing {
            return;
        }
        match &state {
            Some(state) => self.states.insert(file_path.to_path_buf(), state.clone()),
            None => self.states.remove(file_path),
        };
        self.to_tell.push(ProxyStatus {
            file_path: file_path.display().to_string(),
            proxy: state,
        });
    }

    /// Stops everything asked for: the videos are looked at again when next noticed.
    fn forget_videos(&mut self) {
        self.stop_current_proxy();
        self.queue.clear();
        self.to_find.clear();
        self.to_judge.clear();
        self.noticed.clear();
    }

    /// The library shows no proxy any more.
    fn forget_states(&mut self) {
        let shown: Vec<PathBuf> = self.states.keys().cloned().collect();
        for file_path in shown {
            self.set_state(&file_path, None);
        }
    }

    /// Tells the proxy being made, if any, to stop.
    fn stop_current_proxy(&self) {
        if let Some((_, stop)) = &self.current {
            stop.store(true, Ordering::Relaxed);
        }
    }

    fn has_video_waiting(&self) -> bool {
        !(self.to_find.is_empty() && self.to_judge.is_empty() && self.queue.is_empty())
    }

    /// Whether the proxy of `file_path` waits to be made.
    fn is_queued(&self, file_path: &Path) -> bool {
        self.queue
            .iter()
            .any(|(queued, _)| queued.file_path == file_path)
    }

    /// Whether the proxy of `file_path` is being made or waits to be. One told to
    /// stop does not count, though it takes a moment to: asked again meanwhile, it
    /// is made again.
    fn is_busy_with(&self, file_path: &Path) -> bool {
        let is_being_made = self.current.as_ref().is_some_and(|(current_path, stop)| {
            current_path == file_path && !stop.load(Ordering::Relaxed)
        });
        is_being_made || self.is_queued(file_path)
    }

    /// The next thing the checking thread does.
    fn take_next_check(&mut self) -> Option<ProxyCheck> {
        self.preference
            .take_next_of(&mut self.to_find, |description| description)
            .map(ProxyCheck::Find)
            .or_else(|| {
                self.preference
                    .take_next_of(&mut self.to_judge, |description| description)
                    .map(ProxyCheck::Judge)
            })
    }

    /// The next proxy to make, which becomes the current one, and what stops it.
    fn start_next_proxy(&mut self) -> Option<(QueuedProxy, Arc<AtomicBool>)> {
        let queued = self
            .preference
            .take_next_of(&mut self.queue, |(description, _)| description)?;
        let stop = Arc::new(AtomicBool::new(false));
        self.current = Some((queued.0.file_path.clone(), Arc::clone(&stop)));
        Some((queued, stop))
    }
}

/// What the checking thread does next.
enum ProxyCheck {
    /// Looks for the video's proxy in the cache.
    Find(MediaAssetDescription),
    /// Compares the video with the rule.
    Judge(MediaAssetDescription),
}

/// Sends a status to the front end.
pub type ProxyStatusSender = Box<dyn Fn(ProxyStatus) + Send + Sync>;

/// What the two threads and the commands share.
struct ProxyShared {
    board: Mutex<ProxyBoard>,
    /// Held from a change of the board until its states are told, so that the front
    /// end hears them in the order they were recorded. Always locked before the board.
    telling_states: Mutex<()>,
    /// Told when a video is to be checked or a proxy made, or the app closes.
    work_arrived: Condvar,
    cache: ProxyCache,
    /// Held while a proxy found in the cache is not listed yet, and while the cache
    /// is trimmed, or a proxy could be deleted as it is found.
    cache_in_use: Mutex<()>,
    ready: Arc<ReadyProxies>,
    backend: Arc<dyn MediaBackend>,
    send_status: ProxyStatusSender,
}

impl ProxyShared {
    fn lock_board(&self) -> MutexGuard<'_, ProxyBoard> {
        self.board.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the board with `change`, all at once, then tells the front end the
    /// states it recorded ([`ProxyBoard::set_state`]). The board is free meanwhile:
    /// another thread may already act on the change, but what it records is told after.
    fn change_board<Answer>(&self, change: impl FnOnce(&mut ProxyBoard) -> Answer) -> Answer {
        let _in_order = lock_shared(&self.telling_states);
        let (answer, to_tell) = {
            let mut board = self.lock_board();
            let answer = change(&mut board);
            (answer, std::mem::take(&mut board.to_tell))
        };
        for status in to_tell {
            (self.send_status)(status);
        }
        answer
    }

    /// Records `state` for `file_path` and tells the front end.
    fn set_state(&self, file_path: &Path, state: Option<ProxyState>) {
        self.change_board(|board| board.set_state(file_path, state));
    }

    /// Lists `proxy` for the preview and says it is ready, unless its video was
    /// forgotten meanwhile (the cache is being cleared, or proxies were turned off):
    /// `false` then.
    fn use_proxy(&self, proxy: ReadyProxy) -> bool {
        self.change_board(|board| {
            let file_path = proxy.source_path.clone();
            if !board.noticed.contains(&file_path) {
                return false;
            }
            let state = ready_state_of(&proxy);
            self.ready.add(proxy);
            // Asked again while it was being stopped, too late to be.
            board
                .queue
                .retain(|(queued, _)| queued.file_path != file_path);
            board.set_state(&file_path, Some(state));
            true
        })
    }

    /// Puts a proxy in line, unless it is there already, being made, or not wanted
    /// any more as `is_wanted` says.
    fn queue_proxy(
        &self,
        description: MediaAssetDescription,
        reason: Option<ProxyReason>,
        is_wanted: impl Fn(&ProxyBoard) -> bool,
    ) {
        // In line and said to be at once: a stop that comes next finds it there.
        self.change_board(|board| {
            if board.is_busy_with(&description.file_path) || !is_wanted(board) {
                return;
            }
            board.set_state(&description.file_path, Some(ProxyState::Queued { reason }));
            board.queue.push_back((description, reason));
        });
        self.work_arrived.notify_all();
    }

    /// Waits until `take` finds something to do on the board; `None` when the app
    /// closes.
    fn wait_for<Work>(&self, take: impl Fn(&mut ProxyBoard) -> Option<Work>) -> Option<Work> {
        let mut board = self.lock_board();
        loop {
            if board.is_closing {
                return None;
            }
            if let Some(work) = take(&mut board) {
                return Some(work);
            }
            board = self
                .work_arrived
                .wait(board)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// The proxies of the session: the two threads and their controls. Dropping it
/// stops the proxy being made, ends the threads and waits for them.
pub struct ProxyJobs {
    shared: Arc<ProxyShared>,
    settings_path: PathBuf,
    /// Emptied once joined.
    threads: Vec<JoinHandle<()>>,
}

impl Drop for ProxyJobs {
    fn drop(&mut self) {
        {
            let mut board = self.shared.lock_board();
            board.is_closing = true;
            board.stop_current_proxy();
        }
        self.shared.work_arrived.notify_all();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

impl ProxyJobs {
    /// Starts the threads, with the setting stored in `configuration_folder` and
    /// the proxies in `cache_folder`.
    ///
    /// # Errors
    ///
    /// When the system cannot start a thread.
    pub fn start(
        backend: Arc<dyn MediaBackend>,
        configuration_folder: &Path,
        cache_folder: PathBuf,
        send_status: ProxyStatusSender,
    ) -> std::io::Result<Self> {
        let settings_path = configuration_folder.join(SETTINGS_FILE_NAME);
        let settings = load_settings(&settings_path);
        let ready = Arc::new(ReadyProxies::new());
        ready.set_enabled(settings.is_automatic);
        let shared = Arc::new(ProxyShared {
            board: Mutex::new(ProxyBoard {
                is_automatic: settings.is_automatic,
                ..ProxyBoard::default()
            }),
            telling_states: Mutex::new(()),
            work_arrived: Condvar::new(),
            cache: ProxyCache::new(cache_folder),
            cache_in_use: Mutex::new(()),
            ready,
            backend,
            send_status,
        });
        // Built first: should the second thread not start, dropping it ends the first.
        let mut jobs = Self {
            shared,
            settings_path,
            threads: Vec::new(),
        };
        jobs.start_thread("kadr-proxy-checks", run_proxy_checks)?;
        jobs.start_thread("kadr-proxies", run_proxy_making)?;
        Ok(jobs)
    }

    fn start_thread(&mut self, name: &str, run: fn(&ProxyShared)) -> std::io::Result<()> {
        let shared = Arc::clone(&self.shared);
        let thread = thread::Builder::new()
            .name(name.to_string())
            .spawn(move || run(&shared))?;
        self.threads.push(thread);
        Ok(())
    }

    /// The proxies the preview and thumbnails may read.
    pub fn ready_proxies(&self) -> Arc<ReadyProxies> {
        Arc::clone(&self.shared.ready)
    }

    /// Looks at the videos of `project`, the open one, not seen yet in this
    /// session, in the order the timeline shows them. Its videos still waiting go
    /// before those of the projects left.
    pub fn notice_media_of(&self, project: &Project) {
        let videos = videos_in_timeline_order(project);
        let mut board = self.shared.lock_board();
        board.preference = VideoPreference {
            shown: Vec::new(),
            in_open_project: videos.iter().map(|video| video.file_path.clone()).collect(),
        };
        for video in videos {
            if board.noticed.insert(video.file_path.clone()) {
                board.to_find.push_back(video);
            }
        }
        drop(board);
        self.shared.work_arrived.notify_all();
    }

    /// The preview shows `project` at `timeline_time`: the videos there are the next
    /// ones checked, and their proxies the next ones made. Costs next to nothing
    /// when no video waits.
    pub fn prefer_videos_shown_at(&self, project: &Project, timeline_time: Timestamp) {
        if !self.shared.lock_board().has_video_waiting() {
            return;
        }
        let shown = videos_shown_at(project, timeline_time);
        self.shared.lock_board().preference.shown = shown;
    }

    /// Stops the proxy of `file_path` (queued or being made).
    pub fn stop(&self, file_path: &Path) {
        self.shared.change_board(|board| {
            if let Some((current_path, stop)) = &board.current
                && current_path == file_path
            {
                stop.store(true, Ordering::Relaxed);
            }
            if board.is_queued(file_path) {
                board
                    .queue
                    .retain(|(description, _)| description.file_path != file_path);
                board.set_state(file_path, Some(ProxyState::Stopped));
            }
        });
    }

    /// Makes the proxy of the video `description` describes, even if it was
    /// stopped or failed, or the rule would not ask for one.
    pub fn make_again(&self, description: MediaAssetDescription) -> CommandResult<()> {
        if description.kind != MediaKind::Video {
            return Err(CommandError::internal(format!(
                "\"{}\" is not a video",
                description.file_path.display()
            )));
        }
        self.shared
            .lock_board()
            .noticed
            .insert(description.file_path.clone());
        self.shared.queue_proxy(description, None, |_| true);
        Ok(())
    }

    /// Turns automatic proxies on or off, and remembers it. Off, nothing is made
    /// and the preview reads the originals; on, the open project's videos are
    /// looked at again (`project`).
    pub fn set_automatic(
        &self,
        is_automatic: bool,
        project: Option<&Project>,
    ) -> CommandResult<()> {
        save_settings(&self.settings_path, ProxySettings { is_automatic })?;
        self.shared.ready.set_enabled(is_automatic);
        let has_changed = self.shared.change_board(|board| {
            if board.is_automatic == is_automatic {
                return false;
            }
            board.is_automatic = is_automatic;
            board.forget_videos();
            if !is_automatic {
                board.forget_states();
            }
            true
        });
        if let Some(project) = project
            && has_changed
            && is_automatic
        {
            self.notice_media_of(project);
        }
        Ok(())
    }

    /// The setting, the cache's size and every state.
    pub fn overview(&self) -> ProxyOverview {
        let (is_automatic, statuses) = {
            let board = self.shared.lock_board();
            let statuses = board
                .states
                .iter()
                .map(|(file_path, state)| ProxyStatus {
                    file_path: file_path.display().to_string(),
                    proxy: Some(state.clone()),
                })
                .collect();
            (board.is_automatic, statuses)
        };
        // Listing the folder takes a moment: not while the worker waits for the board.
        ProxyOverview {
            is_automatic,
            cache_size_in_bytes: self.shared.cache.size_in_bytes(),
            cache_folder: self.shared.cache.folder().display().to_string(),
            statuses,
        }
    }

    /// Stops every proxy and forgets them all, so their files can go: call
    /// [`Self::delete_cache_files`] once the preview and thumbnail threads have
    /// closed them. Videos are looked at again when next noticed.
    pub fn forget_every_proxy(&self) {
        self.shared.change_board(|board| {
            board.forget_videos();
            board.forget_states();
            // With the board held: a proxy found meanwhile is listed before this, or
            // not at all (`ProxyShared::use_proxy`).
            self.shared.ready.clear();
        });
    }

    /// Deletes every proxy file (those still open elsewhere stay). Returns the
    /// space freed. Slow on big caches: call it off the interface's thread.
    pub fn delete_cache_files(&self) -> u64 {
        self.shared.cache.remove_proxies_except(&HashSet::new())
    }
}

fn load_settings(settings_path: &Path) -> ProxySettings {
    fs::read(settings_path)
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_default()
}

fn save_settings(settings_path: &Path, settings: ProxySettings) -> CommandResult<()> {
    let text = serde_json::to_vec_pretty(&settings).map_err(CommandError::internal)?;
    if let Some(folder) = settings_path.parent() {
        fs::create_dir_all(folder).map_err(CommandError::internal)?;
    }
    let temporary_path = settings_path.with_extension("json.saving");
    fs::write(&temporary_path, text).map_err(CommandError::internal)?;
    fs::rename(&temporary_path, settings_path).map_err(CommandError::internal)
}

/// The videos of `project`, those the timeline shows first at the front, and those
/// it does not show at the end.
fn videos_in_timeline_order(project: &Project) -> Vec<MediaAssetDescription> {
    let mut first_shown_at = HashMap::new();
    for (_, clip) in project.timeline().all_clips() {
        if let Some(media_id) = clip.media_asset_id() {
            let start = first_shown_at
                .entry(media_id)
                .or_insert(clip.timeline_start);
            *start = clip.timeline_start.min(*start);
        }
    }
    let mut videos: Vec<_> = project
        .media_assets()
        .iter()
        .filter(|media_asset| media_asset.description.kind == MediaKind::Video)
        .collect();
    videos.sort_by_key(|video| {
        let start = first_shown_at.get(&video.id).copied();
        (start.is_none(), start)
    });
    videos
        .into_iter()
        .map(|video| video.description.clone())
        .collect()
}

/// The files of the clips of `project` at `timeline_time`.
fn videos_shown_at(project: &Project, timeline_time: Timestamp) -> Vec<PathBuf> {
    project
        .timeline()
        .all_clips()
        .map(|(_, clip)| clip)
        .filter(|clip| clip.timeline_start <= timeline_time && timeline_time < clip.timeline_end())
        .filter_map(|clip| project.media_asset(clip.media_asset_id()?))
        .map(|media_asset| media_asset.description.file_path.clone())
        .collect()
}

/// The checking thread: quick looks, never held up by a proxy being made.
fn run_proxy_checks(shared: &ProxyShared) {
    while let Some(check) = shared.wait_for(ProxyBoard::take_next_check) {
        // With automatic proxies off, nothing: the videos are looked at again when
        // they are turned on.
        if !shared.lock_board().is_automatic {
            continue;
        }
        match check {
            ProxyCheck::Find(description) => find_proxy(shared, description),
            ProxyCheck::Judge(description) => queue_proxy_if_heavy(shared, description),
        }
    }
}

/// The making thread: one proxy at a time.
fn run_proxy_making(shared: &ProxyShared) {
    while let Some(((description, reason), stop)) = shared.wait_for(ProxyBoard::start_next_proxy) {
        make_proxy(shared, &description, reason, &stop);
        shared.lock_board().current = None;
    }
}

/// Uses the cache's proxy of a video. Without one, the video is compared with the
/// rule later.
fn find_proxy(shared: &ProxyShared, description: MediaAssetDescription) {
    let _not_trimmed_meanwhile = lock_shared(&shared.cache_in_use);
    match shared.cache.ready_proxy_of(&description.file_path) {
        Some(proxy) => {
            shared.use_proxy(proxy);
        }
        None => {
            let mut board = shared.lock_board();
            if board.noticed.contains(&description.file_path) {
                board.to_judge.push_back(description);
            }
        }
    }
}

/// Queues the proxy of a video if it is heavy.
fn queue_proxy_if_heavy(shared: &ProxyShared, description: MediaAssetDescription) {
    // An unreadable or missing file simply gets no proxy.
    let Ok(details) = shared.backend.describe_video_stream(&description.file_path) else {
        return;
    };
    let Some(reason) = proxy_need_of(&details) else {
        return;
    };
    let file_path = description.file_path.clone();
    shared.queue_proxy(description, Some(reason), |board| {
        board.is_automatic && board.noticed.contains(&file_path)
    });
}

fn ready_state_of(proxy: &ReadyProxy) -> ProxyState {
    ProxyState::Ready {
        width: proxy.picture_size.width_in_pixels,
        height: proxy.picture_size.height_in_pixels,
    }
}

/// Makes one proxy, sending its progress, then lists it.
fn make_proxy(
    shared: &ProxyShared,
    description: &MediaAssetDescription,
    reason: Option<ProxyReason>,
    stop: &AtomicBool,
) {
    let file_path = description.file_path.as_path();
    shared.set_state(
        file_path,
        Some(ProxyState::Making {
            reason,
            fraction: 0.0,
        }),
    );
    let mut last_sent = Instant::now();
    let outcome = shared
        .cache
        .make_proxy(shared.backend.as_ref(), description, |progress| {
            if stop.load(Ordering::Relaxed) {
                return ControlFlow::Break(());
            }
            if last_sent.elapsed() >= PROGRESS_INTERVAL {
                last_sent = Instant::now();
                shared.set_state(
                    file_path,
                    Some(ProxyState::Making {
                        reason,
                        fraction: progress.fraction(),
                    }),
                );
            }
            ControlFlow::Continue(())
        });
    match outcome {
        Ok(ProxyMakingOutcome::Ready(proxy)) => {
            if !shared.use_proxy(proxy) {
                shared.set_state(file_path, None);
            }
            let _no_proxy_is_being_found = lock_shared(&shared.cache_in_use);
            shared
                .cache
                .trim_to_size(PROXY_CACHE_LIMIT_IN_BYTES, &shared.ready.proxy_paths());
        }
        Ok(ProxyMakingOutcome::Cancelled) => shared.change_board(|board| {
            if board.is_queued(file_path) {
                // Asked again meanwhile: it says so already.
                return;
            }
            // Stopped by turning proxies off or clearing the cache: nothing to show.
            let was_forgotten = !board.is_automatic || !board.noticed.contains(file_path);
            board.set_state(file_path, (!was_forgotten).then_some(ProxyState::Stopped));
        }),
        Err(error) => shared.set_state(
            file_path,
            Some(ProxyState::Failed {
                details: error.to_string(),
            }),
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, Receiver, Sender};

    use kadr_core::commands::{AddClip, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition};
    use kadr_core::history::EditSession;
    use kadr_core::media_asset::PictureSize;
    use kadr_core::picture_orientation::PictureOrientation;
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{FrameRate, TimeSpan};
    use kadr_core::timeline::TrackKind;
    use kadr_media::{
        AudioBuffer, AudioSegmentRequest, ChromaSubsampling, ExportSink, ExportSinkSettings,
        MediaError, VideoFrameSource, VideoProxyOutcome, VideoProxySettings, VideoStreamDetails,
    };
    use tempfile::TempDir;

    use super::*;

    /// Far longer than any step of these tests takes.
    const TIMEOUT: Duration = Duration::from_secs(30);

    /// Heavy videos (the names starting with "light" aside) whose proxies are made
    /// when the test says so.
    struct SlowProxies {
        /// Told the name of each video whose proxy starts being made.
        started: Sender<String>,
        /// Waited for between two frames; an error when the message is `false`.
        may_go_on: Mutex<Receiver<bool>>,
    }

    const PROXY_SIZE: PictureSize = PictureSize {
        width_in_pixels: 1920,
        height_in_pixels: 1080,
    };

    impl MediaBackend for SlowProxies {
        fn probe(&self, file_path: &Path) -> Result<MediaAssetDescription, MediaError> {
            Ok(MediaAssetDescription {
                picture_size: Some(PROXY_SIZE),
                ..description_of(file_path)
            })
        }

        fn describe_video_stream(
            &self,
            file_path: &Path,
        ) -> Result<VideoStreamDetails, MediaError> {
            let picture_size = if name_of(file_path).starts_with("light") {
                PROXY_SIZE
            } else {
                PictureSize {
                    width_in_pixels: 3840,
                    height_in_pixels: 2160,
                }
            };
            Ok(VideoStreamDetails {
                codec_name: "h264".to_string(),
                picture_size,
                orientation: PictureOrientation::UPRIGHT,
                frame_rate: Some(FrameRate::FPS_30),
                bits_per_sample: 8,
                chroma_subsampling: ChromaSubsampling::Yuv420,
                bit_rate_in_bits_per_second: None,
                has_transparency: false,
            })
        }

        fn make_video_proxy(
            &self,
            settings: &VideoProxySettings,
            on_progress: &mut dyn FnMut(Timestamp) -> ControlFlow<()>,
        ) -> Result<VideoProxyOutcome, MediaError> {
            fs::write(&settings.output_path, b"pictures").unwrap();
            self.started.send(name_of(&settings.source_path)).unwrap();
            let is_readable = lock_shared(&self.may_go_on).recv_timeout(TIMEOUT).unwrap();
            if !is_readable {
                return Err(MediaError::NoVideoStream {
                    file_path: settings.source_path.clone(),
                });
            }
            Ok(match on_progress(Timestamp::from_whole_seconds(1)) {
                ControlFlow::Continue(()) => VideoProxyOutcome::Finished,
                ControlFlow::Break(()) => VideoProxyOutcome::Cancelled,
            })
        }

        fn open_video_source(&self, _: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            unreachable!("no picture is shown")
        }

        fn decode_audio_segment(&self, _: &AudioSegmentRequest) -> Result<AudioBuffer, MediaError> {
            unreachable!("no sound is played")
        }

        fn create_export_sink(
            &self,
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            unreachable!("nothing is exported")
        }
    }

    fn name_of(file_path: &Path) -> String {
        file_path
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    fn description_of(file_path: &Path) -> MediaAssetDescription {
        MediaAssetDescription {
            file_path: file_path.to_path_buf(),
            display_name: name_of(file_path),
            kind: MediaKind::Video,
            duration: Some(TimeSpan::from_whole_seconds(10)),
            picture_size: Some(PictureSize {
                width_in_pixels: 3840,
                height_in_pixels: 2160,
            }),
            frame_rate: Some(FrameRate::FPS_30),
            audio_format: None,
        }
    }

    /// The jobs of a test, and what it says to them and hears from them.
    struct TestJobs {
        folder: TempDir,
        jobs: ProxyJobs,
        backend: Arc<SlowProxies>,
        started: Receiver<String>,
        go_on: Sender<bool>,
        statuses: Receiver<ProxyStatus>,
    }

    impl TestJobs {
        fn start() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let (started_sender, started) = mpsc::channel();
            let (go_on, may_go_on) = mpsc::channel();
            let backend = Arc::new(SlowProxies {
                started: started_sender,
                may_go_on: Mutex::new(may_go_on),
            });
            let (status_sender, statuses) = mpsc::channel();
            let jobs = Self::jobs_in(&folder, &backend, status_sender);
            Self {
                folder,
                jobs,
                backend,
                started,
                go_on,
                statuses,
            }
        }

        fn jobs_in(
            folder: &TempDir,
            backend: &Arc<SlowProxies>,
            statuses: Sender<ProxyStatus>,
        ) -> ProxyJobs {
            let statuses = Mutex::new(statuses);
            ProxyJobs::start(
                Arc::clone(backend) as Arc<dyn MediaBackend>,
                &folder.path().join("configuration"),
                folder.path().join("proxies"),
                Box::new(move |status| {
                    let _ = lock_shared(&statuses).send(status);
                }),
            )
            .unwrap()
        }

        /// A project showing these videos one after the other, ten seconds each.
        fn project_of(&self, names: &[&str]) -> Project {
            let mut session =
                EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
            let track_id = session
                .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
                .unwrap()
                .first_track_id()
                .unwrap();
            for (index, name) in names.iter().enumerate() {
                let media_id = session
                    .execute(ImportMedia::new(description_of(&self.video(name))))
                    .unwrap()
                    .first_media_asset_id()
                    .unwrap();
                session
                    .execute(AddClip::media(
                        track_id,
                        media_id,
                        Timestamp::ZERO,
                        Timestamp::from_whole_seconds(10),
                        Timestamp::from_whole_seconds(10 * index as u64),
                    ))
                    .unwrap();
            }
            session.into_project()
        }

        /// The file of a video, written the first time.
        fn video(&self, name: &str) -> PathBuf {
            let file_path = self.folder.path().join(format!("{name}.mp4"));
            if !file_path.exists() {
                fs::write(&file_path, name).unwrap();
            }
            file_path
        }

        /// Puts the proxy of a video in the cache, as an earlier session did.
        fn make_in_an_earlier_session(&self, name: &str) {
            let cache = ProxyCache::new(self.folder.path().join("proxies"));
            self.go_on.send(true).unwrap();
            let made = cache.make_proxy(
                self.backend.as_ref(),
                &description_of(&self.video(name)),
                |_| ControlFlow::Continue(()),
            );
            assert!(matches!(made, Ok(ProxyMakingOutcome::Ready(_))), "{made:?}");
            assert_eq!(self.next_started(), name);
        }

        fn next_started(&self) -> String {
            self.started.recv_timeout(TIMEOUT).unwrap()
        }

        /// Waits until the video `name` is said to be in a state `is_expected`.
        fn wait_until(&self, name: &str, is_expected: impl Fn(&Option<ProxyState>) -> bool) {
            loop {
                let status = self.statuses.recv_timeout(TIMEOUT).unwrap();
                if name_of(Path::new(&status.file_path)) == name && is_expected(&status.proxy) {
                    return;
                }
            }
        }

        fn wait_until_ready(&self, name: &str) {
            self.wait_until(name, |state| {
                matches!(state, Some(ProxyState::Ready { .. }))
            });
        }
    }

    #[test]
    fn a_proxy_in_the_cache_is_used_while_another_one_is_being_made() {
        let test = TestJobs::start();
        test.make_in_an_earlier_session("known");
        test.jobs.notice_media_of(&test.project_of(&["long"]));
        assert_eq!(test.next_started(), "long");

        test.jobs
            .notice_media_of(&test.project_of(&["known", "light"]));
        test.wait_until_ready("known");
        let ready = test.jobs.ready_proxies();
        assert!(ready.proxy_for(&test.video("known")).is_some());
        assert!(ready.proxy_for(&test.video("long")).is_none());

        // The other project's proxy was not stopped.
        test.go_on.send(true).unwrap();
        test.wait_until_ready("long");
        assert!(ready.proxy_for(&test.video("long")).is_some());
        assert!(ready.proxy_for(&test.video("light")).is_none());
    }

    #[test]
    fn the_video_shown_goes_first_then_the_open_project_s_in_the_timeline_s_order() {
        let test = TestJobs::start();
        test.jobs
            .notice_media_of(&test.project_of(&["left-1", "left-2"]));
        assert_eq!(test.next_started(), "left-1");
        let open_project = test.project_of(&["open-1", "open-2", "open-3"]);
        test.jobs.notice_media_of(&open_project);
        let is_queued =
            |state: &Option<ProxyState>| matches!(state, Some(ProxyState::Queued { .. }));
        test.wait_until("open-3", is_queued);

        let shown_time = Timestamp::from_whole_seconds(25);
        test.jobs.prefer_videos_shown_at(&open_project, shown_time);
        for next in ["open-3", "open-1", "open-2", "left-2"] {
            test.go_on.send(true).unwrap();
            assert_eq!(test.next_started(), next);
        }
        test.go_on.send(true).unwrap();
        test.wait_until_ready("left-2");
    }

    #[test]
    fn a_proxy_that_fails_or_is_stopped_holds_up_neither_the_next_nor_the_checks() {
        let test = TestJobs::start();
        test.jobs
            .notice_media_of(&test.project_of(&["broken", "stopped", "next"]));
        assert_eq!(test.next_started(), "broken");
        test.go_on.send(false).unwrap();
        test.wait_until("broken", |state| {
            matches!(state, Some(ProxyState::Failed { .. }))
        });
        assert_eq!(test.next_started(), "stopped");
        test.jobs.stop(&test.video("stopped"));
        test.go_on.send(true).unwrap();
        test.wait_until("stopped", |state| *state == Some(ProxyState::Stopped));
        assert_eq!(test.next_started(), "next");
        test.go_on.send(true).unwrap();
        test.wait_until_ready("next");

        test.jobs
            .make_again(description_of(&test.video("stopped")))
            .unwrap();
        assert_eq!(test.next_started(), "stopped");
        test.go_on.send(true).unwrap();
        test.wait_until_ready("stopped");
    }

    #[test]
    fn a_proxy_finished_after_every_proxy_was_forgotten_is_not_used() {
        let test = TestJobs::start();
        let project = test.project_of(&["video"]);
        test.jobs.notice_media_of(&project);
        assert_eq!(test.next_started(), "video");
        test.jobs.forget_every_proxy();
        test.go_on.send(true).unwrap();

        // Looked at again afterwards, and made again.
        test.jobs.notice_media_of(&project);
        assert_eq!(test.next_started(), "video");
        assert!(test.jobs.ready_proxies().proxy_paths().is_empty());
        test.go_on.send(true).unwrap();
        test.wait_until_ready("video");
    }

    #[test]
    fn a_proxy_asked_again_while_it_is_being_stopped_is_made_again() {
        let test = TestJobs::start();
        let project = test.project_of(&["video"]);
        test.jobs.notice_media_of(&project);
        assert_eq!(test.next_started(), "video");
        test.jobs.forget_every_proxy();
        test.wait_until("video", Option::is_none);

        test.jobs.notice_media_of(&project);
        test.wait_until("video", |state| {
            matches!(state, Some(ProxyState::Queued { .. }))
        });
        // Only now does the first one notice that it is stopped.
        test.go_on.send(true).unwrap();
        assert_eq!(test.next_started(), "video");
        test.go_on.send(true).unwrap();
        let next_state = test.statuses.recv_timeout(TIMEOUT).unwrap().proxy;
        assert!(matches!(next_state, Some(ProxyState::Making { .. })));
        test.wait_until_ready("video");
    }

    #[test]
    fn a_proxy_stopped_just_as_it_is_queued_is_not_made() {
        let folder = tempfile::tempdir().unwrap();
        let (started_sender, started) = mpsc::channel();
        let (go_on, may_go_on) = mpsc::channel();
        let backend = Arc::new(SlowProxies {
            started: started_sender,
            may_go_on: Mutex::new(may_go_on),
        });
        // The front end is slow to hear that "second" is queued.
        let (queued_sender, queued) = mpsc::channel();
        let (heard, may_hear) = mpsc::channel::<()>();
        let may_hear = Mutex::new(may_hear);
        let (status_sender, statuses) = mpsc::channel();
        let jobs = ProxyJobs::start(
            backend,
            &folder.path().join("configuration"),
            folder.path().join("proxies"),
            Box::new(move |status| {
                let is_second = name_of(Path::new(&status.file_path)) == "second";
                if is_second && matches!(status.proxy, Some(ProxyState::Queued { .. })) {
                    queued_sender.send(()).unwrap();
                    lock_shared(&may_hear).recv_timeout(TIMEOUT).unwrap();
                }
                if is_second {
                    let _ = status_sender.send(status.proxy);
                }
            }),
        )
        .unwrap();
        let [first, second] = ["first", "second"].map(|name| {
            let file_path = folder.path().join(format!("{name}.mp4"));
            fs::write(&file_path, name).unwrap();
            file_path
        });
        // While the first one is being made, the second one waits in line.
        jobs.make_again(description_of(&first)).unwrap();
        assert_eq!(started.recv_timeout(TIMEOUT).unwrap(), "first");

        thread::scope(|scope| {
            scope.spawn(|| jobs.make_again(description_of(&second)).unwrap());
            queued.recv_timeout(TIMEOUT).unwrap();
            let (begun_sender, begun) = mpsc::channel();
            let (jobs, second) = (&jobs, &second);
            let stopping = scope.spawn(move || {
                begun_sender.send(()).unwrap();
                jobs.stop(second);
            });
            begun.recv_timeout(TIMEOUT).unwrap();
            // Long enough for a stop that waits for nothing to be over.
            thread::sleep(Duration::from_millis(200));
            heard.send(()).unwrap();
            stopping.join().unwrap();
        });
        assert!(!jobs.shared.lock_board().is_queued(&second));
        go_on.send(true).unwrap();
        let states = [(); 2].map(|()| statuses.recv_timeout(TIMEOUT).unwrap());
        assert!(matches!(
            states,
            [Some(ProxyState::Queued { .. }), Some(ProxyState::Stopped)]
        ));
        drop(jobs);
        assert!(started.try_recv().is_err(), "it was made all the same");
    }

    #[test]
    fn dropping_the_jobs_stops_the_proxy_being_made_and_ends_both_threads() {
        let test = TestJobs::start();
        test.jobs
            .notice_media_of(&test.project_of(&["video", "next"]));
        assert_eq!(test.next_started(), "video");
        let TestJobs {
            folder,
            jobs,
            started,
            go_on,
            ..
        } = test;
        let shared = Arc::clone(&jobs.shared);
        let closing = thread::spawn(move || drop(jobs));
        while !shared.lock_board().is_closing {
            thread::sleep(Duration::from_millis(1));
        }
        assert!(!closing.is_finished(), "it waits for the proxy to stop");
        go_on.send(true).unwrap();
        closing.join().unwrap();
        assert_eq!(Arc::strong_count(&shared), 1, "a thread is still running");
        assert!(started.try_recv().is_err(), "the next one was not started");
        let files_left = fs::read_dir(folder.path().join("proxies")).unwrap().count();
        assert_eq!(files_left, 0, "nothing half made is left");
    }

    #[test]
    fn the_setting_is_on_until_turned_off() {
        let folder = tempfile::tempdir().unwrap();
        let settings_path = folder.path().join(SETTINGS_FILE_NAME);
        assert!(load_settings(&settings_path).is_automatic);
        save_settings(
            &settings_path,
            ProxySettings {
                is_automatic: false,
            },
        )
        .unwrap();
        assert!(!load_settings(&settings_path).is_automatic);
    }

    #[test]
    fn states_are_sent_as_the_front_end_reads_them() {
        let status = ProxyStatus {
            file_path: "C:/videos/a.mp4".to_string(),
            proxy: Some(ProxyState::Making {
                reason: Some(ProxyReason::LargePicture),
                fraction: 0.5,
            }),
        };
        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            serde_json::json!({
                "filePath": "C:/videos/a.mp4",
                "proxy": { "state": "making", "reason": "largePicture", "fraction": 0.5 }
            })
        );
    }
}
