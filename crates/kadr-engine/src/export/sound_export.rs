//! Exporting the timeline's mixed sound alone: M4A (AAC), WAV or MP3
//! (decision record 0102).
//!
//! The sound is the same mix the MP4 export writes (every clip on a track
//! that is heard, with its volume), written in one-second pieces so that the
//! progress moves and a cancellation stops it quickly.

use std::path::{Path, PathBuf};

use kadr_core::project::Project;
use kadr_core::time::TimeSpan;
use kadr_media::{
    AudioBuffer, MediaBackend, MediaError, SoundExportSink, SoundExportSinkSettings,
    SoundFileFormat,
};

use super::audio_mixer::mix_timeline_sound;
use super::{ExportCancellation, ExportError, ExportProgress, ExportReport, write_then_place};
use crate::clip_sound::clip_sound_recipe;

/// What to export as a sound file.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundExportRequest {
    /// The sound file to create. Replaced only if the export succeeds.
    pub output_path: PathBuf,
    /// M4A (AAC), WAV or MP3.
    pub format: SoundFileFormat,
}

/// Whether anything in `project`'s timeline is heard: a clip with sound on a
/// track that is not muted.
pub fn timeline_has_sound(project: &Project) -> bool {
    let sample_rate = project.settings().audio_sample_rate_in_hertz;
    project
        .timeline()
        .tracks()
        .iter()
        .filter(|track| !track.is_muted)
        .flat_map(|track| track.clips())
        .any(|clip| clip_sound_recipe(project, clip, sample_rate).is_some())
}

/// How many steps a sound export's progress counts: mixing, then every
/// second written.
pub(super) fn total_step_count(project: &Project) -> u64 {
    1 + whole_seconds_covering(project.timeline().duration())
}

fn whole_seconds_covering(duration: TimeSpan) -> u64 {
    duration
        .ticks()
        .div_ceil(TimeSpan::from_whole_seconds(1).ticks())
}

/// Writes the mixed sound of `project`'s whole timeline to a sound file.
///
/// `on_progress` is called once the sound is mixed and after every second
/// written. `cancellation` is checked between them.
///
/// # Errors
///
/// See [`ExportError`]: [`ExportError::NoSound`] when nothing in the timeline
/// is heard, [`ExportError::FormatUnavailable`] for MP3 without an MP3
/// encoder. On error the requested output file is left untouched.
pub fn export_sound(
    project: &Project,
    backend: &dyn MediaBackend,
    request: &SoundExportRequest,
    on_progress: &mut dyn FnMut(ExportProgress),
    cancellation: &ExportCancellation,
) -> Result<ExportReport, ExportError> {
    check_request(project, backend, request)?;
    write_then_place(&request.output_path, |temporary_path| {
        write_sound_file(
            project,
            backend,
            request,
            temporary_path,
            on_progress,
            cancellation,
        )
    })
}

/// Refuses a sound export with nothing to hear or in a format this machine
/// cannot write.
pub(super) fn check_request(
    project: &Project,
    backend: &dyn MediaBackend,
    request: &SoundExportRequest,
) -> Result<(), ExportError> {
    if project.timeline().duration().is_zero() {
        return Err(ExportError::EmptyTimeline);
    }
    if !timeline_has_sound(project) {
        return Err(ExportError::NoSound);
    }
    match backend
        .export_capabilities()
        .sound_unavailability_reason(request.format)
    {
        Some(reason) => Err(ExportError::FormatUnavailable { reason }),
        None => Ok(()),
    }
}

fn write_sound_file(
    project: &Project,
    backend: &dyn MediaBackend,
    request: &SoundExportRequest,
    temporary_path: &Path,
    on_progress: &mut dyn FnMut(ExportProgress),
    cancellation: &ExportCancellation,
) -> Result<ExportReport, ExportError> {
    let total_frame_count = total_step_count(project);
    let sample_rate = project.settings().audio_sample_rate_in_hertz;
    let timeline_sound = mix_timeline_sound(project, backend, cancellation)?;
    on_progress(ExportProgress {
        encoded_frame_count: 1,
        total_frame_count,
    });
    let mut sink = backend.create_sound_export_sink(&SoundExportSinkSettings {
        output_path: temporary_path.to_path_buf(),
        audio_sample_rate_in_hertz: sample_rate,
        format: request.format,
    })?;
    let encoder_name = sink.encoder_name().to_string();
    let samples_per_piece = sample_rate as usize;
    let sample_count = timeline_sound.samples_per_channel();
    let mut first_sample = 0;
    let mut steps_done = 1;
    while first_sample < sample_count {
        if cancellation.is_cancelled() {
            return Err(ExportError::Cancelled);
        }
        let end_sample = (first_sample + samples_per_piece).min(sample_count);
        write_sound_piece(sink.as_mut(), &timeline_sound, first_sample, end_sample)?;
        first_sample = end_sample;
        steps_done += 1;
        on_progress(ExportProgress {
            encoded_frame_count: steps_done.min(total_frame_count),
            total_frame_count,
        });
    }
    sink.finish()?;
    Ok(ExportReport {
        output_path: temporary_path.to_path_buf(),
        frame_count: 0,
        duration: project.timeline().duration(),
        encoder_name,
        renderer_description: String::new(),
        warnings: Vec::new(),
    })
}

fn write_sound_piece(
    sink: &mut dyn SoundExportSink,
    timeline_sound: &AudioBuffer,
    first_sample: usize,
    end_sample: usize,
) -> Result<(), MediaError> {
    let samples = timeline_sound.interleaved_range(first_sample, end_sample - first_sample);
    sink.write_audio(&AudioBuffer::from_interleaved_stereo(
        timeline_sound.sample_rate_in_hertz(),
        samples.to_vec(),
    ))
}
