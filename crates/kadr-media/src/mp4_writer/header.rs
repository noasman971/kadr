//! The header of an MP4 file (the `moov` box): what each track holds, and where its
//! samples are (ISO/IEC 14496-12, -14 for AAC and -15 for H.264 and HEVC).

use std::time::{SystemTime, UNIX_EPOCH};

use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;

use super::boxes::{BoxBuffer, BoxName, saturating_u32};
use super::sample_table::SampleTable;
use crate::audio_buffer::STEREO_CHANNEL_COUNT;
use crate::compressed_video::display_matrix_of;
use crate::export_formats::VideoCodec;

/// Seconds from 1904, where MP4 files count their dates from, to 1970.
const SECONDS_FROM_1904_TO_1970: u64 = 2_082_844_800;
/// "One" in a number whose last 16 bits come after the point.
const ONE_IN_16_16: u32 = 1 << 16;
/// "Undetermined", as a track's language.
const UNDETERMINED_LANGUAGE: u16 = 0x55c4;
/// A track that is played, and is part of the film.
const TRACK_IS_PLAYED: u32 = 3;
/// 72 dots per inch, which every file says and no player reads.
const DOTS_PER_INCH_IN_16_16: u32 = 72 << 16;
/// Bytes left for the name of the encoder, which is not said.
const ENCODER_NAME_SIZE: usize = 32;
/// Colours without transparency.
const PICTURE_DEPTH: u16 = 0x18;
/// BT.709, in the standard's numbers for the primaries, the curve and the matrix.
const BT709: u16 = 1;

/// The sound is AAC (MPEG-4 Audio), and the stream is sound.
const MPEG4_AUDIO: u8 = 0x40;
const AUDIO_STREAM: u8 = 0x15;
/// The names of the parts of an elementary stream's description.
const STREAM_DESCRIPTION: u8 = 3;
const DECODER_DESCRIPTION: u8 = 4;
const DECODER_SETTINGS: u8 = 5;
const SYNCHRONISATION_DESCRIPTION: u8 = 6;
/// How samples are timed in an MP4 file: by the file.
const TIMED_BY_THE_FILE: u8 = 2;

/// How the pictures of a file are described to a decoder and to a player: 8-bit YUV 4:2:0
/// in BT.709, limited range, with square pixels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PictureTrack<'track> {
    /// Size of the pictures as they are stored.
    pub(crate) stored_size: PictureSize,
    /// How they are turned to be upright.
    pub(crate) orientation: PictureOrientation,
    /// The settings they are decoded with: an `avcC` or `hvcC` record.
    pub(crate) configuration_record: &'track [u8],
}

/// How the sound of a file, stereo AAC, is described.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SoundTrack<'track> {
    /// The settings it is decoded with (an *audio specific config*).
    pub(crate) decoder_settings: &'track [u8],
    /// Samples per channel the encoder puts before the sound: players skip them.
    pub(crate) priming_samples: u64,
}

/// When a track is played, in units of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TrackTimes {
    pub(super) units_per_second: u32,
    /// How long its samples last.
    pub(super) duration: u64,
    /// How much of its start is only there to decode the rest.
    pub(super) skipped_at_the_start: u64,
    /// How long it is played.
    pub(super) played: u64,
}

/// The track of the pictures or of the sound: its samples, their times, their description.
pub(super) struct WrittenTrack<'track, Description> {
    pub(super) samples: &'track SampleTable,
    pub(super) times: TrackTimes,
    pub(super) description: Description,
}

/// The header of a file made of `pictures`, compressed in `codec`, and of `sound`, if any.
/// The film counts time as the pictures do.
pub(super) fn header(
    codec: VideoCodec,
    pictures: &WrittenTrack<'_, PictureTrack<'_>>,
    sound: Option<&WrittenTrack<'_, SoundTrack<'_>>>,
    written_at: SystemTime,
) -> Vec<u8> {
    let film = Film {
        units_per_second: pictures.times.units_per_second,
        written_at: seconds_since_1904(written_at),
    };
    let sound_duration = sound.map(|sound| film.units_of(&sound.times));
    let duration = film
        .units_of(&pictures.times)
        .max(sound_duration.unwrap_or(0));
    let mut boxes = BoxBuffer::default();
    boxes.add(*b"moov", |movie| {
        film.write_movie_header(movie, duration, if sound.is_some() { 3 } else { 2 });
        film.write_picture_track(movie, codec, pictures);
        if let Some(sound) = sound {
            film.write_sound_track(movie, sound);
        }
    });
    boxes.into_bytes()
}

/// The moment `time`, as MP4 files count it. The four bytes it is written in last until
/// 2040; dates past it say so.
fn seconds_since_1904(time: SystemTime) -> u32 {
    let since_1970 = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    saturating_u32(since_1970 + SECONDS_FROM_1904_TO_1970)
}

/// What a track header says that depends on the kind of track.
struct TrackHeader {
    number: u32,
    volume: u16,
    matrix: [i32; 9],
    size: PictureSize,
}

/// What a media box says that depends on the kind of track.
struct MediaKind {
    handler: BoxName,
    handler_name: &'static [u8],
    header_name: BoxName,
    header_flags: u32,
    header_size: usize,
}

/// What all the boxes of a file share.
struct Film {
    units_per_second: u32,
    written_at: u32,
}

impl Film {
    /// How long a track is played, in the film's units.
    fn units_of(&self, times: &TrackTimes) -> u64 {
        let units = u128::from(times.played) * u128::from(self.units_per_second)
            / u128::from(times.units_per_second.max(1));
        u64::try_from(units).unwrap_or(u64::MAX)
    }

    /// When the file was written, twice: created, then changed.
    fn write_dates(&self, boxes: &mut BoxBuffer, is_wide: bool) {
        boxes.time(u64::from(self.written_at), is_wide);
        boxes.time(u64::from(self.written_at), is_wide);
    }

    fn write_movie_header(&self, movie: &mut BoxBuffer, duration: u64, next_track: u32) {
        let is_wide = needs_eight_bytes(duration);
        movie.add_versioned(*b"mvhd", u8::from(is_wide), 0, |header| {
            self.write_dates(header, is_wide);
            header.u32(self.units_per_second);
            header.time(duration, is_wide);
            // Played at its own speed, at full volume.
            header.u32(ONE_IN_16_16);
            header.u16(1 << 8);
            header.zeros(10);
            write_matrix(header, display_matrix_of(PictureOrientation::UPRIGHT));
            header.zeros(24);
            header.u32(next_track);
        });
    }

    fn write_picture_track(
        &self,
        movie: &mut BoxBuffer,
        codec: VideoCodec,
        track: &WrittenTrack<'_, PictureTrack<'_>>,
    ) {
        let PictureTrack {
            stored_size,
            orientation,
            ..
        } = track.description;
        let header = TrackHeader {
            number: 1,
            volume: 0,
            matrix: display_matrix_of(orientation),
            size: stored_size,
        };
        let kind = MediaKind {
            handler: *b"vide",
            handler_name: b"VideoHandler\0",
            header_name: *b"vmhd",
            header_flags: 1,
            header_size: 8,
        };
        self.write_track(movie, &header, &kind, track, |samples| {
            write_picture_description(samples, codec, track);
        });
    }

    fn write_sound_track(&self, movie: &mut BoxBuffer, track: &WrittenTrack<'_, SoundTrack<'_>>) {
        let header = TrackHeader {
            number: 2,
            volume: 1 << 8,
            matrix: display_matrix_of(PictureOrientation::UPRIGHT),
            size: PictureSize {
                width_in_pixels: 0,
                height_in_pixels: 0,
            },
        };
        let kind = MediaKind {
            handler: *b"soun",
            handler_name: b"SoundHandler\0",
            header_name: *b"smhd",
            header_flags: 0,
            header_size: 4,
        };
        self.write_track(movie, &header, &kind, track, |samples| {
            write_sound_description(samples, track);
        });
    }

    fn write_track<Description>(
        &self,
        movie: &mut BoxBuffer,
        header: &TrackHeader,
        kind: &MediaKind,
        track: &WrittenTrack<'_, Description>,
        write_description: impl FnOnce(&mut BoxBuffer),
    ) {
        let played = self.units_of(&track.times);
        movie.add(*b"trak", |boxes| {
            self.write_track_header(boxes, header, played);
            boxes.add(*b"edts", |edits| {
                write_edit(edits, played, track.times.skipped_at_the_start);
            });
            boxes.add(*b"mdia", |media| {
                self.write_media_header(media, &track.times);
                write_handler(media, kind);
                media.add(*b"minf", |information| {
                    information.add_versioned(kind.header_name, 0, kind.header_flags, |header| {
                        header.zeros(kind.header_size);
                    });
                    write_data_reference(information);
                    information.add(*b"stbl", |samples| {
                        samples.add_list(*b"stsd", 1, write_description);
                        track.samples.write_lists(samples);
                    });
                });
            });
        });
    }

    fn write_track_header(&self, track: &mut BoxBuffer, header: &TrackHeader, played: u64) {
        let is_wide = needs_eight_bytes(played);
        track.add_versioned(*b"tkhd", u8::from(is_wide), TRACK_IS_PLAYED, |boxes| {
            self.write_dates(boxes, is_wide);
            boxes.u32(header.number);
            boxes.zeros(4);
            boxes.time(played, is_wide);
            boxes.zeros(12);
            boxes.u16(header.volume);
            boxes.zeros(2);
            write_matrix(boxes, header.matrix);
            for side in [header.size.width_in_pixels, header.size.height_in_pixels] {
                boxes.u32(side.saturating_mul(ONE_IN_16_16));
            }
        });
    }

    fn write_media_header(&self, media: &mut BoxBuffer, times: &TrackTimes) {
        let is_wide = needs_eight_bytes(times.duration);
        media.add_versioned(*b"mdhd", u8::from(is_wide), 0, |header| {
            self.write_dates(header, is_wide);
            header.u32(times.units_per_second);
            header.time(times.duration, is_wide);
            header.u16(UNDETERMINED_LANGUAGE);
            header.zeros(2);
        });
    }
}

fn needs_eight_bytes(units: u64) -> bool {
    units > u64::from(u32::MAX)
}

fn write_matrix(boxes: &mut BoxBuffer, matrix: [i32; 9]) {
    for number in matrix {
        boxes.bytes(&number.to_be_bytes());
    }
}

/// The edit list: the track is played from the start of the film, without its first
/// `skipped` units.
fn write_edit(edits: &mut BoxBuffer, played: u64, skipped: u64) {
    let is_wide = needs_eight_bytes(played) || skipped > i32::MAX as u64;
    edits.add_versioned(*b"elst", u8::from(is_wide), 0, |list| {
        list.u32(1);
        list.time(played, is_wide);
        list.time(skipped, is_wide);
        // At its own speed.
        list.u32(ONE_IN_16_16);
    });
}

fn write_handler(media: &mut BoxBuffer, kind: &MediaKind) {
    media.add_versioned(*b"hdlr", 0, 0, |handler| {
        handler.zeros(4);
        handler.bytes(&kind.handler);
        handler.zeros(12);
        handler.bytes(kind.handler_name);
    });
}

/// Says that the samples are in this very file.
fn write_data_reference(information: &mut BoxBuffer) {
    information.add(*b"dinf", |data| {
        data.add_list(*b"dref", 1, |references| {
            references.add_versioned(*b"url ", 0, 1, |_| {});
        });
    });
}

fn write_picture_description(
    samples: &mut BoxBuffer,
    codec: VideoCodec,
    track: &WrittenTrack<'_, PictureTrack<'_>>,
) {
    let PictureTrack {
        stored_size,
        configuration_record,
        ..
    } = track.description;
    // Both say that all the settings are in the header, which Apple's players need.
    let (name, record_name) = match codec {
        VideoCodec::H264 => (*b"avc1", *b"avcC"),
        VideoCodec::Hevc => (*b"hvc1", *b"hvcC"),
    };
    samples.add(name, |description| {
        write_description_start(description);
        description.zeros(16);
        for side in [stored_size.width_in_pixels, stored_size.height_in_pixels] {
            description.u16(u16::try_from(side).unwrap_or(u16::MAX));
        }
        description.u32(DOTS_PER_INCH_IN_16_16);
        description.u32(DOTS_PER_INCH_IN_16_16);
        description.zeros(4);
        // One picture per sample.
        description.u16(1);
        description.zeros(ENCODER_NAME_SIZE);
        description.u16(PICTURE_DEPTH);
        description.u16(u16::MAX);
        description.add(record_name, |record| record.bytes(configuration_record));
        description.add(*b"colr", |colours| {
            colours.bytes(b"nclx");
            for _ in 0..3 {
                colours.u16(BT709);
            }
            // Limited range.
            colours.zeros(1);
        });
        description.add(*b"pasp", |pixels| {
            pixels.u32(1);
            pixels.u32(1);
        });
        description.add(*b"btrt", |rates| {
            let bit_rate = average_bit_rate(track.samples, &track.times);
            rates.zeros(4);
            rates.u32(bit_rate);
            rates.u32(bit_rate);
        });
    });
}

/// What the description of any track starts with.
fn write_description_start(description: &mut BoxBuffer) {
    description.zeros(6);
    // The samples are at the first place `dref` lists.
    description.u16(1);
}

/// Bits per second of a track, as long as it is played.
fn average_bit_rate(samples: &SampleTable, times: &TrackTimes) -> u32 {
    let bits = u128::from(samples.total_size()) * 8 * u128::from(times.units_per_second);
    let bits_per_second = bits.checked_div(u128::from(times.played)).unwrap_or(0);
    u32::try_from(bits_per_second).unwrap_or(u32::MAX)
}

fn write_sound_description(samples: &mut BoxBuffer, track: &WrittenTrack<'_, SoundTrack<'_>>) {
    let bit_rate = average_bit_rate(track.samples, &track.times);
    samples.add(*b"mp4a", |description| {
        write_description_start(description);
        description.zeros(8);
        description.u16(STEREO_CHANNEL_COUNT as u16);
        // Bits per sample, as every file says.
        description.u16(16);
        description.zeros(4);
        // A rate that does not fit here is only in the decoder's settings.
        let sample_rate = u16::try_from(track.times.units_per_second).unwrap_or(0);
        description.u32(u32::from(sample_rate) << 16);
        description.add_versioned(*b"esds", 0, 0, |stream| {
            stream.bytes(&stream_description(
                track.description.decoder_settings,
                bit_rate,
            ));
        });
    });
}

/// The description of the sound for its decoder (ISO/IEC 14496-1, 7.2.6).
fn stream_description(decoder_settings: &[u8], bit_rate: u32) -> Vec<u8> {
    let mut decoder = vec![MPEG4_AUDIO, AUDIO_STREAM, 0, 0, 0];
    // The most, then the average.
    decoder.extend_from_slice(&bit_rate.to_be_bytes());
    decoder.extend_from_slice(&bit_rate.to_be_bytes());
    decoder.extend(described(DECODER_SETTINGS, decoder_settings));
    // The stream's number, which only matters outside an MP4 file, and no option.
    let mut stream = vec![0, 0, 0];
    stream.extend(described(DECODER_DESCRIPTION, &decoder));
    stream.extend(described(SYNCHRONISATION_DESCRIPTION, &[TIMED_BY_THE_FILE]));
    described(STREAM_DESCRIPTION, &stream)
}

/// `content` after its name and its length, written in four bytes of seven bits.
fn described(name: u8, content: &[u8]) -> Vec<u8> {
    let length = content.len();
    let mut description = vec![name];
    for shift in [21, 14, 7] {
        description.push((length >> shift) as u8 & 0x7f | 0x80);
    }
    description.push(length as u8 & 0x7f);
    description.extend_from_slice(content);
    description
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn dates_are_counted_from_1904() {
        // 2026-12-25 at 00:00.
        let time = UNIX_EPOCH + Duration::from_secs(1_798_156_800);
        assert_eq!(seconds_since_1904(time), 3_881_001_600);
        assert_eq!(seconds_since_1904(UNIX_EPOCH), 2_082_844_800);
        let far = UNIX_EPOCH + Duration::from_secs(1 << 33);
        assert_eq!(seconds_since_1904(far), u32::MAX);
    }

    #[test]
    fn the_sound_is_described_as_in_other_files() {
        // AAC Low Complexity, 48 kHz, stereo.
        let description = stream_description(&[0x11, 0x90], 192_000);
        let expected = [
            3, 0x80, 0x80, 0x80, 34, 0, 0, 0, // the stream
            4, 0x80, 0x80, 0x80, 20, 0x40, 0x15, 0, 0, 0, // the decoder
            0, 2, 0xee, 0, 0, 2, 0xee, 0, // its bit rates
            5, 0x80, 0x80, 0x80, 2, 0x11, 0x90, // its settings
            6, 0x80, 0x80, 0x80, 1, 2,
        ];
        assert_eq!(description, expected);
    }

    #[test]
    fn a_long_film_has_its_times_in_eight_bytes() {
        let samples = SampleTable::default();
        let track = |played: u64| WrittenTrack {
            samples: &samples,
            times: TrackTimes {
                units_per_second: 90_000,
                duration: played,
                skipped_at_the_start: 0,
                played,
            },
            description: PictureTrack {
                stored_size: PictureSize {
                    width_in_pixels: 16,
                    height_in_pixels: 16,
                },
                orientation: PictureOrientation::UPRIGHT,
                configuration_record: &[],
            },
        };
        let header_of = |played| header(VideoCodec::H264, &track(played), None, UNIX_EPOCH);
        // Four times (mvhd, tkhd, elst, mdhd) and their dates, four bytes longer each.
        let short = header_of(u64::from(u32::MAX)).len();
        assert_eq!(
            header_of(1 << 32).len(),
            short + 4 * 3 + 4 * 3 + 4 * 2 + 4 * 3
        );
    }
}
