//! The app's folder and what the editor keeps there (decision records 0047 and
//! 0048).
//!
//! On Android it is the app's own folder on the shared storage,
//! `/sdcard/Android/data/org.kadr.mobile/files` (what `getExternalFilesDir`
//! gives): the app needs no permission there, and `adb` reaches it for tests and
//! measurements, release builds included. On the computer it is the app's local
//! data folder, or the folder named by `KADR_MOBILE_APP_FOLDER`.
//!
//! | Folder | What |
//! |---|---|
//! | `Projects/<name>.kadr` | The projects, saved after every change |
//! | `Media/` | The videos the projects show: copies of the videos picked on the phone (decision 0048), or videos put there by hand (the computer, tests); and the sounds found on the internet, each with its `<file>.credit.json` (decision 0156) |
//! | `Exports/<name>.mp4`, `<name>.mp3` | The exported videos and sounds, until they are moved into the phone's gallery (decision 0049) |
//! | `Proxies/` | The videos' proxies ([`crate::proxy_maker`], decision 0046) |
//! | `Overviews/` | The timeline's thumbnails and waveforms, made once (decision 0077); the cache makes the folder itself |
//! | `SpeechModels/` | The automatic subtitles' speech models, downloaded only once the user agreed (decision 0125) |
//! | `title-style-presets.json` | The title looks saved from the text sheet, for every project (decisions 0091 and 0155) |
//!
//! The front end names projects and videos by file name only: a name with a
//! folder in it is refused, so nothing outside these folders is opened.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use kadr_app_backend::command_error::{CommandError, CommandResult, ErrorCode};
use kadr_app_backend::open_project::PROJECT_FILE_EXTENSION;
use kadr_engine::title_style_presets::TITLE_STYLE_PRESETS_FILE_NAME;
use serde::Serialize;

use crate::editor::MobileExportFormat;
use crate::picture_commands::LOOKS_FOLDER_NAME;
use crate::trial_folder::is_video_name;

/// The projects' folder.
pub const PROJECTS_FOLDER_NAME: &str = "Projects";
/// The folder of the videos the projects show.
pub const MEDIA_FOLDER_NAME: &str = "Media";
/// The exports' folder.
pub const EXPORTS_FOLDER_NAME: &str = "Exports";
/// The proxies' folder.
pub const PROXIES_FOLDER_NAME: &str = "Proxies";
/// The folder of the thumbnails and waveforms kept for the next time.
pub const OVERVIEWS_FOLDER_NAME: &str = "Overviews";
/// The speech models' folder.
pub const SPEECH_MODELS_FOLDER_NAME: &str = "SpeechModels";
/// The folder of files read once and deleted: an `.srt` file being imported
/// (decision record 0143).
pub const IMPORTS_FOLDER_NAME: &str = "Imports";
/// What the name of a file still being written ends with, by folder: a copy of
/// a chosen file (`PickedFileNames.kt`), an export and a proxy
/// (`kadr-engine`, which give the file its own name once it is whole). The
/// speech models are left out: a download cut short goes on where it stopped.
const UNFINISHED_FILES: [(&str, &str); 5] = [
    (MEDIA_FOLDER_NAME, ".part"),
    (IMPORTS_FOLDER_NAME, ".part"),
    (LOOKS_FOLDER_NAME, ".part"),
    (EXPORTS_FOLDER_NAME, ".exporting"),
    (PROXIES_FOLDER_NAME, ".making"),
];
/// The extensions of exports: videos, sounds, GIFs and pictures
/// ([`crate::editor::MobileExportFormat`]).
const EXPORT_EXTENSIONS: [&str; 5] = ["mp4", "mp3", "gif", "png", "jpg"];
/// The name a project gets when its video's name gives none.
const UNNAMED_PROJECT: &str = "Video";
/// The longest project name, in bytes: a file name takes 255, and exports add
/// a number and an extension to the project's name.
const LONGEST_PROJECT_NAME_IN_BYTES: usize = 200;
/// What no file name may hold on Android's shared storage or on Windows,
/// where the user may copy a project.
const CHARACTERS_REFUSED_IN_NAMES: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

/// A project of the projects' folder, as the home screen lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    /// The file's name, which is how the front end opens it.
    pub file_name: String,
    /// The project's name: the file's name without its extension.
    pub name: String,
    /// When it was last saved, in milliseconds since 1970 (0 when unknown).
    pub saved_at_milliseconds: u64,
}

/// A video of the media folder, which a new project can start from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaVideo {
    /// The file's name, which is how the front end names it.
    pub file_name: String,
    /// The file's size.
    pub size_in_bytes: u64,
}

/// The app's folder.
#[derive(Debug, Clone)]
pub struct AppFolders {
    root: PathBuf,
}

impl AppFolders {
    /// The app's folder at `root`, with its six folders created if they do not
    /// exist yet.
    ///
    /// # Errors
    ///
    /// When a folder cannot be created.
    pub fn create(root: PathBuf) -> io::Result<Self> {
        let folders = Self { root };
        for folder in [
            folders.projects_folder(),
            folders.media_folder(),
            folders.exports_folder(),
            folders.proxies_folder(),
            folders.speech_models_folder(),
            folders.imports_folder(),
        ] {
            fs::create_dir_all(folder)?;
        }
        Ok(folders)
    }

    /// Deletes the files that copies, exports and proxies left half written when
    /// the app was closed in the middle of them, and answers how many bytes that
    /// frees. Call it when the app starts, before anything can write there.
    pub fn delete_unfinished_files(&self) -> u64 {
        let mut freed_bytes = 0;
        for (folder_name, unfinished_ending) in UNFINISHED_FILES {
            let folder = self.root.join(folder_name);
            // A folder made later (the colour looks') has nothing to delete.
            for (file_name, metadata) in files_of(&folder).unwrap_or_default() {
                if file_name.ends_with(unfinished_ending)
                    && fs::remove_file(folder.join(&file_name)).is_ok()
                {
                    freed_bytes += metadata.len();
                }
            }
        }
        freed_bytes
    }

    /// The finished exports still in the app's folder, by name. When the app
    /// starts, on a phone with a gallery, they are the ones an earlier run had no
    /// time to move there.
    pub fn finished_exports(&self) -> Vec<PathBuf> {
        let mut exports: Vec<PathBuf> = files_of(&self.exports_folder())
            .unwrap_or_default()
            .into_iter()
            .filter(|(file_name, _)| is_export_name(file_name))
            .map(|(file_name, _)| self.exports_folder().join(file_name))
            .collect();
        exports.sort();
        exports
    }

    /// Where the app's folder is.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where the projects are.
    pub fn projects_folder(&self) -> PathBuf {
        self.root.join(PROJECTS_FOLDER_NAME)
    }

    /// Where the videos the projects show are.
    pub fn media_folder(&self) -> PathBuf {
        self.root.join(MEDIA_FOLDER_NAME)
    }

    /// Where exports go.
    pub fn exports_folder(&self) -> PathBuf {
        self.root.join(EXPORTS_FOLDER_NAME)
    }

    /// Where the videos' proxies go.
    pub fn proxies_folder(&self) -> PathBuf {
        self.root.join(PROXIES_FOLDER_NAME)
    }

    /// Where the timeline's thumbnails and waveforms are kept.
    pub fn overviews_folder(&self) -> PathBuf {
        self.root.join(OVERVIEWS_FOLDER_NAME)
    }

    /// Where the speech models go once downloaded.
    pub fn speech_models_folder(&self) -> PathBuf {
        self.root.join(SPEECH_MODELS_FOLDER_NAME)
    }

    /// The file of the title looks saved on this phone; it does not exist
    /// before the first one.
    pub fn title_styles_file(&self) -> PathBuf {
        self.root.join(TITLE_STYLE_PRESETS_FILE_NAME)
    }

    /// Where a file chosen to be read once (an `.srt` file) is copied, apart
    /// from the projects' videos: it is deleted once read.
    pub fn imports_folder(&self) -> PathBuf {
        self.root.join(IMPORTS_FOLDER_NAME)
    }

    /// The path of the imports folder's file called `file_name`.
    ///
    /// # Errors
    ///
    /// When `file_name` is not a plain file name, or no such file exists.
    pub fn imports_folder_file_path(&self, file_name: &str) -> CommandResult<PathBuf> {
        if !is_plain_file_name(file_name) {
            return Err(CommandError::new(
                ErrorCode::SubtitlesUnreadable,
                format!("{file_name} is not the name of a file being imported"),
            ));
        }
        let path = self.imports_folder().join(file_name);
        if !path.is_file() {
            return Err(CommandError::new(
                ErrorCode::SubtitlesUnreadable,
                format!("no file called {file_name} is being imported"),
            )
            .about_file(&path));
        }
        Ok(path)
    }

    /// The projects, the last saved first.
    ///
    /// # Errors
    ///
    /// When the folder cannot be read.
    pub fn list_projects(&self) -> CommandResult<Vec<ProjectSummary>> {
        let mut projects = Vec::new();
        for (file_name, metadata) in files_of(&self.projects_folder())? {
            let path = Path::new(&file_name);
            if !has_extension(path, PROJECT_FILE_EXTENSION) {
                continue;
            }
            let name = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();
            let saved_at_milliseconds = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |since| {
                    u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
                });
            projects.push(ProjectSummary {
                file_name,
                name,
                saved_at_milliseconds,
            });
        }
        projects.sort_by(|first, second| {
            second
                .saved_at_milliseconds
                .cmp(&first.saved_at_milliseconds)
                .then_with(|| first.name.cmp(&second.name))
        });
        Ok(projects)
    }

    /// The path of the project file called `file_name`.
    ///
    /// # Errors
    ///
    /// When `file_name` is not a plain project file name, or no such project
    /// exists.
    pub fn project_path(&self, file_name: &str) -> CommandResult<PathBuf> {
        if !is_plain_file_name(file_name)
            || !has_extension(Path::new(file_name), PROJECT_FILE_EXTENSION)
        {
            return Err(CommandError::new(
                ErrorCode::ProjectFileUnreadable,
                format!("{file_name} is not the name of a project file in the app's folder"),
            ));
        }
        let path = self.projects_folder().join(file_name);
        if !path.is_file() {
            return Err(CommandError::new(
                ErrorCode::ProjectFileUnreadable,
                format!("no project called {file_name}"),
            )
            .about_file(&path));
        }
        Ok(path)
    }

    /// Renames the project file `file_name` to `new_name`, without the spaces
    /// around it, and answers its new file name. When it was last saved does
    /// not change.
    ///
    /// # Errors
    ///
    /// When the project does not exist, when no file can be called that, or
    /// when another project has that name, whatever its capitals (the phone's
    /// storage does not tell them apart).
    pub fn rename_project(&self, file_name: &str, new_name: &str) -> CommandResult<String> {
        let path = self.project_path(file_name)?;
        let new_name = new_name.trim();
        if !is_project_name(new_name) {
            return Err(CommandError::new(
                ErrorCode::ProjectFileNotSaved,
                format!("a project cannot be called {new_name:?}"),
            ));
        }
        let new_file_name = format!("{new_name}.{PROJECT_FILE_EXTENSION}");
        let is_taken = files_of(&self.projects_folder())?.iter().any(|(other, _)| {
            other != file_name && other.to_lowercase() == new_file_name.to_lowercase()
        });
        if is_taken {
            return Err(CommandError::new(
                ErrorCode::ProjectNameTaken,
                format!("another project is called {new_name}"),
            )
            .about_file(Path::new(new_name)));
        }
        fs::rename(&path, self.projects_folder().join(&new_file_name)).map_err(|error| {
            CommandError::new(ErrorCode::ProjectFileNotSaved, error).about_file(&path)
        })?;
        Ok(new_file_name)
    }

    /// Deletes the project file `file_name`, for good. The media it uses stay:
    /// other projects may show them.
    ///
    /// # Errors
    ///
    /// When the project does not exist or cannot be deleted.
    pub fn delete_project(&self, file_name: &str) -> CommandResult<()> {
        let path = self.project_path(file_name)?;
        fs::remove_file(&path).map_err(|error| {
            CommandError::new(ErrorCode::ProjectFileNotSaved, error).about_file(&path)
        })
    }

    /// A path for a new project named after the video `video_path`, with a
    /// number added when the name is taken: `IMG_1234.kadr`, then
    /// `IMG_1234 (2).kadr`.
    pub fn new_project_path_for(&self, video_path: &Path) -> PathBuf {
        let name = video_path
            .file_stem()
            .map(|stem| stem.to_string_lossy().trim().to_string())
            .filter(|stem| !stem.is_empty())
            .unwrap_or_else(|| UNNAMED_PROJECT.to_string());
        free_path_in(&self.projects_folder(), &name, PROJECT_FILE_EXTENSION)
    }

    /// The videos of the media folder, sorted by name.
    ///
    /// # Errors
    ///
    /// When the folder cannot be read.
    pub fn list_media_videos(&self) -> CommandResult<Vec<MediaVideo>> {
        let mut videos: Vec<MediaVideo> = files_of(&self.media_folder())?
            .into_iter()
            .filter(|(file_name, _)| is_video_name(file_name))
            .map(|(file_name, metadata)| MediaVideo {
                file_name,
                size_in_bytes: metadata.len(),
            })
            .collect();
        videos.sort_by(|first, second| first.file_name.cmp(&second.file_name));
        Ok(videos)
    }

    /// The path of the media folder's video called `file_name`.
    ///
    /// # Errors
    ///
    /// When `file_name` is not a plain video file name, or no such video exists.
    pub fn media_video_path(&self, file_name: &str) -> CommandResult<PathBuf> {
        if !is_plain_file_name(file_name) || !is_video_name(file_name) {
            return Err(CommandError::new(
                ErrorCode::MediaUnreadable,
                format!("{file_name} is not the name of a video in the app's media folder"),
            ));
        }
        let path = self.media_folder().join(file_name);
        if !path.is_file() {
            return Err(CommandError::new(
                ErrorCode::MediaUnreadable,
                format!("no video called {file_name} in the app's media folder"),
            )
            .about_file(&path));
        }
        Ok(path)
    }

    /// The path of the media folder's file called `file_name`, whatever its
    /// kind: a video, a photo or a sound, which the media backend's probe tells
    /// apart (decision record 0141).
    ///
    /// # Errors
    ///
    /// When `file_name` is not a plain file name, or no such file exists.
    pub fn media_folder_file_path(&self, file_name: &str) -> CommandResult<PathBuf> {
        if !is_plain_file_name(file_name) {
            return Err(CommandError::new(
                ErrorCode::MediaUnreadable,
                format!("{file_name} is not the name of a file in the app's media folder"),
            ));
        }
        let path = self.media_folder().join(file_name);
        if !path.is_file() {
            return Err(CommandError::new(
                ErrorCode::MediaUnreadable,
                format!("no file called {file_name} in the app's media folder"),
            )
            .about_file(&path));
        }
        Ok(path)
    }

    /// The path of the exports' folder's video or sound called `file_name`.
    ///
    /// # Errors
    ///
    /// When `file_name` is not a plain MP4 or MP3 file name, or no such export
    /// exists (moved into the gallery already, say).
    pub fn export_path(&self, file_name: &str) -> CommandResult<PathBuf> {
        let path = self.export_path_named(file_name)?;
        if !path.is_file() {
            return Err(CommandError::new(
                ErrorCode::ExportFailed,
                format!("no export called {file_name} in the app's folder"),
            )
            .about_file(&path));
        }
        Ok(path)
    }

    /// Where the export called `file_name` is, or was before it was moved into
    /// the gallery.
    ///
    /// # Errors
    ///
    /// When `file_name` is not a plain file name of an export.
    pub fn export_path_named(&self, file_name: &str) -> CommandResult<PathBuf> {
        if !is_plain_file_name(file_name) || !is_export_name(file_name) {
            return Err(CommandError::new(
                ErrorCode::ExportFailed,
                format!("{file_name} is not the name of an export in the app's folder"),
            ));
        }
        Ok(self.exports_folder().join(file_name))
    }

    /// A path for the export of the project `project_name` in `format`, with a
    /// number added when the name is taken.
    pub fn new_export_path_for(&self, project_name: &str, format: MobileExportFormat) -> PathBuf {
        free_path_in(&self.exports_folder(), project_name, format.extension())
    }
}

/// `<folder>/<name>.<extension>`, or `<name> (2).<extension>`, `(3)` and so on,
/// the first that does not exist.
pub fn free_path_in(folder: &Path, name: &str, extension: &str) -> PathBuf {
    let first = folder.join(format!("{name}.{extension}"));
    if !first.exists() {
        return first;
    }
    (2_u32..)
        .map(|number| folder.join(format!("{name} ({number}).{extension}")))
        .find(|path| !path.exists())
        .unwrap_or(first)
}

/// The plain files of `folder`, with their metadata; names that are not valid
/// text are left out.
fn files_of(folder: &Path) -> CommandResult<Vec<(String, fs::Metadata)>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).map_err(files_failed)? {
        let entry = entry.map_err(files_failed)?;
        let metadata = entry.metadata().map_err(files_failed)?;
        if let (true, Some(name)) = (metadata.is_file(), entry.file_name().to_str()) {
            files.push((name.to_string(), metadata));
        }
    }
    Ok(files)
}

/// Whether `path` ends with `.<extension>`, compared without case.
fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .and_then(|found| found.to_str())
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

/// Whether an export can be called `file_name`, by its extension.
fn is_export_name(file_name: &str) -> bool {
    EXPORT_EXTENSIONS
        .iter()
        .any(|extension| has_extension(Path::new(file_name), extension))
}

/// Whether `name` names a file without any folder: not empty, no separator,
/// not `.` or `..`.
fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':'])
}

/// Whether a project can be called `name` (already without spaces around it):
/// not empty, not too long, not hidden, and nothing file systems refuse.
fn is_project_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= LONGEST_PROJECT_NAME_IN_BYTES
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains(|letter: char| {
            letter.is_control() || CHARACTERS_REFUSED_IN_NAMES.contains(&letter)
        })
}

fn files_failed(error: io::Error) -> CommandError {
    CommandError::new(ErrorCode::Internal, error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders() -> (tempfile::TempDir, AppFolders) {
        let root = tempfile::tempdir().unwrap();
        let folders = AppFolders::create(root.path().join("app")).unwrap();
        (root, folders)
    }

    #[test]
    fn creates_its_six_folders() {
        let (_root, folders) = folders();
        for folder in [
            folders.projects_folder(),
            folders.media_folder(),
            folders.exports_folder(),
            folders.proxies_folder(),
            folders.speech_models_folder(),
            folders.imports_folder(),
        ] {
            assert!(folder.is_dir(), "{} was not created", folder.display());
        }
    }

    #[test]
    fn a_new_project_takes_its_video_s_name_and_a_number_when_it_is_taken() {
        let (_root, folders) = folders();
        let video = folders.media_folder().join("IMG_1234.mp4");
        let first = folders.new_project_path_for(&video);
        assert_eq!(first, folders.projects_folder().join("IMG_1234.kadr"));
        fs::write(&first, "{}").unwrap();
        assert_eq!(
            folders.new_project_path_for(&video),
            folders.projects_folder().join("IMG_1234 (2).kadr")
        );
    }

    #[test]
    fn a_project_is_renamed_unless_the_name_is_taken_or_refused() {
        let (_root, folders) = folders();
        for name in ["Holidays", "Birthday"] {
            let path = folders.projects_folder().join(format!("{name}.kadr"));
            fs::write(path, name).unwrap();
        }
        let names = |folders: &AppFolders| {
            let mut names: Vec<String> = folders
                .list_projects()
                .unwrap()
                .into_iter()
                .map(|project| project.name)
                .collect();
            names.sort();
            names
        };

        let renamed = folders.rename_project("Holidays.kadr", "  Été 2026 ");
        assert_eq!(renamed.unwrap(), "Été 2026.kadr");
        assert_eq!(names(&folders), ["Birthday", "Été 2026"]);
        let moved = folders.projects_folder().join("Été 2026.kadr");
        assert_eq!(fs::read_to_string(moved).unwrap(), "Holidays");

        // Another project's name, whatever its capitals; its own is no clash.
        for taken in ["Birthday", "BIRTHDAY"] {
            assert_eq!(
                folders
                    .rename_project("Été 2026.kadr", taken)
                    .unwrap_err()
                    .code,
                ErrorCode::ProjectNameTaken,
                "{taken}"
            );
        }
        let recapitalised = folders.rename_project("Birthday.kadr", "birthday");
        assert_eq!(recapitalised.unwrap(), "birthday.kadr");
        assert!(folders.rename_project("birthday.kadr", "birthday").is_ok());

        let too_long = "a".repeat(LONGEST_PROJECT_NAME_IN_BYTES + 1);
        for refused in [
            "", "   ", "../out", "a/b", "a:b", ".hidden", "a\nb", &too_long,
        ] {
            assert_eq!(
                folders
                    .rename_project("birthday.kadr", refused)
                    .unwrap_err()
                    .code,
                ErrorCode::ProjectFileNotSaved,
                "{refused:?}"
            );
        }
        assert_eq!(names(&folders), ["birthday", "Été 2026"]);
    }

    #[test]
    fn a_deleted_project_leaves_its_videos_and_nothing_else_is_deleted() {
        let (_root, folders) = folders();
        let project = folders.projects_folder().join("Holidays.kadr");
        let video = folders.media_folder().join("Holidays.mp4");
        fs::write(&project, "{}").unwrap();
        fs::write(&video, "1").unwrap();

        for name in ["../Media/Holidays.mp4", "Holidays.mp4", "Missing.kadr"] {
            assert_eq!(
                folders.delete_project(name).unwrap_err().code,
                ErrorCode::ProjectFileUnreadable,
                "{name}"
            );
        }
        folders.delete_project("Holidays.kadr").unwrap();
        assert!(!project.exists());
        assert!(video.exists());
    }

    #[test]
    fn lists_projects_and_videos_and_opens_them_by_plain_name_only() {
        let (_root, folders) = folders();
        fs::write(folders.projects_folder().join("Holidays.kadr"), "{}").unwrap();
        fs::write(folders.projects_folder().join("notes.txt"), "").unwrap();
        fs::write(folders.media_folder().join("b.mov"), "12").unwrap();
        fs::write(folders.media_folder().join("a.MP4"), "1").unwrap();
        fs::write(folders.media_folder().join("song.mp3"), "1").unwrap();

        let projects = folders.list_projects().unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "Holidays");
        assert!(projects[0].saved_at_milliseconds > 0);
        assert!(folders.project_path("Holidays.kadr").is_ok());
        for name in ["../Holidays.kadr", "Holidays", "..", ""] {
            assert_eq!(
                folders.project_path(name).unwrap_err().code,
                ErrorCode::ProjectFileUnreadable,
                "{name}"
            );
        }
        assert_eq!(
            folders.project_path("Missing.kadr").unwrap_err().code,
            ErrorCode::ProjectFileUnreadable
        );

        let videos = folders.list_media_videos().unwrap();
        let names: Vec<&str> = videos
            .iter()
            .map(|video| video.file_name.as_str())
            .collect();
        assert_eq!(names, ["a.MP4", "b.mov"]);
        assert_eq!(videos[1].size_in_bytes, 2);
        assert!(folders.media_video_path("a.MP4").is_ok());
        for name in ["song.mp3", "../a.MP4", "C:a.MP4"] {
            assert_eq!(
                folders.media_video_path(name).unwrap_err().code,
                ErrorCode::MediaUnreadable,
                "{name}"
            );
        }
        assert_eq!(
            folders.media_video_path("c.mp4").unwrap_err().code,
            ErrorCode::MediaUnreadable
        );
    }

    #[test]
    fn exports_are_found_by_plain_name_only() {
        let (_root, folders) = folders();
        fs::write(folders.exports_folder().join("Holidays.mp4"), "").unwrap();
        fs::write(folders.exports_folder().join("Holidays.mp3"), "").unwrap();
        fs::write(folders.media_folder().join("Clip.mp4"), "").unwrap();
        for name in ["Holidays.mp4", "Holidays.mp3"] {
            assert_eq!(
                folders.export_path(name).unwrap(),
                folders.exports_folder().join(name)
            );
        }
        for name in [
            "../Media/Clip.mp4",
            "Holidays",
            "Holidays.kadr",
            "Missing.mp4",
            "",
        ] {
            assert_eq!(
                folders.export_path(name).unwrap_err().code,
                ErrorCode::ExportFailed,
                "{name}"
            );
        }
    }

    #[test]
    fn what_a_closed_app_left_half_written_is_deleted_and_nothing_else() {
        let (_root, folders) = folders();
        let looks = folders.root().join(LOOKS_FOLDER_NAME);
        fs::create_dir_all(&looks).unwrap();
        let unfinished = [
            folders.media_folder().join("VID_1.mp4.part"),
            folders.imports_folder().join("film.srt.part"),
            looks.join("warm.cube.part"),
            folders.exports_folder().join("Holidays.mp4.exporting"),
            folders.proxies_folder().join("1a2b.4242.making"),
        ];
        let kept = [
            folders.media_folder().join("VID_1.mp4"),
            folders.media_folder().join("part.mp4"),
            folders.exports_folder().join("Holidays.mp4"),
            folders.exports_folder().join("Birthday.mp3"),
            folders.proxies_folder().join("1a2b.mp4"),
            folders.projects_folder().join("Holidays.kadr"),
            // A download goes on where it stopped.
            folders.speech_models_folder().join("ggml-tiny.bin.part"),
        ];
        for path in unfinished.iter().chain(&kept) {
            fs::write(path, "123").unwrap();
        }
        assert_eq!(folders.delete_unfinished_files(), 15);
        assert!(unfinished.iter().all(|path| !path.exists()));
        assert!(kept.iter().all(|path| path.exists()));
        assert_eq!(folders.delete_unfinished_files(), 0);
        // Whole, and never moved into the gallery.
        assert_eq!(
            folders.finished_exports(),
            [
                folders.exports_folder().join("Birthday.mp3"),
                folders.exports_folder().join("Holidays.mp4"),
            ]
        );
    }

    #[test]
    fn an_export_moved_away_still_has_a_place() {
        let (_root, folders) = folders();
        assert!(folders.export_path("Holidays.mp4").is_err());
        assert_eq!(
            folders.export_path_named("Holidays.mp4").unwrap(),
            folders.exports_folder().join("Holidays.mp4")
        );
        for name in ["../Media/Clip.mp4", "Holidays", "Holidays.mp4.exporting"] {
            assert!(folders.export_path_named(name).is_err(), "{name}");
        }
    }

    #[test]
    fn an_export_is_named_after_its_project() {
        let (_root, folders) = folders();
        let first = folders.new_export_path_for("Holidays", MobileExportFormat::Mp4);
        assert_eq!(first, folders.exports_folder().join("Holidays.mp4"));
        fs::write(&first, "").unwrap();
        assert_eq!(
            folders.new_export_path_for("Holidays", MobileExportFormat::Mp4),
            folders.exports_folder().join("Holidays (2).mp4")
        );
        // The sound alone keeps the project's name: another extension.
        assert_eq!(
            folders.new_export_path_for("Holidays", MobileExportFormat::Mp3),
            folders.exports_folder().join("Holidays.mp3")
        );
    }
}
