//! The sound of a YouTube video whose link was given, turned into MP3 and added
//! to the project (decision record 0161).
//!
//! It is added as a sound found on the internet is ([`crate::sound_search`]):
//! started with the project held, fetched with it let go, and landed only if the
//! same opening is still there. What differs is in between: a `VideoSource`
//! fetches the sound, and Kadr turns it into MP3. The file goes beside the
//! project, with its credit; the same link asked again finds it there.
//!
//! The source is yt-dlp on a computer, once the user agreed to its download. A
//! phone cannot run it: its app reads the video's page itself, and gives its
//! reader to [`SoundSearch::with_video_pages`] (decision record 0162).

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

use kadr_core::time::TimeSpan;
use kadr_engine::sound_conversion::{SoundConversionError, convert_sound_to_mp3};
use kadr_media::{MediaBackend, MediaError};
use kadr_sounds::{
    LONGEST_VIDEO, ReceivedVideoSound, SoundCredit, SoundFetchError, VideoPages, VideoSoundStep,
};
#[cfg(not(target_os = "android"))]
use kadr_sounds::{SoundProgress, VideoTool};
/// What an app that reads the videos' pages itself needs
/// ([`SoundSearch::with_video_pages`]).
pub use kadr_sounds::{
    USER_AGENT as VIDEO_PAGE_USER_AGENT, VideoLink, VideoPage, VideoPageReader, VideoPageSound,
    VideoSoundError,
};
use serde::{Deserialize, Serialize};

use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::editing::FoundSoundLength;
use crate::open_project::OpenProject;
use crate::sound_files::credit_beside;
use crate::sound_search::{FetchedSound, SoundLanding, SoundSearch, describe, fetch_error};

/// Folder of the programs that read a link, inside the cache folder.
#[cfg(not(target_os = "android"))]
const VIDEO_TOOL_FOLDER_NAME: &str = "video-tool";
/// Folder of the sounds being fetched, inside the cache folder: each has its own
/// in it, removed at the end.
const WORK_FOLDER_NAME: &str = "video-sounds";
/// The name of the MP3 file in it.
const MP3_FILE_NAME: &str = "converted.mp3";
/// What a Kadr that was killed left is removed after this long.
const ABANDONED_AFTER: Duration = Duration::from_secs(24 * 3600);
/// The end of a sound may go a little past its video's.
const LONGEST_VIDEO_SOUND: TimeSpan = TimeSpan::from_whole_seconds(LONGEST_VIDEO.as_secs() + 60);
/// A yt-dlp older than this may no longer know YouTube's pages: its latest
/// version is worth a try. A younger one is about the latest.
#[cfg(not(target_os = "android"))]
const TOOL_WORTH_UPDATING_AFTER: Duration = Duration::from_secs(24 * 3600);
/// How many times a folder is removed again: Windows keeps it for a moment after
/// the program that stood in it was stopped.
const MOST_REMOVALS: u32 = 20;
const TIME_BETWEEN_REMOVALS: Duration = Duration::from_millis(50);

/// What a link leads to, for the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoLinkView {
    /// The id its sound has, to stop its addition.
    pub sound_id: String,
    /// About how many bytes must be downloaded first, once: the programs that
    /// read a link. `None` when they are there or when the app needs none, zero
    /// when none exists for this computer (the download then says so).
    pub tool_download_bytes: Option<u64>,
}

/// What may be done to the programs that read a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VideoToolChoice {
    /// Nothing: they are there, or the page must ask.
    AsItIs,
    /// Download them if they are not there: the user agreed.
    MayDownload,
    /// Take yt-dlp's latest version: the user asked for it.
    Update,
}

/// A video whose sound the page asks to add.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddVideoSoundRequest {
    /// What was pasted.
    pub link: String,
    /// Where its sound starts on the timeline.
    pub start_ticks: u64,
    /// The opening of the project the page shows.
    pub opening_identity: u64,
    /// What may be done to the programs that read a link.
    pub tool: VideoToolChoice,
}

/// How far the addition of a video's sound is, for the page.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum VideoSoundProgress {
    /// The programs that read a link are being downloaded.
    DownloadingTool {
        /// Bytes received.
        received_bytes: u64,
        /// How many there are, when it is known.
        total_bytes: Option<u64>,
    },
    /// The link is being read: a few seconds.
    ReadingLink,
    /// What the video is.
    Found {
        /// Its title.
        title: String,
        /// Whether its licence allows its use, if its author is credited. Any
        /// other video may not be used without its author's agreement.
        needs_credit: bool,
    },
    /// Its sound is being received.
    Downloading {
        /// Bytes received.
        received_bytes: u64,
        /// How many there are, when YouTube says.
        total_bytes: Option<u64>,
    },
    /// Its sound is being turned into MP3.
    Converting {
        /// 0 to 1.
        fraction: f64,
    },
}

/// A video's sound being added to the project of one opening. While it lives,
/// the same video cannot be added a second time.
pub struct VideoSoundAddition {
    link: VideoLink,
    tool: VideoToolChoice,
    landing: SoundLanding,
}

impl VideoSoundAddition {
    /// Where the sound goes.
    pub fn landing(&self) -> &SoundLanding {
        &self.landing
    }
}

/// What reads the link of a video and fetches its sound.
pub(crate) enum VideoSource {
    /// yt-dlp, which the user agrees to download first.
    #[cfg(not(target_os = "android"))]
    Tool(VideoTool),
    /// The app itself, with a library it holds.
    Pages(VideoPages),
}

impl VideoSource {
    /// yt-dlp on a computer. Nothing on a phone, until its app says how it reads
    /// a page.
    pub(crate) fn of_this_platform(cache_folder: &Path) -> Option<Self> {
        #[cfg(not(target_os = "android"))]
        {
            let folder = cache_folder.join(VIDEO_TOOL_FOLDER_NAME);
            Some(Self::Tool(VideoTool::new(folder)))
        }
        #[cfg(target_os = "android")]
        {
            let _ = cache_folder;
            None
        }
    }

    /// The same, downloaded from a server of this computer, for tests.
    pub(crate) fn on_local_server(cache_folder: &Path, port: u16) -> Option<Self> {
        #[cfg(not(target_os = "android"))]
        {
            let folder = cache_folder.join(VIDEO_TOOL_FOLDER_NAME);
            Some(Self::Tool(VideoTool::on_local_server(folder, port)))
        }
        #[cfg(target_os = "android")]
        {
            let _ = (cache_folder, port);
            None
        }
    }

    /// See [`VideoLinkView::tool_download_bytes`].
    fn download_bytes(&self) -> Option<u64> {
        match self {
            #[cfg(not(target_os = "android"))]
            Self::Tool(tool) if !tool.is_installed() => {
                Some(tool.download_size_in_bytes().unwrap_or(0))
            }
            #[cfg(not(target_os = "android"))]
            Self::Tool(_) => None,
            Self::Pages(_) => None,
        }
    }

    /// Downloads the programs that read a link, or yt-dlp's latest version, as
    /// far as the user agreed.
    fn prepare(
        &self,
        choice: VideoToolChoice,
        wanted: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(VideoSoundProgress),
    ) -> CommandResult<()> {
        match self {
            #[cfg(not(target_os = "android"))]
            Self::Tool(tool) => prepare_video_tool(tool, choice, wanted, on_progress),
            Self::Pages(_) => {
                let _ = (choice, wanted, on_progress);
                Ok(())
            }
        }
    }

    fn fetch_sound(
        &self,
        link: &VideoLink,
        folder: &Path,
        wanted: &dyn Fn() -> bool,
        on_step: &mut dyn FnMut(VideoSoundStep),
    ) -> CommandResult<ReceivedVideoSound> {
        match self {
            #[cfg(not(target_os = "android"))]
            Self::Tool(tool) => tool.fetch_sound(link, folder, wanted, on_step),
            Self::Pages(pages) => pages.fetch_sound(link, folder, wanted, on_step),
        }
        .map_err(|error| self.video_error(error))
    }

    fn video_error(&self, error: VideoSoundError) -> CommandError {
        let code = match error {
            VideoSoundError::Offline(_) => ErrorCode::SoundSearchOffline,
            VideoSoundError::Busy(_) => ErrorCode::SoundSourceBusy,
            VideoSoundError::Unavailable(_) => ErrorCode::VideoUnavailable,
            VideoSoundError::Live => ErrorCode::VideoIsLive,
            VideoSoundError::TooLong => ErrorCode::VideoTooLong,
            VideoSoundError::NotUnderstood(_) if self.is_worth_updating() => {
                ErrorCode::VideoToolOutdated
            }
            VideoSoundError::NotUnderstood(_) => ErrorCode::VideoNotRead,
            VideoSoundError::ProgramRefused(_) => ErrorCode::VideoToolRefused,
            VideoSoundError::Stopped => ErrorCode::Superseded,
            VideoSoundError::File(error) => return fetch_error(SoundFetchError::File(error)),
        };
        CommandError::new(code, error)
    }

    /// Whether a later version of what reads the links may do better.
    fn is_worth_updating(&self) -> bool {
        match self {
            #[cfg(not(target_os = "android"))]
            Self::Tool(tool) => tool.age().unwrap_or_default() > TOOL_WORTH_UPDATING_AFTER,
            // It comes with the app.
            Self::Pages(_) => false,
        }
    }
}

#[cfg(not(target_os = "android"))]
fn prepare_video_tool(
    tool: &VideoTool,
    choice: VideoToolChoice,
    wanted: &dyn Fn() -> bool,
    on_progress: &mut dyn FnMut(VideoSoundProgress),
) -> CommandResult<()> {
    let mut on_progress = |progress: SoundProgress| {
        on_progress(VideoSoundProgress::DownloadingTool {
            received_bytes: progress.received_bytes,
            total_bytes: progress.total_bytes,
        });
    };
    let done = match choice {
        VideoToolChoice::AsItIs if tool.is_installed() => Ok(()),
        VideoToolChoice::AsItIs => {
            return Err(CommandError::new(
                ErrorCode::VideoToolMissing,
                "yt-dlp is not there: the user must agree to its download first",
            ));
        }
        VideoToolChoice::MayDownload => tool.install(wanted, &mut on_progress),
        VideoToolChoice::Update => tool.update(wanted, &mut on_progress),
    };
    done.map_err(|error| match error {
        SoundFetchError::Refused(details) => {
            CommandError::new(ErrorCode::VideoToolRefused, details)
        }
        // An antivirus refuses the file, or takes it away.
        SoundFetchError::File(error) if error.kind() != ErrorKind::StorageFull => {
            CommandError::new(ErrorCode::VideoToolRefused, error)
        }
        error => fetch_error(error),
    })
}

impl SoundSearch {
    /// Has `reader` read the videos' pages, for an app that holds a library for
    /// it: no program is downloaded then.
    #[must_use]
    pub fn with_video_pages(mut self, reader: Arc<dyn VideoPageReader>) -> Self {
        self.video_source = Some(VideoSource::Pages(VideoPages::new(reader)));
        self
    }

    /// What the link in `text` leads to, `None` when it is not a YouTube
    /// video's, or when nothing here can read one. Asks nothing on the internet.
    pub fn read_video_link(&self, text: &str) -> Option<VideoLinkView> {
        let source = self.video_source.as_ref()?;
        let link = VideoLink::read(text)?;
        Some(VideoLinkView {
            sound_id: link.sound_id(),
            tool_download_bytes: source.download_bytes(),
        })
    }

    /// Starts adding a video's sound to `open_project`; its file will go into
    /// `sounds_folder`. Call it **with the project held**, as
    /// [`Self::start_adding`].
    ///
    /// # Errors
    ///
    /// For a link that is not a video's ([`ErrorCode::VideoLinkRefused`]), when
    /// another opening is open now ([`ErrorCode::ProjectChanged`]), or when the
    /// video is being added already ([`ErrorCode::Superseded`]).
    pub fn start_adding_video(
        &self,
        open_project: &OpenProject,
        request: &AddVideoSoundRequest,
        sounds_folder: PathBuf,
    ) -> CommandResult<VideoSoundAddition> {
        let link = VideoLink::read(&request.link).ok_or_else(|| {
            CommandError::new(
                ErrorCode::VideoLinkRefused,
                "this is not the link of a YouTube video",
            )
        })?;
        let landing = SoundLanding::start(
            &self.additions,
            open_project,
            &link.sound_id(),
            request.start_ticks,
            request.opening_identity,
            sounds_folder,
        )?;
        Ok(VideoSoundAddition {
            link,
            tool: request.tool,
            landing,
        })
    }

    /// Puts the video's sound in its folder as an MP3 file, fetched unless it is
    /// there already. Do it with the project let go: it takes as long as the
    /// connection does.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::VideoToolMissing`] when the user must agree to a download
    /// first; when YouTube does not give the video, or gives one that Kadr
    /// refuses; when it cannot be turned into MP3 or written; and
    /// [`ErrorCode::Superseded`] when it was stopped. No file is left then.
    pub fn fetch_video_sound(
        &self,
        addition: &VideoSoundAddition,
        backend: &dyn MediaBackend,
        mut on_progress: impl FnMut(VideoSoundProgress),
    ) -> CommandResult<FetchedSound> {
        if let Some(fetched) = sound_already_there(addition, backend, &mut on_progress) {
            return Ok(fetched);
        }
        let landing = &addition.landing;
        let wanted = || landing.is_still_wanted();
        let source = self.video_source.as_ref().ok_or_else(|| {
            CommandError::new(ErrorCode::VideoNotRead, "nothing here reads a video's page")
        })?;
        source.prepare(addition.tool, &wanted, &mut on_progress)?;
        on_progress(VideoSoundProgress::ReadingLink);
        let folder = WorkFolder::new(&self.cache_folder.join(WORK_FOLDER_NAME));
        let received = source.fetch_sound(&addition.link, &folder.0, &wanted, &mut |step| {
            on_progress(progress_of(step, &addition.link));
        })?;
        on_progress(VideoSoundProgress::Converting { fraction: 0.0 });
        let mp3 = folder.0.join(MP3_FILE_NAME);
        convert_sound_to_mp3(backend, &received.file, &mp3, &wanted, &mut |fraction| {
            on_progress(VideoSoundProgress::Converting { fraction });
        })
        .map_err(conversion_error)?;
        landing.keep_file(
            backend,
            &mp3,
            &received.sound,
            LONGEST_VIDEO_SOUND,
            FoundSoundLength::UntilTheVideoEnds,
        )
    }
}

/// The sound of `addition` when an earlier one left its file.
fn sound_already_there(
    addition: &VideoSoundAddition,
    backend: &dyn MediaBackend,
    on_progress: &mut dyn FnMut(VideoSoundProgress),
) -> Option<FetchedSound> {
    let sound_id = addition.link.sound_id();
    let path = addition.landing.file_already_there(&sound_id)?;
    let credit = credit_beside(&path)?;
    let display_name = format!("{} – {}", credit.title, credit.author);
    let description = describe(backend, &path, &display_name, LONGEST_VIDEO_SOUND).ok()?;
    on_progress(found(credit));
    Some(FetchedSound {
        description,
        length: FoundSoundLength::UntilTheVideoEnds,
        file_to_remove: None,
    })
}

fn progress_of(step: VideoSoundStep, link: &VideoLink) -> VideoSoundProgress {
    match step {
        VideoSoundStep::Found(facts) => {
            found(SoundCredit::of(&link.sound(&facts), SystemTime::now()))
        }
        VideoSoundStep::Received(progress) => VideoSoundProgress::Downloading {
            received_bytes: progress.received_bytes,
            total_bytes: progress.total_bytes,
        },
    }
}

fn found(credit: SoundCredit) -> VideoSoundProgress {
    VideoSoundProgress::Found {
        needs_credit: credit.is_required(),
        title: credit.title,
    }
}

fn conversion_error(error: SoundConversionError) -> CommandError {
    let code = match &error {
        // The sound is not to blame: the disk is full, for instance.
        SoundConversionError::Media(MediaError::EncodingFailed { .. }) => ErrorCode::Internal,
        SoundConversionError::NoSound | SoundConversionError::Media(_) => ErrorCode::SoundRefused,
        SoundConversionError::Mp3Unavailable { .. } => ErrorCode::ExportFormatUnavailable,
        SoundConversionError::Stopped => ErrorCode::Superseded,
    };
    CommandError::new(code, error)
}

/// A folder for one sound being fetched, removed when it is dropped.
struct WorkFolder(PathBuf);

impl WorkFolder {
    /// A folder of its own in `parent`, made when it is first written to.
    fn new(parent: &Path) -> Self {
        static LAST_NUMBER: AtomicU64 = AtomicU64::new(0);
        remove_abandoned(parent);
        let number = LAST_NUMBER.fetch_add(1, Ordering::Relaxed);
        let folder = Self(parent.join(format!("{}-{number}", std::process::id())));
        // A Kadr that was killed may have had the same number, and left the
        // sound of another video there.
        folder.remove();
        folder
    }

    fn remove(&self) {
        for _ in 0..MOST_REMOVALS {
            match fs::remove_dir_all(&self.0) {
                Err(error) if error.kind() != ErrorKind::NotFound => {
                    thread::sleep(TIME_BETWEEN_REMOVALS);
                }
                _ => return,
            }
        }
    }
}

impl Drop for WorkFolder {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Removes the folders that a Kadr stopped in the middle left in `parent`.
fn remove_abandoned(parent: &Path) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let is_abandoned = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|written| SystemTime::now().duration_since(written).ok())
            .is_some_and(|age| age > ABANDONED_AFTER);
        if is_abandoned {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
#[path = "../../kadr-sounds/tests/support/video_program.rs"]
mod video_program;

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::mpsc::Sender;

    use kadr_core::media_asset::{AudioFormat, MediaAssetDescription, MediaKind};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::Timestamp;
    use kadr_media::{
        AudioBuffer, AudioSegmentRequest, ExportCapabilities, ExportSink, ExportSinkSettings,
        MediaError, SoundExportSink, SoundExportSinkSettings, SoundFileFormat, VideoFrameSource,
    };
    use kadr_sounds::VideoTool;
    use tempfile::TempDir;

    use super::video_program::{Turn, VideoProgram};
    use super::*;
    use crate::editing::EditResponse;
    use crate::sound_search::local_server::{Answer, LocalServer};
    use crate::sound_search::{SoundWork, project_sound_credits};

    const LINK: &str = "https://youtu.be/aqz-KE-bpKQ";
    const SOUND_ID: &str = "youtube:aqz-KE-bpKQ";
    const FILE: &str = "Big Buck Bunny - Blender.mp3";

    /// Reads any file as 38 seconds of silence, and writes "MP3" files that say
    /// how many samples they were given.
    struct Silence;

    struct CountingSink {
        path: PathBuf,
        sample_count: usize,
    }

    impl SoundExportSink for CountingSink {
        fn encoder_name(&self) -> &str {
            "counting"
        }

        fn write_audio(&mut self, audio: &AudioBuffer) -> Result<(), MediaError> {
            self.sample_count += audio.samples_per_channel();
            Ok(())
        }

        fn finish(self: Box<Self>) -> Result<(), MediaError> {
            fs::write(&self.path, self.sample_count.to_string()).unwrap();
            Ok(())
        }
    }

    impl MediaBackend for Silence {
        fn probe(&self, path: &Path) -> Result<MediaAssetDescription, MediaError> {
            assert!(path.is_file(), "{} is not there", path.display());
            Ok(MediaAssetDescription {
                file_path: path.to_path_buf(),
                display_name: "from the file".to_string(),
                kind: MediaKind::Audio,
                duration: Some(TimeSpan::from_whole_seconds(38)),
                picture_size: None,
                frame_rate: None,
                audio_format: Some(AudioFormat {
                    sample_rate_in_hertz: 48_000,
                    channel_count: 2,
                }),
            })
        }

        fn open_video_source(&self, _: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            unreachable!("sounds only")
        }

        fn decode_audio_segment(
            &self,
            request: &AudioSegmentRequest,
        ) -> Result<AudioBuffer, MediaError> {
            Ok(AudioBuffer::silence(
                request.output_sample_rate_in_hertz,
                request.output_samples_per_channel,
            ))
        }

        fn create_export_sink(
            &self,
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            unreachable!("nothing is exported")
        }

        fn export_capabilities(&self) -> ExportCapabilities {
            ExportCapabilities {
                sound_file_formats: vec![SoundFileFormat::Mp3],
                ..ExportCapabilities::h264_only("none")
            }
        }

        fn create_sound_export_sink(
            &self,
            settings: &SoundExportSinkSettings,
        ) -> Result<Box<dyn SoundExportSink>, MediaError> {
            Ok(Box::new(CountingSink {
                path: settings.output_path.clone(),
                sample_count: 0,
            }))
        }
    }

    /// An empty project, and a program that stands in for yt-dlp.
    struct Scene {
        folder: TempDir,
        program: VideoProgram,
        sounds: SoundSearch,
        open_project: OpenProject,
    }

    impl Scene {
        fn new(turn: &Turn) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let programs = folder.path().join("programs");
            let program = VideoProgram::always(&programs, turn);
            let mut sounds = SoundSearch::on_local_server(&folder.path().join("cache"), 0);
            sounds.video_source = Some(VideoSource::Tool(VideoTool::stand_in(
                programs,
                program.path.clone(),
            )));
            let settings = ProjectSettings::landscape_1080p();
            let project_file = folder.path().join("Trip.kadr");
            Self {
                open_project: OpenProject::create(project_file, settings, false).unwrap(),
                folder,
                program,
                sounds,
            }
        }

        fn start(&self, link: &str) -> CommandResult<VideoSoundAddition> {
            let request = AddVideoSoundRequest {
                link: link.to_string(),
                start_ticks: Timestamp::from_whole_seconds(2).ticks(),
                opening_identity: self.open_project.identity(),
                tool: VideoToolChoice::AsItIs,
            };
            self.sounds
                .start_adding_video(&self.open_project, &request, self.sounds_folder())
        }

        fn add(&mut self) -> CommandResult<(EditResponse, Vec<VideoSoundProgress>)> {
            let addition = self.start(LINK)?;
            let mut steps = Vec::new();
            let fetched = self
                .sounds
                .fetch_video_sound(&addition, &Silence, |step| steps.push(step))?;
            let answer = fetched.add_to(&mut self.open_project, addition.landing())?;
            Ok((answer, steps))
        }

        fn sounds_folder(&self) -> PathBuf {
            self.folder.path().join("Trip - Sounds")
        }

        fn names_in(&self, folder: &Path) -> Vec<String> {
            let Ok(entries) = fs::read_dir(folder) else {
                return Vec::new();
            };
            let mut names: Vec<String> = entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        /// Checks that nothing is left of a sound that did not land.
        fn assert_nothing_left(&self) {
            assert_eq!(self.names_in(&self.sounds_folder()), [""; 0]);
            assert_eq!(self.names_in(&self.work_folder()), [""; 0]);
        }

        fn work_folder(&self) -> PathBuf {
            self.sounds.cache_folder.join(WORK_FOLDER_NAME)
        }
    }

    fn code_of<Output>(result: CommandResult<Output>) -> ErrorCode {
        result.err().expect("it should have failed").code
    }

    #[test]
    fn a_link_becomes_an_mp3_at_the_playhead_with_its_credit() {
        let mut scene = Scene::new(&Turn::gives("aac"));
        let (answer, steps) = scene.add().unwrap();
        assert_eq!(steps[0], VideoSoundProgress::ReadingLink);
        assert_eq!(
            steps[1],
            VideoSoundProgress::Found {
                title: "Big Buck Bunny".to_string(),
                needs_credit: true
            }
        );
        assert!(matches!(steps[2], VideoSoundProgress::Downloading { .. }));
        assert_eq!(
            steps.last(),
            Some(&VideoSoundProgress::Converting { fraction: 1.0 })
        );

        let project = scene.open_project.project();
        let (_, clip) = project
            .require_clip(answer.outcome.created_clip_ids[0])
            .unwrap();
        assert_eq!(clip.timeline_start, Timestamp::from_whole_seconds(2));
        let media = project.media_asset(clip.media_asset_id().unwrap()).unwrap();
        assert_eq!(media.description.display_name, "Big Buck Bunny – Blender");
        assert_eq!(
            media.description.file_path,
            scene.sounds_folder().join(FILE)
        );
        // All of it: 38 seconds at 48 kHz.
        let written = fs::read_to_string(&media.description.file_path).unwrap();
        assert_eq!(written, (38 * 48_000).to_string());
        assert_eq!(
            scene.names_in(&scene.sounds_folder()),
            [FILE.to_string(), format!("{FILE}.credit.json")]
        );
        assert_eq!(scene.names_in(&scene.work_folder()), [""; 0]);
        let credits = project_sound_credits(project);
        assert_eq!(credits.sound_count, 1);
        assert!(credits.text.unwrap().contains("CC BY 4.0"));
    }

    #[test]
    fn the_same_link_again_asks_nothing() {
        let mut scene = Scene::new(&Turn::gives("aac"));
        scene.add().unwrap();
        let (_, steps) = scene.add().unwrap();
        assert_eq!(steps.len(), 1, "only what the video is: {steps:?}");
        assert_eq!(scene.program.runs().len(), 1);
        assert_eq!(scene.open_project.project().media_assets().len(), 1);
    }

    #[test]
    fn a_video_under_youtube_s_own_licence_owes_no_credit() {
        let mut turn = Turn::gives("aac");
        turn.says = turn.says.replace(
            "\"Creative Commons Attribution license (reuse allowed)\"",
            "null",
        );
        let mut scene = Scene::new(&turn);
        let (_, steps) = scene.add().unwrap();
        assert!(matches!(
            steps[1],
            VideoSoundProgress::Found {
                needs_credit: false,
                ..
            }
        ));
        let credits = project_sound_credits(scene.open_project.project());
        assert_eq!(credits.sound_count, 0);
    }

    #[test]
    fn a_video_that_cannot_be_read_leaves_nothing() {
        for (error, code) in [
            ("Private video. Sign in", ErrorCode::VideoUnavailable),
            ("Premieres in 3 hours", ErrorCode::VideoIsLive),
            ("getaddrinfo failed", ErrorCode::SoundSearchOffline),
            (
                "Sign in to confirm you're not a bot",
                ErrorCode::SoundSourceBusy,
            ),
            ("Something new", ErrorCode::VideoNotRead),
        ] {
            let error = format!("ERROR: [youtube] aqz-KE-bpKQ: {error}");
            let mut scene = Scene::new(&Turn::fails_with(&error));
            assert_eq!(code_of(scene.add()), code, "{error}");
            scene.assert_nothing_left();
        }
    }

    #[test]
    fn what_a_killed_kadr_left_is_never_taken_for_the_sound_asked() {
        let parent = tempfile::tempdir().unwrap();
        // More than the other tests of this program make meanwhile.
        for number in 0..200 {
            let left = parent
                .path()
                .join(format!("{}-{number}", std::process::id()));
            fs::create_dir(&left).unwrap();
            fs::write(left.join("sound.m4a"), "another video").unwrap();
        }
        let folder = WorkFolder::new(parent.path());
        assert!(!folder.0.exists());
    }

    #[test]
    fn an_old_yt_dlp_is_said_to_be_so() {
        let mut scene = Scene::new(&Turn::fails_with("ERROR: Something new"));
        let last_month = SystemTime::now() - Duration::from_secs(30 * 24 * 3600);
        fs::File::options()
            .write(true)
            .open(&scene.program.path)
            .unwrap()
            .set_modified(last_month)
            .unwrap();
        assert_eq!(code_of(scene.add()), ErrorCode::VideoToolOutdated);
    }

    #[test]
    fn nothing_is_downloaded_before_the_user_agreed() {
        let mut scene = Scene::new(&Turn::gives("aac"));
        let view = scene.sounds.read_video_link(LINK).unwrap();
        assert_eq!(view.sound_id, SOUND_ID);
        assert_eq!(view.tool_download_bytes, None);
        assert_eq!(scene.sounds.read_video_link("lofi"), None);
        assert_eq!(
            code_of(scene.start("https://youtube.com/@blender")),
            ErrorCode::VideoLinkRefused
        );

        let empty = scene.folder.path().join("empty");
        scene.sounds.video_source = Some(VideoSource::Tool(VideoTool::on_local_server(empty, 0)));
        let view = scene.sounds.read_video_link(LINK).unwrap();
        assert!(view.tool_download_bytes.unwrap() > 20_000_000);
        assert_eq!(code_of(scene.add()), ErrorCode::VideoToolMissing);
    }

    /// Reads every page as the one it was given, or refuses it.
    struct OnePage(Option<VideoPage>);

    impl VideoPageReader for OnePage {
        fn read_page(&self, _: &VideoLink, answer: Sender<Result<VideoPage, VideoSoundError>>) {
            let page = self
                .0
                .clone()
                .ok_or_else(|| VideoSoundError::NotUnderstood("a new page".to_string()));
            answer.send(page).unwrap();
        }
    }

    #[test]
    fn an_app_that_reads_the_pages_itself_downloads_no_program() {
        let server = LocalServer::start();
        server.at("/140", Answer::new("audio/mp4", b"aac".as_slice()));
        let page = VideoPage {
            title: "Big Buck Bunny".to_string(),
            author: "Blender".to_string(),
            duration_in_seconds: 635.0,
            licence: "Creative Commons Attribution licence (reuse allowed)".to_string(),
            is_live: false,
            sounds: vec![VideoPageSound {
                address: server.address("/140"),
                is_aac: true,
                bit_rate: 128,
                channel_count: 2,
                is_original: true,
            }],
        };
        let mut scene = Scene::new(&Turn::fails_with("ERROR: never asked"));
        let read_by = |reader: OnePage| {
            Some(VideoSource::Pages(VideoPages::on_local_server(
                Arc::new(reader),
                server.port,
                1_000_000,
            )))
        };
        scene.sounds.video_source = read_by(OnePage(Some(page)));
        let view = scene.sounds.read_video_link(LINK).unwrap();
        assert_eq!(view.tool_download_bytes, None);
        let (_, steps) = scene.add().unwrap();
        assert_eq!(steps[0], VideoSoundProgress::ReadingLink);
        assert!(matches!(
            &steps[1],
            VideoSoundProgress::Found {
                needs_credit: true,
                ..
            }
        ));
        assert_eq!(
            scene.names_in(&scene.sounds_folder()),
            [FILE.to_string(), format!("{FILE}.credit.json")]
        );
        assert_eq!(scene.names_in(&scene.work_folder()), [""; 0]);

        // No program to bring up to date: a page not understood is said as it is.
        let mut scene = Scene::new(&Turn::fails_with("ERROR: never asked"));
        scene.sounds.video_source = read_by(OnePage(None));
        assert_eq!(code_of(scene.add()), ErrorCode::VideoNotRead);
        scene.assert_nothing_left();
    }

    #[test]
    fn an_app_that_reads_no_link_says_so() {
        let mut scene = Scene::new(&Turn::gives("aac"));
        scene.sounds.video_source = None;
        assert_eq!(scene.sounds.read_video_link(LINK), None);
        assert_eq!(code_of(scene.add()), ErrorCode::VideoNotRead);
    }

    #[test]
    fn an_addition_stopped_leaves_nothing_and_can_be_asked_again() {
        let mut scene = Scene::new(&Turn::gives("aac").then_waits());
        let addition = scene.start(LINK).unwrap();
        assert_eq!(code_of(scene.start(LINK)), ErrorCode::Superseded);
        let stopped = scene.sounds.fetch_video_sound(&addition, &Silence, |step| {
            if matches!(step, VideoSoundProgress::Downloading { .. }) {
                scene.sounds.stop(&SoundWork::Adding {
                    sound_id: SOUND_ID.to_string(),
                });
            }
        });
        assert_eq!(code_of(stopped), ErrorCode::Superseded);
        drop(addition);
        scene.assert_nothing_left();

        // Stopped while it is turned into MP3.
        scene = Scene::new(&Turn::gives("aac"));
        let addition = scene.start(LINK).unwrap();
        let steps = RefCell::new(0);
        let stopped = scene.sounds.fetch_video_sound(&addition, &Silence, |step| {
            *steps.borrow_mut() += 1;
            if matches!(step, VideoSoundProgress::Converting { .. }) {
                scene.sounds.stop_all_additions();
            }
        });
        assert_eq!(code_of(stopped), ErrorCode::Superseded);
        scene.assert_nothing_left();
    }

    #[test]
    fn a_sound_that_lands_in_another_project_is_removed() {
        let scene = Scene::new(&Turn::gives("aac"));
        let addition = scene.start(LINK).unwrap();
        let fetched = scene
            .sounds
            .fetch_video_sound(&addition, &Silence, |_| {})
            .unwrap();
        let settings = ProjectSettings::landscape_1080p();
        let other_file = scene.folder.path().join("Other.kadr");
        let mut other = OpenProject::create(other_file, settings, false).unwrap();
        let refused = fetched.add_to(&mut other, addition.landing());
        assert_eq!(code_of(refused), ErrorCode::ProjectChanged);
        scene.assert_nothing_left();
    }
}
