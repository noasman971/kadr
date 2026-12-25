//! The `stabilize` command: steady a shaky video.
//!
//! 1. A project is built around the video, with a canvas of the video's size
//!    (an odd last column or row is cropped: encoders need even sizes).
//! 2. The camera's motion is measured through the whole video
//!    (`kadr_engine::stabilization`, no AI).
//! 3. A stabilisation holding the measured path is added to the clip, with the
//!    smoothing asked for and the enlargement that hides the moving edges.
//! 4. The project is exported (and saved with `--save-project`).

use std::error::Error;
use std::path::PathBuf;
use std::time::Instant;

use kadr_core::commands::AddEffect;
use kadr_core::effect::{EffectKind, Stabilization};
use kadr_core::history::EditSession;
use kadr_core::media_asset::MediaKind;
use kadr_core::project::ProjectSettings;
use kadr_core::time::TimeSpan;
use kadr_engine::project_files::save_project_file;
use kadr_engine::quick_assembly::assemble_project_from_files;
use kadr_engine::{
    ExportCancellation, ExportRequest, RendererPreference, StabilizationRequest,
    TrackingCancellation, analyse_camera_path, export_project, stabilization_summary,
};
use kadr_engine::{VideoCodec, VideoQuality};
use kadr_media::{FfmpegBackend, MediaBackend};

use crate::blur::{crop_odd_edges, encoding_choices, even_size};
use crate::reports;

/// Still images are refused before the assembly, which needs a duration for them.
const STILL_IMAGE_DURATION: TimeSpan = TimeSpan::from_whole_seconds(5);

/// Everything the `stabilize` command was asked to do.
#[derive(Debug, Clone)]
pub struct StabilizationCommand {
    /// The video file.
    pub video: PathBuf,
    /// The MP4 file to create.
    pub output: PathBuf,
    /// How strongly the camera's motion is smoothed, in seconds.
    pub smoothing_in_seconds: f32,
    /// Where to save the project, if asked.
    pub project_output: Option<PathBuf>,
    /// Never use a hardware encoder.
    pub software_encoder: bool,
    /// Encode faster.
    pub fast: bool,
    /// Render on the CPU.
    pub cpu: bool,
}

/// Runs the `stabilize` command.
pub fn stabilize(
    backend: &FfmpegBackend,
    command: &StabilizationCommand,
) -> Result<(), Box<dyn Error>> {
    refuse_outputs_replacing_the_video(command)?;
    refuse_smoothing_out_of_range(command.smoothing_in_seconds)?;
    let description = backend.probe(&command.video)?;
    let video_name = command.video.display();
    let (Some(picture_size), Some(frame_rate)) = (description.picture_size, description.frame_rate)
    else {
        return Err(match description.kind {
            MediaKind::Image => format!("{video_name} is a still image: nothing moves in it"),
            MediaKind::Audio => format!("{video_name} is a sound, not a video"),
            MediaKind::Video => format!("the frame rate of {video_name} could not be read"),
        }
        .into());
    };
    let settings = ProjectSettings {
        canvas_size: even_size(picture_size),
        frame_rate,
        ..ProjectSettings::landscape_1080p()
    };
    let project = assemble_project_from_files(
        backend,
        std::slice::from_ref(&command.video),
        settings,
        STILL_IMAGE_DURATION,
    )?;
    let clip_id = *project
        .timeline()
        .clip_ids()
        .first()
        .ok_or("the video could not be placed on the timeline")?;
    let request = StabilizationRequest::for_clip(&project, clip_id)?;

    let analysis_cancellation = TrackingCancellation::new();
    let export_cancellation = ExportCancellation::new();
    {
        let (analysis, export) = (analysis_cancellation.clone(), export_cancellation.clone());
        // Ctrl+C stops cleanly instead of leaving a half-written file.
        ctrlc::set_handler(move || {
            analysis.cancel();
            export.cancel();
        })?;
    }

    let started_at = Instant::now();
    let mut progress_line = reports::ProgressLine::default();
    let report = analyse_camera_path(
        backend,
        &request,
        &mut |progress| progress_line.update_tracking("Measuring the camera's motion", progress),
        &analysis_cancellation,
    );
    progress_line.finish();
    let report = report?;
    let stabilization = report.stabilization_with(command.smoothing_in_seconds);
    println!(
        "{}",
        reports::describe_stabilization(
            &report,
            &stabilization,
            &stabilization_summary(&stabilization),
            started_at.elapsed(),
            frame_rate
        )
    );

    let mut session = EditSession::new(project)?;
    crop_odd_edges(&mut session, clip_id, picture_size)?;
    session.execute(AddEffect::new(
        clip_id,
        EffectKind::Stabilization(stabilization),
    ))?;
    if let Some(project_path) = &command.project_output {
        save_project_file(session.project(), project_path)?;
        println!("Saved {}", project_path.display());
    }

    let (video_encoder_preference, encoding_speed) =
        encoding_choices(command.software_encoder, command.fast);
    let export_request = ExportRequest {
        output_path: command.output.clone(),
        video_codec: VideoCodec::H264,
        video_quality: VideoQuality::Recommended,
        video_encoder_preference,
        encoding_speed,
        renderer_preference: if command.cpu {
            RendererPreference::CpuOnly
        } else {
            RendererPreference::GpuIfAvailable
        },
        copies_unchanged_parts: false,
    };
    let started_at = Instant::now();
    let mut progress_line = reports::ProgressLine::default();
    let exported = export_project(
        session.project(),
        backend,
        &export_request,
        &mut |progress| progress_line.update(progress),
        &export_cancellation,
    );
    progress_line.finish();
    println!(
        "{}",
        reports::describe_export(&exported?, started_at.elapsed())
    );
    Ok(())
}

/// Refuses outputs that would replace the video being steadied, or each other.
fn refuse_outputs_replacing_the_video(
    command: &StabilizationCommand,
) -> Result<(), Box<dyn Error>> {
    let video = std::fs::canonicalize(&command.video)?;
    let mut outputs = vec![command.output.clone()];
    outputs.extend(command.project_output.clone());
    for (index, output) in outputs.iter().enumerate() {
        // A file that does not exist yet cannot be the video.
        if std::fs::canonicalize(output).is_ok_and(|path| path == video) {
            return Err(format!(
                "{} is the video being steadied: choose another output",
                output.display()
            )
            .into());
        }
        if outputs[..index].contains(output) {
            return Err(format!("{} is given twice as an output", output.display()).into());
        }
    }
    Ok(())
}

/// Refuses a smoothing the project's rules would refuse, before the analysis.
fn refuse_smoothing_out_of_range(smoothing_in_seconds: f32) -> Result<(), String> {
    let range =
        Stabilization::MINIMUM_SMOOTHING_IN_SECONDS..=Stabilization::MAXIMUM_SMOOTHING_IN_SECONDS;
    if range.contains(&smoothing_in_seconds) {
        Ok(())
    } else {
        Err(format!(
            "--smoothing {smoothing_in_seconds} is outside {} to {} seconds",
            range.start(),
            range.end()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smoothing_outside_the_rules_is_refused_before_the_analysis() {
        assert!(refuse_smoothing_out_of_range(0.5).is_ok());
        assert!(refuse_smoothing_out_of_range(0.1).is_ok());
        assert!(refuse_smoothing_out_of_range(10.0).is_ok());
        let message = refuse_smoothing_out_of_range(12.0).unwrap_err();
        assert!(message.contains("0.1 to 10 seconds"), "{message}");
        assert!(refuse_smoothing_out_of_range(f32::NAN).is_err());
        assert!(refuse_smoothing_out_of_range(0.0).is_err());
    }
}
