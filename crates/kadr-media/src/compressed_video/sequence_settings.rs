//! Reading what a stream's sequence settings (SPS) say of its pictures: their size, their
//! layout, their colours and how far they are out of order.
//!
//! It decides whether the pictures can be copied, and it is read here rather than
//! asked of a decoder: a phone's says little of it before it has decoded a picture.
//! Every field is read in the order of the standards (H.264, 7.3.2.1.1 and E.1.1; HEVC,
//! 7.3.2.2.1, 7.3.4, 7.3.7 and E.2.1), up to the last one needed.

use kadr_core::media_asset::PictureSize;

use super::bits::{BitReader, unescaped};
use super::nal_units::{UnitKind, kind_of_unit};
use crate::export_formats::VideoCodec;
use crate::video_frame::YuvMatrix;

/// H.264 profiles whose settings say how colours are stored; the others are 8-bit 4:2:0.
const H264_PROFILES_WITH_COLOUR_LAYOUT: [u32; 13] =
    [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135];
/// The H.264 profile without pictures out of order.
const H264_BASELINE_PROFILE: u32 = 66;
/// The aspect ratio code followed by the ratio itself.
const EXPLICIT_ASPECT_RATIO: u32 = 255;
/// The largest count of anything listed in the settings: more means that they are damaged.
const LONGEST_LIST: u32 = 256;

/// What the sequence settings of a stream say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SequenceSettings {
    /// The pictures' size, without the edges cut off when they are shown.
    pub picture_size: PictureSize,
    /// Whether colours are stored at half the size, in 8 bits, as in nearly every video.
    pub is_eight_bit_yuv420: bool,
    /// Whether each picture is stored whole, not as two halves of alternate lines.
    pub is_progressive: bool,
    /// Whether the pixels are square.
    pub has_square_pixels: bool,
    /// Whether the samples use every value from 0 to 255.
    pub is_full_range: bool,
    /// The primaries, transfer curve and matrix, as the standards number them, when said.
    pub colour_description: Option<ColourDescription>,
    /// How many pictures may be decoded before one that is shown ahead of them, when said.
    pub reorder_depth: Option<usize>,
}

/// The colours of a stream, as the standards number them (ITU-T H.273).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColourDescription {
    /// The primaries: 1 for BT.709, 9 for BT.2020; 2 is "not said".
    pub primaries: u32,
    /// The transfer curve: 1 for BT.709, 16 for PQ, 18 for HLG; 2 is "not said".
    pub transfer: u32,
    /// The matrix: 1 for BT.709, 5 and 6 for BT.601, 9 for BT.2020; 2 is "not said".
    pub matrix: u32,
}

/// What the optional part of the settings (*video usability information*) says.
struct Usability {
    has_square_pixels: bool,
    is_full_range: bool,
    colour_description: Option<ColourDescription>,
}

impl Usability {
    const NOTHING_SAID: Self = Self {
        has_square_pixels: true,
        is_full_range: false,
        colour_description: None,
    };
}

impl SequenceSettings {
    /// Reads the settings of the stream whose header holds `parameter_sets`.
    ///
    /// # Errors
    ///
    /// Fails when there are none, when they are damaged, or when the stream has several
    /// whose pictures are not alike. Those of a file that already holds copies may differ in
    /// how far out of order the pictures are, and in whether the colours are said.
    pub fn read_from(codec: VideoCodec, parameter_sets: &[Vec<u8>]) -> Result<Self, String> {
        let mut found: Option<Self> = None;
        for set in parameter_sets {
            if kind_of_unit(codec, set) != UnitKind::SequenceSettings {
                continue;
            }
            let bytes = unescaped(set);
            let mut reader = BitReader::new(&bytes);
            let settings = match codec {
                VideoCodec::H264 => read_h264(&mut reader),
                VideoCodec::Hevc => read_hevc(&mut reader),
            }
            .ok_or("the video's settings cannot be read")?;
            found = Some(match found {
                None => settings,
                Some(found) => found
                    .shared_with(settings)
                    .ok_or("the video's pictures are not all alike")?,
            });
        }
        found.ok_or_else(|| "the video's settings are not in its header".to_string())
    }

    /// What two settings of one stream say together, if their pictures are alike.
    fn shared_with(self, other: Self) -> Option<Self> {
        let reorder_depth = self
            .reorder_depth
            .zip(other.reorder_depth)
            .map(|(depth, other)| depth.max(other));
        let colour_description = if self.colours() == other.colours() {
            self.colour_description.or(other.colour_description)
        } else {
            return None;
        };
        let shared = Self {
            reorder_depth,
            colour_description,
            ..self
        };
        let other = Self {
            reorder_depth,
            colour_description,
            ..other
        };
        (shared == other).then_some(shared)
    }

    /// The colours, said or not: every player takes those of a large picture for BT.709
    /// when they are not said.
    fn colours(&self) -> Option<ColourDescription> {
        let size = self.picture_size;
        let assumed = YuvMatrix::assumed_for_size(size.width_in_pixels, size.height_in_pixels);
        self.colour_description.or_else(|| {
            (assumed == YuvMatrix::Bt709).then_some(ColourDescription {
                primaries: 1,
                transfer: 1,
                matrix: 1,
            })
        })
    }
}

fn read_h264(reader: &mut BitReader<'_>) -> Option<SequenceSettings> {
    reader.skip(8)?;
    let profile = reader.bits(8)?;
    reader.skip(16)?;
    reader.exponential_golomb()?;
    let mut colour_layout = 1;
    let mut is_eight_bit = true;
    if H264_PROFILES_WITH_COLOUR_LAYOUT.contains(&profile) {
        colour_layout = reader.exponential_golomb()?;
        if colour_layout == 3 {
            reader.skip(1)?;
        }
        is_eight_bit = reader.exponential_golomb()? == 0;
        is_eight_bit &= reader.exponential_golomb()? == 0;
        reader.skip(1)?;
        if reader.bit()? {
            skip_h264_scaling_lists(reader, if colour_layout == 3 { 12 } else { 8 })?;
        }
    }
    reader.exponential_golomb()?;
    let order_type = reader.exponential_golomb()?;
    skip_h264_order(reader, order_type)?;
    reader.exponential_golomb()?;
    reader.skip(1)?;
    let width = (reader.exponential_golomb()?.checked_add(1)?).checked_mul(16)?;
    let height_in_units = (reader.exponential_golomb()?.checked_add(1)?).checked_mul(16)?;
    let is_progressive = reader.bit()?;
    if !is_progressive {
        reader.skip(1)?;
    }
    let lines_per_unit = if is_progressive { 1 } else { 2 };
    let height = height_in_units.checked_mul(lines_per_unit)?;
    reader.skip(1)?;
    let picture_size = size_without_edges(reader, width, height, 2, 2 * lines_per_unit)?;
    let mut usability = Usability::NOTHING_SAID;
    // Pictures shown in the order they are decoded need no number of their own.
    let mut reorder_depth =
        (profile == H264_BASELINE_PROFILE || order_type == 2).then_some(0_usize);
    if reader.bit()? {
        usability = read_usability(reader)?;
        if let Some(said) = read_h264_reorder_depth(reader)? {
            reorder_depth = Some(said as usize);
        }
    }
    Some(SequenceSettings {
        picture_size,
        is_eight_bit_yuv420: colour_layout == 1 && is_eight_bit,
        is_progressive,
        has_square_pixels: usability.has_square_pixels,
        is_full_range: usability.is_full_range,
        colour_description: usability.colour_description,
        reorder_depth,
    })
}

fn skip_h264_scaling_lists(reader: &mut BitReader<'_>, list_count: usize) -> Option<()> {
    for list in 0..list_count {
        if !reader.bit()? {
            continue;
        }
        let (mut last, mut next) = (8_i64, 8_i64);
        for _ in 0..if list < 6 { 16 } else { 64 } {
            if next != 0 {
                next = (last + signed_exponential_golomb(reader)?).rem_euclid(256);
            }
            if next != 0 {
                last = next;
            }
        }
    }
    Some(())
}

/// Passes over how the pictures' order is written.
fn skip_h264_order(reader: &mut BitReader<'_>, order_type: u32) -> Option<()> {
    match order_type {
        0 => {
            reader.exponential_golomb()?;
        }
        1 => {
            reader.skip(1)?;
            reader.exponential_golomb()?;
            reader.exponential_golomb()?;
            for _ in 0..list_length(reader.exponential_golomb()?)? {
                reader.exponential_golomb()?;
            }
        }
        _ => {}
    }
    Some(())
}

/// The end of H.264's usability information. The first `Option` is `None` when it is
/// damaged, the second when it does not say.
fn read_h264_reorder_depth(reader: &mut BitReader<'_>) -> Option<Option<u32>> {
    if reader.bit()? {
        // Where the colour samples are.
        reader.exponential_golomb()?;
        reader.exponential_golomb()?;
    }
    if reader.bit()? {
        // The duration of a picture.
        reader.skip(65)?;
    }
    let mut has_rates = false;
    for _ in 0..2 {
        if reader.bit()? {
            has_rates = true;
            skip_h264_rates(reader)?;
        }
    }
    if has_rates {
        reader.skip(1)?;
    }
    reader.skip(1)?;
    if !reader.bit()? {
        return Some(None);
    }
    reader.skip(1)?;
    for _ in 0..4 {
        reader.exponential_golomb()?;
    }
    Some(Some(reader.exponential_golomb()?))
}

fn skip_h264_rates(reader: &mut BitReader<'_>) -> Option<()> {
    let count = list_length(reader.exponential_golomb()?)? + 1;
    reader.skip(8)?;
    for _ in 0..count {
        reader.exponential_golomb()?;
        reader.exponential_golomb()?;
        reader.skip(1)?;
    }
    reader.skip(20)
}

fn read_hevc(reader: &mut BitReader<'_>) -> Option<SequenceSettings> {
    reader.skip(20)?;
    let last_sub_layer = reader.bits(3)?;
    super::parameter_sets::skip_hevc_profile(reader, last_sub_layer as usize)?;
    reader.exponential_golomb()?;
    let colour_layout = reader.exponential_golomb()?;
    if colour_layout == 3 {
        reader.skip(1)?;
    }
    let width = reader.exponential_golomb()?;
    let height = reader.exponential_golomb()?;
    let picture_size = size_without_edges(reader, width, height, 2, 2)?;
    let is_eight_bit = reader.exponential_golomb()? == 0;
    let is_eight_bit = reader.exponential_golomb()? == 0 && is_eight_bit;
    let order_bits = reader.exponential_golomb()? as usize + 4;
    // Said for each layer, or for the last one only.
    let first_layer_said = if reader.bit()? { 0 } else { last_sub_layer };
    let mut reorder_depth = 0;
    for _ in first_layer_said..=last_sub_layer {
        reader.exponential_golomb()?;
        reorder_depth = reader.exponential_golomb()?.max(reorder_depth);
        reader.exponential_golomb()?;
    }
    // Sizes of the blocks.
    for _ in 0..6 {
        reader.exponential_golomb()?;
    }
    if reader.bit()? && reader.bit()? {
        skip_hevc_scaling_lists(reader)?;
    }
    reader.skip(2)?;
    if reader.bit()? {
        reader.skip(8)?;
        reader.exponential_golomb()?;
        reader.exponential_golomb()?;
        reader.skip(1)?;
    }
    skip_hevc_reference_sets(reader)?;
    if reader.bit()? {
        let count = list_length(reader.exponential_golomb()?)?;
        reader.skip(count as usize * (order_bits + 1))?;
    }
    reader.skip(2)?;
    let mut usability = Usability::NOTHING_SAID;
    let mut is_progressive = true;
    if reader.bit()? {
        usability = read_usability(reader)?;
        if reader.bit()? {
            reader.exponential_golomb()?;
            reader.exponential_golomb()?;
        }
        reader.skip(1)?;
        is_progressive = !reader.bit()?;
    }
    Some(SequenceSettings {
        picture_size,
        is_eight_bit_yuv420: colour_layout == 1 && is_eight_bit,
        is_progressive,
        has_square_pixels: usability.has_square_pixels,
        is_full_range: usability.is_full_range,
        colour_description: usability.colour_description,
        reorder_depth: Some(reorder_depth as usize),
    })
}

fn skip_hevc_scaling_lists(reader: &mut BitReader<'_>) -> Option<()> {
    for size in 0..4_u32 {
        for _ in (0..6).step_by(if size == 3 { 3 } else { 1 }) {
            if !reader.bit()? {
                // Copied from another list.
                reader.exponential_golomb()?;
                continue;
            }
            if size > 1 {
                reader.exponential_golomb()?;
            }
            for _ in 0..(1_u32 << (4 + 2 * size)).min(64) {
                reader.exponential_golomb()?;
            }
        }
    }
    Some(())
}

/// Passes over the lists of pictures that others are predicted from.
fn skip_hevc_reference_sets(reader: &mut BitReader<'_>) -> Option<()> {
    let set_count = list_length(reader.exponential_golomb()?)?;
    let mut picture_count_before = 0;
    for set in 0..set_count {
        let follows_the_one_before = set > 0 && reader.bit()?;
        picture_count_before = if follows_the_one_before {
            reader.skip(1)?;
            reader.exponential_golomb()?;
            let mut picture_count = 0;
            for _ in 0..=picture_count_before {
                let is_used = reader.bit()?;
                // Read only when it is not used by the picture itself.
                if is_used || reader.bit()? {
                    picture_count += 1;
                }
            }
            picture_count
        } else {
            let before = list_length(reader.exponential_golomb()?)?;
            let after = list_length(reader.exponential_golomb()?)?;
            for _ in 0..before + after {
                reader.exponential_golomb()?;
                reader.skip(1)?;
            }
            before + after
        };
    }
    Some(())
}

/// The first part of the usability information, the same in both standards.
fn read_usability(reader: &mut BitReader<'_>) -> Option<Usability> {
    let mut usability = Usability::NOTHING_SAID;
    if reader.bit()? {
        usability.has_square_pixels = match reader.bits(8)? {
            0 | 1 => true,
            EXPLICIT_ASPECT_RATIO => reader.bits(16)? == reader.bits(16)?,
            _ => false,
        };
    }
    if reader.bit()? {
        reader.skip(1)?;
    }
    if reader.bit()? {
        reader.skip(3)?;
        usability.is_full_range = reader.bit()?;
        if reader.bit()? {
            usability.colour_description = Some(ColourDescription {
                primaries: reader.bits(8)?,
                transfer: reader.bits(8)?,
                matrix: reader.bits(8)?,
            });
        }
    }
    Some(usability)
}

/// The size of the pictures once the edges the settings cut off are gone, each counted in
/// units of `width_unit` and `height_unit` pixels.
fn size_without_edges(
    reader: &mut BitReader<'_>,
    width: u32,
    height: u32,
    width_unit: u32,
    height_unit: u32,
) -> Option<PictureSize> {
    let mut size = PictureSize {
        width_in_pixels: width,
        height_in_pixels: height,
    };
    if reader.bit()? {
        let left = reader.exponential_golomb()?;
        let right = reader.exponential_golomb()?;
        let top = reader.exponential_golomb()?;
        let bottom = reader.exponential_golomb()?;
        let cut = |first: u32, second: u32, unit: u32| first.checked_add(second)?.checked_mul(unit);
        size.width_in_pixels = width.checked_sub(cut(left, right, width_unit)?)?;
        size.height_in_pixels = height.checked_sub(cut(top, bottom, height_unit)?)?;
    }
    (size.width_in_pixels > 0 && size.height_in_pixels > 0).then_some(size)
}

fn list_length(length: u32) -> Option<u32> {
    (length <= LONGEST_LIST).then_some(length)
}

/// Numbers that may be negative: 0, 1, −1, 2, −2…
fn signed_exponential_golomb(reader: &mut BitReader<'_>) -> Option<i64> {
    let code = i64::from(reader.exponential_golomb()?);
    Some(if code % 2 == 0 {
        -(code / 2)
    } else {
        code / 2 + 1
    })
}

#[cfg(test)]
mod tests {
    use super::super::bits::{BitWriter, escaped};
    use super::*;

    fn full_hd() -> PictureSize {
        PictureSize {
            width_in_pixels: 1920,
            height_in_pixels: 1080,
        }
    }

    #[test]
    fn the_settings_of_an_x264_video_are_read() {
        // 1080p, 60 frames per second, two pictures out of order, no colours said.
        let sps = vec![
            0x67, 0x64, 0x00, 0x28, 0xac, 0xd9, 0x40, 0x78, 0x02, 0x27, 0xe5, 0xc0, 0x44, 0x00,
            0x00, 0x03, 0x00, 0x04, 0x00, 0x00, 0x03, 0x00, 0xf0, 0x3c, 0x60, 0xc6, 0x58, 0x80,
        ];
        assert_eq!(
            SequenceSettings::read_from(VideoCodec::H264, &[sps]),
            Ok(SequenceSettings {
                picture_size: full_hd(),
                is_eight_bit_yuv420: true,
                is_progressive: true,
                has_square_pixels: true,
                is_full_range: false,
                colour_description: None,
                reorder_depth: Some(2),
            })
        );
    }

    #[test]
    fn settings_that_differ_little_are_those_of_one_video() {
        let settings = |reorder_depth, colour| SequenceSettings {
            picture_size: full_hd(),
            is_eight_bit_yuv420: true,
            is_progressive: true,
            has_square_pixels: true,
            is_full_range: false,
            colour_description: colour,
            reorder_depth,
        };
        let colours_of = |number| {
            Some(ColourDescription {
                primaries: number,
                transfer: number,
                matrix: number,
            })
        };
        let (none, said) = (settings(Some(2), None), settings(Some(1), colours_of(1)));
        assert_eq!(
            none.shared_with(said),
            Some(settings(Some(2), colours_of(1)))
        );
        assert_eq!(
            said.shared_with(none),
            Some(settings(Some(2), colours_of(1)))
        );
        // One does not say how far out of order its pictures are: neither do both.
        let unsaid = settings(None, None);
        assert_eq!(unsaid.shared_with(none), Some(unsaid));

        let wide_colours = settings(Some(2), colours_of(9));
        assert_eq!(none.shared_with(wide_colours), None);
        let full_range = SequenceSettings {
            is_full_range: true,
            ..none
        };
        assert_eq!(none.shared_with(full_range), None);
        // A small picture whose colours are not said may be in BT.601.
        let small = |settings: SequenceSettings| SequenceSettings {
            picture_size: PictureSize {
                width_in_pixels: 640,
                height_in_pixels: 480,
            },
            ..settings
        };
        assert_eq!(small(none).shared_with(small(said)), None);
        assert_eq!(none.shared_with(small(none)), None);
    }

    #[test]
    fn damaged_or_missing_settings_are_refused() {
        assert!(SequenceSettings::read_from(VideoCodec::H264, &[]).is_err());
        let cut_short = vec![0x67, 0x64, 0x00, 0x28, 0xac, 0xd9];
        assert!(SequenceSettings::read_from(VideoCodec::H264, &[cut_short]).is_err());
        let cut_short = vec![0x42, 1, 1, 1, 0x60, 0, 0];
        assert!(SequenceSettings::read_from(VideoCodec::Hevc, &[cut_short]).is_err());
        // A width no number of pixels can say: 57 bits.
        let mut endless = BitWriter::default();
        endless.push_bits(0x6742_0028, 32);
        for number in [0, 0, 2, 1] {
            endless.push_exponential_golomb(number);
        }
        endless.push_bit(false);
        endless.push_exponential_golomb((1 << 28) - 1);
        endless.push_exponential_golomb(67);
        endless.push_bits(0b1000, 4);
        endless.push_end_of_unit();
        let endless = escaped(&endless.into_whole_bytes().unwrap());
        assert!(SequenceSettings::read_from(VideoCodec::H264, &[endless]).is_err());
    }

    #[test]
    fn signed_numbers_alternate() {
        // 0, 1, -1, 2: 1 010 011 00100, then zeros.
        let bytes = [0b1010_0110, 0b0100_0000];
        let mut reader = BitReader::new(&bytes);
        let numbers: Vec<_> = (0..4)
            .map(|_| signed_exponential_golomb(&mut reader).unwrap())
            .collect();
        assert_eq!(numbers, [0, 1, -1, 2]);
    }
}
