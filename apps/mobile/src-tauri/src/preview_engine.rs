//! The thread that owns the media backend, the open video and the preview
//! renderer.
//!
//! Video decoders cannot move between threads (see `CLAUDE.md`), so one thread,
//! started once, opens videos and makes every preview frame, keeping decoders
//! open between frames. Commands send it a request and wait for the answer on
//! a channel, from a blocking task, so the interface's thread never waits.
//!
//! Requests are answered in the order they arrive, none skipped: the front end
//! decides how many frames it asks for at once (one while scrubbing, a few
//! ahead while playing).
//!
//! The project shown is either a trial video opened as a one-clip project
//! (the measurement screen) or the project being edited, which the editor
//! sends again after every change ([`PreviewEngine::show_project`]). Its files
//! close when another project is shown, when an export needs their decoders
//! ([`PreviewEngine::close_files`]), and after a few seconds without a frame asked
//! for: the app may be in the background, where Android soon stops it with its
//! decoders open, and a phone has few (decision record 0073).
//!
//! The renderer reads a video's proxy instead of the video once
//! [`crate::proxy_maker`] lists it, from the next frame on.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use kadr_app_backend::editing::EditRequest;
use kadr_app_backend::trial_edit::project_after;
use kadr_core::media_asset::{MediaKind, PictureSize};
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_engine::preview::PreviewRenderer;
use kadr_engine::proxies::ReadyProxies;
use kadr_engine::quick_assembly::assemble_project_from_files;
use kadr_engine::{MediaBackend, RendererPreference, create_platform_media_backend};
use serde::Serialize;

use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::proxy_maker::PreviewUse;
use crate::report_log::log_text;
use crate::timed_frame::{EngineFrameTimes, RequestArrival, encode_timed_preview_frame};

/// How long a still picture lasts if one is opened (only videos are listed).
const STILL_PICTURE_DURATION: TimeSpan = TimeSpan::from_whole_seconds(3);
/// How long [`PreviewEngine::close_files`] waits for the thread, which may be
/// busy with the frames asked before.
const LONGEST_WAIT_FOR_CLOSED_FILES: Duration = Duration::from_secs(5);
/// How long the preview keeps its files open once no frame is asked for: longer
/// than a pause between two gestures, shorter than Android leaves an app running in
/// the background.
const FILES_STAY_OPEN_FOR: Duration = Duration::from_secs(5);
/// The media backend this build reads videos with.
const MEDIA_BACKEND_NAME: &str = if cfg!(target_os = "android") {
    "MediaCodec"
} else {
    "FFmpeg"
};

/// A video opened as a project, as the front end sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedVideo {
    /// The file's name in the trial folder.
    pub name: String,
    /// Width of the upright picture (a phone's vertical video is narrow).
    pub width_in_pixels: u32,
    /// Height of the upright picture.
    pub height_in_pixels: u32,
    /// The video's frame rate, which the project plays at.
    pub frame_rate: FrameRate,
    /// How long the project lasts, in ticks (`kadr_core::time::TICKS_PER_SECOND`).
    pub duration_ticks: u64,
    /// What makes the frames, for example `"CPU"` or `"GPU: … (Vulkan)"`.
    pub renderer: String,
    /// What decodes the video: `"MediaCodec"` on Android, `"FFmpeg"` elsewhere.
    pub media_backend: String,
}

/// What the preview thread is asked.
enum EngineRequest {
    /// Open a video as a one-clip project, replacing the open one.
    Open {
        file_path: PathBuf,
        reply: Sender<CommandResult<OpenedVideo>>,
    },
    /// Show `project` from now on (`None`: nothing). `is_another_opening`
    /// closes the previous project's files.
    Show {
        project: Option<Arc<Project>>,
        is_another_opening: bool,
    },
    /// Close every open file, then answer; the next frame opens them again.
    CloseFiles(Sender<()>),
    /// Make the open project's frame at a time.
    Render {
        timeline_time: Timestamp,
        maximum_size: PictureSize,
        /// An edit under a finger, not made yet: the frame shows it as made.
        trial: Option<Box<EditRequest>>,
        /// A picture from a little before will do, if it is quicker.
        is_quick: bool,
        arrival: RequestArrival,
        reply: Sender<CommandResult<Vec<u8>>>,
    },
}

/// Sends requests to the preview thread.
pub struct PreviewEngine {
    requests: Sender<EngineRequest>,
    /// Told of every frame asked: the proxies being made give way.
    preview_use: PreviewUse,
}

impl PreviewEngine {
    /// Starts the preview thread, which draws with the GPU or the CPU as
    /// `renderer` says, reads the videos' proxies listed in `proxies` instead of
    /// the videos, and tells `preview_use` what it shows.
    ///
    /// # Errors
    ///
    /// When the system cannot start a thread.
    pub fn start(
        renderer: RendererPreference,
        proxies: Arc<ReadyProxies>,
        preview_use: PreviewUse,
    ) -> std::io::Result<Self> {
        let (requests, received_requests) = mpsc::channel();
        let thread_use = preview_use.clone();
        thread::Builder::new()
            .name("kadr-preview".to_string())
            .spawn(move || {
                run_preview_thread(&received_requests, renderer, proxies, &thread_use);
            })?;
        Ok(Self {
            requests,
            preview_use,
        })
    }

    /// Opens `file_path` as a project; the answer arrives on the returned channel.
    pub fn open_video(&self, file_path: PathBuf) -> Receiver<CommandResult<OpenedVideo>> {
        let (reply, answer) = mpsc::channel();
        if let Err(mpsc::SendError(EngineRequest::Open { reply, .. })) =
            self.requests.send(EngineRequest::Open { file_path, reply })
        {
            let _ = reply.send(Err(thread_stopped()));
        }
        answer
    }

    /// Shows `project` from the next frame request on (`None`: nothing), without
    /// waiting. `is_another_opening` says it is not a change of the project
    /// shown, whose open files can then be closed.
    pub fn show_project(&self, project: Option<Arc<Project>>, is_another_opening: bool) {
        // A stopped thread answers every frame request with an error already.
        let _ = self.requests.send(EngineRequest::Show {
            project,
            is_another_opening,
        });
    }

    /// Closes the files the preview holds open, whose decoders an export needs,
    /// and waits for it a moment; the next frame opens them again. Call it from a
    /// blocking task.
    pub fn close_files(&self) {
        let (answer, answered) = mpsc::channel();
        if self
            .requests
            .send(EngineRequest::CloseFiles(answer))
            .is_ok()
        {
            let _ = answered.recv_timeout(LONGEST_WAIT_FOR_CLOSED_FILES);
        }
    }

    /// Asks for the frame at `timeline_time`, fitting `maximum_size`, received
    /// at `arrival`; the encoded answer ([`crate::timed_frame`]) arrives on the
    /// returned channel. With a `trial`, the frame is as this edit would make
    /// it; the project does not change. When `is_quick`, a video without a proxy may
    /// show a picture from a little before.
    pub fn render_frame(
        &self,
        timeline_time: Timestamp,
        maximum_size: PictureSize,
        trial: Option<Box<EditRequest>>,
        is_quick: bool,
        arrival: RequestArrival,
    ) -> Receiver<CommandResult<Vec<u8>>> {
        self.preview_use.note_frame();
        let (reply, answer) = mpsc::channel();
        let request = EngineRequest::Render {
            timeline_time,
            maximum_size,
            trial,
            is_quick,
            arrival,
            reply,
        };
        if let Err(mpsc::SendError(EngineRequest::Render { reply, .. })) =
            self.requests.send(request)
        {
            let _ = reply.send(Err(thread_stopped()));
        }
        answer
    }
}

fn thread_stopped() -> CommandError {
    CommandError::internal("the preview thread has stopped")
}

/// What the preview thread keeps between requests.
struct PreviewThread {
    backend: Box<dyn MediaBackend>,
    renderer: PreviewRenderer,
    project: Option<Arc<Project>>,
}

fn run_preview_thread(
    requests: &Receiver<EngineRequest>,
    renderer: RendererPreference,
    proxies: Arc<ReadyProxies>,
    preview_use: &PreviewUse,
) {
    let started = Instant::now();
    let backend = match create_platform_media_backend() {
        Ok(backend) => backend,
        Err(error) => {
            answer_every_request_with(requests, &CommandError::new(ErrorCode::MediaFailed, error));
            return;
        }
    };
    // `GpuIfAvailable` falls back to the CPU instead of failing.
    let mut renderer = match PreviewRenderer::new(renderer) {
        Ok(renderer) => renderer,
        Err(error) => {
            answer_every_request_with(
                requests,
                &CommandError::new(ErrorCode::PreviewFailed, error),
            );
            return;
        }
    };
    renderer.use_proxies(proxies);
    // Requests wait for this: it is part of the app's start.
    log_text(&format!(
        "preview thread ready in {} ms ({MEDIA_BACKEND_NAME}, renderer {})",
        started.elapsed().as_millis(),
        renderer.renderer_description()
    ));
    let mut preview = PreviewThread {
        backend,
        renderer,
        project: None,
    };
    let mut may_hold_files = false;
    loop {
        let request = if may_hold_files {
            requests.recv_timeout(FILES_STAY_OPEN_FOR)
        } else {
            requests.recv().map_err(RecvTimeoutError::from)
        };
        let request = match request {
            Ok(request) => request,
            Err(RecvTimeoutError::Timeout) => {
                preview.renderer.close_open_files();
                may_hold_files = false;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        match request {
            EngineRequest::Open { file_path, reply } => {
                let _ = reply.send(preview.open(&file_path));
            }
            EngineRequest::Show {
                project,
                is_another_opening,
            } => preview.show(project, is_another_opening),
            EngineRequest::CloseFiles(answer) => {
                preview.renderer.close_open_files();
                let _ = answer.send(());
            }
            EngineRequest::Render {
                timeline_time,
                maximum_size,
                trial,
                is_quick,
                arrival,
                reply,
            } => {
                may_hold_files = true;
                if let Some(project) = &preview.project {
                    for file_path in videos_shown_at(project, timeline_time) {
                        preview_use.note_video_shown(file_path);
                    }
                }
                let trial = trial.as_deref();
                let frame = preview.render(timeline_time, maximum_size, trial, is_quick, arrival);
                // A frame from a large original takes a while: the preview is
                // in use until it is made.
                preview_use.note_frame();
                let _ = reply.send(frame);
            }
        }
    }
}

impl PreviewThread {
    fn open(&mut self, file_path: &Path) -> CommandResult<OpenedVideo> {
        let started = Instant::now();
        let description = self
            .backend
            .probe(file_path)
            .map_err(|error| CommandError::new(ErrorCode::MediaFailed, error))?;
        let (Some(picture_size), Some(frame_rate)) =
            (description.picture_size, description.frame_rate)
        else {
            return Err(CommandError::new(
                ErrorCode::NotAVideo,
                format!("{} has no pictures to show", file_path.display()),
            ));
        };
        let settings = ProjectSettings {
            canvas_size: picture_size,
            frame_rate,
            ..ProjectSettings::landscape_1080p()
        };
        let project = assemble_project_from_files(
            self.backend.as_ref(),
            std::slice::from_ref(&file_path.to_path_buf()),
            settings,
            STILL_PICTURE_DURATION,
        )
        .map_err(|error| CommandError::new(ErrorCode::MediaFailed, error))?;
        // The previous video's decoders are no longer needed.
        self.renderer.close_open_files();
        let opened = OpenedVideo {
            name: file_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            width_in_pixels: picture_size.width_in_pixels,
            height_in_pixels: picture_size.height_in_pixels,
            frame_rate,
            duration_ticks: project.timeline().duration().ticks(),
            renderer: self.renderer.renderer_description(),
            media_backend: MEDIA_BACKEND_NAME.to_string(),
        };
        self.project = Some(Arc::new(project));
        log_text(&format!(
            "opened {} in {} ms",
            opened.name,
            started.elapsed().as_millis()
        ));
        Ok(opened)
    }

    fn show(&mut self, project: Option<Arc<Project>>, is_another_opening: bool) {
        if is_another_opening {
            self.renderer.close_open_files();
        }
        self.project = project;
    }

    fn render(
        &mut self,
        timeline_time: Timestamp,
        maximum_size: PictureSize,
        trial: Option<&EditRequest>,
        is_quick: bool,
        arrival: RequestArrival,
    ) -> CommandResult<Vec<u8>> {
        let started = Instant::now();
        let project = self.project.as_ref().ok_or_else(|| {
            CommandError::new(
                ErrorCode::NoVideoOpen,
                "open a video before asking for frames",
            )
        })?;
        // A refused trial shows the project as it is.
        let tried = trial.and_then(|request| project_after(project, request));
        let shown = tried.as_ref().unwrap_or(project);
        let (renderer, backend) = (&mut self.renderer, self.backend.as_ref());
        let picture = if is_quick {
            renderer.render_quick_frame(shown, backend, timeline_time, maximum_size)
        } else {
            renderer.render_frame(shown, backend, timeline_time, maximum_size)
        }
        .map_err(|error| CommandError::new(ErrorCode::PreviewFailed, error))?;
        let times = EngineFrameTimes {
            received_at: arrival.wall_clock,
            waiting: started.saturating_duration_since(arrival.instant),
            rendering: started.elapsed(),
        };
        Ok(encode_timed_preview_frame(&picture, times))
    }
}

/// The files of the videos `project` shows at `timeline_time`, on any track.
fn videos_shown_at(project: &Project, timeline_time: Timestamp) -> impl Iterator<Item = &Path> {
    project
        .timeline()
        .all_clips()
        .filter(move |(_, clip)| clip.contains_timeline_time(timeline_time))
        .filter_map(|(_, clip)| project.media_asset(clip.media_asset_id()?))
        .filter(|media_asset| media_asset.description.kind == MediaKind::Video)
        .map(|media_asset| media_asset.description.file_path.as_path())
}

fn answer_every_request_with(requests: &Receiver<EngineRequest>, error: &CommandError) {
    while let Ok(request) = requests.recv() {
        match request {
            EngineRequest::Open { reply, .. } => {
                let _ = reply.send(Err(error.clone()));
            }
            EngineRequest::Render { reply, .. } => {
                let _ = reply.send(Err(error.clone()));
            }
            EngineRequest::CloseFiles(answer) => {
                let _ = answer.send(());
            }
            EngineRequest::Show { .. } => {}
        }
    }
}
