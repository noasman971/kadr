//! The units a compressed picture is made of (*NAL units*), and the two ways files and
//! devices tell them apart: MP4 files write the length of each before it, Android's
//! codecs a start code (`0 0 1`).

use crate::export_formats::VideoCodec;

/// The start code written before each unit.
const START_CODE: [u8; 4] = [0, 0, 0, 1];
/// Bytes of the length written before each unit in Kadr.
pub(super) const LENGTH_SIZE: usize = 4;

/// The units of `data`, where each follows its length (four bytes). The last item is an
/// error when the lengths do not fit the data.
pub fn nal_units(data: &[u8]) -> impl Iterator<Item = Result<&[u8], String>> {
    let mut rest = data;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let unit = rest
            .split_first_chunk::<LENGTH_SIZE>()
            .and_then(|(length, after)| {
                after.split_at_checked(usize::try_from(u32::from_be_bytes(*length)).ok()?)
            });
        match unit {
            Some((unit, after)) => {
                rest = after;
                Some(Ok(unit))
            }
            None => {
                rest = &[];
                Some(Err("a compressed picture is cut short".to_string()))
            }
        }
    })
}

/// Adds `unit` after its length.
///
/// # Errors
///
/// Fails when the unit is longer than a length can say.
pub(super) fn push_unit(data: &mut Vec<u8>, unit: &[u8]) -> Result<(), String> {
    let length =
        u32::try_from(unit.len()).map_err(|_| "a compressed picture is too large".to_string())?;
    data.extend_from_slice(&length.to_be_bytes());
    data.extend_from_slice(unit);
    Ok(())
}

/// The units of `data`, each after a length of `length_size` bytes (as an MP4 file's
/// header says), with lengths of four bytes. Nothing is copied when they already are.
///
/// # Errors
///
/// Fails when the lengths do not fit the data.
pub fn with_four_byte_lengths(data: Vec<u8>, length_size: usize) -> Result<Vec<u8>, String> {
    if length_size == LENGTH_SIZE {
        return Ok(data);
    }
    let mut rest = data.as_slice();
    let mut converted = Vec::with_capacity(data.len() + 16);
    while !rest.is_empty() {
        let (length, after) = rest
            .split_at_checked(length_size)
            .ok_or("a compressed picture is cut short")?;
        let length = length
            .iter()
            .fold(0_usize, |length, byte| length << 8 | usize::from(*byte));
        let (unit, after) = after
            .split_at_checked(length)
            .ok_or("a compressed picture is cut short")?;
        push_unit(&mut converted, unit)?;
        rest = after;
    }
    Ok(converted)
}

/// The units of `data`, which follow start codes, after their lengths instead.
///
/// # Errors
///
/// Fails when a unit is longer than a length can say.
pub fn length_prefixed_from_start_codes(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut converted = Vec::with_capacity(data.len() + 16);
    let mut unit_start = next_start_code(data, 0).map(|code| code + 3);
    while let Some(start) = unit_start {
        let next_code = next_start_code(data, start);
        let end = next_code.unwrap_or(data.len());
        // A fourth byte of the next start code, or zeros after the unit: none ends
        // with a zero byte of its own.
        let length = data[start..end]
            .iter()
            .rposition(|byte| *byte != 0)
            .map_or(0, |last| last + 1);
        if length > 0 {
            push_unit(&mut converted, &data[start..start + length])?;
        }
        unit_start = next_code.map(|code| code + 3);
    }
    Ok(converted)
}

/// Where the next `0 0 1` starts in `data`, from `from`.
fn next_start_code(data: &[u8], from: usize) -> Option<usize> {
    let mut index = from;
    while let Some(third) = data.get(index + 2) {
        match third {
            // The third byte of a start code, or of none starting here nor just after.
            1 if data[index] == 0 && data[index + 1] == 0 => return Some(index),
            0 => index += 1,
            _ => index += 3,
        }
    }
    None
}

/// The units of `data`, each after its length, after start codes instead.
///
/// # Errors
///
/// Fails when the lengths do not fit the data.
pub fn start_codes_from_length_prefixed(mut data: Vec<u8>) -> Result<Vec<u8>, String> {
    let mut position = 0;
    while position < data.len() {
        let length = data
            .get(position..)
            .and_then(<[u8]>::first_chunk::<LENGTH_SIZE>)
            .and_then(|length| usize::try_from(u32::from_be_bytes(*length)).ok())
            .filter(|length| position + LENGTH_SIZE + length <= data.len())
            .ok_or("a compressed picture is cut short")?;
        data[position..position + LENGTH_SIZE].copy_from_slice(&START_CODE);
        position += LENGTH_SIZE + length;
    }
    Ok(data)
}

/// What a unit is, as far as copying it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UnitKind {
    /// Part of a picture.
    PicturePart {
        /// Whether nothing decoded before it is needed, nor by what comes after
        /// (an *instantaneous decoder refresh*).
        stands_alone: bool,
    },
    /// Settings shared by several sequence settings (HEVC).
    VideoSettings,
    /// Settings of a sequence of pictures.
    SequenceSettings,
    /// Settings of some pictures.
    PictureSettings,
    /// Notes that help the player.
    Notes,
    /// Nothing that names a setting: marks and filling.
    Other,
    /// A unit Kadr does not copy: pictures split otherwise, or in several layers.
    Unsupported,
}

/// Bytes of a unit's own header.
pub(super) const fn unit_header_size(codec: VideoCodec) -> usize {
    match codec {
        VideoCodec::H264 => 1,
        VideoCodec::Hevc => 2,
    }
}

/// What `unit` is.
pub(super) fn kind_of_unit(codec: VideoCodec, unit: &[u8]) -> UnitKind {
    if unit.len() <= unit_header_size(codec) {
        return UnitKind::Other;
    }
    match codec {
        VideoCodec::H264 => match unit[0] & 0x1f {
            1 => UnitKind::PicturePart {
                stands_alone: false,
            },
            5 => UnitKind::PicturePart { stands_alone: true },
            6 => UnitKind::Notes,
            7 => UnitKind::SequenceSettings,
            8 => UnitKind::PictureSettings,
            9..=12 => UnitKind::Other,
            // Unspecified: players pass over them.
            0 | 24..=31 => UnitKind::Other,
            _ => UnitKind::Unsupported,
        },
        VideoCodec::Hevc => {
            let layer = (unit[0] & 1) << 5 | unit[1] >> 3;
            if layer != 0 {
                return UnitKind::Unsupported;
            }
            match unit[0] >> 1 & 0x3f {
                19 | 20 => UnitKind::PicturePart { stands_alone: true },
                0..=9 | 16..=18 | 21 => UnitKind::PicturePart {
                    stands_alone: false,
                },
                32 => UnitKind::VideoSettings,
                33 => UnitKind::SequenceSettings,
                34 => UnitKind::PictureSettings,
                35 | 38 => UnitKind::Other,
                39 | 40 => UnitKind::Notes,
                48..=63 => UnitKind::Other,
                // The ends of a sequence too: what follows would be read otherwise.
                _ => UnitKind::Unsupported,
            }
        }
    }
}

/// Whether the picture in `data` stands alone: a copy may start with it.
pub(super) fn picture_stands_alone(codec: VideoCodec, data: &[u8]) -> bool {
    nal_units(data)
        .map_while(Result::ok)
        .find_map(|unit| match kind_of_unit(codec, unit) {
            UnitKind::PicturePart { stands_alone } => Some(stands_alone),
            _ => None,
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_are_told_apart_by_their_lengths() {
        let data = [0, 0, 0, 2, 7, 8, 0, 0, 0, 1, 9];
        let units: Result<Vec<_>, _> = nal_units(&data).collect();
        assert_eq!(units.unwrap(), [&[7, 8][..], &[9]]);
        assert!(nal_units(&data[..10]).last().unwrap().is_err());
        assert!(nal_units(&[0, 0]).last().unwrap().is_err());
    }

    #[test]
    fn start_codes_become_lengths_and_back() {
        let coded = [
            0, 0, 0, 1, 7, 0, 5, 0, 0, 1, 8, 1, 0, 0, 0, 1, 9, 0, 0, 2, 0, 0,
        ];
        let lengths = length_prefixed_from_start_codes(&coded).unwrap();
        assert_eq!(
            lengths,
            [
                0, 0, 0, 3, 7, 0, 5, 0, 0, 0, 2, 8, 1, 0, 0, 0, 4, 9, 0, 0, 2
            ]
        );
        assert_eq!(
            start_codes_from_length_prefixed(lengths).unwrap(),
            [
                0, 0, 0, 1, 7, 0, 5, 0, 0, 0, 1, 8, 1, 0, 0, 0, 1, 9, 0, 0, 2
            ]
        );
        assert!(start_codes_from_length_prefixed(vec![0, 0, 0, 3, 1]).is_err());
        assert!(
            length_prefixed_from_start_codes(&[1, 2, 3])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn shorter_lengths_are_made_four_bytes_long() {
        assert_eq!(
            with_four_byte_lengths(vec![0, 2, 7, 8, 0, 1, 9], 2).unwrap(),
            [0, 0, 0, 2, 7, 8, 0, 0, 0, 1, 9]
        );
        assert!(with_four_byte_lengths(vec![0, 4, 7], 2).is_err());
    }

    #[test]
    fn a_picture_stands_alone_when_its_first_part_does() {
        // A mark, then a part of a picture.
        let h264 = |kind: u8| vec![0, 0, 0, 2, 9, 0xf0, 0, 0, 0, 2, kind, 0x88];
        assert!(picture_stands_alone(VideoCodec::H264, &h264(0x65)));
        assert!(!picture_stands_alone(VideoCodec::H264, &h264(0x41)));
        let hevc = |kind: u8| vec![0, 0, 0, 3, kind << 1, 1, 0x80];
        assert!(picture_stands_alone(VideoCodec::Hevc, &hevc(19)));
        // A keyframe that pictures shown before it may need the past of.
        assert!(!picture_stands_alone(VideoCodec::Hevc, &hevc(21)));
    }
}
