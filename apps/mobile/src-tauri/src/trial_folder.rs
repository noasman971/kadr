//! The trial's folder: the videos the app can open, the measurement request a
//! script leaves there, and the measurement reports.
//!
//! On Android it is the app's own `Movies` folder on the shared storage,
//! `/sdcard/Android/data/org.kadr.mobile/files/Movies` (what `getExternalFilesDir`
//! gives): the app needs no permission to read it, and `adb push` and
//! `adb shell cat` reach it on any phone, with release builds too (`run-as`
//! needs a debuggable build). On the computer it is `trial` in the app's local
//! data folder, or the folder named by `KADR_MOBILE_TRIAL_FOLDER`.
//!
//! | Path | What |
//! |---|---|
//! | `*.mp4`, `*.mov`, … | The videos listed by the app |
//! | `measure-request.json` | A measurement to run when the app starts (taken, then deleted) |
//! | `measurements/<name>.json` | The measurement reports |
//! | `measurements/<name>.failed` | Why the measurement `<name>` failed (text), so a waiting script stops waiting |
//! | `proxies/` | The videos' proxies ([`crate::proxy_maker`]), and what each was made from |
//!
//! The front end only ever names files: a name with a folder in it is refused,
//! so nothing outside this folder can be read or written.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::command_error::{CommandError, CommandResult, ErrorCode};

/// The file a script writes to ask for a measurement when the app starts.
pub const MEASUREMENT_REQUEST_FILE_NAME: &str = "measure-request.json";
/// The folder, inside the trial folder, where reports go.
pub const MEASUREMENTS_FOLDER_NAME: &str = "measurements";
/// The folder, inside the trial folder, where the videos' proxies go.
pub const PROXIES_FOLDER_NAME: &str = "proxies";
/// File extensions listed as videos (compared without case).
const VIDEO_EXTENSIONS: [&str; 7] = ["mp4", "m4v", "mov", "mkv", "webm", "3gp", "avi"];
/// The longest name accepted for a report (`scripts/run-android-trial.ps1`
/// shortens the names it makes to fit).
pub const LONGEST_REPORT_NAME: usize = 100;
/// A report's file extension.
const REPORT_EXTENSION: &str = "json";
/// The file extension saying a measurement failed.
const FAILURE_EXTENSION: &str = "failed";

/// A video of the trial folder, as the front end lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrialVideo {
    /// The file's name, which is how the front end opens it.
    pub name: String,
    /// The file's size.
    pub size_in_bytes: u64,
}

/// What the trial folder holds, for the front end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrialFolderListing {
    /// Where the folder is, to tell the user where to copy videos.
    pub folder: String,
    /// Its videos, by name.
    pub videos: Vec<TrialVideo>,
}

/// The trial folder.
#[derive(Debug, Clone)]
pub struct TrialFolder {
    root: PathBuf,
}

impl TrialFolder {
    /// The trial folder at `root`, created if it does not exist yet.
    ///
    /// # Errors
    ///
    /// When the folder cannot be created.
    pub fn create(root: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    /// Where the folder is.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where the videos' proxies go (created when the first one is made).
    pub fn proxies_folder(&self) -> PathBuf {
        self.root.join(PROXIES_FOLDER_NAME)
    }

    /// The videos in the folder, sorted by name.
    ///
    /// # Errors
    ///
    /// When the folder cannot be read.
    pub fn list(&self) -> CommandResult<TrialFolderListing> {
        let mut videos = Vec::new();
        for entry in fs::read_dir(&self.root).map_err(files_failed)? {
            let entry = entry.map_err(files_failed)?;
            let metadata = entry.metadata().map_err(files_failed)?;
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if metadata.is_file() && is_video_name(&name) {
                videos.push(TrialVideo {
                    name,
                    size_in_bytes: metadata.len(),
                });
            }
        }
        videos.sort_by(|first, second| first.name.cmp(&second.name));
        Ok(TrialFolderListing {
            folder: self.root.display().to_string(),
            videos,
        })
    }

    /// The path of the video called `name`.
    ///
    /// # Errors
    ///
    /// When `name` is not a plain video file name, or no such video exists.
    pub fn video_path(&self, name: &str) -> CommandResult<PathBuf> {
        check_plain_file_name(name)?;
        if !is_video_name(name) {
            return Err(CommandError::new(
                ErrorCode::InvalidName,
                format!("{name} is not a video file name"),
            ));
        }
        let path = self.root.join(name);
        if !path.is_file() {
            return Err(CommandError::new(
                ErrorCode::VideoNotFound,
                format!("no video called {name} in {}", self.root.display()),
            ));
        }
        Ok(path)
    }

    /// The measurement request a script left, if any; it is deleted, so it runs
    /// once.
    ///
    /// # Errors
    ///
    /// When the request exists but cannot be read or deleted.
    pub fn take_measurement_request(&self) -> CommandResult<Option<String>> {
        let path = self.root.join(MEASUREMENT_REQUEST_FILE_NAME);
        let request = match fs::read_to_string(&path) {
            Ok(request) => request,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(files_failed(error)),
        };
        fs::remove_file(&path).map_err(files_failed)?;
        Ok(Some(request))
    }

    /// Writes a measurement report as `measurements/<report_name>.json` and
    /// returns its path. The file is written next to its final name first, so a
    /// script waiting for it never reads half a report.
    ///
    /// # Errors
    ///
    /// When `report_name` is not a plain name, or the file cannot be written.
    pub fn save_measurement_report(
        &self,
        report_name: &str,
        report_text: &str,
    ) -> CommandResult<PathBuf> {
        self.write_measurement_file(report_name, REPORT_EXTENSION, report_text)
    }

    /// Writes why the measurement `report_name` failed as
    /// `measurements/<report_name>.failed` and returns its path: a script waiting
    /// for the report finds it instead of waiting until it gives up.
    ///
    /// # Errors
    ///
    /// When `report_name` is not a plain name, or the file cannot be written.
    pub fn save_measurement_failure(
        &self,
        report_name: &str,
        message: &str,
    ) -> CommandResult<PathBuf> {
        self.write_measurement_file(report_name, FAILURE_EXTENSION, message)
    }

    /// Writes `measurements/<report_name>.<extension>` through a partial file,
    /// renamed once complete.
    fn write_measurement_file(
        &self,
        report_name: &str,
        extension: &str,
        text: &str,
    ) -> CommandResult<PathBuf> {
        check_report_name(report_name)?;
        let folder = self.root.join(MEASUREMENTS_FOLDER_NAME);
        fs::create_dir_all(&folder).map_err(files_failed)?;
        let path = folder.join(format!("{report_name}.{extension}"));
        let partial_path = folder.join(format!("{report_name}.{extension}.partial"));
        fs::write(&partial_path, text).map_err(files_failed)?;
        fs::rename(&partial_path, &path).map_err(files_failed)?;
        Ok(path)
    }
}

/// Whether `name` ends with a video extension.
fn is_video_name(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            VIDEO_EXTENSIONS
                .iter()
                .any(|video_extension| extension.eq_ignore_ascii_case(video_extension))
        })
}

/// Refuses names that would reach outside the folder.
fn check_plain_file_name(name: &str) -> CommandResult<()> {
    let is_plain =
        !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0']);
    if is_plain {
        Ok(())
    } else {
        Err(CommandError::new(
            ErrorCode::InvalidName,
            format!("{name:?} is not a plain file name"),
        ))
    }
}

/// Report names are short and made of letters, digits, `-`, `_` and `.`.
fn check_report_name(name: &str) -> CommandResult<()> {
    let is_valid = !name.is_empty()
        && name.len() <= LONGEST_REPORT_NAME
        && !name.starts_with('.')
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "-_.".contains(character));
    if is_valid {
        Ok(())
    } else {
        Err(CommandError::new(
            ErrorCode::InvalidName,
            format!(
                "{name:?} is not a report name: use up to {LONGEST_REPORT_NAME} letters, digits, '-', '_' or '.'"
            ),
        ))
    }
}

fn files_failed(error: io::Error) -> CommandError {
    CommandError::new(ErrorCode::FilesFailed, error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_with(files: &[&str]) -> (tempfile::TempDir, TrialFolder) {
        let temporary = tempfile::tempdir().unwrap();
        let folder = TrialFolder::create(temporary.path().join("trial")).unwrap();
        for file in files {
            fs::write(folder.root().join(file), b"12345").unwrap();
        }
        (temporary, folder)
    }

    #[test]
    fn lists_only_videos_sorted_by_name() {
        let (_temporary, folder) =
            folder_with(&["b.MP4", "a.mov", "notes.txt", MEASUREMENT_REQUEST_FILE_NAME]);
        fs::create_dir(folder.root().join("folder.mp4")).unwrap();

        let listing = folder.list().unwrap();

        let names: Vec<_> = listing
            .videos
            .iter()
            .map(|video| video.name.as_str())
            .collect();
        assert_eq!(names, ["a.mov", "b.MP4"]);
        assert_eq!(listing.videos[0].size_in_bytes, 5);
    }

    #[test]
    fn opens_only_plain_names_of_existing_videos() {
        let (_temporary, folder) = folder_with(&["clip.mp4", "notes.txt"]);

        assert!(folder.video_path("clip.mp4").is_ok());
        for refused in [
            "../clip.mp4",
            "sub/clip.mp4",
            "..",
            "",
            "C:clip.mp4",
            "notes.txt",
        ] {
            let error = folder.video_path(refused).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidName, "{refused}");
        }
        assert_eq!(
            folder.video_path("missing.mp4").unwrap_err().code,
            ErrorCode::VideoNotFound
        );
    }

    #[test]
    fn a_measurement_request_is_taken_once() {
        let (_temporary, folder) = folder_with(&[]);
        assert_eq!(folder.take_measurement_request().unwrap(), None);

        fs::write(
            folder.root().join(MEASUREMENT_REQUEST_FILE_NAME),
            r#"{"video":"a.mp4"}"#,
        )
        .unwrap();

        assert_eq!(
            folder.take_measurement_request().unwrap().as_deref(),
            Some(r#"{"video":"a.mp4"}"#)
        );
        assert_eq!(folder.take_measurement_request().unwrap(), None);
    }

    #[test]
    fn reports_go_to_the_measurements_folder_under_safe_names() {
        let (_temporary, folder) = folder_with(&[]);

        let path = folder
            .save_measurement_report("run-2026-12-04_12.00", "{}")
            .unwrap();

        assert_eq!(
            path,
            folder
                .root()
                .join(MEASUREMENTS_FOLDER_NAME)
                .join("run-2026-12-04_12.00.json")
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}");
        let too_long = "a".repeat(LONGEST_REPORT_NAME + 1);
        for refused in ["../escape", "a/b", ".hidden", "", "with space", &too_long] {
            assert_eq!(
                folder
                    .save_measurement_report(refused, "{}")
                    .unwrap_err()
                    .code,
                ErrorCode::InvalidName,
                "{refused}"
            );
        }
    }

    #[test]
    fn a_failed_measurement_leaves_its_reason_beside_where_its_report_would_be() {
        let (_temporary, folder) = folder_with(&[]);

        let path = folder
            .save_measurement_failure("run-1", "no video called a.mp4")
            .unwrap();

        assert_eq!(
            path,
            folder
                .root()
                .join(MEASUREMENTS_FOLDER_NAME)
                .join("run-1.failed")
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "no video called a.mp4");
        assert_eq!(
            folder
                .save_measurement_failure("../escape", "")
                .unwrap_err()
                .code,
            ErrorCode::InvalidName
        );
    }
}
