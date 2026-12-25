//! Writing an MP4 file, in Rust alone: one track of pictures already compressed (H.264 or
//! HEVC), one of sound (AAC), decision record 0160.
//!
//! Exports whose pictures are partly copied from videos need it on Android, whose own
//! writer (`AMediaMuxer`) refuses settings of several profiles or levels in one track,
//! takes no decoding times, and stops the app on a time before zero on Android 9 and 10.
//! FFmpeg does the same on the computer, where this writer is tested with it.
//!
//! The file is written as the samples come: `ftyp`, then the samples (`mdat`), then the
//! header that says where they are (`moov`), once they are all known. An hour of 4K needs
//! no more memory than a minute: half a second of samples of each track, and a few
//! bytes for each of the samples written. Every program that opens a file reads its
//! header at the end; only a player that receives the file little by little has to wait
//! for all of it.
//!
//! Until [`Mp4Writer::finish`], the file cannot be read. A writer that is dropped leaves it
//! so, for whoever asked for it to delete.
//!
//! ```text
//! picture times:  first picture decoded ─ ─ ─ 0 ───────────────────── last one shown, plus
//!                 (before zero when pictures   (the edit list          one frame
//!                 are out of order)             starts here)
//! ```

mod boxes;
mod header;
mod sample_table;

use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::time::SystemTime;

pub(crate) use header::{PictureTrack, SoundTrack};

use self::boxes::{BOX_HEADER_SIZE, BoxBuffer};
use self::header::{TrackTimes, WrittenTrack, header};
use self::sample_table::SampleTable;
use crate::compressed_video::TrackClock;
use crate::export_formats::VideoCodec;

/// Samples per channel in an AAC frame.
const SAMPLES_PER_AAC_FRAME: u32 = 1_024;
/// Pictures and sound take turns in the file this many times a second, so that a player
/// reads them together.
const TURNS_PER_SECOND: u32 = 2;
/// The most bytes kept before they are written, whatever they last: pictures of a very
/// high bit rate.
const LARGEST_TURN_IN_BYTES: usize = 8 << 20;

/// An MP4 file being written.
#[derive(Debug)]
pub(crate) struct Mp4Writer {
    file: File,
    codec: VideoCodec,
    clock: TrackClock,
    sample_rate_in_hertz: u32,
    /// Where the box of the samples starts, after a spare one it may need the place of.
    samples_start: u64,
    /// Where the next bytes go.
    position: u64,
    pictures: TrackInProgress,
    sound: TrackInProgress,
    /// When the first picture is decoded: zero, or before.
    first_decoded_at: i64,
    last_decoded_at: Option<i64>,
    /// When the last picture shown stops being shown.
    pictures_end: i64,
}

/// One track: what is in the file, and the samples waiting to go there together.
#[derive(Debug, Default)]
struct TrackInProgress {
    samples: SampleTable,
    waiting_bytes: Vec<u8>,
    waiting_count: u32,
    /// How long they last.
    waiting_units: u64,
}

impl TrackInProgress {
    /// Adds a sample that lasts `units`, once what waits is written.
    fn add(
        &mut self,
        data: &[u8],
        wait_before_shown: u32,
        is_keyframe: bool,
    ) -> Result<(), String> {
        let size = u32::try_from(data.len())
            .map_err(|_| "a compressed sample is too large".to_string())?;
        self.samples
            .add_sample(size, wait_before_shown, is_keyframe);
        self.waiting_bytes.extend_from_slice(data);
        self.waiting_count += 1;
        Ok(())
    }

    /// Says how long the last sample added lasts.
    fn end_sample_after(&mut self, units: u32) {
        self.samples.add_decoding_step(units);
        self.waiting_units += u64::from(units);
    }

    /// Whether the samples waiting are worth a place of their own in the file, in a track
    /// that counts `units_per_second`.
    fn has_a_turn_ready(&self, units_per_second: u32) -> bool {
        self.waiting_units >= u64::from(units_per_second / TURNS_PER_SECOND)
            || self.waiting_bytes.len() >= LARGEST_TURN_IN_BYTES
    }

    /// Writes the samples waiting at `position`, where `file` is, and moves it.
    fn write_waiting(&mut self, file: &mut File, position: &mut u64) -> Result<(), String> {
        if self.waiting_count == 0 {
            return Ok(());
        }
        file.write_all(&self.waiting_bytes)
            .map_err(writing_failure)?;
        self.samples.add_chunk(*position, self.waiting_count);
        *position += self.waiting_bytes.len() as u64;
        self.waiting_bytes.clear();
        self.waiting_count = 0;
        self.waiting_units = 0;
        Ok(())
    }
}

impl Mp4Writer {
    /// Creates (or empties) `path`, for pictures compressed in `codec`, timed by `clock`,
    /// and sound at `sample_rate_in_hertz`.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be created.
    pub(crate) fn create(
        path: &Path,
        codec: VideoCodec,
        clock: TrackClock,
        sample_rate_in_hertz: u32,
    ) -> Result<Self, String> {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
            .map_err(|error| format!("creating the file failed: {error}"))?;
        let mut start = BoxBuffer::default();
        start.add(*b"ftyp", |file_type| {
            file_type.bytes(b"isom");
            file_type.u32(0x200);
            for brand in brands_of(codec) {
                file_type.bytes(brand.as_slice());
            }
        });
        start.add(*b"free", |_| {});
        let mut start = start.into_bytes();
        let samples_start = start.len() as u64;
        // A length of zero, "up to the end of the file", until it is known.
        start.extend_from_slice(&[0; 4]);
        start.extend_from_slice(b"mdat");
        file.write_all(&start).map_err(writing_failure)?;
        Ok(Self {
            file,
            codec,
            clock,
            sample_rate_in_hertz,
            samples_start,
            position: start.len() as u64,
            pictures: TrackInProgress::default(),
            sound: TrackInProgress::default(),
            first_decoded_at: 0,
            last_decoded_at: None,
            pictures_end: 0,
        })
    }

    /// Adds a picture: its units, each after its length. They come in the order they are
    /// decoded in, at times that grow and may start before zero.
    ///
    /// # Errors
    ///
    /// Fails when the times do not follow each other, or when the file cannot be written.
    pub(crate) fn write_picture(
        &mut self,
        data: &[u8],
        decoded_at: i64,
        shown_at: i64,
        is_keyframe: bool,
    ) -> Result<(), String> {
        let decoded_at = match self.last_decoded_at {
            // The track starts at zero at the latest.
            None => {
                self.first_decoded_at = decoded_at.min(0);
                self.first_decoded_at
            }
            Some(last) => {
                let step = units_between(last, decoded_at)
                    .filter(|step| *step > 0)
                    .ok_or("the pictures are not in the order they are decoded in")?;
                self.pictures.end_sample_after(step);
                decoded_at
            }
        };
        let wait_before_shown =
            units_between(decoded_at, shown_at).ok_or("a picture is shown before it is decoded")?;
        if self
            .pictures
            .has_a_turn_ready(self.clock.units_per_second())
        {
            self.pictures
                .write_waiting(&mut self.file, &mut self.position)?;
        }
        self.pictures.add(data, wait_before_shown, is_keyframe)?;
        self.last_decoded_at = Some(decoded_at);
        self.pictures_end = self
            .pictures_end
            .max(shown_at.saturating_add(self.clock.units_per_frame()));
        Ok(())
    }

    /// Adds the next frame of the sound, those that only prime the decoder included.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be written.
    pub(crate) fn write_sound_frame(&mut self, data: &[u8]) -> Result<(), String> {
        if self.sound.has_a_turn_ready(self.sample_rate_in_hertz) {
            self.sound
                .write_waiting(&mut self.file, &mut self.position)?;
        }
        self.sound.add(data, 0, true)?;
        self.sound.end_sample_after(SAMPLES_PER_AAC_FRAME);
        Ok(())
    }

    /// When the last picture shown stops being shown, in units of the track.
    pub(crate) fn pictures_end(&self) -> i64 {
        self.pictures_end
    }

    /// Writes the end of the file, which describes its tracks. The last picture lasts one
    /// frame. A file without a single frame of sound has no track for it.
    ///
    /// # Errors
    ///
    /// Fails when there is no picture, or when the file cannot be written.
    pub(crate) fn finish(
        mut self,
        pictures: PictureTrack<'_>,
        sound: SoundTrack<'_>,
    ) -> Result<(), String> {
        if self.pictures.samples.sample_count() == 0 {
            return Err("the file has no picture".to_string());
        }
        self.pictures
            .end_sample_after(u32::try_from(self.clock.units_per_frame()).unwrap_or(u32::MAX));
        for track in [&mut self.pictures, &mut self.sound] {
            track.write_waiting(&mut self.file, &mut self.position)?;
        }
        let samples_end = self.position;
        let picture_track = WrittenTrack {
            samples: &self.pictures.samples,
            times: self.picture_times(),
            description: pictures,
        };
        let sound_track = (self.sound.samples.sample_count() > 0).then(|| WrittenTrack {
            samples: &self.sound.samples,
            times: self.sound_times(sound.priming_samples),
            description: sound,
        });
        let header = header(
            self.codec,
            &picture_track,
            sound_track.as_ref(),
            SystemTime::now(),
        );
        self.file.write_all(&header).map_err(writing_failure)?;
        self.write_length_of_samples(samples_end)
    }

    fn picture_times(&self) -> TrackTimes {
        let played = u64::try_from(self.pictures_end).unwrap_or(0);
        TrackTimes {
            units_per_second: self.clock.units_per_second(),
            // As FFmpeg writes it: how long they are shown, whenever they are decoded.
            duration: played,
            skipped_at_the_start: self.first_decoded_at.unsigned_abs(),
            played,
        }
    }

    fn sound_times(&self, priming_samples: u64) -> TrackTimes {
        let duration = self.sound.samples.sample_count() as u64 * u64::from(SAMPLES_PER_AAC_FRAME);
        let skipped = priming_samples.min(duration);
        TrackTimes {
            units_per_second: self.sample_rate_in_hertz,
            duration,
            skipped_at_the_start: skipped,
            played: duration - skipped,
        }
    }

    /// Says how long the box of the samples is, which ends at `samples_end`. Past four
    /// gigabytes, its length takes eight bytes more: the place of the empty box before it.
    fn write_length_of_samples(&mut self, samples_end: u64) -> Result<(), String> {
        let length = samples_end - self.samples_start;
        let (place, header) = match u32::try_from(length) {
            Ok(length) => (self.samples_start, length.to_be_bytes().to_vec()),
            Err(_) => {
                let mut header = vec![0, 0, 0, 1];
                header.extend_from_slice(b"mdat");
                header.extend_from_slice(&(length + BOX_HEADER_SIZE).to_be_bytes());
                (self.samples_start - BOX_HEADER_SIZE, header)
            }
        };
        self.file
            .seek(SeekFrom::Start(place))
            .and_then(|_| self.file.write_all(&header))
            .map_err(writing_failure)
    }
}

/// The kinds of files a player must know to read this one.
fn brands_of(codec: VideoCodec) -> &'static [&'static [u8; 4]] {
    match codec {
        VideoCodec::H264 => &[b"isom", b"iso2", b"avc1", b"mp41"],
        VideoCodec::Hevc => &[b"isom", b"iso2", b"mp41"],
    }
}

/// How long after `earlier` comes `later`; `None` when it does not, or is too far.
fn units_between(earlier: i64, later: i64) -> Option<u32> {
    later
        .checked_sub(earlier)
        .and_then(|units| u32::try_from(units).ok())
}

fn writing_failure(error: std::io::Error) -> String {
    format!("writing the file failed: {error}")
}

#[cfg(test)]
mod tests {
    use kadr_core::media_asset::PictureSize;
    use kadr_core::picture_orientation::PictureOrientation;
    use kadr_core::time::FrameRate;

    use super::*;

    const PICTURES: PictureTrack<'static> = PictureTrack {
        stored_size: PictureSize {
            width_in_pixels: 320,
            height_in_pixels: 192,
        },
        orientation: PictureOrientation::UPRIGHT,
        configuration_record: &[1, 100, 0, 40],
    };
    const SOUND: SoundTrack<'static> = SoundTrack {
        decoder_settings: &[0x11, 0x90],
        priming_samples: 2_048,
    };

    fn writer_at(path: &Path) -> Mp4Writer {
        let clock = TrackClock::for_frame_rate(FrameRate::FPS_30);
        Mp4Writer::create(path, VideoCodec::H264, clock, 48_000).unwrap()
    }

    /// The names and places of the boxes in `bytes`, those inside `moov` and its tracks
    /// after them.
    fn boxes_in(bytes: &[u8], start: usize) -> Vec<(String, std::ops::Range<usize>)> {
        let mut found = Vec::new();
        let mut position = 0;
        while position < bytes.len() {
            let length = bytes[position..].first_chunk::<4>().unwrap();
            let end = position + u32::from_be_bytes(*length) as usize;
            let name = String::from_utf8(bytes[position + 4..position + 8].to_vec()).unwrap();
            found.push((name.clone(), start + position..start + end));
            if ["moov", "trak", "edts", "mdia", "minf", "stbl"].contains(&name.as_str()) {
                found.extend(boxes_in(&bytes[position + 8..end], start + position + 8));
            }
            position = end;
        }
        found
    }

    /// The four-byte numbers of the first box `name` of `file`, from byte `from` of it.
    fn numbers_of(file: &[u8], name: &str, from: usize) -> Vec<u32> {
        let (_, place) = boxes_in(file, 0)
            .into_iter()
            .find(|(found, _)| found == name)
            .unwrap();
        let (numbers, _) = file[place][from..].as_chunks::<4>();
        numbers.iter().map(|n| u32::from_be_bytes(*n)).collect()
    }

    #[test]
    fn pictures_and_sound_take_turns_and_the_header_finds_them() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("written.mp4");
        let mut writer = writer_at(&path);
        // Two seconds: each picture and each frame of sound holds its own number.
        for second_half in 0..4_i64 {
            for picture in second_half * 15..(second_half + 1) * 15 {
                let time = picture * 3_000;
                writer
                    .write_picture(&[picture as u8; 5], time, time, picture % 30 == 0)
                    .unwrap();
            }
            for _ in 0..24 {
                writer.write_sound_frame(&[200; 3]).unwrap();
            }
        }
        assert_eq!(writer.pictures_end(), 180_000);
        writer.finish(PICTURES, SOUND).unwrap();

        let file = std::fs::read(&path).unwrap();
        let names: Vec<_> = boxes_in(&file, 0)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let track = "trak tkhd edts elst mdia mdhd hdlr minf";
        let expected = format!(
            "ftyp free mdat moov mvhd {track} vmhd dinf stbl stsd stts stss stsz stsc stco \
             {track} smhd dinf stbl stsd stts stsz stsc stco"
        );
        // The order of the lists does not matter, but that of the tracks does.
        let sorted = |mut names: Vec<String>| {
            names.sort_unstable();
            names
        };
        let expected: Vec<_> = expected.split_whitespace().map(str::to_owned).collect();
        assert_eq!(sorted(names), sorted(expected));
        // Four turns of 15 pictures, sound in between.
        let places = numbers_of(&file, "stco", 16);
        assert_eq!(places.len(), 4);
        for (turn, place) in places.iter().enumerate() {
            assert_eq!(file[*place as usize], turn as u8 * 15);
        }
        assert!(places.windows(2).all(|two| two[1] - two[0] > 15 * 5));
        // Shown for two seconds from zero, whatever the sound's priming.
        assert_eq!(numbers_of(&file, "elst", 12), [1, 180_000, 0, 1 << 16]);
        assert_eq!(numbers_of(&file, "mdhd", 20)[..2], [90_000, 180_000]);
    }

    #[test]
    fn pictures_decoded_before_zero_are_shown_from_zero() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("written.mp4");
        let mut writer = writer_at(&path);
        for (decoded_at, shown_at) in [(-6_000, 0), (-3_000, 9_000), (0, 3_000), (3_000, 6_000)] {
            writer
                .write_picture(&[1; 5], decoded_at, shown_at, decoded_at < -3_000)
                .unwrap();
        }
        writer.finish(PICTURES, SOUND).unwrap();
        let file = std::fs::read(&path).unwrap();
        assert_eq!(numbers_of(&file, "elst", 12), [1, 12_000, 6_000, 1 << 16]);
        assert_eq!(numbers_of(&file, "stts", 12), [1, 4, 3_000]);
        assert_eq!(
            numbers_of(&file, "ctts", 12),
            [3, 1, 6_000, 1, 12_000, 2, 3_000]
        );
        // No sound was written: there is no track for it.
        assert!(!boxes_in(&file, 0).iter().any(|(name, _)| name == "smhd"));
    }

    #[test]
    fn times_that_do_not_follow_each_other_are_refused() {
        let folder = tempfile::tempdir().unwrap();
        let mut writer = writer_at(&folder.path().join("written.mp4"));
        writer.write_picture(&[1; 5], 0, 0, true).unwrap();
        assert!(writer.write_picture(&[1; 5], 0, 3_000, false).is_err());
        assert!(writer.write_picture(&[1; 5], -1, 3_000, false).is_err());
        let mut writer = writer_at(&folder.path().join("late.mp4"));
        writer.write_picture(&[1; 5], 0, 0, true).unwrap();
        assert!(writer.write_picture(&[1; 5], 3_000, 2_999, false).is_err());
    }

    #[test]
    fn a_file_without_pictures_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let writer = writer_at(&folder.path().join("written.mp4"));
        assert!(writer.finish(PICTURES, SOUND).is_err());
    }

    #[test]
    fn samples_past_four_gigabytes_have_a_length_of_eight_bytes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("written.mp4");
        let mut writer = writer_at(&path);
        let start = writer.samples_start;
        writer.write_length_of_samples(start + (5 << 32)).unwrap();
        let file = std::fs::read(&path).unwrap();
        let mut expected = vec![0, 0, 0, 1];
        expected.extend_from_slice(b"mdat");
        expected.extend_from_slice(&((5_u64 << 32) + 8).to_be_bytes());
        // In the place of the empty box, up to where the samples start.
        assert_eq!(file[start as usize - 8..], expected);
        assert_eq!(file.len() as u64, writer.position);
    }
}
