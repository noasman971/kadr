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

use std::path::Path;

use ffmpeg_next as ffmpeg;
use ffmpeg_next::format::Pixel;
use image::RgbaImage;

use super::decoding_failure;
use crate::dynamic_range::{
    ColorTags, PlaneSource, SampleStorage, SdrConverter, SourceColors, SourceMatrix,
    SourcePrimaries, StoredPicture, TransferCurve,
};
use crate::error::MediaError;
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

/// The colour space of a decoded YUV picture, from its metadata, its format and,
/// when the file says nothing, its size.
pub(crate) fn color_space_of(picture: &ffmpeg::frame::Video) -> YuvColorSpace {
    let matrix = match picture.color_space() {
        ffmpeg::color::Space::BT709 => YuvMatrix::Bt709,
        ffmpeg::color::Space::BT470BG
        | ffmpeg::color::Space::SMPTE170M
        | ffmpeg::color::Space::FCC => YuvMatrix::Bt601,
        _ => YuvMatrix::assumed_for_size(picture.width(), picture.height()),
    };
    YuvColorSpace {
        matrix,
        range: range_of(picture),
    }
}

/// The range of a decoded YUV picture's values.
fn range_of(picture: &ffmpeg::frame::Video) -> YuvRange {
    match picture.color_range() {
        ffmpeg::color::Range::JPEG => YuvRange::Full,
        ffmpeg::color::Range::MPEG => YuvRange::Limited,
        ffmpeg::color::Range::Unspecified if is_full_range_format(picture.format()) => {
            YuvRange::Full
        }
        ffmpeg::color::Range::Unspecified => YuvRange::Limited,
    }
}

/// The colours of an HDR or BT.2020 picture, to convert to SDR; `None` for an
/// ordinary one, and for RGB pictures, whose colours are shown as they are.
pub(crate) fn colors_to_convert_of(picture: &ffmpeg::frame::Video) -> Option<SourceColors> {
    use ffmpeg::color::{Primaries, Space, TransferCharacteristic};

    if is_read_as_rgba(picture.format()) {
        return None;
    }
    ColorTags {
        matrix: match picture.color_space() {
            Space::BT709 => Some(SourceMatrix::Bt709),
            Space::BT470BG | Space::SMPTE170M | Space::FCC => Some(SourceMatrix::Bt601),
            Space::BT2020NCL | Space::BT2020CL => Some(SourceMatrix::Bt2020),
            _ => None,
        },
        range: Some(range_of(picture)),
        primaries: match picture.color_primaries() {
            Primaries::BT709 => Some(SourcePrimaries::Bt709),
            Primaries::BT2020 => Some(SourcePrimaries::Bt2020),
            _ => None,
        },
        transfer: match picture.color_transfer_characteristic() {
            TransferCharacteristic::ARIB_STD_B67 => Some(TransferCurve::Hlg),
            TransferCharacteristic::SMPTE2084 => Some(TransferCurve::Pq),
            TransferCharacteristic::Unspecified => None,
            _ => Some(TransferCurve::Sdr),
        },
    }
    .colors_to_convert()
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
    let storage = readable_sample_storage(picture.format()).ok_or_else(|| {
        format!(
            "its layout is {}, not 4:2:0 with 8 or 10 bits",
            pixel_format_name(picture.format())
        )
    })?;
    converter
        .convert(&StoredPicture {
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
        .map_err(|error| error.to_string())
}

/// Converts decoded pictures, reusing one swscale context while the pictures
/// keep the same format and size.
#[derive(Default)]
pub(crate) struct PictureConverter {
    cached_scaler: Option<CachedScaler>,
    sdr_converter: SdrConverter,
}

struct CachedScaler {
    source_format: Pixel,
    target_format: Pixel,
    width: u32,
    height: u32,
    scaler: ffmpeg::software::scaling::Context,
}

impl PictureConverter {
    /// Converts one decoded picture.
    pub(crate) fn convert(
        &mut self,
        picture: &ffmpeg::frame::Video,
        file_path: &Path,
    ) -> Result<VideoFrame, MediaError> {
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
                let converted = self.scale(picture, Pixel::YUV420P, file_path)?;
                // swscale turns the old full-range "yuvj" formats into limited range;
                // otherwise it keeps the values as they are.
                let mut color_space = color_space_of(picture);
                if is_full_range_format(picture.format()) {
                    color_space.range = YuvRange::Limited;
                }
                Ok(VideoFrame::Yuv420(copy_yuv420_planes(
                    &converted,
                    color_space,
                    file_path,
                )?))
            }
            ConversionTarget::ScaleToRgba => {
                let converted = self.scale(picture, Pixel::RGBA, file_path)?;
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
            let scaled = self.scale(picture, FORMAT_CONVERTED_TO_SDR, file_path)?;
            let colors = colors_after_scaling(picture.format(), colors);
            converted_to_sdr(&mut self.sdr_converter, &scaled, colors)
        };
        converted
            .map(VideoFrame::Yuv420)
            .map_err(|error| decoding_failure(file_path, "converting an HDR picture", error))
    }

    /// Converts `picture` to `target_format` at the same size.
    fn scale(
        &mut self,
        picture: &ffmpeg::frame::Video,
        target_format: Pixel,
        file_path: &Path,
    ) -> Result<ffmpeg::frame::Video, MediaError> {
        let matches_picture = self.cached_scaler.as_ref().is_some_and(|cached| {
            cached.source_format == picture.format()
                && cached.target_format == target_format
                && cached.width == picture.width()
                && cached.height == picture.height()
        });
        if !matches_picture {
            let scaler = ffmpeg::software::scaling::Context::get(
                picture.format(),
                picture.width(),
                picture.height(),
                target_format,
                picture.width(),
                picture.height(),
                ffmpeg::software::scaling::Flags::BILINEAR,
            )
            .map_err(|error| {
                decoding_failure(file_path, "preparing the picture conversion", error)
            })?;
            self.cached_scaler = Some(CachedScaler {
                source_format: picture.format(),
                target_format,
                width: picture.width(),
                height: picture.height(),
                scaler,
            });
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
    fn flat_hlg_picture(format: Pixel, [y, u, v]: [u16; 3]) -> ffmpeg::frame::Video {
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

        let mut picture = ffmpeg::frame::Video::new(format, 64, 36);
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

    #[test]
    fn planes_are_copied_without_row_padding() {
        let padded_plane = [1, 2, 0, 0, 3, 4, 0, 0];
        assert_eq!(copy_plane(&padded_plane, 4, 2, 2), vec![1, 2, 3, 4]);
    }
}
