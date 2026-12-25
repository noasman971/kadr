//! Finding the silent parts of a media file's sound.
//!
//! The sound is decoded piece by piece (mono, at [`ANALYSIS_SAMPLE_RATE_IN_HERTZ`])
//! and fed to `kadr_vision`'s [`SoundLevelMeter`], so even a long file never sits
//! whole in memory. The silences come back as times in the file.
//!
//! Decoding is nearly all the work, and depends on no setting: an interface where
//! settings are tried one after the other keeps the levels measured in a
//! [`SoundLevelCache`], and only the first search reads the file (decision record
//! 0077).

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kadr_core::clip::PlaybackSpeed;
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_media::audio_buffer::{sample_index_at, span_of_sample_count};
use kadr_media::{AudioSegmentRequest, MediaBackend, MediaError};
pub use kadr_vision::silence_detection::{
    DEFAULT_MINIMUM_SILENCE_IN_SECONDS, DEFAULT_SILENCE_THRESHOLD_IN_DECIBELS,
    SilenceDetectionSettings,
};
use kadr_vision::silence_detection::{SoundLevelMeter, WindowLevels};

use crate::proxies::SourceFingerprint;

/// Loudness is measured on sound resampled to 16 kHz: plenty for levels (speech
/// energy lies below 8 kHz) and three times less work than 48 kHz.
pub const ANALYSIS_SAMPLE_RATE_IN_HERTZ: u32 = 16_000;

/// Length of each decoded piece of sound.
const DECODED_PIECE_LENGTH: TimeSpan = TimeSpan::from_whole_seconds(30);

/// A silent part of a file, in times measured from the start of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SilentPart {
    /// Where the silence starts.
    pub start: Timestamp,
    /// Where it ends (excluded).
    pub end: Timestamp,
}

/// How loud a part of a file's sound is, window by window: enough to find its
/// silences with any setting.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundLevels {
    source_start: Timestamp,
    source_end: Timestamp,
    windows: WindowLevels,
}

impl SoundLevels {
    /// The silences `settings` describe, in file time, in order.
    pub fn silent_parts(&self, settings: SilenceDetectionSettings) -> Vec<SilentPart> {
        let time_of_sample = |sample| {
            self.source_start + span_of_sample_count(sample, ANALYSIS_SAMPLE_RATE_IN_HERTZ)
        };
        self.windows
            .silent_ranges(settings)
            .into_iter()
            .map(|range| SilentPart {
                start: time_of_sample(range.start_sample),
                end: time_of_sample(range.end_sample).min(self.source_end),
            })
            .collect()
    }
}

/// Finds the silences in `source_start`..`source_end` of the file's sound.
///
/// # Errors
///
/// Fails when the file cannot be opened or has no sound.
pub fn find_silent_parts(
    backend: &dyn MediaBackend,
    file_path: &Path,
    source_start: Timestamp,
    source_end: Timestamp,
    settings: SilenceDetectionSettings,
) -> Result<Vec<SilentPart>, MediaError> {
    let mut reading = LevelReading::new(source_start, source_end);
    while reading.has_more() {
        reading.read_next_piece(backend, file_path)?;
    }
    Ok(reading.finish().silent_parts(settings))
}

/// Measures the sound in `source_start`..`source_end` of the file: what
/// [`SoundLevels::silent_parts`] finds silences in. After each decoded piece,
/// `keep_going` receives the fraction measured (0 to 1) and returns `false` to
/// stop. Returns `None` when stopped.
///
/// # Errors
///
/// Fails when the file cannot be opened or has no sound.
pub fn measure_sound_levels(
    backend: &dyn MediaBackend,
    file_path: &Path,
    source_start: Timestamp,
    source_end: Timestamp,
    mut keep_going: impl FnMut(f64) -> bool,
) -> Result<Option<SoundLevels>, MediaError> {
    let mut reading = LevelReading::new(source_start, source_end);
    while reading.has_more() {
        reading.read_next_piece(backend, file_path)?;
        if !keep_going(reading.fraction_read()) {
            return Ok(None);
        }
    }
    Ok(Some(reading.finish()))
}

/// A file's sound, measured a piece at a time. Stopped, it can go on later from
/// where it was.
#[derive(Debug)]
struct LevelReading {
    source_start: Timestamp,
    source_end: Timestamp,
    /// Where the next piece starts.
    next_start: Timestamp,
    meter: SoundLevelMeter,
}

impl LevelReading {
    fn new(source_start: Timestamp, source_end: Timestamp) -> Self {
        Self {
            source_start,
            source_end,
            next_start: source_start,
            meter: SoundLevelMeter::new(ANALYSIS_SAMPLE_RATE_IN_HERTZ),
        }
    }

    fn has_more(&self) -> bool {
        self.next_start < self.source_end
    }

    /// Decodes and measures the next [`DECODED_PIECE_LENGTH`].
    fn read_next_piece(
        &mut self,
        backend: &dyn MediaBackend,
        file_path: &Path,
    ) -> Result<(), MediaError> {
        let piece_start = self.next_start;
        let piece_end = piece_start
            .checked_add(DECODED_PIECE_LENGTH)
            .unwrap_or(self.source_end)
            .min(self.source_end);
        let first_sample = sample_index_at(piece_start, ANALYSIS_SAMPLE_RATE_IN_HERTZ);
        let end_sample = sample_index_at(piece_end, ANALYSIS_SAMPLE_RATE_IN_HERTZ);
        let piece = backend.decode_audio_segment(&AudioSegmentRequest {
            file_path: file_path.to_path_buf(),
            source_start: piece_start,
            source_end: piece_end,
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: ANALYSIS_SAMPLE_RATE_IN_HERTZ,
            output_samples_per_channel: end_sample.saturating_sub(first_sample),
        })?;
        self.meter.push_samples(&piece.to_mono());
        self.next_start = piece_end;
        Ok(())
    }

    /// How much of the sound was measured, from 0 to 1.
    fn fraction_read(&self) -> f64 {
        let span_from_start =
            |end: Timestamp| end.span_since(self.source_start).unwrap_or(TimeSpan::ZERO);
        span_from_start(self.next_start).fraction_of(span_from_start(self.source_end))
    }

    fn finish(self) -> SoundLevels {
        SoundLevels {
            source_start: self.source_start,
            source_end: self.source_end,
            windows: self.meter.finish(),
        }
    }
}

/// How many sounds a [`SoundLevelCache`] keeps: the clips tried one after the
/// other. About 3 MB per hour of sound each.
const MOST_SOUNDS_KEPT: usize = 4;

/// The sound levels measured lately, so that a second search in the same part of
/// the same file reads nothing.
///
/// A search stopped half way leaves what it measured: the next one goes on from
/// there. A file changed on disk is another file ([`SourceFingerprint`]): it is
/// measured again.
#[derive(Debug, Default)]
pub struct SoundLevelCache {
    /// Most recently used last.
    kept: Mutex<Vec<(MeasuredPart, KeptLevels)>>,
    /// Held while a sound is measured. A search that replaces another one waits
    /// for it to stop, a piece at most, and goes on with what it leaves.
    measuring: Mutex<()>,
}

/// A part of a file as it was when it was measured.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MeasuredPart {
    file: SourceFingerprint,
    source_start: Timestamp,
    source_end: Timestamp,
}

#[derive(Debug)]
enum KeptLevels {
    Whole(Arc<SoundLevels>),
    Unfinished(LevelReading),
}

impl SoundLevelCache {
    /// The levels [`measure_sound_levels`] gives, measured only if they are not
    /// kept. `keep_going` is asked before each piece, and once they are there.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be opened or has no sound.
    pub fn levels_of(
        &self,
        backend: &dyn MediaBackend,
        file_path: &Path,
        source_start: Timestamp,
        source_end: Timestamp,
        mut keep_going: impl FnMut(f64) -> bool,
    ) -> Result<Option<Arc<SoundLevels>>, MediaError> {
        // A file whose version cannot be told is never kept.
        let Ok(file) = SourceFingerprint::of(file_path) else {
            let levels =
                measure_sound_levels(backend, file_path, source_start, source_end, keep_going)?;
            return Ok(levels.map(Arc::new));
        };
        let part = MeasuredPart {
            file,
            source_start,
            source_end,
        };
        let levels = match self.whole_levels_of(&part) {
            Some(levels) => levels,
            None => {
                let _one_at_a_time = lock(&self.measuring);
                match self.measure_what_is_left(part, backend, file_path, &mut keep_going)? {
                    Some(levels) => levels,
                    None => return Ok(None),
                }
            }
        };
        Ok(keep_going(1.0).then_some(levels))
    }

    /// Measures `part`, from where a stopped search left it. Called with
    /// `measuring` held.
    fn measure_what_is_left(
        &self,
        part: MeasuredPart,
        backend: &dyn MediaBackend,
        file_path: &Path,
        keep_going: &mut dyn FnMut(f64) -> bool,
    ) -> Result<Option<Arc<SoundLevels>>, MediaError> {
        // The search this one waited for may have measured it all.
        if let Some(levels) = self.whole_levels_of(&part) {
            return Ok(Some(levels));
        }
        let mut reading = self
            .take_unfinished(&part)
            .unwrap_or_else(|| LevelReading::new(part.source_start, part.source_end));
        while reading.has_more() {
            // Asked before each piece: this search may have been replaced while
            // it waited.
            if !keep_going(reading.fraction_read()) {
                self.keep(part, KeptLevels::Unfinished(reading));
                return Ok(None);
            }
            reading.read_next_piece(backend, file_path)?;
        }
        let levels = Arc::new(reading.finish());
        self.keep(part, KeptLevels::Whole(Arc::clone(&levels)));
        Ok(Some(levels))
    }

    /// The levels of `part` if they are kept whole, marked most recently used.
    fn whole_levels_of(&self, part: &MeasuredPart) -> Option<Arc<SoundLevels>> {
        let mut kept = lock(&self.kept);
        let position = kept.iter().position(|(kept_part, _)| kept_part == part)?;
        let KeptLevels::Whole(levels) = &kept.get(position)?.1 else {
            return None;
        };
        let levels = Arc::clone(levels);
        let entry = kept.remove(position);
        kept.push(entry);
        Some(levels)
    }

    /// Takes out what a stopped search left of `part`.
    fn take_unfinished(&self, part: &MeasuredPart) -> Option<LevelReading> {
        let mut kept = lock(&self.kept);
        let position = kept.iter().position(|(kept_part, levels)| {
            kept_part == part && matches!(levels, KeptLevels::Unfinished(_))
        })?;
        match kept.remove(position).1 {
            KeptLevels::Unfinished(reading) => Some(reading),
            KeptLevels::Whole(_) => None,
        }
    }

    fn keep(&self, part: MeasuredPart, levels: KeptLevels) {
        let mut kept = lock(&self.kept);
        if kept.len() >= MOST_SOUNDS_KEPT {
            kept.remove(0);
        }
        kept.push((part, levels));
    }
}

/// A panic while a lock was held leaves what it guards whole: each change is one
/// step.
fn lock<Guarded>(mutex: &Mutex<Guarded>) -> MutexGuard<'_, Guarded> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use kadr_core::media_asset::MediaAssetDescription;
    use kadr_core::time::FrameRate;
    use kadr_media::test_patterns::{BeepPattern, TestVideoDescription, write_test_video};
    use kadr_media::{AudioBuffer, ExportSink, ExportSinkSettings, VideoFrameSource};

    use super::*;
    use crate::test_media::test_media_backend;

    /// Encoding and decoding sound shifts edges by a few milliseconds.
    const EDGE_TOLERANCE: TimeSpan = TimeSpan::from_milliseconds(30);

    fn assert_close(found: Timestamp, expected_in_milliseconds: u64) {
        let expected = Timestamp::from_milliseconds(expected_in_milliseconds);
        assert!(
            found.ticks().abs_diff(expected.ticks()) <= EDGE_TOLERANCE.ticks(),
            "{found} instead of {expected}"
        );
    }

    /// A sound quiet every other second, which counts the pieces decoded.
    #[derive(Default)]
    struct CountedSound {
        decoded_starts: Mutex<Vec<f64>>,
    }

    impl CountedSound {
        /// Where the pieces decoded since the last call start, in seconds.
        fn pieces_decoded(&self) -> Vec<f64> {
            std::mem::take(&mut *lock(&self.decoded_starts))
        }
    }

    impl MediaBackend for CountedSound {
        fn probe(&self, _: &Path) -> Result<MediaAssetDescription, MediaError> {
            unreachable!("nothing asks what the file is")
        }

        fn open_video_source(&self, _: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            unreachable!("sound only")
        }

        fn decode_audio_segment(
            &self,
            request: &AudioSegmentRequest,
        ) -> Result<AudioBuffer, MediaError> {
            lock(&self.decoded_starts).push(request.source_start.as_seconds());
            let rate = request.output_sample_rate_in_hertz;
            let first_sample = sample_index_at(request.source_start, rate);
            let samples = (0..request.output_samples_per_channel)
                .flat_map(|index| {
                    let second = (first_sample + index) / rate as usize;
                    [if second.is_multiple_of(2) { 0.3 } else { 0.001 }; 2]
                })
                .collect();
            Ok(AudioBuffer::from_interleaved_stereo(rate, samples))
        }

        fn create_export_sink(
            &self,
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            unreachable!("nothing is exported")
        }
    }

    /// The first 100 seconds of the file, measured in pieces of 30 s.
    fn levels_of_100_seconds(
        cache: &SoundLevelCache,
        backend: &CountedSound,
        file_path: &Path,
        keep_going: impl FnMut(f64) -> bool,
    ) -> Option<Arc<SoundLevels>> {
        let end = Timestamp::from_whole_seconds(100);
        cache
            .levels_of(backend, file_path, Timestamp::ZERO, end, keep_going)
            .unwrap()
    }

    /// A file for the cache to recognise: only its name, length and date matter.
    fn file_in(folder: &Path) -> std::path::PathBuf {
        let file_path = folder.join("sound.m4a");
        std::fs::write(&file_path, b"first version").unwrap();
        file_path
    }

    #[test]
    fn a_sound_is_measured_once_whatever_the_settings_tried() {
        let folder = tempfile::tempdir().unwrap();
        let file_path = file_in(folder.path());
        let (cache, backend) = (SoundLevelCache::default(), CountedSound::default());
        let mut fractions = Vec::new();
        let first = levels_of_100_seconds(&cache, &backend, &file_path, |fraction| {
            fractions.push(fraction);
            true
        })
        .unwrap();
        assert_eq!(backend.pieces_decoded(), [0.0, 30.0, 60.0, 90.0]);
        assert_eq!(fractions, [0.0, 0.3, 0.6, 0.9, 1.0]);

        let again = levels_of_100_seconds(&cache, &backend, &file_path, |_| true).unwrap();
        assert!(backend.pieces_decoded().is_empty(), "nothing is read again");
        assert!(Arc::ptr_eq(&first, &again));

        let end = Timestamp::from_whole_seconds(100);
        for threshold_in_decibels in [-70.0, -40.0, -20.0, -5.0] {
            let settings = SilenceDetectionSettings {
                threshold_in_decibels,
                ..SilenceDetectionSettings::default()
            };
            assert_eq!(
                again.silent_parts(settings),
                find_silent_parts(&backend, &file_path, Timestamp::ZERO, end, settings).unwrap()
            );
        }

        // Another part of the file has other windows.
        backend.pieces_decoded();
        let start = Timestamp::from_whole_seconds(5);
        cache
            .levels_of(&backend, &file_path, start, end, |_| true)
            .unwrap();
        assert_eq!(backend.pieces_decoded(), [5.0, 35.0, 65.0, 95.0]);
    }

    #[test]
    fn a_stopped_search_leaves_what_it_measured_to_the_next_one() {
        let folder = tempfile::tempdir().unwrap();
        let file_path = file_in(folder.path());
        let (cache, backend) = (SoundLevelCache::default(), CountedSound::default());
        let stopped = levels_of_100_seconds(&cache, &backend, &file_path, |done| done < 0.5);
        assert!(stopped.is_none());
        assert_eq!(backend.pieces_decoded(), [0.0, 30.0]);

        let next = levels_of_100_seconds(&cache, &backend, &file_path, |_| true).unwrap();
        assert_eq!(backend.pieces_decoded(), [60.0, 90.0]);
        let end = Timestamp::from_whole_seconds(100);
        let at_once = measure_sound_levels(&backend, &file_path, Timestamp::ZERO, end, |_| true);
        assert_eq!(Some(next.as_ref()), at_once.unwrap().as_ref());
    }

    #[test]
    fn a_search_that_replaces_another_waits_for_it_and_measures_nothing_twice() {
        let folder = tempfile::tempdir().unwrap();
        let file_path = file_in(folder.path());
        let (cache, backend) = (SoundLevelCache::default(), CountedSound::default());
        let (started, has_started) = std::sync::mpsc::channel();
        let (go_on, may_go_on) = std::sync::mpsc::channel::<()>();
        let (cache, backend, file_path) = (&cache, &backend, &file_path);
        std::thread::scope(|scope| {
            // It owns its end of both channels.
            let first = scope.spawn(move || {
                levels_of_100_seconds(cache, backend, file_path, |done| {
                    if done > 0.0 {
                        return false;
                    }
                    started.send(()).unwrap();
                    may_go_on.recv().unwrap();
                    true
                })
            });
            has_started.recv().unwrap();
            let second =
                scope.spawn(|| levels_of_100_seconds(cache, backend, file_path, |_| true).unwrap());
            go_on.send(()).unwrap();
            assert!(first.join().unwrap().is_none());
            second.join().unwrap();
        });
        assert_eq!(backend.pieces_decoded(), [0.0, 30.0, 60.0, 90.0]);
    }

    #[test]
    fn a_file_replaced_under_the_same_name_is_measured_again() {
        let folder = tempfile::tempdir().unwrap();
        let file_path = file_in(folder.path());
        let (cache, backend) = (SoundLevelCache::default(), CountedSound::default());
        levels_of_100_seconds(&cache, &backend, &file_path, |_| true).unwrap();
        backend.pieces_decoded();
        std::fs::write(&file_path, b"another recording").unwrap();
        levels_of_100_seconds(&cache, &backend, &file_path, |_| true).unwrap();
        assert_eq!(backend.pieces_decoded().len(), 4);
    }

    #[test]
    fn only_the_last_sounds_are_kept() {
        let folder = tempfile::tempdir().unwrap();
        let file_path = file_in(folder.path());
        let (cache, backend) = (SoundLevelCache::default(), CountedSound::default());
        let measure_from = |second| {
            let start = Timestamp::from_whole_seconds(second);
            let end = Timestamp::from_whole_seconds(100);
            cache
                .levels_of(&backend, &file_path, start, end, |_| true)
                .unwrap();
            backend.pieces_decoded().len()
        };
        for second in 80..80 + MOST_SOUNDS_KEPT as u64 {
            assert_eq!(measure_from(second), 1);
        }
        assert_eq!(measure_from(80), 0, "still kept, and now the last used");
        assert_eq!(measure_from(99), 1);
        assert_eq!(measure_from(80), 0);
        assert_eq!(measure_from(81), 1, "the first one used made room");
        assert_eq!(lock(&cache.kept).len(), MOST_SOUNDS_KEPT);
    }

    #[test]
    fn a_file_whose_version_cannot_be_told_is_measured_each_time() {
        let (cache, backend) = (SoundLevelCache::default(), CountedSound::default());
        for _ in 0..2 {
            levels_of_100_seconds(&cache, &backend, Path::new("missing.m4a"), |_| true).unwrap();
            assert_eq!(backend.pieces_decoded().len(), 4);
        }
        assert!(lock(&cache.kept).is_empty());
    }

    #[test]
    fn the_silences_between_beeps_are_found_in_file_time() {
        let folder = tempfile::tempdir().unwrap();
        let file_path = folder.path().join("beeps.mp4");
        let backend = test_media_backend();
        let duration = TimeSpan::from_whole_seconds(3);
        write_test_video(
            &backend,
            &TestVideoDescription {
                output_path: file_path.clone(),
                width_in_pixels: 160,
                height_in_pixels: 120,
                frame_rate: FrameRate::FPS_25,
                duration,
                audio_sample_rate_in_hertz: 48_000,
                sound: BeepPattern::every_second(
                    880.0,
                    0.5,
                    duration,
                    TimeSpan::from_milliseconds(200),
                ),
            },
        )
        .unwrap();

        // From 0.4 s: the beeps at 1 s and 2 s, and the silences around them.
        let silences = find_silent_parts(
            &backend,
            &file_path,
            Timestamp::from_milliseconds(400),
            Timestamp::ZERO + duration,
            SilenceDetectionSettings::default(),
        )
        .unwrap();
        assert_eq!(silences.len(), 3, "{silences:?}");
        assert_close(silences[0].start, 400);
        assert_close(silences[0].end, 1_000);
        assert_close(silences[1].start, 1_200);
        assert_close(silences[1].end, 2_000);
        assert_close(silences[2].start, 2_200);
        assert_eq!(silences[2].end, Timestamp::ZERO + duration);
    }
}
