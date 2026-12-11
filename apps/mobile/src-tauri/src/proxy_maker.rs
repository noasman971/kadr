//! The thread that makes the open video's proxy (decisions 0055 and 0046).
//!
//! On a phone, every opaque video gets a small proxy whose frames are all
//! keyframes, so a jump decodes one frame instead of everything since the
//! keyframe before it. The preview reads it through the shared
//! [`ReadyProxies`]; a measurement can turn proxies off to compare.
//!
//! The thread has a media backend of its own: making a proxy decodes the whole
//! video, and the preview thread must go on answering meanwhile. Proxies stay
//! in the trial folder's `proxies` folder ([`crate::trial_folder`]), so a video's
//! proxy is made once and found again when the app starts next. Asking for
//! another video's proxy stops the one being made.

use std::collections::HashMap;
use std::io;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Instant;

use kadr_engine::proxies::{ProxyCache, ProxyMakingOutcome, ReadyProxies, ReadyProxy};
use kadr_engine::{MediaBackend, create_platform_media_backend};
use serde::Serialize;

use crate::report_log::log_text;

/// The most the proxies folder keeps; the least recently used go first.
const PROXY_FOLDER_LIMIT_IN_BYTES: u64 = 2 * 1024 * 1024 * 1024;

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

/// What the proxy thread and the commands share.
struct SharedProxies {
    /// The proxies the preview may read.
    ready: Arc<ReadyProxies>,
    /// Where each video's proxy stands, by the video's path.
    statuses: Mutex<HashMap<PathBuf, ProxyStatus>>,
    /// The number of the latest request: older ones are dropped or stopped.
    latest_request: AtomicU64,
}

impl SharedProxies {
    fn statuses(&self) -> MutexGuard<'_, HashMap<PathBuf, ProxyStatus>> {
        self.statuses.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_status(&self, file_path: &Path, status: ProxyStatus) {
        self.statuses().insert(file_path.to_path_buf(), status);
    }

    fn is_latest(&self, request_number: u64) -> bool {
        self.latest_request.load(Ordering::Relaxed) == request_number
    }

    /// Lists `proxy` for the preview and says it is ready.
    fn use_proxy(&self, proxy: ReadyProxy) -> ProxyStatus {
        let status = ProxyStatus::Ready {
            width_in_pixels: proxy.picture_size.width_in_pixels,
            height_in_pixels: proxy.picture_size.height_in_pixels,
        };
        self.ready.add(proxy);
        status
    }
}

/// A video whose proxy is wanted.
struct ProxyRequest {
    file_path: PathBuf,
    number: u64,
}

/// Makes proxies on a thread of its own and keeps the list the preview reads.
pub struct ProxyMaker {
    requests: Sender<ProxyRequest>,
    shared: Arc<SharedProxies>,
}

impl ProxyMaker {
    /// Starts the proxy thread, with its proxies in `folder` (created when the
    /// first one is made).
    ///
    /// # Errors
    ///
    /// When the system cannot start a thread.
    pub fn start(folder: PathBuf) -> io::Result<Self> {
        let shared = Arc::new(SharedProxies {
            ready: Arc::new(ReadyProxies::new()),
            statuses: Mutex::new(HashMap::new()),
            latest_request: AtomicU64::new(0),
        });
        let (requests, received_requests) = mpsc::channel();
        let thread_shared = Arc::clone(&shared);
        thread::Builder::new()
            .name("kadr-proxies".to_string())
            .spawn(move || {
                run_proxy_thread(&received_requests, &thread_shared, &ProxyCache::new(folder));
            })?;
        Ok(Self { requests, shared })
    }

    /// The proxies the preview reads (see [`ReadyProxies`]).
    pub fn ready_proxies(&self) -> Arc<ReadyProxies> {
        Arc::clone(&self.shared.ready)
    }

    /// Finds or makes the proxy of `file_path`, stopping the one being made
    /// for another video.
    pub fn make_proxy_of(&self, file_path: PathBuf) {
        let number = self.shared.latest_request.fetch_add(1, Ordering::Relaxed) + 1;
        // Said at once, so the front end never sees a video it opened without
        // a status.
        if !matches!(
            self.status_of(&file_path),
            Some(ProxyStatus::Ready { .. } | ProxyStatus::NotNeeded)
        ) {
            self.shared
                .set_status(&file_path, ProxyStatus::Making { fraction: 0.0 });
        }
        if let Err(mpsc::SendError(request)) =
            self.requests.send(ProxyRequest { file_path, number })
        {
            self.shared.set_status(
                &request.file_path,
                ProxyStatus::Failed {
                    message: "the proxy thread has stopped".to_string(),
                },
            );
        }
    }

    /// Where the proxy of `file_path` stands (`None`: never asked for).
    pub fn status_of(&self, file_path: &Path) -> Option<ProxyStatus> {
        self.shared.statuses().get(file_path).cloned()
    }

    /// Turns the preview's use of proxies on or off; they stay listed.
    pub fn set_enabled(&self, are_enabled: bool) {
        self.shared.ready.set_enabled(are_enabled);
    }
}

fn run_proxy_thread(requests: &Receiver<ProxyRequest>, shared: &SharedProxies, cache: &ProxyCache) {
    let backend = match create_platform_media_backend() {
        Ok(backend) => backend,
        Err(error) => {
            let message = format!("no media backend to make proxies with: {error}");
            log_text(&message);
            while let Ok(request) = requests.recv() {
                shared.set_status(
                    &request.file_path,
                    ProxyStatus::Failed {
                        message: message.clone(),
                    },
                );
            }
            return;
        }
    };
    while let Ok(request) = requests.recv() {
        if !shared.is_latest(request.number) {
            continue;
        }
        match proxy_status_after_making(backend.as_ref(), cache, shared, &request) {
            Some(status) => shared.set_status(&request.file_path, status),
            // Stopped for a newer request: this video's proxy was not made.
            None => {
                shared.statuses().remove(&request.file_path);
            }
        }
    }
}

/// Finds the proxy of the requested video in the cache or makes it; `None`
/// when a newer request stopped it.
fn proxy_status_after_making(
    backend: &dyn MediaBackend,
    cache: &ProxyCache,
    shared: &SharedProxies,
    request: &ProxyRequest,
) -> Option<ProxyStatus> {
    let file_path = request.file_path.as_path();
    if let Some(proxy) = cache.ready_proxy_of(file_path) {
        return Some(shared.use_proxy(proxy));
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
    let started = Instant::now();
    let outcome = cache.make_proxy(backend, &description, |progress| {
        if !shared.is_latest(request.number) {
            return ControlFlow::Break(());
        }
        shared.set_status(
            file_path,
            ProxyStatus::Making {
                fraction: progress.fraction(),
            },
        );
        ControlFlow::Continue(())
    });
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
            cache.trim_to_size(PROXY_FOLDER_LIMIT_IN_BYTES, &shared.ready.proxy_paths());
            Some(status)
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

    use super::*;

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
