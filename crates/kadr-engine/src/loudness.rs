//! Loudness: measuring how loud a clip sounds (EBU R128, in LUFS) and the
//! volume that brings it to a target.
//!
//! The measure follows ITU-R BS.1770-4, as EBU R128 asks: the sound goes
//! through the "K" filter (a high shelf that weighs the ear's sensitivity, then
//! a high pass), its power is taken over 400 ms blocks overlapping by 75 %,
//! blocks quieter than −70 LUFS are left out, then those more than 10 LU below
//! the average of the rest, and the integrated loudness is the power of what
//! remains. It is computed here, in Rust, so it gives the same figure on every
//! platform; FFmpeg's `ebur128` filter agrees within 0.1 LU.
//!
//! A clip is measured as it sounds in the edit, with its volume (animated or
//! not), its sound fades, its sound effects and the pitch choice of its speed
//! (phase 8p), but not its track's mute. Normalising scales its
//! volume (every keyframe alike, so a fade keeps its shape) by the factor that
//! brings it to the target, within the volume's limit of 4 (+12 dB).
//!
//! Decision record: `docs/decisions/0086-loudness-normalisation.md`.

use std::f64::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use kadr_core::clip::{AnimatableProperty, Clip, ClipContent};
use kadr_core::commands::{EditCommand, ScaleClipVolume};
use kadr_core::error::EditError;
use kadr_core::ids::ClipId;
use kadr_core::project::Project;
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_core::validation::reason_clip_has_no_sound;
use kadr_media::audio_buffer::sample_index_at;
use kadr_media::{AudioBuffer, AudioSegmentRequest, MediaBackend, MediaError};

use crate::clip_sound::clip_sound_recipe;
use crate::export::audio_mixer::clip_gain;

/// The usual target for sound published online (YouTube, Spotify, TikTok…).
pub const DEFAULT_TARGET_LOUDNESS_IN_LUFS: f64 = -14.0;
/// The quietest and loudest targets accepted, in LUFS. −23 is the European
/// broadcast standard, −16 a common podcast target.
pub const TARGET_LOUDNESS_RANGE_IN_LUFS: (f64, f64) = (-40.0, -5.0);

/// Clips are measured at this rate, whatever the project's.
pub const MEASUREMENT_SAMPLE_RATE_IN_HERTZ: u32 = 48_000;

/// Blocks quieter than this are silence, left out of the measure.
const ABSOLUTE_GATE_IN_LUFS: f64 = -70.0;
/// Blocks this far below the average of the others are left out too.
const RELATIVE_GATE_IN_LU: f64 = -10.0;
/// BS.1770's offset, which makes a 1 kHz tone read its level in dBFS.
const LOUDNESS_OFFSET_IN_DECIBELS: f64 = -0.691;
/// A block lasts four steps of 100 ms (400 ms, 75 % overlap).
const STEPS_PER_BLOCK: usize = 4;
/// Clips are decoded this much at a time, so a long one never sits whole in memory.
const DECODED_PIECE_LENGTH: TimeSpan = TimeSpan::from_whole_seconds(30);

/// The most clips measured at once.
const MOST_CLIPS_MEASURED_AT_ONCE: usize = if cfg!(target_os = "android") { 2 } else { 4 };

/// How often a measure asks whether to go on while no clip ends.
const STOP_CHECK_INTERVAL: Duration = Duration::from_millis(100);

/// One second-order filter section (transposed direct form II).
#[derive(Debug, Clone, Copy)]
struct Biquad {
    numerator: [f64; 3],
    /// `a1` and `a2`; `a0` is 1.
    denominator: [f64; 2],
    state: [f64; 2],
}

impl Biquad {
    fn new(numerator: [f64; 3], denominator: [f64; 2]) -> Self {
        Self {
            numerator,
            denominator,
            state: [0.0; 2],
        }
    }

    fn process(&mut self, input: f64) -> f64 {
        let [b0, b1, b2] = self.numerator;
        let [a1, a2] = self.denominator;
        let output = b0 * input + self.state[0];
        self.state[0] = b1 * input - a1 * output + self.state[1];
        self.state[1] = b2 * input - a2 * output;
        output
    }
}

/// The two stages of BS.1770's K filter at `sample_rate`: the high shelf, then
/// the high pass. The coefficients are derived from the analogue filters, so
/// any sample rate works (at 48 kHz they are the standard's own figures).
fn k_weighting_filters(sample_rate: u32) -> [Biquad; 2] {
    let sample_rate = f64::from(sample_rate);
    // High shelf: +4 dB above about 1.7 kHz.
    let shelf_frequency = 1_681.974_450_955_533;
    let shelf_gain_in_decibels = 3.999_843_853_973_347;
    let shelf_quality = 0.707_175_236_955_419_6;
    let k = (PI * shelf_frequency / sample_rate).tan();
    let high_gain = 10_f64.powf(shelf_gain_in_decibels / 20.0);
    let band_gain = high_gain.powf(0.499_666_774_154_541_6);
    let a0 = 1.0 + k / shelf_quality + k * k;
    let shelf = Biquad::new(
        [
            (high_gain + band_gain * k / shelf_quality + k * k) / a0,
            2.0 * (k * k - high_gain) / a0,
            (high_gain - band_gain * k / shelf_quality + k * k) / a0,
        ],
        [
            2.0 * (k * k - 1.0) / a0,
            (1.0 - k / shelf_quality + k * k) / a0,
        ],
    );
    // High pass: the "revised low-frequency B" curve, about 38 Hz.
    let pass_frequency = 38.135_470_876_024_44;
    let pass_quality = 0.500_327_037_323_877_3;
    let k = (PI * pass_frequency / sample_rate).tan();
    let a0 = 1.0 + k / pass_quality + k * k;
    let high_pass = Biquad::new(
        [1.0, -2.0, 1.0],
        [
            2.0 * (k * k - 1.0) / a0,
            (1.0 - k / pass_quality + k * k) / a0,
        ],
    );
    [shelf, high_pass]
}

/// Measures the integrated loudness of stereo sound given piece by piece.
#[derive(Debug, Clone)]
pub struct LoudnessMeter {
    /// The K filters of the left and right channels.
    channel_filters: [[Biquad; 2]; 2],
    /// Samples per channel in a 100 ms step.
    step_length: usize,
    /// Sum of the filtered squares of both channels in the current step.
    current_step_power: f64,
    /// Samples per channel in the current step so far.
    current_step_length: usize,
    /// The power sum of each completed 100 ms step.
    step_powers: Vec<f64>,
}

impl LoudnessMeter {
    /// A meter for sound at `sample_rate`.
    pub fn new(sample_rate: u32) -> Self {
        let filters = k_weighting_filters(sample_rate);
        Self {
            channel_filters: [filters, filters],
            step_length: (sample_rate as usize / 10).max(1),
            current_step_power: 0.0,
            current_step_length: 0,
            step_powers: Vec::new(),
        }
    }

    /// Adds interleaved stereo samples, each frame multiplied by
    /// `gain_of_frame(index)` (`index` counts from the start of this piece).
    pub fn push_interleaved_stereo(
        &mut self,
        interleaved_samples: &[f32],
        gain_of_frame: impl Fn(usize) -> f32,
    ) {
        let (frames, _) = interleaved_samples.as_chunks::<2>();
        for (frame_index, frame) in frames.iter().enumerate() {
            let gain = f64::from(gain_of_frame(frame_index));
            let mut frame_power = 0.0;
            for (channel, &sample) in frame.iter().enumerate() {
                let [shelf, high_pass] = &mut self.channel_filters[channel];
                let filtered = high_pass.process(shelf.process(f64::from(sample) * gain));
                frame_power += filtered * filtered;
            }
            self.current_step_power += frame_power;
            self.current_step_length += 1;
            if self.current_step_length == self.step_length {
                self.step_powers.push(self.current_step_power);
                self.current_step_power = 0.0;
                self.current_step_length = 0;
            }
        }
    }

    /// The integrated loudness of everything pushed, in LUFS, or `None` when
    /// nothing is louder than −70 LUFS (silence) or the sound is shorter than
    /// one 400 ms block.
    pub fn integrated_loudness_in_lufs(&self) -> Option<f64> {
        let samples_per_block = (self.step_length * STEPS_PER_BLOCK) as f64;
        let block_powers: Vec<f64> = self
            .step_powers
            .windows(STEPS_PER_BLOCK)
            .map(|steps| steps.iter().sum::<f64>() / samples_per_block)
            .collect();
        let loud_enough: Vec<f64> = block_powers
            .into_iter()
            .filter(|&power| loudness_of_power(power) > ABSOLUTE_GATE_IN_LUFS)
            .collect();
        let relative_gate = loudness_of_power(mean(&loud_enough)?) + RELATIVE_GATE_IN_LU;
        let kept: Vec<f64> = loud_enough
            .into_iter()
            .filter(|&power| loudness_of_power(power) > relative_gate)
            .collect();
        Some(loudness_of_power(mean(&kept)?))
    }
}

fn loudness_of_power(power: f64) -> f64 {
    if power <= 0.0 {
        return f64::NEG_INFINITY;
    }
    LOUDNESS_OFFSET_IN_DECIBELS + 10.0 * power.log10()
}

fn mean(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

/// The integrated loudness of a whole stereo buffer, in LUFS (see
/// [`LoudnessMeter::integrated_loudness_in_lufs`]).
pub fn integrated_loudness_of(sound: &AudioBuffer) -> Option<f64> {
    let mut meter = LoudnessMeter::new(sound.sample_rate_in_hertz());
    meter.push_interleaved_stereo(sound.interleaved_samples(), |_| 1.0);
    meter.integrated_loudness_in_lufs()
}

/// Why a clip's loudness could not be measured.
#[derive(Debug, thiserror::Error)]
pub enum LoudnessError {
    /// The clip does not exist or plays no sound.
    #[error(transparent)]
    Edit(#[from] EditError),
    /// Its sound could not be decoded.
    #[error(transparent)]
    Media(#[from] MediaError),
    /// The measure was stopped.
    #[error("the loudness measure was stopped")]
    Stopped,
}

/// How loud a clip sounds, measured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipLoudness {
    /// The clip.
    pub clip_id: ClipId,
    /// Its integrated loudness with its volume and fades, or `None` when it is
    /// silent (or shorter than 0.4 s).
    pub integrated_loudness_in_lufs: Option<f64>,
}

/// The clips of `project` that play sound, in timeline order: the ones
/// "normalise every clip" measures. Clips whose volume is 0 everywhere (a video
/// whose sound was extracted) are left out: they are silent on purpose.
pub fn clips_with_sound(project: &Project) -> Vec<ClipId> {
    let mut clips: Vec<&Clip> = project
        .timeline()
        .all_clips()
        .map(|(_, clip)| clip)
        .filter(|clip| reason_clip_has_no_sound(project, clip).is_none())
        .filter(|clip| clip.volume_multiplier.all_values().any(|value| value > 0.0))
        .collect();
    clips.sort_by_key(|clip| (clip.timeline_start, clip.id));
    clips.into_iter().map(|clip| clip.id).collect()
}

/// Measures each of `clip_ids`, several at once. After each clip, and several
/// times per second meanwhile, `keep_going` receives the fraction measured, from
/// 0 to 1, and returns `false` to stop: the clips being measured are then left at
/// the next piece of sound.
///
/// # Errors
///
/// When a clip does not exist or has no sound, its sound cannot be decoded
/// (the first such clip of `clip_ids` is reported), or the measure was stopped.
pub fn measure_clips_loudness(
    project: &Project,
    backend: &dyn MediaBackend,
    clip_ids: &[ClipId],
    mut keep_going: impl FnMut(f64) -> bool,
) -> Result<Vec<ClipLoudness>, LoudnessError> {
    let mut clips = Vec::with_capacity(clip_ids.len());
    for &clip_id in clip_ids {
        let (_, clip) = project.require_clip(clip_id)?;
        if let Some(reason) = reason_clip_has_no_sound(project, clip) {
            return Err(EditError::ClipHasNoSound { clip_id, reason }.into());
        }
        clips.push(clip);
    }
    let thread_count = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(MOST_CLIPS_MEASURED_AT_ONCE)
        .min(clips.len());
    let next_clip = AtomicUsize::new(0);
    let is_stopped = AtomicBool::new(false);
    thread::scope(|scope| {
        let (sender, measures) = mpsc::channel();
        for _ in 0..thread_count {
            let sender = sender.clone();
            let (clips, next_clip, is_stopped) = (&clips, &next_clip, &is_stopped);
            scope.spawn(move || {
                loop {
                    // Each thread takes the next clip, in order.
                    let index = next_clip.fetch_add(1, Ordering::Relaxed);
                    let Some(clip) = clips.get(index) else {
                        return;
                    };
                    let measure = measure_clip(project, backend, clip, &|| {
                        !is_stopped.load(Ordering::Relaxed)
                    });
                    if sender.send((index, measure)).is_err() {
                        return;
                    }
                }
            });
        }
        drop(sender);
        let start_no_other_clip = || next_clip.store(clips.len(), Ordering::Relaxed);
        let measures =
            collect_measures(&measures, clips.len(), &mut keep_going, start_no_other_clip);
        // Before the threads are waited for. After a failure, those clips are all
        // measured already.
        if matches!(measures, Err(LoudnessError::Stopped)) {
            is_stopped.store(true, Ordering::Relaxed);
        }
        measures
    })
    .map(|measures| {
        clip_ids
            .iter()
            .zip(measures)
            .map(|(&clip_id, integrated_loudness_in_lufs)| ClipLoudness {
                clip_id,
                integrated_loudness_in_lufs,
            })
            .collect()
    })
}

/// The measures of `clip_count` clips, in their order, received as they come
/// with their number. Calls `start_no_other_clip` when one fails or the measure
/// stops.
fn collect_measures(
    received: &Receiver<(usize, Result<Option<f64>, MediaError>)>,
    clip_count: usize,
    keep_going: &mut impl FnMut(f64) -> bool,
    start_no_other_clip: impl Fn(),
) -> Result<Vec<Option<f64>>, LoudnessError> {
    let mut measures = vec![None; clip_count];
    let mut first_failure: Option<(usize, MediaError)> = None;
    let mut done_count = 0;
    loop {
        match received.recv_timeout(STOP_CHECK_INTERVAL) {
            Ok((index, Ok(measure))) => {
                measures[index] = measure;
                done_count += 1;
            }
            // The clips before this one were started: they may still fail, too.
            Ok((index, Err(error))) => {
                start_no_other_clip();
                if first_failure
                    .as_ref()
                    .is_none_or(|(failed, _)| index < *failed)
                {
                    first_failure = Some((index, error));
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            // Every thread ended.
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if !keep_going(done_count as f64 / clip_count as f64) {
            start_no_other_clip();
            return Err(LoudnessError::Stopped);
        }
    }
    match first_failure {
        Some((_, error)) => Err(error.into()),
        None => Ok(measures),
    }
}

/// The integrated loudness of one clip as it sounds in the edit. Whatever it
/// gives once `keep_going` says no is not a measure.
fn measure_clip(
    project: &Project,
    backend: &dyn MediaBackend,
    clip: &Clip,
    keep_going: &dyn Fn() -> bool,
) -> Result<Option<f64>, MediaError> {
    let ClipContent::Media(segment) = &clip.content else {
        return Ok(None);
    };
    let Some(media_asset) = project.media_asset(segment.media_asset_id) else {
        return Ok(None);
    };
    let sample_rate = MEASUREMENT_SAMPLE_RATE_IN_HERTZ;
    let gain = clip_gain(clip, sample_rate);
    let mut meter = LoudnessMeter::new(sample_rate);
    // Sound effects need the clip's sound whole (an echo repeats what came
    // before), as the export makes it: measure that sound.
    if let Some(recipe) = clip_sound_recipe(project, clip, sample_rate)
        .filter(|recipe| recipe.processes_the_decoded_sound())
    {
        if let Some(sound) = recipe.render_while(backend, keep_going)? {
            meter.push_interleaved_stereo(sound.interleaved_samples(), &gain);
        }
        return Ok(meter.integrated_loudness_in_lufs());
    }
    let clip_duration = clip.timeline_duration();
    let mut piece_start = TimeSpan::ZERO;
    while piece_start < clip_duration && keep_going() {
        let piece_end = (piece_start + DECODED_PIECE_LENGTH).min(clip_duration);
        let first_sample = sample_index_at(Timestamp::ZERO + piece_start, sample_rate);
        let end_sample = sample_index_at(Timestamp::ZERO + piece_end, sample_rate);
        let source_at = |offset: TimeSpan| {
            segment.source_start + segment.speed.source_span_for_timeline_span(offset)
        };
        let piece = backend.decode_audio_segment(&AudioSegmentRequest {
            file_path: media_asset.description.file_path.clone(),
            source_start: source_at(piece_start),
            source_end: source_at(piece_end).min(segment.source_end),
            speed: segment.speed,
            output_sample_rate_in_hertz: sample_rate,
            output_samples_per_channel: end_sample.saturating_sub(first_sample),
        })?;
        meter.push_interleaved_stereo(piece.interleaved_samples(), |frame| {
            gain(first_sample + frame)
        });
        piece_start = piece_end;
    }
    Ok(meter.integrated_loudness_in_lufs())
}

/// What normalising one clip does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoudnessCorrection {
    /// The clip.
    pub clip_id: ClipId,
    /// Its loudness before, in LUFS, or `None` when it is silent: it is then
    /// left as it is.
    pub measured_loudness_in_lufs: Option<f64>,
    /// What its volume is multiplied by (1 when silent).
    pub volume_factor: f32,
    /// Its loudness after, in LUFS: the target, unless the volume reached its
    /// limit of 4 (400 %).
    pub corrected_loudness_in_lufs: Option<f64>,
    /// The target could not be reached: the volume would have gone past 4.
    pub is_limited_by_maximum_volume: bool,
}

/// The volume factor that brings each measured clip to `target_in_lufs`.
pub fn plan_loudness_corrections(
    project: &Project,
    measures: &[ClipLoudness],
    target_in_lufs: f64,
) -> Vec<LoudnessCorrection> {
    let (_, highest_volume) = AnimatableProperty::Volume.allowed_range();
    measures
        .iter()
        .map(|measure| {
            let Some(measured) = measure.integrated_loudness_in_lufs else {
                return LoudnessCorrection {
                    clip_id: measure.clip_id,
                    measured_loudness_in_lufs: None,
                    volume_factor: 1.0,
                    corrected_loudness_in_lufs: None,
                    is_limited_by_maximum_volume: false,
                };
            };
            let wanted_factor = 10_f64.powf((target_in_lufs - measured) / 20.0) as f32;
            let loudest_volume = project
                .require_clip(measure.clip_id)
                .map(|(_, clip)| clip.volume_multiplier.all_values().fold(0.0_f32, f32::max))
                .unwrap_or(1.0);
            // An animated volume is scaled as a whole: its loudest value stops at
            // the limit, so the others keep their proportion to it.
            let largest_factor = if loudest_volume > 0.0 {
                highest_volume / loudest_volume
            } else {
                f32::INFINITY
            };
            let is_limited = wanted_factor > largest_factor;
            let volume_factor = wanted_factor.min(largest_factor);
            LoudnessCorrection {
                clip_id: measure.clip_id,
                measured_loudness_in_lufs: Some(measured),
                volume_factor,
                corrected_loudness_in_lufs: Some(
                    measured + 20.0 * f64::from(volume_factor).log10(),
                ),
                is_limited_by_maximum_volume: is_limited,
            }
        })
        .collect()
}

/// The commands applying `corrections` (one per clip whose volume changes), to
/// run as one undo step.
pub fn loudness_correction_commands(
    corrections: &[LoudnessCorrection],
) -> Vec<Box<dyn EditCommand>> {
    corrections
        .iter()
        .filter(|correction| correction.measured_loudness_in_lufs.is_some())
        .filter(|correction| (correction.volume_factor - 1.0).abs() > f32::EPSILON)
        .map(|correction| {
            Box::new(ScaleClipVolume::new(
                correction.clip_id,
                correction.volume_factor,
            )) as Box<dyn EditCommand>
        })
        .collect()
}

/// Whether `target_in_lufs` is a target the tools accept.
pub fn is_accepted_target(target_in_lufs: f64) -> bool {
    let (quietest, loudest) = TARGET_LOUDNESS_RANGE_IN_LUFS;
    target_in_lufs.is_finite() && (quietest..=loudest).contains(&target_in_lufs)
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;
    use std::path::Path;

    use kadr_core::commands::{
        AddClip, AddEffect, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition,
    };
    use kadr_core::effect::EffectKind;
    use kadr_core::history::EditSession;
    use kadr_core::media_asset::{AudioFormat, MediaAssetDescription, MediaKind};
    use kadr_core::project::ProjectSettings;
    use kadr_core::sound_effect::Echo;
    use kadr_core::timeline::TrackKind;
    use kadr_media::{ExportSink, ExportSinkSettings, VideoFrameSource};

    use super::*;

    /// A stereo sine of `amplitude` (peak, 1 = full scale) at `frequency`.
    fn stereo_sine(frequency: f64, amplitude: f64, seconds: f64, sample_rate: u32) -> AudioBuffer {
        let frame_count = (seconds * f64::from(sample_rate)) as usize;
        let samples = (0..frame_count)
            .flat_map(|frame| {
                let time = frame as f64 / f64::from(sample_rate);
                let value = (amplitude * (2.0 * PI * frequency * time).sin()) as f32;
                [value, value]
            })
            .collect();
        AudioBuffer::from_interleaved_stereo(sample_rate, samples)
    }

    fn amplitude_of_decibels(decibels: f64) -> f64 {
        10_f64.powf(decibels / 20.0)
    }

    #[test]
    fn the_k_filter_has_the_standard_coefficients_at_48_khz() {
        let [shelf, high_pass] = k_weighting_filters(48_000);
        let close = |found: f64, expected: f64| (found - expected).abs() < 1e-9;
        assert!(close(shelf.numerator[0], 1.535_124_859_586_97));
        assert!(close(shelf.numerator[1], -2.691_696_189_406_38));
        assert!(close(shelf.numerator[2], 1.198_392_810_852_85));
        assert!(close(shelf.denominator[0], -1.690_659_293_182_41));
        assert!(close(shelf.denominator[1], 0.732_480_774_215_85));
        assert!(close(high_pass.denominator[0], -1.990_047_454_833_98));
        assert!(close(high_pass.denominator[1], 0.990_072_250_366_21));
    }

    /// EBU Tech 3341, cases 1 and 2: a 1 kHz stereo tone at −23 dBFS (and −33)
    /// measures −23 LUFS (−33) within 0.1 LU, at 48 and 44.1 kHz.
    #[test]
    fn a_1_khz_tone_reads_its_level() {
        for sample_rate in [48_000, 44_100] {
            for level in [-23.0, -33.0] {
                let tone = stereo_sine(1_000.0, amplitude_of_decibels(level), 20.0, sample_rate);
                let loudness = integrated_loudness_of(&tone).unwrap();
                assert!(
                    (loudness - level).abs() < 0.1,
                    "{loudness} LUFS instead of {level} at {sample_rate} Hz"
                );
            }
        }
    }

    /// EBU Tech 3341, case 3: −36, −23, −36 dBFS tones (10, 60, 10 s): the
    /// quiet parts are left out by the relative gate, −23 LUFS.
    #[test]
    fn quiet_parts_are_left_out_by_the_relative_gate() {
        let sample_rate = 48_000;
        let mut meter = LoudnessMeter::new(sample_rate);
        for (level, seconds) in [(-36.0, 10.0), (-23.0, 60.0), (-36.0, 10.0)] {
            let tone = stereo_sine(1_000.0, amplitude_of_decibels(level), seconds, sample_rate);
            meter.push_interleaved_stereo(tone.interleaved_samples(), |_| 1.0);
        }
        let loudness = meter.integrated_loudness_in_lufs().unwrap();
        assert!((loudness - -23.0).abs() < 0.1, "{loudness}");
    }

    #[test]
    fn silence_and_very_short_sounds_have_no_loudness() {
        let silence = AudioBuffer::silence(48_000, 48_000 * 3);
        assert_eq!(integrated_loudness_of(&silence), None);
        let short_tone = stereo_sine(1_000.0, 0.5, 0.3, 48_000);
        assert_eq!(integrated_loudness_of(&short_tone), None);
    }

    #[test]
    fn a_gain_given_per_frame_changes_the_loudness_by_as_much() {
        let tone = stereo_sine(1_000.0, amplitude_of_decibels(-20.0), 5.0, 48_000);
        let mut meter = LoudnessMeter::new(48_000);
        meter.push_interleaved_stereo(tone.interleaved_samples(), |_| 0.5);
        let loudness = meter.integrated_loudness_in_lufs().unwrap();
        // Half the amplitude is 6 dB quieter.
        assert!((loudness - (-20.0 - 6.0206)).abs() < 0.1, "{loudness}");
    }

    #[test]
    fn measures_received_out_of_order_are_put_back_in_order() {
        let (sender, received) = mpsc::channel();
        for index in [2, 0, 1] {
            sender.send((index, Ok(Some(index as f64)))).unwrap();
        }
        drop(sender);
        let mut fractions = Vec::new();
        let measures = collect_measures(
            &received,
            3,
            &mut |fraction| {
                fractions.push(fraction);
                true
            },
            || panic!("nothing failed"),
        )
        .unwrap();
        assert_eq!(measures, [Some(0.0), Some(1.0), Some(2.0)]);
        assert_eq!(fractions, [1.0 / 3.0, 2.0 / 3.0, 1.0]);
    }

    #[test]
    fn the_first_clip_that_fails_is_reported_and_no_other_starts() {
        let failure = |name: &str| {
            Err(MediaError::NoAudioStream {
                file_path: name.into(),
            })
        };
        let (sender, received) = mpsc::channel();
        sender.send((0, Ok(None))).unwrap();
        sender.send((3, failure("later.wav"))).unwrap();
        sender.send((1, failure("first.wav"))).unwrap();
        sender.send((2, Ok(None))).unwrap();
        drop(sender);
        let stops = std::cell::Cell::new(0);
        let mut calls = 0;
        let error = collect_measures(
            &received,
            9,
            &mut |_| {
                calls += 1;
                true
            },
            || stops.set(stops.get() + 1),
        )
        .unwrap_err();
        assert!(error.to_string().contains("first.wav"), "{error}");
        // Asked at each clip all the same: the measure can still be stopped.
        assert_eq!((calls, stops.get()), (4, 2));
    }

    #[test]
    fn a_stopped_measure_waits_for_no_other_clip() {
        let (sender, received) = mpsc::channel();
        sender.send((0, Ok(None))).unwrap();
        // `sender` stays: a thread that waited for it would never end.
        let stops = std::cell::Cell::new(0);
        let result = collect_measures(&received, 2, &mut |_| false, || stops.set(1));
        assert!(matches!(result, Err(LoudnessError::Stopped)));
        assert_eq!(stops.get(), 1);
        drop(sender);
    }

    /// Silent files that take a while to decode, a second at a time.
    #[derive(Default)]
    struct SlowFiles {
        seconds_decoded: AtomicUsize,
    }

    impl MediaBackend for SlowFiles {
        fn probe(&self, _: &Path) -> Result<MediaAssetDescription, MediaError> {
            unreachable!("the project is described by hand")
        }

        fn open_video_source(&self, _: &Path) -> Result<Box<dyn VideoFrameSource>, MediaError> {
            unreachable!("sound only")
        }

        fn decode_audio_segment(
            &self,
            request: &AudioSegmentRequest,
        ) -> Result<AudioBuffer, MediaError> {
            let mut samples = Vec::new();
            self.stream_audio_segment(request, &mut |second| samples.extend_from_slice(second))?;
            Ok(AudioBuffer::from_interleaved_stereo(
                request.output_sample_rate_in_hertz,
                samples,
            ))
        }

        fn stream_audio_segment_while(
            &self,
            request: &AudioSegmentRequest,
            on_samples: &mut dyn FnMut(&[f32]) -> ControlFlow<()>,
        ) -> Result<(), MediaError> {
            let silence = vec![0.0; request.output_samples_per_channel * 2];
            for second in silence.chunks(2 * request.output_sample_rate_in_hertz as usize) {
                thread::sleep(Duration::from_millis(2));
                self.seconds_decoded.fetch_add(1, Ordering::Relaxed);
                if on_samples(second).is_break() {
                    break;
                }
            }
            Ok(())
        }

        fn create_export_sink(
            &self,
            _: &ExportSinkSettings,
        ) -> Result<Box<dyn ExportSink>, MediaError> {
            unreachable!("nothing is exported")
        }
    }

    /// A clip of 900 seconds of sound, and its number.
    fn session_with_a_long_sound() -> (EditSession, ClipId) {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Audio, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let media_id = session
            .execute(ImportMedia::new(MediaAssetDescription {
                file_path: "long.wav".into(),
                display_name: "long.wav".to_string(),
                kind: MediaKind::Audio,
                duration: Some(TimeSpan::from_whole_seconds(900)),
                picture_size: None,
                frame_rate: None,
                audio_format: Some(AudioFormat {
                    sample_rate_in_hertz: MEASUREMENT_SAMPLE_RATE_IN_HERTZ,
                    channel_count: 2,
                }),
            }))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let clip_id = session
            .execute(AddClip::media(
                track_id,
                media_id,
                Timestamp::ZERO,
                Timestamp::ZERO + TimeSpan::from_whole_seconds(900),
                Timestamp::ZERO,
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        (session, clip_id)
    }

    #[test]
    fn a_stopped_measure_leaves_a_long_clip_where_it_is() {
        let (mut session, clip_id) = session_with_a_long_sound();
        // First the clip as it is, read in pieces, then with an effect, read whole.
        for has_an_effect in [false, true] {
            if has_an_effect {
                let echo = EffectKind::Echo(Echo {
                    delay_in_seconds: 0.3,
                    feedback_fraction: 0.3,
                    volume_fraction: 0.5,
                });
                session.execute(AddEffect::new(clip_id, echo)).unwrap();
            }
            let backend = SlowFiles::default();
            let mut fractions = Vec::new();
            let result =
                measure_clips_loudness(session.project(), &backend, &[clip_id], |fraction| {
                    fractions.push(fraction);
                    false
                });
            assert!(matches!(result, Err(LoudnessError::Stopped)));
            // Asked while the clip was being read, which stopped there.
            assert_eq!(fractions, [0.0]);
            let seconds_decoded = backend.seconds_decoded.load(Ordering::Relaxed);
            assert!(seconds_decoded < 900, "the whole clip was read");
        }
    }

    #[test]
    fn targets_outside_the_range_are_refused() {
        assert!(is_accepted_target(DEFAULT_TARGET_LOUDNESS_IN_LUFS));
        assert!(is_accepted_target(-23.0));
        assert!(!is_accepted_target(0.0));
        assert!(!is_accepted_target(f64::NAN));
    }
}
