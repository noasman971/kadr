//! Looking for music and sound effects on the internet, listening to one and
//! adding it to the project (decision record 0156), for both apps.
//!
//! Each app's state holds one [`SoundSearch`], made with its cache folder. The
//! sites, the licences and the downloads are `kadr-sounds`' work; here is what
//! ties them to an open project:
//!
//! - a search, a listening: the newest one stops the one before;
//! - an addition: several may run at once, one per sound. It starts on an
//!   opening of the project ([`SoundSearch::start_adding`]), fetches the file
//!   with the project let go ([`SoundSearch::fetch_file`]), and lands only if
//!   the same opening is still there ([`FetchedSound::add_to`]); otherwise its
//!   file is removed;
//! - the credits: read from the files kept beside the sounds
//!   ([`project_sound_credits`]).
//!
//! The page only names sounds by the ids it was given: it can ask for no
//! address of its own. The one it may give, a YouTube video's link, is
//! `video_sounds`' work (decision record 0161), whose additions land as these do.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use kadr_core::clip::ClipContent;
use kadr_core::ids::MediaAssetId;
use kadr_core::media_asset::{MediaAssetDescription, MediaKind};
use kadr_core::project::Project;
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_media::MediaBackend;
use kadr_sounds::{
    FoundSound, HeardSound, SoundCredit, SoundFetchError, SoundKind, SoundLibrary, SoundQuery,
    SoundSearchPage,
};
use serde::{Deserialize, Serialize};

#[cfg(not(target_os = "android"))]
use kadr_sounds::VideoTool;
pub use kadr_sounds::{SoundProgress, SoundSearchEvent};

use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::editing::{EditResponse, FoundSoundLength, add_found_sound, start_still_in_video};
use crate::lock_shared;
use crate::open_project::OpenProject;
use crate::sound_files::{credit_beside, file_already_there, move_into, remove_sound_file};

/// The most sounds the page may name; past it, a new search forgets the older
/// ones, whose rows are gone.
const MOST_SOUNDS_KNOWN: usize = 2_000;
/// Sounds listened to that stay in memory, to hear or add them at once.
const SOUNDS_KEPT_IN_MEMORY: usize = 8;
/// A longer sound is refused: a recording of an hour is not music for a video.
const LONGEST_SOUND: TimeSpan = TimeSpan::from_whole_seconds(20 * 60);
/// A clip stopping this close to its file's end plays all of it.
const UNHEARD_END: TimeSpan = TimeSpan::from_milliseconds(100);
/// Builds for development ask a server of this computer, at this port, in place
/// of the real sites: checks then need no network.
#[cfg(debug_assertions)]
const LOCAL_SITES_VARIABLE: &str = "KADR_SOUND_SITES_PORT";

/// Folder of the programs that read a video's link, inside the cache folder.
#[cfg(not(target_os = "android"))]
const VIDEO_TOOL_FOLDER_NAME: &str = "video-tool";

/// A search the page asks for.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SoundSearchRequest {
    /// What was typed.
    pub query: String,
    /// Music or effects.
    pub kind: SoundKind,
    /// Whether to show sounds with limited use too.
    pub shows_restricted: bool,
    /// From 1.
    pub page: u32,
}

/// A sound the page asks to add.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddFoundSoundRequest {
    /// Which sound: an id a search gave.
    pub sound_id: String,
    /// Where it starts on the timeline.
    pub start_ticks: u64,
    /// The opening of the project the page shows.
    pub opening_identity: u64,
}

/// How far an addition is, for the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundAdditionProgress {
    /// Bytes received.
    pub received_bytes: u64,
    /// The file's length, when the site says.
    pub total_bytes: Option<u64>,
}

impl From<SoundProgress> for SoundAdditionProgress {
    fn from(progress: SoundProgress) -> Self {
        Self {
            received_bytes: progress.received_bytes,
            total_bytes: progress.total_bytes,
        }
    }
}

/// What the page asks to stop.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SoundWork {
    /// The search running.
    Search,
    /// The sound being fetched to be listened to.
    Listening,
    /// One sound being added: what was received stays, to go on from there.
    Adding {
        /// Which sound.
        sound_id: String,
    },
    /// All of it: the page is leaving.
    Everything,
}

/// The credits of a project, for the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSoundCredits {
    /// The text to paste under the video, `None` when no sound asks for a
    /// credit.
    pub text: Option<String>,
    /// How many sounds are credited in it.
    pub sound_count: usize,
}

/// The sounds found by an app, and the work running on them.
pub struct SoundSearch {
    library: SoundLibrary,
    searches: LatestOnly,
    listenings: LatestOnly,
    pub(crate) additions: RunningAdditions,
    /// What reads a video's link, and the folder it works in.
    #[cfg(not(target_os = "android"))]
    pub(crate) video_tool: VideoTool,
    #[cfg(not(target_os = "android"))]
    pub(crate) cache_folder: PathBuf,
    /// The sounds the page was given, by id.
    known_sounds: Mutex<HashMap<String, FoundSound>>,
    /// The sounds listened to, the last one at the end.
    heard_sounds: Mutex<VecDeque<(String, Arc<HeardSound>)>>,
}

impl SoundSearch {
    /// Asks the sound sites, keeping their answers in `cache_folder` (made when
    /// first needed; deleting it loses nothing).
    pub fn new(cache_folder: &Path) -> Self {
        #[cfg(debug_assertions)]
        if let Some(port) = std::env::var(LOCAL_SITES_VARIABLE)
            .ok()
            .and_then(|port| port.parse().ok())
        {
            return Self::on_local_server(cache_folder, port);
        }
        Self {
            #[cfg(not(target_os = "android"))]
            video_tool: VideoTool::new(cache_folder.join(VIDEO_TOOL_FOLDER_NAME)),
            #[cfg(not(target_os = "android"))]
            cache_folder: cache_folder.to_path_buf(),
            library: SoundLibrary::new(cache_folder),
            searches: LatestOnly::default(),
            listenings: LatestOnly::default(),
            additions: RunningAdditions::default(),
            known_sounds: Mutex::default(),
            heard_sounds: Mutex::default(),
        }
    }

    /// Asks a server of this computer that plays the sites, for tests (see
    /// `SoundLibrary::on_local_server`).
    pub fn on_local_server(cache_folder: &Path, port: u16) -> Self {
        // Not made from `new`, which comes here when the variable is set.
        Self {
            #[cfg(not(target_os = "android"))]
            video_tool: VideoTool::on_local_server(cache_folder.join(VIDEO_TOOL_FOLDER_NAME), port),
            #[cfg(not(target_os = "android"))]
            cache_folder: cache_folder.to_path_buf(),
            library: SoundLibrary::on_local_server(cache_folder, port),
            searches: LatestOnly::default(),
            listenings: LatestOnly::default(),
            additions: RunningAdditions::default(),
            known_sounds: Mutex::default(),
            heard_sounds: Mutex::default(),
        }
    }

    /// Runs a search, telling `on_event` as sounds come; the search before it
    /// stops. Blocks until every site answered or failed, but `Done` is said
    /// as soon as nothing else is worth waiting for.
    pub fn search(&self, request: &SoundSearchRequest, mut on_event: impl FnMut(SoundSearchEvent)) {
        let ticket = self.searches.start_new();
        let Some(query) = SoundQuery::read(&request.query) else {
            on_event(SoundSearchEvent::Done {
                has_more: false,
                may_be_known_song: false,
            });
            return;
        };
        if request.page <= 1 {
            self.forget_old_sounds();
        }
        let page = SoundSearchPage {
            kind: request.kind,
            page: request.page,
            shows_restricted: request.shows_restricted,
        };
        self.library
            .search(&query, page, &|| ticket.is_still_wanted(), &mut |event| {
                if let SoundSearchEvent::Results { sounds } = &event {
                    self.remember(sounds);
                }
                on_event(event);
            });
    }

    /// The MP3 bytes to listen to the sound: the start of a piece of music, or
    /// a whole effect. The listening before it stops.
    ///
    /// # Errors
    ///
    /// For an unknown id, when the site fails, and
    /// [`ErrorCode::Superseded`] when another listening replaced this one.
    pub fn listen(&self, sound_id: &str) -> CommandResult<Arc<HeardSound>> {
        let ticket = self.listenings.start_new();
        let sound = self.known_sound(sound_id)?;
        if let Some(heard) = self.heard_sound(sound_id) {
            return Ok(heard);
        }
        let heard = self
            .library
            .listen(&sound, &|| ticket.is_still_wanted())
            .map_err(fetch_error)?;
        let heard = Arc::new(heard);
        let mut heard_sounds = lock_shared(&self.heard_sounds);
        heard_sounds.push_back((sound_id.to_string(), Arc::clone(&heard)));
        while heard_sounds.len() > SOUNDS_KEPT_IN_MEMORY {
            heard_sounds.pop_front();
        }
        Ok(heard)
    }

    /// Starts adding a sound to `open_project`; its file will go into
    /// `sounds_folder`.
    ///
    /// Call it **with the project held** (inside the app's lock on its open
    /// project): whatever replaces the project holds it too, then calls
    /// [`Self::stop_all_additions`], which ends this one. An addition started
    /// once the project was let go could come after that stop.
    ///
    /// # Errors
    ///
    /// When another opening is open now ([`ErrorCode::ProjectChanged`]), for an
    /// unknown id, or when the sound is being added already
    /// ([`ErrorCode::Superseded`]).
    pub fn start_adding(
        &self,
        open_project: &OpenProject,
        request: &AddFoundSoundRequest,
        sounds_folder: PathBuf,
    ) -> CommandResult<SoundAddition> {
        let sound = self.known_sound(&request.sound_id)?;
        let landing = SoundLanding::start(
            &self.additions,
            open_project,
            &sound.id,
            request.start_ticks,
            request.opening_identity,
            sounds_folder,
        )?;
        Ok(SoundAddition { sound, landing })
    }

    /// Puts the file of `addition` in its folder, fetched unless it is there
    /// already, and checks that Kadr can play it. Do it with the project let
    /// go: it takes as long as the connection does.
    ///
    /// # Errors
    ///
    /// When the site fails ([`ErrorCode::SoundDownloadStopped`]: asking again
    /// goes on from there), the file is not a sound Kadr accepts
    /// ([`ErrorCode::SoundRefused`]), it cannot be written, or the addition was
    /// stopped ([`ErrorCode::Superseded`]). No file is left then.
    pub fn fetch_file(
        &self,
        addition: &SoundAddition,
        backend: &dyn MediaBackend,
        mut on_progress: impl FnMut(SoundAdditionProgress),
    ) -> CommandResult<FetchedSound> {
        let length = match addition.sound.kind {
            SoundKind::Music => FoundSoundLength::UntilTheVideoEnds,
            SoundKind::Effects => FoundSoundLength::Whole,
        };
        if let Some(path) = addition.landing.file_already_there(&addition.sound.id)
            && let Ok(description) = describe(
                backend,
                &path,
                &display_name_of(&addition.sound),
                LONGEST_SOUND,
            )
        {
            return Ok(FetchedSound {
                description,
                length,
                file_to_remove: None,
            });
        }
        let received = self.download(addition, &mut on_progress)?;
        let kept =
            addition
                .landing
                .keep_file(backend, &received, &addition.sound, LONGEST_SOUND, length);
        if kept.is_err() {
            // Asking again must not find the same bytes.
            self.forget_heard(&addition.sound.id);
        }
        kept
    }

    /// Stops what `work` names.
    pub fn stop(&self, work: &SoundWork) {
        match work {
            SoundWork::Search => self.searches.stop(),
            SoundWork::Listening => self.listenings.stop(),
            SoundWork::Adding { sound_id } => self.additions.stop(sound_id),
            SoundWork::Everything => {
                self.searches.stop();
                self.listenings.stop();
                self.stop_all_additions();
            }
        }
    }

    /// Stops every sound being added: its project is being left.
    pub fn stop_all_additions(&self) {
        self.additions.stop_all();
    }

    fn download(
        &self,
        addition: &SoundAddition,
        on_progress: &mut dyn FnMut(SoundAdditionProgress),
    ) -> CommandResult<PathBuf> {
        let heard = self.heard_sound(&addition.sound.id);
        self.library
            .download(
                &addition.sound,
                heard.as_deref(),
                &|| addition.is_still_wanted(),
                &mut |progress| on_progress(progress.into()),
            )
            .map_err(fetch_error)
    }

    fn remember(&self, sounds: &[FoundSound]) {
        lock_shared(&self.known_sounds)
            .extend(sounds.iter().map(|sound| (sound.id.clone(), sound.clone())));
    }

    fn forget_old_sounds(&self) {
        let mut known_sounds = lock_shared(&self.known_sounds);
        if known_sounds.len() > MOST_SOUNDS_KNOWN {
            known_sounds.clear();
        }
    }

    fn known_sound(&self, sound_id: &str) -> CommandResult<FoundSound> {
        lock_shared(&self.known_sounds)
            .get(sound_id)
            .cloned()
            .ok_or_else(|| CommandError::new(ErrorCode::SoundRefused, "no search gave this sound"))
    }

    fn heard_sound(&self, sound_id: &str) -> Option<Arc<HeardSound>> {
        lock_shared(&self.heard_sounds)
            .iter()
            .find(|(id, _)| id == sound_id)
            .map(|(_, heard)| Arc::clone(heard))
    }

    fn forget_heard(&self, sound_id: &str) {
        lock_shared(&self.heard_sounds).retain(|(id, _)| id != sound_id);
    }
}

/// A sound being added to the project of one opening. While it lives, the same
/// sound cannot be added a second time.
pub struct SoundAddition {
    sound: FoundSound,
    landing: SoundLanding,
}

impl SoundAddition {
    /// Whether the user, or whatever closed the project, did not stop it.
    pub fn is_still_wanted(&self) -> bool {
        self.landing.is_still_wanted()
    }

    /// Where the sound goes.
    pub fn landing(&self) -> &SoundLanding {
        &self.landing
    }
}

/// Where a sound being added goes: the opening of the project it was asked for,
/// the moment it starts, and the folder of its file.
pub struct SoundLanding {
    project: Arc<Project>,
    opening_identity: u64,
    sounds_folder: PathBuf,
    start: Timestamp,
    ticket: AdditionTicket,
}

impl SoundLanding {
    /// The landing of the sound `sound_id`, one of `additions` until it is
    /// dropped. See [`SoundSearch::start_adding`] for when to call it.
    pub(crate) fn start(
        additions: &RunningAdditions,
        open_project: &OpenProject,
        sound_id: &str,
        start_ticks: u64,
        opening_identity: u64,
        sounds_folder: PathBuf,
    ) -> CommandResult<Self> {
        let (project, opening_identity) =
            open_project.snapshot_of_shown_opening(Some(opening_identity))?;
        let ticket = additions.start(sound_id).ok_or_else(|| {
            CommandError::new(ErrorCode::Superseded, "this sound is being added already")
        })?;
        Ok(Self {
            project,
            opening_identity,
            sounds_folder,
            start: Timestamp::from_ticks(start_ticks),
            ticket,
        })
    }

    /// Whether the user, or whatever closed the project, did not stop it.
    pub(crate) fn is_still_wanted(&self) -> bool {
        self.ticket.is_wanted.load(Ordering::SeqCst)
    }

    /// Moves the MP3 file `received` into the folder, with its credit, and checks
    /// that Kadr can play it. Nothing is left of it otherwise.
    pub(crate) fn keep_file(
        &self,
        backend: &dyn MediaBackend,
        received: &Path,
        sound: &FoundSound,
        longest: TimeSpan,
        length: FoundSoundLength,
    ) -> CommandResult<FetchedSound> {
        let credit = SoundCredit::of(sound, SystemTime::now());
        let path = move_into(&self.sounds_folder, received, sound, &credit)
            .map_err(|error| file_error(&error))?;
        // Removed when dropped, unless it lands in the project.
        let file_to_remove = Some(MadeFile(path.clone()));
        Ok(FetchedSound {
            description: describe(backend, &path, &display_name_of(sound), longest)?,
            length,
            file_to_remove,
        })
    }

    /// The file of the sound `sound_id`, when an earlier addition left it.
    pub(crate) fn file_already_there(&self, sound_id: &str) -> Option<PathBuf> {
        let media_files = self
            .project
            .media_assets()
            .iter()
            .filter(|media| media.description.kind == MediaKind::Audio)
            .map(|media| media.description.file_path.as_path());
        file_already_there(sound_id, media_files, &self.sounds_folder)
    }
}

/// A sound whose file is on the device and can be played. Its file is removed
/// if it never lands in the project.
pub struct FetchedSound {
    pub(crate) description: MediaAssetDescription,
    /// Whether it ends with the video.
    pub(crate) length: FoundSoundLength,
    pub(crate) file_to_remove: Option<MadeFile>,
}

impl FetchedSound {
    /// Puts the sound on the timeline of `open_project`, as one undo step, and
    /// answers as an edit does. Call it with the project held. A video cut
    /// meanwhile, before the moment the sound was asked for, has it start with
    /// it ([`start_still_in_video`]).
    ///
    /// # Errors
    ///
    /// When the addition was stopped ([`ErrorCode::Superseded`]), another
    /// opening is open now ([`ErrorCode::ProjectChanged`]), or the engine
    /// refuses the edit.
    pub fn add_to(
        self,
        open_project: &mut OpenProject,
        landing: &SoundLanding,
    ) -> CommandResult<EditResponse> {
        if !landing.is_still_wanted() {
            return Err(CommandError::new(
                ErrorCode::Superseded,
                "the addition was stopped",
            ));
        }
        open_project.check_shown_opening(Some(landing.opening_identity))?;
        let outcome = open_project.edit(|session, _| {
            let start = start_still_in_video(&landing.project, session.project(), landing.start);
            add_found_sound(session, &self.description, self.length, start)
        })?;
        if let Some(file) = self.file_to_remove {
            file.keep();
        }
        Ok(EditResponse {
            view: open_project.view(),
            outcome,
        })
    }
}

/// A file made for a sound, removed with its credit unless it is kept.
pub(crate) struct MadeFile(PathBuf);

impl MadeFile {
    fn keep(mut self) {
        self.0 = PathBuf::new();
    }
}

impl Drop for MadeFile {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            remove_sound_file(&self.0);
        }
    }
}

/// The credits owed for the sounds `project` plays, in the order they are first
/// heard. A sound whose licence asks for nothing is not listed.
pub fn project_sound_credits(project: &Project) -> ProjectSoundCredits {
    let mut credits: Vec<(SoundCredit, PlayedSound)> = Vec::new();
    for played in played_sounds(project) {
        let Some(media) = project.media_asset(played.media_id) else {
            continue;
        };
        if let Some(credit) = credit_beside(&media.description.file_path)
            && credit.is_required()
            && credits.iter().all(|(known, _)| known.id != credit.id)
        {
            credits.push((credit, played));
        }
    }
    let texts: Vec<String> = credits
        .iter()
        .map(|(credit, played)| credit.text(played.is_shortened(project)))
        .collect();
    ProjectSoundCredits {
        sound_count: texts.len(),
        text: (!texts.is_empty()).then(|| texts.join("\n\n")),
    }
}

/// A sound file the timeline plays.
struct PlayedSound {
    media_id: MediaAssetId,
    /// How much of the file its clips play, together.
    heard: TimeSpan,
}

impl PlayedSound {
    /// Whether its clips leave out a part of the file.
    fn is_shortened(&self, project: &Project) -> bool {
        project
            .media_asset(self.media_id)
            .and_then(|media| media.description.duration)
            .is_some_and(|whole| self.heard + UNHEARD_END < whole)
    }
}

/// The sound files clips play, in the order they are first heard.
fn played_sounds(project: &Project) -> Vec<PlayedSound> {
    let mut clips: Vec<_> = project
        .timeline()
        .all_clips()
        .map(|(_, clip)| clip)
        .collect();
    clips.sort_by_key(|clip| clip.timeline_start);
    let mut played: Vec<PlayedSound> = Vec::new();
    for clip in clips {
        let ClipContent::Media(segment) = &clip.content else {
            continue;
        };
        let is_sound = project
            .media_asset(segment.media_asset_id)
            .is_some_and(|media| media.description.kind == MediaKind::Audio);
        if !is_sound {
            continue;
        }
        let heard = segment
            .source_end
            .span_since(segment.source_start)
            .unwrap_or(TimeSpan::ZERO);
        match played
            .iter_mut()
            .find(|sound| sound.media_id == segment.media_asset_id)
        {
            Some(sound) => sound.heard = sound.heard + heard,
            None => played.push(PlayedSound {
                media_id: segment.media_asset_id,
                heard,
            }),
        }
    }
    played
}

/// What the project keeps of the sound file at `path`, once checked: a sound,
/// lasting at most `longest`, shown as `display_name`.
pub(crate) fn describe(
    backend: &dyn MediaBackend,
    path: &Path,
    display_name: &str,
    longest: TimeSpan,
) -> CommandResult<MediaAssetDescription> {
    let refused = |details: String| CommandError::new(ErrorCode::SoundRefused, details);
    let mut description = backend
        .probe(path)
        .map_err(|error| refused(error.to_string()))?;
    let duration = description.duration.unwrap_or(TimeSpan::ZERO);
    if description.kind != MediaKind::Audio || duration.is_zero() {
        return Err(refused("the file received holds no sound".to_string()));
    }
    if duration > longest {
        return Err(refused(format!(
            "the sound lasts more than {} minutes",
            longest.as_seconds() / 60.0
        )));
    }
    description.display_name = display_name.to_string();
    Ok(description)
}

fn display_name_of(sound: &FoundSound) -> String {
    format!("{} – {}", sound.title, sound.author)
}

pub(crate) fn fetch_error(error: SoundFetchError) -> CommandError {
    let code = match &error {
        SoundFetchError::Offline(_) => ErrorCode::SoundSearchOffline,
        SoundFetchError::Busy(_) => ErrorCode::SoundSourceBusy,
        SoundFetchError::Interrupted(_) => ErrorCode::SoundDownloadStopped,
        SoundFetchError::Refused(_) => ErrorCode::SoundRefused,
        SoundFetchError::Stopped => ErrorCode::Superseded,
        SoundFetchError::File(error) => return file_error(error),
    };
    CommandError::new(code, error)
}

pub(crate) fn file_error(error: &std::io::Error) -> CommandError {
    let code = match error.kind() {
        std::io::ErrorKind::StorageFull => ErrorCode::StorageFull,
        _ => ErrorCode::Internal,
    };
    CommandError::new(code, error)
}

/// Work of which only the latest matters: starting one stops the one before.
#[derive(Debug, Default)]
struct LatestOnly {
    latest_number: Arc<AtomicU64>,
}

impl LatestOnly {
    fn start_new(&self) -> LatestTicket {
        let number = self.latest_number.fetch_add(1, Ordering::SeqCst) + 1;
        LatestTicket {
            number,
            latest_number: Arc::clone(&self.latest_number),
        }
    }

    fn stop(&self) {
        self.latest_number.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Debug)]
struct LatestTicket {
    number: u64,
    latest_number: Arc<AtomicU64>,
}

impl LatestTicket {
    fn is_still_wanted(&self) -> bool {
        self.latest_number.load(Ordering::SeqCst) == self.number
    }
}

/// The sounds being added, by id, and whether each is still wanted.
#[derive(Debug, Default)]
pub(crate) struct RunningAdditions {
    by_sound: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl RunningAdditions {
    /// A ticket for a sound, `None` when it is being added already.
    fn start(&self, sound_id: &str) -> Option<AdditionTicket> {
        let mut by_sound = lock_shared(&self.by_sound);
        if by_sound.contains_key(sound_id) {
            return None;
        }
        let is_wanted = Arc::new(AtomicBool::new(true));
        by_sound.insert(sound_id.to_string(), Arc::clone(&is_wanted));
        Some(AdditionTicket {
            sound_id: sound_id.to_string(),
            is_wanted,
            by_sound: Arc::clone(&self.by_sound),
        })
    }

    fn stop(&self, sound_id: &str) {
        if let Some(is_wanted) = lock_shared(&self.by_sound).get(sound_id) {
            is_wanted.store(false, Ordering::SeqCst);
        }
    }

    fn stop_all(&self) {
        for is_wanted in lock_shared(&self.by_sound).values() {
            is_wanted.store(false, Ordering::SeqCst);
        }
    }
}

/// One addition, among the running ones until it is dropped.
#[derive(Debug)]
struct AdditionTicket {
    sound_id: String,
    is_wanted: Arc<AtomicBool>,
    by_sound: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl Drop for AdditionTicket {
    fn drop(&mut self) {
        lock_shared(&self.by_sound).remove(&self.sound_id);
    }
}

#[cfg(test)]
#[path = "../../kadr-sounds/tests/support/mod.rs"]
pub(crate) mod local_server;

#[cfg(test)]
mod tests {
    use std::fs;

    use kadr_core::commands::{ClipEdge, TrimClip};
    use kadr_core::media_asset::{AudioFormat, PictureSize};
    use kadr_core::project::ProjectSettings;
    use kadr_media::{
        AudioBuffer, AudioSegmentRequest, ExportSink, ExportSinkSettings, MediaError,
        VideoFrameSource,
    };
    use tempfile::TempDir;

    use super::local_server::{Answer, LocalServer, fake_mp3};
    use super::*;
    use crate::editing::{EditOutcome, MediaPlacement, import_and_place_media};

    const EPIC_UNEASE_ID: &str = "incompetech:USUAN1100406";
    const EPIC_UNEASE: &str =
        "/incompetech.com/music/royalty-free/mp3-royaltyfree/Epic%20Unease.mp3";
    const EPIC_UNEASE_FILE: &str = "Epic Unease - Kevin MacLeod (incompetech.com).mp3";
    const APPLAUSE_ID: &str = "archive:Red_Library_Crowds_Applause/R02-04-Steady Applause.mp3";
    const APPLAUSE: &str =
        "/archive.org/download/Red_Library_Crowds_Applause/R02-04-Steady%20Applause.mp3";

    /// Says that every file is `kind` and lasts `seconds`.
    struct EveryFileIs {
        kind: MediaKind,
        seconds: u64,
    }

    const A_SONG: EveryFileIs = EveryFileIs {
        kind: MediaKind::Audio,
        seconds: 38,
    };

    impl MediaBackend for EveryFileIs {
        fn probe(&self, path: &Path) -> Result<MediaAssetDescription, MediaError> {
            assert!(path.is_file(), "{} is not there", path.display());
            Ok(MediaAssetDescription {
                file_path: path.to_path_buf(),
                display_name: "from the file".to_string(),
                kind: self.kind,
                duration: Some(TimeSpan::from_whole_seconds(self.seconds)),
                picture_size: None,
                frame_rate: None,
                audio_format: Some(AudioFormat {
                    sample_rate_in_hertz: 44_100,
                    channel_count: 2,
                }),
            })
        }

        fn open_video_source(&self, _: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            unreachable!("sounds only")
        }

        fn decode_audio_segment(&self, _: &AudioSegmentRequest) -> Result<AudioBuffer, MediaError> {
            unreachable!("nothing is played")
        }

        fn create_export_sink(
            &self,
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            unreachable!("nothing is exported")
        }
    }

    /// The sites, a project with ten seconds of pictures, and a search made.
    struct Scene {
        server: LocalServer,
        folder: TempDir,
        sounds: SoundSearch,
        open_project: OpenProject,
    }

    impl Scene {
        fn new() -> Self {
            let server = LocalServer::start();
            let pieces = include_str!("../../kadr-sounds/tests/answers/incompetech-pieces.json");
            let genres = include_str!("../../kadr-sounds/tests/answers/incompetech-genre.json");
            server
                .at(
                    "/incompetech.com/music/royalty-free/pieces.json",
                    Answer::json(pieces),
                )
                .at(
                    "/incompetech.com/music/royalty-free/genre.json",
                    Answer::json(genres),
                )
                .at(EPIC_UNEASE, Answer::mp3(fake_mp3(300_000)))
                .at(APPLAUSE, Answer::mp3(fake_mp3(20_000)));
            let folder = tempfile::tempdir().unwrap();
            let sounds = SoundSearch::on_local_server(&folder.path().join("cache"), server.port);
            let scene = Self {
                open_project: project_with_pictures(&folder.path().join("Trip.kadr")),
                server,
                folder,
                sounds,
            };
            scene.search("Epic Unease", SoundKind::Music);
            scene.search("Steady Applause", SoundKind::Effects);
            scene
        }

        fn search(&self, query: &str, kind: SoundKind) -> Vec<SoundSearchEvent> {
            let mut events = Vec::new();
            let request = SoundSearchRequest {
                query: query.to_string(),
                kind,
                shows_restricted: false,
                page: 1,
            };
            self.sounds.search(&request, |event| events.push(event));
            events
        }

        fn sounds_folder(&self) -> PathBuf {
            self.folder.path().join("Trip - Sounds")
        }

        fn start(&self, sound_id: &str, start_in_seconds: u64) -> CommandResult<SoundAddition> {
            let request = AddFoundSoundRequest {
                sound_id: sound_id.to_string(),
                start_ticks: Timestamp::from_whole_seconds(start_in_seconds).ticks(),
                opening_identity: self.open_project.identity(),
            };
            self.sounds
                .start_adding(&self.open_project, &request, self.sounds_folder())
        }

        fn add(&mut self, sound_id: &str, start_in_seconds: u64) -> CommandResult<EditResponse> {
            let addition = self.start(sound_id, start_in_seconds)?;
            let fetched = self.sounds.fetch_file(&addition, &A_SONG, |_| {})?;
            fetched.add_to(&mut self.open_project, addition.landing())
        }

        /// The names of the files beside the project's.
        fn sound_files(&self) -> Vec<String> {
            let Ok(entries) = fs::read_dir(self.sounds_folder()) else {
                return Vec::new();
            };
            let mut names: Vec<String> = entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        fn credits(&self) -> ProjectSoundCredits {
            project_sound_credits(self.open_project.project())
        }
    }

    fn project_with_pictures(path: &Path) -> OpenProject {
        let settings = ProjectSettings::landscape_1080p();
        let mut open_project = OpenProject::create(path.to_path_buf(), settings, false).unwrap();
        let video = MediaAssetDescription {
            file_path: PathBuf::from("C:/videos/beach.mp4"),
            display_name: "beach.mp4".to_string(),
            kind: MediaKind::Video,
            duration: Some(TimeSpan::from_whole_seconds(10)),
            picture_size: Some(PictureSize {
                width_in_pixels: 1920,
                height_in_pixels: 1080,
            }),
            frame_rate: Some(kadr_core::time::FrameRate::FPS_30),
            audio_format: None,
        };
        open_project
            .edit(|session, adopts| {
                import_and_place_media(session, adopts, video, MediaPlacement::AtEndOfFirstTrack)
            })
            .unwrap();
        open_project
    }

    fn code_of<Output>(result: CommandResult<Output>) -> ErrorCode {
        result.err().expect("it should have failed").code
    }

    #[test]
    fn a_sound_found_lands_at_the_playhead_with_its_credit_beside_it() {
        let mut scene = Scene::new();
        let addition = scene.start(EPIC_UNEASE_ID, 2).unwrap();
        let mut progress = Vec::new();
        let fetched = scene
            .sounds
            .fetch_file(&addition, &A_SONG, |step| progress.push(step))
            .unwrap();
        let answer = fetched
            .add_to(&mut scene.open_project, addition.landing())
            .unwrap();
        assert_eq!(answer.outcome.created_clip_ids.len(), 1);
        assert_eq!(progress.last().unwrap().received_bytes, 300_000);

        let project = scene.open_project.project();
        let (_, clip) = project
            .require_clip(answer.outcome.created_clip_ids[0])
            .unwrap();
        assert_eq!(clip.timeline_start, Timestamp::from_whole_seconds(2));
        assert_eq!(
            clip.timeline_end(),
            Timestamp::from_whole_seconds(10),
            "it ends with the pictures"
        );
        let media = project.media_asset(clip.media_asset_id().unwrap()).unwrap();
        assert_eq!(
            media.description.display_name,
            "Epic Unease – Kevin MacLeod (incompetech.com)"
        );
        assert_eq!(
            fs::read(&media.description.file_path).unwrap(),
            fake_mp3(300_000)
        );
        assert_eq!(
            scene.sound_files(),
            [
                EPIC_UNEASE_FILE.to_string(),
                format!("{EPIC_UNEASE_FILE}.credit.json")
            ]
        );
        let downloads = scene.folder.path().join("cache").join("downloads");
        assert_eq!(fs::read_dir(downloads).unwrap().count(), 0, "it was moved");

        assert_eq!(scene.open_project.undo().unwrap(), "addFoundSound");
        assert_eq!(scene.sound_files().len(), 2, "a redo needs the file");
    }

    #[test]
    fn a_sound_asked_for_where_the_video_was_cut_starts_with_the_video() {
        let mut scene = Scene::new();
        let addition = scene.start(EPIC_UNEASE_ID, 8).unwrap();
        let fetched = scene.sounds.fetch_file(&addition, &A_SONG, |_| {}).unwrap();
        // Meanwhile, the ten seconds of pictures become three.
        let video = scene.open_project.project().timeline().tracks()[0].clips()[0].id;
        let three_seconds = Timestamp::from_whole_seconds(3);
        scene
            .open_project
            .edit(|session, _| {
                session.transaction("test", |transaction| {
                    transaction.execute(TrimClip::new(video, ClipEdge::End, three_seconds))
                })?;
                Ok(EditOutcome::default())
            })
            .unwrap();
        let answer = fetched
            .add_to(&mut scene.open_project, addition.landing())
            .unwrap();
        let project = scene.open_project.project();
        let (_, clip) = project
            .require_clip(answer.outcome.created_clip_ids[0])
            .unwrap();
        assert_eq!(clip.timeline_start, Timestamp::ZERO);
        assert_eq!(clip.timeline_end(), three_seconds);
    }

    #[test]
    fn a_sound_never_lands_in_another_project() {
        let mut scene = Scene::new();
        let addition = scene.start(EPIC_UNEASE_ID, 0).unwrap();
        let fetched = scene.sounds.fetch_file(&addition, &A_SONG, |_| {}).unwrap();
        assert_eq!(scene.sound_files().len(), 2);
        let mut other = project_with_pictures(&scene.folder.path().join("Other.kadr"));
        let before = other.revision();
        let refused = fetched.add_to(&mut other, addition.landing());
        assert_eq!(code_of(refused), ErrorCode::ProjectChanged);
        assert_eq!(other.revision(), before);
        assert!(scene.sound_files().is_empty(), "nothing is left on disk");

        // Asked on a view that is no longer the open project's.
        scene.open_project = other;
        let request = AddFoundSoundRequest {
            sound_id: EPIC_UNEASE_ID.to_string(),
            start_ticks: 0,
            opening_identity: addition.landing.opening_identity,
        };
        drop(addition);
        let refused =
            scene
                .sounds
                .start_adding(&scene.open_project, &request, scene.sounds_folder());
        assert_eq!(code_of(refused), ErrorCode::ProjectChanged);
    }

    #[test]
    fn leaving_the_project_stops_a_sound_being_added() {
        let scene = Scene::new();
        let addition = scene.start(EPIC_UNEASE_ID, 0).unwrap();
        let stopped = scene.sounds.fetch_file(&addition, &A_SONG, |_| {
            scene.sounds.stop_all_additions();
        });
        assert_eq!(code_of(stopped), ErrorCode::Superseded);
        assert!(scene.sound_files().is_empty());

        // Stopped once the file is there, just before it lands.
        drop(addition);
        let mut scene = Scene::new();
        let addition = scene.start(EPIC_UNEASE_ID, 0).unwrap();
        let fetched = scene.sounds.fetch_file(&addition, &A_SONG, |_| {}).unwrap();
        scene.sounds.stop(&SoundWork::Adding {
            sound_id: EPIC_UNEASE_ID.to_string(),
        });
        let stopped = fetched.add_to(&mut scene.open_project, addition.landing());
        assert_eq!(code_of(stopped), ErrorCode::Superseded);
        assert!(scene.sound_files().is_empty());
    }

    #[test]
    fn a_sound_already_there_is_not_fetched_again() {
        let mut scene = Scene::new();
        scene.add(EPIC_UNEASE_ID, 0).unwrap();
        scene.add(EPIC_UNEASE_ID, 5).unwrap();
        assert_eq!(scene.server.received_at(EPIC_UNEASE).len(), 1);
        assert_eq!(scene.sound_files().len(), 2);
        assert_eq!(scene.open_project.project().media_assets().len(), 2);
        // Undone, the sound is not in the project any more, but in its folder.
        scene.open_project.undo().unwrap();
        scene.open_project.undo().unwrap();
        scene.add(EPIC_UNEASE_ID, 0).unwrap();
        assert_eq!(scene.server.received_at(EPIC_UNEASE).len(), 1);
        // Its file deleted by hand: fetched again.
        fs::remove_file(scene.sounds_folder().join(EPIC_UNEASE_FILE)).unwrap();
        scene.add(EPIC_UNEASE_ID, 5).unwrap();
        assert_eq!(scene.server.received_at(EPIC_UNEASE).len(), 2);
    }

    #[test]
    fn two_clicks_add_a_sound_once_and_two_sounds_are_added_together() {
        let scene = Scene::new();
        let first = scene.start(EPIC_UNEASE_ID, 0).unwrap();
        assert_eq!(
            code_of(scene.start(EPIC_UNEASE_ID, 0)),
            ErrorCode::Superseded
        );
        assert!(scene.start(APPLAUSE_ID, 0).is_ok());
        drop(first);
        assert!(scene.start(EPIC_UNEASE_ID, 0).is_ok());
    }

    #[test]
    fn a_file_kadr_cannot_use_is_refused_and_removed() {
        for backend in [
            EveryFileIs {
                kind: MediaKind::Video,
                seconds: 38,
            },
            EveryFileIs {
                kind: MediaKind::Audio,
                seconds: 21 * 60,
            },
            EveryFileIs {
                kind: MediaKind::Audio,
                seconds: 0,
            },
        ] {
            let scene = Scene::new();
            let addition = scene.start(EPIC_UNEASE_ID, 0).unwrap();
            let refused = scene.sounds.fetch_file(&addition, &backend, |_| {});
            assert_eq!(code_of(refused), ErrorCode::SoundRefused);
            assert!(scene.sound_files().is_empty());
        }
    }

    #[test]
    fn only_sounds_a_search_gave_can_be_asked() {
        let scene = Scene::new();
        assert_eq!(
            code_of(scene.sounds.listen("archive:other/file.mp3")),
            ErrorCode::SoundRefused
        );
        assert_eq!(
            code_of(scene.start("https://example.com/x.mp3", 0)),
            ErrorCode::SoundRefused
        );
    }

    #[test]
    fn a_sound_listened_to_is_kept_in_memory_and_used_to_add_it() {
        let mut scene = Scene::new();
        let heard = scene.sounds.listen(APPLAUSE_ID).unwrap();
        assert_eq!(heard.bytes, fake_mp3(20_000));
        scene.sounds.listen(APPLAUSE_ID).unwrap();
        scene.add(APPLAUSE_ID, 0).unwrap();
        assert_eq!(scene.server.received_at(APPLAUSE).len(), 1);
    }

    #[test]
    fn a_download_that_was_cut_goes_on_when_asked_again() {
        let mut scene = Scene::new();
        let whole = fake_mp3(400_000);
        scene.server.replace(
            EPIC_UNEASE,
            [
                Answer::mp3(whole.clone()).cut_after(150_000),
                Answer::mp3(whole.clone()),
            ],
        );
        assert_eq!(
            code_of(scene.add(EPIC_UNEASE_ID, 0)),
            ErrorCode::SoundDownloadStopped
        );
        assert!(scene.sound_files().is_empty());
        scene.add(EPIC_UNEASE_ID, 0).unwrap();
        let path = scene.sounds_folder().join(EPIC_UNEASE_FILE);
        assert_eq!(fs::read(path).unwrap(), whole);
        let asked = scene.server.received_at(EPIC_UNEASE);
        assert!(asked[1].headers.contains_key("range"));
    }

    #[test]
    fn the_credits_name_each_sound_played_that_asks_for_one() {
        let mut scene = Scene::new();
        let none = ProjectSoundCredits {
            text: None,
            sound_count: 0,
        };
        assert_eq!(scene.credits(), none);
        scene.add(APPLAUSE_ID, 0).unwrap();
        assert_eq!(scene.credits(), none, "a free sound asks for nothing");
        scene.add(EPIC_UNEASE_ID, 0).unwrap();
        let credits = scene.credits();
        assert_eq!(credits.sound_count, 1);
        assert_eq!(
            credits.text.as_deref(),
            Some(
                "\"Epic Unease\" Kevin MacLeod (incompetech.com) (shortened)\n\
                 Licensed under Creative Commons: By Attribution 4.0\n\
                 https://creativecommons.org/licenses/by/4.0/"
            )
        );
        // Whole, after the pictures; still one credit.
        scene.add(EPIC_UNEASE_ID, 20).unwrap();
        let credits = scene.credits();
        assert_eq!(credits.sound_count, 1);
        assert!(!credits.text.unwrap().contains("shortened"));
        scene.open_project.undo().unwrap();
        scene.open_project.undo().unwrap();
        assert_eq!(scene.credits(), none, "a sound taken away is not credited");
    }

    #[test]
    fn nothing_typed_finds_nothing_at_once() {
        let scene = Scene::new();
        let asked = scene.server.received().len();
        let events = scene.search("  ?! ", SoundKind::Music);
        assert_eq!(
            events,
            [SoundSearchEvent::Done {
                has_more: false,
                may_be_known_song: false
            }]
        );
        assert_eq!(scene.server.received().len(), asked);
    }

    #[test]
    fn the_page_gets_the_names_its_types_have() {
        let scene = Scene::new();
        let events = scene.search("Epic Unease", SoundKind::Music);
        let written = serde_json::to_value(&events).unwrap();
        let sound = &written[0]["sounds"][0];
        assert_eq!(written[0]["type"], "results");
        assert_eq!(sound["id"], EPIC_UNEASE_ID);
        assert_eq!(sound["durationSeconds"], 38.0);
        assert_eq!(sound["sizeBytes"], serde_json::Value::Null);
        assert_eq!(sound["kind"], "music");
        assert_eq!(sound["use"], "credit");
        assert_eq!(sound["licenceName"], "CC BY 4.0");
        assert_eq!(sound["source"], "incompetech");
        assert!(sound.get("audioUrl").is_none(), "{sound}");
        assert_eq!(written[1]["type"], "sourceFailed");
        assert_eq!(written[1]["source"], "internetArchive");
        assert_eq!(written[1]["reason"], "busy");
        assert_eq!(
            written[2],
            serde_json::json!({ "type": "done", "hasMore": false, "mayBeKnownSong": false })
        );
        for (json, work) in [
            (r#"{"type":"search"}"#, SoundWork::Search),
            (
                r#"{"type":"adding","soundId":"a"}"#,
                SoundWork::Adding {
                    sound_id: "a".to_string(),
                },
            ),
        ] {
            assert_eq!(serde_json::from_str::<SoundWork>(json).unwrap(), work);
        }
    }
}
