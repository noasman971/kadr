//! The project being edited on the phone (decision record 0047).
//!
//! It is the desktop's editing layer (`kadr_app_backend`): the same edit
//! requests, history and project view, the project saved after every change.
//! A project starts from one or several videos and photos, the first video
//! setting its format (decision record 0146); the main track is magnetic, so the front end splits with `splitClips`, deletes with
//! `removeClips` and `closeGaps`, and trims with `rippleTrimClip`.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use kadr_app_backend::command_error::{CommandError, CommandResult, ErrorCode};
use kadr_app_backend::editing::{MediaPlacement, import_and_place_media_files};
use kadr_app_backend::export_job::{
    ExportFileFormat, ExportJobs, ExportQuality, ExportSettings, ExportSize, ExportVideoCodec,
};
use kadr_app_backend::lock_shared;
use kadr_app_backend::open_project::OpenProject;
use kadr_core::history::EditSession;
use kadr_core::ids::MediaAssetId;
use kadr_core::media_asset::{MediaAssetDescription, PictureSize};
use kadr_core::project::{Project, ProjectSettings};
use kadr_engine::MediaBackend;
use serde::{Deserialize, Serialize};

/// The project being edited, if any, and the export slot.
#[derive(Default)]
pub struct Editor {
    open_project: Mutex<Option<OpenProject>>,
    exports: ExportJobs,
}

impl Editor {
    /// The open project, locked.
    pub fn lock(&self) -> MutexGuard<'_, Option<OpenProject>> {
        lock_shared(&self.open_project)
    }

    /// Runs `change` on the open project.
    ///
    /// # Errors
    ///
    /// When no project is open, or `change`'s own error.
    pub fn with_open_project<Output>(
        &self,
        change: impl FnOnce(&mut OpenProject) -> CommandResult<Output>,
    ) -> CommandResult<Output> {
        let mut open_project = self.lock();
        let open_project = open_project
            .as_mut()
            .ok_or_else(CommandError::no_project_open)?;
        change(open_project)
    }

    /// Makes `project` the open one (`None`: closes it), and only that: the app's
    /// commands go through `MobileState::replace_project`, which also stops and
    /// frees what the project left was using.
    pub fn replace(&self, project: Option<OpenProject>) {
        *self.lock() = project;
    }

    /// The export slot.
    pub fn exports(&self) -> &ExportJobs {
        &self.exports
    }
}

/// The files chosen together that can be edited, and the ones left out.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadFiles {
    /// What each file that can be read is, in the order chosen.
    pub descriptions: Vec<MediaAssetDescription>,
    /// The names of the files that cannot be read.
    pub left_out: Vec<String>,
}

/// Reads what `file_paths` are, in that order. One file that cannot be read
/// does not hold back the others chosen with it: it is left out, and named.
///
/// # Errors
///
/// When there is no file, or none of them can be read (the first one's error).
pub fn read_files(backend: &dyn MediaBackend, file_paths: &[PathBuf]) -> CommandResult<ReadFiles> {
    let mut files = ReadFiles {
        descriptions: Vec::new(),
        left_out: Vec::new(),
    };
    let mut first_error = None;
    for file_path in file_paths {
        match backend.probe(file_path) {
            Ok(description) => files.descriptions.push(description),
            Err(error) => {
                files.left_out.push(name_of(file_path));
                first_error.get_or_insert_with(|| {
                    CommandError::new(ErrorCode::MediaUnreadable, error).about_file(file_path)
                });
            }
        }
    }
    if files.descriptions.is_empty() {
        return Err(first_error.unwrap_or_else(|| {
            CommandError::new(ErrorCode::MediaUnreadable, "no file was chosen")
        }));
    }
    Ok(files)
}

/// The file's name, without its folder.
fn name_of(file_path: &Path) -> String {
    file_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Builds the project the videos and photos `files` start: one after the other
/// on the main track, the project's format (size and frame rate) following the
/// first video, saved as a new file at `project_path` and opened with an empty
/// history. With photos only, the project is upright or lying like the first
/// one. Files with no pictures (a sound) are left out too.
///
/// # Errors
///
/// When none of the files has pictures, or the project cannot be saved.
pub fn create_project_from_files(
    files: ReadFiles,
    project_path: PathBuf,
) -> CommandResult<(OpenProject, Vec<String>)> {
    let ReadFiles {
        descriptions,
        mut left_out,
    } = files;
    let (shown, silent): (Vec<_>, Vec<_>) = descriptions
        .into_iter()
        .partition(|description| description.picture_size.is_some());
    left_out.extend(
        silent
            .iter()
            .map(|description| name_of(&description.file_path)),
    );
    let first_size = shown
        .first()
        .and_then(|description| description.picture_size)
        .ok_or_else(|| {
            CommandError::new(
                ErrorCode::MediaUnreadable,
                format!("{} has no pictures to edit", left_out.join(", ")),
            )
        })?;
    let mut settings = ProjectSettings::landscape_1080p();
    if first_size.height_in_pixels > first_size.width_in_pixels {
        settings.canvas_size = PictureSize {
            width_in_pixels: settings.canvas_size.height_in_pixels,
            height_in_pixels: settings.canvas_size.width_in_pixels,
        };
    }
    let mut session = EditSession::new(Project::new(settings)).map_err(CommandError::internal)?;
    let mut adopts_first_video_format = true;
    import_and_place_media_files(
        &mut session,
        &mut adopts_first_video_format,
        shown,
        MediaPlacement::AtEndOfFirstTrack,
    )?;
    let open_project =
        OpenProject::create_with_project(project_path, session.project().clone(), false)?;
    Ok((open_project, left_out))
}

/// The project one video starts ([`create_project_from_files`]).
///
/// # Errors
///
/// When the file has no pictures the backend reads, or the project cannot be
/// saved.
pub fn create_project_from_video(
    backend: &dyn MediaBackend,
    video_path: &Path,
    project_path: PathBuf,
) -> CommandResult<OpenProject> {
    let files = read_files(backend, &[video_path.to_path_buf()])?;
    create_project_from_files(files, project_path).map(|(open_project, _)| open_project)
}

/// The file of `project`'s media `media_id`, whose thumbnails the touch
/// timeline shows (decision 0049).
///
/// # Errors
///
/// When the project has no such media: a number of another project's, whose
/// media numbers start again at 1.
pub fn media_file_path(project: &Project, media_id: MediaAssetId) -> CommandResult<PathBuf> {
    project
        .media_asset(media_id)
        .map(|media_asset| media_asset.description.file_path.clone())
        .ok_or_else(|| {
            CommandError::new(
                ErrorCode::PreviewFailed,
                format!("media {media_id} does not exist in the open project"),
            )
        })
}

/// What the phone exports (decision records 0047, 0126 and 0152).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MobileExportFormat {
    /// The video: H.264 (or HEVC) in MP4.
    #[default]
    Mp4,
    /// The sound alone, in MP3 (LAME, compiled into Kadr on Android).
    Mp3,
    /// An animated GIF, without sound.
    Gif,
    /// The picture at the playhead, lossless.
    Png,
    /// The picture at the playhead, compressed.
    Jpeg,
}

impl MobileExportFormat {
    /// The export file's extension.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mp3 => "mp3",
            Self::Gif => "gif",
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }

    /// Whether the export draws the whole timeline, which takes minutes and as
    /// many of the phone's codecs as it gives an app: the proxies wait for its
    /// end. The sound alone and one picture leave them going.
    pub const fn draws_the_timeline(self) -> bool {
        matches!(self, Self::Mp4 | Self::Gif)
    }
}

/// The settings of an export in `format`: an MP4 (H.264) at the project's size
/// and the recommended quality, with the phone's hardware encoder; the sound
/// alone, in MP3 (the size and codec are then left unused); a GIF of the
/// whole timeline; or the first frame's picture. The export sheet's choices
/// (`export_choices.rs`) change them afterwards.
pub fn export_settings(format: MobileExportFormat, file_path: PathBuf) -> ExportSettings {
    ExportSettings {
        file_path,
        format: match format {
            MobileExportFormat::Mp4 => ExportFileFormat::Mp4,
            MobileExportFormat::Mp3 => ExportFileFormat::Mp3,
            MobileExportFormat::Gif => ExportFileFormat::Gif,
            MobileExportFormat::Png => ExportFileFormat::Png,
            MobileExportFormat::Jpeg => ExportFileFormat::Jpeg,
        },
        size: ExportSize::Project,
        frame_rate: None,
        video_codec: ExportVideoCodec::H264,
        quality: ExportQuality::Recommended,
        custom_megabits_per_second: 0.0,
        gif_shorter_side_in_pixels: kadr_engine::DEFAULT_GIF_SHORTER_SIDE_IN_PIXELS,
        gif_frames_per_second: kadr_engine::DEFAULT_GIF_FRAMES_PER_SECOND,
        gif_range: None,
        picture_time_ticks: 0,
        uses_hardware_encoder: true,
        copies_unchanged_parts: false,
        replaces_existing_file: false,
    }
}
