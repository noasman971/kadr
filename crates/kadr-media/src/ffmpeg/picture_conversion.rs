//! Turning FFmpeg's decoded pictures into Kadr [`VideoFrame`]s.
//!
//! - 8-bit YUV 4:2:0 pictures (almost every video) are **copied as they are**:
//!   no colour conversion at all.
//! - Other YUV layouts (4:2:2, 4:4:4, 10-bit…) are converted to 8-bit 4:2:0 by
//!   swscale, which keeps the colour matrix.
//! - HDR and BT.2020 pictures are converted to SDR, BT.709 (decision record 0072),
//!   from their 10 bits: `yuv420p10le`, what decoders give for phones' HDR
//!   videos, is read as it is, other layouts go through swscale first.
//! - RGB pictures and pictures with transparency (PNG, WebP…) become RGBA.
//!
//! For the preview, YUV pictures larger than Full HD are made smaller **before**
//! anything else is done to them (decision record 0078): there is then a quarter of
//! a 4K picture to copy, to convert and to draw. Their samples are averaged as a
//! phone's are, those of 10 bits before they lose any.

use std::path::Path;

use ffmpeg_next as ffmpeg;
use ffmpeg_next::format::Pixel;
use image::RgbaImage;
use kadr_core::media_asset::PictureSize;

use super::decoding_failure;
use crate::dynamic_range::{
    ColorTags, PlaneSource, SampleStorage, SdrConverter, SourceColors, SourceMatrix,
    SourcePrimaries, StoredPicture, TransferCurve,
};
use crate::error::MediaError;
use crate::picture_shrinking::{shrink_stored_plane, size_with_longer_side};
use crate::video_frame::{VideoFrame, YuvColorSpace, YuvMatrix, YuvPicture, YuvRange};

/// What a decoded picture becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConversionTarget {
    /// Already 8-bit YUV 4:2:0: copy the planes.
    CopyYuv420,
    /// Another YUV layout: convert to 8-bit YUV 4:2:0.
    ScaleToYuv420,
    /// RGB or transparent: convert to RGBA.
    ScaleToRgba,
}

/// Chooses the target for a pixel format.
fn conversion_target_for(format: Pixel) -> ConversionTarget {
    if matches!(format, Pixel::YUV420P | Pixel::YUVJ420P) {
        return ConversionTarget::CopyYuv420;
    }
    let name = pixel_format_name(format);
    let is_rgb_or_transparent = ["rgb", "bgr", "gbr", "pal8", "yuva", "ya8", "ya16"]
        .iter()
        .any(|marker| name.contains(marker));
    if is_rgb_or_transparent {
        ConversionTarget::ScaleToRgba
    } else {
        ConversionTarget::ScaleToYuv420
    }
}

/// Whether pictures in `format` are read as RGBA: RGB pictures, and pictures
/// that may be transparent. No YUV matrix is involved in reading them.
pub(crate) fn is_read_as_rgba(format: Pixel) -> bool {
    conversion_target_for(format) == ConversionTarget::ScaleToRgba
}

/// Parts of FFmpeg's pixel format names that mean pictures may be transparent:
/// YUV or grey levels with alpha, RGB with alpha in any order, and palettes
/// (whose colours may be transparent). All of them are read as RGBA, alpha kept.
const TRANSPARENT_FORMAT_MARKERS: [&str; 9] = [
    "yuva", "ya8", "ya16", "rgba", "bgra", "argb", "abgr", "gbrap", "pal8",
];

/// Whether pictures in `format` may be transparent (they are read as RGBA,
/// with their alpha).
pub(crate) fn has_transparency(format: Pixel) -> bool {
    let name = pixel_format_name(format);
    TRANSPARENT_FORMAT_MARKERS
        .iter()
        .any(|marker| name.contains(marker))
}

/// Whether the pixel format itself says "full range" (the old `yuvj` formats).
pub(crate) fn is_full_range_format(format: Pixel) -> bool {
    pixel_format_name(format).starts_with("yuvj")
}

/// FFmpeg's name of a pixel format, for example `"yuv422p10le"` (empty if unknown).
pub(crate) fn pixel_format_name(format: Pixel) -> &'static str {
    format
        .descriptor()
        .map_or("", |descriptor| descriptor.name())
}

/// What a decoded picture, or the decoder of a stream, says of its colours.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AnnouncedColors {
    format: Pixel,
    space: ffmpeg::color::Space,
    range: ffmpeg::color::Range,
    primaries: ffmpeg::color::Primaries,
    transfer: ffmpeg::color::TransferCharacteristic,
    width: u32,
    height: u32,
}

impl From<&ffmpeg::frame::Video> for AnnouncedColors {
    fn from(picture: &ffmpeg::frame::Video) -> Self {
        Self {
            format: picture.format(),
            space: picture.color_space(),
            range: picture.color_range(),
            primaries: picture.color_primaries(),
            transfer: picture.color_transfer_characteristic(),
            width: picture.width(),
            height: picture.height(),
        }
    }
}

impl From<&ffmpeg::decoder::Video> for AnnouncedColors {
    fn from(decoder: &ffmpeg::decoder::Video) -> Self {
        Self {
            format: decoder.format(),
            space: decoder.color_space(),
            range: decoder.color_range(),
            primaries: decoder.color_primaries(),
            transfer: decoder.color_transfer_characteristic(),
            width: decoder.width(),
            height: decoder.height(),
        }
    }
}

/// The colour space of a decoded YUV picture, from its metadata, its format and,
/// when the file says nothing, its size.
pub(crate) fn color_space_of(colors: impl Into<AnnouncedColors>) -> YuvColorSpace {
    let colors = colors.into();
    let matrix = match colors.space {
        ffmpeg::color::Space::BT709 => YuvMatrix::Bt709,
        ffmpeg::color::Space::BT470BG
        | ffmpeg::color::Space::SMPTE170M
        | ffmpeg::color::Space::FCC => YuvMatrix::Bt601,
        _ => YuvMatrix::assumed_for_size(colors.width, colors.height),
    };
    YuvColorSpace {
        matrix,
        range: range_of(colors),
    }
}

/// The range of a decoded YUV picture's values.
fn range_of(colors: AnnouncedColors) -> YuvRange {
    match colors.range {
        ffmpeg::color::Range::JPEG => YuvRange::Full,
        ffmpeg::color::Range::MPEG => YuvRange::Limited,
        ffmpeg::color::Range::Unspecified if is_full_range_format(colors.format) => YuvRange::Full,
        ffmpeg::color::Range::Unspecified => YuvRange::Limited,
    }
}

/// The colours of an HDR or BT.2020 picture, to convert to SDR; `None` for an
/// ordinary one, and for RGB pictures, whose colours are shown as they are.
pub(crate) fn colors_to_convert_of(colors: impl Into<AnnouncedColors>) -> Option<SourceColors> {
    use ffmpeg::color::{Primaries, Space, TransferCharacteristic};

    let colors = colors.into();
    if is_read_as_rgba(colors.format) {
        return None;
    }
    ColorTags {
        matrix: match colors.space {
            Space::BT709 => Some(SourceMatrix::Bt709),
            Space::BT470BG | Space::SMPTE170M | Space::FCC => Some(SourceMatrix::Bt601),
            Space::BT2020NCL | Space::BT2020CL => Some(SourceMatrix::Bt2020),
            _ => None,
        },
        range: Some(range_of(colors)),
        primaries: match colors.primaries {
            Primaries::BT709 => Some(SourcePrimaries::Bt709),
            Primaries::BT2020 => Some(SourcePrimaries::Bt2020),
            _ => None,
        },
        transfer: match colors.transfer {
            TransferCharacteristic::ARIB_STD_B67 => Some(TransferCurve::Hlg),
            TransferCharacteristic::SMPTE2084 => Some(TransferCurve::Pq),
            TransferCharacteristic::Unspecified => None,
            _ => Some(TransferCurve::Sdr),
        },
    }
    .colors_to_convert()
}

/// Whether the pictures of a stream reach Kadr as an export writes them: 8-bit YUV 4:2:0,
/// BT.709, limited range, and not HDR.
pub(crate) fn has_export_colors(decoder: &ffmpeg::decoder::Video) -> bool {
    decoder.format() == Pixel::YUV420P
        && color_space_of(decoder) == YuvColorSpace::BT709_LIMITED
        && colors_to_convert_of(decoder).is_none()
}

/// The layout swscale brings HDR and BT.2020 pictures to when [`converted_to_sdr`]
/// cannot read theirs: 4:2:0 with 10 bits, the most a phone films.
pub(crate) const FORMAT_CONVERTED_TO_SDR: Pixel = Pixel::YUV420P10LE;

/// How the samples of a layout [`converted_to_sdr`] can read are stored.
fn readable_sample_storage(format: Pixel) -> Option<SampleStorage> {
    match format {
        Pixel::YUV420P | Pixel::YUVJ420P => Some(SampleStorage::EightBits),
        Pixel::YUV420P10LE => Some(SampleStorage::TenBitsLow),
        _ => None,
    }
}

/// `colors` once swscale has scaled a picture in `source_format`: it turns the
/// old full-range `yuvj` formats into limited range, and keeps other values.
pub(crate) fn colors_after_scaling(source_format: Pixel, colors: SourceColors) -> SourceColors {
    if is_full_range_format(source_format) {
        SourceColors {
            range: YuvRange::Limited,
            ..colors
        }
    } else {
        colors
    }
}

/// A planar YUV 4:2:0 picture of 8 or 10 bits, whose values mean `colors`, as an
/// SDR one: BT.709, limited range, 8 bits. Fails for any other layout.
pub(crate) fn converted_to_sdr(
    converter: &mut SdrConverter,
    picture: &ffmpeg::frame::Video,
    colors: SourceColors,
) -> Result<YuvPicture, String> {
    converter
        .convert(&stored_picture_of(picture, colors)?)
        .map_err(|error| error.to_string())
}

/// A planar YUV 4:2:0 picture of 8 or 10 bits where its decoder left it. Fails for any
/// other layout.
fn stored_picture_of(
    picture: &ffmpeg::frame::Video,
    colors: SourceColors,
) -> Result<StoredPicture<'_>, String> {
    let storage = readable_sample_storage(picture.format()).ok_or_else(|| {
        format!(
            "its layout is {}, not 4:2:0 with 8 or 10 bits",
            pixel_format_name(picture.format())
        )
    })?;
    Ok(StoredPicture {
        width: picture.width() as usize,
        height: picture.height() as usize,
        planes: std::array::from_fn(|index| PlaneSource::Buffer {
            bytes: picture.data(index),
            row_step: picture.stride(index),
            pixel_step: storage.bytes_per_sample(),
            storage,
        }),
        bit_depth: storage.bit_depth(),
        colors,
    })
}

/// Pictures up to this size are never made smaller, whatever the preview needs: there
/// is little to win, and they are shown exactly as the export reads them.
const LARGEST_PICTURE_LEFT_WHOLE_IN_PIXELS: u64 = 1920 * 1080;

/// Converts decoded pictures, reusing one swscale context while the pictures
/// keep the same format and size.
#[derive(Default)]
pub(crate) struct PictureConverter {
    /// The length the longer side of large pictures is reduced to; `None` to give every
    /// picture at its own size.
    sufficient_longer_side: Option<u32>,
    cached_scaler: Option<CachedScaler>,
    sdr_converter: SdrConverter,
}

/// What a swscale context was made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScalerRequest {
    source_format: Pixel,
    target_format: Pixel,
    source_size: PictureSize,
    target_size: PictureSize,
}

struct CachedScaler {
    request: ScalerRequest,
    scaler: ffmpeg::software::scaling::Context,
}

fn size_of(picture: &ffmpeg::frame::Video) -> PictureSize {
    PictureSize {
        width_in_pixels: picture.width(),
        height_in_pixels: picture.height(),
    }
}

impl PictureConverter {
    /// A converter for the preview: the longer side of the pictures it gives has
    /// `sufficient_longer_side` pixels or more, not always all of its own.
    pub(crate) fn for_pictures_shown_at(sufficient_longer_side: u32) -> Self {
        Self {
            sufficient_longer_side: Some(sufficient_longer_side),
            ..Self::default()
        }
    }

    /// The size `picture` is made smaller to; `None` when it is given whole.
    fn smaller_size_for(&self, picture: &ffmpeg::frame::Video) -> Option<PictureSize> {
        let longer_side = self.sufficient_longer_side?;
        let size = size_of(picture);
        let pixel_count = u64::from(size.width_in_pixels) * u64::from(size.height_in_pixels);
        // RGB pictures and transparent ones are images: read once, and kept.
        if pixel_count <= LARGEST_PICTURE_LEFT_WHOLE_IN_PIXELS || is_read_as_rgba(picture.format())
        {
            return None;
        }
        size_with_longer_side(size, longer_side)
    }

    /// Converts one decoded picture.
    pub(crate) fn convert(
        &mut self,
        picture: &ffmpeg::frame::Video,
        file_path: &Path,
    ) -> Result<VideoFrame, MediaError> {
        if let Some(smaller_size) = self.smaller_size_for(picture) {
            return self
                .convert_smaller(picture, smaller_size, file_path)
                .map(VideoFrame::Yuv420);
        }
        if let Some(colors) = colors_to_convert_of(picture) {
            return self.convert_to_sdr(picture, colors, file_path);
        }
        match conversion_target_for(picture.format()) {
            ConversionTarget::CopyYuv420 => Ok(VideoFrame::Yuv420(copy_yuv420_planes(
                picture,
                color_space_of(picture),
                file_path,
            )?)),
            ConversionTarget::ScaleToYuv420 => {
                let converted = self.scale(picture, Pixel::YUV420P, size_of(picture), file_path)?;
                Ok(VideoFrame::Yuv420(copy_yuv420_planes(
                    &converted,
                    color_space_after_scaling(picture),
                    file_path,
                )?))
            }
            ConversionTarget::ScaleToRgba => {
                let converted = self.scale(picture, Pixel::RGBA, size_of(picture), file_path)?;
                Ok(VideoFrame::Rgba(copy_rgba_plane(&converted, file_path)?))
            }
        }
    }

    /// Converts an HDR or BT.2020 picture to SDR.
    fn convert_to_sdr(
        &mut self,
        picture: &ffmpeg::frame::Video,
        colors: SourceColors,
        file_path: &Path,
    ) -> Result<VideoFrame, MediaError> {
        let converted = if readable_sample_storage(picture.format()).is_some() {
            converted_to_sdr(&mut self.sdr_converter, picture, colors)
        } else {
            let scaled = self.scale(
                picture,
                FORMAT_CONVERTED_TO_SDR,
                size_of(picture),
                file_path,
            )?;
            let colors = colors_after_scaling(picture.format(), colors);
            converted_to_sdr(&mut self.sdr_converter, &scaled, colors)
        };
        converted
            .map(VideoFrame::Yuv420)
            .map_err(|error| decoding_failure(file_path, "converting an HDR picture", error))
    }

    /// Converts a YUV picture to `size`, smaller than its own: it is made smaller first,
    /// so that the rest is done to few pixels.
    fn convert_smaller(
        &mut self,
        picture: &ffmpeg::frame::Video,
        size: PictureSize,
        file_path: &Path,
    ) -> Result<YuvPicture, MediaError> {
        let colors = colors_to_convert_of(picture);
        if readable_sample_storage(picture.format()).is_some() {
            return self
                .shrink_and_convert(picture, colors, size)
                .map_err(|error| decoding_failure(file_path, "shrinking a picture", error));
        }
        match colors {
            Some(colors) => {
                let scaled = self.scale(picture, FORMAT_CONVERTED_TO_SDR, size, file_path)?;
                let colors = colors_after_scaling(picture.format(), colors);
                converted_to_sdr(&mut self.sdr_converter, &scaled, colors).map_err(|error| {
                    decoding_failure(file_path, "converting an HDR picture", error)
                })
            }
            None => {
                let scaled = self.scale(picture, Pixel::YUV420P, size, file_path)?;
                copy_yuv420_planes(&scaled, color_space_after_scaling(picture), file_path)
            }
        }
    }

    /// [`Self::convert_smaller`] for a planar 4:2:0 picture of 8 or 10 bits, read where
    /// its decoder left it.
    fn shrink_and_convert(
        &mut self,
        picture: &ffmpeg::frame::Video,
        colors: Option<SourceColors>,
        size: PictureSize,
    ) -> Result<YuvPicture, String> {
        let (width, height) = (size.width_in_pixels, size.height_in_pixels);
        let is_eight_bits = conversion_target_for(picture.format()) == ConversionTarget::CopyYuv420;
        let shrunk_to = |colors| {
            stored_picture_of(picture, colors)
                .map(|stored| stored.shrunk_to(width as usize, height as usize))
        };
        let [y, u, v] = match colors {
            Some(colors) => {
                return self
                    .sdr_converter
                    .convert(&shrunk_to(colors)?.as_stored())
                    .map_err(|error| error.to_string());
            }
            None if is_eight_bits => shrunk_yuv420_planes(picture, size),
            None => shrunk_to(SourceColors::ORDINARY)?.into_eight_bit_planes(),
        };
        YuvPicture::from_planes(width, height, y, u, v, color_space_of(picture))
            .map_err(|error| error.to_string())
    }

    /// Converts `picture` to `target_format` and `target_size`.
    fn scale(
        &mut self,
        picture: &ffmpeg::frame::Video,
        target_format: Pixel,
        target_size: PictureSize,
        file_path: &Path,
    ) -> Result<ffmpeg::frame::Video, MediaError> {
        use ffmpeg::software::scaling::Flags;

        let request = ScalerRequest {
            source_format: picture.format(),
            target_format,
            source_size: size_of(picture),
            target_size,
        };
        let matches_picture = self
            .cached_scaler
            .as_ref()
            .is_some_and(|cached| cached.request == request);
        if !matches_picture {
            let scaler = ffmpeg::software::scaling::Context::get(
                request.source_format,
                request.source_size.width_in_pixels,
                request.source_size.height_in_pixels,
                target_format,
                target_size.width_in_pixels,
                target_size.height_in_pixels,
                if request.source_size == target_size {
                    Flags::BILINEAR
                } else {
                    // The average of the pixels each one covers.
                    Flags::AREA
                },
            )
            .map_err(|error| {
                decoding_failure(file_path, "preparing the picture conversion", error)
            })?;
            self.cached_scaler = Some(CachedScaler { request, scaler });
        }
        let cached = self.cached_scaler.as_mut().ok_or_else(|| {
            decoding_failure(
                file_path,
                "preparing the picture conversion",
                "no converter",
            )
        })?;
        let mut converted = ffmpeg::frame::Video::empty();
        cached
            .scaler
            .run(picture, &mut converted)
            .map_err(|error| decoding_failure(file_path, "converting the picture", error))?;
        Ok(converted)
    }
}

/// The colour space of `picture` once swscale has converted it to 8-bit YUV 4:2:0: it
/// turns the old full-range "yuvj" formats into limited range, and keeps the values of
/// others as they are.
fn color_space_after_scaling(picture: &ffmpeg::frame::Video) -> YuvColorSpace {
    let color_space = color_space_of(picture);
    if is_full_range_format(picture.format()) {
        YuvColorSpace {
            range: YuvRange::Limited,
            ..color_space
        }
    } else {
        color_space
    }
}

/// The three planes of an 8-bit YUV 4:2:0 picture at `size`, smaller than its own.
fn shrunk_yuv420_planes(picture: &ffmpeg::frame::Video, size: PictureSize) -> [Vec<u8>; 3] {
    let chroma_size_of = |size: PictureSize| {
        (
            YuvPicture::chroma_width(size.width_in_pixels),
            YuvPicture::chroma_height(size.height_in_pixels),
        )
    };
    let own_size = size_of(picture);
    std::array::from_fn(|plane| {
        let (own_plane_size, plane_size) = if plane == 0 {
            (
                (own_size.width_in_pixels, own_size.height_in_pixels),
                (size.width_in_pixels, size.height_in_pixels),
            )
        } else {
            (chroma_size_of(own_size), chroma_size_of(size))
        };
        shrink_stored_plane(
            picture.data(plane),
            picture.stride(plane),
            own_plane_size,
            plane_size,
        )
    })
}

/// Copies `rows` rows of `row_length` bytes from a plane whose rows are
/// `stride` bytes apart.
fn copy_plane(plane: &[u8], stride: usize, row_length: usize, rows: usize) -> Vec<u8> {
    let mut packed = Vec::with_capacity(row_length * rows);
    for row in 0..rows {
        let start = row * stride;
        packed.extend_from_slice(&plane[start..start + row_length]);
    }
    packed
}

/// Copies the three planes of an 8-bit YUV 4:2:0 picture.
fn copy_yuv420_planes(
    picture: &ffmpeg::frame::Video,
    color_space: YuvColorSpace,
    file_path: &Path,
) -> Result<YuvPicture, MediaError> {
    let (width, height) = (picture.width(), picture.height());
    let (chroma_width, chroma_height) = (
        YuvPicture::chroma_width(width) as usize,
        YuvPicture::chroma_height(height) as usize,
    );
    let y_plane = copy_plane(
        picture.data(0),
        picture.stride(0),
        width as usize,
        height as usize,
    );
    let u_plane = copy_plane(
        picture.data(1),
        picture.stride(1),
        chroma_width,
        chroma_height,
    );
    let v_plane = copy_plane(
        picture.data(2),
        picture.stride(2),
        chroma_width,
        chroma_height,
    );
    YuvPicture::from_planes(width, height, y_plane, u_plane, v_plane, color_space)
        .map_err(|error| decoding_failure(file_path, "reading the picture planes", error))
}

/// Copies an FFmpeg RGBA picture into an image.
pub(crate) fn copy_rgba_plane(
    picture: &ffmpeg::frame::Video,
    file_path: &Path,
) -> Result<RgbaImage, MediaError> {
    let (width, height) = (picture.width(), picture.height());
    let pixels = copy_plane(
        picture.data(0),
        picture.stride(0),
        width as usize * 4,
        height as usize,
    );
    RgbaImage::from_raw(width, height, pixels).ok_or_else(|| {
        decoding_failure(file_path, "reading the picture", "unexpected picture size")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture_shrinking::shrink_yuv_picture_to;

    #[test]
    fn formats_go_to_the_cheapest_target() {
        assert_eq!(
            conversion_target_for(Pixel::YUV420P),
            ConversionTarget::CopyYuv420
        );
        assert_eq!(
            conversion_target_for(Pixel::YUVJ420P),
            ConversionTarget::CopyYuv420
        );
        assert_eq!(
            conversion_target_for(Pixel::YUV422P10LE),
            ConversionTarget::ScaleToYuv420
        );
        assert_eq!(
            conversion_target_for(Pixel::NV12),
            ConversionTarget::ScaleToYuv420
        );
        assert_eq!(
            conversion_target_for(Pixel::RGBA),
            ConversionTarget::ScaleToRgba
        );
        assert_eq!(
            conversion_target_for(Pixel::RGB24),
            ConversionTarget::ScaleToRgba
        );
        assert_eq!(
            conversion_target_for(Pixel::YUVA420P),
            ConversionTarget::ScaleToRgba
        );
    }

    #[test]
    fn formats_with_alpha_or_a_palette_may_be_transparent() {
        for format in [
            Pixel::YUVA420P,
            Pixel::YUVA444P12LE,
            Pixel::RGBA,
            Pixel::ARGB,
            Pixel::BGRA,
            Pixel::ABGR,
            Pixel::GBRAP,
            Pixel::YA8,
            Pixel::PAL8,
        ] {
            assert!(has_transparency(format), "{format:?}");
            assert_eq!(
                conversion_target_for(format),
                ConversionTarget::ScaleToRgba,
                "{format:?} keeps its alpha when read"
            );
        }
        for format in [
            Pixel::YUV420P,
            Pixel::YUV444P10LE,
            Pixel::NV12,
            Pixel::GRAY8,
            Pixel::RGB24,
            Pixel::BGRZ,
            Pixel::ZRGB,
            Pixel::GBRP,
            Pixel::RGB48LE,
        ] {
            assert!(!has_transparency(format), "{format:?}");
        }
        for format in [Pixel::RGB24, Pixel::BGRZ, Pixel::GBRP, Pixel::RGBA] {
            assert!(is_read_as_rgba(format), "{format:?}");
        }
        for format in [Pixel::YUV420P, Pixel::YUV444P10LE, Pixel::GRAY8] {
            assert!(!is_read_as_rgba(format), "{format:?}");
        }
    }

    #[test]
    fn an_untagged_pictures_matrix_follows_its_size() {
        let matrix_of = |width, height| {
            color_space_of(&ffmpeg::frame::Video::new(Pixel::YUV420P, width, height)).matrix
        };
        assert_eq!(matrix_of(1920, 1080), YuvMatrix::Bt709);
        // A wide film, less than 720 lines high.
        assert_eq!(matrix_of(1280, 534), YuvMatrix::Bt709);
        assert_eq!(matrix_of(640, 480), YuvMatrix::Bt601);
    }

    #[test]
    fn only_hdr_and_bt2020_pictures_are_converted_to_sdr() {
        use ffmpeg::color::{Primaries, Space, TransferCharacteristic};

        let tagged = |format, matrix, primaries, transfer| {
            let mut picture = ffmpeg::frame::Video::new(format, 32, 16);
            picture.set_color_space(matrix);
            picture.set_color_primaries(primaries);
            picture.set_color_transfer_characteristic(transfer);
            colors_to_convert_of(&picture)
        };
        let hlg = tagged(
            Pixel::YUV420P10LE,
            Space::BT2020NCL,
            Primaries::BT2020,
            TransferCharacteristic::ARIB_STD_B67,
        );
        assert_eq!(
            hlg,
            Some(SourceColors {
                matrix: SourceMatrix::Bt2020,
                range: YuvRange::Limited,
                primaries: SourcePrimaries::Bt2020,
                transfer: TransferCurve::Hlg,
            })
        );
        let pq = tagged(
            Pixel::P010LE,
            Space::Unspecified,
            Primaries::Unspecified,
            TransferCharacteristic::SMPTE2084,
        );
        assert_eq!(pq.map(|colors| colors.transfer), Some(TransferCurve::Pq));
        let wide_gamut_sdr = tagged(
            Pixel::YUV420P10LE,
            Space::BT2020NCL,
            Primaries::BT2020,
            TransferCharacteristic::BT2020_10,
        );
        assert_eq!(
            wide_gamut_sdr.map(|colors| colors.transfer),
            Some(TransferCurve::Sdr)
        );

        for (matrix, primaries, transfer) in [
            (
                Space::BT709,
                Primaries::BT709,
                TransferCharacteristic::BT709,
            ),
            (
                Space::SMPTE170M,
                Primaries::SMPTE170M,
                TransferCharacteristic::SMPTE170M,
            ),
            (
                Space::Unspecified,
                Primaries::Unspecified,
                TransferCharacteristic::Unspecified,
            ),
        ] {
            for format in [Pixel::YUV420P, Pixel::YUVJ420P, Pixel::YUV420P10LE] {
                assert_eq!(tagged(format, matrix, primaries, transfer), None);
            }
        }
        let rgb = tagged(
            Pixel::GBRP10LE,
            Space::RGB,
            Primaries::BT2020,
            TransferCharacteristic::SMPTE2084,
        );
        assert_eq!(rgb, None, "RGB pictures are read as RGBA");
    }

    /// A flat 64 × 36 picture in the colours of a phone's HLG video, whose 10-bit
    /// samples are `sample`, stored in `format`.
    fn flat_hlg_picture(format: Pixel, sample: [u16; 3]) -> ffmpeg::frame::Video {
        flat_hlg_picture_of(format, sample, (64, 36))
    }

    /// The same, of the given width and height.
    fn flat_hlg_picture_of(
        format: Pixel,
        [y, u, v]: [u16; 3],
        (width, height): (u32, u32),
    ) -> ffmpeg::frame::Video {
        use ffmpeg::color::{Primaries, Range, Space, TransferCharacteristic};

        fn fill(picture: &mut ffmpeg::frame::Video, plane: usize, stored: &[u16]) {
            let bytes: Vec<u8> = stored
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect();
            for pixel in picture.data_mut(plane).chunks_exact_mut(bytes.len()) {
                pixel.copy_from_slice(&bytes);
            }
        }

        let mut picture = ffmpeg::frame::Video::new(format, width, height);
        match format {
            Pixel::YUV420P => {
                for (plane, value) in [y, u, v].into_iter().enumerate() {
                    picture.data_mut(plane).fill((value / 4) as u8);
                }
            }
            Pixel::P010LE => {
                fill(&mut picture, 0, &[y << 6]);
                fill(&mut picture, 1, &[u << 6, v << 6]);
            }
            Pixel::YUV420P12LE => {
                for (plane, value) in [y, u, v].into_iter().enumerate() {
                    fill(&mut picture, plane, &[value << 2]);
                }
            }
            _ => {
                for (plane, value) in [y, u, v].into_iter().enumerate() {
                    fill(&mut picture, plane, &[value]);
                }
            }
        }
        picture.set_color_space(Space::BT2020NCL);
        picture.set_color_primaries(Primaries::BT2020);
        picture.set_color_transfer_characteristic(TransferCharacteristic::ARIB_STD_B67);
        picture.set_color_range(Range::MPEG);
        picture
    }

    #[test]
    fn hdr_pictures_of_every_layout_become_the_same_sdr_picture() {
        // The white of a page, and a skin tone; both a whole number of 8-bit codes.
        for (sample, expected) in [
            ([720, 512, 512], [208_u8, 128, 128]),
            ([504, 460, 560], [134, 114, 150]),
        ] {
            for format in [
                Pixel::YUV420P10LE,
                Pixel::P010LE,
                Pixel::YUV420P12LE,
                Pixel::YUV422P10LE,
                Pixel::YUV444P10LE,
                Pixel::YUV420P,
            ] {
                let converted = PictureConverter::default()
                    .convert(&flat_hlg_picture(format, sample), Path::new("hlg.mp4"))
                    .unwrap();
                let VideoFrame::Yuv420(picture) = converted else {
                    panic!("{format:?}: not YUV");
                };
                assert_eq!((picture.width(), picture.height()), (64, 36));
                assert_eq!(picture.color_space(), YuvColorSpace::BT709_LIMITED);
                let planes = [picture.y_plane(), picture.u_plane(), picture.v_plane()];
                for (plane, expected) in planes.into_iter().zip(expected) {
                    assert!(
                        plane.iter().all(|value| value.abs_diff(expected) <= 1),
                        "{format:?} {sample:?}: {} instead of {expected}",
                        plane[0]
                    );
                }
            }
        }
    }

    /// A picture of `width` × `height` in `format` whose samples all differ from their
    /// neighbours, in the range of an ordinary video.
    fn detailed_picture(format: Pixel, width: u32, height: u32) -> ffmpeg::frame::Video {
        let mut picture = ffmpeg::frame::Video::new(format, width, height);
        let is_ten_bits = format == Pixel::YUV420P10LE;
        for plane in 0..picture.planes() {
            let stride = picture.stride(plane);
            let (pairs, _) = picture.data_mut(plane).as_chunks_mut::<2>();
            for (index, bytes) in pairs.iter_mut().enumerate() {
                let (row, column) = (index * 2 / stride, index * 2 % stride);
                let value = (row * 31 + column * 17 + plane * 5) % 800 + 80;
                *bytes = if is_ten_bits {
                    (value as u16).to_le_bytes()
                } else {
                    [(value / 4) as u8, (value / 3 % 256) as u8]
                };
            }
        }
        picture
    }

    fn converted(converter: &mut PictureConverter, picture: &ffmpeg::frame::Video) -> YuvPicture {
        let VideoFrame::Yuv420(picture) = converter
            .convert(picture, Path::new("video.mp4"))
            .expect("the picture is converted")
        else {
            panic!("not YUV");
        };
        picture
    }

    #[test]
    fn large_pictures_are_the_whole_ones_made_smaller_for_the_preview() {
        let size = PictureSize {
            width_in_pixels: 1920,
            height_in_pixels: 1080,
        };
        for (format, tolerance) in [
            (Pixel::YUV420P, 0),
            (Pixel::YUVJ420P, 0),
            // Averaged in 10 bits instead of rounded to 8 first.
            (Pixel::YUV420P10LE, 1),
        ] {
            let picture = detailed_picture(format, 3840, 2160);
            let whole = converted(&mut PictureConverter::default(), &picture);
            let expected = shrink_yuv_picture_to(&whole, size);
            let small = converted(&mut PictureConverter::for_pictures_shown_at(1920), &picture);
            assert_eq!((small.width(), small.height()), (1920, 1080), "{format:?}");
            assert_eq!(small.color_space(), whole.color_space(), "{format:?}");
            for (plane, expected) in [
                (small.y_plane(), expected.y_plane()),
                (small.u_plane(), expected.u_plane()),
                (small.v_plane(), expected.v_plane()),
            ] {
                let largest_difference = plane
                    .iter()
                    .zip(expected)
                    .map(|(value, expected)| value.abs_diff(*expected))
                    .max();
                assert!(
                    largest_difference <= Some(tolerance),
                    "{format:?}: {largest_difference:?}"
                );
            }
        }
    }

    #[test]
    fn the_preview_reads_pictures_up_to_full_hd_whole() {
        // Standing up as well, and even when a thumbnail needs far less.
        for (width, height) in [(1920, 1080), (1080, 1920), (640, 360)] {
            for format in [Pixel::YUV420P, Pixel::YUV420P10LE] {
                let picture = detailed_picture(format, width, height);
                assert_eq!(
                    converted(&mut PictureConverter::for_pictures_shown_at(160), &picture),
                    converted(&mut PictureConverter::default(), &picture),
                    "{format:?} at {width} × {height}"
                );
            }
        }
        // Large, but asked for whole.
        let picture = detailed_picture(Pixel::YUV420P, 2560, 1440);
        let shown = converted(&mut PictureConverter::for_pictures_shown_at(2560), &picture);
        assert_eq!((shown.width(), shown.height()), (2560, 1440));
        // Images keep their size, and their alpha.
        let image = ffmpeg::frame::Video::new(Pixel::RGBA, 3840, 2160);
        let frame = PictureConverter::for_pictures_shown_at(1920)
            .convert(&image, Path::new("image.png"))
            .unwrap();
        assert!(matches!(frame, VideoFrame::Rgba(image) if image.width() == 3840));
    }

    #[test]
    fn large_pictures_of_every_layout_are_made_smaller_with_their_colours() {
        for format in [
            Pixel::YUV420P,
            Pixel::YUV420P10LE,
            Pixel::P010LE,
            Pixel::YUV422P10LE,
            Pixel::YUV444P10LE,
        ] {
            // The white of a page and its colours, HDR then ordinary.
            let hdr = flat_hlg_picture_of(format, [720, 512, 512], (2560, 1440));
            let mut ordinary = flat_hlg_picture_of(format, [720, 460, 560], (2560, 1440));
            ordinary.set_color_space(ffmpeg::color::Space::BT709);
            ordinary.set_color_primaries(ffmpeg::color::Primaries::BT709);
            ordinary
                .set_color_transfer_characteristic(ffmpeg::color::TransferCharacteristic::BT709);
            for (picture, expected) in [(hdr, [208_u8, 128, 128]), (ordinary, [180, 115, 140])] {
                let mut converter = PictureConverter::for_pictures_shown_at(1280);
                let small = converted(&mut converter, &picture);
                assert_eq!((small.width(), small.height()), (1280, 720), "{format:?}");
                assert_eq!(small.color_space(), YuvColorSpace::BT709_LIMITED);
                let planes = [small.y_plane(), small.u_plane(), small.v_plane()];
                for (plane, expected) in planes.into_iter().zip(expected) {
                    assert!(
                        plane.iter().all(|value| value.abs_diff(expected) <= 1),
                        "{format:?}: {} instead of {expected}",
                        plane[0]
                    );
                }
            }
        }
    }

    #[test]
    fn planes_are_copied_without_row_padding() {
        let padded_plane = [1, 2, 0, 0, 3, 4, 0, 0];
        assert_eq!(copy_plane(&padded_plane, 4, 2, 2), vec![1, 2, 3, 4]);
    }
}
