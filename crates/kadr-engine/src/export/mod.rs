//! Exporting a project to a file: an MP4 video, an animated GIF, the sound
//! alone or a still picture (decision records 0100 to 0102).
//!
//! ```text
//! project ──► sound of every clip, mixed ──────────────┐
//!         └─► for each frame: pictures → compositor ───┴─► MP4 (H.264 or HEVC + AAC)
//! ```
//!
//! - [`export_project`]: the MP4 video;
//! - [`export_animated_gif`]: the timeline or a range of it as a GIF, written
//!   in Rust on every platform;
//! - [`export_sound`]: the mixed sound alone, as M4A, WAV or MP3;
//! - [`export_still_picture`]: the picture at one moment, as PNG or JPEG;
//! - [`export_file`]: any of them, from a [`FileExport`].
//!
//! Every file is written under a temporary name and only renamed to the
//! requested name once complete: a cancelled or failed export never leaves a
//! broken file nor replaces a previous good export.

mod animated_gif;
pub(crate) mod audio_mixer;
pub(crate) mod clip_layers;
mod copying;
pub(crate) mod frame_composer;
mod gif_palette;
mod open_sources;
mod sound_export;
mod still_picture;
mod video_pipeline;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kadr_core::clip::{Clip, ClipContent};
use kadr_core::effect::{EffectKind, Stabilization, TrackedBlur};
use kadr_core::ids::EffectId;
use kadr_core::project::Project;
use kadr_core::time::TimeSpan;
use kadr_media::{
    EncodingSpeed, ExportSinkSettings, MediaBackend, MediaError, VideoCodec,
    VideoEncoderPreference, VideoQuality,
};
use kadr_render::{
    MAXIMUM_COLOR_ADJUSTMENTS_PER_LAYER, MAXIMUM_COLOR_LUTS_PER_LAYER, RenderError,
    RendererPreference,
};

use copying::{CopyPlan, plan_copies};
use video_pipeline::{VideoToWrite, WrittenVideo, write_video};

use crate::clip_geometry::timeline_range_showing_source;
use crate::color_grading::ColorTableLibrary;
use crate::region_tracking::tracked_blur_frames_never_analysed;
use crate::stabilization::{partly_corrected_frame_count_between, stabilization_covers_clip};

pub use animated_gif::{
    DEFAULT_GIF_FRAMES_PER_SECOND, DEFAULT_GIF_SHORTER_SIDE_IN_PIXELS, GIF_FRAME_RATE_CHOICES,
    GIF_SHORTER_SIDE_CHOICES, GifExportRequest, MAXIMUM_GIF_DURATION,
    MAXIMUM_GIF_FRAMES_PER_SECOND, MAXIMUM_GIF_SHORTER_SIDE_IN_PIXELS,
    MINIMUM_GIF_SHORTER_SIDE_IN_PIXELS, export_animated_gif, gif_picture_size,
};
pub use copying::{CopySurvey, NotCopiedPart, NotCopiedReason, survey_copyable_parts};
pub use sound_export::{SoundExportRequest, export_sound, timeline_has_sound};
pub use still_picture::{PictureFileFormat, StillPictureRequest, export_still_picture};

/// What to export as an MP4 video, and how.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportRequest {
    /// The MP4 file to create. Replaced only if the export succeeds.
    pub output_path: PathBuf,
    /// The pictures' compression format: H.264 (the default) or HEVC.
    pub video_codec: VideoCodec,
    /// How much the pictures are compressed: a named level or a bit rate.
    pub video_quality: VideoQuality,
    /// Hardware encoder when available, or always software.
    pub video_encoder_preference: VideoEncoderPreference,
    /// Speed / quality trade-off.
    pub encoding_speed: EncodingSpeed,
    /// GPU when available, or always CPU.
    pub renderer_preference: RendererPreference,
    /// Whether the parts of the videos that nothing changes are copied as they are, not
    /// encoded again: the export is much quicker, and its file as heavy as the videos
    /// (decision record 0160). The file then takes the compression format of the videos
    /// copied, and `video_codec` only when nothing is; [`survey_copyable_parts`] tells
    /// which.
    pub copies_unchanged_parts: bool,
}

/// How far the export has gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportProgress {
    /// Frames written so far.
    pub encoded_frame_count: u64,
    /// Frames in the whole export.
    pub total_frame_count: u64,
}

impl ExportProgress {
    /// Progress from 0 to 1.
    pub fn fraction(&self) -> f64 {
        if self.total_frame_count == 0 {
            return 1.0;
        }
        self.encoded_frame_count as f64 / self.total_frame_count as f64
    }
}

/// Lets another thread (the interface) stop an export. Cheap to clone.
#[derive(Debug, Clone, Default)]
pub struct ExportCancellation {
    is_cancelled: Arc<AtomicBool>,
}

impl ExportCancellation {
    /// A cancellation switch that is off.
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the export to stop as soon as possible.
    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }

    /// Whether [`ExportCancellation::cancel`] was called.
    pub fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::Relaxed)
    }
}

/// What happened during a successful export.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportReport {
    /// The file written.
    pub output_path: PathBuf,
    /// Number of video frames written.
    pub frame_count: u64,
    /// How many of them show a picture copied from a video, not encoded again.
    pub copied_frame_count: u64,
    /// Length of the video.
    pub duration: TimeSpan,
    /// The encoder used, for example `"h264_qsv"`, `"libx265"`, `"aac"`,
    /// `"gif"` or `"png"`.
    pub encoder_name: String,
    /// What rendered the frames, for example `"GPU: Intel(R) Arc(TM) Graphics (Vulkan)"` or `"CPU"`.
    pub renderer_description: String,
    /// Parts of the project that were not rendered as asked, in plain words (a
    /// blur with no tracked region, a colour LUT whose file cannot be read…).
    pub warnings: Vec<String>,
}

/// Why an export failed.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// There is nothing to export.
    #[error("the timeline is empty: add clips before exporting")]
    EmptyTimeline,
    /// The export was cancelled.
    #[error("the export was cancelled")]
    Cancelled,
    /// Reading a source file or writing the video failed.
    #[error(transparent)]
    Media(#[from] MediaError),
    /// Rendering a frame failed.
    #[error(transparent)]
    Render(#[from] RenderError),
    /// The finished file could not be put in place.
    #[error("could not create \"{}\": {reason}", output_path.display())]
    CannotPlaceOutput {
        /// The requested output file.
        output_path: PathBuf,
        /// What the system said.
        reason: String,
    },
    /// This format cannot be written on this machine (HEVC without an encoder,
    /// MP3 without LAME).
    #[error("{reason}")]
    FormatUnavailable {
        /// Why, in plain words, and what to choose instead.
        reason: String,
    },
    /// The settings are outside what the format takes (a GIF too large, a
    /// range outside the timeline, a bit rate out of bounds).
    #[error("{reason}")]
    InvalidSettings {
        /// What is wrong, in plain words.
        reason: String,
    },
    /// The sound alone was asked for, but nothing in the timeline is heard.
    #[error("the timeline has no sound to export: no clip with sound is on a track that is heard")]
    NoSound,
}

/// Any export, for interfaces that run them alike (a background task, a
/// progress bar).
#[derive(Debug, Clone, PartialEq)]
pub enum FileExport {
    /// An MP4 video.
    Video(ExportRequest),
    /// An animated GIF.
    AnimatedGif(GifExportRequest),
    /// The sound alone.
    Sound(SoundExportRequest),
    /// The picture at one moment.
    StillPicture(StillPictureRequest),
}

impl FileExport {
    /// The file it creates.
    pub fn output_path(&self) -> &Path {
        match self {
            Self::Video(request) => &request.output_path,
            Self::AnimatedGif(request) => &request.output_path,
            Self::Sound(request) => &request.output_path,
            Self::StillPicture(request) => &request.output_path,
        }
    }

    /// How many steps its progress counts for `project`: frames for a video
    /// or a GIF (the palette's sample frames included), seconds of sound,
    /// one for a picture.
    pub fn total_step_count(&self, project: &Project) -> u64 {
        match self {
            Self::Video(_) => project
                .settings()
                .frame_rate
                .frame_count_covering(project.timeline().duration()),
            Self::AnimatedGif(request) => animated_gif::total_step_count(project, request),
            Self::Sound(_) => sound_export::total_step_count(project),
            Self::StillPicture(_) => 1,
        }
    }
}

/// Refuses, before anything is written, an export that would fail at once:
/// an empty timeline, settings outside what the format takes, a format this
/// machine cannot write, the sound alone of a silent timeline. Interfaces
/// call it before starting an export in the background, to answer at once.
///
/// # Errors
///
/// The [`ExportError`] the export itself would return.
pub fn check_file_export(
    project: &Project,
    backend: &dyn MediaBackend,
    export: &FileExport,
) -> Result<(), ExportError> {
    match export {
        FileExport::Video(request) => check_video_request(project, backend, request),
        FileExport::AnimatedGif(request) => {
            animated_gif::check_request(project, request).map(|_| ())
        }
        FileExport::Sound(request) => sound_export::check_request(project, backend, request),
        FileExport::StillPicture(_) => {
            if project.timeline().duration().is_zero() {
                Err(ExportError::EmptyTimeline)
            } else {
                Ok(())
            }
        }
    }
}

/// Runs any export: see [`export_project`], [`export_animated_gif`],
/// [`export_sound`] and [`export_still_picture`].
///
/// # Errors
///
/// See [`ExportError`]. On error the requested output file is left untouched.
pub fn export_file(
    project: &Project,
    backend: &dyn MediaBackend,
    export: &FileExport,
    on_progress: &mut dyn FnMut(ExportProgress),
    cancellation: &ExportCancellation,
) -> Result<ExportReport, ExportError> {
    match export {
        FileExport::Video(request) => {
            export_project(project, backend, request, on_progress, cancellation)
        }
        FileExport::AnimatedGif(request) => {
            export_animated_gif(project, backend, request, on_progress, cancellation)
        }
        FileExport::Sound(request) => {
            export_sound(project, backend, request, on_progress, cancellation)
        }
        FileExport::StillPicture(request) => {
            let report = export_still_picture(project, backend, request)?;
            on_progress(ExportProgress {
                encoded_frame_count: 1,
                total_frame_count: 1,
            });
            Ok(report)
        }
    }
}

/// Renders `project` to an MP4 file.
///
/// The frames are prepared, drawn and compressed by three threads at once, while
/// others mix the sound (`video_pipeline.rs`). `on_progress` is called on this
/// one, once for every frame written. `cancellation` is checked before every
/// frame.
///
/// # Errors
///
/// See [`ExportError`]. On error the requested output file is left untouched.
pub fn export_project(
    project: &Project,
    backend: &dyn MediaBackend,
    request: &ExportRequest,
    on_progress: &mut dyn FnMut(ExportProgress),
    cancellation: &ExportCancellation,
) -> Result<ExportReport, ExportError> {
    check_video_request(project, backend, request)?;
    write_then_place(&request.output_path, |temporary_path| {
        write_export(
            project,
            backend,
            request,
            temporary_path,
            on_progress,
            cancellation,
        )
    })
}

/// Refuses a video export of an empty timeline, with a bit rate out of
/// bounds, or in a codec this machine cannot write.
fn check_video_request(
    project: &Project,
    backend: &dyn MediaBackend,
    request: &ExportRequest,
) -> Result<(), ExportError> {
    if project.timeline().duration().is_zero() {
        return Err(ExportError::EmptyTimeline);
    }
    if let Some(reason) = request.video_quality.problem() {
        return Err(ExportError::InvalidSettings { reason });
    }
    match backend
        .export_capabilities()
        .video_unavailability_reason(request.video_codec, request.video_encoder_preference)
    {
        Some(reason) => Err(ExportError::FormatUnavailable { reason }),
        None => Ok(()),
    }
}

/// Writes a file under a temporary name with `write`, then renames it to
/// `output_path`; on failure the temporary file is deleted and `output_path`
/// left as it was.
pub(crate) fn write_then_place(
    output_path: &Path,
    write: impl FnOnce(&Path) -> Result<ExportReport, ExportError>,
) -> Result<ExportReport, ExportError> {
    let temporary_path = temporary_path_for(output_path);
    match write(&temporary_path) {
        Ok(mut report) => {
            fs::rename(&temporary_path, output_path).map_err(|error| {
                let _ = fs::remove_file(&temporary_path);
                ExportError::CannotPlaceOutput {
                    output_path: output_path.to_path_buf(),
                    reason: error.to_string(),
                }
            })?;
            report.output_path = output_path.to_path_buf();
            Ok(report)
        }
        Err(error) => {
            // Best effort: the partial file is useless.
            let _ = fs::remove_file(&temporary_path);
            Err(error)
        }
    }
}

/// The file written while the export is in progress.
fn temporary_path_for(output_path: &Path) -> PathBuf {
    let mut temporary_name = output_path.as_os_str().to_owned();
    temporary_name.push(".exporting");
    PathBuf::from(temporary_name)
}

fn write_export(
    project: &Project,
    backend: &dyn MediaBackend,
    request: &ExportRequest,
    temporary_path: &Path,
    on_progress: &mut dyn FnMut(ExportProgress),
    cancellation: &ExportCancellation,
) -> Result<ExportReport, ExportError> {
    let settings = project.settings();
    let duration = project.timeline().duration();
    let total_frame_count = settings.frame_rate.frame_count_covering(duration);
    let sink_settings = ExportSinkSettings {
        output_path: temporary_path.to_path_buf(),
        width_in_pixels: settings.canvas_size.width_in_pixels,
        height_in_pixels: settings.canvas_size.height_in_pixels,
        frame_rate: settings.frame_rate,
        audio_sample_rate_in_hertz: settings.audio_sample_rate_in_hertz,
        video_codec: request.video_codec,
        video_quality: request.video_quality,
        video_encoder_preference: request.video_encoder_preference,
        encoding_speed: request.encoding_speed,
    };
    let mut write_as_planned = |plan: &CopyPlan| {
        let sink_settings = ExportSinkSettings {
            video_codec: plan.codec,
            ..sink_settings.clone()
        };
        write_video(
            VideoToWrite {
                project,
                backend,
                sink_settings: &sink_settings,
                renderer_preference: request.renderer_preference,
                total_frame_count,
                plan,
                cancellation,
            },
            on_progress,
        )
    };
    let copies = if request.copies_unchanged_parts {
        let codec = request.video_codec;
        plan_copies(project, backend, codec, total_frame_count, cancellation)?
    } else {
        None
    };
    let written_with_copies = copies.as_ref().map(&mut write_as_planned);
    let (written_video, copied_frame_count) = match (written_with_copies, &copies) {
        (Some(Ok(written_video)), Some(plan)) => (written_video, plan.copied_frame_count()),
        (Some(Err(ExportError::Cancelled)), _) => return Err(ExportError::Cancelled),
        (failure, _) => {
            // From the start again, without copies.
            let mut written_video = write_as_planned(&CopyPlan::encoding_everything(
                request.video_codec,
                total_frame_count,
            ))?;
            if let Some(Err(error)) = failure {
                warn_of_failed_copies(&mut written_video, &error);
            }
            (written_video, 0)
        }
    };

    Ok(ExportReport {
        output_path: temporary_path.to_path_buf(),
        frame_count: total_frame_count,
        copied_frame_count,
        duration,
        encoder_name: written_video.encoder_name,
        renderer_description: written_video.renderer_description,
        warnings: written_video.warnings,
    })
}

fn warn_of_failed_copies(video: &mut WrittenVideo, error: &ExportError) {
    video.warnings.push(format!(
        "The unchanged parts of the videos could not be copied, so everything was encoded \
         again: {error}."
    ));
}

/// What a clip's stabilisation does not fully steady: frames shown outside
/// the part of the file it analysed (handles under the transitions of the
/// clips touching it included), and frames whose shake is larger than its
/// enlargement hides.
fn stabilization_warnings(
    project: &Project,
    clip: &Clip,
    effect_id: EffectId,
    stabilization: &Stabilization,
) -> Vec<String> {
    // A freeze frame shows one moment, steadied as its original showed it.
    let (source_start, source_end) = match &clip.content {
        ClipContent::Media(segment) => (segment.source_start, segment.source_end),
        ClipContent::FrozenFrame(frozen_frame) => (
            frozen_frame.source_time,
            frozen_frame.source_time + TimeSpan::from_ticks(1),
        ),
        ClipContent::Text(_) | ClipContent::Subtitle(_) => return Vec::new(),
    };
    let mut warnings = Vec::new();
    if !stabilization_covers_clip(project, clip.id, stabilization) {
        let (first_time, last_time) = stabilization.analysed_range();
        warnings.push(format!(
            "clip {} shows frames outside the part its stabilisation (effect {effect_id}) \
             analysed (from {:.2} s to {:.2} s in the file): they are not steadied; analyse \
             the clip again",
            clip.id,
            first_time.as_seconds(),
            last_time.as_seconds()
        ));
    }
    let partly_corrected =
        partly_corrected_frame_count_between(stabilization, source_start, source_end);
    if partly_corrected > 0 {
        warnings.push(format!(
            "clip {}'s shake is larger than its stabilisation's {:.0} % enlargement hides at \
             {partly_corrected} frames: they are only partly steadied",
            clip.id,
            (stabilization.zoom_factor - 1.0) * 100.0
        ));
    }
    warnings
}

/// Warns where `clip` shows frames its tracked blur never analysed (a
/// transition set or made longer beside it afterwards, or the clip made
/// longer): the blur holds its first or last box there whatever the face does,
/// hidden with the wider margin of a lost frame.
fn frames_never_analysed_warning(
    project: &Project,
    clip: &Clip,
    effect_id: EffectId,
    tracked_blur: &TrackedBlur,
) -> Option<String> {
    let ranges = tracked_blur_frames_never_analysed(project, clip.id, tracked_blur);
    if ranges.is_empty() {
        return None;
    }
    // From the first frame's start to the last one's, as Claude's and the
    // app's ranges to check say it.
    let places: Vec<String> = ranges
        .iter()
        .filter_map(|range| {
            let (start, end) = timeline_range_showing_source(
                project,
                clip.id,
                range.first_source_time,
                range.last_source_time + TimeSpan::from_ticks(1),
            )
            .ok()??;
            Some(format!(
                "from {:.2} s to {:.2} s",
                start.as_seconds(),
                end.as_seconds()
            ))
        })
        .collect();
    let place = if places.is_empty() {
        String::new()
    } else {
        format!(" ({} on the timeline)", places.join(" and "))
    };
    Some(format!(
        "clip {} shows frames its tracked blur (effect {effect_id}) never analysed{place}: the \
         blur holds its first or last box there whatever the face does; check those frames and \
         correct the blur there",
        clip.id
    ))
}

/// Lists, in plain words, what could not be rendered as asked. LUT files are
/// asked of `color_tables`, read while rendering (or now, for clips that were
/// never shown).
pub(crate) fn describe_unrendered_parts(
    project: &Project,
    color_tables: &mut ColorTableLibrary,
) -> Vec<String> {
    let mut warnings = Vec::new();
    for (_, clip) in project.timeline().all_clips() {
        let enabled_effects = clip.effects.iter().filter(|effect| effect.is_enabled);
        let mut color_adjustment_count = 0;
        let mut color_lut_count = 0;
        for effect in enabled_effects {
            match &effect.kind {
                EffectKind::TrackedBlur(tracked_blur) if tracked_blur.region_samples.is_empty() => {
                    warnings.push(format!(
                        "the tracked blur (effect {}) of clip {} hides nothing yet: it has no tracked region",
                        effect.id, clip.id
                    ));
                }
                EffectKind::ColorAdjustment(_) => color_adjustment_count += 1,
                EffectKind::ColorLut(color_lut) => {
                    color_lut_count += 1;
                    let is_applied = color_lut_count <= MAXIMUM_COLOR_LUTS_PER_LAYER
                        && color_lut.strength_fraction > 0.0;
                    if is_applied && let Err(error) = color_tables.table_at(&color_lut.file_path) {
                        warnings.push(format!(
                            "the colour LUT (effect {}) of clip {} was not applied: {error}",
                            effect.id, clip.id
                        ));
                    }
                }
                EffectKind::Stabilization(stabilization) => {
                    warnings.extend(stabilization_warnings(
                        project,
                        clip,
                        effect.id,
                        stabilization,
                    ));
                }
                EffectKind::TrackedBlur(tracked_blur) => {
                    warnings.extend(frames_never_analysed_warning(
                        project,
                        clip,
                        effect.id,
                        tracked_blur,
                    ));
                }
                // One of each at most (validation.rs), always drawn.
                EffectKind::ChromaKey(_) | EffectKind::Sharpen(_) | EffectKind::Vignette(_) => {}
                // Sound effects are computed in Rust whatever the platform:
                // nothing can fail to apply.
                EffectKind::Equalizer(_)
                | EffectKind::Echo(_)
                | EffectKind::Reverb(_)
                | EffectKind::PitchShift(_) => {}
            }
        }
        if color_adjustment_count > MAXIMUM_COLOR_ADJUSTMENTS_PER_LAYER {
            warnings.push(format!(
                "clip {} has {color_adjustment_count} colour adjustments; only the first {MAXIMUM_COLOR_ADJUSTMENTS_PER_LAYER} were applied",
                clip.id
            ));
        }
        if color_lut_count > MAXIMUM_COLOR_LUTS_PER_LAYER {
            warnings.push(format!(
                "clip {} has {color_lut_count} colour LUTs; only the first was applied",
                clip.id
            ));
        }
    }
    warnings
}
