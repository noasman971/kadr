//! Everything the app keeps while it runs, shared by the Tauri commands.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kadr_engine::RendererPreference;
use kadr_media::{FfmpegBackend, MediaBackend};

use crate::beat_jobs::BeatAnalyses;
use crate::claude_link::ClaudeToolbox;
use crate::command_error::{CommandError, CommandResult};
use crate::export_job::ExportJobs;
use crate::loudness_jobs::LoudnessMeasures;
use crate::media_workers::{PreviewWorker, ThumbnailWorker};
use crate::open_project::OpenProject;
use crate::playback_sound::PlaybackSound;
use crate::proxy_jobs::{ProxyJobs, ProxyStatusSender};
use crate::silence_search::SilenceSearches;
use crate::sound_search::SoundSearch;
use crate::speech_jobs::Transcriptions;
use crate::stabilization_job::StabilizationJobs;
use crate::tracking_job::TrackingJobs;
use crate::waveforms::Waveforms;
use crate::window_closing::WindowClosing;

/// The app's state, managed by Tauri.
pub struct AppState {
    /// Reads and writes media files.
    pub backend: Arc<dyn MediaBackend>,
    /// The project being edited, if any.
    pub open_project: Mutex<Option<OpenProject>>,
    /// Renders preview frames on its own thread.
    pub preview: PreviewWorker,
    /// Makes thumbnails on its own thread.
    pub thumbnails: ThumbnailWorker,
    /// Mixes playback sound, keeping decoded clips.
    pub timeline_sound: Arc<PlaybackSound>,
    /// Encoded waveforms, by file.
    pub waveforms: Arc<Waveforms>,
    /// Where the recent-projects list lives.
    pub configuration_folder: PathBuf,
    /// Where new projects are created (`Documents/Kadr`).
    pub projects_folder: PathBuf,
    /// The export running in the background, and the files exports wrote.
    pub exports: ExportJobs,
    /// The region being followed for a blur, if any.
    pub tracking: TrackingJobs,
    /// The clip whose camera motion is being measured, if any.
    pub stabilization: StabilizationJobs,
    /// The silence dialog's searches, so a newer one stops an older one.
    pub silence_searches: SilenceSearches,
    /// The automatic-subtitles dialog's transcriptions, so a newer one stops
    /// an older one.
    pub transcriptions: Transcriptions,
    /// The inspectors' loudness measures, so a newer one stops an older one.
    pub loudness_measures: LoudnessMeasures,
    /// The Sound inspector's beat detections, so a newer one stops an older
    /// one.
    pub beat_analyses: BeatAnalyses,
    /// Music and sound effects looked for on the internet, and those being
    /// added to the open project (decision record 0156).
    pub sound_search: Arc<SoundSearch>,
    /// Runs Claude's tool calls on the open project (decision record 0030).
    pub claude: ClaudeToolbox,
    /// Proxies of heavy videos, made in the background (decision record 0055).
    pub proxies: ProxyJobs,
    /// Whether the window waits for a save to close (decision record 0076).
    pub window_closing: WindowClosing,
}

impl AppState {
    /// Starts the media backend and the worker threads; the preview draws on
    /// the GPU when there is one. Proxies go in `proxy_cache_folder`; their
    /// states are sent through `send_proxy_status`. What the sound sites answer
    /// is kept in `sound_search_cache_folder`.
    ///
    /// # Errors
    ///
    /// When FFmpeg cannot be initialised or a thread cannot start.
    pub fn new(
        configuration_folder: PathBuf,
        projects_folder: PathBuf,
        proxy_cache_folder: PathBuf,
        sound_search_cache_folder: &Path,
        send_proxy_status: ProxyStatusSender,
    ) -> CommandResult<Self> {
        Self::with_preview_renderer(
            configuration_folder,
            projects_folder,
            proxy_cache_folder,
            SoundSearch::new(sound_search_cache_folder),
            send_proxy_status,
            RendererPreference::GpuIfAvailable,
        )
    }

    /// The state of a test, in `folder`, with no project open. Its preview draws
    /// on the CPU: tests draw no frame, and a GPU opened for nothing slowed
    /// them down and crashed their program on CI's Linux (CLAUDE.md, "Pitfalls").
    #[cfg(test)]
    pub fn for_tests(folder: &Path) -> Self {
        let state = Self::with_preview_renderer(
            folder.join("configuration"),
            folder.join("projects"),
            folder.join("proxies"),
            SoundSearch::on_local_server(&folder.join("sounds"), 0),
            Box::new(|_| {}),
            RendererPreference::CpuOnly,
        );
        state.unwrap_or_else(|error| panic!("the app's state could not start: {error:?}"))
    }

    fn with_preview_renderer(
        configuration_folder: PathBuf,
        projects_folder: PathBuf,
        proxy_cache_folder: PathBuf,
        sound_search: SoundSearch,
        send_proxy_status: ProxyStatusSender,
        preview_renderer: RendererPreference,
    ) -> CommandResult<Self> {
        let backend: Arc<dyn MediaBackend> =
            Arc::new(FfmpegBackend::new().map_err(CommandError::internal)?);
        let proxies = ProxyJobs::start(
            Arc::clone(&backend),
            &configuration_folder,
            proxy_cache_folder,
            send_proxy_status,
        )
        .map_err(CommandError::internal)?;
        Ok(Self {
            preview: PreviewWorker::start(
                Arc::clone(&backend),
                proxies.ready_proxies(),
                preview_renderer,
            )
            .map_err(CommandError::internal)?,
            thumbnails: ThumbnailWorker::start(Arc::clone(&backend), proxies.ready_proxies())
                .map_err(CommandError::internal)?,
            claude: ClaudeToolbox::new(Arc::clone(&backend)),
            backend,
            open_project: Mutex::new(None),
            timeline_sound: Arc::new(PlaybackSound::new()),
            waveforms: Arc::default(),
            configuration_folder,
            projects_folder,
            exports: ExportJobs::default(),
            tracking: TrackingJobs::default(),
            stabilization: StabilizationJobs::default(),
            silence_searches: SilenceSearches::default(),
            transcriptions: Transcriptions::default(),
            loudness_measures: LoudnessMeasures::default(),
            beat_analyses: BeatAnalyses::default(),
            sound_search: Arc::new(sound_search),
            proxies,
            window_closing: WindowClosing::default(),
        })
    }

    /// Stops the background analyses of the open project (the blur's, the
    /// stabilisation's, the automatic subtitles' transcription, the
    /// loudness measure, the beat detection and the sounds being added), which
    /// is being closed or replaced, by the user or by Claude: their results
    /// could not be added to it any more, and the next project's clip or track
    /// of the same id is another one. A new kind of analysis running on the
    /// open project is stopped here too.
    pub fn stop_analyses_of_open_project(&self) {
        self.tracking.cancel();
        self.stabilization.cancel();
        self.transcriptions.stop_all();
        self.loudness_measures.stop_all();
        self.beat_analyses.stop_all();
        self.sound_search.stop_all_additions();
    }

    /// Looks for videos of the open project that need a proxy (after opening a
    /// project or importing media, by the user or by Claude).
    pub fn notice_media_of_open_project(&self) {
        let project = self.lock_open_project().as_ref().map(OpenProject::snapshot);
        if let Some(project) = project {
            self.proxies.notice_media_of(&project);
        }
    }

    /// The open project slot. A panic while it was held cannot leave a half-applied
    /// edit (edits are all or nothing), so a poisoned lock is simply taken over.
    pub fn lock_open_project(&self) -> MutexGuard<'_, Option<OpenProject>> {
        self.open_project
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `action` on the open project.
    ///
    /// # Errors
    ///
    /// When no project is open, or `action` fails.
    pub fn with_open_project<Output>(
        &self,
        action: impl FnOnce(&mut OpenProject) -> CommandResult<Output>,
    ) -> CommandResult<Output> {
        let mut slot = self.lock_open_project();
        let open_project = slot.as_mut().ok_or_else(CommandError::no_project_open)?;
        action(open_project)
    }
}

pub use kadr_app_backend::lock_shared;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_the_project_stops_its_transcription() {
        let folder = tempfile::tempdir().unwrap();
        let state = AppState::for_tests(folder.path());
        // The automatic-subtitles dialog transcribes the open project, then
        // Claude opens another one (or the user closes it): the cues found
        // could not be added to it, and its track of the same id is another.
        let ticket = state.transcriptions.start_new();
        state.stop_analyses_of_open_project();
        assert!(!ticket.is_still_wanted(), "the transcription goes on");
    }
}
