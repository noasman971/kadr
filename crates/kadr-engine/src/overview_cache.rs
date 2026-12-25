//! Thumbnails and waveforms kept on disk, so that a project opened again shows
//! them without reading its files (decision record 0077).
//!
//! - Each one is a small file of the cache's folder, outside every project. It is
//!   named after what it shows: the exact version of its media file
//!   ([`SourceFingerprint`]: full path, length, modification time), then the moment
//!   and size of a thumbnail, or the peaks per second of a waveform. A media file
//!   changed, replaced or moved is another one: its old pictures are never found.
//! - Pictures are kept as PNG, exact to the last pixel.
//! - Reading takes a few milliseconds at most, on the thread that asks. Writing is a
//!   thread of its own: nobody waits for it, and when it cannot follow, an overview is
//!   simply not kept.
//! - A file is written under another name, then renamed, and holds a checksum: one
//!   that is damaged or half written is deleted and counts as missing.
//! - The least recently used go first when the folder outgrows its limit.

use std::fs;
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

use image::codecs::png::{CompressionType, FilterType, PngDecoder, PngEncoder};
use image::{DynamicImage, ExtendedColorType, ImageEncoder, RgbaImage};
use kadr_core::media_asset::PictureSize;
use kadr_core::time::Timestamp;

use crate::media_overview::WaveformPeaks;
use crate::proxies::{FnvHash, SourceFingerprint};

/// Changes whenever thumbnails or waveforms are made differently (their colours,
/// how they are turned or shrunk…): the older ones are then never found, and leave
/// as the least recently used.
const OVERVIEW_VERSION: u32 = 1;
/// What an application's cache may take: a thumbnail of a timeline weighs 15 to
/// 30 KB, the waveform of an hour of sound 360 KB.
pub const OVERVIEW_CACHE_LIMIT_IN_BYTES: u64 = 500_000_000;
/// Once over its limit, the cache is trimmed to this fraction of it: listing the
/// folder for each file written would cost more than writing it.
const FRACTION_LEFT_BY_TRIMMING: (u64, u64) = (9, 10);
/// How many overviews wait to be written at most (the next ones are not kept):
/// several strips, about 15 MB. A line of 32 lost some of a strip made quickly on a
/// computer busy with other programs.
const LONGEST_LINE_TO_WRITE: usize = 256;
/// An overview used again is marked so at most this often: it costs a write.
const TIME_BETWEEN_MARKS_OF_USE: Duration = Duration::from_secs(60 * 60);
/// An unfinished file older than this belongs to no running Kadr.
const AGE_OF_AN_ABANDONED_FILE: Duration = Duration::from_secs(24 * 60 * 60);

/// What every file of the cache starts with.
const FILE_SIGNATURE: &[u8; 8] = b"KADROVER";
const OVERVIEW_SUFFIX: &str = ".overview";
const UNFINISHED_SUFFIX: &str = ".writing";

/// The thumbnails and waveforms kept in one folder.
///
/// Shared by the threads that need them. Dropping it ends its writing thread, once
/// what waits is written.
#[derive(Debug)]
pub struct OverviewCache {
    folder: PathBuf,
    /// `None` once the writing thread is told to end.
    to_write: Option<SyncSender<OverviewToWrite>>,
    /// `None` once joined.
    writer: Option<JoinHandle<()>>,
}

/// An overview to write, encoded on the writing thread.
struct OverviewToWrite {
    key: String,
    overview: Overview,
}

enum Overview {
    Thumbnail(RgbaImage),
    Waveform(WaveformPeaks),
}

impl OverviewCache {
    /// The cache in `folder` (created when the first overview is written), which
    /// takes at most about `largest_size_in_bytes`.
    ///
    /// # Errors
    ///
    /// When the system cannot start its writing thread.
    pub fn start(folder: PathBuf, largest_size_in_bytes: u64) -> io::Result<Self> {
        let (to_write, received) = mpsc::sync_channel(LONGEST_LINE_TO_WRITE);
        let writer = OverviewWriter {
            folder: folder.clone(),
            largest_size_in_bytes,
        };
        let thread = thread::Builder::new()
            .name("kadr-overviews".to_string())
            .spawn(move || writer.run(&received))?;
        Ok(Self {
            folder,
            to_write: Some(to_write),
            writer: Some(thread),
        })
    }

    /// The thumbnail of a file kept for `source_time` and `maximum_size`.
    pub fn thumbnail_of(
        &self,
        version: &SourceFingerprint,
        source_time: Timestamp,
        maximum_size: PictureSize,
    ) -> Option<RgbaImage> {
        let contents = self.read(&thumbnail_key(version, source_time, maximum_size))?;
        let picture = PngDecoder::new(Cursor::new(contents.as_slice()))
            .and_then(DynamicImage::from_decoder)
            .ok()?;
        Some(picture.into_rgba8())
    }

    /// Keeps the thumbnail of a file for the next time, without waiting for it to
    /// be written.
    pub fn keep_thumbnail(
        &self,
        version: &SourceFingerprint,
        source_time: Timestamp,
        maximum_size: PictureSize,
        thumbnail: &RgbaImage,
    ) {
        let key = thumbnail_key(version, source_time, maximum_size);
        self.keep(key, || Overview::Thumbnail(thumbnail.clone()));
    }

    /// The waveform of a file kept with `peaks_per_second`.
    pub fn waveform_of(
        &self,
        version: &SourceFingerprint,
        peaks_per_second: u32,
    ) -> Option<WaveformPeaks> {
        let contents = self.read(&waveform_key(version, peaks_per_second))?;
        Some(WaveformPeaks {
            peaks_per_second,
            peaks: contents,
        })
    }

    /// Keeps the waveform of a file for the next time, without waiting for it to
    /// be written.
    pub fn keep_waveform(&self, version: &SourceFingerprint, waveform: &WaveformPeaks) {
        let key = waveform_key(version, waveform.peaks_per_second);
        self.keep(key, || Overview::Waveform(waveform.clone()));
    }

    fn keep(&self, key: String, overview: impl FnOnce() -> Overview) {
        if let Some(to_write) = &self.to_write {
            // Not kept when too many wait already: it is only made again.
            let _ = to_write.try_send(OverviewToWrite {
                key,
                overview: overview(),
            });
        }
    }

    /// What was kept under `key`, marked as used.
    fn read(&self, key: &str) -> Option<Vec<u8>> {
        let file_path = self.folder.join(file_name_of(key));
        let mut file = fs::File::open(&file_path).ok()?;
        let last_used = file.metadata().and_then(|metadata| metadata.modified());
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).ok()?;
        drop(file);
        let contents = contents_kept_under(key, bytes);
        if contents.is_none() {
            // Damaged: it will be made again, and written again.
            let _ = fs::remove_file(&file_path);
        } else if last_used
            .is_ok_and(|last_used| is_older_than(last_used, TIME_BETWEEN_MARKS_OF_USE))
        {
            mark_as_used(&file_path);
        }
        contents
    }
}

impl Drop for OverviewCache {
    fn drop(&mut self) {
        // The thread ends once nothing can come and what waits is written.
        self.to_write = None;
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

fn thumbnail_key(
    version: &SourceFingerprint,
    source_time: Timestamp,
    maximum_size: PictureSize,
) -> String {
    let PictureSize {
        width_in_pixels,
        height_in_pixels,
    } = maximum_size;
    key_of(
        version,
        &format!(
            "thumbnail at {} in {width_in_pixels}x{height_in_pixels}",
            source_time.ticks()
        ),
    )
}

fn waveform_key(version: &SourceFingerprint, peaks_per_second: u32) -> String {
    key_of(version, &format!("waveform with {peaks_per_second} peaks"))
}

/// Says exactly what an overview shows. Written in its file too, and compared when
/// it is read: two names that happen to be the same never mix two pictures.
fn key_of(version: &SourceFingerprint, what: &str) -> String {
    format!(
        "{OVERVIEW_VERSION}\n{what}\n{}\n{}\n{}",
        version.length_in_bytes,
        version.modified_nanoseconds,
        version.canonical_path.to_string_lossy()
    )
}

fn file_name_of(key: &str) -> String {
    format!("{:016x}{OVERVIEW_SUFFIX}", checksum_of(key.as_bytes()))
}

fn checksum_of(bytes: &[u8]) -> u64 {
    let mut hash = FnvHash::new();
    hash.write(bytes);
    hash.finish()
}

/// A file of the cache: the signature, the key's length and the key, the contents'
/// checksum, the contents. Numbers are little-endian.
fn file_bytes_of(key: &str, contents: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(FILE_SIGNATURE.len() + 12 + key.len() + contents.len());
    bytes.extend_from_slice(FILE_SIGNATURE);
    bytes.extend_from_slice(&(key.len() as u32).to_le_bytes());
    bytes.extend_from_slice(key.as_bytes());
    bytes.extend_from_slice(&checksum_of(contents).to_le_bytes());
    bytes.extend_from_slice(contents);
    bytes
}

/// The contents of a file of the cache, if it is whole and really of `key`.
fn contents_kept_under(key: &str, mut bytes: Vec<u8>) -> Option<Vec<u8>> {
    let rest = bytes.strip_prefix(FILE_SIGNATURE.as_slice())?;
    let (key_length, rest) = rest.split_first_chunk::<4>()?;
    let (kept_key, rest) = rest.split_at_checked(u32::from_le_bytes(*key_length) as usize)?;
    let (checksum, contents) = rest.split_first_chunk::<8>()?;
    if kept_key != key.as_bytes() || u64::from_le_bytes(*checksum) != checksum_of(contents) {
        return None;
    }
    let contents_start = bytes.len() - contents.len();
    bytes.drain(..contents_start);
    Some(bytes)
}

fn is_older_than(moment: SystemTime, age: Duration) -> bool {
    // A clock set back gives an error: not old.
    moment.elapsed().is_ok_and(|elapsed| elapsed > age)
}

/// Marks an overview as just used, for trimming. Failing changes nothing.
fn mark_as_used(file_path: &Path) {
    if let Ok(file) = fs::File::options().write(true).open(file_path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// The writing thread's side of the cache.
struct OverviewWriter {
    folder: PathBuf,
    largest_size_in_bytes: u64,
}

impl OverviewWriter {
    fn run(&self, to_write: &Receiver<OverviewToWrite>) {
        self.delete_abandoned_files();
        let mut size_in_bytes = self.trimmed_size();
        while let Ok(OverviewToWrite { key, overview }) = to_write.recv() {
            let Some(contents) = encoded(&overview) else {
                continue;
            };
            // A full disk or a folder that cannot be written: it is not kept.
            size_in_bytes += self.write(&key, &contents).unwrap_or(0);
            if size_in_bytes > self.largest_size_in_bytes {
                size_in_bytes = self.trimmed_size();
            }
        }
    }

    /// Writes one overview, whole or not at all, and returns its size.
    fn write(&self, key: &str, contents: &[u8]) -> io::Result<u64> {
        fs::create_dir_all(&self.folder)?;
        let file_path = self.folder.join(file_name_of(key));
        let unfinished_path =
            file_path.with_extension(format!("{}{UNFINISHED_SUFFIX}", std::process::id()));
        let bytes = file_bytes_of(key, contents);
        fs::write(&unfinished_path, &bytes)
            .and_then(|()| fs::rename(&unfinished_path, &file_path))
            .inspect_err(|_| {
                let _ = fs::remove_file(&unfinished_path);
            })?;
        Ok(bytes.len() as u64)
    }

    /// Deletes the least recently used overviews when the folder is over its limit,
    /// and returns the size it takes then.
    fn trimmed_size(&self) -> u64 {
        let mut entries = self.files_ending_with(OVERVIEW_SUFFIX);
        let mut size_in_bytes: u64 = entries.iter().map(|entry| entry.length_in_bytes).sum();
        if size_in_bytes <= self.largest_size_in_bytes {
            return size_in_bytes;
        }
        let (kept, whole) = FRACTION_LEFT_BY_TRIMMING;
        let wanted_size = self.largest_size_in_bytes / whole * kept;
        entries.sort_by_key(|entry| entry.last_used);
        for entry in entries {
            if size_in_bytes <= wanted_size {
                break;
            }
            if fs::remove_file(&entry.file_path).is_ok() {
                size_in_bytes -= entry.length_in_bytes;
            }
        }
        size_in_bytes
    }

    /// Deletes what a Kadr that ended suddenly was writing.
    fn delete_abandoned_files(&self) {
        for entry in self.files_ending_with(UNFINISHED_SUFFIX) {
            if is_older_than(entry.last_used, AGE_OF_AN_ABANDONED_FILE) {
                let _ = fs::remove_file(&entry.file_path);
            }
        }
    }

    fn files_ending_with(&self, suffix: &str) -> Vec<CacheEntry> {
        let Ok(listing) = fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        listing
            .flatten()
            .filter(|item| item.file_name().to_string_lossy().ends_with(suffix))
            .filter_map(|item| {
                let metadata = item.metadata().ok()?;
                Some(CacheEntry {
                    file_path: item.path(),
                    length_in_bytes: metadata.len(),
                    last_used: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                })
            })
            .collect()
    }
}

/// One file of the cache's folder.
struct CacheEntry {
    file_path: PathBuf,
    length_in_bytes: u64,
    last_used: SystemTime,
}

/// What an overview's file contains.
fn encoded(overview: &Overview) -> Option<Vec<u8>> {
    match overview {
        Overview::Thumbnail(picture) => {
            let mut png = Vec::new();
            PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive)
                .write_image(
                    picture.as_raw(),
                    picture.width(),
                    picture.height(),
                    ExtendedColorType::Rgba8,
                )
                .ok()?;
            Some(png)
        }
        Overview::Waveform(waveform) => Some(waveform.peaks.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: PictureSize = PictureSize {
        width_in_pixels: 160,
        height_in_pixels: 90,
    };

    fn version(name: &str) -> SourceFingerprint {
        SourceFingerprint {
            canonical_path: PathBuf::from(name),
            length_in_bytes: 1_000,
            modified_nanoseconds: 5,
        }
    }

    /// A picture whose every pixel depends on `seed`, some of them transparent.
    fn picture(seed: u32) -> RgbaImage {
        RgbaImage::from_fn(160, 90, |x, y| {
            let value = x.wrapping_mul(31) ^ y.wrapping_mul(17) ^ seed.wrapping_mul(7_919);
            image::Rgba(value.wrapping_mul(2_654_435_761).to_le_bytes())
        })
    }

    fn waveform(peak_count: usize) -> WaveformPeaks {
        WaveformPeaks {
            peaks_per_second: 100,
            peaks: (0..peak_count).map(|index| (index % 251) as u8).collect(),
        }
    }

    /// The cache in `folder`, with what `keep` keeps written.
    fn after_keeping(
        folder: &Path,
        limit: u64,
        keep: impl FnOnce(&OverviewCache),
    ) -> OverviewCache {
        let cache = OverviewCache::start(folder.to_path_buf(), limit).unwrap();
        keep(&cache);
        drop(cache);
        OverviewCache::start(folder.to_path_buf(), limit).unwrap()
    }

    fn files_in(folder: &Path) -> Vec<PathBuf> {
        fs::read_dir(folder)
            .unwrap()
            .map(|item| item.unwrap().path())
            .collect()
    }

    #[test]
    fn what_was_kept_is_found_again_exactly_by_the_next_session() {
        let folder = tempfile::tempdir().unwrap();
        let video = version("video.mp4");
        let second = Timestamp::from_whole_seconds(1);
        let cache = after_keeping(folder.path(), OVERVIEW_CACHE_LIMIT_IN_BYTES, |cache| {
            cache.keep_thumbnail(&video, second, SIZE, &picture(1));
            cache.keep_thumbnail(&video, Timestamp::ZERO, SIZE, &picture(2));
            cache.keep_waveform(&video, &waveform(12_345));
        });
        assert_eq!(cache.thumbnail_of(&video, second, SIZE), Some(picture(1)));
        assert_eq!(
            cache.thumbnail_of(&video, Timestamp::ZERO, SIZE),
            Some(picture(2))
        );
        assert_eq!(cache.waveform_of(&video, 100), Some(waveform(12_345)));

        // Another moment, another size, another precision: not those.
        let other_size = PictureSize {
            width_in_pixels: 161,
            ..SIZE
        };
        assert_eq!(cache.thumbnail_of(&video, second, other_size), None);
        let other_time = Timestamp::from_ticks(second.ticks() + 1);
        assert_eq!(cache.thumbnail_of(&video, other_time, SIZE), None);
        assert_eq!(cache.waveform_of(&video, 50), None);
    }

    #[test]
    fn another_version_of_a_file_finds_nothing_of_the_last_one() {
        let folder = tempfile::tempdir().unwrap();
        let video = version("video.mp4");
        let cache = after_keeping(folder.path(), OVERVIEW_CACHE_LIMIT_IN_BYTES, |cache| {
            cache.keep_thumbnail(&video, Timestamp::ZERO, SIZE, &picture(1));
            cache.keep_waveform(&video, &waveform(10));
        });
        let longer = SourceFingerprint {
            length_in_bytes: 1_001,
            ..video.clone()
        };
        let newer = SourceFingerprint {
            modified_nanoseconds: 6,
            ..video.clone()
        };
        for changed in [longer, newer, version("moved.mp4")] {
            assert_eq!(cache.thumbnail_of(&changed, Timestamp::ZERO, SIZE), None);
            assert_eq!(cache.waveform_of(&changed, 100), None);
        }
    }

    #[test]
    fn a_damaged_file_counts_as_missing_and_is_written_again() {
        let folder = tempfile::tempdir().unwrap();
        let video = version("video.mp4");
        let keep = |cache: &OverviewCache| {
            cache.keep_thumbnail(&video, Timestamp::ZERO, SIZE, &picture(1));
        };
        let mut cache = after_keeping(folder.path(), OVERVIEW_CACHE_LIMIT_IN_BYTES, keep);
        let file_path = files_in(folder.path()).remove(0);
        let whole = fs::read(&file_path).unwrap();
        let mut changed_byte = whole.clone();
        changed_byte[whole.len() - 20] ^= 1;
        let mut changed_key = whole.clone();
        changed_key[14] ^= 1;
        let mut wrong_length = whole.clone();
        wrong_length[8..12].fill(0xff);
        let damaged_files = [
            Vec::new(),
            whole[..7].to_vec(),
            whole[..40].to_vec(),
            whole[..whole.len() - 1].to_vec(),
            vec![0; whole.len()],
            changed_byte,
            changed_key,
            wrong_length,
        ];
        for damaged in damaged_files {
            fs::write(&file_path, &damaged).unwrap();
            assert_eq!(cache.thumbnail_of(&video, Timestamp::ZERO, SIZE), None);
            assert!(!file_path.exists(), "the damaged file is deleted");
            cache = after_keeping(folder.path(), OVERVIEW_CACHE_LIMIT_IN_BYTES, keep);
            assert_eq!(
                cache.thumbnail_of(&video, Timestamp::ZERO, SIZE),
                Some(picture(1))
            );
        }
    }

    #[test]
    fn the_least_recently_used_go_first_when_the_folder_is_full() {
        let folder = tempfile::tempdir().unwrap();
        let names: Vec<String> = (0..10).map(|index| format!("{index}.wav")).collect();
        let of_ten = 10 * 10_200;
        after_keeping(folder.path(), of_ten, |cache| {
            for name in &names {
                cache.keep_waveform(&version(name), &waveform(10_000));
            }
        });
        // Used a long time ago, the first one the longest; then "0.wav" again.
        for (index, name) in names.iter().enumerate() {
            let key = waveform_key(&version(name), 100);
            let file = fs::File::options()
                .write(true)
                .open(folder.path().join(file_name_of(&key)))
                .unwrap();
            let age = Duration::from_secs(60 * 60 * (100 - index as u64));
            file.set_modified(SystemTime::now() - age).unwrap();
        }
        let cache = after_keeping(folder.path(), of_ten, |cache| {
            assert!(cache.waveform_of(&version("0.wav"), 100).is_some());
            cache.keep_waveform(&version("new.wav"), &waveform(10_000));
        });
        let is_kept = |name: &str| cache.waveform_of(&version(name), 100).is_some();
        assert!(is_kept("0.wav"), "used a moment ago");
        assert!(is_kept("new.wav"));
        assert!(!is_kept("1.wav") && !is_kept("2.wav"));
        assert!(is_kept("9.wav") && is_kept("4.wav"));
        assert_eq!(files_in(folder.path()).len(), 9);
    }

    #[test]
    fn only_files_abandoned_long_ago_are_cleaned_and_other_files_stay() {
        let folder = tempfile::tempdir().unwrap();
        let file_named = |name: &str, age_in_hours: u64| {
            let file_path = folder.path().join(name);
            fs::write(&file_path, b"half").unwrap();
            let file = fs::File::options().write(true).open(&file_path).unwrap();
            let age = Duration::from_secs(60 * 60 * age_in_hours);
            file.set_modified(SystemTime::now() - age).unwrap();
            file_path
        };
        let abandoned = file_named("0123456789abcdef.12.writing", 48);
        let being_written = file_named("0123456789abcdef.13.writing", 1);
        let of_someone_else = file_named("notes.txt", 480);
        drop(OverviewCache::start(folder.path().to_path_buf(), 0).unwrap());
        assert!(!abandoned.exists());
        assert!(being_written.exists() && of_someone_else.exists());
    }

    #[test]
    fn a_folder_that_cannot_be_written_only_keeps_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let not_a_folder = folder.path().join("file");
        fs::write(&not_a_folder, b"here first").unwrap();
        let cache = after_keeping(&not_a_folder, OVERVIEW_CACHE_LIMIT_IN_BYTES, |cache| {
            cache.keep_waveform(&version("a.wav"), &waveform(10));
        });
        assert_eq!(cache.waveform_of(&version("a.wav"), 100), None);
        assert_eq!(fs::read(&not_a_folder).unwrap(), b"here first");
    }
}
