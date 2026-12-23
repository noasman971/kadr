//! Still pictures (PNG, JPEG, WebP) for the Android backend.
//!
//! Android's `MediaExtractor` only reads video and audio files. Pictures are
//! decoded with the pure-Rust decoders of the `image` crate instead, which need
//! no system library and behave the same everywhere. The FFmpeg backend reads
//! the same formats on desktop.

use std::path::Path;
use std::sync::Arc;

use image::{ImageDecoder, ImageFormat, ImageReader};
use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::Timestamp;

use crate::backend::{ChromaSubsampling, VideoFrameSource, VideoStreamDetails};
use crate::error::MediaError;
use crate::picture_shrinking::{PlaneSamples, shrink_plane, size_with_longer_side};
use crate::video_frame::VideoFrame;

/// Picture formats the Android backend reads.
const SUPPORTED_PICTURE_FORMATS: [ImageFormat; 3] =
    [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP];

/// The picture format of the file, recognised from its first bytes; `None` when
/// it is not a supported picture (a video, a sound, or a missing file).
pub(crate) fn picture_format_of(file_path: &Path) -> Option<ImageFormat> {
    let format = ImageReader::open(file_path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .format()?;
    SUPPORTED_PICTURE_FORMATS
        .contains(&format)
        .then_some(format)
}

/// Describes a picture file without decoding all of it.
///
/// # Errors
///
/// Fails when the file cannot be read as a picture.
pub(crate) fn probe_picture(file_path: &Path) -> Result<MediaAssetDescription, MediaError> {
    let (width_in_pixels, height_in_pixels) = open_reader(file_path)?
        .into_dimensions()
        .map_err(|error| picture_failure(file_path, "reading the picture size", error))?;
    Ok(MediaAssetDescription {
        file_path: file_path.to_path_buf(),
        display_name: super::display_name_of(file_path),
        kind: MediaKind::Image,
        duration: None,
        picture_size: Some(PictureSize {
            width_in_pixels,
            height_in_pixels,
        }),
        frame_rate: None,
        audio_format: None,
    })
}

/// Describes how a picture file is stored, as the FFmpeg backend does: its
/// format's codec name, its size (pictures are upright), its depth, and whether
/// it may be transparent.
///
/// # Errors
///
/// Fails when the file cannot be read as a picture.
pub(crate) fn describe_picture(file_path: &Path) -> Result<VideoStreamDetails, MediaError> {
    let reader = open_reader(file_path)?;
    let format = reader.format();
    let decoder = reader
        .into_decoder()
        .map_err(|error| picture_failure(file_path, "reading the picture header", error))?;
    let (width_in_pixels, height_in_pixels) = decoder.dimensions();
    let color_type = decoder.color_type();
    let channel_count = u16::from(color_type.channel_count()).max(1);
    let bits_per_sample = u8::try_from(color_type.bits_per_pixel() / channel_count).unwrap_or(8);
    // JPEG stores colours as YUV 4:2:0 (nearly always); three channels of RGB
    // count as 4:4:4, grey and transparent pictures as other layouts, as
    // FFmpeg's pixel formats do.
    let chroma_subsampling = match (format, channel_count) {
        (Some(ImageFormat::Jpeg), 3) => ChromaSubsampling::Yuv420,
        (_, 3) => ChromaSubsampling::Yuv444,
        _ => ChromaSubsampling::Other,
    };
    let codec_name = match format {
        Some(ImageFormat::Jpeg) => "mjpeg",
        Some(ImageFormat::WebP) => "webp",
        _ => "png",
    };
    Ok(VideoStreamDetails {
        codec_name: codec_name.to_string(),
        picture_size: PictureSize {
            width_in_pixels,
            height_in_pixels,
        },
        orientation: PictureOrientation::UPRIGHT,
        frame_rate: None,
        bits_per_sample,
        chroma_subsampling,
        bit_rate_in_bits_per_second: None,
        has_transparency: color_type.has_alpha(),
    })
}

/// A picture file, decoded once and shown at every time.
pub(crate) struct StillPictureSource {
    picture: Arc<VideoFrame>,
}

impl StillPictureSource {
    /// Decodes the picture at `file_path`.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be decoded.
    pub(crate) fn open(file_path: &Path) -> Result<Self, MediaError> {
        let picture = open_reader(file_path)?
            .decode()
            .map_err(|error| picture_failure(file_path, "decoding the picture", error))?;
        Ok(Self {
            picture: Arc::new(VideoFrame::Rgba(picture.to_rgba8())),
        })
    }

    /// Like [`Self::open`], the picture shrunk so that its longer side has
    /// `sufficient_longer_side` pixels if it has more. A picture that may be
    /// transparent keeps its size: averaging would mix in the colours hidden under
    /// its transparent parts.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be decoded.
    pub(crate) fn open_reduced(
        file_path: &Path,
        sufficient_longer_side: u32,
    ) -> Result<Self, MediaError> {
        let picture = open_reader(file_path)?
            .decode()
            .map_err(|error| picture_failure(file_path, "decoding the picture", error))?;
        let own_size = PictureSize {
            width_in_pixels: picture.width(),
            height_in_pixels: picture.height(),
        };
        let reduced_size = (!picture.color().has_alpha())
            .then(|| size_with_longer_side(own_size, sufficient_longer_side))
            .flatten();
        let mut rgba = picture.to_rgba8();
        if let Some(PictureSize {
            width_in_pixels: width,
            height_in_pixels: height,
        }) = reduced_size
        {
            let shrunk = shrink_plane(
                &PlaneSamples {
                    samples: rgba.as_raw().as_slice(),
                    width: own_size.width_in_pixels,
                    height: own_size.height_in_pixels,
                    channel_count: 4,
                },
                width,
                height,
            );
            // Always as many samples as the size asks for.
            rgba = image::RgbaImage::from_raw(width, height, shrunk).unwrap_or(rgba);
        }
        Ok(Self {
            picture: Arc::new(VideoFrame::Rgba(rgba)),
        })
    }
}

impl VideoFrameSource for StillPictureSource {
    fn frame_at(&mut self, _source_time: Timestamp) -> Result<Arc<VideoFrame>, MediaError> {
        Ok(Arc::clone(&self.picture))
    }
}

/// Opens a picture file with its format recognised from its content.
fn open_reader(
    file_path: &Path,
) -> Result<ImageReader<std::io::BufReader<std::fs::File>>, MediaError> {
    ImageReader::open(file_path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|error| MediaError::CannotOpenFile {
            file_path: file_path.to_path_buf(),
            reason: error.to_string(),
        })
}

/// Builds the "could not decode" error for a picture.
fn picture_failure(file_path: &Path, step: &str, error: impl std::fmt::Display) -> MediaError {
    MediaError::DecodingFailed {
        file_path: file_path.to_path_buf(),
        reason: format!("{step}: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};

    use super::*;

    fn write_picture(directory: &Path, name: &str, format: ImageFormat) -> std::path::PathBuf {
        let path = directory.join(name);
        // RGB rather than RGBA: JPEG has no transparency.
        let picture = RgbImage::from_fn(6, 4, |x, y| Rgb([x as u8 * 40, y as u8 * 60, 200]));
        picture.save_with_format(&path, format).unwrap();
        path
    }

    #[test]
    fn pictures_are_recognised_by_their_content_not_their_name() {
        let directory = tempfile::tempdir().unwrap();
        let png_named_jpg = write_picture(directory.path(), "photo.jpg", ImageFormat::Png);
        let not_a_picture = directory.path().join("clip.mp4");
        std::fs::write(&not_a_picture, b"\x00\x00\x00\x18ftypmp42").unwrap();

        assert_eq!(picture_format_of(&png_named_jpg), Some(ImageFormat::Png));
        assert_eq!(picture_format_of(&not_a_picture), None);
        assert_eq!(
            picture_format_of(&directory.path().join("missing.png")),
            None
        );
    }

    #[test]
    fn probing_gives_the_size_and_no_duration() {
        let directory = tempfile::tempdir().unwrap();
        let path = write_picture(directory.path(), "logo.png", ImageFormat::Png);

        let description = probe_picture(&path).unwrap();

        assert_eq!(description.kind, MediaKind::Image);
        assert_eq!(description.duration, None);
        assert_eq!(
            description.picture_size,
            Some(PictureSize {
                width_in_pixels: 6,
                height_in_pixels: 4
            })
        );
        assert_eq!(description.display_name, "logo.png");
    }

    #[test]
    fn pictures_are_described_with_their_transparency() {
        let directory = tempfile::tempdir().unwrap();
        let photo = write_picture(directory.path(), "photo.jpg", ImageFormat::Jpeg);
        let logo = directory.path().join("logo.png");
        image::RgbaImage::new(6, 4)
            .save_with_format(&logo, ImageFormat::Png)
            .unwrap();

        let photo_details = describe_picture(&photo).unwrap();
        let logo_details = describe_picture(&logo).unwrap();

        assert_eq!(photo_details.codec_name, "mjpeg");
        assert!(photo_details.is_eight_bit_yuv420());
        assert!(!photo_details.has_transparency);
        assert_eq!(
            photo_details.picture_size,
            PictureSize {
                width_in_pixels: 6,
                height_in_pixels: 4
            }
        );
        assert_eq!(logo_details.codec_name, "png");
        assert!(logo_details.has_transparency);
        assert_eq!(logo_details.chroma_subsampling, ChromaSubsampling::Other);
        assert_eq!(logo_details.orientation, PictureOrientation::UPRIGHT);
    }

    #[test]
    fn the_same_picture_is_shown_at_every_time() {
        let directory = tempfile::tempdir().unwrap();
        let path = write_picture(directory.path(), "photo.jpg", ImageFormat::Jpeg);
        let mut source = StillPictureSource::open(&path).unwrap();

        let first = source.frame_at(Timestamp::ZERO).unwrap();
        let later = source.frame_at(Timestamp::from_whole_seconds(30)).unwrap();

        assert!(Arc::ptr_eq(&first, &later));
        assert_eq!((first.width(), first.height()), (6, 4));
    }
}
