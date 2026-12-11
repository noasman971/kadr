//! What the app's commands share: its folders, the preview and proxy threads,
//! the media backend, the project being edited and its sound.

use std::sync::Arc;

use kadr_app_backend::playback_sound::PlaybackSound;
use kadr_engine::MediaBackend;

use crate::app_folders::AppFolders;
use crate::editor::Editor;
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
    /// Mixes the project's sound while it plays (decision 0049).
    pub sound: Arc<PlaybackSound>,
}
