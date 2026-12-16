//! # kadr-speech — speech recognition on the computer
//!
//! Kadr makes subtitles from what is said in a video with
//! [whisper.cpp](https://github.com/ggml-org/whisper.cpp), through the `whisper-rs`
//! binding. Everything runs on the computer: the only network access is the
//! download of a recognition model, once, when the user asks for it (decision
//! record 0057).
//!
//! - [`models`]: the three models Kadr offers ([`SpeechModel`]), with their size,
//!   source and checksum;
//! - [`model_store`]: where models are kept, and their download, checked before use;
//! - [`recognition`]: timed text from 16 kHz mono samples, with progress and
//!   cancellation.
//!
//! This crate knows nothing of projects. `kadr-engine` mixes a project's sound into
//! samples and turns the recognised text into subtitle cues.

pub mod model_store;
pub mod models;
pub mod recognition;

pub use model_store::{DownloadProgress, SpeechModelError, SpeechModelStore};
pub use models::SpeechModel;
pub use recognition::{
    Recognition, RecognitionError, RecognitionSettings, SPEECH_SAMPLE_RATE_IN_HERTZ,
    SpeechRecognizer, SpokenSegment, is_known_language, missing_processor_features,
};
