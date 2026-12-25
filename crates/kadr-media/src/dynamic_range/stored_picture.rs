//! Decoded YUV 4:2:0 pictures of 8 or 10 bits, read where their decoder left them.
//!
//! Decoders lay out samples in their own ways: FFmpeg gives three planes of
//! 16-bit numbers for 10-bit video, Android's P010 puts the 10 bits in the high
//! part of each number and mixes U and V on the same rows. The conversion reads
//! rows of plain numbers from any of them, without a copy of the whole picture.

use super::source_colors::SourceColors;
#[cfg(any(
    feature = "ffmpeg",
    all(feature = "mediacodec", target_os = "android"),
    test
))]
use crate::picture_shrinking::shrink_plane_read_by_rows;

/// How one sample is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SampleStorage {
    /// 8 bits in one byte.
    EightBits,
    /// 10 bits in the low part of a little-endian 16-bit number (FFmpeg's
    /// `yuv420p10le`).
    #[cfg(any(feature = "ffmpeg", test))]
    TenBitsLow,
    /// 10 bits in the high part of a little-endian 16-bit number (P010).
    #[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
    TenBitsHigh,
}

impl SampleStorage {
    /// Bits of a sample.
    pub(crate) fn bit_depth(self) -> u32 {
        match self {
            Self::EightBits => 8,
            #[cfg(any(feature = "ffmpeg", test))]
            Self::TenBitsLow => 10,
            #[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
            Self::TenBitsHigh => 10,
        }
    }

    /// Bytes a sample takes.
    pub(crate) fn bytes_per_sample(self) -> usize {
        match self {
            Self::EightBits => 1,
            #[cfg(any(feature = "ffmpeg", test))]
            Self::TenBitsLow => 2,
            #[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
            Self::TenBitsHigh => 2,
        }
    }
}

/// Where the samples of one plane (Y, U or V) are.
#[derive(Debug, Clone, Copy)]
pub(crate) enum PlaneSource<'samples> {
    /// In a decoder's buffer.
    Buffer {
        /// The buffer, from the plane's first sample on.
        bytes: &'samples [u8],
        /// Bytes from one row to the next.
        row_step: usize,
        /// Bytes from one sample to the next one on the same row.
        pixel_step: usize,
        /// How each sample is stored.
        storage: SampleStorage,
    },
    /// Tightly packed numbers, `width` per row.
    #[cfg(any(
        feature = "ffmpeg",
        all(feature = "mediacodec", target_os = "android"),
        test
    ))]
    Packed {
        /// The samples, row after row.
        samples: &'samples [u16],
        /// Samples per row.
        width: usize,
    },
}

impl PlaneSource<'_> {
    /// Reads the samples of `row` from `first_column` on, as many as `samples`
    /// holds. The caller asks for samples inside the plane.
    pub(super) fn read_samples(&self, row: usize, first_column: usize, samples: &mut [u16]) {
        if samples.is_empty() {
            return;
        }
        match *self {
            PlaneSource::Buffer {
                bytes,
                row_step,
                pixel_step,
                storage,
            } => {
                let bytes = &bytes[row * row_step + first_column * pixel_step..];
                match storage {
                    SampleStorage::EightBits => read_bytes(bytes, pixel_step, samples),
                    #[cfg(any(feature = "ffmpeg", test))]
                    SampleStorage::TenBitsLow => {
                        read_little_endian_samples::<0>(bytes, pixel_step, samples);
                    }
                    #[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
                    SampleStorage::TenBitsHigh => {
                        read_little_endian_samples::<P010_UNUSED_LOW_BITS>(
                            bytes, pixel_step, samples,
                        );
                    }
                }
            }
            #[cfg(any(
                feature = "ffmpeg",
                all(feature = "mediacodec", target_os = "android"),
                test
            ))]
            PlaneSource::Packed {
                samples: packed,
                width,
            } => {
                let start = row * width + first_column;
                samples.copy_from_slice(&packed[start..start + samples.len()]);
            }
        }
    }
}

/// Reads samples of one byte, `pixel_step` bytes apart.
fn read_bytes(bytes: &[u8], pixel_step: usize, samples: &mut [u16]) {
    match pixel_step {
        // The two common cases, without a length to check for each sample.
        1 => {
            for (sample, &stored) in samples.iter_mut().zip(bytes) {
                *sample = u16::from(stored);
            }
        }
        2 => {
            let (pairs, last) = bytes.as_chunks::<2>();
            let firsts = pairs
                .iter()
                .map(|pair| pair[0])
                .chain(last.first().copied());
            for (sample, stored) in samples.iter_mut().zip(firsts) {
                *sample = u16::from(stored);
            }
        }
        _ => {
            for (sample, stored) in samples.iter_mut().zip(bytes.chunks(pixel_step)) {
                *sample = u16::from(stored[0]);
            }
        }
    }
}

/// The low bits of a P010 number, below its 10-bit sample.
#[cfg(any(all(feature = "mediacodec", target_os = "android"), test))]
const P010_UNUSED_LOW_BITS: u32 = 6;

/// Reads 16-bit little-endian numbers, `pixel_step` bytes apart, without their
/// `UNUSED_LOW_BITS`.
fn read_little_endian_samples<const UNUSED_LOW_BITS: u32>(
    bytes: &[u8],
    pixel_step: usize,
    samples: &mut [u16],
) {
    const BYTES_PER_SAMPLE: usize = 2;
    if pixel_step == BYTES_PER_SAMPLE {
        // The common case, without a length to check for each sample.
        let (stored_samples, _) = bytes.as_chunks::<BYTES_PER_SAMPLE>();
        for (sample, stored) in samples.iter_mut().zip(stored_samples) {
            *sample = u16::from_le_bytes(*stored) >> UNUSED_LOW_BITS;
        }
        return;
    }
    // U and V side by side (P010): whole pairs at once, then the last sample, whose
    // pair may end with the buffer.
    const BYTES_PER_PAIR: usize = 2 * BYTES_PER_SAMPLE;
    let mut first_left = 0;
    if pixel_step == BYTES_PER_PAIR {
        let (pairs, _) = bytes.as_chunks::<BYTES_PER_PAIR>();
        for (sample, pair) in samples.iter_mut().zip(pairs) {
            *sample = u16::from_le_bytes([pair[0], pair[1]]) >> UNUSED_LOW_BITS;
        }
        first_left = pairs.len().min(samples.len());
    }
    let left = bytes.chunks(pixel_step).skip(first_left);
    for (sample, stored) in samples[first_left..].iter_mut().zip(left) {
        *sample = u16::from_le_bytes([stored[0], stored[1]]) >> UNUSED_LOW_BITS;
    }
}

/// A decoded YUV 4:2:0 picture to convert.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StoredPicture<'samples> {
    /// Picture width.
    pub width: usize,
    /// Picture height.
    pub height: usize,
    /// The Y, U and V planes; U and V at half size, rounded up.
    pub planes: [PlaneSource<'samples>; 3],
    /// Bits per sample.
    pub bit_depth: u32,
    /// What the values mean.
    pub colors: SourceColors,
}

/// A [`StoredPicture`] made smaller, still to convert.
#[cfg(any(
    feature = "ffmpeg",
    all(feature = "mediacodec", target_os = "android"),
    test
))]
pub(crate) struct ShrunkPicture {
    width: usize,
    height: usize,
    planes: [Vec<u16>; 3],
    bit_depth: u32,
    colors: SourceColors,
}

#[cfg(any(
    feature = "ffmpeg",
    all(feature = "mediacodec", target_os = "android"),
    test
))]
impl StoredPicture<'_> {
    /// The picture at `width` × `height`, each value the average of the ones it
    /// covers (see `shrink_plane`), at its full bit depth. Its samples are read
    /// where the decoder left them, row by row: a 4K picture of 10 bits takes
    /// 25 MB, too much to copy for each frame of a phone's video.
    pub(crate) fn shrunk_to(&self, width: usize, height: usize) -> ShrunkPicture {
        let plane_sizes = |width: usize, height: usize| {
            let chroma = (width.div_ceil(2), height.div_ceil(2));
            [(width, height), chroma, chroma]
        };
        let stored_sizes = plane_sizes(self.width, self.height);
        let shrunk_sizes = plane_sizes(width, height);
        let planes = std::array::from_fn(|index| {
            let (stored_width, stored_height) = stored_sizes[index];
            let (shrunk_width, shrunk_height) = shrunk_sizes[index];
            shrink_plane_read_by_rows(
                (stored_width as u32, stored_height as u32),
                (shrunk_width as u32, shrunk_height as u32),
                |row, row_samples: &mut [u16]| self.planes[index].read_samples(row, 0, row_samples),
            )
        });
        ShrunkPicture {
            width,
            height,
            planes,
            bit_depth: self.bit_depth,
            colors: self.colors,
        }
    }
}

#[cfg(any(
    feature = "ffmpeg",
    all(feature = "mediacodec", target_os = "android"),
    test
))]
impl ShrunkPicture {
    /// The picture, to convert it.
    pub(crate) fn as_stored(&self) -> StoredPicture<'_> {
        let chroma_width = self.width.div_ceil(2);
        let widths = [self.width, chroma_width, chroma_width];
        StoredPicture {
            width: self.width,
            height: self.height,
            planes: std::array::from_fn(|index| PlaneSource::Packed {
                samples: &self.planes[index],
                width: widths[index],
            }),
            bit_depth: self.bit_depth,
            colors: self.colors,
        }
    }

    /// The samples of the Y, U and V planes, tightly packed.
    #[cfg(all(test, feature = "mediacodec"))]
    pub(crate) fn into_planes(self) -> [Vec<u16>; 3] {
        self.planes
    }

    /// The samples of the Y, U and V planes in 8 bits, those of 10 rounded, for a
    /// picture that is SDR already.
    pub(crate) fn into_eight_bit_planes(self) -> [Vec<u8>; 3] {
        let dropped_bits = self.bit_depth.saturating_sub(u8::BITS);
        let rounding = (1_u16 << dropped_bits) >> 1;
        self.planes.map(|plane| {
            plane
                .into_iter()
                .map(|sample| ((sample + rounding) >> dropped_bits).min(u16::from(u8::MAX)) as u8)
                .collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::source_colors::{SourceMatrix, SourcePrimaries, TransferCurve};
    use super::*;
    use crate::video_frame::YuvRange;

    const COLORS: SourceColors = SourceColors {
        matrix: SourceMatrix::Bt2020,
        range: YuvRange::Limited,
        primaries: SourcePrimaries::Bt2020,
        transfer: TransferCurve::Hlg,
    };

    fn little_endian(numbers: &[u16]) -> Vec<u8> {
        numbers
            .iter()
            .flat_map(|number| number.to_le_bytes())
            .collect()
    }

    fn read(plane: PlaneSource<'_>, row: usize, first_column: usize, count: usize) -> Vec<u16> {
        let mut samples = vec![0; count];
        plane.read_samples(row, first_column, &mut samples);
        samples
    }

    #[test]
    fn samples_are_read_from_every_storage() {
        let eight_bits = PlaneSource::Buffer {
            bytes: &[1, 2, 3, 0, 4, 5, 6, 0],
            row_step: 4,
            pixel_step: 1,
            storage: SampleStorage::EightBits,
        };
        assert_eq!(read(eight_bits, 1, 1, 2), [5, 6]);

        let low_bits = little_endian(&[64, 940, 0, 512, 1023, 0]);
        let low_bits = PlaneSource::Buffer {
            bytes: &low_bits,
            row_step: 6,
            pixel_step: 2,
            storage: SampleStorage::TenBitsLow,
        };
        assert_eq!(read(low_bits, 0, 0, 2), [64, 940]);
        assert_eq!(read(low_bits, 1, 1, 1), [1023]);
    }

    #[test]
    fn interleaved_ten_high_bits_are_read_to_the_last_sample() {
        // U and V side by side, the 10 bits high in each number (P010).
        let buffer = little_endian(&[500 << 6, 600 << 6, 501 << 6, 601 << 6]);
        let v_plane = PlaneSource::Buffer {
            bytes: &buffer[2..],
            row_step: 8,
            pixel_step: 4,
            storage: SampleStorage::TenBitsHigh,
        };
        assert_eq!(read(v_plane, 0, 0, 2), [600, 601]);
    }

    #[test]
    fn samples_are_read_the_same_whatever_the_count_and_the_step() {
        // Long enough for the loops made for whole rows, and their leftovers.
        let numbers: Vec<u16> = (0..64).map(|index| index * 16 % 1024).collect();
        let high_bits = little_endian(&numbers.iter().map(|n| n << 6).collect::<Vec<_>>());
        let bytes: Vec<u8> = (0..64).collect();
        for pixel_step in [1, 2, 3] {
            for count in [1, 7, 8, 15, 16, 20] {
                let ten_bits = PlaneSource::Buffer {
                    bytes: &high_bits,
                    row_step: high_bits.len(),
                    pixel_step: 2 * pixel_step,
                    storage: SampleStorage::TenBitsHigh,
                };
                let expected: Vec<u16> = (0..count)
                    .map(|column| numbers[(column + 1) * pixel_step])
                    .collect();
                assert_eq!(
                    read(ten_bits, 0, 1, count),
                    expected,
                    "10 bits, {pixel_step}"
                );

                let eight_bits = PlaneSource::Buffer {
                    bytes: &bytes,
                    row_step: bytes.len(),
                    pixel_step,
                    storage: SampleStorage::EightBits,
                };
                let expected: Vec<u16> = (0..count)
                    .map(|column| ((column + 1) * pixel_step) as u16)
                    .collect();
                assert_eq!(
                    read(eight_bits, 0, 1, count),
                    expected,
                    "8 bits, {pixel_step}"
                );
            }
        }
    }

    #[test]
    fn a_shrunk_picture_comes_in_eight_bits_rounded() {
        let shrunk = |bit_depth, samples: [u16; 4]| ShrunkPicture {
            width: 2,
            height: 2,
            planes: [samples.to_vec(), vec![samples[0]], vec![samples[3]]],
            bit_depth,
            colors: COLORS,
        };
        // 10 bits to 8: 64 is 16, 66 is 16.5, and 1023 must not pass 255.
        let [y, u, v] = shrunk(10, [64, 66, 940, 1023]).into_eight_bit_planes();
        assert_eq!(y, [16, 17, 235, 255]);
        assert_eq!((u, v), (vec![16], vec![255]));
        let [y, _, _] = shrunk(8, [0, 16, 235, 255]).into_eight_bit_planes();
        assert_eq!(y, [0, 16, 235, 255]);
    }

    #[test]
    fn shrinking_keeps_the_ten_bits() {
        let (width, height) = (8, 4);
        let luma = little_endian(&[401, 402].repeat(width * height / 2));
        let chroma = little_endian(&[700; 8]);
        let plane = |bytes, row_step| PlaneSource::Buffer {
            bytes,
            row_step,
            pixel_step: 2,
            storage: SampleStorage::TenBitsLow,
        };
        let stored = StoredPicture {
            width,
            height,
            planes: [plane(&luma, 16), plane(&chroma, 8), plane(&chroma, 8)],
            bit_depth: 10,
            colors: COLORS,
        };

        let shrunk = stored.shrunk_to(4, 2);

        let shrunk = shrunk.as_stored();
        assert_eq!((shrunk.width, shrunk.height), (4, 2));
        // 401.5 rounds up.
        assert_eq!(read(shrunk.planes[0], 1, 0, 4), [402; 4]);
        assert_eq!(read(shrunk.planes[1], 0, 0, 2), [700; 2]);
        assert_eq!(shrunk.bit_depth, 10);
    }
}
