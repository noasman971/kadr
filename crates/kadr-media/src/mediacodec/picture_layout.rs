//! Where the pixels of a picture sit in a MediaCodec buffer.
//!
//! Without an output surface ("byte buffer mode"), a decoder hands each picture
//! over as one block of bytes, and an encoder expects one. How the Y, U and V
//! planes sit in that block depends on the codec: planar (I420) or semi-planar
//! (NV12, NV21), rows padded to 16, 64 or 128 bytes, planes padded to a multiple
//! of 16 or 32 rows, and a crop rectangle when the coded size is larger than the
//! picture (1080p is usually coded as 1088 lines).
//!
//! Android describes the layout in two ways, used in this order:
//!
//! 1. the `image-data` entry of the codec's format: a `MediaImage2` structure
//!    giving, for each plane, its offset and the distance between two pixels and
//!    between two rows. This is what `MediaCodec.getOutputImage` relies on in Java,
//!    and it covers every layout;
//! 2. otherwise, the `color-format`, `stride` and `slice-height` entries, for the
//!    planar and semi-planar layouts and their vendor variants. A codec asked for
//!    "flexible" YUV that gives no `image-data` (Android 10 and later's Codec 2
//!    encoders, for their input) names the layout of its byte buffers in the
//!    `android._color-format` entry: planar on the emulator's encoders.
//!
//! Samples have 8 bits, or 10 for the HDR videos decoded as P010 (decision record
//! 0072): 16-bit little-endian numbers with the sample in their high bits, U and V
//! side by side. Encoders are only given 8 bits. An `image-data` that describes
//! 10-bit pictures in a layout Kadr does not know is an error, not a reason to use
//! `color-format`: that entry can merely repeat what was asked for, and other
//! pictures read as P010 are scrambled. The decoder is then asked for 8 bits.
//!
//! Nothing here calls Android: the layouts are plain numbers, so they are tested
//! on the development machine.

use std::mem::MaybeUninit;

use crate::dynamic_range::{PlaneSource, SampleStorage, SourceColors, StoredPicture};
use crate::video_frame::{YuvColorSpace, YuvPicture};

/// `MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Planar`: I420.
pub(crate) const COLOR_FORMAT_YUV420_PLANAR: i32 = 19;
/// `COLOR_FormatYUV420PackedPlanar`: I420 without padding between planes.
const COLOR_FORMAT_YUV420_PACKED_PLANAR: i32 = 20;
/// `COLOR_FormatYUV420SemiPlanar`: NV12.
pub(crate) const COLOR_FORMAT_YUV420_SEMI_PLANAR: i32 = 21;
/// `COLOR_FormatYUV420PackedSemiPlanar`: NV12 without padding between planes.
const COLOR_FORMAT_YUV420_PACKED_SEMI_PLANAR: i32 = 39;
/// `COLOR_TI_FormatYUV420PackedSemiPlanar` (Texas Instruments): NV12.
const COLOR_FORMAT_TI_YUV420_PACKED_SEMI_PLANAR: i32 = 0x7F00_0100;
/// `COLOR_QCOM_FormatYUV420SemiPlanar` (Qualcomm): NV12.
const COLOR_FORMAT_QCOM_YUV420_SEMI_PLANAR: i32 = 0x7FA3_0C00;
/// `QOMX_COLOR_FORMATYUV420PackedSemiPlanar32m` (Qualcomm "Venus"): NV12 with
/// rows aligned on 128 bytes and planes on 32 rows.
const COLOR_FORMAT_QCOM_YUV420_SEMI_PLANAR_32M: i32 = 0x7FA3_0C04;
/// `COLOR_FormatYUV420Flexible`: "any YUV 4:2:0 layout, described by `image-data`".
/// This is what Kadr asks encoders for, as every Android encoder must accept it.
pub(crate) const COLOR_FORMAT_YUV420_FLEXIBLE: i32 = 0x7F42_0888;
/// `COLOR_FormatYUVP010`: 10 bits per sample, U and V side by side (Android 13
/// and later). This is what Kadr asks decoders for HDR videos.
pub(crate) const COLOR_FORMAT_YUV_P010: i32 = 54;
/// `COLOR_FormatSurface`: pictures shown on a window, never given in memory.
#[cfg(target_os = "android")]
pub(crate) const COLOR_FORMAT_SURFACE: i32 = 0x7F00_0789;

/// Qualcomm "Venus" row alignment, in bytes.
const QCOM_32M_ROW_ALIGNMENT: usize = 128;
/// Qualcomm "Venus" plane alignment, in rows.
const QCOM_32M_PLANE_ALIGNMENT: usize = 32;

/// Size of the `MediaImage2` structure (Android 6 and later): six 32-bit fields,
/// then four planes of five 32-bit fields.
const MEDIA_IMAGE2_SIZE_IN_BYTES: usize = 6 * 4 + 4 * 5 * 4;
/// The place of the samples' bit depth among those fields.
const MEDIA_IMAGE2_BIT_DEPTH_FIELD: usize = 4;
/// `MediaImage2::MEDIA_IMAGE_TYPE_YUV`.
const MEDIA_IMAGE_TYPE_YUV: u32 = 1;

/// How one plane (Y, U or V) is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlaneLayout {
    /// Where the plane's first sample is, from the start of the buffer.
    pub(crate) offset_in_bytes: usize,
    /// From one sample to the next one on the same row: 1 when planar, 2 when
    /// U and V are interleaved.
    pub(crate) pixel_step_in_bytes: usize,
    /// From one row to the next.
    pub(crate) row_step_in_bytes: usize,
}

/// How a YUV 4:2:0 picture of the coded size is stored in a codec buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PictureBufferLayout {
    /// Width of the coded picture (before cropping), in pixels.
    pub(crate) coded_width: usize,
    /// Height of the coded picture (before cropping), in pixels.
    pub(crate) coded_height: usize,
    /// The Y, U and V planes, in this order.
    pub(crate) planes: [PlaneLayout; 3],
    /// How each sample is stored.
    pub(crate) storage: SampleStorage,
}

/// The part of the coded picture that is the real picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CropRectangle {
    /// First column.
    pub(crate) left: usize,
    /// First row.
    pub(crate) top: usize,
    /// Number of columns.
    pub(crate) width: usize,
    /// Number of rows.
    pub(crate) height: usize,
}

impl CropRectangle {
    /// The whole picture.
    pub(crate) fn whole_picture(width: usize, height: usize) -> Self {
        Self {
            left: 0,
            top: 0,
            width,
            height,
        }
    }

    /// From the inclusive bounds Android uses (`crop` rectangle, or `crop-left`,
    /// `crop-top`, `crop-right`, `crop-bottom`). `None` when they make no sense.
    pub(crate) fn from_inclusive_bounds(
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    ) -> Option<Self> {
        let left = usize::try_from(left).ok()?;
        let top = usize::try_from(top).ok()?;
        let right = usize::try_from(right).ok()?;
        let bottom = usize::try_from(bottom).ok()?;
        // `then`, not `then_some`: the sizes must only be computed once the bounds
        // are known to be in order.
        (right >= left && bottom >= top).then(|| Self {
            left,
            top,
            width: right - left + 1,
            height: bottom - top + 1,
        })
    }
}

/// Why a codec buffer could not be read or written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum PictureLayoutError {
    /// The codec uses a pixel layout Kadr does not know.
    #[error(
        "the codec stores pictures in a layout Kadr cannot read (colour format {color_format:#x})"
    )]
    UnsupportedColorFormat {
        /// The `color-format` the codec announced.
        color_format: i32,
    },
    /// The codec gives 10-bit pictures, laid out in a way Kadr does not know.
    #[error(
        "the codec describes 10-bit pictures in a layout Kadr cannot read (colour format {color_format:#x})"
    )]
    UnreadableTenBitLayout {
        /// The `color-format` the codec announced.
        color_format: i32,
    },
    /// The buffer is smaller than the layout says.
    #[error("the codec buffer holds {available} bytes but the picture needs {needed}")]
    BufferTooSmall {
        /// Bytes the layout reaches.
        needed: usize,
        /// Bytes in the buffer.
        available: usize,
    },
    /// An encoder asks for pictures of 10 bits.
    #[error("the encoder asks for 10-bit pictures, and Kadr's have 8 bits")]
    TenBitEncoder,
    /// The crop rectangle goes past the coded picture.
    #[error("the picture's crop rectangle goes past the decoded picture")]
    CropOutsidePicture,
    /// The picture to encode does not have the size the encoder was set up for.
    #[error(
        "the picture is {actual_width}×{actual_height} but the encoder expects {expected_width}×{expected_height}"
    )]
    WrongPictureSize {
        /// Size the encoder was configured with.
        expected_width: usize,
        /// Size the encoder was configured with.
        expected_height: usize,
        /// Size of the picture given.
        actual_width: usize,
        /// Size of the picture given.
        actual_height: usize,
    },
}

/// What a codec format says about its pictures, read from its entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PictureFormatEntries {
    /// `width`.
    pub(crate) width: usize,
    /// `height`.
    pub(crate) height: usize,
    /// `color-format`.
    pub(crate) color_format: i32,
    /// `android._color-format`, when present: the layout Codec 2 gives byte
    /// buffers when `color-format` is flexible.
    pub(crate) byte_buffer_color_format: Option<i32>,
    /// `stride`, when present and positive.
    pub(crate) stride: Option<usize>,
    /// `slice-height`, when present and positive.
    pub(crate) slice_height: Option<usize>,
}

impl PictureFormatEntries {
    /// The colour format byte buffers are laid out in: the one Codec 2 names when
    /// `color-format` is only "flexible".
    fn layout_color_format(&self) -> i32 {
        match self.byte_buffer_color_format {
            Some(byte_buffer_color_format) if self.color_format == COLOR_FORMAT_YUV420_FLEXIBLE => {
                byte_buffer_color_format
            }
            _ => self.color_format,
        }
    }
}

/// The 32-bit number at place `index` in a `MediaImage2` structure (native byte
/// order: little endian on every Android processor).
fn media_image2_field(bytes: &[u8], index: usize) -> Option<u32> {
    let start = index * 4;
    let field = bytes.get(start..start + 4)?;
    Some(u32::from_le_bytes(field.try_into().ok()?))
}

/// Whether a `MediaImage2` structure's samples have more than 8 bits.
fn describes_more_than_eight_bits(bytes: &[u8]) -> bool {
    media_image2_field(bytes, MEDIA_IMAGE2_BIT_DEPTH_FIELD).is_some_and(|bit_depth| bit_depth > 8)
}

impl PictureBufferLayout {
    /// The layout described by a codec format: its `image-data` structure when
    /// present and usable, otherwise its colour format and padding.
    ///
    /// # Errors
    ///
    /// Fails when neither describes a YUV 4:2:0 layout of 8 or 10 bits Kadr can use,
    /// and when the structure describes 10-bit pictures in another layout.
    pub(crate) fn from_format(
        entries: PictureFormatEntries,
        image_data: Option<&[u8]>,
    ) -> Result<Self, PictureLayoutError> {
        if let Some(bytes) = image_data {
            if let Some(layout) = Self::from_media_image2(bytes) {
                return Ok(layout);
            }
            if entries.layout_color_format() == COLOR_FORMAT_YUV_P010
                || describes_more_than_eight_bits(bytes)
            {
                return Err(PictureLayoutError::UnreadableTenBitLayout {
                    color_format: entries.color_format,
                });
            }
        }
        Self::from_color_format(entries)
    }

    /// Reads a `MediaImage2` structure. `None` when it is not YUV 4:2:0 of 8 bits, or
    /// of 10 bits in 16 (the structure's samples are always in the high bits), with
    /// positive steps.
    pub(crate) fn from_media_image2(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < MEDIA_IMAGE2_SIZE_IN_BYTES {
            return None;
        }
        // Every field is there: the structure's length was checked.
        let field = |index: usize| media_image2_field(bytes, index).unwrap_or_default();
        let (image_type, plane_count, width, height, bit_depth, allocated_bit_depth) = (
            field(0),
            field(1),
            field(2),
            field(3),
            field(MEDIA_IMAGE2_BIT_DEPTH_FIELD),
            field(5),
        );
        if image_type != MEDIA_IMAGE_TYPE_YUV || plane_count != 3 {
            return None;
        }
        let storage = match (bit_depth, allocated_bit_depth) {
            (8, 8) => SampleStorage::EightBits,
            (10, 16) => SampleStorage::TenBitsHigh,
            _ => return None,
        };
        const FIELDS_BEFORE_PLANES: usize = 6;
        const FIELDS_PER_PLANE: usize = 5;
        let read_plane = |plane_index: usize, expected_subsampling: u32| -> Option<PlaneLayout> {
            let first_field = FIELDS_BEFORE_PLANES + plane_index * FIELDS_PER_PLANE;
            // The steps are signed in C; a negative one (a flipped picture) is refused.
            let pixel_step = i32::from_le_bytes(field(first_field + 1).to_le_bytes());
            let row_step = i32::from_le_bytes(field(first_field + 2).to_le_bytes());
            let horizontal_subsampling = field(first_field + 3);
            let vertical_subsampling = field(first_field + 4);
            if horizontal_subsampling != expected_subsampling
                || vertical_subsampling != expected_subsampling
            {
                return None;
            }
            Some(PlaneLayout {
                offset_in_bytes: usize::try_from(field(first_field)).ok()?,
                pixel_step_in_bytes: usize::try_from(pixel_step).ok().filter(|step| *step > 0)?,
                row_step_in_bytes: usize::try_from(row_step).ok().filter(|step| *step > 0)?,
            })
        };
        Some(Self {
            coded_width: usize::try_from(width).ok()?,
            coded_height: usize::try_from(height).ok()?,
            planes: [read_plane(0, 1)?, read_plane(1, 2)?, read_plane(2, 2)?],
            storage,
        })
    }

    /// The layout of the standard planar and semi-planar colour formats.
    fn from_color_format(entries: PictureFormatEntries) -> Result<Self, PictureLayoutError> {
        let color_format = entries.layout_color_format();
        let PictureFormatEntries {
            width,
            height,
            stride,
            slice_height,
            ..
        } = entries;
        let storage = if color_format == COLOR_FORMAT_YUV_P010 {
            SampleStorage::TenBitsHigh
        } else {
            SampleStorage::EightBits
        };
        let sample_size = storage.bytes_per_sample();
        let is_qcom_32m = color_format == COLOR_FORMAT_QCOM_YUV420_SEMI_PLANAR_32M;
        let default_stride = if is_qcom_32m {
            width.next_multiple_of(QCOM_32M_ROW_ALIGNMENT)
        } else {
            width * sample_size
        };
        let default_slice_height = if is_qcom_32m {
            height.next_multiple_of(QCOM_32M_PLANE_ALIGNMENT)
        } else {
            height
        };
        let is_semi_planar = matches!(
            color_format,
            COLOR_FORMAT_YUV420_SEMI_PLANAR
                | COLOR_FORMAT_YUV420_PACKED_SEMI_PLANAR
                | COLOR_FORMAT_TI_YUV420_PACKED_SEMI_PLANAR
                | COLOR_FORMAT_QCOM_YUV420_SEMI_PLANAR
                | COLOR_FORMAT_QCOM_YUV420_SEMI_PLANAR_32M
                | COLOR_FORMAT_YUV_P010
        );
        // An interleaved U and V row holds two samples per colour sample: with an odd
        // width, one more than a brightness row.
        let minimum_stride = if is_semi_planar {
            width.next_multiple_of(2) * sample_size
        } else {
            width
        };
        // Android counts strides in bytes. One of two-byte samples too short for a
        // row can only be a count of pixels.
        let stride = stride.map(|stride| {
            if stride < minimum_stride {
                stride * sample_size
            } else {
                stride
            }
        });
        // Some decoders announce a stride or slice height smaller than the picture
        // (or zero): the picture size is the floor.
        let stride = stride.unwrap_or(default_stride).max(minimum_stride);
        let slice_height = slice_height.unwrap_or(default_slice_height).max(height);
        let luma_size = stride * slice_height;
        let luma = PlaneLayout {
            offset_in_bytes: 0,
            pixel_step_in_bytes: sample_size,
            row_step_in_bytes: stride,
        };
        let planes = match color_format {
            _ if is_semi_planar => [
                luma,
                PlaneLayout {
                    offset_in_bytes: luma_size,
                    pixel_step_in_bytes: 2 * sample_size,
                    row_step_in_bytes: stride,
                },
                PlaneLayout {
                    offset_in_bytes: luma_size + sample_size,
                    pixel_step_in_bytes: 2 * sample_size,
                    row_step_in_bytes: stride,
                },
            ],
            COLOR_FORMAT_YUV420_PLANAR | COLOR_FORMAT_YUV420_PACKED_PLANAR => {
                let chroma_stride = stride.div_ceil(2);
                let chroma_size = chroma_stride * slice_height.div_ceil(2);
                [
                    luma,
                    PlaneLayout {
                        offset_in_bytes: luma_size,
                        pixel_step_in_bytes: 1,
                        row_step_in_bytes: chroma_stride,
                    },
                    PlaneLayout {
                        offset_in_bytes: luma_size + chroma_size,
                        pixel_step_in_bytes: 1,
                        row_step_in_bytes: chroma_stride,
                    },
                ]
            }
            _ => return Err(PictureLayoutError::UnsupportedColorFormat { color_format }),
        };
        Ok(Self {
            coded_width: width,
            coded_height: height,
            planes,
            storage,
        })
    }

    /// The layout, if pictures can be written in it for an encoder.
    ///
    /// # Errors
    ///
    /// Fails for 10-bit layouts: Kadr's pictures have 8 bits.
    pub(crate) fn for_an_encoder(self) -> Result<Self, PictureLayoutError> {
        match self.storage {
            SampleStorage::EightBits => Ok(self),
            _ => Err(PictureLayoutError::TenBitEncoder),
        }
    }

    /// One past the last byte the planes of a `width × height` picture reach.
    fn bytes_reached(&self, width: usize, height: usize) -> usize {
        let (chroma_width, chroma_height) = (width.div_ceil(2), height.div_ceil(2));
        self.planes
            .iter()
            .enumerate()
            .map(|(plane_index, plane)| {
                let (columns, rows) = if plane_index == 0 {
                    (width, height)
                } else {
                    (chroma_width, chroma_height)
                };
                if columns == 0 || rows == 0 {
                    return plane.offset_in_bytes;
                }
                plane.offset_in_bytes
                    + (rows - 1) * plane.row_step_in_bytes
                    + (columns - 1) * plane.pixel_step_in_bytes
                    + self.storage.bytes_per_sample()
            })
            .max()
            .unwrap_or(0)
    }

    /// How many bytes an encoder input buffer holding a whole picture contains.
    pub(crate) fn picture_size_in_bytes(&self) -> usize {
        self.bytes_reached(self.coded_width, self.coded_height)
    }

    /// The samples of the `crop` part of the picture in each plane of `buffer`.
    ///
    /// # Errors
    ///
    /// Fails when the crop goes past the coded picture or the buffer is too small.
    pub(crate) fn visible_windows(
        &self,
        buffer: &[u8],
        crop: CropRectangle,
    ) -> Result<[PlaneWindow; 3], PictureLayoutError> {
        let crop_fits = crop.left + crop.width <= self.coded_width
            && crop.top + crop.height <= self.coded_height
            && crop.width > 0
            && crop.height > 0;
        if !crop_fits {
            return Err(PictureLayoutError::CropOutsidePicture);
        }
        let needed = self.bytes_reached(crop.left + crop.width, crop.top + crop.height);
        if needed > buffer.len() {
            return Err(PictureLayoutError::BufferTooSmall {
                needed,
                available: buffer.len(),
            });
        }
        let luma_window = PlaneWindow {
            first_column: crop.left,
            first_row: crop.top,
            columns: crop.width,
            rows: crop.height,
        };
        let chroma_window = PlaneWindow {
            first_column: crop.left / 2,
            first_row: crop.top / 2,
            columns: crop.width.div_ceil(2),
            rows: crop.height.div_ceil(2),
        };
        Ok([luma_window, chroma_window, chroma_window])
    }

    /// The `crop` part of the HDR or BT.2020 picture in `buffer`, to convert to
    /// SDR: its samples are read where they are.
    ///
    /// # Errors
    ///
    /// Fails when the crop goes past the coded picture or the buffer is too small.
    pub(crate) fn picture_to_convert<'buffer>(
        &self,
        buffer: &'buffer [u8],
        crop: CropRectangle,
        colors: SourceColors,
    ) -> Result<StoredPicture<'buffer>, PictureLayoutError> {
        let windows = self.visible_windows(buffer, crop)?;
        Ok(StoredPicture {
            width: crop.width,
            height: crop.height,
            planes: std::array::from_fn(|index| {
                let plane = self.planes[index];
                PlaneSource::Buffer {
                    bytes: &buffer[plane.first_byte_of(windows[index])..],
                    row_step: plane.row_step_in_bytes,
                    pixel_step: plane.pixel_step_in_bytes,
                    storage: self.storage,
                }
            }),
            bit_depth: self.storage.bit_depth(),
            colors,
        })
    }

    /// Copies the `crop` part of the picture in `buffer` into a tightly packed
    /// [`YuvPicture`], samples of 10 bits being rounded to 8.
    ///
    /// # Errors
    ///
    /// Fails when the crop goes past the coded picture or the buffer is too small.
    pub(crate) fn read_picture(
        &self,
        buffer: &[u8],
        crop: CropRectangle,
        color_space: YuvColorSpace,
    ) -> Result<YuvPicture, PictureLayoutError> {
        let windows = self.visible_windows(buffer, crop)?;
        let [y_plane, u_plane, v_plane] = std::array::from_fn(|index| {
            let (plane, window) = (self.planes[index], windows[index]);
            match self.storage {
                SampleStorage::EightBits => gather_plane(buffer, plane, window),
                _ => gather_plane_in_eight_bits(buffer, plane, window),
            }
        });
        YuvPicture::from_planes(
            crop.width as u32,
            crop.height as u32,
            y_plane,
            u_plane,
            v_plane,
            color_space,
        )
        // The planes were sized from the same width and height: this cannot fail.
        .map_err(|_| PictureLayoutError::CropOutsidePicture)
    }

    /// Writes `picture` (which must have the coded size) into an encoder input
    /// buffer, and returns how many bytes to hand to the encoder. Padding bytes
    /// are left as they are.
    ///
    /// # Errors
    ///
    /// Fails when the picture has the wrong size or the buffer is too small.
    pub(crate) fn write_picture<Byte: WritableByte>(
        &self,
        picture: &YuvPicture,
        buffer: &mut [Byte],
    ) -> Result<usize, PictureLayoutError> {
        let (width, height) = (picture.width() as usize, picture.height() as usize);
        if width != self.coded_width || height != self.coded_height {
            return Err(PictureLayoutError::WrongPictureSize {
                expected_width: self.coded_width,
                expected_height: self.coded_height,
                actual_width: width,
                actual_height: height,
            });
        }
        let needed = self.picture_size_in_bytes();
        if needed > buffer.len() {
            return Err(PictureLayoutError::BufferTooSmall {
                needed,
                available: buffer.len(),
            });
        }
        let (chroma_width, chroma_height) = (width.div_ceil(2), height.div_ceil(2));
        scatter_plane(picture.y_plane(), self.planes[0], width, height, buffer);
        let [_, u_layout, v_layout] = self.planes;
        let (u_plane, v_plane) = (picture.u_plane(), picture.v_plane());
        if let Some(pairs) = SideBySide::of(u_layout, v_layout) {
            let (first, second) = if pairs.v_comes_first {
                (v_plane, u_plane)
            } else {
                (u_plane, v_plane)
            };
            scatter_side_by_side([first, second], pairs.layout, chroma_width, buffer);
        } else {
            scatter_plane(u_plane, u_layout, chroma_width, chroma_height, buffer);
            scatter_plane(v_plane, v_layout, chroma_width, chroma_height, buffer);
        }
        Ok(needed)
    }
}

/// U and V side by side, one after the other in pairs: NV12, or NV21 with V first.
/// Most phones' codecs store colours so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SideBySide {
    /// The plane whose samples come first in each pair.
    layout: PlaneLayout,
    /// Whether that plane is V.
    v_comes_first: bool,
}

impl SideBySide {
    /// The pairs `u_layout` and `v_layout` make, if they make some.
    fn of(u_layout: PlaneLayout, v_layout: PlaneLayout) -> Option<Self> {
        let v_comes_first = v_layout.offset_in_bytes < u_layout.offset_in_bytes;
        let (first, second) = if v_comes_first {
            (v_layout, u_layout)
        } else {
            (u_layout, v_layout)
        };
        let expected_second = PlaneLayout {
            offset_in_bytes: first.offset_in_bytes + 1,
            ..first
        };
        (first.pixel_step_in_bytes == 2 && second == expected_second).then_some(Self {
            layout: first,
            v_comes_first,
        })
    }
}

/// A byte of a buffer Kadr writes into: plain bytes, or the not-yet-initialised
/// bytes of a MediaCodec input buffer.
pub(crate) trait WritableByte {
    /// Stores `value` in this byte.
    fn store(&mut self, value: u8);
}

impl WritableByte for u8 {
    fn store(&mut self, value: u8) {
        *self = value;
    }
}

impl WritableByte for MaybeUninit<u8> {
    fn store(&mut self, value: u8) {
        self.write(value);
    }
}

/// The samples of a plane to read.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlaneWindow {
    first_column: usize,
    first_row: usize,
    columns: usize,
    rows: usize,
}

impl PlaneLayout {
    /// Where the first sample of `window` is, from the start of the buffer.
    fn first_byte_of(&self, window: PlaneWindow) -> usize {
        self.offset_in_bytes
            + window.first_row * self.row_step_in_bytes
            + window.first_column * self.pixel_step_in_bytes
    }
}

/// Copies a window of a plane into a tightly packed vector. The caller checked
/// that the window lies inside the buffer.
fn gather_plane(buffer: &[u8], plane: PlaneLayout, window: PlaneWindow) -> Vec<u8> {
    let mut samples = Vec::with_capacity(window.columns * window.rows);
    if window.columns == 0 {
        return samples;
    }
    let step = plane.pixel_step_in_bytes;
    // Up to the last sample of the row: nothing may come after it in the buffer.
    let bytes_per_row = (window.columns - 1) * step + 1;
    let first_byte = plane.first_byte_of(window);
    for row in 0..window.rows {
        let row_bytes = &buffer[first_byte + row * plane.row_step_in_bytes..][..bytes_per_row];
        match step {
            1 => samples.extend_from_slice(row_bytes),
            2 => {
                // Pairs of a fixed length are read many at a time by the processor.
                let (pairs, last) = row_bytes.as_chunks::<2>();
                samples.extend(pairs.iter().map(|pair| pair[0]));
                samples.extend_from_slice(last);
            }
            _ => samples.extend(row_bytes.iter().step_by(step)),
        }
    }
    samples
}

/// Like [`gather_plane`], for samples of 10 bits in the high part of 16, each
/// rounded to 8 bits.
fn gather_plane_in_eight_bits(buffer: &[u8], plane: PlaneLayout, window: PlaneWindow) -> Vec<u8> {
    /// Half of the lowest bit kept.
    const ROUNDING: u16 = 0x80;
    let first_byte = plane.first_byte_of(window);
    let mut samples = Vec::with_capacity(window.columns * window.rows);
    for row in 0..window.rows {
        let row_start = first_byte + row * plane.row_step_in_bytes;
        samples.extend((0..window.columns).map(|column| {
            let start = row_start + column * plane.pixel_step_in_bytes;
            let stored = u16::from_le_bytes([buffer[start], buffer[start + 1]]);
            (stored.saturating_add(ROUNDING) >> 8) as u8
        }));
    }
    samples
}

/// Copies a tightly packed plane into a buffer with the given layout. The caller
/// checked that the buffer is large enough.
fn scatter_plane<Byte: WritableByte>(
    samples: &[u8],
    plane: PlaneLayout,
    columns: usize,
    rows: usize,
    buffer: &mut [Byte],
) {
    for (row, row_samples) in samples.chunks_exact(columns.max(1)).take(rows).enumerate() {
        let row_start = plane.offset_in_bytes + row * plane.row_step_in_bytes;
        let row_bytes = &mut buffer[row_start..];
        if plane.pixel_step_in_bytes == 1 {
            // Two slices of one length: the row is copied whole.
            store_all(&mut row_bytes[..columns], row_samples);
        } else {
            let slots = row_bytes.iter_mut().step_by(plane.pixel_step_in_bytes);
            for (slot, sample) in slots.zip(row_samples) {
                slot.store(*sample);
            }
        }
    }
}

/// Stores each of `values` in its place in `slots`, which has as many.
fn store_all<Byte: WritableByte>(slots: &mut [Byte], values: &[u8]) {
    for (slot, value) in slots.iter_mut().zip(values) {
        slot.store(*value);
    }
}

/// Copies two tightly packed planes of `columns` samples a row into pairs side by
/// side, whose first samples `layout` places. The caller checked that the buffer is
/// large enough.
fn scatter_side_by_side<Byte: WritableByte>(
    [first, second]: [&[u8]; 2],
    layout: PlaneLayout,
    columns: usize,
    buffer: &mut [Byte],
) {
    let rows = first
        .chunks_exact(columns.max(1))
        .zip(second.chunks_exact(columns.max(1)));
    for (row, (first_samples, second_samples)) in rows.enumerate() {
        let row_start = layout.offset_in_bytes + row * layout.row_step_in_bytes;
        let (pairs, _) = buffer[row_start..][..2 * columns].as_chunks_mut::<2>();
        // Both samples of a pair at once: the processor writes many pairs at a time.
        for ((pair, first), second) in pairs.iter_mut().zip(first_samples).zip(second_samples) {
            pair[0].store(*first);
            pair[1].store(*second);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dynamic_range::{SourceMatrix, SourcePrimaries, TransferCurve};
    use crate::video_frame::YuvRange;

    const COLOR_SPACE: YuvColorSpace = YuvColorSpace::BT709_LIMITED;

    /// A picture whose every sample says where it is: Y = 10·row + column,
    /// U = 100 + …, V = 200 + … (wrapping), so misplaced bytes show up.
    fn numbered_picture(width: u32, height: u32) -> YuvPicture {
        let numbered = |base: usize, columns: usize, rows: usize| -> Vec<u8> {
            (0..rows)
                .flat_map(|row| {
                    (0..columns).map(move |column| ((base + 10 * row + column) % 256) as u8)
                })
                .collect()
        };
        let (chroma_width, chroma_height) = (
            YuvPicture::chroma_width(width) as usize,
            YuvPicture::chroma_height(height) as usize,
        );
        YuvPicture::from_planes(
            width,
            height,
            numbered(0, width as usize, height as usize),
            numbered(100, chroma_width, chroma_height),
            numbered(200, chroma_width, chroma_height),
            COLOR_SPACE,
        )
        .unwrap()
    }

    fn entries(width: usize, height: usize, color_format: i32) -> PictureFormatEntries {
        PictureFormatEntries {
            width,
            height,
            color_format,
            byte_buffer_color_format: None,
            stride: None,
            slice_height: None,
        }
    }

    fn round_trip(layout: &PictureBufferLayout, picture: &YuvPicture) -> YuvPicture {
        let mut buffer = vec![0xEE_u8; layout.picture_size_in_bytes()];
        let written = layout.write_picture(picture, &mut buffer).unwrap();
        assert_eq!(written, buffer.len());
        let whole = CropRectangle::whole_picture(layout.coded_width, layout.coded_height);
        layout.read_picture(&buffer, whole, COLOR_SPACE).unwrap()
    }

    #[test]
    fn planar_layout_puts_u_then_v_after_the_brightness() {
        let layout =
            PictureBufferLayout::from_color_format(entries(4, 2, COLOR_FORMAT_YUV420_PLANAR))
                .unwrap();
        let picture = numbered_picture(4, 2);
        let mut buffer = vec![0_u8; layout.picture_size_in_bytes()];

        layout.write_picture(&picture, &mut buffer).unwrap();

        assert_eq!(buffer, [0, 1, 2, 3, 10, 11, 12, 13, 100, 101, 200, 201]);
    }

    #[test]
    fn semi_planar_layout_interleaves_u_and_v() {
        let layout =
            PictureBufferLayout::from_color_format(entries(4, 2, COLOR_FORMAT_YUV420_SEMI_PLANAR))
                .unwrap();
        let picture = numbered_picture(4, 2);
        let mut buffer = vec![0_u8; layout.picture_size_in_bytes()];

        layout.write_picture(&picture, &mut buffer).unwrap();

        assert_eq!(buffer, [0, 1, 2, 3, 10, 11, 12, 13, 100, 200, 101, 201]);
    }

    #[test]
    fn padded_rows_and_planes_round_trip() {
        let layout = PictureBufferLayout::from_color_format(PictureFormatEntries {
            stride: Some(64),
            slice_height: Some(16),
            ..entries(30, 10, COLOR_FORMAT_YUV420_SEMI_PLANAR)
        })
        .unwrap();
        let picture = numbered_picture(30, 10);

        assert_eq!(round_trip(&layout, &picture), picture);
    }

    #[test]
    fn qualcomm_venus_layout_is_aligned_without_being_told() {
        let layout = PictureBufferLayout::from_color_format(entries(
            1920,
            1080,
            COLOR_FORMAT_QCOM_YUV420_SEMI_PLANAR_32M,
        ))
        .unwrap();

        assert_eq!(layout.planes[0].row_step_in_bytes, 1920);
        assert_eq!(layout.planes[1].offset_in_bytes, 1920 * 1088);
    }

    #[test]
    fn odd_sizes_round_trip() {
        for color_format in [COLOR_FORMAT_YUV420_PLANAR, COLOR_FORMAT_YUV420_SEMI_PLANAR] {
            let layout =
                PictureBufferLayout::from_color_format(entries(7, 5, color_format)).unwrap();
            let picture = numbered_picture(7, 5);
            assert_eq!(round_trip(&layout, &picture), picture);
        }
    }

    #[test]
    fn crop_keeps_only_the_visible_picture() {
        let layout =
            PictureBufferLayout::from_color_format(entries(8, 8, COLOR_FORMAT_YUV420_PLANAR))
                .unwrap();
        let coded = numbered_picture(8, 8);
        let mut buffer = vec![0_u8; layout.picture_size_in_bytes()];
        layout.write_picture(&coded, &mut buffer).unwrap();
        let crop = CropRectangle::from_inclusive_bounds(2, 2, 5, 3).unwrap();

        let cropped = layout.read_picture(&buffer, crop, COLOR_SPACE).unwrap();

        assert_eq!((cropped.width(), cropped.height()), (4, 2));
        assert_eq!(cropped.y_plane(), &[22, 23, 24, 25, 32, 33, 34, 35]);
        assert_eq!(cropped.u_plane(), &[111, 112]);
        assert_eq!(cropped.v_plane(), &[211, 212]);
    }

    #[test]
    fn crop_past_the_picture_is_refused() {
        let layout =
            PictureBufferLayout::from_color_format(entries(8, 8, COLOR_FORMAT_YUV420_PLANAR))
                .unwrap();
        let buffer = vec![0_u8; layout.picture_size_in_bytes()];
        let crop = CropRectangle::from_inclusive_bounds(4, 0, 8, 7).unwrap();

        assert_eq!(
            layout.read_picture(&buffer, crop, COLOR_SPACE),
            Err(PictureLayoutError::CropOutsidePicture)
        );
    }

    #[test]
    fn short_buffers_are_refused_instead_of_read_past() {
        let layout =
            PictureBufferLayout::from_color_format(entries(8, 8, COLOR_FORMAT_YUV420_PLANAR))
                .unwrap();
        let buffer = vec![0_u8; 50];

        let error = layout
            .read_picture(&buffer, CropRectangle::whole_picture(8, 8), COLOR_SPACE)
            .unwrap_err();

        assert_eq!(
            error,
            PictureLayoutError::BufferTooSmall {
                needed: 96,
                available: 50
            }
        );
    }

    #[test]
    fn unknown_colour_formats_are_named_in_the_error() {
        let error = PictureBufferLayout::from_color_format(entries(8, 8, 0x7FA3_0C03)).unwrap_err();

        assert!(error.to_string().contains("0x7fa30c03"));
    }

    const HLG: SourceColors = SourceColors {
        matrix: SourceMatrix::Bt2020,
        range: YuvRange::Limited,
        primaries: SourcePrimaries::Bt2020,
        transfer: TransferCurve::Hlg,
    };

    /// A P010 buffer of a `width` × `height` picture with rows of `stride` bytes and
    /// `slice_height` rows of Y: Y = 100 + 10·row + column, U = 500 + …, V = 700 + ….
    fn p010_buffer(width: usize, height: usize, stride: usize, slice_height: usize) -> Vec<u8> {
        let mut buffer = vec![0xEE_u8; stride * (slice_height + height.div_ceil(2))];
        let mut store = |start: usize, sample: usize| {
            let number = (sample as u16) << 6;
            buffer[start..start + 2].copy_from_slice(&number.to_le_bytes());
        };
        for row in 0..height {
            for column in 0..width {
                store(row * stride + column * 2, 100 + 10 * row + column);
            }
        }
        for row in 0..height.div_ceil(2) {
            for column in 0..width.div_ceil(2) {
                let start = (slice_height + row) * stride + column * 4;
                store(start, 500 + 10 * row + column);
                store(start + 2, 700 + 10 * row + column);
            }
        }
        buffer
    }

    /// The samples of a picture to convert, at their own depth.
    fn samples_of(picture: &StoredPicture<'_>) -> [Vec<u16>; 3] {
        picture
            .shrunk_to(picture.width, picture.height)
            .into_planes()
    }

    #[test]
    fn p010_is_read_with_its_ten_bits_through_padding_and_crop() {
        let (width, height, stride, slice_height) = (8, 6, 32, 8);
        let layout = PictureBufferLayout::from_format(
            PictureFormatEntries {
                stride: Some(stride),
                slice_height: Some(slice_height),
                ..entries(width, height, COLOR_FORMAT_YUV_P010)
            },
            None,
        )
        .unwrap();
        let buffer = p010_buffer(width, height, stride, slice_height);
        let crop = CropRectangle::from_inclusive_bounds(2, 2, 5, 3).unwrap();

        let picture = layout.picture_to_convert(&buffer, crop, HLG).unwrap();

        assert_eq!((picture.width, picture.height), (4, 2));
        assert_eq!((picture.bit_depth, picture.colors), (10, HLG));
        assert_eq!(
            samples_of(&picture),
            [
                vec![122, 123, 124, 125, 132, 133, 134, 135],
                vec![511, 512],
                vec![711, 712],
            ]
        );
        assert!(matches!(
            layout.picture_to_convert(&buffer[..buffer.len() / 2], crop, HLG),
            Err(PictureLayoutError::BufferTooSmall { .. })
        ));
    }

    #[test]
    fn a_p010_stride_is_in_bytes_or_else_in_pixels() {
        let layout_with_stride = |stride| {
            PictureBufferLayout::from_format(
                PictureFormatEntries {
                    stride,
                    ..entries(1920, 1080, COLOR_FORMAT_YUV_P010)
                },
                None,
            )
            .unwrap()
        };
        let row_steps = [None, Some(3840), Some(4096), Some(1920), Some(2048)]
            .map(|stride| layout_with_stride(stride).planes[0].row_step_in_bytes);
        assert_eq!(row_steps, [3840, 3840, 4096, 3840, 4096]);
        let layout = layout_with_stride(Some(4096));
        assert_eq!(layout.planes[1].offset_in_bytes, 4096 * 1080);
        assert_eq!(layout.planes[2].offset_in_bytes, 4096 * 1080 + 2);
        assert_eq!(layout.planes[2].pixel_step_in_bytes, 4);
    }

    #[test]
    fn ten_bits_become_eight_when_nothing_is_to_convert() {
        let layout =
            PictureBufferLayout::from_format(entries(2, 2, COLOR_FORMAT_YUV_P010), None).unwrap();
        let buffer: Vec<u8> = [64_u16, 65, 66, 1023, 512, 514]
            .iter()
            .flat_map(|sample| (sample << 6).to_le_bytes())
            .collect();

        let picture = layout
            .read_picture(&buffer, CropRectangle::whole_picture(2, 2), COLOR_SPACE)
            .unwrap();

        assert_eq!(picture.y_plane(), &[16, 16, 17, 255]);
        assert_eq!(
            (picture.u_plane(), picture.v_plane()),
            (&[128][..], &[129][..])
        );
    }

    #[test]
    fn image_data_describes_p010() {
        let (width, height) = (8, 6);
        let mut image_data = media_image2_bytes(
            width as u32,
            height as u32,
            [(0, 2, 16, 1), (96, 4, 16, 2), (98, 4, 16, 2)],
        );
        (image_data[16], image_data[20]) = (10, 16);
        // The structure is believed before a colour format Kadr does not know.
        let layout =
            PictureBufferLayout::from_format(entries(8, 6, 0x7FA3_0C0A), Some(&image_data))
                .unwrap();
        assert_eq!(
            layout,
            PictureBufferLayout::from_format(entries(8, 6, COLOR_FORMAT_YUV_P010), None).unwrap()
        );
        let buffer = p010_buffer(width, height, 16, height);
        let whole = CropRectangle::whole_picture(width, height);
        let [_, u_samples, v_samples] =
            samples_of(&layout.picture_to_convert(&buffer, whole, HLG).unwrap());
        assert_eq!(u_samples[..4], [500, 501, 502, 503]);
        assert_eq!(v_samples[8..], [720, 721, 722, 723]);
    }

    #[test]
    fn encoders_are_not_given_ten_bits() {
        let ten_bits =
            PictureBufferLayout::from_format(entries(8, 6, COLOR_FORMAT_YUV_P010), None).unwrap();
        assert_eq!(
            ten_bits.for_an_encoder(),
            Err(PictureLayoutError::TenBitEncoder)
        );
        let eight_bits =
            PictureBufferLayout::from_format(entries(8, 6, COLOR_FORMAT_YUV420_PLANAR), None)
                .unwrap();
        assert_eq!(eight_bits.for_an_encoder(), Ok(eight_bits));
    }

    /// Encodes a `MediaImage2` structure as a codec would.
    fn media_image2_bytes(width: u32, height: u32, planes: [(u32, i32, i32, u32); 3]) -> Vec<u8> {
        let mut fields: Vec<u32> = vec![MEDIA_IMAGE_TYPE_YUV, 3, width, height, 8, 8];
        for (offset, pixel_step, row_step, subsampling) in planes {
            fields.extend([
                offset,
                pixel_step as u32,
                row_step as u32,
                subsampling,
                subsampling,
            ]);
        }
        fields.extend([0; 5]);
        fields
            .iter()
            .flat_map(|field| field.to_le_bytes())
            .collect()
    }

    #[test]
    fn image_data_describes_nv21_which_has_v_first() {
        let (width, height) = (6_u32, 4_u32);
        let luma_size = width * height;
        let image_data = media_image2_bytes(
            width,
            height,
            [(0, 1, 6, 1), (luma_size + 1, 2, 6, 2), (luma_size, 2, 6, 2)],
        );
        let layout = PictureBufferLayout::from_format(
            entries(6, 4, COLOR_FORMAT_YUV420_FLEXIBLE),
            Some(&image_data),
        )
        .unwrap();
        let picture = numbered_picture(width, height);
        let mut buffer = vec![0_u8; layout.picture_size_in_bytes()];

        layout.write_picture(&picture, &mut buffer).unwrap();

        assert_eq!(&buffer[24..30], &[200, 100, 201, 101, 202, 102]);
        assert_eq!(round_trip(&layout, &picture), picture);
    }

    #[test]
    fn unusable_image_data_falls_back_to_the_colour_format() {
        let mut image_data = media_image2_bytes(4, 2, [(0, 1, 4, 1), (8, 1, 2, 2), (10, 1, 2, 2)]);
        image_data[0] = 0; // MEDIA_IMAGE_TYPE_UNKNOWN

        let layout = PictureBufferLayout::from_format(
            entries(4, 2, COLOR_FORMAT_YUV420_SEMI_PLANAR),
            Some(&image_data),
        )
        .unwrap();

        assert_eq!(layout.planes[1].pixel_step_in_bytes, 2);
    }

    #[test]
    fn a_ten_bit_layout_kadr_does_not_know_is_never_guessed() {
        // P210: 10 bits, with colours at the full height (4:2:2). Its colour format
        // may only repeat what the decoder was asked for.
        let mut p210 = media_image2_bytes(8, 6, [(0, 2, 16, 1), (96, 4, 16, 2), (98, 4, 16, 2)]);
        (p210[16], p210[20]) = (10, 16);
        const FIRST_CHROMA_VERTICAL_SUBSAMPLING: usize = (6 + 5 + 4) * 4;
        p210[FIRST_CHROMA_VERTICAL_SUBSAMPLING] = 1;
        for color_format in [COLOR_FORMAT_YUV_P010, COLOR_FORMAT_YUV420_SEMI_PLANAR] {
            assert_eq!(
                PictureBufferLayout::from_format(entries(8, 6, color_format), Some(&p210)),
                Err(PictureLayoutError::UnreadableTenBitLayout { color_format })
            );
        }
        // A structure too short to read, beside P010 named by Codec 2's own entry.
        let named_by_codec_2 = PictureFormatEntries {
            byte_buffer_color_format: Some(COLOR_FORMAT_YUV_P010),
            ..entries(8, 6, COLOR_FORMAT_YUV420_FLEXIBLE)
        };
        assert!(matches!(
            PictureBufferLayout::from_format(named_by_codec_2, Some(&[1, 2, 3])),
            Err(PictureLayoutError::UnreadableTenBitLayout { .. })
        ));
        // With no structure at all, the format is what Android documents.
        assert!(PictureBufferLayout::from_format(named_by_codec_2, None).is_ok());
    }

    #[test]
    fn flexible_format_without_description_is_refused() {
        assert!(matches!(
            PictureBufferLayout::from_format(entries(4, 2, COLOR_FORMAT_YUV420_FLEXIBLE), None),
            Err(PictureLayoutError::UnsupportedColorFormat { .. })
        ));
    }

    #[test]
    fn flexible_format_is_read_as_the_byte_buffer_layout_codec_2_names() {
        // What the emulator's H.264 encoders announce for their input.
        let layout = PictureBufferLayout::from_format(
            PictureFormatEntries {
                byte_buffer_color_format: Some(COLOR_FORMAT_YUV420_PLANAR),
                stride: Some(320),
                slice_height: Some(240),
                ..entries(320, 240, COLOR_FORMAT_YUV420_FLEXIBLE)
            },
            None,
        )
        .unwrap();

        assert_eq!(
            layout,
            PictureBufferLayout::from_color_format(entries(320, 240, COLOR_FORMAT_YUV420_PLANAR))
                .unwrap()
        );
    }

    #[test]
    fn the_byte_buffer_layout_only_replaces_a_flexible_format() {
        let layout = PictureBufferLayout::from_format(
            PictureFormatEntries {
                byte_buffer_color_format: Some(COLOR_FORMAT_YUV420_PLANAR),
                ..entries(4, 2, COLOR_FORMAT_YUV420_SEMI_PLANAR)
            },
            None,
        )
        .unwrap();

        assert_eq!(layout.planes[1].pixel_step_in_bytes, 2);
    }

    #[test]
    fn uninitialised_encoder_buffers_can_be_written() {
        let layout =
            PictureBufferLayout::from_color_format(entries(4, 2, COLOR_FORMAT_YUV420_PLANAR))
                .unwrap();
        let mut buffer = vec![MaybeUninit::<u8>::uninit(); 64];

        let written = layout
            .write_picture(&numbered_picture(4, 2), &mut buffer)
            .unwrap();

        assert_eq!(written, 12);
    }

    #[test]
    fn inclusive_bounds_that_make_no_sense_give_no_crop() {
        assert_eq!(CropRectangle::from_inclusive_bounds(5, 0, 4, 10), None);
        assert_eq!(CropRectangle::from_inclusive_bounds(-1, 0, 4, 10), None);
    }

    /// What [`PictureBufferLayout::write_picture`] did before it copied whole rows:
    /// one sample at a time, each in its place.
    fn write_one_sample_at_a_time(
        layout: &PictureBufferLayout,
        picture: &YuvPicture,
        buffer: &mut [u8],
    ) {
        let (width, height) = (layout.coded_width, layout.coded_height);
        let sizes = [
            (width, height),
            (width.div_ceil(2), height.div_ceil(2)),
            (width.div_ceil(2), height.div_ceil(2)),
        ];
        let planes = [picture.y_plane(), picture.u_plane(), picture.v_plane()];
        for ((samples, plane), (columns, rows)) in planes.into_iter().zip(layout.planes).zip(sizes)
        {
            for (row, row_samples) in samples.chunks_exact(columns).take(rows).enumerate() {
                let row_start = plane.offset_in_bytes + row * plane.row_step_in_bytes;
                for (column, sample) in row_samples.iter().enumerate() {
                    buffer[row_start + column * plane.pixel_step_in_bytes].store(*sample);
                }
            }
        }
    }

    /// What [`gather_plane`] did for samples more than a byte apart, before it read
    /// them in pairs.
    fn gather_one_sample_at_a_time(
        buffer: &[u8],
        plane: PlaneLayout,
        window: PlaneWindow,
    ) -> Vec<u8> {
        let mut samples = Vec::with_capacity(window.columns * window.rows);
        for row in 0..window.rows {
            let row_start = plane.first_byte_of(window) + row * plane.row_step_in_bytes;
            samples.extend(
                (0..window.columns)
                    .map(|column| buffer[row_start + column * plane.pixel_step_in_bytes]),
            );
        }
        samples
    }

    /// Every kind of layout a codec has been seen to use, for `width × height`.
    fn every_layout(width: usize, height: usize) -> Vec<(&'static str, PictureBufferLayout)> {
        let (chroma_width, chroma_height) = (width.div_ceil(2), height.div_ceil(2));
        let row_step = width + 5;
        let plane = |offset_in_bytes, pixel_step_in_bytes, row_step_in_bytes| PlaneLayout {
            offset_in_bytes,
            pixel_step_in_bytes,
            row_step_in_bytes,
        };
        let luma = plane(3, 1, row_step);
        let colours = 3 + row_step * (height + 2);
        let colour_row = 2 * chroma_width + 7;
        let after_a_plane = colours + colour_row * (chroma_height + 1);
        [
            (
                "planar",
                [
                    luma,
                    plane(colours, 1, colour_row),
                    plane(after_a_plane, 1, colour_row),
                ],
            ),
            (
                "U and V side by side",
                [
                    luma,
                    plane(colours, 2, colour_row),
                    plane(colours + 1, 2, colour_row),
                ],
            ),
            (
                "V and U side by side",
                [
                    luma,
                    plane(colours + 1, 2, colour_row),
                    plane(colours, 2, colour_row),
                ],
            ),
            (
                "every other byte, in planes of their own",
                [
                    luma,
                    plane(colours, 2, colour_row),
                    plane(after_a_plane, 2, colour_row),
                ],
            ),
            (
                "one byte in three",
                [
                    luma,
                    plane(colours, 3, 2 * colour_row),
                    plane(colours + 1, 3, 2 * colour_row),
                ],
            ),
        ]
        .map(|(name, planes)| {
            let layout = PictureBufferLayout {
                coded_width: width,
                coded_height: height,
                planes,
                storage: SampleStorage::EightBits,
            };
            (name, layout)
        })
        .into()
    }

    #[test]
    fn whole_rows_are_written_as_one_sample_at_a_time_was() {
        for (width, height) in [(1, 1), (2, 2), (7, 5), (33, 4), (64, 36), (130, 9)] {
            let picture = numbered_picture(width, height);
            for (name, layout) in every_layout(width as usize, height as usize) {
                // Exactly as long as the picture: a row must not reach past it.
                let mut expected = vec![0xEE_u8; layout.picture_size_in_bytes()];
                let mut written = expected.clone();
                write_one_sample_at_a_time(&layout, &picture, &mut expected);

                layout.write_picture(&picture, &mut written).unwrap();

                // The padding is left as it is too.
                assert_eq!(written, expected, "{name}, {width}×{height}");
                assert_eq!(
                    round_trip(&layout, &picture),
                    picture,
                    "{name}, {width}×{height}"
                );
            }
        }
    }

    #[test]
    fn a_crop_is_read_from_every_layout() {
        let picture = numbered_picture(34, 12);
        let crop = CropRectangle {
            left: 4,
            top: 2,
            width: 29,
            height: 9,
        };
        for (name, layout) in every_layout(34, 12) {
            let mut buffer = vec![0xEE_u8; layout.picture_size_in_bytes()];
            layout.write_picture(&picture, &mut buffer).unwrap();

            let cropped = layout.read_picture(&buffer, crop, COLOR_SPACE).unwrap();

            for (row, samples) in cropped.y_plane().chunks_exact(crop.width).enumerate() {
                let expected = &picture.y_plane()[(row + 2) * 34 + 4..][..29];
                assert_eq!(samples, expected, "{name}, row {row}");
            }
            let colours = [
                (cropped.u_plane(), picture.u_plane()),
                (cropped.v_plane(), picture.v_plane()),
            ];
            for (cropped, whole) in colours {
                for (row, samples) in cropped.chunks_exact(crop.width.div_ceil(2)).enumerate() {
                    let expected = &whole[(row + 1) * 17 + 2..][..15];
                    assert_eq!(samples, expected, "{name}, colour row {row}");
                }
            }
        }
    }

    /// A measurement, not a check: how long a 1080p picture takes to be written into
    /// an encoder's buffer and read from a decoder's.
    #[test]
    #[ignore = "a measurement: run it on request"]
    fn copying_speed_at_1080p() {
        const COPIES: usize = 200;
        let (width, height) = (1920, 1080);
        let picture = numbered_picture(width as u32, height as u32);
        for (name, layout) in every_layout(width, height).into_iter().take(3) {
            let mut buffer = vec![0_u8; layout.picture_size_in_bytes()];
            let colours = PlaneWindow {
                first_column: 0,
                first_row: 0,
                columns: width / 2,
                rows: height / 2,
            };
            for _ in 0..3 {
                let mut milliseconds_of = |work: &mut dyn FnMut(&mut [u8])| {
                    let started = std::time::Instant::now();
                    for _ in 0..COPIES {
                        work(std::hint::black_box(&mut buffer));
                    }
                    started.elapsed().as_secs_f64() * 1_000.0 / COPIES as f64
                };
                let before = milliseconds_of(&mut |buffer| {
                    write_one_sample_at_a_time(&layout, &picture, buffer);
                });
                let writing = milliseconds_of(&mut |buffer| {
                    layout.write_picture(&picture, buffer).unwrap();
                });
                let gather_before = milliseconds_of(&mut |buffer| {
                    for plane in &layout.planes[1..] {
                        let read = gather_one_sample_at_a_time(buffer, *plane, colours);
                        std::hint::black_box(read);
                    }
                });
                let gathering = milliseconds_of(&mut |buffer| {
                    for plane in &layout.planes[1..] {
                        std::hint::black_box(gather_plane(buffer, *plane, colours));
                    }
                });
                println!(
                    "MEASURE {name}: written in {writing:.3} ms (one sample at a time \
                     {before:.3} ms), colours read in {gathering:.3} ms (one sample at a time \
                     {gather_before:.3} ms)"
                );
            }
        }
    }
}
