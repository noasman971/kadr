//! What the app's commands share: its folders, the preview, thumbnail and
//! proxy threads, the media backend, the project being edited, its sound, its
//! transcriptions, the blur tool's analysis, the stabilisation's and the Sound
//! sheet's.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use kadr_app_backend::beat_jobs::BeatAnalyses;
use kadr_app_backend::loudness_jobs::LoudnessMeasures;
use kadr_app_backend::media_workers::ThumbnailWorker;
use kadr_app_backend::playback_sound::PlaybackSound;
use kadr_app_backend::silence_search::SilenceSearches;
use kadr_app_backend::speech_jobs::Transcriptions;
use kadr_app_backend::stabilization_job::StabilizationJobs;
use kadr_app_backend::tracking_job::TrackingJobs;
use kadr_app_backend::waveforms::Waveforms;
use kadr_engine::MediaBackend;

use crate::app_folders::AppFolders;
use crate::editor::Editor;
use crate::export_follow::{ExportFollower, GalleryMoves};
use crate::preview_engine::PreviewEngine;
use crate::proxy_maker::ProxyMaker;
use crate::trial_folder::TrialFolder;

/// The app's shared state, managed by Tauri.
pub struct MobileState {
    /// Where projects, their videos and exports are.
    pub folders: AppFolders,
    /// Where the trial's videos, measurement requests and reports are.
    pub trial: TrialFolder,
    /// The thread making preview frames.
    pub engine: PreviewEngine,
    /// The thread making the proxies the preview reads.
    pub proxies: ProxyMaker,
    /// Reads videos (probing, opening projects) and writes exports; the
    /// preview thread has its own.
    pub backend: Arc<dyn MediaBackend>,
    /// The project being edited and the export slot.
    pub editor: Arc<Editor>,
    /// How the last export stands, for a page that starts in the middle of it.
    pub export_follower: ExportFollower,
    /// The exports moved into the phone's gallery.
    pub gallery_moves: GalleryMoves,
    /// The exports an earlier run of the app finished without moving them into
    /// the gallery; taken by the first page that asks.
    pub waiting_exports: Mutex<Vec<PathBuf>>,
    /// Mixes the project's sound while it plays (decision 0049).
    pub sound: Arc<PlaybackSound>,
    /// The thread making the touch timeline's thumbnails (decision 0049), from
    /// the videos' proxies once made; the desktop's.
    pub thumbnails: ThumbnailWorker,
    /// The waveforms drawn on the timeline's sound lanes.
    pub waveforms: Arc<Waveforms>,
    /// The automatic subtitles' transcriptions (decision 0125): opening,
    /// creating or closing a project stops the running one.
    pub transcriptions: Transcriptions,
    /// The blur tool's analysis (decision 0140): opening, creating or closing
    /// a project stops the running one.
    pub tracking: TrackingJobs,
    /// The picture tool's stabilisation (phase 9n): opening, creating or
    /// closing a project stops the running one.
    pub stabilization: StabilizationJobs,
    /// The Sound sheet's loudness measure (decision 0142): opening, creating
    /// or closing a project stops the running one.
    pub loudness_measures: LoudnessMeasures,
    /// The Sound sheet's search for a clip's silences (decision 0143).
    pub silence_searches: SilenceSearches,
    /// The Sound sheet's search for a clip's beats (decision 0143).
    pub beat_analyses: BeatAnalyses,
}

impl MobileState {
    /// Stops the analyses of the project left (a transcription, the blur
    /// tool's tracking, a stabilisation, the Sound sheet's analyses) and drops
    /// its timeline's thumbnails still waiting, which would hold the decoders
    /// back from the next project's. Call it
    /// **after** replacing or closing the project: an analysis starting in
    /// between would otherwise see the old opening and run on.
    pub fn stop_analyses_of_project_left(&self) {
        self.transcriptions.stop_all();
        self.tracking.cancel();
        self.stabilization.cancel();
        self.loudness_measures.stop_all();
        self.silence_searches.stop_all();
        self.beat_analyses.stop_all();
        self.thumbnails.forget_timeline_thumbnails();
    }
}
