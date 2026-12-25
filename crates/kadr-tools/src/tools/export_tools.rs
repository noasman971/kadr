//! Export tools: start an export in the background (a video, a GIF, the sound
//! alone or a still picture), follow it, cancel it, and list the formats this
//! computer writes.

use kadr_engine::{
    DEFAULT_GIF_FRAMES_PER_SECOND, DEFAULT_GIF_SHORTER_SIDE_IN_PIXELS, GIF_FRAME_RATE_CHOICES,
    GIF_SHORTER_SIDE_CHOICES, MAXIMUM_GIF_DURATION, MAXIMUM_GIF_FRAMES_PER_SECOND,
    MAXIMUM_GIF_SHORTER_SIDE_IN_PIXELS, MINIMUM_GIF_SHORTER_SIDE_IN_PIXELS, PictureFileFormat,
    SoundFileFormat, VideoCodec, VideoEncoderPreference, VideoQuality, check_file_export,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::catalog::{NoParameters, ToolEffect, ToolEntry, declare_tool};
use crate::export_tasks::{ExportTaskState, ExportTaskStatus};
use crate::output::{ToolError, ToolOutput};
use crate::time_input::seconds_in;
use crate::toolbox::ToolCall;
use crate::tools::export_requests::{
    ExportKind, ExportParameters, output_file_and_format, plan_export, refuse_parameters_not_for,
};
use crate::tools::picture_tools::{
    ensure_project_color_luts_readable, ensure_project_media_readable,
};

/// The export tools.
pub(crate) fn export_tools() -> Vec<ToolEntry> {
    vec![
        declare_tool(
            "get_export_formats",
            "List the export formats",
            GET_EXPORT_FORMATS_DESCRIPTION,
            ToolEffect::ReadsOnly,
            get_export_formats,
        ),
        declare_tool(
            "export",
            "Export a video, GIF, sound or picture",
            EXPORT_DESCRIPTION,
            ToolEffect::WritesFiles,
            export,
        ),
        declare_tool(
            "get_export_status",
            "Follow an export",
            GET_EXPORT_STATUS_DESCRIPTION,
            ToolEffect::ReadsOnly,
            get_export_status,
        ),
        declare_tool(
            "cancel_export",
            "Cancel an export",
            CANCEL_EXPORT_DESCRIPTION,
            ToolEffect::ChangesProject,
            cancel_export,
        ),
    ]
}

// ----- export -----

const EXPORT_DESCRIPTION: &str = "\
Exports the open project to a file on the user's computer: an MP4 video (default), an animated \
GIF, the sound alone (M4A, WAV, MP3) or the picture at one moment (PNG, JPEG). The format comes \
from output_path's extension, or from \"format\". The export runs in the background: this tool \
answers at once with a task_id; then call get_export_status every few seconds until it says \
finished, and tell the user where the file is. The export renders the project as it is now; \
later edits do not change it.

MP4: H.264 by default (plays everywhere); video_codec \"hevc\" makes a file about 40 % smaller \
at the same quality for recent devices, when this computer has an HEVC encoder (call \
get_export_formats first). quality \"recommended\" (default), \"smaller\", \"higher\" or \
\"draft\" (faster, larger), or bit_rate_in_megabits_per_second (0.1 to 200) instead.

Sizes (MP4, PNG, JPEG): preset \"project\" (default) uses the project's own size. \"480p\", \
\"720p\", \"1080p\", \"1440p\" and \"4k\" keep the project's shape with its shorter side at 480, \
720, 1080, 1440 or 2160 pixels (720p is 1280×720 for a 16:9 project, 720×1280 for a vertical \
one, 720×900 for a 4:5 one; sides are even, so 480p of 16:9 is 854×480). \
\"tiktok_reels_shorts\" is 1080×1920, \"youtube_1080p\" 1920×1080, \"youtube_4k\" 3840×2160, \
\"custom\" takes width_in_pixels and height_in_pixels. A preset of the same shape as the \
project but another size scales everything (texts included). A preset of another shape is \
refused: first change the project with set_project_settings (for example canvas \
vertical_1080x1920), check the framing with get_frame, then export.

GIF: the whole timeline, or start_time_in_seconds to end_time_in_seconds (60 s at most), \
without sound; gif_size is its shorter side (240, 320 or 480 pixels; default 320) and \
frames_per_second 10, 15, 20 or 25 (default 15). Keep GIFs short and small: they are large \
files. Picture: time_in_seconds is the moment (default 0). Never replaces an existing file \
unless \"overwrite\": true (ask the user first).

Examples: {\"output_path\": \"C:\\\\Users\\\\sam\\\\Videos\\\\holiday-tiktok.mp4\", \"preset\": \
\"tiktok_reels_shorts\"}; {\"output_path\": \"C:\\\\Users\\\\sam\\\\Videos\\\\jump.gif\", \
\"start_time_in_seconds\": 12, \"end_time_in_seconds\": 15}; {\"output_path\": \
\"C:\\\\Users\\\\sam\\\\Music\\\\interview.m4a\"}";

fn export(
    toolbox: &mut ToolCall<'_>,
    parameters: ExportParameters,
) -> Result<ToolOutput, ToolError> {
    let project = toolbox.require_project()?;
    if project.timeline().duration().is_zero() {
        return Err(ToolError::new(
            "the timeline is empty: add clips before exporting",
        ));
    }
    let (output_path, format) = output_file_and_format(&parameters.output_path, parameters.format)?;
    refuse_parameters_not_for(format, &parameters)?;
    let output_path = toolbox
        .allowed_folders()
        .check_file_to_write(&output_path, parameters.overwrite)?;
    ensure_project_media_readable(toolbox, project)?;
    if !matches!(format.kind(), ExportKind::Sound(_)) {
        ensure_project_color_luts_readable(toolbox, project)?;
    }
    let planned = plan_export(&parameters, format, project, output_path.clone())?;
    let backend = toolbox.shared_backend();
    check_file_export(&planned.project, backend.as_ref(), &planned.export)?;
    let task_id = toolbox
        .export_tasks()
        .start(planned.project, backend, planned.export)?;
    Ok(ToolOutput::text(format!(
        "Export {task_id} started: {} into \"{}\". Call get_export_status with \
         {{\"task_id\": \"{task_id}\"}} every few seconds until it is finished.",
        planned.description,
        output_path.display()
    )))
}

// ----- get_export_formats -----

const GET_EXPORT_FORMATS_DESCRIPTION: &str = "\
Lists what export can write on this computer: MP4 video in H.264 and HEVC (with the encoders \
that work, or why HEVC cannot be written here), the quality levels and the custom bit rate's \
bounds, the GIF sizes, frame rates and longest duration, the sound formats (M4A and WAV \
always; MP3 only when Kadr's FFmpeg has an MP3 encoder) and the picture formats. Call it before \
offering the user HEVC or MP3.";

#[derive(Debug, Serialize)]
struct VideoCodecView {
    video_codec: &'static str,
    is_default: bool,
    available: bool,
    /// The encoders that work, the one used first.
    encoders: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unavailable_reason: Option<String>,
}

#[derive(Debug, Serialize)]
struct SoundFormatView {
    format: &'static str,
    available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    unavailable_reason: Option<String>,
}

#[derive(Debug, Serialize)]
struct BitRateBoundsView {
    minimum: f64,
    maximum: f64,
}

#[derive(Debug, Serialize)]
struct GifLimitsView {
    usual_sizes: Vec<u32>,
    smallest_size: u32,
    largest_size: u32,
    default_size: u32,
    usual_frames_per_second: Vec<u32>,
    highest_frames_per_second: u32,
    default_frames_per_second: u32,
    longest_seconds: f64,
}

#[derive(Debug, Serialize)]
struct ExportFormatsView {
    video: Vec<VideoCodecView>,
    quality_levels: [&'static str; 4],
    custom_bit_rate_in_megabits_per_second: BitRateBoundsView,
    gif: GifLimitsView,
    sound: Vec<SoundFormatView>,
    picture: Vec<&'static str>,
}

fn video_codec_name(codec: VideoCodec) -> &'static str {
    match codec {
        VideoCodec::H264 => "h264",
        VideoCodec::Hevc => "hevc",
    }
}

fn sound_format_name(format: SoundFileFormat) -> &'static str {
    match format {
        SoundFileFormat::AacInM4a => "m4a",
        SoundFileFormat::Wav => "wav",
        SoundFileFormat::Mp3 => "mp3",
    }
}

fn picture_format_name(format: PictureFileFormat) -> &'static str {
    match format {
        PictureFileFormat::Png => "png",
        PictureFileFormat::Jpeg => "jpeg",
    }
}

const BITS_PER_MEGABIT: f64 = 1_000_000.0;

fn get_export_formats(
    toolbox: &mut ToolCall<'_>,
    _parameters: NoParameters,
) -> Result<ToolOutput, ToolError> {
    let capabilities = toolbox.shared_backend().export_capabilities();
    let video: Vec<VideoCodecView> = VideoCodec::ALL
        .into_iter()
        .map(|codec| {
            let reason = capabilities
                .video_unavailability_reason(codec, VideoEncoderPreference::HardwareFirst);
            VideoCodecView {
                video_codec: video_codec_name(codec),
                is_default: codec == VideoCodec::default(),
                available: reason.is_none(),
                encoders: capabilities
                    .video_encoder_support(codec)
                    .map(|support| support.working_encoder_names.clone())
                    .unwrap_or_default(),
                unavailable_reason: reason,
            }
        })
        .collect();
    let sound: Vec<SoundFormatView> = SoundFileFormat::ALL
        .into_iter()
        .map(|format| {
            let reason = capabilities.sound_unavailability_reason(format);
            SoundFormatView {
                format: sound_format_name(format),
                available: reason.is_none(),
                unavailable_reason: reason,
            }
        })
        .collect();
    let unavailable: Vec<String> = video
        .iter()
        .filter_map(|codec| codec.unavailable_reason.clone())
        .chain(
            sound
                .iter()
                .filter_map(|format| format.unavailable_reason.clone()),
        )
        .collect();
    let message = if unavailable.is_empty() {
        "Every export format can be written here.".to_string()
    } else {
        format!("Not available here: {}.", unavailable.join("; "))
    };
    let view = ExportFormatsView {
        video,
        quality_levels: ["recommended", "smaller", "higher", "draft"],
        custom_bit_rate_in_megabits_per_second: BitRateBoundsView {
            minimum: VideoQuality::MINIMUM_CUSTOM_BITS_PER_SECOND as f64 / BITS_PER_MEGABIT,
            maximum: VideoQuality::MAXIMUM_CUSTOM_BITS_PER_SECOND as f64 / BITS_PER_MEGABIT,
        },
        gif: GifLimitsView {
            usual_sizes: GIF_SHORTER_SIDE_CHOICES.to_vec(),
            smallest_size: MINIMUM_GIF_SHORTER_SIDE_IN_PIXELS,
            largest_size: MAXIMUM_GIF_SHORTER_SIDE_IN_PIXELS,
            default_size: DEFAULT_GIF_SHORTER_SIDE_IN_PIXELS,
            usual_frames_per_second: GIF_FRAME_RATE_CHOICES.to_vec(),
            highest_frames_per_second: MAXIMUM_GIF_FRAMES_PER_SECOND,
            default_frames_per_second: DEFAULT_GIF_FRAMES_PER_SECOND,
            longest_seconds: seconds_in(MAXIMUM_GIF_DURATION),
        },
        sound,
        picture: PictureFileFormat::ALL
            .into_iter()
            .map(picture_format_name)
            .collect(),
    };
    Ok(ToolOutput::message_with_details(message, &view))
}

// ----- get_export_status -----

const GET_EXPORT_STATUS_DESCRIPTION: &str = "\
Tells how an export is going: running (with the percentage done and the estimated time left), \
finished (with the file path, its duration, the video_codec, the encoder, the copied_percent \
of frames copied without encoding them again, and any warning), failed (with the reason) or cancelled. \
Without task_id, lists every export started since Kadr started. \
Example: {\"task_id\": \"export-1\"}";

/// Parameters of `get_export_status`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetExportStatusParameters {
    /// The task_id returned by export, for example "export-1". Omit to list every export.
    task_id: Option<String>,
}

#[derive(Debug, Serialize)]
struct ExportStatusView {
    task_id: String,
    output_path: String,
    state: &'static str,
    elapsed_seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    percent_done: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    estimated_seconds_left: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_in_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    copied_percent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    video_codec: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    encoder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    renderer: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure_reason: Option<String>,
}

impl ExportStatusView {
    fn of(status: &ExportTaskStatus) -> Self {
        let elapsed_seconds = round_to_tenths(status.elapsed.as_secs_f64());
        let mut view = Self {
            task_id: status.task_id.clone(),
            output_path: status.output_path.display().to_string(),
            state: "running",
            elapsed_seconds,
            percent_done: None,
            estimated_seconds_left: None,
            duration_in_seconds: None,
            copied_percent: None,
            video_codec: None,
            encoder: None,
            renderer: None,
            warnings: Vec::new(),
            failure_reason: None,
        };
        match &status.state {
            ExportTaskState::Running { progress } => {
                view.percent_done = Some(round_to_tenths(progress.fraction() * 100.0));
                view.estimated_seconds_left = progress
                    .time_left(status.elapsed)
                    .map(|time| round_to_tenths(time.as_secs_f64()));
            }
            ExportTaskState::Finished { report, .. } => {
                view.state = "finished";
                view.percent_done = Some(100.0);
                view.duration_in_seconds = Some(seconds_in(report.duration));
                if report.copied_frame_count > 0 {
                    let fraction = report.copied_frame_count as f64 / report.frame_count as f64;
                    // 100 only when every frame was.
                    view.copied_percent = Some((fraction * 1000.0).floor() / 10.0);
                }
                view.video_codec = report.video_codec.map(VideoCodec::display_name);
                view.encoder = Some(report.encoder_name.clone());
                if !report.renderer_description.is_empty() {
                    view.renderer = Some(report.renderer_description.clone());
                }
                view.warnings = report.warnings.clone();
            }
            ExportTaskState::Failed { reason } => {
                view.state = "failed";
                view.failure_reason = Some(reason.clone());
            }
            ExportTaskState::Cancelled => view.state = "cancelled",
        }
        view
    }

    fn sentence(&self) -> String {
        match self.state {
            "running" if self.percent_done.unwrap_or(0.0) == 0.0 => format!(
                "{} is preparing: mixing the sound and starting the encoder. Ask again in a \
                 few seconds.",
                self.task_id
            ),
            "running" => format!(
                "{} is running: {}% done.",
                self.task_id,
                self.percent_done.unwrap_or(0.0)
            ),
            "finished" => format!(
                "{} is finished: the file is \"{}\".",
                self.task_id, self.output_path
            ),
            "failed" => format!(
                "{} failed: {}. The output file was not created.",
                self.task_id,
                self.failure_reason.as_deref().unwrap_or("unknown reason")
            ),
            _ => format!(
                "{} was cancelled; the output file was not created.",
                self.task_id
            ),
        }
    }
}

fn round_to_tenths(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn get_export_status(
    toolbox: &mut ToolCall<'_>,
    parameters: GetExportStatusParameters,
) -> Result<ToolOutput, ToolError> {
    let export_tasks = toolbox.export_tasks();
    match parameters.task_id {
        Some(task_id) => {
            let view = ExportStatusView::of(&export_tasks.status(&task_id)?);
            Ok(ToolOutput::message_with_details(view.sentence(), &view))
        }
        None => {
            let views: Vec<ExportStatusView> = export_tasks
                .all_statuses()
                .iter()
                .map(ExportStatusView::of)
                .collect();
            let message = if views.is_empty() {
                "No export was started since Kadr started.".to_string()
            } else {
                format!("{} export(s):", views.len())
            };
            Ok(ToolOutput::message_with_details(message, &views))
        }
    }
}

// ----- cancel_export -----

const CANCEL_EXPORT_DESCRIPTION: &str = "\
Stops a running export. The output file is then not created (and an earlier file with the same \
name is left untouched). Example: {\"task_id\": \"export-1\"}";

/// Parameters of `cancel_export`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CancelExportParameters {
    /// The task_id returned by export, for example "export-1".
    task_id: String,
}

fn cancel_export(
    toolbox: &mut ToolCall<'_>,
    parameters: CancelExportParameters,
) -> Result<ToolOutput, ToolError> {
    let status = toolbox.export_tasks().cancel(&parameters.task_id)?;
    let message = match status.state {
        ExportTaskState::Running { .. } => format!(
            "Asked {} to stop; it stops within a frame (check with get_export_status).",
            status.task_id
        ),
        _ => format!("{} had already ended.", status.task_id),
    };
    Ok(ToolOutput::text(message))
}
