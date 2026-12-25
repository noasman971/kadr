//! The export running in the background (docs/ux.md, "Export"): a video, an
//! animated GIF, the sound alone or a still picture (decision records 0100 to
//! 0102).
//!
//! One export at a time. It renders the project **as it was when it started**
//! (a snapshot), on its own thread, and reports to the front end through a
//! channel: progress a few times a second, then the result. The files it wrote
//! are remembered: only those can be shown in the explorer or played from the
//! app.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use kadr_core::commands::ChangeProjectSettings;
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::media_asset::PictureSize;
use kadr_core::project::Project;
use kadr_core::time::{TimeRange, Timestamp};
use kadr_engine::export_presets::{
    ExportPreset, ExportResolution, ExportSizeError, project_at_export_size,
};
use kadr_engine::{
    EncodingSpeed, ExportCancellation, ExportError, ExportProgress, ExportRequest, FileExport,
    GifExportRequest, PictureFileFormat, RendererPreference, SoundExportRequest, SoundFileFormat,
    StillPictureRequest, VideoCodec, VideoEncoderPreference, VideoQuality, check_file_export,
    export_file, gif_picture_size,
};
use kadr_media::{MediaBackend, MediaError};
use serde::{Deserialize, Serialize};

use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::editing::FrameRateChoice;
use crate::lock_shared;

/// Progress is sent at most this often.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);

/// The size of the exported video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportSize {
    /// The project's own canvas.
    Project,
    /// 1920 × 1080.
    Youtube1080p,
    /// 3840 × 2160.
    Youtube4k,
    /// 1080 × 1920.
    VerticalReelsShorts,
    /// 1080 × 1080.
    Square1080,
    /// The project's shape, its shorter side 480 pixels.
    Resolution480p,
    /// The project's shape, its shorter side 720 pixels.
    Resolution720p,
    /// The project's shape, its shorter side 1080 pixels.
    Resolution1080p,
    /// The project's shape, its shorter side 1440 pixels ("2K").
    Resolution1440p,
    /// The project's shape, its shorter side 2160 pixels ("4K").
    Resolution2160p,
}

impl ExportSize {
    /// The picture size, for a project whose canvas is `canvas_size`; `None`
    /// for a resolution whose longer side would pass the engine's limit.
    pub fn picture_size(self, canvas_size: PictureSize) -> Option<PictureSize> {
        let in_project_shape =
            |resolution: ExportResolution| resolution.picture_size_for(canvas_size);
        match self {
            Self::Project => Some(canvas_size),
            Self::Youtube1080p => Some(ExportPreset::Youtube1080p.picture_size()),
            Self::Youtube4k => Some(ExportPreset::Youtube4k.picture_size()),
            Self::VerticalReelsShorts => Some(ExportPreset::VerticalReelsShorts.picture_size()),
            Self::Square1080 => Some(ExportPreset::Square1080.picture_size()),
            Self::Resolution480p => in_project_shape(ExportResolution::P480),
            Self::Resolution720p => in_project_shape(ExportResolution::P720),
            Self::Resolution1080p => in_project_shape(ExportResolution::P1080),
            Self::Resolution1440p => in_project_shape(ExportResolution::P1440),
            Self::Resolution2160p => in_project_shape(ExportResolution::P2160),
        }
    }
}

/// The file the dialog makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportFileFormat {
    /// An MP4 video.
    Mp4,
    /// An animated GIF, without sound.
    Gif,
    /// The sound alone, AAC in M4A.
    M4a,
    /// The sound alone, uncompressed.
    Wav,
    /// The sound alone, MP3 (only with an MP3 encoder).
    Mp3,
    /// The picture at the playhead, lossless.
    Png,
    /// The picture at the playhead, compressed.
    Jpeg,
}

/// A video's compression format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportVideoCodec {
    /// H.264, the default.
    #[default]
    H264,
    /// HEVC (H.265).
    Hevc,
}

impl ExportVideoCodec {
    pub(crate) fn engine_codec(self) -> VideoCodec {
        match self {
            Self::H264 => VideoCodec::H264,
            Self::Hevc => VideoCodec::Hevc,
        }
    }
}

/// A video's quality, in the dialog's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportQuality {
    /// A smaller file, softer pictures.
    Smaller,
    /// The balance most videos need.
    Recommended,
    /// Sharper pictures, a larger file.
    Higher,
    /// Encodes faster, a larger file.
    Draft,
    /// The bit rate in `custom_megabits_per_second`.
    Custom,
}

/// A stretch of the timeline, in ticks: start included, end excluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TickRange {
    /// Where it starts.
    pub start_ticks: u64,
    /// Where it ends.
    pub end_ticks: u64,
}

/// What the export dialog asks for.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSettings {
    /// The file to write.
    pub file_path: PathBuf,
    /// What it is.
    pub format: ExportFileFormat,
    /// A video's or a picture's size.
    pub size: ExportSize,
    /// A video's frames per second; `None` for the project's own.
    #[serde(default)]
    pub frame_rate: Option<FrameRateChoice>,
    /// A video's compression format.
    pub video_codec: ExportVideoCodec,
    /// A video's quality.
    pub quality: ExportQuality,
    /// A video's bit rate with [`ExportQuality::Custom`], in megabits per second.
    pub custom_megabits_per_second: f64,
    /// A GIF's shorter side, in pixels.
    pub gif_shorter_side_in_pixels: u32,
    /// A GIF's frames per second.
    pub gif_frames_per_second: u32,
    /// The part of the timeline a GIF shows; `None` for all of it.
    pub gif_range: Option<TickRange>,
    /// The moment a picture shows (the playhead), in ticks.
    pub picture_time_ticks: u64,
    /// `false` to use the software encoder even when a hardware one exists.
    pub uses_hardware_encoder: bool,
    /// Copy the parts of the videos that nothing changes instead of encoding them again
    /// (decision record 0160): quicker, and a heavier file, in the videos' own compression
    /// format.
    #[serde(default)]
    pub copies_unchanged_parts: bool,
    /// Replace the file if it exists (the user confirmed).
    pub replaces_existing_file: bool,
}

/// One video codec, as the dialog offers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoCodecAvailability {
    /// `"h264"` or `"hevc"`.
    pub codec: &'static str,
    /// Whether it can be written with the hardware encoder or the software one.
    pub is_available: bool,
    /// Whether only the software encoder works (the "Software only" choice
    /// is then the only one).
    pub has_hardware_encoder: bool,
    /// Why not, in English, when it cannot be written.
    pub unavailable_reason: Option<String>,
}

/// One sound format, as the dialog offers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundFormatAvailability {
    /// `"m4a"`, `"wav"` or `"mp3"`.
    pub format: &'static str,
    /// Whether it can be written here.
    pub is_available: bool,
    /// Why not, in English, when it cannot be written.
    pub unavailable_reason: Option<String>,
}

/// What this computer can export (`get_export_formats`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportFormats {
    /// H.264, then HEVC.
    pub video_codecs: Vec<VideoCodecAvailability>,
    /// M4A, WAV, MP3.
    pub sound_formats: Vec<SoundFormatAvailability>,
}

/// What `backend` can export. The first call starts each encoder once
/// (about a second); the media backend keeps the answer.
pub fn export_formats_of(backend: &dyn MediaBackend) -> ExportFormats {
    let capabilities = backend.export_capabilities();
    let video_codecs = [(VideoCodec::H264, "h264"), (VideoCodec::Hevc, "hevc")]
        .into_iter()
        .map(|(codec, name)| {
            let unavailable_reason = capabilities
                .video_unavailability_reason(codec, VideoEncoderPreference::HardwareFirst);
            let has_hardware_encoder =
                capabilities
                    .video_encoder_support(codec)
                    .is_some_and(|support| {
                        support
                            .working_encoder_names
                            .iter()
                            .any(|encoder| Some(encoder) != support.software_encoder_name.as_ref())
                    });
            VideoCodecAvailability {
                codec: name,
                is_available: unavailable_reason.is_none(),
                has_hardware_encoder,
                unavailable_reason,
            }
        })
        .collect();
    let sound_formats = [
        (SoundFileFormat::AacInM4a, "m4a"),
        (SoundFileFormat::Wav, "wav"),
        (SoundFileFormat::Mp3, "mp3"),
    ]
    .into_iter()
    .map(|(format, name)| {
        let unavailable_reason = capabilities.sound_unavailability_reason(format);
        SoundFormatAvailability {
            format: name,
            is_available: unavailable_reason.is_none(),
            unavailable_reason,
        }
    })
    .collect();
    ExportFormats {
        video_codecs,
        sound_formats,
    }
}

/// What the front end hears about a running export.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ExportEvent {
    /// How far it has gone.
    Progress {
        /// Steps done so far (frames for a video or a GIF).
        encoded_frame_count: u64,
        /// Steps in the whole export.
        total_frame_count: u64,
        /// Seconds since the export started.
        elapsed_seconds: f64,
        /// Seconds left, once there is a pace to go by.
        seconds_left: Option<f64>,
    },
    /// The file is written.
    Finished {
        /// The file.
        file_path: String,
        /// Its size on disk.
        file_size_in_bytes: u64,
        /// Length of the video, GIF or sound; zero for a picture.
        duration_seconds: f64,
        /// Frames written; zero for the sound alone.
        frame_count: u64,
        /// How many of them were copied, not encoded again.
        copied_frame_count: u64,
        /// Seconds the export took.
        elapsed_seconds: f64,
        /// The encoder used (`h264_nvenc`, `libx265`, `gif`, `aac`, `png`…).
        encoder_name: String,
        /// What drew the frames; empty for the sound alone.
        renderer_description: String,
        /// Parts of the project not rendered yet, in English.
        warnings: Vec<String>,
    },
    /// The export stopped on an error; the previous file, if any, is untouched.
    Failed {
        /// The engine's explanation, in English.
        details: String,
        /// The name of the project's file that could not be read, when that is
        /// why: the user can replace or remove its clips.
        unreadable_file_name: Option<String>,
    },
    /// The user cancelled it.
    Cancelled,
}

/// What `start` answers at once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportStarted {
    /// The file being written.
    pub file_path: String,
    /// Width of the pictures; `None` for the sound alone.
    pub width: Option<u32>,
    /// Height of the pictures; `None` for the sound alone.
    pub height: Option<u32>,
}

/// The export slot and the files exports wrote.
#[derive(Default)]
pub struct ExportJobs {
    running: Arc<Mutex<Option<ExportCancellation>>>,
    written_files: Arc<Mutex<HashSet<PathBuf>>>,
}

impl ExportJobs {
    /// Starts exporting `project` on its own thread; `report` receives the events.
    ///
    /// # Errors
    ///
    /// When an export is already running, the file exists and may not be
    /// replaced, the size has another shape than the project, the settings
    /// cannot be used (a GIF too long, a format this computer cannot write,
    /// the sound of a silent timeline), or the folder cannot be created.
    pub fn start(
        &self,
        project: &Project,
        backend: Arc<dyn MediaBackend>,
        settings: &ExportSettings,
        report: impl Fn(ExportEvent) + Send + 'static,
    ) -> CommandResult<ExportStarted> {
        let mut running = lock_shared(&self.running);
        if running.is_some() {
            return Err(CommandError::new(
                ErrorCode::ExportAlreadyRunning,
                "an export is already running",
            ));
        }
        let file_path = settings.file_path.clone();
        if file_path.exists() && !settings.replaces_existing_file {
            return Err(CommandError::new(
                ErrorCode::ExportFileExists,
                format!("\"{}\" already exists", file_path.display()),
            )
            .about_file(&file_path));
        }
        let (exported_project, picture_size) = project_to_export(project, settings)?;
        let request = file_export_of(settings);
        check_file_export(&exported_project, backend.as_ref(), &request)
            .map_err(|error| command_error_of(&error).about_file(&file_path))?;
        if let Some(folder) = file_path.parent() {
            fs::create_dir_all(folder).map_err(|error| {
                CommandError::new(ErrorCode::ExportFailed, error).about_file(&file_path)
            })?;
        }
        let cancellation = ExportCancellation::new();
        *running = Some(cancellation.clone());
        drop(running);

        let running_slot = Arc::clone(&self.running);
        let written_files = Arc::clone(&self.written_files);
        let spawned = thread::Builder::new()
            .name("export".to_string())
            .spawn(move || {
                let event = run_export(
                    &exported_project,
                    backend.as_ref(),
                    &request,
                    &cancellation,
                    &report,
                );
                if let ExportEvent::Finished { .. } = event {
                    lock_shared(&written_files).insert(request.output_path().to_path_buf());
                }
                *lock_shared(&running_slot) = None;
                report(event);
            });
        if let Err(error) = spawned {
            *lock_shared(&self.running) = None;
            return Err(CommandError::internal(error));
        }
        Ok(ExportStarted {
            file_path: file_path.display().to_string(),
            width: picture_size.map(|size| size.width_in_pixels),
            height: picture_size.map(|size| size.height_in_pixels),
        })
    }

    /// Asks the running export to stop; nothing happens when none runs.
    pub fn cancel(&self) {
        if let Some(cancellation) = lock_shared(&self.running).as_ref() {
            cancellation.cancel();
        }
    }

    /// Whether an export wrote `file_path` since the app started.
    pub fn has_written(&self, file_path: &Path) -> bool {
        lock_shared(&self.written_files).contains(file_path)
    }
}

/// The project to export, at the size of a video or a picture, and the size
/// of the pictures written (`None` for the sound alone).
fn project_to_export(
    project: &Project,
    settings: &ExportSettings,
) -> CommandResult<(Project, Option<PictureSize>)> {
    let canvas_size = project.settings().canvas_size;
    match settings.format {
        ExportFileFormat::Gif => Ok((
            project.clone(),
            Some(gif_picture_size(
                canvas_size,
                settings.gif_shorter_side_in_pixels,
            )),
        )),
        ExportFileFormat::M4a | ExportFileFormat::Wav | ExportFileFormat::Mp3 => {
            Ok((project.clone(), None))
        }
        ExportFileFormat::Mp4 | ExportFileFormat::Png | ExportFileFormat::Jpeg => {
            let size = settings.size.picture_size(canvas_size).ok_or_else(|| {
                CommandError::new(
                    ErrorCode::ExportFailed,
                    format!(
                        "{:?} of a {}×{} project would be wider than the engine's 8192 pixels",
                        settings.size, canvas_size.width_in_pixels, canvas_size.height_in_pixels
                    ),
                )
            })?;
            let exported_project =
                project_at_export_size(project, size).map_err(|error| match error {
                    ExportSizeError::OtherShape { .. } => {
                        CommandError::new(ErrorCode::ExportOtherShape, error)
                    }
                    ExportSizeError::Edit(edit_error) => CommandError::from(edit_error),
                })?;
            let exported_project = match (settings.format, settings.frame_rate) {
                (ExportFileFormat::Mp4, Some(choice)) => {
                    project_at_frame_rate(exported_project, choice)?
                }
                _ => exported_project,
            };
            Ok((exported_project, Some(size)))
        }
    }
}

/// `project` at the frame rate `choice`: the export's own copy only, the open
/// project keeps its rate. Times are exact, so cuts and keyframes stay where
/// they are; each frame shows the moment it starts at, as at any rate.
pub(crate) fn project_at_frame_rate(
    project: Project,
    choice: FrameRateChoice,
) -> CommandResult<Project> {
    let mut settings = *project.settings();
    settings.frame_rate = choice.frame_rate();
    if settings == *project.settings() {
        return Ok(project);
    }
    let mut session =
        EditSession::new(project).map_err(|error| CommandError::from(EditError::from(error)))?;
    session.transaction("Frame rate for export", |transaction| {
        transaction.execute(ChangeProjectSettings::new(settings))?;
        Ok(())
    })?;
    Ok(session.into_project())
}

const BITS_PER_MEGABIT: f64 = 1_000_000.0;

/// The engine's export for the dialog's settings.
fn file_export_of(settings: &ExportSettings) -> FileExport {
    let output_path = settings.file_path.clone();
    let renderer_preference = RendererPreference::GpuIfAvailable;
    match settings.format {
        ExportFileFormat::Mp4 => {
            let (video_quality, encoding_speed) = match settings.quality {
                ExportQuality::Smaller => (VideoQuality::Smaller, EncodingSpeed::Balanced),
                ExportQuality::Recommended => (VideoQuality::Recommended, EncodingSpeed::Balanced),
                ExportQuality::Higher => (VideoQuality::Higher, EncodingSpeed::Balanced),
                ExportQuality::Draft => (VideoQuality::Recommended, EncodingSpeed::Fast),
                ExportQuality::Custom => (
                    VideoQuality::CustomBitRate {
                        bits_per_second: (settings.custom_megabits_per_second.max(0.0)
                            * BITS_PER_MEGABIT)
                            .round() as u64,
                    },
                    EncodingSpeed::Balanced,
                ),
            };
            FileExport::Video(ExportRequest {
                output_path,
                video_codec: settings.video_codec.engine_codec(),
                video_quality,
                video_encoder_preference: if settings.uses_hardware_encoder {
                    VideoEncoderPreference::HardwareFirst
                } else {
                    VideoEncoderPreference::SoftwareOnly
                },
                encoding_speed,
                renderer_preference,
                copies_unchanged_parts: settings.copies_unchanged_parts,
            })
        }
        ExportFileFormat::Gif => FileExport::AnimatedGif(GifExportRequest {
            output_path,
            shorter_side_in_pixels: settings.gif_shorter_side_in_pixels,
            frames_per_second: settings.gif_frames_per_second,
            range: settings.gif_range.and_then(|range| {
                TimeRange::new(
                    Timestamp::from_ticks(range.start_ticks),
                    Timestamp::from_ticks(range.end_ticks),
                )
            }),
            renderer_preference,
        }),
        ExportFileFormat::M4a | ExportFileFormat::Wav | ExportFileFormat::Mp3 => {
            FileExport::Sound(SoundExportRequest {
                output_path,
                format: match settings.format {
                    ExportFileFormat::Wav => SoundFileFormat::Wav,
                    ExportFileFormat::Mp3 => SoundFileFormat::Mp3,
                    _ => SoundFileFormat::AacInM4a,
                },
            })
        }
        ExportFileFormat::Png | ExportFileFormat::Jpeg => {
            FileExport::StillPicture(StillPictureRequest {
                output_path,
                format: if settings.format == ExportFileFormat::Jpeg {
                    PictureFileFormat::Jpeg
                } else {
                    PictureFileFormat::Png
                },
                time: Timestamp::from_ticks(settings.picture_time_ticks),
                renderer_preference,
            })
        }
    }
}

/// The error the dialog shows for an export refused before it started.
fn command_error_of(error: &ExportError) -> CommandError {
    let code = match error {
        ExportError::FormatUnavailable { .. } => ErrorCode::ExportFormatUnavailable,
        ExportError::NoSound => ErrorCode::ExportNoSound,
        ExportError::InvalidSettings { .. } => ErrorCode::ExportInvalidSettings,
        _ => ErrorCode::ExportFailed,
    };
    CommandError::new(code, error)
}

/// Runs the export to the end and says how it ended.
fn run_export(
    project: &Project,
    backend: &dyn MediaBackend,
    request: &FileExport,
    cancellation: &ExportCancellation,
    report: &impl Fn(ExportEvent),
) -> ExportEvent {
    let started_at = Instant::now();
    let mut last_report_at: Option<Instant> = None;
    let mut on_progress = |progress: ExportProgress| {
        let is_due = last_report_at.is_none_or(|last| last.elapsed() >= PROGRESS_INTERVAL);
        if is_due {
            last_report_at = Some(Instant::now());
            let elapsed = started_at.elapsed();
            report(ExportEvent::Progress {
                encoded_frame_count: progress.encoded_frame_count,
                total_frame_count: progress.total_frame_count,
                elapsed_seconds: elapsed.as_secs_f64(),
                seconds_left: progress.time_left(elapsed).map(|time| time.as_secs_f64()),
            });
        }
    };
    match export_file(project, backend, request, &mut on_progress, cancellation) {
        Ok(export_report) => ExportEvent::Finished {
            file_path: export_report.output_path.display().to_string(),
            file_size_in_bytes: fs::metadata(&export_report.output_path)
                .map(|metadata| metadata.len())
                .unwrap_or(0),
            duration_seconds: export_report.duration.as_seconds(),
            frame_count: export_report.frame_count,
            copied_frame_count: export_report.copied_frame_count,
            elapsed_seconds: started_at.elapsed().as_secs_f64(),
            encoder_name: export_report.encoder_name,
            renderer_description: export_report.renderer_description,
            warnings: export_report.warnings,
        },
        Err(ExportError::Cancelled) => ExportEvent::Cancelled,
        Err(error) => ExportEvent::Failed {
            details: error.to_string(),
            unreadable_file_name: unreadable_file_name_of(&error),
        },
    }
}

/// The name of the media file `error` says could not be read, if it does.
fn unreadable_file_name_of(error: &ExportError) -> Option<String> {
    let ExportError::Media(
        MediaError::CannotOpenFile { file_path, .. }
        | MediaError::NoUsableStream { file_path }
        | MediaError::NoVideoStream { file_path }
        | MediaError::NoAudioStream { file_path }
        | MediaError::DecodingFailed { file_path, .. },
    ) = error
    else {
        return None;
    };
    Some(file_path.file_name()?.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::FrameRate;

    #[test]
    fn a_failure_names_the_file_that_could_not_be_read() {
        let unreadable = ExportError::Media(MediaError::DecodingFailed {
            file_path: PathBuf::from("Media").join("Beach.mp4"),
            reason: "waiting for the decoder".to_string(),
        });
        assert_eq!(
            unreadable_file_name_of(&unreadable).as_deref(),
            Some("Beach.mp4")
        );
        // The export's own file is not the user's to replace.
        let not_written = ExportError::Media(MediaError::EncodingFailed {
            file_path: PathBuf::from("export.mp4"),
            reason: "no space left".to_string(),
        });
        assert_eq!(unreadable_file_name_of(&not_written), None);
        assert_eq!(unreadable_file_name_of(&ExportError::EmptyTimeline), None);
    }

    fn video_settings(size: ExportSize, frame_rate: Option<FrameRateChoice>) -> ExportSettings {
        ExportSettings {
            file_path: PathBuf::from("export.mp4"),
            format: ExportFileFormat::Mp4,
            size,
            frame_rate,
            video_codec: ExportVideoCodec::H264,
            quality: ExportQuality::Recommended,
            custom_megabits_per_second: 0.0,
            gif_shorter_side_in_pixels: 0,
            gif_frames_per_second: 0,
            gif_range: None,
            picture_time_ticks: 0,
            uses_hardware_encoder: true,
            copies_unchanged_parts: false,
            replaces_existing_file: false,
        }
    }

    fn vertical_project_at_30_fps() -> Project {
        let mut settings = ProjectSettings::landscape_1080p();
        settings.canvas_size = PictureSize {
            width_in_pixels: 1080,
            height_in_pixels: 1920,
        };
        settings.frame_rate = FrameRate::FPS_30;
        Project::new(settings)
    }

    #[test]
    fn a_vertical_project_exports_in_4k_at_60_frames_per_second() {
        let project = vertical_project_at_30_fps();
        let settings = video_settings(ExportSize::Resolution2160p, Some(FrameRateChoice::Fps60));
        let (exported, picture_size) = project_to_export(&project, &settings).unwrap();
        let expected_size = PictureSize {
            width_in_pixels: 2160,
            height_in_pixels: 3840,
        };
        assert_eq!(picture_size, Some(expected_size));
        assert_eq!(exported.settings().canvas_size, expected_size);
        assert_eq!(exported.settings().frame_rate, FrameRate::FPS_60);
        // The open project keeps its own rate.
        assert_eq!(project.settings().frame_rate, FrameRate::FPS_30);
    }

    #[test]
    fn without_a_frame_rate_the_export_keeps_the_projects() {
        let project = vertical_project_at_30_fps();
        let (exported, _) =
            project_to_export(&project, &video_settings(ExportSize::Project, None)).unwrap();
        assert_eq!(exported.settings().frame_rate, FrameRate::FPS_30);
    }

    #[test]
    fn older_front_ends_may_leave_the_frame_rate_out() {
        let settings: ExportSettings = serde_json::from_value(serde_json::json!({
            "filePath": "export.mp4",
            "format": "mp4",
            "size": "project",
            "videoCodec": "h264",
            "quality": "recommended",
            "customMegabitsPerSecond": 8.0,
            "gifShorterSideInPixels": 320,
            "gifFramesPerSecond": 15,
            "gifRange": null,
            "pictureTimeTicks": 0,
            "usesHardwareEncoder": true,
            "replacesExistingFile": false
        }))
        .unwrap();
        assert_eq!(settings.frame_rate, None);
        let with_rate: ExportSettings = serde_json::from_value(serde_json::json!({
            "filePath": "export.mp4",
            "format": "mp4",
            "size": "project",
            "frameRate": "59.94",
            "videoCodec": "h264",
            "quality": "recommended",
            "customMegabitsPerSecond": 8.0,
            "gifShorterSideInPixels": 320,
            "gifFramesPerSecond": 15,
            "gifRange": null,
            "pictureTimeTicks": 0,
            "usesHardwareEncoder": true,
            "replacesExistingFile": false
        }))
        .unwrap();
        assert_eq!(with_rate.frame_rate, Some(FrameRateChoice::Fps59_94));
    }
}
