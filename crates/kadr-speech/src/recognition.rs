//! Timed text from 16 kHz mono sound, with whisper.cpp.
//!
//! [`SpeechRecognizer::recognize`] runs whisper.cpp on a thread of its own and
//! reports its progress from the calling thread, which may stop it: the caller's
//! progress function needs no special lifetime, and whisper.cpp's callbacks only
//! read shared atomics.
//!
//! whisper.cpp cuts its segments itself, at a number of characters and on word
//! boundaries, from the time of each token (`max_len`, `split_on_word`): that is
//! what makes segments short enough to be subtitles.

use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, Once, PoisonError};
use std::thread;
use std::time::Duration;

use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperError,
};

/// The sample rate whisper.cpp works at.
pub const SPEECH_SAMPLE_RATE_IN_HERTZ: u32 = 16_000;

/// Language code meaning "find out which language is spoken".
const DETECT_LANGUAGE: &str = "auto";

/// How often the calling thread looks at the progress.
const PROGRESS_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// The most threads recognition uses: more brings little and slows the app.
const MAXIMUM_THREAD_COUNT: usize = 8;

/// Why recognition failed.
#[derive(Debug, thiserror::Error)]
pub enum RecognitionError {
    /// The model file could not be loaded.
    #[error("could not load the speech model \"{path}\": {message}")]
    ModelUnreadable {
        /// The model file.
        path: String,
        /// What whisper.cpp said.
        message: String,
    },
    /// The language code is not one whisper knows.
    #[error(
        "\"{code}\" is not a language code the speech model knows; use a two-letter code such as \"fr\" or \"en\", or none to detect it"
    )]
    UnknownLanguage {
        /// The code given.
        code: String,
    },
    /// There is no sound to recognise.
    #[error("there is no sound to recognise")]
    NoSound,
    /// whisper.cpp failed while recognising.
    #[error("speech recognition failed: {message}")]
    Failed {
        /// What whisper.cpp said.
        message: String,
    },
    /// This processor lacks what whisper.cpp was built to use: an Android phone
    /// whose cores are all older than ARMv8.2 (decision record 0125).
    #[error("this device's processor is too old for speech recognition: it lacks {missing}")]
    ProcessorTooOld {
        /// The missing features, in words.
        missing: String,
    },
}

/// What to recognise, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecognitionSettings {
    /// The spoken language (`"fr"`, `"en"`…), or `None` to detect it.
    pub language: Option<String>,
    /// The longest a segment may be, in characters (cut on word boundaries).
    pub maximum_characters_per_segment: u32,
    /// How many threads whisper.cpp runs on, or `None` for Kadr's choice (the
    /// processor's cores, at most eight). For measurements.
    pub thread_count: Option<NonZeroUsize>,
}

/// A piece of speech and its words.
#[derive(Debug, Clone, PartialEq)]
pub struct SpokenSegment {
    /// When it starts, from the first sample.
    pub start_in_milliseconds: u64,
    /// When it ends, from the first sample.
    pub end_in_milliseconds: u64,
    /// Its words, as whisper wrote them (with a leading space, often).
    pub text: String,
}

/// What was recognised.
#[derive(Debug, Clone, PartialEq)]
pub struct Recognition {
    /// The segments, in time order.
    pub segments: Vec<SpokenSegment>,
    /// The language spoken (`"fr"`…): the one asked for, or the one detected.
    pub language: String,
}

/// The processor features whisper.cpp was built to use that this processor
/// lacks, in words: empty everywhere but on Android phones whose cores are all
/// older than ARMv8.2 (Cortex-A53 and A73).
///
/// On Android phones whisper.cpp is built for ARMv8.2 with the dot product and
/// half-precision arithmetic (decision record 0125), which an older processor
/// cannot run: the app would stop at the first such instruction. Recognition is
/// refused before it starts instead ([`RecognitionError::ProcessorTooOld`]).
pub fn missing_processor_features() -> Vec<&'static str> {
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    {
        let mut missing = Vec::new();
        if !std::arch::is_aarch64_feature_detected!("dotprod") {
            missing.push("the dot product instructions (ARMv8.2)");
        }
        if !std::arch::is_aarch64_feature_detected!("fp16") {
            missing.push("half-precision arithmetic (ARMv8.2)");
        }
        missing
    }
    #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
    {
        Vec::new()
    }
}

/// Whether whisper knows the language `code` (`"fr"`, `"en"`, `"auto"`…).
pub fn is_known_language(code: &str) -> bool {
    !code.is_empty()
        && code.chars().all(|character| character.is_ascii_lowercase())
        && (code == DETECT_LANGUAGE || whisper_rs::get_lang_id(code).is_some())
}

/// A loaded model, ready to recognise speech.
pub struct SpeechRecognizer {
    context: WhisperContext,
}

impl std::fmt::Debug for SpeechRecognizer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SpeechRecognizer")
            .finish_non_exhaustive()
    }
}

impl SpeechRecognizer {
    /// Loads the model file `model_path` (a few seconds for the large one).
    ///
    /// # Errors
    ///
    /// When this processor cannot run whisper.cpp
    /// ([`missing_processor_features`]), or the file cannot be read or is not a
    /// whisper.cpp model.
    pub fn load(model_path: &Path) -> Result<Self, RecognitionError> {
        let missing = missing_processor_features();
        if !missing.is_empty() {
            return Err(RecognitionError::ProcessorTooOld {
                missing: missing.join(" and "),
            });
        }
        silence_whisper_log();
        let unreadable = |message: String| RecognitionError::ModelUnreadable {
            path: model_path.display().to_string(),
            message,
        };
        if !model_path.is_file() {
            return Err(unreadable("the file does not exist".to_string()));
        }
        let mut parameters = WhisperContextParameters::default();
        parameters.use_gpu(false);
        let context = WhisperContext::new_with_params(model_path, parameters)
            .map_err(|error| unreadable(error.to_string()))?;
        Ok(Self { context })
    }

    /// Recognises the speech in `samples` (mono, at
    /// [`SPEECH_SAMPLE_RATE_IN_HERTZ`], from −1 to 1). `keep_going` receives the
    /// fraction done (0 to 1) about ten times a second and returns `false` to
    /// stop: the answer is then `None`.
    ///
    /// # Errors
    ///
    /// When the language is unknown, there are no samples, or whisper.cpp fails.
    pub fn recognize(
        &self,
        samples: &[f32],
        settings: &RecognitionSettings,
        mut keep_going: impl FnMut(f64) -> bool,
    ) -> Result<Option<Recognition>, RecognitionError> {
        let language = settings
            .language
            .as_deref()
            .map(str::trim)
            .filter(|code| !code.is_empty())
            .map(str::to_ascii_lowercase)
            .unwrap_or_else(|| DETECT_LANGUAGE.to_string());
        if !is_known_language(&language) {
            return Err(RecognitionError::UnknownLanguage { code: language });
        }
        if samples.is_empty() {
            return Err(RecognitionError::NoSound);
        }
        let stop_requested = Arc::new(AtomicBool::new(false));
        let percent_done = Arc::new(AtomicU32::new(0));
        let finished = Arc::new(AtomicBool::new(false));
        let outcome: Mutex<Option<Result<Recognition, RecognitionError>>> = Mutex::new(None);
        thread::scope(|scope| {
            scope.spawn(|| {
                let result =
                    self.run_whisper(samples, &language, settings, &stop_requested, &percent_done);
                *outcome.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
                finished.store(true, Ordering::SeqCst);
            });
            while !finished.load(Ordering::SeqCst) {
                let fraction = f64::from(percent_done.load(Ordering::Relaxed).min(100)) / 100.0;
                if !keep_going(fraction) {
                    stop_requested.store(true, Ordering::SeqCst);
                }
                thread::sleep(PROGRESS_POLL_INTERVAL);
            }
        });
        if stop_requested.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let result = outcome
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
            .unwrap_or_else(|| {
                Err(RecognitionError::Failed {
                    message: "the recognition thread stopped without an answer".to_string(),
                })
            });
        result.map(Some)
    }

    /// Runs whisper.cpp on this thread.
    fn run_whisper(
        &self,
        samples: &[f32],
        language: &str,
        settings: &RecognitionSettings,
        stop_requested: &Arc<AtomicBool>,
        percent_done: &Arc<AtomicU32>,
    ) -> Result<Recognition, RecognitionError> {
        let failed = |error: WhisperError| RecognitionError::Failed {
            message: error.to_string(),
        };
        let mut state = self.context.create_state().map_err(failed)?;
        let mut parameters = FullParams::new(SamplingStrategy::Greedy { best_of: 5 });
        parameters.set_n_threads(recognition_thread_count(settings.thread_count));
        parameters.set_language(Some(language));
        parameters.set_translate(false);
        parameters.set_print_special(false);
        parameters.set_print_progress(false);
        parameters.set_print_realtime(false);
        parameters.set_print_timestamps(false);
        parameters.set_suppress_nst(true);
        parameters.set_token_timestamps(true);
        parameters.set_split_on_word(true);
        parameters.set_max_len(
            i32::try_from(settings.maximum_characters_per_segment).unwrap_or(i32::MAX),
        );
        let progress = Arc::clone(percent_done);
        parameters.set_progress_callback_safe(move |percent: i32| {
            progress.store(u32::try_from(percent).unwrap_or(0), Ordering::Relaxed);
        });
        // `set_abort_callback_safe` calls its closure through the type it is
        // given, but stores it boxed: only a closure that is itself a
        // `Box<dyn FnMut() -> bool>` is called correctly (whisper-rs 0.16).
        let stop = Arc::clone(stop_requested);
        let should_abort: Box<dyn FnMut() -> bool> = Box::new(move || stop.load(Ordering::SeqCst));
        parameters.set_abort_callback_safe(should_abort);

        state.full(parameters, samples).map_err(failed)?;

        let language = whisper_rs::get_lang_str(state.full_lang_id_from_state())
            .unwrap_or(language)
            .to_string();
        let segments = state
            .as_iter()
            .map(|segment| SpokenSegment {
                start_in_milliseconds: centiseconds_to_milliseconds(segment.start_timestamp()),
                end_in_milliseconds: centiseconds_to_milliseconds(segment.end_timestamp()),
                text: segment
                    .to_str_lossy()
                    .map(|text| text.into_owned())
                    .unwrap_or_default(),
            })
            .collect();
        Ok(Recognition { segments, language })
    }
}

/// whisper.cpp writes to the standard error by default; Kadr's programs must not
/// (`kadr-mcp`'s standard streams carry the protocol). Without a logging feature,
/// whisper-rs's hooks drop every line.
fn silence_whisper_log() {
    static SILENCED: Once = Once::new();
    SILENCED.call_once(whisper_rs::install_logging_hooks);
}

/// The threads asked for, or the processor's cores up to
/// [`MAXIMUM_THREAD_COUNT`].
fn recognition_thread_count(asked: Option<NonZeroUsize>) -> i32 {
    let count = asked.map_or_else(
        || {
            thread::available_parallelism()
                .map_or(4, NonZeroUsize::get)
                .clamp(1, MAXIMUM_THREAD_COUNT)
        },
        NonZeroUsize::get,
    );
    i32::try_from(count).unwrap_or(4)
}

fn centiseconds_to_milliseconds(centiseconds: i64) -> u64 {
    u64::try_from(centiseconds.max(0)).unwrap_or(0) * 10
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_codes_are_checked_before_anything_runs() {
        assert!(is_known_language("fr"));
        assert!(is_known_language("en"));
        assert!(is_known_language("auto"));
        assert!(!is_known_language("klingon"));
        assert!(!is_known_language("FR"));
        assert!(!is_known_language("f\0r"));
        assert!(!is_known_language(""));
    }

    #[test]
    fn a_missing_model_is_reported_with_its_path() {
        let error = SpeechRecognizer::load(Path::new("no/such/model.bin")).unwrap_err();
        assert!(error.to_string().contains("model.bin"), "{error}");
    }

    #[test]
    fn the_thread_count_asked_for_wins_over_the_cores() {
        assert_eq!(recognition_thread_count(NonZeroUsize::new(3)), 3);
        let chosen = recognition_thread_count(None);
        assert!((1..=MAXIMUM_THREAD_COUNT as i32).contains(&chosen));
    }

    #[test]
    fn processors_other_than_old_phones_miss_nothing() {
        // The test machines (computers, the emulator, recent phones) all run it.
        assert_eq!(missing_processor_features(), Vec::<&str>::new());
    }

    #[test]
    fn timestamps_become_milliseconds() {
        assert_eq!(centiseconds_to_milliseconds(123), 1_230);
        assert_eq!(centiseconds_to_milliseconds(-5), 0);
    }
}
