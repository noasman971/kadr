//! Giving other numbers to a stream's *parameter sets*, and to the pictures that name
//! them.
//!
//! H.264 and HEVC streams keep the settings their pictures are decoded with in numbered
//! units: sequence settings (SPS), picture settings (PPS, which name an SPS) and, in
//! HEVC, video settings (VPS, which an SPS names). Each part of a picture names its PPS
//! in its first bytes. Nearly every encoder numbers them from zero.
//!
//! The settings are written again with their new number, whatever its length. The parts
//! of pictures are not: their header is long, its layout depends on the settings, and
//! what follows must start at a whole byte. Their PPS is given a number whose code is
//! **exactly eight bits longer** than the old one's ([`farther_picture_numbers`]): all
//! that follows it keeps its place within its byte, and is copied as it is.

use std::ops::RangeInclusive;

use super::bits::{
    BitReader, BitWriter, bit_count_before_end_of_unit, escaped, exponential_golomb_length,
    unescaped, unescaped_head,
};
use super::nal_units::{UnitKind, kind_of_unit, unit_header_size};
use crate::export_formats::VideoCodec;

/// How much longer the new number of a PPS is, once coded.
const ADDED_BITS: usize = 8;

/// Bytes read of a part of a picture to find the number of its PPS: it comes after two
/// numbers at most, of eight bytes each at most.
const PICTURE_HEADER_BYTES: usize = 24;

/// Bits of an HEVC SPS before the settings of its profile.
const HEVC_BITS_BEFORE_PROFILE: usize = 24;
/// Bits of the profile, the tier and the level of a whole HEVC stream.
const HEVC_GENERAL_PROFILE_BITS: usize = 96;
/// Bits of a sub-layer's own profile, and of its own level, when it has them.
const HEVC_SUB_LAYER_PROFILE_BITS: usize = 88;
const HEVC_SUB_LAYER_LEVEL_BITS: usize = 8;

/// The largest number of a sequence's settings (and of an HEVC video's).
pub(super) const fn largest_sequence_number(codec: VideoCodec) -> u32 {
    match codec {
        VideoCodec::H264 => 31,
        VideoCodec::Hevc => 15,
    }
}

/// The largest number of a picture's settings.
pub(super) const fn largest_picture_number(codec: VideoCodec) -> u32 {
    match codec {
        VideoCodec::H264 => 255,
        VideoCodec::Hevc => 63,
    }
}

/// The numbers whose code is eight bits longer than `number`'s: 15 to 30 for 0, 31 to 62
/// for 1 and 2…
pub(super) fn farther_picture_numbers(number: u32) -> RangeInclusive<u32> {
    let length = exponential_golomb_length(number) + ADDED_BITS;
    let first = (1_u32 << (length / 2)) - 1;
    first..=2 * first
}

/// The number of a set of settings, and the one it names, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SetNumbers {
    pub(super) number: u32,
    /// The SPS a PPS names, or the VPS an HEVC SPS does.
    pub(super) named: Option<u32>,
}

/// Where the numbers of a set are, in bits, once its escape bytes are taken out.
struct NumberedSet {
    numbers: SetNumbers,
    kind: UnitKind,
    /// Where its number starts, and where what follows the numbers does.
    number_start: usize,
    rest_start: usize,
}

fn read_set(codec: VideoCodec, unit: &[u8]) -> Option<NumberedSet> {
    let kind = kind_of_unit(codec, unit);
    let mut reader = BitReader::new(unit);
    let (numbers, number_start) = match (kind, codec) {
        (UnitKind::VideoSettings, _) => {
            reader.skip(16)?;
            let number = reader.bits(4)?;
            let numbers = SetNumbers {
                number,
                named: None,
            };
            (numbers, 16)
        }
        (UnitKind::SequenceSettings, VideoCodec::H264) => {
            // The unit's header, the profile, its constraints and the level.
            reader.skip(32)?;
            let number = reader.exponential_golomb()?;
            let numbers = SetNumbers {
                number,
                named: None,
            };
            (numbers, 32)
        }
        (UnitKind::SequenceSettings, VideoCodec::Hevc) => {
            reader.skip(16)?;
            let named = reader.bits(4)?;
            let sub_layer_count = reader.bits(3)? as usize;
            skip_hevc_profile(&mut reader, sub_layer_count)?;
            let number_start = reader.position();
            let number = reader.exponential_golomb()?;
            let numbers = SetNumbers {
                number,
                named: Some(named),
            };
            (numbers, number_start)
        }
        (UnitKind::PictureSettings, _) => {
            let number_start = 8 * unit_header_size(codec);
            reader.skip(number_start)?;
            let number = reader.exponential_golomb()?;
            let named = reader.exponential_golomb()?;
            let numbers = SetNumbers {
                number,
                named: Some(named),
            };
            (numbers, number_start)
        }
        _ => return None,
    };
    Some(NumberedSet {
        numbers,
        kind,
        number_start,
        rest_start: reader.position(),
    })
}

/// Passes over the profile, tier and level of an HEVC SPS whose stream has
/// `sub_layer_count` temporal layers above the first.
pub(super) fn skip_hevc_profile(reader: &mut BitReader<'_>, sub_layer_count: usize) -> Option<()> {
    reader.skip(HEVC_BITS_BEFORE_PROFILE - reader.position() + HEVC_GENERAL_PROFILE_BITS)?;
    if sub_layer_count == 0 {
        return Some(());
    }
    let mut sub_layer_bits = 0;
    for _ in 0..sub_layer_count {
        if reader.bit()? {
            sub_layer_bits += HEVC_SUB_LAYER_PROFILE_BITS;
        }
        if reader.bit()? {
            sub_layer_bits += HEVC_SUB_LAYER_LEVEL_BITS;
        }
    }
    // The flags of eight layers are written, whatever their number.
    reader.skip(2 * 8_usize.checked_sub(sub_layer_count)? + sub_layer_bits)
}

/// The numbers of a set of settings.
///
/// # Errors
///
/// Fails when `unit` is not a set of settings, or is damaged.
pub(super) fn numbers_of_set(codec: VideoCodec, unit: &[u8]) -> Result<SetNumbers, String> {
    read_set(codec, &unescaped(unit))
        .map(|set| set.numbers)
        .ok_or_else(damaged_settings)
}

/// `unit`, a set of settings, with other numbers.
///
/// # Errors
///
/// Fails when `unit` is not a set of settings, or is damaged.
pub(super) fn with_numbers(
    codec: VideoCodec,
    unit: &[u8],
    numbers: SetNumbers,
) -> Result<Vec<u8>, String> {
    rewrite_set(codec, &unescaped(unit), numbers).ok_or_else(damaged_settings)
}

fn rewrite_set(codec: VideoCodec, unit: &[u8], numbers: SetNumbers) -> Option<Vec<u8>> {
    let set = read_set(codec, unit)?;
    let mut writer = BitWriter::default();
    if set.kind == UnitKind::VideoSettings {
        // Four bits, as before: the rest keeps its place.
        writer.push_bits_of(unit, 0, set.number_start)?;
        writer.push_bits(u64::from(numbers.number), 4);
        writer.push_bits_of(unit, set.rest_start, 8 * unit.len())?;
        return Some(escaped(&writer.into_whole_bytes()?));
    }
    if set.kind == UnitKind::SequenceSettings && codec == VideoCodec::Hevc {
        writer.push_bits_of(unit, 0, 16)?;
        writer.push_bits(u64::from(numbers.named?), 4);
        writer.push_bits_of(unit, 20, set.number_start)?;
    } else {
        writer.push_bits_of(unit, 0, set.number_start)?;
    }
    writer.push_exponential_golomb(numbers.number);
    if set.kind == UnitKind::PictureSettings {
        writer.push_exponential_golomb(numbers.named?);
    }
    writer.push_bits_of(unit, set.rest_start, bit_count_before_end_of_unit(unit)?)?;
    writer.push_end_of_unit();
    Some(escaped(&writer.into_whole_bytes()?))
}

fn damaged_settings() -> String {
    "the video's settings cannot be read".to_string()
}

/// Adds to `output`, after its length, `part` (a part of a picture) naming the PPS that
/// `new_number_of` gives for its own.
///
/// # Errors
///
/// Fails when `part` is damaged, or when `new_number_of` gives nothing or a number that
/// is not among its [`farther_picture_numbers`].
pub(super) fn push_renumbered_part(
    output: &mut Vec<u8>,
    codec: VideoCodec,
    part: &[u8],
    new_number_of: impl Fn(u32) -> Option<u32>,
) -> Result<(), String> {
    let (head, head_length) = unescaped_head(part, PICTURE_HEADER_BYTES);
    let head = renumbered_head(codec, &head, new_number_of)
        .ok_or("a compressed picture names settings the video does not have")?;
    let head = escaped(&head);
    let rest = &part[head_length..];
    let length = u32::try_from(head.len() + rest.len())
        .map_err(|_| "a compressed picture is too large".to_string())?;
    output.extend_from_slice(&length.to_be_bytes());
    output.extend_from_slice(&head);
    output.extend_from_slice(rest);
    Ok(())
}

fn renumbered_head(
    codec: VideoCodec,
    head: &[u8],
    new_number_of: impl Fn(u32) -> Option<u32>,
) -> Option<Vec<u8>> {
    let mut reader = BitReader::new(head);
    reader.skip(8 * unit_header_size(codec))?;
    match codec {
        VideoCodec::H264 => {
            // Where the part starts in the picture, and how it is predicted.
            reader.exponential_golomb()?;
            reader.exponential_golomb()?;
        }
        VideoCodec::Hevc => {
            // Whether it is the picture's first part and, for a picture that stands
            // alone, what becomes of those before it.
            let unit_type = head[0] >> 1 & 0x3f;
            reader.skip(if (16..=23).contains(&unit_type) { 2 } else { 1 })?;
        }
    }
    let number_start = reader.position();
    let number = reader.exponential_golomb()?;
    let new_number = new_number_of(number)?;
    if !farther_picture_numbers(number).contains(&new_number) {
        return None;
    }
    let mut writer = BitWriter::default();
    writer.push_bits_of(head, 0, number_start)?;
    writer.push_exponential_golomb(new_number);
    writer.push_bits_of(head, reader.position(), 8 * head.len())?;
    writer.into_whole_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compressed_video::nal_units::nal_units;

    /// The settings x264 wrote for a 1080p video.
    const H264_SPS: [u8; 28] = [
        0x67, 0x64, 0x00, 0x28, 0xac, 0xd9, 0x40, 0x78, 0x02, 0x27, 0xe5, 0xc0, 0x44, 0x00, 0x00,
        0x03, 0x00, 0x04, 0x00, 0x00, 0x03, 0x00, 0xf0, 0x3c, 0x60, 0xc6, 0x58, 0x80,
    ];
    const H264_PPS: [u8; 6] = [0x68, 0xeb, 0xe3, 0xcb, 0x22, 0xc0];

    fn only(number: u32) -> SetNumbers {
        SetNumbers {
            number,
            named: None,
        }
    }

    fn naming(number: u32, named: u32) -> SetNumbers {
        SetNumbers {
            number,
            named: Some(named),
        }
    }

    #[test]
    fn the_new_numbers_of_pictures_are_eight_bits_longer() {
        assert_eq!(farther_picture_numbers(0), 15..=30);
        assert_eq!(farther_picture_numbers(1), 31..=62);
        assert_eq!(farther_picture_numbers(2), 31..=62);
        assert_eq!(farther_picture_numbers(3), 63..=126);
        for number in [0, 1, 2, 3, 6, 7, 14] {
            for new_number in farther_picture_numbers(number) {
                assert_eq!(
                    exponential_golomb_length(new_number),
                    exponential_golomb_length(number) + 8
                );
            }
        }
    }

    #[test]
    fn h264_settings_come_back_once_given_their_numbers_again() {
        let codec = VideoCodec::H264;
        assert_eq!(numbers_of_set(codec, &H264_SPS), Ok(only(0)));
        assert_eq!(numbers_of_set(codec, &H264_PPS), Ok(naming(0, 0)));
        for number in [1, 7, 31] {
            let sps = with_numbers(codec, &H264_SPS, only(number)).unwrap();
            assert_eq!(numbers_of_set(codec, &sps), Ok(only(number)));
            assert_eq!(sps[1..4], H264_SPS[1..4], "the same profile and level");
            assert_eq!(with_numbers(codec, &sps, only(0)).unwrap(), H264_SPS);
            let pps = with_numbers(codec, &H264_PPS, naming(15 + number, number)).unwrap();
            assert_eq!(numbers_of_set(codec, &pps), Ok(naming(15 + number, number)));
            assert_eq!(with_numbers(codec, &pps, naming(0, 0)).unwrap(), H264_PPS);
        }
    }

    #[test]
    fn hevc_settings_come_back_once_given_their_numbers_again() {
        let codec = VideoCodec::Hevc;
        // Two temporal layers, the second with its own profile and level.
        let mut sps = BitWriter::default();
        sps.push_bits(33 << 9 | 1, 16);
        sps.push_bits(0b0000_0011, 8);
        sps.push_bits(0x0160_0000_0300, 48);
        sps.push_bits(0x0000_0300_0078, 48);
        sps.push_bits(0b0000_0011 << 14, 16);
        sps.push_bits(0x0123_4567_89ab, 48);
        sps.push_bits(0xcdef_0123_4567, 48);
        sps.push_exponential_golomb(2);
        sps.push_exponential_golomb(1);
        sps.push_bits(0b1011_0110, 8);
        sps.push_end_of_unit();
        let sps = escaped(&sps.into_whole_bytes().unwrap());
        assert_eq!(numbers_of_set(codec, &sps), Ok(naming(2, 0)));
        let renumbered = with_numbers(codec, &sps, naming(11, 5)).unwrap();
        assert_eq!(numbers_of_set(codec, &renumbered), Ok(naming(11, 5)));
        assert_eq!(with_numbers(codec, &renumbered, naming(2, 0)).unwrap(), sps);

        let vps = [0x40, 0x01, 0x0c, 0x01, 0xff, 0xff, 0x95];
        assert_eq!(numbers_of_set(codec, &vps), Ok(only(0)));
        let renumbered = with_numbers(codec, &vps, only(9)).unwrap();
        assert_eq!(numbers_of_set(codec, &renumbered), Ok(only(9)));
        assert_eq!(renumbered[2] & 0x0f, vps[2] & 0x0f);
        assert_eq!(renumbered[3..], vps[3..]);
    }

    /// A part of a picture: its header, then bytes that need escaping.
    fn picture_part(codec: VideoCodec, number: u32) -> Vec<u8> {
        let mut writer = BitWriter::default();
        match codec {
            VideoCodec::H264 => {
                writer.push_bits(0x65, 8);
                writer.push_exponential_golomb(0);
                writer.push_exponential_golomb(7);
            }
            VideoCodec::Hevc => {
                writer.push_bits(19 << 9 | 1, 16);
                writer.push_bits(0b10, 2);
            }
        }
        writer.push_exponential_golomb(number);
        writer.push_bits(0b1_0110, 5);
        writer.push_end_of_unit();
        let mut bytes = writer.into_whole_bytes().unwrap();
        bytes.extend((0..200_u8).map(|index| if index % 5 < 3 { 0 } else { index }));
        bytes.push(0x80);
        escaped(&bytes)
    }

    #[test]
    fn only_the_number_changes_in_a_part_of_a_picture() {
        for codec in [VideoCodec::H264, VideoCodec::Hevc] {
            for number in [0, 1, 2] {
                let part = picture_part(codec, number);
                for new_number in farther_picture_numbers(number) {
                    let mut output = Vec::new();
                    push_renumbered_part(&mut output, codec, &part, |asked| {
                        (asked == number).then_some(new_number)
                    })
                    .unwrap();
                    let renumbered = nal_units(&output).next().unwrap().unwrap();
                    assert_eq!(renumbered, picture_part(codec, new_number));
                }
            }
        }
    }

    #[test]
    fn a_picture_naming_unknown_settings_is_refused() {
        let part = picture_part(VideoCodec::H264, 0);
        let mut output = Vec::new();
        for answer in [None, Some(0), Some(31)] {
            assert!(
                push_renumbered_part(&mut output, VideoCodec::H264, &part, |_| answer).is_err()
            );
        }
        assert!(
            push_renumbered_part(&mut output, VideoCodec::H264, &[0x65], |_| Some(15)).is_err()
        );
    }
}
