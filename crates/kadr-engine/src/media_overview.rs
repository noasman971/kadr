//! Small summaries of media files for an interface: thumbnails and waveforms.
//!
//! - [`ThumbnailMaker`] gives the picture of a video or image file at any time,
//!   shrunk to a thumbnail. It keeps a few decoders open, so a filmstrip (many
//!   thumbnails of the same file, in time order) does not reopen the file each time.
//!   A decoder that fails is closed and opened again once: a phone takes back the
//!   decoders of an app left in the background, and they never work again.
//!   Given [`ReadyProxies`], it reads heavy videos from their proxies, which give
//!   the same pictures, smaller and quicker (decision record 0055). Given an
//!   [`OverviewCache`], it keeps the thumbnails it makes on disk, and finds them
//!   again there, as long as their file does not change (decision record 0077).
//! - [`compute_waveform_peaks`] decodes a file's sound once, at a low sample rate,
//!   and keeps the loudest value of each short slice: enough to draw a waveform at
//!   any zoom, for a few kilobytes per minute. The sound is looked at as it is
//!   decoded and never held whole: an hour of it would fill a phone's memory.
//!   [`compute_waveform_peaks_while`] gives up a long one nobody waits for.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::RgbaImage;
use kadr_core::clip::PlaybackSpeed;
use kadr_core::media_asset::{MediaAssetDescription, PictureSize};
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_media::audio_buffer::{STEREO_CHANNEL_COUNT, sample_index_at, span_of_sample_count};
use kadr_media::{AudioSegmentRequest, MediaBackend, MediaError, VideoFrame, VideoFrameSource};

use crate::overview_cache::OverviewCache;
use crate::picture_scaling::shrink_frame_to_rgba;
use crate::proxies::{ReadyProxies, SourceFingerprint};

/// Whether a thumbnail read from an original shows its exact moment. On a phone, where
/// a jump in a large video is slow, it shows the keyframe before it (decision record
/// 0146).
const THUMBNAILS_OF_ORIGINALS_ARE_EXACT: bool = !cfg!(target_os = "android");

/// Files whose decoder a [`ThumbnailMaker`] keeps open at once.
///
/// A timeline rarely shows more than a handful of different files at a time;
/// each open decoder holds a few frames of memory. A phone has a limited number
/// of hardware decoders, which the preview needs first.
const MAXIMUM_OPEN_THUMBNAIL_SOURCES: usize = if cfg!(target_os = "android") { 1 } else { 6 };

/// How many pixels are enough for the longer side of the pictures thumbnails are
/// made from: more than the largest thumbnail has (640), and a whole fraction of
/// the usual videos' sides, which shrink the quickest.
const SUFFICIENT_LONGER_SIDE_FOR_THUMBNAILS: u32 = 960;

/// Makes thumbnails of video and image files, keeping recent decoders open.
///
/// Like video sources, it stays on the thread that created it.
#[derive(Default)]
pub struct ThumbnailMaker {
    /// Most recently used last.
    open_sources: Vec<OpenSource>,
    /// Proxies to read instead of their originals.
    proxies: Option<Arc<ReadyProxies>>,
    /// Where thumbnails are kept between sessions.
    overviews: Option<Arc<OverviewCache>>,
}

/// A decoder kept open.
struct OpenSource {
    file_path: PathBuf,
    /// The file's version when it was opened, when it could be told: a file replaced
    /// since is opened again. `None` for a proxy, whose name changes with its video.
    version: Option<SourceFingerprint>,
    source: Box<dyn VideoFrameSource>,
}

/// The file a thumbnail is read from.
#[derive(Clone, Copy)]
struct FileToRead<'file> {
    file_path: &'file Path,
    version: Option<&'file SourceFingerprint>,
    is_proxy: bool,
}

impl ThumbnailMaker {
    /// A thumbnail maker with no file open yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads the videos listed in `proxies` from their proxies from now on.
    pub fn use_proxies(&mut self, proxies: Arc<ReadyProxies>) {
        self.proxies = Some(proxies);
    }

    /// Keeps the thumbnails made from now on in `overviews`, for
    /// [`Self::kept_thumbnail`].
    pub fn keep_thumbnails_in(&mut self, overviews: Arc<OverviewCache>) {
        self.overviews = Some(overviews);
    }

    /// The thumbnail [`Self::thumbnail_at`] gives, if it was kept on disk by this
    /// session or an earlier one, and `file_path` has not changed since. Quick
    /// whatever the video: none of it is read.
    pub fn kept_thumbnail(
        &self,
        file_path: &Path,
        source_time: Timestamp,
        maximum_size: PictureSize,
    ) -> Option<RgbaImage> {
        let overviews = self.overviews.as_ref()?;
        let version = SourceFingerprint::of(file_path).ok()?;
        overviews.thumbnail_of(&version, source_time, maximum_size)
    }

    /// The picture of `file_path` at `source_time` (from the start of the file),
    /// shrunk to fit inside `maximum_size`. Still images ignore the time. Read
    /// from an original on a phone, it may be the keyframe a moment earlier
    /// (decision record 0146): the exact one would decode up to a second of
    /// pictures for each thumbnail. Read again when the file changes meanwhile.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be opened or decoded at that point.
    pub fn thumbnail_at(
        &mut self,
        backend: &dyn MediaBackend,
        file_path: &Path,
        source_time: Timestamp,
        maximum_size: PictureSize,
    ) -> Result<RgbaImage, MediaError> {
        let (made, version) = SourceFingerprint::reading_one_version(file_path, |version| {
            let (frame, is_exact) = self.frame_of(backend, file_path, version, source_time)?;
            Ok::<_, MediaError>((shrink_frame_to_rgba(&frame, maximum_size), is_exact))
        });
        let (thumbnail, is_exact) = made?;
        if let (Some(overviews), Some(version), true) = (&self.overviews, &version, is_exact) {
            overviews.keep_thumbnail(version, source_time, maximum_size, &thumbnail);
        }
        Ok(thumbnail)
    }

    /// The picture of `file_path`, whose version now is `version`, at `source_time`,
    /// from its proxy when there is one, and whether it is the exact one.
    fn frame_of(
        &mut self,
        backend: &dyn MediaBackend,
        file_path: &Path,
        version: Option<&SourceFingerprint>,
        source_time: Timestamp,
    ) -> Result<(Arc<VideoFrame>, bool), MediaError> {
        let proxy = self
            .proxies
            .as_ref()
            .and_then(|proxies| proxies.proxy_for(file_path))
            // The proxies look at their videos every two seconds only.
            .filter(|proxy| version.is_none_or(|version| *version == proxy.source_fingerprint));
        if let Some(proxy) = proxy {
            let proxy_file = FileToRead {
                file_path: &proxy.proxy_path,
                version: None,
                is_proxy: true,
            };
            if let Ok(frame) = self.frame_read(backend, proxy_file, source_time) {
                return Ok((frame, true));
            }
            // A proxy that cannot be read is dropped: the original is read instead.
            if let Some(proxies) = &self.proxies {
                proxies.remove(file_path);
            }
        }
        let original = FileToRead {
            file_path,
            version,
            is_proxy: false,
        };
        let frame = self.frame_read(backend, original, source_time)?;
        Ok((frame, THUMBNAILS_OF_ORIGINALS_ARE_EXACT))
    }

    /// The picture of a proxy at `source_time`, or a quick one of an original.
    /// When that fails, the decoder is closed and a new one tried once.
    fn frame_read(
        &mut self,
        backend: &dyn MediaBackend,
        file: FileToRead<'_>,
        source_time: Timestamp,
    ) -> Result<Arc<VideoFrame>, MediaError> {
        let mut read_once = || {
            let frame = self.source_for(backend, file).and_then(|source| {
                if file.is_proxy || THUMBNAILS_OF_ORIGINALS_ARE_EXACT {
                    source.frame_at(source_time)
                } else {
                    source.quick_frame_near(source_time)
                }
            });
            if frame.is_err() {
                self.open_sources
                    .retain(|open_source| open_source.file_path != file.file_path);
            }
            frame
        };
        read_once().or_else(|_| read_once())
    }

    /// Whether a file is open.
    pub fn has_open_files(&self) -> bool {
        !self.open_sources.is_empty()
    }

    /// Closes every open decoder, so their files can be deleted (proxies).
    pub fn close_open_files(&mut self) {
        self.open_sources.clear();
    }

    /// The open decoder of `file`, opened if needed (a proxy for quick jumps),
    /// marked most recently used.
    fn source_for(
        &mut self,
        backend: &dyn MediaBackend,
        file: FileToRead<'_>,
    ) -> Result<&mut Box<dyn VideoFrameSource>, MediaError> {
        // A decoder opened on the file's last version knows nothing of the new one.
        self.open_sources.retain(|open_source| {
            open_source.file_path != file.file_path || open_source.version.as_ref() == file.version
        });
        let position = self
            .open_sources
            .iter()
            .position(|open_source| open_source.file_path == file.file_path);
        // Room is made before another decoder is opened: a phone has few.
        if position.is_none() && self.open_sources.len() >= MAXIMUM_OPEN_THUMBNAIL_SOURCES {
            self.open_sources.remove(0);
        }
        let open_source = match position {
            Some(position) => self.open_sources.remove(position),
            None => {
                let mut source = if file.is_proxy {
                    backend.open_video_proxy(file.file_path)?
                } else {
                    backend.open_video_source_for_preview(
                        file.file_path,
                        None,
                        SUFFICIENT_LONGER_SIDE_FOR_THUMBNAILS,
                    )?
                };
                // A timeline may be filled from its last thumbnail to its first: frames
                // kept for steps back would fill the memory, for each file, and serve none.
                source.expect_no_step_back();
                OpenSource {
                    file_path: file.file_path.to_path_buf(),
                    version: file.version.cloned(),
                    source,
                }
            }
        };
        self.open_sources.push(open_source);
        let open_source =
            self.open_sources
                .last_mut()
                .ok_or_else(|| MediaError::InvalidRequest {
                    reason: "the thumbnail decoder could not be kept open".to_string(),
                })?;
        Ok(&mut open_source.source)
    }
}

/// The sample rate sound is decoded at for waveforms: plenty to find peaks
/// 100 times per second, and six times less work than 48 kHz.
const WAVEFORM_ANALYSIS_SAMPLE_RATE_IN_HERTZ: u32 = 8_000;
/// A long sound is read this much at a time: reading cannot stop in the middle
/// of a range. Whole seconds, so each range starts on a sample. Shorter ranges
/// would cost more: a phone passes over the frames of an MP3 from its start to
/// find where a range begins.
const WAVEFORM_PIECE_IN_SECONDS: u64 = 600;

/// The loudness outline of a file's sound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaveformPeaks {
    /// How many peaks describe one second of the file.
    pub peaks_per_second: u32,
    /// For each slice of `1 / peaks_per_second` seconds, from the start of the
    /// file: the loudest sample of either channel, from 0 (silence) to 255 (full scale).
    pub peaks: Vec<u8>,
}

/// Computes the waveform of the file described by `description`, with
/// `peaks_per_second` peaks per second (at most 1 000).
///
/// # Errors
///
/// Fails when the file has no sound or cannot be decoded.
pub fn compute_waveform_peaks(
    backend: &dyn MediaBackend,
    description: &MediaAssetDescription,
    peaks_per_second: u32,
) -> Result<WaveformPeaks, MediaError> {
    let mut reading = WaveformReading::start(description, peaks_per_second)?;
    while reading.has_more() {
        reading.read_next_piece(backend)?;
    }
    Ok(reading.finish())
}

/// The waveform [`compute_waveform_peaks`] gives, unless `is_wanted` answers
/// `false` before one of its ranges of ten minutes is read: `None` then.
///
/// # Errors
///
/// Fails when the file has no sound or cannot be decoded.
pub fn compute_waveform_peaks_while(
    backend: &dyn MediaBackend,
    description: &MediaAssetDescription,
    peaks_per_second: u32,
    is_wanted: impl Fn() -> bool,
) -> Result<Option<WaveformPeaks>, MediaError> {
    let mut reading = WaveformReading::start(description, peaks_per_second)?;
    while reading.has_more() {
        if !is_wanted() {
            return Ok(None);
        }
        reading.read_next_piece(backend)?;
    }
    Ok(Some(reading.finish()))
}

/// A file's sound, read a range at a time into its waveform.
struct WaveformReading<'file> {
    file_path: &'file Path,
    file_end: Timestamp,
    /// Where the next range starts.
    next_start: Timestamp,
    peaks_per_second: u32,
    collector: PeakCollector,
}

impl<'file> WaveformReading<'file> {
    fn start(
        description: &'file MediaAssetDescription,
        peaks_per_second: u32,
    ) -> Result<Self, MediaError> {
        let peaks_per_second = peaks_per_second.clamp(1, 1_000);
        let duration = match description.duration {
            Some(duration) if description.has_audio() && !duration.is_zero() => duration,
            _ => {
                return Err(MediaError::NoAudioStream {
                    file_path: description.file_path.clone(),
                });
            }
        };
        let file_end = Timestamp::ZERO + duration;
        Ok(Self {
            file_path: &description.file_path,
            file_end,
            next_start: Timestamp::ZERO,
            peaks_per_second,
            collector: PeakCollector::new(
                sample_index_at(file_end, WAVEFORM_ANALYSIS_SAMPLE_RATE_IN_HERTZ),
                peak_count_for(duration, peaks_per_second),
            ),
        })
    }

    fn has_more(&self) -> bool {
        self.next_start < self.file_end
    }

    /// Reads the next range: the rest of the sound when little more is left.
    fn read_next_piece(&mut self, backend: &dyn MediaBackend) -> Result<(), MediaError> {
        let start = self.next_start;
        let piece = TimeSpan::from_whole_seconds(WAVEFORM_PIECE_IN_SECONDS);
        let half_a_piece = TimeSpan::from_whole_seconds(WAVEFORM_PIECE_IN_SECONDS / 2);
        let end = if start + piece + half_a_piece < self.file_end {
            start + piece
        } else {
            self.file_end
        };
        let sample_at = |time| sample_index_at(time, WAVEFORM_ANALYSIS_SAMPLE_RATE_IN_HERTZ);
        backend.stream_audio_segment(
            &AudioSegmentRequest {
                file_path: self.file_path.to_path_buf(),
                source_start: start,
                source_end: end,
                speed: PlaybackSpeed::NORMAL,
                output_sample_rate_in_hertz: WAVEFORM_ANALYSIS_SAMPLE_RATE_IN_HERTZ,
                output_samples_per_channel: sample_at(end) - sample_at(start),
            },
            &mut |samples| self.collector.read(samples),
        )?;
        self.next_start = end;
        Ok(())
    }

    fn finish(self) -> WaveformPeaks {
        WaveformPeaks {
            peaks_per_second: self.peaks_per_second,
            peaks: self.collector.finish(),
        }
    }
}

/// Number of peaks covering `duration` (a partial last slice counts).
fn peak_count_for(duration: TimeSpan, peaks_per_second: u32) -> usize {
    let whole_peaks = sample_index_at(Timestamp::ZERO + duration, peaks_per_second);
    let covers_exactly = span_of_sample_count(whole_peaks, peaks_per_second) == duration;
    if covers_exactly {
        whole_peaks
    } else {
        whole_peaks + 1
    }
}

/// Splits a sound that comes piece by piece into equal slices and keeps the
/// loudest absolute value of each, as 0–255. The slices are counted from the
/// start of the whole sound, wherever the pieces are cut.
struct PeakCollector {
    /// Samples per channel of the whole sound.
    frame_count: u64,
    /// Slices of the whole sound.
    slice_count: usize,
    /// The slices passed.
    peaks: Vec<u8>,
    /// Samples per channel read so far.
    read_frame_count: u64,
    /// The loudest value read of the slice that is not passed yet.
    loudest: f32,
}

impl PeakCollector {
    fn new(frame_count: usize, slice_count: usize) -> Self {
        Self {
            frame_count: frame_count as u64,
            slice_count,
            peaks: Vec::with_capacity(slice_count),
            read_frame_count: 0,
            loudest: 0.0,
        }
    }

    /// Reads the next interleaved stereo samples.
    fn read(&mut self, interleaved_samples: &[f32]) {
        let mut rest = interleaved_samples;
        while self.peaks.len() < self.slice_count {
            let frames_left_in_slice = self.end_of_current_slice() - self.read_frame_count;
            let read_frames = frames_left_in_slice.min((rest.len() / STEREO_CHANNEL_COUNT) as u64);
            let (in_slice, after) = rest.split_at(read_frames as usize * STEREO_CHANNEL_COUNT);
            self.loudest = in_slice
                .iter()
                .fold(self.loudest, |loudest, sample| loudest.max(sample.abs()));
            self.read_frame_count += read_frames;
            if read_frames < frames_left_in_slice {
                return;
            }
            self.pass_slice();
            rest = after;
        }
    }

    /// Where the slice being read ends, in samples per channel.
    fn end_of_current_slice(&self) -> u64 {
        let slices_passed_then = self.peaks.len() as u64 + 1;
        slices_passed_then * self.frame_count / self.slice_count as u64
    }

    fn pass_slice(&mut self) {
        self.peaks
            .push((self.loudest.clamp(0.0, 1.0) * 255.0).round() as u8);
        self.loudest = 0.0;
    }

    /// The peak of every slice: silent ones where the sound ended early.
    fn finish(mut self) -> Vec<u8> {
        while self.peaks.len() < self.slice_count {
            self.pass_slice();
        }
        self.peaks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_media::UnreliableVideos;

    fn thumbnail_of(
        maker: &mut ThumbnailMaker,
        backend: &UnreliableVideos,
        file_name: &str,
    ) -> Result<RgbaImage, MediaError> {
        let size = PictureSize {
            width_in_pixels: 8,
            height_in_pixels: 8,
        };
        maker.thumbnail_at(backend, Path::new(file_name), Timestamp::ZERO, size)
    }

    #[test]
    fn a_thumbnail_decoder_that_stopped_working_is_replaced() {
        let backend = UnreliableVideos::default();
        let mut maker = ThumbnailMaker::new();
        thumbnail_of(&mut maker, &backend, "video.mp4").unwrap();
        backend.take_decoders_back();
        thumbnail_of(&mut maker, &backend, "video.mp4").unwrap();
        thumbnail_of(&mut maker, &backend, "video.mp4").unwrap();
        assert_eq!(backend.files_opened().len(), 2);
        assert_eq!(backend.most_decoders_open(), 1);
    }

    #[test]
    fn a_video_with_no_readable_picture_keeps_no_thumbnail_decoder() {
        let backend = UnreliableVideos::with_unreadable(Path::new("broken.mp4"));
        let mut maker = ThumbnailMaker::new();
        assert!(thumbnail_of(&mut maker, &backend, "broken.mp4").is_err());
        assert_eq!(backend.files_opened().len(), 2);
        assert!(maker.open_sources.is_empty());
    }

    #[test]
    fn thumbnails_never_hold_more_decoders_than_allowed() {
        let backend = UnreliableVideos::default();
        let mut maker = ThumbnailMaker::new();
        for index in 0..=MAXIMUM_OPEN_THUMBNAIL_SOURCES {
            thumbnail_of(&mut maker, &backend, &format!("{index}.mp4")).unwrap();
        }
        assert_eq!(backend.most_decoders_open(), MAXIMUM_OPEN_THUMBNAIL_SOURCES);
    }

    #[test]
    fn no_decoder_keeps_frames_to_step_back_to_for_thumbnails() {
        let backend = UnreliableVideos::default();
        let mut maker = ThumbnailMaker::new();
        for file in ["one.mp4", "two.mp4", "one.mp4"] {
            thumbnail_of(&mut maker, &backend, file).unwrap();
        }
        // Told once for each decoder opened, a proxy's too.
        assert_eq!(backend.decoders_without_steps_back(), 2);
        let proxy = FileToRead {
            file_path: Path::new("proxy.mp4"),
            version: None,
            is_proxy: true,
        };
        maker.source_for(&backend, proxy).unwrap();
        assert_eq!(backend.decoders_without_steps_back(), 3);
    }

    /// A maker keeping its thumbnails in `folder`.
    fn maker_keeping_in(folder: &Path) -> ThumbnailMaker {
        let mut maker = ThumbnailMaker::new();
        let cache = OverviewCache::start(folder.to_path_buf(), 1_000_000).unwrap();
        maker.keep_thumbnails_in(Arc::new(cache));
        maker
    }

    #[test]
    fn a_thumbnail_kept_is_shown_again_without_opening_the_video_until_it_changes() {
        let folder = tempfile::tempdir().unwrap();
        let cache_folder = folder.path().join("overviews");
        let video = folder.path().join("video.mp4");
        std::fs::write(&video, b"first version").unwrap();
        let backend = UnreliableVideos::default();
        let size = PictureSize {
            width_in_pixels: 8,
            height_in_pixels: 8,
        };
        let kept = |maker: &ThumbnailMaker| maker.kept_thumbnail(&video, Timestamp::ZERO, size);

        let mut maker = maker_keeping_in(&cache_folder);
        assert!(kept(&maker).is_none());
        let made = maker
            .thumbnail_at(&backend, &video, Timestamp::ZERO, size)
            .unwrap();
        // Its cache ends with it, everything written.
        drop(maker);
        assert_eq!(backend.files_opened().len(), 1);

        let mut maker = maker_keeping_in(&cache_folder);
        if THUMBNAILS_OF_ORIGINALS_ARE_EXACT {
            assert_eq!(kept(&maker), Some(made));
        } else {
            assert_eq!(kept(&maker), None, "a quick picture is not kept");
        }
        assert!(backend.files_opened().is_empty());

        // Replaced while its decoder is open: opened again, and found under no name.
        maker
            .thumbnail_at(&backend, &video, Timestamp::ZERO, size)
            .unwrap();
        std::fs::write(&video, b"another video").unwrap();
        assert!(kept(&maker).is_none());
        maker
            .thumbnail_at(&backend, &video, Timestamp::ZERO, size)
            .unwrap();
        assert_eq!(backend.files_opened().len(), 2);
        assert_eq!(backend.most_decoders_open(), 1);
    }

    /// The peaks of `samples`, whose sound comes `piece_length` samples per
    /// channel at a time.
    fn peaks_in_pieces(samples: &[f32], slice_count: usize, piece_length: usize) -> Vec<u8> {
        let mut collector = PeakCollector::new(samples.len() / 2, slice_count);
        for piece in samples.chunks(piece_length * 2) {
            collector.read(piece);
        }
        collector.finish()
    }

    /// The loudest value of each slice, from the whole sound at once.
    fn peaks_of_the_whole(samples: &[f32], slice_count: usize) -> Vec<u8> {
        let frame_count = samples.len() / 2;
        (0..slice_count)
            .map(|slice| {
                let first_frame = slice * frame_count / slice_count;
                let end_frame = (slice + 1) * frame_count / slice_count;
                let loudest = samples[first_frame * 2..end_frame * 2]
                    .iter()
                    .fold(0.0_f32, |loudest, sample| loudest.max(sample.abs()));
                (loudest.clamp(0.0, 1.0) * 255.0).round() as u8
            })
            .collect()
    }

    #[test]
    fn peaks_keep_the_loudest_value_of_each_slice() {
        // Four stereo frames, two slices.
        let samples = [0.1, -0.2, 0.05, 0.0, -1.0, 0.5, 0.25, 0.25];
        assert_eq!(peaks_in_pieces(&samples, 2, 4), vec![51, 255]);
    }

    #[test]
    fn the_peaks_do_not_depend_on_where_the_pieces_are_cut() {
        // 2.005 s at 8 kHz in 201 slices of 79.8 samples: no slice, no piece
        // and not the whole sound are multiples of one another.
        let samples: Vec<f32> = (0..16_040 * 2)
            .map(|index| (index * index % 7_919) as f32 / 7_919.0 - 0.5)
            .collect();
        let whole = peaks_of_the_whole(&samples, 201);
        for piece_length in [1, 79, 80, 170, 4_096, 16_039, 20_000] {
            assert_eq!(
                peaks_in_pieces(&samples, 201, piece_length),
                whole,
                "pieces of {piece_length}"
            );
        }
    }

    #[test]
    fn every_click_of_an_hour_is_one_peak_in_its_place() {
        // 1 h 0 min 1.005 s at 800 samples per second, a click at each second.
        let frame_count = 3_601 * 800 + 4;
        let slice_count = 360_101;
        let mut collector = PeakCollector::new(frame_count, slice_count);
        let mut next_frame = 0;
        while next_frame < frame_count {
            let end_frame = (next_frame + 1_021).min(frame_count);
            let piece: Vec<f32> = (next_frame..end_frame)
                .flat_map(|frame| [if frame % 800 == 0 { 1.0 } else { 0.0 }, 0.0])
                .collect();
            collector.read(&piece);
            next_frame = end_frame;
        }
        let peaks = collector.finish();
        assert_eq!(peaks.len(), slice_count);
        let clicks: Vec<usize> = (0..slice_count).filter(|slice| peaks[*slice] > 0).collect();
        assert_eq!(clicks.len(), 3_602);
        for (second, slice) in clicks.into_iter().enumerate() {
            assert!(slice.abs_diff(second * 100) <= 1, "{second} s: {slice}");
        }
    }

    /// A sound heard in each second whose number is even, whose ranges are
    /// noted.
    #[derive(Default)]
    struct EverySecondSecond {
        ranges: std::sync::Mutex<Vec<(f64, f64)>>,
    }

    impl MediaBackend for EverySecondSecond {
        fn probe(&self, _: &Path) -> Result<MediaAssetDescription, MediaError> {
            unreachable!("the sound is described by hand")
        }

        fn open_video_source(&self, _: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            unreachable!("sound only")
        }

        fn decode_audio_segment(
            &self,
            request: &AudioSegmentRequest,
        ) -> Result<kadr_media::AudioBuffer, MediaError> {
            let rate = request.output_sample_rate_in_hertz;
            self.ranges.lock().unwrap().push((
                request.source_start.as_seconds(),
                request.source_end.as_seconds(),
            ));
            let first_sample = sample_index_at(request.source_start, rate);
            let samples = (0..request.output_samples_per_channel)
                .flat_map(|index| {
                    let second = (first_sample + index) / rate as usize;
                    [if second.is_multiple_of(2) { 1.0 } else { 0.0 }; 2]
                })
                .collect();
            Ok(kadr_media::AudioBuffer::from_interleaved_stereo(
                rate, samples,
            ))
        }

        fn create_export_sink(
            &self,
            _: &kadr_media::ExportSinkSettings,
        ) -> Result<Box<dyn kadr_media::ExportSink>, MediaError> {
            unreachable!("nothing is exported")
        }
    }

    fn sound_lasting(duration: TimeSpan) -> MediaAssetDescription {
        MediaAssetDescription {
            kind: kadr_core::media_asset::MediaKind::Audio,
            duration: Some(duration),
            picture_size: None,
            frame_rate: None,
            audio_format: Some(kadr_core::media_asset::AudioFormat {
                sample_rate_in_hertz: 48_000,
                channel_count: 2,
            }),
            ..UnreliableVideos::description_of(Path::new("long.m4a"))
        }
    }

    #[test]
    fn a_long_sound_is_read_a_range_at_a_time_and_its_peaks_keep_their_places() {
        let backend = EverySecondSecond::default();
        let sound = sound_lasting(TimeSpan::from_milliseconds(1_801_005));
        let waveform = compute_waveform_peaks(&backend, &sound, 10).unwrap();
        // The rest goes with the last range, rather than making a short one.
        assert_eq!(
            *backend.ranges.lock().unwrap(),
            [(0.0, 600.0), (600.0, 1_200.0), (1_200.0, 1_801.005)]
        );
        assert_eq!(waveform.peaks.len(), 18_011);
        // The slices of a sound that is not a whole number of them are a hair
        // shorter: the ones at a second's edges hear both sides.
        for (index, peak) in waveform.peaks.iter().enumerate() {
            let place_in_second = index % 10;
            if (1..9).contains(&place_in_second) {
                let expected = if index / 10 % 2 == 0 { 255 } else { 0 };
                assert_eq!(*peak, expected, "peak {index}");
            }
        }
    }

    #[test]
    fn the_waveform_of_a_long_sound_nobody_waits_for_is_given_up() {
        let backend = EverySecondSecond::default();
        let sound = sound_lasting(TimeSpan::from_whole_seconds(3_600));
        let range_count = || backend.ranges.lock().unwrap().len();
        let waveform =
            compute_waveform_peaks_while(&backend, &sound, 10, || range_count() < 2).unwrap();
        assert_eq!(waveform, None);
        assert_eq!(range_count(), 2);

        let short = sound_lasting(TimeSpan::from_whole_seconds(20));
        let whole = compute_waveform_peaks_while(&backend, &short, 10, || true).unwrap();
        assert_eq!(
            whole.as_ref(),
            compute_waveform_peaks(&backend, &short, 10).ok().as_ref()
        );
    }

    #[test]
    fn a_sound_that_ends_early_is_silent_to_its_end() {
        let mut collector = PeakCollector::new(10, 5);
        collector.read(&[1.0; 6]);
        assert_eq!(collector.finish(), vec![255, 255, 0, 0, 0]);
    }

    #[test]
    fn a_partial_last_slice_counts() {
        let duration = TimeSpan::from_milliseconds(2_005);
        assert_eq!(peak_count_for(duration, 100), 201);
        assert_eq!(peak_count_for(TimeSpan::from_whole_seconds(2), 100), 200);
    }

    #[test]
    fn silence_gives_flat_peaks() {
        assert_eq!(peaks_in_pieces(&[0.0; 20], 5, 3), vec![0; 5]);
    }
}
