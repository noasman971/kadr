//! Turning the `export` tool's parameters into an engine export (decision
//! records 0100 to 0102): the format (named, or from the file's extension),
//! the size, a video's codec and quality, a GIF's size, frame rate and range,
//! a picture's moment.

use std::path::{Path, PathBuf};

use kadr_core::media_asset::PictureSize;
use kadr_core::project::Project;
use kadr_core::time::{TimeRange, Timestamp};
use kadr_engine::export_presets::{
    ExportPreset as EnginePreset, ExportResolution, ExportSizeError, project_at_export_size,
};
use kadr_engine::{
    DEFAULT_GIF_FRAMES_PER_SECOND, DEFAULT_GIF_SHORTER_SIDE_IN_PIXELS, EncodingSpeed,
    ExportRequest, FileExport, GifExportRequest, PictureFileFormat, RendererPreference,
    SoundExportRequest, SoundFileFormat, StillPictureRequest, VideoCodec, VideoEncoderPreference,
    VideoQuality, gif_picture_size,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::output::ToolError;
use crate::time_input::{seconds_in, seconds_of, timestamp_from_seconds};

/// The file formats `export` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum ExportFormat {
    /// MP4 video: H.264 or HEVC pictures, AAC sound.
    Mp4,
    /// Animated GIF of the timeline or a range, without sound.
    Gif,
    /// The sound alone, AAC in an M4A file.
    M4a,
    /// The sound alone, uncompressed (16-bit PCM).
    Wav,
    /// The sound alone, MP3: only when Kadr's FFmpeg has an MP3 encoder.
    Mp3,
    /// The picture at one moment, lossless.
    Png,
    /// The picture at one moment, compressed.
    Jpeg,
}

/// What an export makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ExportKind {
    Video,
    AnimatedGif,
    Sound(SoundFileFormat),
    Picture(PictureFileFormat),
}

impl ExportFormat {
    const ALL: [Self; 7] = [
        Self::Mp4,
        Self::Gif,
        Self::M4a,
        Self::Wav,
        Self::Mp3,
        Self::Png,
        Self::Jpeg,
    ];

    /// The name Claude gives it.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Gif => "gif",
            Self::M4a => "m4a",
            Self::Wav => "wav",
            Self::Mp3 => "mp3",
            Self::Png => "png",
            Self::Jpeg => "jpeg",
        }
    }

    /// The file name extensions it takes, the one added first.
    fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Mp4 => &["mp4"],
            Self::Gif => &["gif"],
            Self::M4a => &["m4a"],
            Self::Wav => &["wav"],
            Self::Mp3 => &["mp3"],
            Self::Png => &["png"],
            Self::Jpeg => &["jpg", "jpeg"],
        }
    }

    pub(super) fn kind(self) -> ExportKind {
        match self {
            Self::Mp4 => ExportKind::Video,
            Self::Gif => ExportKind::AnimatedGif,
            Self::M4a => ExportKind::Sound(SoundFileFormat::AacInM4a),
            Self::Wav => ExportKind::Sound(SoundFileFormat::Wav),
            Self::Mp3 => ExportKind::Sound(SoundFileFormat::Mp3),
            Self::Png => ExportKind::Picture(PictureFileFormat::Png),
            Self::Jpeg => ExportKind::Picture(PictureFileFormat::Jpeg),
        }
    }

    fn of_extension(extension: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| {
            format
                .extensions()
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
    }
}

/// The export sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum ExportPreset {
    /// The project's own canvas size.
    #[default]
    Project,
    /// The project's shape, its shorter side 480 pixels.
    #[serde(rename = "480p")]
    Resolution480p,
    /// The project's shape, its shorter side 720 pixels.
    #[serde(rename = "720p")]
    Resolution720p,
    /// The project's shape, its shorter side 1080 pixels.
    #[serde(rename = "1080p")]
    Resolution1080p,
    /// The project's shape, its shorter side 1440 pixels ("2K").
    #[serde(rename = "1440p")]
    Resolution1440p,
    /// The project's shape, its shorter side 2160 pixels.
    #[serde(rename = "4k")]
    Resolution4k,
    /// 1080 × 1920 vertical: TikTok, Instagram Reels, YouTube Shorts.
    TiktokReelsShorts,
    /// 1920 × 1080 landscape.
    #[serde(rename = "youtube_1080p")]
    Youtube1080p,
    /// 3840 × 2160 landscape.
    #[serde(rename = "youtube_4k")]
    Youtube4k,
    /// width_in_pixels × height_in_pixels.
    Custom,
}

/// A video's compression format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum VideoCodecChoice {
    /// H.264: plays everywhere.
    #[default]
    H264,
    /// HEVC (H.265): a smaller file at the same quality, for recent devices.
    Hevc,
}

impl VideoCodecChoice {
    fn engine_codec(self) -> VideoCodec {
        match self {
            Self::H264 => VideoCodec::H264,
            Self::Hevc => VideoCodec::Hevc,
        }
    }
}

/// A video's quality level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum ExportQuality {
    /// Good quality for the final video. ("balanced", its name before 8n, still works.)
    #[default]
    #[serde(alias = "balanced")]
    Recommended,
    /// A smaller file, of lower quality: to send or share.
    Smaller,
    /// A larger file, of higher quality: to keep or edit again.
    Higher,
    /// Encodes faster, larger file: for a quick draft. ("fast", its name before 8n, still
    /// works.)
    #[serde(alias = "fast")]
    Draft,
}

/// Parameters of `export`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ExportParameters {
    /// Full path of the file to create, inside a folder the user allowed. Without "format", its
    /// extension picks the format (".mp4" added when it has none). Example:
    /// "C:\\Users\\sam\\Videos\\holiday.mp4".
    pub(super) output_path: PathBuf,
    /// "mp4" (video), "gif" (animated, no sound), "m4a", "wav" or "mp3" (the sound alone),
    /// "png" or "jpeg" (the picture at time_in_seconds). Default: from output_path's extension.
    pub(super) format: Option<ExportFormat>,
    /// mp4, png, jpeg: size preset. Default "project".
    pub(super) preset: Option<ExportPreset>,
    /// With preset "custom": width in pixels (even number).
    pub(super) width_in_pixels: Option<u32>,
    /// With preset "custom": height in pixels (even number).
    pub(super) height_in_pixels: Option<u32>,
    /// mp4: "h264" (default, plays everywhere) or "hevc" (H.265, a file about 40 % smaller at
    /// the same quality, for recent devices; get_export_formats says if this computer has it).
    pub(super) video_codec: Option<VideoCodecChoice>,
    /// mp4: "recommended" (default), "smaller" (smaller file, lower quality), "higher" (larger
    /// file, higher quality) or "draft" (encodes faster, larger file).
    pub(super) quality: Option<ExportQuality>,
    /// mp4: the video's bit rate in megabits per second (0.1 to 200), instead of quality.
    pub(super) bit_rate_in_megabits_per_second: Option<f64>,
    /// mp4: true to copy the parts of the videos that nothing changes (no title, effect, blur,
    /// resize or other speed over them) instead of encoding them again: much quicker and
    /// without any loss, but a file as heavy as the videos, in their own video codec whatever
    /// video_codec says. The rest is encoded as usual. Default false.
    pub(super) copy_unchanged_parts: Option<bool>,
    /// gif: the shorter side of its pictures in pixels, 64 to 480 (usually 240, 320 or 480;
    /// never larger than the project). Default 320.
    pub(super) gif_size: Option<u32>,
    /// gif: frames per second, 1 to 50 (usually 10, 15, 20 or 25). Default 15.
    pub(super) frames_per_second: Option<u32>,
    /// gif: where it starts on the timeline, in seconds. Default 0.
    pub(super) start_time_in_seconds: Option<f64>,
    /// gif: where it ends on the timeline, in seconds; at most 60 s after the start. Default:
    /// the timeline's end.
    pub(super) end_time_in_seconds: Option<f64>,
    /// png, jpeg: the moment on the timeline, in seconds. Default 0.
    pub(super) time_in_seconds: Option<f64>,
    /// Replace output_path if it already exists. Only true if the user agreed. Default false.
    #[serde(default)]
    pub(super) overwrite: bool,
}

/// The file to create and its format: the format named, or the one its
/// extension says (MP4 without either).
///
/// # Errors
///
/// Fails when the extension and the format disagree, or the extension is not
/// one Kadr exports.
pub(super) fn output_file_and_format(
    path: &Path,
    format: Option<ExportFormat>,
) -> Result<(PathBuf, ExportFormat), ToolError> {
    let extension = path.extension().and_then(|extension| extension.to_str());
    match (format, extension) {
        (None, None) => Ok((path.with_extension("mp4"), ExportFormat::Mp4)),
        (Some(format), None) => Ok((path.with_extension(format.extensions()[0]), format)),
        (Some(format), Some(extension)) => {
            if format
                .extensions()
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
            {
                Ok((path.to_path_buf(), format))
            } else {
                Err(ToolError::new(format!(
                    "\"{}\" ends in .{extension}, but format \"{}\" writes .{} files",
                    path.display(),
                    format.name(),
                    format.extensions()[0]
                )))
            }
        }
        (None, Some(extension)) => ExportFormat::of_extension(extension)
            .map(|format| (path.to_path_buf(), format))
            .ok_or_else(|| {
                ToolError::new(format!(
                    "\"{}\" ends in .{extension}, which Kadr does not export: end it in .mp4, \
                     .gif, .m4a, .wav, .mp3, .png or .jpg, or give \"format\"",
                    path.display()
                ))
            }),
    }
}

/// Refuses parameters that do nothing for `format`, so that a mistake is
/// said rather than ignored.
///
/// # Errors
///
/// Lists each parameter given that `format` does not take, and what it is for.
pub(super) fn refuse_parameters_not_for(
    format: ExportFormat,
    parameters: &ExportParameters,
) -> Result<(), ToolError> {
    use ExportFormat::{Gif, Jpeg, Mp4, Png};
    const SIZED: &[ExportFormat] = &[Mp4, Png, Jpeg];
    let given: [(&str, bool, &[ExportFormat]); 12] = [
        ("preset", parameters.preset.is_some(), SIZED),
        (
            "width_in_pixels",
            parameters.width_in_pixels.is_some(),
            SIZED,
        ),
        (
            "height_in_pixels",
            parameters.height_in_pixels.is_some(),
            SIZED,
        ),
        ("video_codec", parameters.video_codec.is_some(), &[Mp4]),
        ("quality", parameters.quality.is_some(), &[Mp4]),
        (
            "bit_rate_in_megabits_per_second",
            parameters.bit_rate_in_megabits_per_second.is_some(),
            &[Mp4],
        ),
        (
            "copy_unchanged_parts",
            parameters.copy_unchanged_parts.is_some(),
            &[Mp4],
        ),
        ("gif_size", parameters.gif_size.is_some(), &[Gif]),
        (
            "frames_per_second",
            parameters.frames_per_second.is_some(),
            &[Gif],
        ),
        (
            "start_time_in_seconds",
            parameters.start_time_in_seconds.is_some(),
            &[Gif],
        ),
        (
            "end_time_in_seconds",
            parameters.end_time_in_seconds.is_some(),
            &[Gif],
        ),
        (
            "time_in_seconds",
            parameters.time_in_seconds.is_some(),
            &[Png, Jpeg],
        ),
    ];
    let misplaced: Vec<String> = given
        .iter()
        .filter(|(_, is_given, formats)| *is_given && !formats.contains(&format))
        .map(|(name, _, formats)| {
            let names: Vec<&str> = formats.iter().map(|format| format.name()).collect();
            format!("{name} (only for {})", names.join(", "))
        })
        .collect();
    if misplaced.is_empty() {
        return Ok(());
    }
    Err(ToolError::new(format!(
        "{} {} not apply to a {} export: leave {} out",
        misplaced.join(", "),
        if misplaced.len() == 1 { "does" } else { "do" },
        format.name(),
        if misplaced.len() == 1 { "it" } else { "them" }
    )))
}

/// What `export` will run: the project at the export size, the engine's
/// export, and a few words saying what it makes.
pub(super) struct PlannedExport {
    pub(super) project: Project,
    pub(super) export: FileExport,
    pub(super) description: String,
}

/// The export `parameters` ask for, of `project`, into `output_path`.
///
/// # Errors
///
/// Fails on sizes, times, qualities or ranges that cannot be used.
pub(super) fn plan_export(
    parameters: &ExportParameters,
    format: ExportFormat,
    project: &Project,
    output_path: PathBuf,
) -> Result<PlannedExport, ToolError> {
    match format.kind() {
        ExportKind::Video => plan_video(parameters, project, output_path),
        ExportKind::AnimatedGif => plan_gif(parameters, project, output_path),
        ExportKind::Sound(sound_format) => Ok(PlannedExport {
            project: project.clone(),
            export: FileExport::Sound(SoundExportRequest {
                output_path,
                format: sound_format,
            }),
            description: format!(
                "the sound alone ({} s) as {}",
                seconds_in(project.timeline().duration()),
                sound_format.display_name()
            ),
        }),
        ExportKind::Picture(picture_format) => {
            plan_picture(parameters, picture_format, project, output_path)
        }
    }
}

fn plan_video(
    parameters: &ExportParameters,
    project: &Project,
    output_path: PathBuf,
) -> Result<PlannedExport, ToolError> {
    let target_size = target_size_of(parameters, project.settings().canvas_size)?;
    let exported_project = project_at_size(project, target_size)?;
    let (video_quality, encoding_speed) = video_quality_of(parameters)?;
    let video_codec = parameters.video_codec.unwrap_or_default().engine_codec();
    let copies_unchanged_parts = parameters.copy_unchanged_parts.unwrap_or(false);
    let format = if copies_unchanged_parts {
        format!(
            "video (in the codec of the videos copied; {} if nothing can be)",
            video_codec.display_name()
        )
    } else {
        format!("{} video", video_codec.display_name())
    };
    let description = format!(
        "{} s of {format} at {}×{} pixels",
        seconds_in(exported_project.timeline().duration()),
        target_size.width_in_pixels,
        target_size.height_in_pixels,
    );
    Ok(PlannedExport {
        project: exported_project,
        export: FileExport::Video(ExportRequest {
            output_path,
            video_codec,
            video_quality,
            video_encoder_preference: VideoEncoderPreference::HardwareFirst,
            encoding_speed,
            renderer_preference: RendererPreference::GpuIfAvailable,
            copies_unchanged_parts,
        }),
        description,
    })
}

const BITS_PER_MEGABIT: f64 = 1_000_000.0;

/// The quality level or bit rate asked for, and how fast to encode.
fn video_quality_of(
    parameters: &ExportParameters,
) -> Result<(VideoQuality, EncodingSpeed), ToolError> {
    match (
        parameters.quality,
        parameters.bit_rate_in_megabits_per_second,
    ) {
        (Some(_), Some(_)) => Err(ToolError::new(
            "give quality or bit_rate_in_megabits_per_second, not both",
        )),
        (_, Some(megabits_per_second)) => {
            if !(megabits_per_second.is_finite() && megabits_per_second > 0.0) {
                return Err(ToolError::new(
                    "bit_rate_in_megabits_per_second must be a number above 0",
                ));
            }
            Ok((
                VideoQuality::CustomBitRate {
                    bits_per_second: (megabits_per_second * BITS_PER_MEGABIT).round() as u64,
                },
                EncodingSpeed::Balanced,
            ))
        }
        (quality, None) => Ok(match quality.unwrap_or_default() {
            ExportQuality::Recommended => (VideoQuality::Recommended, EncodingSpeed::Balanced),
            ExportQuality::Smaller => (VideoQuality::Smaller, EncodingSpeed::Balanced),
            ExportQuality::Higher => (VideoQuality::Higher, EncodingSpeed::Balanced),
            ExportQuality::Draft => (VideoQuality::Recommended, EncodingSpeed::Fast),
        }),
    }
}

fn plan_gif(
    parameters: &ExportParameters,
    project: &Project,
    output_path: PathBuf,
) -> Result<PlannedExport, ToolError> {
    let shorter_side_in_pixels = parameters
        .gif_size
        .unwrap_or(DEFAULT_GIF_SHORTER_SIDE_IN_PIXELS);
    let frames_per_second = parameters
        .frames_per_second
        .unwrap_or(DEFAULT_GIF_FRAMES_PER_SECOND);
    let range = gif_range_of(parameters, project)?;
    let size = gif_picture_size(project.settings().canvas_size, shorter_side_in_pixels);
    let timeline_end = Timestamp::ZERO + project.timeline().duration();
    let (start, end) = range.map_or((Timestamp::ZERO, timeline_end), |range| {
        (range.start(), range.end())
    });
    Ok(PlannedExport {
        project: project.clone(),
        export: FileExport::AnimatedGif(GifExportRequest {
            output_path,
            shorter_side_in_pixels,
            frames_per_second,
            range,
            renderer_preference: RendererPreference::GpuIfAvailable,
        }),
        description: format!(
            "a GIF of the timeline from {} s to {} s at {}×{} pixels, {frames_per_second} frames \
             per second, without sound",
            seconds_of(start),
            seconds_of(end),
            size.width_in_pixels,
            size.height_in_pixels
        ),
    })
}

/// The range a GIF covers, or `None` for the whole timeline.
fn gif_range_of(
    parameters: &ExportParameters,
    project: &Project,
) -> Result<Option<TimeRange>, ToolError> {
    if parameters.start_time_in_seconds.is_none() && parameters.end_time_in_seconds.is_none() {
        return Ok(None);
    }
    let start = parameters
        .start_time_in_seconds
        .map(|seconds| timestamp_from_seconds("start_time_in_seconds", seconds))
        .transpose()?
        .unwrap_or(Timestamp::ZERO);
    let end = parameters
        .end_time_in_seconds
        .map(|seconds| timestamp_from_seconds("end_time_in_seconds", seconds))
        .transpose()?
        .unwrap_or(Timestamp::ZERO + project.timeline().duration());
    TimeRange::new(start, end).map(Some).ok_or_else(|| {
        ToolError::new(format!(
            "the GIF would be empty: its end ({} s) must be after its start ({} s)",
            seconds_of(end),
            seconds_of(start)
        ))
    })
}

fn plan_picture(
    parameters: &ExportParameters,
    picture_format: PictureFileFormat,
    project: &Project,
    output_path: PathBuf,
) -> Result<PlannedExport, ToolError> {
    let target_size = target_size_of(parameters, project.settings().canvas_size)?;
    let exported_project = project_at_size(project, target_size)?;
    let time = parameters
        .time_in_seconds
        .map(|seconds| timestamp_from_seconds("time_in_seconds", seconds))
        .transpose()?
        .unwrap_or(Timestamp::ZERO);
    let timeline_end = Timestamp::ZERO + project.timeline().duration();
    if time > timeline_end {
        return Err(ToolError::new(format!(
            "time_in_seconds ({} s) is after the timeline's end ({} s)",
            seconds_of(time),
            seconds_of(timeline_end)
        )));
    }
    Ok(PlannedExport {
        project: exported_project,
        export: FileExport::StillPicture(StillPictureRequest {
            output_path,
            format: picture_format,
            time,
            renderer_preference: RendererPreference::GpuIfAvailable,
        }),
        description: format!(
            "the picture at {} s, {}×{} pixels, as {}",
            seconds_of(time),
            target_size.width_in_pixels,
            target_size.height_in_pixels,
            picture_format.display_name()
        ),
    })
}

/// The picture size the preset asks for.
fn target_size_of(
    parameters: &ExportParameters,
    canvas_size: PictureSize,
) -> Result<PictureSize, ToolError> {
    let size = |width_in_pixels, height_in_pixels| PictureSize {
        width_in_pixels,
        height_in_pixels,
    };
    let resolution = |resolution: ExportResolution| {
        resolution.picture_size_for(canvas_size).ok_or_else(|| {
            ToolError::new(format!(
                "{}p of this {}×{} project would be wider than the 8192 pixels Kadr can export: \
                 choose a smaller resolution",
                resolution.shorter_side_in_pixels(),
                canvas_size.width_in_pixels,
                canvas_size.height_in_pixels
            ))
        })
    };
    Ok(match parameters.preset.unwrap_or_default() {
        ExportPreset::Project => canvas_size,
        ExportPreset::Resolution480p => resolution(ExportResolution::P480)?,
        ExportPreset::Resolution720p => resolution(ExportResolution::P720)?,
        ExportPreset::Resolution1080p => resolution(ExportResolution::P1080)?,
        ExportPreset::Resolution1440p => resolution(ExportResolution::P1440)?,
        ExportPreset::Resolution4k => resolution(ExportResolution::P2160)?,
        ExportPreset::TiktokReelsShorts => EnginePreset::VerticalReelsShorts.picture_size(),
        ExportPreset::Youtube1080p => EnginePreset::Youtube1080p.picture_size(),
        ExportPreset::Youtube4k => EnginePreset::Youtube4k.picture_size(),
        ExportPreset::Custom => match (parameters.width_in_pixels, parameters.height_in_pixels) {
            (Some(width), Some(height)) => size(width, height),
            _ => {
                return Err(ToolError::new(
                    "the custom preset needs width_in_pixels and height_in_pixels",
                ));
            }
        },
    })
}

/// The project to export at `target_size`: the project itself at its own size,
/// or a scaled copy for another size of the same shape (`kadr_engine::export_presets`).
fn project_at_size(project: &Project, target_size: PictureSize) -> Result<Project, ToolError> {
    project_at_export_size(project, target_size).map_err(|error| match error {
        ExportSizeError::OtherShape {
            project_size,
            export_size,
        } => ToolError::new(format!(
            "the project is {}×{} but this export is {}×{}, another shape: the picture would be \
             distorted or badly framed. First call set_project_settings with the new size (for \
             example canvas vertical_1080x1920), check the framing with get_frame (set_transform \
             with fit \"fill_canvas\" fills the canvas), then export with preset \"project\", or \
             with a resolution preset (\"720p\", \"1080p\"…) that keeps the project's shape",
            project_size.width_in_pixels,
            project_size.height_in_pixels,
            export_size.width_in_pixels,
            export_size.height_in_pixels
        )),
        ExportSizeError::Edit(edit_error) => ToolError::from(edit_error),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width_in_pixels: u32, height_in_pixels: u32) -> PictureSize {
        PictureSize {
            width_in_pixels,
            height_in_pixels,
        }
    }

    fn parameters(arguments: serde_json::Value) -> ExportParameters {
        serde_json::from_value(arguments).unwrap()
    }

    #[test]
    fn the_quality_names_before_8n_still_work() {
        let path = "C:/videos/a.mp4";
        let balanced =
            parameters(serde_json::json!({ "output_path": path, "quality": "balanced" }));
        assert_eq!(balanced.quality, Some(ExportQuality::Recommended));
        let fast = parameters(serde_json::json!({ "output_path": path, "quality": "fast" }));
        assert_eq!(fast.quality, Some(ExportQuality::Draft));
    }

    fn target_size(preset: &str, canvas: PictureSize) -> Result<PictureSize, ToolError> {
        target_size_of(
            &parameters(serde_json::json!({ "output_path": "out.mp4", "preset": preset })),
            canvas,
        )
    }

    #[test]
    fn resolution_presets_keep_the_project_shape() {
        let landscape = size(1920, 1080);
        assert_eq!(target_size("480p", landscape).unwrap(), size(854, 480));
        assert_eq!(target_size("720p", landscape).unwrap(), size(1280, 720));
        assert_eq!(target_size("1080p", landscape).unwrap(), landscape);
        assert_eq!(target_size("1440p", landscape).unwrap(), size(2560, 1440));
        assert_eq!(target_size("4k", landscape).unwrap(), size(3840, 2160));
        assert_eq!(
            target_size("720p", size(1080, 1920)).unwrap(),
            size(720, 1280)
        );
        assert_eq!(
            target_size("1440p", size(1080, 1350)).unwrap(),
            size(1440, 1800)
        );
    }

    #[test]
    fn a_resolution_past_8192_pixels_is_refused_with_a_way_out() {
        let error = target_size("4k", size(8192, 1080)).unwrap_err();
        assert!(error.to_string().contains("smaller resolution"), "{error}");
    }

    #[test]
    fn every_resolution_preset_exports_a_project_without_changing_its_shape() {
        let project = Project::new(kadr_core::project::ProjectSettings::vertical_1080x1920());
        for preset in ["480p", "720p", "1080p", "1440p", "4k"] {
            let target = target_size(preset, project.settings().canvas_size).unwrap();
            let exported = project_at_size(&project, target).unwrap();
            assert_eq!(exported.settings().canvas_size, target, "{preset}");
        }
        let refused = project_at_size(&project, size(1920, 1080)).unwrap_err();
        assert!(refused.to_string().contains("\"720p\""), "{refused}");
    }

    #[test]
    fn the_format_comes_from_the_extension_or_names_it() {
        let file = |path: &str, format: Option<ExportFormat>| {
            output_file_and_format(Path::new(path), format)
        };
        assert_eq!(
            file("/v/a", None).unwrap(),
            (PathBuf::from("/v/a.mp4"), ExportFormat::Mp4)
        );
        assert_eq!(file("/v/a.GIF", None).unwrap().1, ExportFormat::Gif);
        assert_eq!(file("/v/a.jpeg", None).unwrap().1, ExportFormat::Jpeg);
        assert_eq!(file("/v/a.jpg", None).unwrap().1, ExportFormat::Jpeg);
        assert_eq!(
            file("/v/a", Some(ExportFormat::Jpeg)).unwrap().0,
            PathBuf::from("/v/a.jpg")
        );
        assert_eq!(
            file("/v/a", Some(ExportFormat::M4a)).unwrap().0,
            PathBuf::from("/v/a.m4a")
        );
        let wrong = file("/v/a.mp4", Some(ExportFormat::Wav)).unwrap_err();
        assert!(wrong.to_string().contains(".wav files"), "{wrong}");
        let unknown = file("/v/a.avi", None).unwrap_err();
        assert!(unknown.to_string().contains(".gif"), "{unknown}");
    }

    #[test]
    fn parameters_of_another_format_are_refused_by_name() {
        let gif_with_codec = parameters(serde_json::json!({
            "output_path": "out.gif", "video_codec": "hevc", "gif_size": 240
        }));
        let error = refuse_parameters_not_for(ExportFormat::Gif, &gif_with_codec).unwrap_err();
        assert_eq!(
            error.to_string(),
            "video_codec (only for mp4) does not apply to a gif export: leave it out"
        );
        let sound_with_sizes = parameters(serde_json::json!({
            "output_path": "out.wav", "preset": "720p", "time_in_seconds": 2
        }));
        let error = refuse_parameters_not_for(ExportFormat::Wav, &sound_with_sizes).unwrap_err();
        assert!(error.to_string().contains("leave them out"), "{error}");
        assert!(
            refuse_parameters_not_for(
                ExportFormat::Gif,
                &parameters(serde_json::json!({
                    "output_path": "out.gif", "gif_size": 240, "frames_per_second": 10
                }))
            )
            .is_ok()
        );
    }

    #[test]
    fn quality_levels_and_bit_rates_become_the_engines() {
        let quality = |arguments: serde_json::Value| {
            let mut arguments = arguments;
            arguments["output_path"] = "out.mp4".into();
            video_quality_of(&parameters(arguments))
        };
        assert_eq!(
            quality(serde_json::json!({})).unwrap(),
            (VideoQuality::Recommended, EncodingSpeed::Balanced)
        );
        assert_eq!(
            quality(serde_json::json!({ "quality": "draft" })).unwrap(),
            (VideoQuality::Recommended, EncodingSpeed::Fast)
        );
        assert_eq!(
            quality(serde_json::json!({ "bit_rate_in_megabits_per_second": 2.5 }))
                .unwrap()
                .0,
            VideoQuality::CustomBitRate {
                bits_per_second: 2_500_000
            }
        );
        assert!(
            quality(
                serde_json::json!({ "quality": "higher", "bit_rate_in_megabits_per_second": 8 })
            )
            .is_err()
        );
        assert!(quality(serde_json::json!({ "bit_rate_in_megabits_per_second": -1 })).is_err());
    }
}
