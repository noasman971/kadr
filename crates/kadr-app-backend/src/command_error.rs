//! Errors sent to the front end.
//!
//! Each error carries a stable **code** the front end translates into a human
//! sentence (in French or English), and the engine's own **details** in English,
//! shown under it and copied with *Copy the details*.

use serde::Serialize;

/// What went wrong, in terms the interface can explain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    /// A command needs an open project and none is open.
    NoProjectOpen,
    /// A project file could not be read or is not a valid project.
    ProjectFileUnreadable,
    /// The project could not be written to disk.
    ProjectFileNotSaved,
    /// A project with this name already exists where it would be created.
    ProjectNameTaken,
    /// A change was made on a project the window no longer shows (Claude
    /// opened another one meanwhile): nothing was changed.
    ProjectChanged,
    /// A media file is not a video, picture or sound Kadr can read.
    MediaUnreadable,
    /// A chosen file could not be copied: there is no space left for it.
    StorageFull,
    /// A colour LUT file cannot be read, or is not a `.cube` table Kadr reads.
    LutUnreadable,
    /// A subtitle file cannot be read, or is not an `.srt` file Kadr reads.
    SubtitlesUnreadable,
    /// A subtitle file could not be written.
    SubtitlesNotSaved,
    /// The speech recognition model is not on this computer, and the user has
    /// not agreed to download it.
    SpeechModelMissing,
    /// The speech recognition model could not be downloaded.
    SpeechModelNotDownloaded,
    /// Another download of the speech recognition model is running (for
    /// Claude, or in another Kadr program): it writes the file this one would
    /// continue.
    SpeechModelBeingDownloaded,
    /// The speech could not be recognised.
    TranscriptionFailed,
    /// Clips with sound were moved, cut, trimmed, added, removed or given
    /// another speed, or a track holding some was muted or unmuted, while the
    /// speech was being recognised: the cues found would be at the wrong times.
    TimelineChangedWhileTranscribing,
    /// The engine refused an edit (overlap, out of range…).
    EditRefused,
    /// There is nothing to undo.
    NothingToUndo,
    /// The step to undo (Claude's, from its notice) is no longer the last one.
    UndoStepNotLast,
    /// There is nothing to redo.
    NothingToRedo,
    /// A preview frame, thumbnail or sound could not be produced.
    PreviewFailed,
    /// A newer request replaced this one before it was handled.
    Superseded,
    /// The export failed.
    ExportFailed,
    /// The export was cancelled.
    ExportCancelled,
    /// An export is already running.
    ExportAlreadyRunning,
    /// The export file exists and the user has not agreed to replace it.
    ExportFileExists,
    /// The export size has another shape than the project (change the project first).
    ExportOtherShape,
    /// This computer cannot write the format asked for (HEVC without an
    /// encoder, MP3 without LAME).
    ExportFormatUnavailable,
    /// The sound alone was asked for, but nothing in the timeline is heard.
    ExportNoSound,
    /// The settings are outside what the format takes (a GIF too long…).
    ExportInvalidSettings,
    /// The box drawn to blur is too small to follow.
    BlurRegionTooSmall,
    /// The box drawn to blur is outside the video's picture.
    BlurRegionOutsidePicture,
    /// The box drawn to blur (or its surroundings) has no detail to follow.
    BlurRegionWithoutDetail,
    /// The clip cannot be blurred there: not a video, or not on screen at that time.
    BlurClipNotShown,
    /// A region is already being followed.
    TrackingAlreadyRunning,
    /// Following the region failed.
    TrackingFailed,
    /// The project was closed while the region was being followed.
    TrackingProjectClosed,
    /// While the region was being followed, the clip was cut or trimmed, its
    /// video described again, or it came to show more of its video under the
    /// transitions of the clips touching it than was analysed (the transition
    /// at the cut after it added or made longer, say): nothing was added. A
    /// transition removed or shortened at its edges shows less and is accepted,
    /// and so is one added at the clip's own start, which shows the clip before
    /// it.
    TrackingClipChanged,
    /// The clip cannot be stabilised: not a video on a video track.
    StabilizationClipUnsuitable,
    /// A clip is already being analysed for stabilisation.
    StabilizationAlreadyRunning,
    /// Measuring the camera's motion failed.
    StabilizationFailed,
    /// The project was closed while the camera's motion was being measured.
    StabilizationProjectClosed,
    /// The clip was cut or trimmed, or its video described again, while the
    /// camera's motion was being measured: nothing was added.
    StabilizationClipChanged,
    /// A clip's loudness could not be measured: its sound could not be read.
    LoudnessMeasureFailed,
    /// A clip was changed (or removed) while its loudness was measured:
    /// nothing was changed, measure again.
    LoudnessClipChanged,
    /// A clip's beats could not be found: its sound could not be read.
    BeatDetectionFailed,
    /// A clip was removed, or now plays another file, while its beats were
    /// being found: they were not kept, detect them again.
    BeatClipChanged,
    /// The device has no connection: sounds cannot be looked for or fetched.
    SoundSearchOffline,
    /// A site of sounds is busy, or does not answer.
    SoundSourceBusy,
    /// A sound's download was cut in the middle: asking again goes on from
    /// where it stopped.
    SoundDownloadStopped,
    /// A sound found cannot be used: its file is gone, is not a sound Kadr
    /// reads, or is too large or too long.
    SoundRefused,
    /// A link is not a YouTube video's.
    VideoLinkRefused,
    /// The programs that read a video's link are not there, and the user was not
    /// asked yet.
    VideoToolMissing,
    /// The programs that read a video's link could not be put in place or
    /// started: not the ones announced, blocked, or none for this computer.
    VideoToolRefused,
    /// A video could not be read, and yt-dlp was downloaded a while ago: its
    /// latest version may read it.
    VideoToolOutdated,
    /// A video could not be read, and there is no newer version to read it with:
    /// yt-dlp's latest on a computer, the app's own library on a phone.
    VideoNotRead,
    /// A video is private, deleted, or limited to some ages or countries.
    VideoUnavailable,
    /// A video is a live, or has not started.
    VideoIsLive,
    /// A video lasts more than two hours.
    VideoTooLong,
    /// A folder chosen for Claude is not a folder.
    ClaudeFolderUnusable,
    /// The folders allowed to Claude could not be saved.
    ClaudeSettingsNotSaved,
    /// `kadr-mcp` is not next to the app.
    KadrMcpMissing,
    /// Claude Desktop's configuration is not valid JSON: Kadr leaves it alone.
    ClaudeConfigUnreadable,
    /// Claude Desktop's configuration could not be written.
    ClaudeConfigNotSaved,
    /// A title style cannot be saved under this name (empty, too long, or a
    /// built-in style's), or with this look.
    TitleStyleRefused,
    /// No title style has this name (deleted meanwhile, by Claude or in another
    /// window).
    TitleStyleNotFound,
    /// The saved title styles could not be read or written.
    TitleStylesUnusable,
    /// Something that should not happen; the details say what.
    Internal,
}

/// An error answered by a Tauri command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[error("{details}")]
pub struct CommandError {
    /// What went wrong, for the interface to explain.
    pub code: ErrorCode,
    /// The engine's explanation, in English.
    pub details: String,
    /// The file concerned, when there is one (its name only, for messages).
    pub file_name: Option<String>,
}

impl CommandError {
    /// An error with its details.
    pub fn new(code: ErrorCode, details: impl ToString) -> Self {
        Self {
            code,
            details: details.to_string(),
            file_name: None,
        }
    }

    /// The same error, naming the file it is about.
    pub fn about_file(mut self, file_path: &std::path::Path) -> Self {
        self.file_name = file_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        self
    }

    /// No project is open.
    pub fn no_project_open() -> Self {
        Self::new(ErrorCode::NoProjectOpen, "no project is open")
    }

    /// An unexpected failure.
    pub fn internal(details: impl ToString) -> Self {
        Self::new(ErrorCode::Internal, details)
    }
}

impl From<kadr_core::error::EditError> for CommandError {
    fn from(error: kadr_core::error::EditError) -> Self {
        use kadr_core::error::EditError;
        let code = match error {
            EditError::NothingToUndo => ErrorCode::NothingToUndo,
            EditError::NothingToRedo => ErrorCode::NothingToRedo,
            EditError::InternalInconsistency { .. } => ErrorCode::Internal,
            _ => ErrorCode::EditRefused,
        };
        Self::new(code, error)
    }
}

impl From<kadr_engine::RegionTrackingError> for CommandError {
    fn from(error: kadr_engine::RegionTrackingError) -> Self {
        use kadr_engine::RegionTrackingError;
        let code = match &error {
            RegionTrackingError::Edit(edit_error) => {
                return Self::from(edit_error.clone());
            }
            RegionTrackingError::SelectionTooSmall { .. } => ErrorCode::BlurRegionTooSmall,
            RegionTrackingError::SelectionOutsidePicture { .. } => {
                ErrorCode::BlurRegionOutsidePicture
            }
            RegionTrackingError::SelectionWithoutTexture
            | RegionTrackingError::SelectionWithoutDetail => ErrorCode::BlurRegionWithoutDetail,
            RegionTrackingError::NotAVideoClip { .. }
            | RegionTrackingError::NotATrackedBlur { .. }
            | RegionTrackingError::TimeOutsideClip { .. } => ErrorCode::BlurClipNotShown,
            _ => ErrorCode::TrackingFailed,
        };
        Self::new(code, error)
    }
}

impl From<kadr_engine::StabilizationError> for CommandError {
    fn from(error: kadr_engine::StabilizationError) -> Self {
        use kadr_engine::StabilizationError;
        let code = match &error {
            StabilizationError::Edit(edit_error) => {
                return Self::from(edit_error.clone());
            }
            StabilizationError::NotAVideoClip { .. } => ErrorCode::StabilizationClipUnsuitable,
            _ => ErrorCode::StabilizationFailed,
        };
        Self::new(code, error)
    }
}

/// The result of a Tauri command.
pub type CommandResult<Output> = Result<Output, CommandError>;
