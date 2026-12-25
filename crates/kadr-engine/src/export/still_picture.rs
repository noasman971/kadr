//! Exporting the picture at one moment of the timeline as a PNG or JPEG file
//! (decision record 0102).
//!
//! The picture is the frame the MP4 export would write at that moment: the
//! frame starting at or before it, drawn by the same composer. Interfaces
//! pass the project already at the export size (`project_at_export_size`),
//! as they do for a video.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{ImageEncoder, RgbaImage};
use kadr_core::project::Project;
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_media::{MediaBackend, MediaError};
use kadr_render::{RendererPreference, create_renderer};

use super::frame_composer::FrameComposer;
use super::{ExportError, ExportReport, describe_unrendered_parts, write_then_place};

/// JPEG quality, from 1 to 100: high enough that compression is hard to see.
const JPEG_QUALITY: u8 = 92;

/// The file format of a still picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PictureFileFormat {
    /// Lossless, larger; keeps sharp text and flat colours exact.
    #[default]
    Png,
    /// Compressed, smaller; for photos and video stills.
    Jpeg,
}

impl PictureFileFormat {
    /// Both formats, PNG first.
    pub const ALL: [Self; 2] = [Self::Png, Self::Jpeg];

    /// The file name extension, without the dot.
    pub fn file_extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }

    /// The name shown to people.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
        }
    }

    /// The name reported as the encoder.
    fn encoder_name(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
        }
    }
}

/// What to export as a still picture.
#[derive(Debug, Clone, PartialEq)]
pub struct StillPictureRequest {
    /// The picture file to create. Replaced only if the export succeeds.
    pub output_path: PathBuf,
    /// PNG or JPEG.
    pub format: PictureFileFormat,
    /// The moment on the timeline (the playhead). At or past the timeline's
    /// end, its last frame.
    pub time: Timestamp,
    /// GPU when available, or always CPU.
    pub renderer_preference: RendererPreference,
}

/// Writes the picture `project` shows at `request.time` at the project's
/// size.
///
/// # Errors
///
/// See [`ExportError`]. On error the requested output file is left untouched.
pub fn export_still_picture(
    project: &Project,
    backend: &dyn MediaBackend,
    request: &StillPictureRequest,
) -> Result<ExportReport, ExportError> {
    let duration = project.timeline().duration();
    if duration.is_zero() {
        return Err(ExportError::EmptyTimeline);
    }
    let frame_rate = project.settings().frame_rate;
    let last_moment = Timestamp::ZERO + TimeSpan::from_ticks(duration.ticks() - 1);
    let frame_start = frame_rate.frame_start_at_or_before(request.time.min(last_moment));
    write_then_place(&request.output_path, |temporary_path| {
        let mut composer = FrameComposer::new(create_renderer(request.renderer_preference)?);
        let frame = composer.compose_frame_at::<ExportError>(project, backend, frame_start)?;
        write_picture(&frame.to_rgba(), request.format, temporary_path)?;
        Ok(ExportReport {
            output_path: temporary_path.to_path_buf(),
            frame_count: 1,
            duration: TimeSpan::ZERO,
            encoder_name: request.format.encoder_name().to_string(),
            renderer_description: composer.renderer_description(),
            warnings: describe_unrendered_parts(project, composer.preparer().color_tables()),
            copied_frame_count: 0,
            video_codec: None,
        })
    })
}

fn picture_failure(output_path: &Path, error: impl std::fmt::Display) -> ExportError {
    ExportError::Media(MediaError::EncodingFailed {
        file_path: output_path.to_path_buf(),
        reason: error.to_string(),
    })
}

/// Writes `picture` as `format`; JPEG has no transparency, so its pictures
/// lose the alpha channel (export pictures are opaque).
fn write_picture(
    picture: &RgbaImage,
    format: PictureFileFormat,
    output_path: &Path,
) -> Result<(), ExportError> {
    let file = File::create(output_path).map_err(|error| picture_failure(output_path, error))?;
    let mut writer = BufWriter::new(file);
    let (width, height) = picture.dimensions();
    let written = match format {
        PictureFileFormat::Png => PngEncoder::new(&mut writer).write_image(
            picture.as_raw(),
            width,
            height,
            image::ExtendedColorType::Rgba8,
        ),
        PictureFileFormat::Jpeg => {
            let rgb: Vec<u8> = picture
                .as_raw()
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
                .collect();
            JpegEncoder::new_with_quality(&mut writer, JPEG_QUALITY).write_image(
                &rgb,
                width,
                height,
                image::ExtendedColorType::Rgb8,
            )
        }
    };
    written.map_err(|error| picture_failure(output_path, error))?;
    writer
        .flush()
        .map_err(|error| picture_failure(output_path, error))
}
