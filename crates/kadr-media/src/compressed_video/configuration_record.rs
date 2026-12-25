//! The record that holds a stream's settings in an MP4 file's header: `avcC` for H.264,
//! `hvcC` for HEVC (ISO/IEC 14496-15).

use super::bits::unescaped;
use super::nal_units::{LENGTH_SIZE, UnitKind, kind_of_unit};
use crate::export_formats::VideoCodec;

/// The version of both records.
const RECORD_VERSION: u8 = 1;
/// The profiles of H.264 whose record says no more after the settings.
const H264_PLAIN_PROFILES: [u8; 3] = [66, 77, 88];

/// Bytes of an `hvcC` record before its lists of settings.
const HEVC_FIXED_BYTES: usize = 22;
/// Where an HEVC SPS holds its profile, its tier and its level, and how many bytes.
const HEVC_PROFILE_START: usize = 3;
const HEVC_PROFILE_BYTES: usize = 12;

fn damaged() -> String {
    "the video's header is damaged".to_string()
}

/// Reads the bytes of a record in order.
struct RecordReader<'record>(&'record [u8]);

impl<'record> RecordReader<'record> {
    fn take(&mut self, count: usize) -> Result<&'record [u8], String> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or_else(damaged)?;
        self.0 = rest;
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn two_byte_number(&mut self) -> Result<usize, String> {
        let bytes = self.take(2)?;
        Ok(usize::from(bytes[0]) << 8 | usize::from(bytes[1]))
    }

    /// `count` sets of settings, each after its length.
    fn sets(&mut self, count: usize, sets: &mut Vec<Vec<u8>>) -> Result<(), String> {
        for _ in 0..count {
            let length = self.two_byte_number()?;
            sets.push(self.take(length)?.to_vec());
        }
        Ok(())
    }
}

/// The settings in `record`, and how many bytes the length before each unit of a picture
/// takes.
pub(super) fn read_configuration_record(
    codec: VideoCodec,
    record: &[u8],
) -> Result<(Vec<Vec<u8>>, usize), String> {
    let mut reader = RecordReader(record);
    let mut sets = Vec::new();
    let length_size;
    match codec {
        VideoCodec::H264 => {
            let fixed = reader.take(5)?;
            if fixed[0] != RECORD_VERSION {
                return Err(damaged());
            }
            length_size = usize::from(fixed[4] & 3) + 1;
            let sequence_set_count = usize::from(reader.byte()? & 0x1f);
            reader.sets(sequence_set_count, &mut sets)?;
            let picture_set_count = usize::from(reader.byte()?);
            reader.sets(picture_set_count, &mut sets)?;
        }
        VideoCodec::Hevc => {
            let fixed = reader.take(HEVC_FIXED_BYTES)?;
            length_size = usize::from(fixed[21] & 3) + 1;
            for _ in 0..reader.byte()? {
                reader.byte()?;
                let count = reader.two_byte_number()?;
                reader.sets(count, &mut sets)?;
            }
            // Notes may be there too.
            sets.retain(|set| {
                matches!(
                    kind_of_unit(codec, set),
                    UnitKind::VideoSettings
                        | UnitKind::SequenceSettings
                        | UnitKind::PictureSettings
                )
            });
        }
    }
    if sets.is_empty() {
        return Err("the video's settings are not in its header".to_string());
    }
    Ok((sets, length_size))
}

/// The record of a track with `sets`, whose units follow lengths of four bytes.
pub(super) fn write_configuration_record(
    codec: VideoCodec,
    sets: &[&[u8]],
) -> Result<Vec<u8>, String> {
    let of_kind = |kind: UnitKind| -> Vec<&[u8]> {
        sets.iter()
            .copied()
            .filter(|set| kind_of_unit(codec, set) == kind)
            .collect()
    };
    let sequence_sets = of_kind(UnitKind::SequenceSettings);
    let picture_sets = of_kind(UnitKind::PictureSettings);
    match codec {
        VideoCodec::H264 => write_h264_record(&sequence_sets, &picture_sets),
        VideoCodec::Hevc => write_hevc_record(
            &of_kind(UnitKind::VideoSettings),
            &sequence_sets,
            &picture_sets,
        ),
    }
}

fn push_sets(record: &mut Vec<u8>, sets: &[&[u8]]) -> Result<(), String> {
    for set in sets {
        let length = u16::try_from(set.len()).map_err(|_| damaged())?;
        record.extend_from_slice(&length.to_be_bytes());
        record.extend_from_slice(set);
    }
    Ok(())
}

/// What the pictures ask of a decoder: the most that one of the streams asks.
fn write_h264_record(sequence_sets: &[&[u8]], picture_sets: &[&[u8]]) -> Result<Vec<u8>, String> {
    let (mut profile, mut constraints, mut level) = (0, u8::MAX, 0);
    for set in sequence_sets {
        let [_, set_profile, set_constraints, set_level, ..] = set else {
            return Err(damaged());
        };
        profile = profile.max(*set_profile);
        constraints &= set_constraints;
        level = level.max(*set_level);
    }
    let sequence_set_count = u8::try_from(sequence_sets.len())
        .ok()
        .filter(|count| (1..=31).contains(count))
        .ok_or_else(damaged)?;
    let picture_set_count = u8::try_from(picture_sets.len()).map_err(|_| damaged())?;
    let mut record = vec![
        RECORD_VERSION,
        profile,
        constraints,
        level,
        0xfc | (LENGTH_SIZE as u8 - 1),
        0xe0 | sequence_set_count,
    ];
    push_sets(&mut record, sequence_sets)?;
    record.push(picture_set_count);
    push_sets(&mut record, picture_sets)?;
    if !H264_PLAIN_PROFILES.contains(&profile) {
        // 4:2:0, 8 bits for the brightness and the colours, no more settings.
        record.extend_from_slice(&[0xfc | 1, 0xf8, 0xf8, 0]);
    }
    Ok(record)
}

fn write_hevc_record(
    video_sets: &[&[u8]],
    sequence_sets: &[&[u8]],
    picture_sets: &[&[u8]],
) -> Result<Vec<u8>, String> {
    let mut profile: Option<[u8; HEVC_PROFILE_BYTES]> = None;
    let mut temporal_layer_count = 1;
    let mut are_layers_nested = true;
    for set in sequence_sets {
        let set = unescaped(set);
        let layers = *set.get(2).ok_or_else(damaged)?;
        temporal_layer_count = temporal_layer_count.max((layers >> 1 & 7) + 1);
        are_layers_nested &= layers & 1 == 1;
        let set_profile = set
            .get(HEVC_PROFILE_START..)
            .and_then(<[u8]>::first_chunk::<HEVC_PROFILE_BYTES>)
            .ok_or_else(damaged)?;
        profile = Some(profile.map_or(*set_profile, |profile| {
            most_demanding_profile(profile, *set_profile)
        }));
    }
    let profile = profile.ok_or_else(damaged)?;
    let mut record = vec![RECORD_VERSION];
    record.extend_from_slice(&profile);
    record.extend_from_slice(&[
        // Nothing said on the parts a picture is split into, nor on parallel decoding.
        0xf0,
        0,
        0xfc,
        // 4:2:0, 8 bits for the brightness and the colours.
        0xfc | 1,
        0xf8,
        0xf8,
        // The frame rate is not said.
        0,
        0,
        temporal_layer_count << 3 | u8::from(are_layers_nested) << 2 | (LENGTH_SIZE as u8 - 1),
    ]);
    let lists = [(32, video_sets), (33, sequence_sets), (34, picture_sets)];
    record.push(lists.len() as u8);
    for (unit_type, sets) in lists {
        // All the settings of that kind are here, none among the pictures.
        record.push(0x80 | unit_type);
        let count = u16::try_from(sets.len()).map_err(|_| damaged())?;
        record.extend_from_slice(&count.to_be_bytes());
        push_sets(&mut record, sets)?;
    }
    Ok(record)
}

/// The profile, tier and level a decoder needs for both `first` and `second`: the highest
/// tier and level, and only what both promise.
fn most_demanding_profile(
    first: [u8; HEVC_PROFILE_BYTES],
    second: [u8; HEVC_PROFILE_BYTES],
) -> [u8; HEVC_PROFILE_BYTES] {
    let mut combined = first;
    // The tier (one bit) and the number of the profile (five).
    combined[0] = first[0] & 0xc0 | (first[0] & 0x3f).max(second[0] & 0x3f);
    for index in 1..HEVC_PROFILE_BYTES - 1 {
        combined[index] = first[index] & second[index];
    }
    let level = HEVC_PROFILE_BYTES - 1;
    combined[level] = first[level].max(second[level]);
    combined
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_h264_record_says_the_most_a_stream_asks() {
        let sets: [&[u8]; 4] = [
            &[0x67, 77, 0b0100_0000, 41, 1],
            &[0x67, 100, 0, 40, 2, 3],
            &[0x68, 4],
            &[0x68, 5],
        ];
        let record = write_configuration_record(VideoCodec::H264, &sets).unwrap();
        assert_eq!(record[..6], [1, 100, 0, 41, 0xff, 0xe2]);
        assert_eq!(record[record.len() - 4..], [0xfd, 0xf8, 0xf8, 0]);
        let (read_sets, length_size) =
            read_configuration_record(VideoCodec::H264, &record).unwrap();
        assert_eq!(read_sets, sets);
        assert_eq!(length_size, 4);
        assert!(read_configuration_record(VideoCodec::H264, &record[..12]).is_err());
    }

    #[test]
    fn an_hevc_record_says_the_most_a_stream_asks() {
        // Main profile, main tier, level 4; then level 5.1 in the high tier.
        let first = [
            0x42, 1, 1, 0x01, 0x60, 0, 0, 3, 0, 0x90, 0, 0, 3, 0, 0, 3, 0, 120, 1,
        ];
        let second = [
            0x42, 1, 1, 0x21, 0x60, 0, 0, 3, 0, 0x90, 0, 0, 3, 0, 0, 3, 0, 153, 1,
        ];
        let sets: [&[u8]; 4] = [&[0x40, 1, 7], &first, &second, &[0x44, 1, 9]];
        let record = write_configuration_record(VideoCodec::Hevc, &sets).unwrap();
        assert_eq!(record[..3], [1, 0x21, 0x60]);
        assert_eq!(record[12], 153);
        let (read_sets, length_size) =
            read_configuration_record(VideoCodec::Hevc, &record).unwrap();
        assert_eq!(read_sets, sets);
        assert_eq!(length_size, 4);
    }

    #[test]
    fn a_record_without_settings_is_refused() {
        assert!(
            read_configuration_record(VideoCodec::H264, &[1, 100, 0, 40, 0xff, 0xe0, 0]).is_err()
        );
        assert!(read_configuration_record(VideoCodec::H264, &[]).is_err());
        assert!(write_configuration_record(VideoCodec::H264, &[]).is_err());
        assert!(write_configuration_record(VideoCodec::Hevc, &[]).is_err());
    }
}
