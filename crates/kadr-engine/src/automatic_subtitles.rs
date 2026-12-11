//! Subtitles made from the speech in the timeline's sound, on the computer
//! (decision record 0057).
//!
//! [`transcribe_timeline`] mixes the timeline's sound exactly like the export
//! ([`TimelineSoundMixer`]), at whisper's 16 kHz and in mono, recognises the
//! speech with [`kadr_speech`], and turns what was said into cues placed on the
//! timeline. [`add_transcript_to_project`] then makes a new subtitle track of
//! them, or replaces a track's cues over the transcribed range, in one undo step.
//!
//! Models are downloaded only when an interface asks, after the user agreed: see
//! [`SpeechModelStore::download`].
//!
//! A transcription runs on a copy of the project while the user (or Claude)
//! may keep editing. Its cues are timeline times, so before they are added the
//! interface checks with [`SoundLayout`] that the sound heard has not moved.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

use kadr_core::clip::{ClipContent, PlaybackDirection, PlaybackSpeed};
use kadr_core::commands::{CreatedObject, ReplaceSubtitleCues};
use kadr_core::error::EditError;
use kadr_core::history::Transaction;
use kadr_core::ids::{ClipId, MediaAssetId, TrackId};
use kadr_core::project::Project;
use kadr_core::speed_ramp::SpeedRamp;
use kadr_core::subtitle::{SubtitleStyle, TimedSubtitleCue};
use kadr_core::time::{TimeRange, TimeSpan, Timestamp};
use kadr_media::audio_buffer::sample_index_at;
use kadr_media::{MediaBackend, MediaError};
pub use kadr_speech::model_store::SPEECH_MODELS_FOLDER_VARIABLE;
pub use kadr_speech::models::MODEL_SOURCE_DESCRIPTION;
pub use kadr_speech::{
    DownloadProgress, RecognitionError, SpeechModel, SpeechModelError, SpeechModelStore,
    is_known_language,
};
use kadr_speech::{
    RecognitionSettings, SPEECH_SAMPLE_RATE_IN_HERTZ, SpeechRecognizer, SpokenSegment,
};

use crate::subtitle_files::{AddedSubtitleTrack, add_subtitle_track_with_cues};
use crate::timeline_sound::TimelineSoundMixer;

/// Longest cue on a landscape or square canvas, in characters: two lines.
const MAXIMUM_CHARACTERS_PER_CUE_LANDSCAPE: u32 = 84;
/// Longest cue on a vertical canvas, where words must stay big: one or two
/// short lines.
const MAXIMUM_CHARACTERS_PER_CUE_VERTICAL: u32 = 42;

/// The sound is mixed in pieces of this length, so progress moves and a stop
/// is quick.
const MIXED_PIECE_IN_SECONDS: usize = 30;

/// A piece of speech is silent, and its words invented, when no 100 ms window
/// of it is louder than this (RMS, in dBFS).
const SILENCE_THRESHOLD_IN_DECIBELS: f32 = -45.0;
/// Window over which loudness is measured.
const LOUDNESS_WINDOW_IN_MILLISECONDS: u64 = 100;
/// A cue keeps this much of the quiet around its words, so that it does not
/// appear on the first syllable or vanish on the last.
const SPEECH_EDGE_MARGIN_IN_MILLISECONDS: u64 = 100;

/// A cue lasts at least this long when the next one leaves room.
const MINIMUM_CUE_DURATION: TimeSpan = TimeSpan::from_milliseconds(500);

/// Why a transcription failed.
#[derive(Debug, thiserror::Error)]
pub enum TranscriptionError {
    /// The range holds no time (an empty timeline, or a range past its end).
    #[error("there is nothing to transcribe: {reason}")]
    NothingToTranscribe {
        /// Why.
        reason: String,
    },
    /// The sound of a clip could not be decoded.
    #[error(transparent)]
    Media(#[from] MediaError),
    /// The model could not be loaded, or recognition failed.
    #[error(transparent)]
    Recognition(#[from] RecognitionError),
}

/// What to transcribe, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptionRequest {
    /// The downloaded model file ([`SpeechModelStore::downloaded_path`]).
    pub model_path: PathBuf,
    /// The spoken language (`"fr"`…), or `None` to detect it.
    pub language: Option<String>,
    /// The part of the timeline to transcribe, or `None` for all of it.
    pub range: Option<TimeRange>,
    /// The longest a cue may be, in characters, or `None` for the canvas's
    /// default (84 on a landscape canvas, 42 on a vertical one).
    pub maximum_characters_per_cue: Option<u32>,
}

/// What a transcription is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscriptionStage {
    /// Loading the model.
    LoadingModel,
    /// Mixing the timeline's sound.
    MixingSound,
    /// Recognising the speech.
    RecognisingSpeech,
}

/// How far a transcription is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TranscriptionProgress {
    /// What it is doing.
    pub stage: TranscriptionStage,
    /// How far that stage is, from 0 to 1.
    pub fraction: f64,
}

/// What a transcription found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transcript {
    /// The cues, in time order, on the timeline.
    pub cues: Vec<TimedSubtitleCue>,
    /// The language spoken (`"fr"`…), asked for or detected.
    pub language: String,
    /// The part of the timeline transcribed.
    pub range: TimeRange,
}

/// Where a transcript's cues go.
#[derive(Debug, Clone, PartialEq)]
pub enum TranscriptDestination {
    /// A new subtitle track on top.
    NewTrack {
        /// Its name, or `None` for "Transcription (fr)".
        track_name: Option<String>,
        /// Its style, or `None` for the canvas's default.
        style: Option<SubtitleStyle>,
    },
    /// This subtitle track, whose cues over the transcribed range are replaced.
    ReplaceOnTrack(TrackId),
}

/// Where the sound a transcription hears is on the timeline: every clip with
/// sound on a track that is not muted, with its place, its file and the part
/// of it it plays.
///
/// A transcription works on a copy of the project taken when it starts, and its
/// cues are timeline times. If clips with sound were moved, cut, added or
/// removed meanwhile (a ripple delete, a silence removal), those times point at
/// other words. Take the layout of the copy, and compare it with the project's
/// before adding the cues ([`Self::check_unchanged_in`]). Volumes, pictures,
/// titles and subtitles do not count: changing them moves no word.
///
/// Each clip's file counts as well as its ids: undo gives back the ids it
/// takes back, so another file put in the same place after an undo gets the
/// same media and clip ids, and says other words.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SoundLayout {
    /// The clips heard, by start time, then identifier.
    heard_clips: Vec<HeardClip>,
}

/// One clip heard, as far as where its words are goes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct HeardClip {
    clip_id: ClipId,
    timeline_start: Timestamp,
    media_asset_id: MediaAssetId,
    file_path: PathBuf,
    source_start: Timestamp,
    source_end: Timestamp,
    speed: PlaybackSpeed,
    direction: PlaybackDirection,
    speed_ramp: Option<SpeedRamp>,
}

/// The sound heard moved while the speech was being transcribed: the cues
/// would be at the wrong times, so none is added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "the timeline changed while the speech was being transcribed (clips with sound were moved, \
     cut, trimmed, added, removed or given another speed, or a track holding some was muted or \
     unmuted), so the cues would be at the wrong times; nothing was added, transcribe again"
)]
pub struct TimelineChangedWhileTranscribing;

impl SoundLayout {
    /// The layout of `project`'s sound now.
    pub fn of(project: &Project) -> Self {
        let mut heard_clips: Vec<HeardClip> = project
            .timeline()
            .tracks()
            .iter()
            .filter(|track| !track.is_muted)
            .flat_map(|track| track.clips())
            .filter_map(|clip| {
                let ClipContent::Media(segment) = &clip.content else {
                    return None;
                };
                if !segment.direction.plays_sound() {
                    return None;
                }
                let asset = project
                    .media_asset(segment.media_asset_id)
                    .filter(|asset| asset.description.has_audio())?;
                Some(HeardClip {
                    clip_id: clip.id,
                    timeline_start: clip.timeline_start,
                    media_asset_id: segment.media_asset_id,
                    file_path: asset.description.file_path.clone(),
                    source_start: segment.source_start,
                    source_end: segment.source_end,
                    speed: segment.speed,
                    direction: segment.direction,
                    speed_ramp: segment.speed_ramp.clone(),
                })
            })
            .collect();
        heard_clips.sort_by_key(|clip| (clip.timeline_start, clip.clip_id));
        Self { heard_clips }
    }

    /// Checks that `project`'s sound is where it was when this layout was taken.
    ///
    /// # Errors
    ///
    /// When it moved.
    pub fn check_unchanged_in(
        &self,
        project: &Project,
    ) -> Result<(), TimelineChangedWhileTranscribing> {
        if *self == Self::of(project) {
            Ok(())
        } else {
            Err(TimelineChangedWhileTranscribing)
        }
    }

    /// A short text, the same for equal layouts, for an interface whose
    /// transcript goes through another program and back (the desktop app's
    /// front end). Compare it only with fingerprints made by the same run of
    /// Kadr: the hashing may change between builds.
    pub fn fingerprint(&self) -> String {
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }
}

/// The longest cue for a canvas, in characters (see
/// [`TranscriptionRequest::maximum_characters_per_cue`]).
pub fn default_maximum_characters_per_cue(project: &Project) -> u32 {
    let canvas_size = project.settings().canvas_size;
    if canvas_size.height_in_pixels > canvas_size.width_in_pixels {
        MAXIMUM_CHARACTERS_PER_CUE_VERTICAL
    } else {
        MAXIMUM_CHARACTERS_PER_CUE_LANDSCAPE
    }
}

/// The part of `project`'s timeline `range` names, or all of it.
///
/// # Errors
///
/// When that part holds no time.
pub fn transcribed_range_of(
    project: &Project,
    range: Option<TimeRange>,
) -> Result<TimeRange, TranscriptionError> {
    let timeline_end = Timestamp::ZERO + project.timeline().duration();
    let Some(whole_timeline) = TimeRange::new(Timestamp::ZERO, timeline_end) else {
        return Err(TranscriptionError::NothingToTranscribe {
            reason: "the timeline is empty".to_string(),
        });
    };
    let Some(range) = range else {
        return Ok(whole_timeline);
    };
    TimeRange::new(range.start(), range.end().min(timeline_end)).ok_or_else(|| {
        TranscriptionError::NothingToTranscribe {
            reason: format!("the range starts after the timeline's end ({timeline_end})"),
        }
    })
}

/// Transcribes the speech heard on `project`'s timeline. `keep_going`
/// receives the progress regularly and returns `false` to stop: the answer is
/// then `None`. Nothing in the project changes.
///
/// # Errors
///
/// When the range holds no time, a clip's sound cannot be decoded, the model
/// cannot be loaded, the language is unknown, or recognition fails.
pub fn transcribe_timeline(
    project: &Project,
    backend: &dyn MediaBackend,
    request: &TranscriptionRequest,
    mut keep_going: impl FnMut(TranscriptionProgress) -> bool,
) -> Result<Option<Transcript>, TranscriptionError> {
    let range = transcribed_range_of(project, request.range)?;
    if let Some(language) = &request.language
        && !is_known_language(language)
    {
        return Err(RecognitionError::UnknownLanguage {
            code: language.clone(),
        }
        .into());
    }
    if !keep_going(TranscriptionProgress {
        stage: TranscriptionStage::LoadingModel,
        fraction: 0.0,
    }) {
        return Ok(None);
    }
    let recognizer = SpeechRecognizer::load(&request.model_path)?;
    let Some(samples) = mixed_speech_samples(project, backend, range, |fraction| {
        keep_going(TranscriptionProgress {
            stage: TranscriptionStage::MixingSound,
            fraction,
        })
    })?
    else {
        return Ok(None);
    };
    let asked_language = request.language.clone().unwrap_or_default();
    if !has_audible_sound(&samples) {
        return Ok(Some(Transcript {
            cues: Vec::new(),
            language: asked_language,
            range,
        }));
    }
    let settings = RecognitionSettings {
        language: request.language.clone(),
        maximum_characters_per_segment: request
            .maximum_characters_per_cue
            .unwrap_or_else(|| default_maximum_characters_per_cue(project)),
        thread_count: None,
    };
    let Some(recognition) = recognizer.recognize(&samples, &settings, |fraction| {
        keep_going(TranscriptionProgress {
            stage: TranscriptionStage::RecognisingSpeech,
            fraction,
        })
    })?
    else {
        return Ok(None);
    };
    Ok(Some(Transcript {
        cues: cues_from_segments(&recognition.segments, &samples, range),
        language: recognition.language,
        range,
    }))
}

/// The timeline's sound over `range`, mixed like the export, at 16 kHz, mono.
/// Returns `None` when `keep_going` stops it.
fn mixed_speech_samples(
    project: &Project,
    backend: &dyn MediaBackend,
    range: TimeRange,
    mut keep_going: impl FnMut(f64) -> bool,
) -> Result<Option<Vec<f32>>, MediaError> {
    let sample_rate = SPEECH_SAMPLE_RATE_IN_HERTZ;
    let first_sample = sample_index_at(range.start(), sample_rate);
    let end_sample = sample_index_at(range.end(), sample_rate);
    let total_sample_count = end_sample.saturating_sub(first_sample);
    let piece_sample_count = MIXED_PIECE_IN_SECONDS * sample_rate as usize;
    // Every clip is decoded whole once, kept while the pieces cross it, and
    // forgotten once they are past its end. A size limit would make clips heard
    // together (two long tracks) push each other out and be decoded again for
    // every piece.
    let mut mixer = TimelineSoundMixer::without_cache_limit();
    let mut samples = Vec::with_capacity(total_sample_count);
    while samples.len() < total_sample_count {
        let fraction = samples.len() as f64 / total_sample_count as f64;
        if !keep_going(fraction) {
            return Ok(None);
        }
        let piece_length = piece_sample_count.min(total_sample_count - samples.len());
        let piece = mixer.mix_range_at_sample_rate(
            project,
            backend,
            sample_rate,
            first_sample + samples.len(),
            piece_length,
        )?;
        samples.extend(piece.to_mono());
        mixer.forget_sounds_ending_before(project, sample_rate, first_sample + samples.len());
    }
    if !keep_going(1.0) {
        return Ok(None);
    }
    Ok(Some(samples))
}

/// The loudness threshold as an amplitude.
fn silence_threshold_amplitude() -> f32 {
    10_f32.powf(SILENCE_THRESHOLD_IN_DECIBELS / 20.0)
}

/// Whether `window` is louder than the silence threshold (`threshold`, an
/// amplitude). An empty window is not.
fn is_loud(window: &[f32], threshold: f32) -> bool {
    if window.is_empty() {
        return false;
    }
    let mean_square =
        window.iter().map(|sample| sample * sample).sum::<f32>() / window.len() as f32;
    mean_square.sqrt() > threshold
}

/// Whether some 100 ms window of `samples` is louder than the silence threshold.
fn has_audible_sound(samples: &[f32]) -> bool {
    let window_length =
        (u64::from(SPEECH_SAMPLE_RATE_IN_HERTZ) * LOUDNESS_WINDOW_IN_MILLISECONDS / 1000) as usize;
    let threshold = silence_threshold_amplitude();
    samples
        .chunks(window_length.max(1))
        .any(|window| is_loud(window, threshold))
}

/// The part of a segment (milliseconds from the first of `samples`) from its
/// first to its last loud 100 ms window, with a margin, inside the segment; or
/// `None` when all of it is silent.
fn audible_part_of(
    samples: &[f32],
    start_in_milliseconds: u64,
    end_in_milliseconds: u64,
) -> Option<(u64, u64)> {
    let window = LOUDNESS_WINDOW_IN_MILLISECONDS;
    let threshold = silence_threshold_amplitude();
    let is_loud_from = |window_start: u64| {
        let window_end = (window_start + window).min(end_in_milliseconds);
        is_loud(
            samples_between(samples, window_start, window_end),
            threshold,
        )
    };
    let window_count = usize::try_from(
        end_in_milliseconds
            .saturating_sub(start_in_milliseconds)
            .div_ceil(window),
    )
    .unwrap_or(usize::MAX);
    let window_start = |index: usize| start_in_milliseconds + index as u64 * window;
    let first_loud = (0..window_count)
        .map(window_start)
        .find(|&start| is_loud_from(start))?;
    let last_loud = (0..window_count)
        .rev()
        .map(window_start)
        .find(|&start| is_loud_from(start))?;
    Some((
        first_loud
            .saturating_sub(SPEECH_EDGE_MARGIN_IN_MILLISECONDS)
            .max(start_in_milliseconds),
        (last_loud + window + SPEECH_EDGE_MARGIN_IN_MILLISECONDS).min(end_in_milliseconds),
    ))
}

/// The samples between two times, measured from the first sample.
fn samples_between(
    samples: &[f32],
    start_in_milliseconds: u64,
    end_in_milliseconds: u64,
) -> &[f32] {
    let index_at = |milliseconds: u64| {
        let index = milliseconds * u64::from(SPEECH_SAMPLE_RATE_IN_HERTZ) / 1000;
        usize::try_from(index)
            .unwrap_or(usize::MAX)
            .min(samples.len())
    };
    let start = index_at(start_in_milliseconds);
    let end = index_at(end_in_milliseconds).max(start);
    &samples[start..end]
}

/// The words of a segment as a cue, or `None` when it holds no words: only a
/// sound description (`[Music]`, `(applause)`, `*laughs*`, `♪`), punctuation
/// or nothing.
fn cleaned_cue_text(spoken: &str) -> Option<String> {
    let mut without_brackets = String::with_capacity(spoken.len());
    let mut depth = 0_u32;
    for character in spoken.chars() {
        match character {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => without_brackets.push(character),
            _ => {}
        }
    }
    let text = without_brackets
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let is_wrapped_in = |opening: char, closing: char| {
        text.starts_with(opening) && text.ends_with(closing) && text.chars().count() > 1
    };
    let is_sound_description =
        is_wrapped_in('(', ')') || is_wrapped_in('*', '*') || text.starts_with('♪');
    let has_words = text.chars().any(char::is_alphanumeric);
    (has_words && !is_sound_description).then_some(text)
}

/// Turns whisper's segments (times from the first of `samples`, which start at
/// `range`'s start) into cues on the timeline: wordless and silent segments
/// left out, each cue trimmed to where its sound is, cues kept apart and at
/// least half a second long when there is room.
fn cues_from_segments(
    segments: &[SpokenSegment],
    samples: &[f32],
    range: TimeRange,
) -> Vec<TimedSubtitleCue> {
    let mut found: Vec<TimedSubtitleCue> = segments
        .iter()
        .filter_map(|segment| {
            let text = cleaned_cue_text(&segment.text)?;
            let segment_end = segment
                .end_in_milliseconds
                .max(segment.start_in_milliseconds);
            // whisper often starts a segment at the start of its window, seconds
            // before the words: the cue starts and ends where its sound does. A
            // segment without length (whisper gives some at the end) cannot be
            // judged: its words are kept.
            let (start_in_milliseconds, end_in_milliseconds) =
                if segment_end > segment.start_in_milliseconds {
                    audible_part_of(samples, segment.start_in_milliseconds, segment_end)?
                } else {
                    (segment.start_in_milliseconds, segment_end)
                };
            let start = range.start() + TimeSpan::from_milliseconds(start_in_milliseconds);
            let end =
                (range.start() + TimeSpan::from_milliseconds(end_in_milliseconds)).min(range.end());
            (start < range.end()).then_some(TimedSubtitleCue { start, end, text })
        })
        .collect();
    found.sort_by_key(|cue| cue.start);

    let mut cues: Vec<TimedSubtitleCue> = Vec::with_capacity(found.len());
    for cue in found {
        if let Some(previous) = cues.last_mut()
            && cue.start < previous.end
        {
            if cue.start <= previous.start {
                // Same start: one cue with both texts.
                previous.text.push(' ');
                previous.text.push_str(&cue.text);
                previous.end = previous.end.max(cue.end);
                continue;
            }
            previous.end = cue.start;
        }
        cues.push(cue);
    }
    for index in 0..cues.len() {
        let room_until = cues.get(index + 1).map_or(range.end(), |next| next.start);
        let wanted_end = cues[index].start + MINIMUM_CUE_DURATION;
        if cues[index].end < wanted_end {
            cues[index].end = wanted_end.min(room_until).max(cues[index].end);
        }
    }
    cues.retain(|cue| cue.end > cue.start);
    cues
}

/// Adds `transcript`'s cues to the project, as `destination` says. Call it
/// inside a transaction, so it is one undo step. Returns `None`, changing
/// nothing, when the transcript has no cue.
///
/// # Errors
///
/// The engine's refusal (the track is not a subtitle track, say).
pub fn add_transcript_to_project(
    transaction: &mut Transaction<'_>,
    transcript: &Transcript,
    destination: &TranscriptDestination,
) -> Result<Option<AddedSubtitleTrack>, EditError> {
    if transcript.cues.is_empty() {
        return Ok(None);
    }
    match destination {
        TranscriptDestination::NewTrack { track_name, style } => {
            let track_name = track_name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map_or_else(|| default_track_name(&transcript.language), str::to_string);
            add_subtitle_track_with_cues(
                transaction,
                &track_name,
                style.clone(),
                &transcript.cues,
                TimeSpan::ZERO,
            )
            .map(Some)
        }
        TranscriptDestination::ReplaceOnTrack(track_id) => {
            let created = transaction.execute(ReplaceSubtitleCues::new(
                *track_id,
                Some(transcript.range),
                transcript.cues.clone(),
            ))?;
            let mut cue_ids: Vec<ClipId> = created
                .iter()
                .filter_map(|object| match object {
                    CreatedObject::Clip(clip_id) => Some(*clip_id),
                    _ => None,
                })
                .collect();
            let project = transaction.project();
            cue_ids.sort_by_key(|clip_id| {
                project
                    .timeline()
                    .find_clip(*clip_id)
                    .map(|(_, clip)| clip.timeline_start)
            });
            Ok(Some(AddedSubtitleTrack {
                track_id: *track_id,
                cue_ids,
            }))
        }
    }
}

/// "Transcription (fr)", or "Transcription" when the language is unknown.
fn default_track_name(language: &str) -> String {
    if language.is_empty() {
        "Transcription".to_string()
    } else {
        format!("Transcription ({language})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(start: u64, end: u64, text: &str) -> SpokenSegment {
        SpokenSegment {
            start_in_milliseconds: start,
            end_in_milliseconds: end,
            text: text.to_string(),
        }
    }

    /// `seconds` of a 440 Hz tone at −12 dBFS, then `silent_seconds` of silence.
    fn tone_then_silence(seconds: usize, silent_seconds: usize) -> Vec<f32> {
        let rate = SPEECH_SAMPLE_RATE_IN_HERTZ as usize;
        let mut samples: Vec<f32> = (0..seconds * rate)
            .map(|index| 0.25 * (index as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin())
            .collect();
        samples.extend(std::iter::repeat_n(0.0, silent_seconds * rate));
        samples
    }

    fn range(start_milliseconds: u64, end_milliseconds: u64) -> TimeRange {
        TimeRange::new(
            Timestamp::from_milliseconds(start_milliseconds),
            Timestamp::from_milliseconds(end_milliseconds),
        )
        .unwrap()
    }

    fn spans(cues: &[TimedSubtitleCue]) -> Vec<(u64, u64, &str)> {
        let milliseconds = |time: Timestamp| (time.as_seconds() * 1000.0).round() as u64;
        cues.iter()
            .map(|cue| {
                (
                    milliseconds(cue.start),
                    milliseconds(cue.end),
                    cue.text.as_str(),
                )
            })
            .collect()
    }

    #[test]
    fn sound_descriptions_and_punctuation_are_not_cues() {
        assert_eq!(
            cleaned_cue_text("  Hello   world. "),
            Some("Hello world.".to_string())
        );
        assert_eq!(cleaned_cue_text("[Music]"), None);
        assert_eq!(cleaned_cue_text(" [BLANK_AUDIO]"), None);
        assert_eq!(cleaned_cue_text("(applause)"), None);
        assert_eq!(cleaned_cue_text("*laughs*"), None);
        assert_eq!(cleaned_cue_text("♪ la la ♪"), None);
        assert_eq!(cleaned_cue_text(" ..."), None);
        assert_eq!(
            cleaned_cue_text("[Music] Bonjour à tous"),
            Some("Bonjour à tous".to_string())
        );
        assert_eq!(
            cleaned_cue_text("Il a dit (enfin) oui"),
            Some("Il a dit (enfin) oui".to_string())
        );
    }

    #[test]
    fn segments_become_cues_placed_from_the_range_start() {
        let samples = tone_then_silence(10, 0);
        let cues = cues_from_segments(
            &[
                segment(0, 1_200, " Bonjour."),
                segment(1_200, 1_300, " Oui"),
                segment(4_000, 6_000, " [Music]"),
                segment(6_000, 9_500, " Au revoir."),
            ],
            &samples,
            range(60_000, 70_000),
        );
        assert_eq!(
            spans(&cues),
            vec![
                (60_000, 61_200, "Bonjour."),
                // Lengthened to half a second.
                (61_200, 61_700, "Oui"),
                (66_000, 69_500, "Au revoir."),
            ]
        );
    }

    #[test]
    fn words_over_silence_are_dropped() {
        let samples = tone_then_silence(2, 3);
        let cues = cues_from_segments(
            &[
                segment(0, 2_000, " Real words."),
                segment(2_500, 4_800, " Thank you for watching!"),
            ],
            &samples,
            range(0, 5_000),
        );
        assert_eq!(spans(&cues), vec![(0, 2_000, "Real words.")]);
        assert!(!has_audible_sound(&tone_then_silence(0, 2)));
        assert!(has_audible_sound(&tone_then_silence(1, 2)));
    }

    #[test]
    fn cues_are_trimmed_to_where_their_sound_is() {
        // Silent for 2 s, a tone from 2 to 3 s, silent again until 6 s.
        let mut samples = tone_then_silence(0, 2);
        samples.extend(tone_then_silence(1, 3));
        let cues = cues_from_segments(
            &[
                segment(0, 5_000, " Late words."),
                segment(5_500, 5_500, " End"),
            ],
            &samples,
            range(10_000, 16_000),
        );
        assert_eq!(
            spans(&cues),
            vec![(11_900, 13_100, "Late words."), (15_500, 16_000, "End")]
        );
    }

    #[test]
    fn overlapping_segments_are_kept_apart_and_inside_the_range() {
        let samples = tone_then_silence(10, 0);
        let cues = cues_from_segments(
            &[
                segment(1_000, 3_000, "One"),
                segment(2_000, 4_000, "Two"),
                segment(2_000, 2_400, "and a half"),
                segment(9_800, 12_000, "Last"),
            ],
            &samples,
            range(0, 10_000),
        );
        assert_eq!(
            spans(&cues),
            vec![
                (1_000, 2_000, "One"),
                (2_000, 4_000, "Two and a half"),
                (9_800, 10_000, "Last"),
            ]
        );
    }

    #[test]
    fn track_names_say_the_language() {
        assert_eq!(default_track_name("fr"), "Transcription (fr)");
        assert_eq!(default_track_name(""), "Transcription");
    }
}
