//! Finding the beats of a sound, without AI: classic onset detection, a tempo
//! from the onsets' regularity, and a beat tracker.
//!
//! 1. **Onset strength** (spectral flux; S. Dixon, "Onset detection revisited",
//!    DAFx 2006, and S. Böck et al., "Evaluating the online capabilities of onset
//!    detection methods", ISMIR 2012). The sound is cut into overlapping frames
//!    (64 ms, every 10 ms), each faded with a Hann window and turned into a
//!    spectrum. Magnitudes are compressed with `ln(1 + 100 × magnitude)`, so
//!    quiet instruments count too. The onset strength of a frame is how much the
//!    spectrum grew since the previous frame: the sum of the increases, decreases
//!    ignored. A drum hit, a plucked note or a syllable makes it jump.
//! 2. **Tempo** (D. P. W. Ellis, "Beat tracking by dynamic programming", Journal
//!    of New Music Research, 2007). The onset strength, minus its local average,
//!    is compared with itself shifted by every period between 0.27 s (220 beats
//!    per minute) and 1.5 s (40): the autocorrelation. Music repeats at its beat
//!    period. Each period's score is weighted towards 120 beats per minute (a
//!    log-normal preference 1.4 octaves wide), which settles the choice between
//!    a tempo and its double or half. If even the best period repeats too
//!    little, the sound has no steady tempo.
//! 3. **Beats** (Ellis 2007). With a tempo, dynamic programming finds the beat
//!    times that land on strong onsets while keeping a regular spacing: the best
//!    chain of beats ending at each frame is the frame's onset strength plus the
//!    best chain ending between half and twice a period earlier, minus a penalty
//!    for straying from the period. The best chain is followed back from the
//!    end. Without a tempo (speech, free rhythm), the beats are the clear peaks
//!    of the onset strength instead: higher than their surroundings by a margin,
//!    at least 100 ms apart.
//!
//! Each beat's time is refined between frames with a parabola through the
//! onset-strength peak, and its strength is that peak relative to the strongest
//! beat's. A frame's onset strength jumps as soon as the onset enters it, at
//! its end: a peak at a frame stands for an onset about one hop before that
//! frame's end.
//!
//! [`BeatDetector`] takes the sound piece by piece and keeps only the onset
//! strengths (100 values per second), so even an hour of sound needs little
//! memory.

use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

/// Length of each analysed frame.
const FRAME_DURATION_IN_SECONDS: f64 = 0.064;
/// Time between two frames: the onset strength's resolution.
const HOP_DURATION_IN_SECONDS: f64 = 0.010;
/// Magnitude compression: `ln(1 + LOG_COMPRESSION × magnitude)`.
const LOG_COMPRESSION: f32 = 100.0;
/// The local average removed from the onset strength before finding the tempo,
/// over this long.
const LOCAL_AVERAGE_DURATION_IN_SECONDS: f64 = 1.0;
/// The fastest tempo considered, in beats per minute.
const FASTEST_TEMPO_IN_BEATS_PER_MINUTE: f64 = 220.0;
/// The slowest tempo considered, in beats per minute.
const SLOWEST_TEMPO_IN_BEATS_PER_MINUTE: f64 = 40.0;
/// The preferred tempo, in beats per minute (Ellis 2007).
const PREFERRED_TEMPO_IN_BEATS_PER_MINUTE: f64 = 120.0;
/// Width of the tempo preference, in octaves (Ellis 2007).
const TEMPO_PREFERENCE_WIDTH_IN_OCTAVES: f64 = 1.4;
/// Below this normalised autocorrelation at the best period, the sound has no
/// steady tempo.
const SMALLEST_TEMPO_REGULARITY: f64 = 0.15;
/// How strongly the beat tracker keeps the beats a period apart (Ellis's
/// "tightness").
const BEAT_SPACING_TIGHTNESS: f64 = 100.0;
/// Without a tempo, an onset peak must stand this many standard deviations
/// above the local average to count.
const ONSET_PEAK_MARGIN_IN_DEVIATIONS: f32 = 1.0;
/// Without a tempo, the shortest time between two beats.
const SHORTEST_BEAT_GAP_IN_SECONDS: f64 = 0.1;
/// Beats at the start or the end weaker than this fraction of the average beat
/// are dropped: the tracker extends its chain into silence otherwise.
const WEAKEST_EDGE_BEAT_FRACTION: f32 = 0.2;

/// A beat found in the sound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetectedBeat {
    /// When the beat sounds, in seconds from the start of the sound.
    pub time_in_seconds: f64,
    /// How marked it is, from 0 to 1 (the strongest beat).
    pub strength_fraction: f32,
}

/// What [`BeatDetector`] found.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BeatDetection {
    /// The steady tempo, in beats per minute, or `None` when the sound has none.
    pub tempo_in_beats_per_minute: Option<f64>,
    /// The beats, in time order.
    pub beats: Vec<DetectedBeat>,
}

/// Finds the beats of mono sound given piece by piece.
pub struct BeatDetector {
    sample_rate_in_hertz: u32,
    frame_length: usize,
    hop_length: usize,
    window: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
    /// Samples received but not yet analysed (less than a frame past the last
    /// analysed frame's start).
    pending_samples: Vec<f32>,
    /// The previous frame's compressed magnitudes.
    previous_magnitudes: Option<Vec<f32>>,
    /// One onset strength per frame.
    onset_strengths: Vec<f32>,
}

impl std::fmt::Debug for BeatDetector {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BeatDetector")
            .field("sample_rate_in_hertz", &self.sample_rate_in_hertz)
            .field("frame_count", &self.onset_strengths.len())
            .finish_non_exhaustive()
    }
}

impl BeatDetector {
    /// A detector for mono sound at `sample_rate_in_hertz` (16 kHz is plenty).
    pub fn new(sample_rate_in_hertz: u32) -> Self {
        let rate = f64::from(sample_rate_in_hertz.max(1));
        let frame_length = ((FRAME_DURATION_IN_SECONDS * rate).round() as usize).max(16);
        let hop_length = ((HOP_DURATION_IN_SECONDS * rate).round() as usize).max(1);
        let window = (0..frame_length)
            .map(|index| {
                let phase = std::f64::consts::TAU * index as f64 / frame_length as f64;
                (0.5 - 0.5 * phase.cos()) as f32
            })
            .collect();
        Self {
            sample_rate_in_hertz,
            frame_length,
            hop_length,
            window,
            fft: FftPlanner::new().plan_fft_forward(frame_length),
            pending_samples: Vec::new(),
            previous_magnitudes: None,
            onset_strengths: Vec::new(),
        }
    }

    /// Adds the next piece of the sound.
    pub fn push_samples(&mut self, mono_samples: &[f32]) {
        self.pending_samples.extend_from_slice(mono_samples);
        let mut frame_start = 0;
        while frame_start + self.frame_length <= self.pending_samples.len() {
            let strength = self.onset_strength_of_frame(frame_start);
            self.onset_strengths.push(strength);
            frame_start += self.hop_length;
        }
        self.pending_samples.drain(..frame_start);
    }

    /// The beats of all the sound given.
    pub fn finish(mut self) -> BeatDetection {
        // The last samples, padded with silence into one more frame.
        if !self.pending_samples.is_empty() {
            self.pending_samples.resize(self.frame_length, 0.0);
            let strength = self.onset_strength_of_frame(0);
            self.onset_strengths.push(strength);
        }
        let frames_per_second = f64::from(self.sample_rate_in_hertz) / self.hop_length as f64;
        // An onset makes the flux jump in the first frame that contains it,
        // where it lies within the frame's last hop.
        let onset_delay_in_seconds = (self.frame_length - self.hop_length) as f64
            / f64::from(self.sample_rate_in_hertz.max(1));
        beats_from_onset_strengths(
            &self.onset_strengths,
            frames_per_second,
            onset_delay_in_seconds,
        )
    }

    /// The spectral flux between the frame at `frame_start` of the pending
    /// samples and the previous frame.
    fn onset_strength_of_frame(&mut self, frame_start: usize) -> f32 {
        let mut spectrum: Vec<Complex<f32>> = self.pending_samples
            [frame_start..frame_start + self.frame_length]
            .iter()
            .zip(&self.window)
            .map(|(sample, weight)| Complex::new(sample * weight, 0.0))
            .collect();
        self.fft.process(&mut spectrum);
        let magnitudes: Vec<f32> = spectrum[..self.frame_length / 2 + 1]
            .iter()
            .map(|bin| (1.0 + LOG_COMPRESSION * bin.norm()).ln())
            .collect();
        let flux = match &self.previous_magnitudes {
            Some(previous) => magnitudes
                .iter()
                .zip(previous)
                .map(|(now, before)| (now - before).max(0.0))
                .sum(),
            None => 0.0,
        };
        self.previous_magnitudes = Some(magnitudes);
        flux
    }
}

/// Finds the beats of `mono_samples` at once.
pub fn detect_beats(mono_samples: &[f32], sample_rate_in_hertz: u32) -> BeatDetection {
    let mut detector = BeatDetector::new(sample_rate_in_hertz);
    detector.push_samples(mono_samples);
    detector.finish()
}

/// Steps 2 and 3, on the onset strengths.
fn beats_from_onset_strengths(
    onset_strengths: &[f32],
    frames_per_second: f64,
    onset_delay_in_seconds: f64,
) -> BeatDetection {
    if onset_strengths.len() < 3 || onset_strengths.iter().all(|&strength| strength <= 0.0) {
        return BeatDetection::default();
    }
    let above_local_average = without_local_average(
        onset_strengths,
        (LOCAL_AVERAGE_DURATION_IN_SECONDS * frames_per_second).round() as usize,
    );
    let period_in_frames = steady_period_in_frames(&above_local_average, frames_per_second);
    let beat_frames = match period_in_frames {
        Some(period) => track_beats(&above_local_average, period),
        None => clear_onset_peaks(
            onset_strengths,
            &above_local_average,
            (SHORTEST_BEAT_GAP_IN_SECONDS * frames_per_second).round() as usize,
        ),
    };
    let refined: Vec<(f64, f32)> = beat_frames
        .iter()
        .map(|&frame| refined_peak(onset_strengths, frame))
        .collect();
    let strongest = refined
        .iter()
        .map(|&(_, strength)| strength)
        .fold(0.0_f32, f32::max);
    let average =
        refined.iter().map(|&(_, strength)| strength).sum::<f32>() / refined.len().max(1) as f32;
    let weakest_kept_at_edges = average * WEAKEST_EDGE_BEAT_FRACTION;
    let first_kept = refined
        .iter()
        .position(|&(_, strength)| strength >= weakest_kept_at_edges)
        .unwrap_or(refined.len());
    let last_kept = refined
        .iter()
        .rposition(|&(_, strength)| strength >= weakest_kept_at_edges)
        .map_or(0, |position| position + 1);
    let beats = refined
        .get(first_kept..last_kept.max(first_kept))
        .unwrap_or_default()
        .iter()
        .map(|&(frame, strength)| DetectedBeat {
            time_in_seconds: (frame / frames_per_second + onset_delay_in_seconds).max(0.0),
            strength_fraction: if strongest > 0.0 {
                (strength / strongest).clamp(0.0, 1.0)
            } else {
                0.0
            },
        })
        .collect();
    BeatDetection {
        tempo_in_beats_per_minute: period_in_frames.map(|period| 60.0 * frames_per_second / period),
        beats,
    }
}

/// The values minus their average over `window_length` around each, negative
/// results set to zero.
fn without_local_average(values: &[f32], window_length: usize) -> Vec<f32> {
    let half = (window_length / 2).max(1);
    let mut prefix_sums = Vec::with_capacity(values.len() + 1);
    prefix_sums.push(0.0_f64);
    for &value in values {
        let last = prefix_sums.last().copied().unwrap_or(0.0);
        prefix_sums.push(last + f64::from(value));
    }
    (0..values.len())
        .map(|index| {
            let start = index.saturating_sub(half);
            let end = (index + half + 1).min(values.len());
            let average = (prefix_sums[end] - prefix_sums[start]) / (end - start) as f64;
            (f64::from(values[index]) - average).max(0.0) as f32
        })
        .collect()
}

/// The beat period in frames (fractional), or `None` without a steady tempo.
fn steady_period_in_frames(envelope: &[f32], frames_per_second: f64) -> Option<f64> {
    let shortest = (frames_per_second * 60.0 / FASTEST_TEMPO_IN_BEATS_PER_MINUTE).floor() as usize;
    let longest = (frames_per_second * 60.0 / SLOWEST_TEMPO_IN_BEATS_PER_MINUTE).ceil() as usize;
    if envelope.len() < longest * 2 || shortest < 2 {
        return None;
    }
    let mean = envelope.iter().map(|&value| f64::from(value)).sum::<f64>() / envelope.len() as f64;
    let centred: Vec<f64> = envelope
        .iter()
        .map(|&value| f64::from(value) - mean)
        .collect();
    let autocorrelation = |lag: usize| -> f64 {
        centred[lag..]
            .iter()
            .zip(&centred)
            .map(|(later, earlier)| later * earlier)
            .sum::<f64>()
            / (centred.len() - lag) as f64
    };
    let energy = autocorrelation(0);
    if energy <= 0.0 {
        return None;
    }
    let preferred_period = frames_per_second * 60.0 / PREFERRED_TEMPO_IN_BEATS_PER_MINUTE;
    let correlations: Vec<f64> = (shortest - 1..=longest + 1).map(autocorrelation).collect();
    let weighted = |lag: usize| {
        let octaves_away =
            (lag as f64 / preferred_period).log2() / TEMPO_PREFERENCE_WIDTH_IN_OCTAVES;
        correlations[lag + 1 - shortest] * (-0.5 * octaves_away * octaves_away).exp()
    };
    let best_lag = (shortest..=longest)
        .max_by(|&first, &second| weighted(first).total_cmp(&weighted(second)))?;
    let regularity = correlations[best_lag + 1 - shortest] / energy;
    if regularity < SMALLEST_TEMPO_REGULARITY {
        return None;
    }
    // Between whole frames: a parabola through the peak and its neighbours.
    let (before, at, after) = (
        correlations[best_lag - shortest],
        correlations[best_lag + 1 - shortest],
        correlations[best_lag + 2 - shortest],
    );
    let curvature = before - 2.0 * at + after;
    let offset = if curvature < 0.0 {
        (0.5 * (before - after) / curvature).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    Some(best_lag as f64 + offset)
}

/// Ellis's dynamic programming: the frames of the best chain of beats about
/// `period` apart through strong onsets. A chain may start anywhere: a beat
/// whose predecessor would fall before the sound's start counts that
/// predecessor as silence (as librosa does).
fn track_beats(envelope: &[f32], period: f64) -> Vec<usize> {
    let deviation = envelope
        .iter()
        .map(|&value| f64::from(value) * f64::from(value))
        .sum::<f64>()
        .sqrt()
        / (envelope.len() as f64).sqrt();
    let normalised: Vec<f64> = envelope
        .iter()
        .map(|&value| f64::from(value) / deviation.max(f64::MIN_POSITIVE))
        .collect();
    let nearest_gap = (period / 2.0).round().max(1.0) as usize;
    let farthest_gap = (period * 2.0).round() as usize;
    let mut scores = normalised.clone();
    let mut previous_beat: Vec<Option<usize>> = vec![None; envelope.len()];
    for frame in 0..envelope.len() {
        let mut best: Option<(f64, Option<usize>)> = None;
        for gap in nearest_gap..=farthest_gap.max(nearest_gap) {
            let earlier = frame.checked_sub(gap);
            let earlier_score = earlier.map_or(0.0, |earlier| scores[earlier]);
            let penalty = (gap as f64 / period).ln();
            let score = earlier_score - BEAT_SPACING_TIGHTNESS * penalty * penalty;
            if best.is_none_or(|(best_score, _)| score > best_score) {
                best = Some((score, earlier));
            }
        }
        if let Some((best_score, earlier)) = best {
            scores[frame] = normalised[frame] + best_score;
            previous_beat[frame] = earlier;
        }
    }
    // The chain ends on the best-scoring frame of the last period.
    let last_period_start = envelope
        .len()
        .saturating_sub(period.round().max(1.0) as usize);
    let Some(mut frame) = (last_period_start..envelope.len())
        .max_by(|&first, &second| scores[first].total_cmp(&scores[second]))
    else {
        return Vec::new();
    };
    let mut beats = vec![frame];
    while let Some(earlier) = previous_beat[frame] {
        beats.push(earlier);
        frame = earlier;
    }
    beats.reverse();
    beats
}

/// Without a tempo: the frames whose onset strength is a local maximum standing
/// clearly above its surroundings, at least `shortest_gap` frames apart.
fn clear_onset_peaks(
    onset_strengths: &[f32],
    above_local_average: &[f32],
    shortest_gap: usize,
) -> Vec<usize> {
    let count = above_local_average.len() as f32;
    let mean = above_local_average.iter().sum::<f32>() / count;
    let deviation = (above_local_average
        .iter()
        .map(|value| (value - mean) * (value - mean))
        .sum::<f32>()
        / count)
        .sqrt();
    let threshold = mean + ONSET_PEAK_MARGIN_IN_DEVIATIONS * deviation;
    let neighbourhood = shortest_gap.max(1);
    let mut peaks: Vec<usize> = Vec::new();
    for frame in 0..onset_strengths.len() {
        if above_local_average[frame] <= threshold {
            continue;
        }
        let start = frame.saturating_sub(neighbourhood);
        let end = (frame + neighbourhood + 1).min(onset_strengths.len());
        let is_highest = onset_strengths[start..end]
            .iter()
            .enumerate()
            .all(|(offset, &other)| {
                let other_frame = start + offset;
                other < onset_strengths[frame]
                    || (other == onset_strengths[frame] && other_frame >= frame)
            });
        if is_highest
            && peaks
                .last()
                .is_none_or(|&last| frame - last >= shortest_gap)
        {
            peaks.push(frame);
        }
    }
    peaks
}

/// The onset peak nearest `frame` (within two frames), as a fractional frame
/// and its strength.
fn refined_peak(onset_strengths: &[f32], frame: usize) -> (f64, f32) {
    let start = frame.saturating_sub(2);
    let end = (frame + 3).min(onset_strengths.len());
    let peak = (start..end)
        .max_by(|&first, &second| onset_strengths[first].total_cmp(&onset_strengths[second]))
        .unwrap_or(frame);
    let strength = onset_strengths[peak];
    if peak == 0 || peak + 1 >= onset_strengths.len() {
        return (peak as f64, strength);
    }
    let (before, at, after) = (
        f64::from(onset_strengths[peak - 1]),
        f64::from(strength),
        f64::from(onset_strengths[peak + 1]),
    );
    let curvature = before - 2.0 * at + after;
    let offset = if curvature < 0.0 {
        (0.5 * (before - after) / curvature).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    (peak as f64 + offset, strength)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: u32 = 16_000;

    /// Repeatable noise in −1…1.
    struct Noise(u32);

    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
        }
    }

    fn silence(seconds: f64) -> Vec<f32> {
        vec![0.0; (seconds * f64::from(SAMPLE_RATE)) as usize]
    }

    /// Adds `sound` into `track` starting at `seconds`.
    fn add_at(track: &mut [f32], seconds: f64, sound: &[f32]) {
        let start = (seconds * f64::from(SAMPLE_RATE)).round() as usize;
        for (offset, value) in sound.iter().enumerate() {
            if let Some(slot) = track.get_mut(start + offset) {
                *slot += value;
            }
        }
    }

    /// A metronome click: 20 ms of a 2 kHz tone, quickly fading.
    fn click() -> Vec<f32> {
        (0..320)
            .map(|index| {
                let time = index as f32 / SAMPLE_RATE as f32;
                0.8 * (std::f32::consts::TAU * 2_000.0 * time).sin() * (-time * 200.0).exp()
            })
            .collect()
    }

    /// A kick drum: a sine falling from 150 to 50 Hz, fading over 0.3 s.
    fn kick() -> Vec<f32> {
        let mut phase = 0.0_f32;
        (0..4_800)
            .map(|index| {
                let time = index as f32 / SAMPLE_RATE as f32;
                let frequency = 50.0 + 100.0 * (-time * 30.0).exp();
                phase += std::f32::consts::TAU * frequency / SAMPLE_RATE as f32;
                0.9 * phase.sin() * (-time * 12.0).exp()
            })
            .collect()
    }

    /// A noise burst fading with `decay_per_second`, at `level`.
    fn burst(noise: &mut Noise, seconds: f64, decay_per_second: f32, level: f32) -> Vec<f32> {
        (0..(seconds * f64::from(SAMPLE_RATE)) as usize)
            .map(|index| {
                let time = index as f32 / SAMPLE_RATE as f32;
                level * noise.next() * (-time * decay_per_second).exp()
            })
            .collect()
    }

    /// Asserts that `beats` fall on `expected_times` (in seconds), within
    /// `tolerance_in_seconds`, for at least `share` of the expected times.
    fn assert_beats_on(
        beats: &[DetectedBeat],
        expected_times: &[f64],
        tolerance_in_seconds: f64,
        share: f64,
    ) {
        let hit = expected_times
            .iter()
            .filter(|&&expected| {
                beats
                    .iter()
                    .any(|beat| (beat.time_in_seconds - expected).abs() <= tolerance_in_seconds)
            })
            .count();
        assert!(
            hit as f64 >= share * expected_times.len() as f64,
            "{hit} of {} expected beats found: {:?}",
            expected_times.len(),
            beats
                .iter()
                .map(|beat| beat.time_in_seconds)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_click_track_gives_its_tempo_and_every_click() {
        for tempo in [90.0, 120.0, 150.0] {
            let period = 60.0 / tempo;
            let mut track = silence(12.0);
            let clicks: Vec<f64> = (0..)
                .map(|index| 0.5 + index as f64 * period)
                .take_while(|&time| time < 11.5)
                .collect();
            for &time in &clicks {
                add_at(&mut track, time, &click());
            }

            let detection = detect_beats(&track, SAMPLE_RATE);

            let found_tempo = detection.tempo_in_beats_per_minute.unwrap();
            assert!(
                (found_tempo - tempo).abs() < tempo * 0.02,
                "{tempo} BPM: found {found_tempo}"
            );
            assert_beats_on(&detection.beats, &clicks, 0.02, 1.0);
            // No beat between the clicks.
            assert!(detection.beats.len() <= clicks.len() + 1, "{tempo} BPM");
        }
    }

    #[test]
    fn music_gives_its_beat_not_its_eighth_notes() {
        // 100 beats per minute: a kick on every beat, a snare on beats 2 and 4,
        // hi-hats on every eighth note, a bass note held through each bar.
        let tempo = 100.0;
        let beat = 60.0 / tempo;
        let mut noise = Noise(0x9e37_79b9);
        let mut track = silence(17.0);
        let beats: Vec<f64> = (0..27).map(|index| 1.0 + index as f64 * beat).collect();
        for (index, &time) in beats.iter().enumerate() {
            add_at(&mut track, time, &kick());
            if index % 2 == 1 {
                let snare = burst(&mut noise, 0.2, 25.0, 0.5);
                add_at(&mut track, time, &snare);
            }
            for eighth in [0.0, beat / 2.0] {
                let hat = burst(&mut noise, 0.05, 120.0, 0.25);
                add_at(&mut track, time + eighth, &hat);
            }
            if index % 4 == 0 {
                let frequency = [55.0_f32, 73.4, 65.4, 49.0][(index / 4) % 4];
                let bass: Vec<f32> = (0..(beat * 4.0 * f64::from(SAMPLE_RATE)) as usize)
                    .map(|sample| {
                        0.2 * (std::f32::consts::TAU * frequency * sample as f32
                            / SAMPLE_RATE as f32)
                            .sin()
                    })
                    .collect();
                add_at(&mut track, time, &bass);
            }
        }

        let detection = detect_beats(&track, SAMPLE_RATE);

        let found_tempo = detection.tempo_in_beats_per_minute.unwrap();
        assert!((found_tempo - tempo).abs() < 2.0, "found {found_tempo}");
        assert_beats_on(&detection.beats, &beats[1..beats.len() - 1], 0.03, 0.9);
        // Not the off-beat hi-hats.
        let off_beats: Vec<f64> = beats.iter().map(|time| time + beat / 2.0).collect();
        let on_off_beats = detection
            .beats
            .iter()
            .filter(|found| {
                off_beats
                    .iter()
                    .any(|off| (found.time_in_seconds - off).abs() < 0.05)
            })
            .count();
        assert!(on_off_beats <= 2, "{on_off_beats} beats on off-beats");
        // The strongest beats are kicks with snares (beats 2 and 4).
        assert!(
            detection
                .beats
                .iter()
                .all(|beat| (0.0..=1.0).contains(&beat.strength_fraction))
        );
    }

    #[test]
    fn sound_without_a_steady_tempo_gives_its_clear_onsets() {
        // Irregular hits, like syllables or knocks.
        let times = [0.4, 1.1, 1.35, 2.6, 3.0, 4.45, 5.2, 6.9, 7.15, 8.8];
        let mut noise = Noise(0x1357_9bdf);
        let mut track = silence(10.0);
        for &time in &times {
            let hit = burst(&mut noise, 0.15, 30.0, 0.6);
            add_at(&mut track, time, &hit);
        }

        let detection = detect_beats(&track, SAMPLE_RATE);

        assert_eq!(detection.tempo_in_beats_per_minute, None);
        assert_beats_on(&detection.beats, &times, 0.02, 1.0);
        assert!(
            detection.beats.len() <= times.len() + 1,
            "{:?}",
            detection.beats
        );
    }

    #[test]
    fn silence_has_no_beat_and_pieces_give_the_same_answer() {
        assert_eq!(
            detect_beats(&silence(3.0), SAMPLE_RATE),
            BeatDetection::default()
        );
        assert_eq!(detect_beats(&[], SAMPLE_RATE), BeatDetection::default());

        let mut track = silence(8.0);
        for index in 0..15 {
            add_at(&mut track, 0.25 + f64::from(index) * 0.5, &click());
        }
        let at_once = detect_beats(&track, SAMPLE_RATE);
        let mut detector = BeatDetector::new(SAMPLE_RATE);
        for piece in track.chunks(3_001) {
            detector.push_samples(piece);
        }
        assert_eq!(detector.finish(), at_once);
    }
}
