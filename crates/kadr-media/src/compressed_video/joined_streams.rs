//! Several compressed streams in one track: their settings side by side, each stream's
//! under numbers of its own.

use super::CompressedVideoStream;
use super::configuration_record::{read_configuration_record, write_configuration_record};
use super::nal_units::{UnitKind, kind_of_unit, nal_units, push_unit};
use super::notes::recovery_point_note;
use super::parameter_sets::{
    SetNumbers, largest_sequence_number, numbers_of_set, picture_numbers_for, push_renumbered_part,
    with_numbers,
};
use crate::export_formats::VideoCodec;

/// What a set of settings became.
#[derive(Debug, Clone, PartialEq, Eq)]
struct GivenNumber {
    old: u32,
    new: u32,
}

/// The new numbers of one stream's settings.
#[derive(Debug, Clone, Default)]
struct StreamNumbers {
    /// Its own settings, as its header has them: a picture may repeat them.
    own_sets: Vec<Vec<u8>>,
    video: Vec<GivenNumber>,
    sequence: Vec<GivenNumber>,
    picture: Vec<GivenNumber>,
}

fn new_number_in(numbers: &[GivenNumber], old: u32) -> Option<u32> {
    numbers
        .iter()
        .find(|given| given.old == old)
        .map(|given| given.new)
}

/// The settings of one kind already in the track, with their numbers.
#[derive(Debug, Clone, Default)]
struct SharedSets(Vec<(u32, Vec<u8>)>);

impl SharedSets {
    /// The number of a set among `choices`: that of an identical set already there, or
    /// the first free one, under which it is added. `renumbered` gives the set under a
    /// number.
    fn number_for(
        &mut self,
        choices: impl IntoIterator<Item = u32>,
        renumbered: impl Fn(u32) -> Result<Vec<u8>, String>,
    ) -> Result<u32, String> {
        for number in choices {
            let set = renumbered(number)?;
            match self.0.iter().find(|(taken, _)| *taken == number) {
                Some((_, existing)) if *existing == set => return Ok(number),
                Some(_) => {}
                None => {
                    self.0.push((number, set));
                    return Ok(number);
                }
            }
        }
        Err("too many videos with different settings for one file".to_string())
    }
}

/// Streams of the same codec that share one track.
#[derive(Debug, Clone)]
pub struct JoinedStreams {
    codec: VideoCodec,
    video_sets: SharedSets,
    sequence_sets: SharedSets,
    picture_sets: SharedSets,
    streams: Vec<StreamNumbers>,
}

impl JoinedStreams {
    /// A track with no stream yet, for pictures compressed in `codec`.
    pub fn new(codec: VideoCodec) -> Self {
        Self {
            codec,
            video_sets: SharedSets::default(),
            sequence_sets: SharedSets::default(),
            picture_sets: SharedSets::default(),
            streams: Vec::new(),
        }
    }

    /// Adds a stream whose settings are `parameter_sets`; gives its index, by which
    /// [`Self::renumbered_picture`] knows it. Streams with the same settings share them.
    ///
    /// # Errors
    ///
    /// Fails, and adds nothing, when the settings cannot be read, or when no number is
    /// left for them.
    pub fn add_stream(&mut self, parameter_sets: &[Vec<u8>]) -> Result<usize, String> {
        let codec = self.codec;
        let mut joined = self.clone();
        let mut numbers = StreamNumbers {
            own_sets: parameter_sets.to_vec(),
            ..StreamNumbers::default()
        };
        let sets_of_kind = |kind: UnitKind| {
            parameter_sets
                .iter()
                .filter(move |set| kind_of_unit(codec, set) == kind)
                .map(move |set| numbers_of_set(codec, set).map(|numbers| (set, numbers)))
        };
        // Each kind names the one before it.
        for set in sets_of_kind(UnitKind::VideoSettings) {
            let (set, SetNumbers { number: old, .. }) = set?;
            let new =
                joined
                    .video_sets
                    .number_for(0..=largest_sequence_number(codec), |number| {
                        let named = None;
                        with_numbers(codec, set, SetNumbers { number, named })
                    })?;
            numbers.video.push(GivenNumber { old, new });
        }
        for set in sets_of_kind(UnitKind::SequenceSettings) {
            let (set, SetNumbers { number: old, named }) = set?;
            let named = new_name(&numbers.video, named)?;
            let new = joined
                .sequence_sets
                .number_for(0..=largest_sequence_number(codec), |number| {
                    with_numbers(codec, set, SetNumbers { number, named })
                })?;
            numbers.sequence.push(GivenNumber { old, new });
        }
        for set in sets_of_kind(UnitKind::PictureSettings) {
            let (set, SetNumbers { number: old, named }) = set?;
            let named = new_name(&numbers.sequence, named)?;
            let new = joined
                .picture_sets
                .number_for(picture_numbers_for(codec, old), |number| {
                    with_numbers(codec, set, SetNumbers { number, named })
                })?;
            numbers.picture.push(GivenNumber { old, new });
        }
        if numbers.sequence.is_empty() || numbers.picture.is_empty() {
            return Err("the video's settings are not in its header".to_string());
        }
        let index = joined.streams.len();
        joined.streams.push(numbers);
        *self = joined;
        Ok(index)
    }

    /// The settings of all the streams, those that others name first.
    pub fn parameter_sets(&self) -> impl Iterator<Item = &[u8]> {
        [&self.video_sets, &self.sequence_sets, &self.picture_sets]
            .into_iter()
            .flat_map(|sets| &sets.0)
            .map(|(_, set)| set.as_slice())
    }

    /// The header an MP4 file gives a decoder: an `avcC` or `hvcC` record with all the
    /// settings.
    ///
    /// # Errors
    ///
    /// Fails when the settings cannot be read, or are more than a record can hold.
    pub fn configuration_record(&self) -> Result<Vec<u8>, String> {
        let sets: Vec<&[u8]> = self.parameter_sets().collect();
        write_configuration_record(self.codec, &sets)
    }

    /// A picture of stream `stream_index`, as it goes in the shared track: its parts,
    /// naming the new numbers, and what lets a player start there. `data` is as in
    /// [`CompressedPicture::data`](super::CompressedPicture::data), and so is the result.
    ///
    /// # Errors
    ///
    /// Fails when the picture is damaged, uses something Kadr does not copy, or carries
    /// settings its stream's header does not have.
    pub fn renumbered_picture(&self, stream_index: usize, data: &[u8]) -> Result<Vec<u8>, String> {
        let stream = self
            .streams
            .get(stream_index)
            .ok_or("a compressed picture of an unknown video")?;
        let mut renumbered = Vec::with_capacity(data.len() + 64);
        let mut has_parts = false;
        for unit in nal_units(data) {
            let unit = unit?;
            match kind_of_unit(self.codec, unit) {
                UnitKind::PicturePart { .. } => {
                    has_parts = true;
                    push_renumbered_part(&mut renumbered, self.codec, unit, |number| {
                        new_number_in(&stream.picture, number)
                    })?;
                }
                UnitKind::VideoSettings
                | UnitKind::SequenceSettings
                | UnitKind::PictureSettings => {
                    if !stream.own_sets.iter().any(|set| set == unit) {
                        return Err("the video's settings change along the way".to_string());
                    }
                }
                // The other notes name settings, and no player needs them.
                UnitKind::Notes => {
                    if let Some(note) = recovery_point_note(self.codec, unit) {
                        push_unit(&mut renumbered, &note)?;
                    }
                }
                UnitKind::Other => {}
                UnitKind::Unsupported => {
                    return Err("the video's pictures are stored in an unusual way".to_string());
                }
            }
        }
        if !has_parts {
            return Err("a compressed picture is empty".to_string());
        }
        Ok(renumbered)
    }
}

/// The new number of the settings that a set names.
fn new_name(numbers: &[GivenNumber], named: Option<u32>) -> Result<Option<u32>, String> {
    named
        .map(|old| {
            new_number_in(numbers, old)
                .ok_or_else(|| "the video's settings are incomplete".to_string())
        })
        .transpose()
}

impl CompressedVideoStream {
    /// The settings of the pictures written in an MP4 file's header (`avcC` or `hvcC`
    /// record), and how many bytes the length before each unit takes.
    ///
    /// # Errors
    ///
    /// Fails when the record is damaged, or without settings.
    pub fn read_configuration_record(
        codec: VideoCodec,
        record: &[u8],
    ) -> Result<(Vec<Vec<u8>>, usize), String> {
        read_configuration_record(codec, record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h264_sets(sps: &[u8], pps: &[u8]) -> Vec<Vec<u8>> {
        vec![sps.to_vec(), pps.to_vec()]
    }

    /// Two streams' settings, both numbered zero.
    fn first_sets() -> Vec<Vec<u8>> {
        h264_sets(
            &[0x67, 0x64, 0, 0x28, 0xac, 0xd9, 0x40],
            &[0x68, 0xeb, 0xe3],
        )
    }

    fn second_sets() -> Vec<Vec<u8>> {
        h264_sets(
            &[0x67, 0x4d, 0, 0x29, 0x9a, 0x74, 0x0b],
            &[0x68, 0xee, 0x3c],
        )
    }

    /// An H.264 picture of a stream: a mark, a note, then a part naming PPS 0.
    const PICTURE: [u8; 22] = [
        0, 0, 0, 2, 9, 0xf0, 0, 0, 0, 3, 6, 5, 0x80, 0, 0, 0, 5, 0x65, 0x88, 0x84, 0, 0x21,
    ];

    #[test]
    fn streams_with_the_same_settings_share_them() {
        let mut joined = JoinedStreams::new(VideoCodec::H264);
        assert_eq!(joined.add_stream(&first_sets()), Ok(0));
        assert_eq!(joined.add_stream(&second_sets()), Ok(1));
        assert_eq!(joined.add_stream(&first_sets()), Ok(2));
        let sets: Vec<_> = joined.parameter_sets().collect();
        assert_eq!(sets.len(), 4);
        let numbers: Vec<_> = sets
            .iter()
            .map(|set| {
                let numbers = numbers_of_set(VideoCodec::H264, set).unwrap();
                (numbers.number, numbers.named)
            })
            .collect();
        assert_eq!(numbers, [(0, None), (1, None), (0, Some(0)), (15, Some(1))]);
        let renumbered = |stream| joined.renumbered_picture(stream, &PICTURE).unwrap();
        assert_eq!(renumbered(0), renumbered(2));
        assert_ne!(renumbered(0), renumbered(1));
        // The parts alone: as they were, then eight bits longer.
        assert_eq!(renumbered(0).len(), 4 + 5);
        assert_eq!(renumbered(1).len(), 4 + 5 + 1);
    }

    #[test]
    fn a_file_that_holds_copies_can_be_copied_again() {
        let mut joined = JoinedStreams::new(VideoCodec::H264);
        joined.add_stream(&first_sets()).unwrap();
        joined.add_stream(&second_sets()).unwrap();
        let sets_of = |joined: &JoinedStreams| -> Vec<Vec<u8>> {
            joined.parameter_sets().map(<[u8]>::to_vec).collect()
        };
        let sets = sets_of(&joined);
        let picture = joined.renumbered_picture(1, &PICTURE).unwrap();
        // Once more, beside another video, whichever comes first.
        let mut other_sets = first_sets();
        other_sets[0][3] = 0x33;
        for order in [[&sets, &other_sets], [&other_sets, &sets]] {
            let mut again = JoinedStreams::new(VideoCodec::H264);
            for sets in order {
                again.add_stream(sets).unwrap();
            }
            assert_eq!(sets_of(&again).len(), 6);
            let index = order.iter().position(|sets| sets.len() == 4).unwrap();
            assert!(again.renumbered_picture(index, &picture).is_ok());
            assert!(again.renumbered_picture(1 - index, &PICTURE).is_ok());
        }
    }

    #[test]
    fn only_the_notes_that_let_a_player_start_are_kept() {
        let mut joined = JoinedStreams::new(VideoCodec::H264);
        joined.add_stream(&first_sets()).unwrap();
        // A buffering period, which names an SPS, then a recovery point.
        let note = [6, 0, 2, 0x81, 0x10, 6, 1, 0xc4, 0x80];
        let mut data = vec![0, 0, 0, 9];
        data.extend_from_slice(&note);
        data.extend_from_slice(&PICTURE);
        let mut expected = vec![0, 0, 0, 5, 6, 6, 1, 0xc4, 0x80];
        expected.extend(joined.renumbered_picture(0, &PICTURE).unwrap());
        assert_eq!(joined.renumbered_picture(0, &data).unwrap(), expected);
        assert!(joined.renumbered_picture(0, &data[..13]).is_err());
    }

    #[test]
    fn a_stream_that_does_not_fit_leaves_the_others_as_they_were() {
        let mut joined = JoinedStreams::new(VideoCodec::H264);
        let sets_of_level = |level: u8| {
            let mut sets = first_sets();
            sets[0][3] = level;
            sets
        };
        for level in 1..=17 {
            joined.add_stream(&sets_of_level(level)).unwrap();
        }
        let count = joined.parameter_sets().count();
        assert!(joined.add_stream(&sets_of_level(18)).is_err());
        assert_eq!(joined.parameter_sets().count(), count);
        assert_eq!(joined.add_stream(&sets_of_level(3)), Ok(17));
    }

    #[test]
    fn a_picture_may_repeat_its_settings_but_not_change_them() {
        let mut joined = JoinedStreams::new(VideoCodec::H264);
        joined.add_stream(&first_sets()).unwrap();
        let with_settings = |sps: &[u8]| {
            let mut data = u32::try_from(sps.len()).unwrap().to_be_bytes().to_vec();
            data.extend_from_slice(sps);
            data.extend_from_slice(&PICTURE);
            data
        };
        assert_eq!(
            joined.renumbered_picture(0, &with_settings(&first_sets()[0])),
            joined.renumbered_picture(0, &PICTURE)
        );
        assert!(
            joined
                .renumbered_picture(0, &with_settings(&second_sets()[0]))
                .is_err()
        );
        assert!(joined.renumbered_picture(1, &PICTURE).is_err());
        assert!(joined.renumbered_picture(0, &PICTURE[..13]).is_err());
    }

    #[test]
    fn settings_missing_from_the_header_are_refused() {
        let mut joined = JoinedStreams::new(VideoCodec::H264);
        assert!(joined.add_stream(&[]).is_err());
        assert!(joined.add_stream(&first_sets()[..1]).is_err());
        assert!(joined.add_stream(&first_sets()[1..]).is_err());
    }
}
