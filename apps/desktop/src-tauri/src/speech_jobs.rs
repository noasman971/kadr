//! Automatic subtitles in the background, for the automatic-subtitles dialog
//! (decision record 0057).
//!
//! The dialog asks for a transcription of the project as it is; the model is
//! downloaded first if the user agreed. Only the latest transcription matters:
//! starting another or stopping (the dialog closed) makes the running one stop.
//! Nothing changes in the project until the dialog sends the cues back as an
//! edit ([`crate::editing::EditRequest::AddTranscribedSubtitles`]).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kadr_core::project::Project;
use kadr_core::time::{TimeRange, Timestamp};
use kadr_engine::automatic_subtitles::{
    MODEL_SOURCE_DESCRIPTION, SpeechModel, SpeechModelStore, TranscriptionError,
    TranscriptionRequest, TranscriptionStage, transcribe_timeline,
};
use kadr_media::MediaBackend;
use serde::{Deserialize, Serialize};

use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::editing::TickRange;

/// The transcriptions started, so that a newer one stops an older one.
#[derive(Debug, Default)]
pub struct Transcriptions {
    latest_number: Arc<AtomicU64>,
}

impl Transcriptions {
    /// A ticket for a new transcription; every earlier one stops.
    pub fn start_new(&self) -> TranscriptionTicket {
        let number = self.latest_number.fetch_add(1, Ordering::SeqCst) + 1;
        TranscriptionTicket {
            number,
            latest_number: Arc::clone(&self.latest_number),
        }
    }

    /// Stops every transcription.
    pub fn stop_all(&self) {
        self.latest_number.fetch_add(1, Ordering::SeqCst);
    }
}

/// One transcription, wanted until a newer one starts or they are stopped.
#[derive(Debug, Clone)]
pub struct TranscriptionTicket {
    number: u64,
    latest_number: Arc<AtomicU64>,
}

impl TranscriptionTicket {
    /// Whether the transcription should go on.
    pub fn is_still_wanted(&self) -> bool {
        self.latest_number.load(Ordering::SeqCst) == self.number
    }
}

/// A model, as the dialog lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechModelView {
    /// `"fast"`, `"balanced"` or `"accurate"`.
    pub name: &'static str,
    /// Its size, in megabytes.
    pub size_in_megabytes: u64,
    /// Whether it is on this computer.
    pub is_downloaded: bool,
}

/// What the dialog shows about models.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechModelsView {
    /// Every model, quickest first.
    pub models: Vec<SpeechModelView>,
    /// The one chosen when none is.
    pub default_model: &'static str,
    /// Where models come from, said before a download.
    pub source: &'static str,
    /// Where they are kept.
    pub folder: String,
}

/// The models and whether each is on this computer.
///
/// # Errors
///
/// When the system has no folder for application data.
pub fn speech_models() -> CommandResult<SpeechModelsView> {
    let store = model_store()?;
    Ok(SpeechModelsView {
        models: SpeechModel::ALL
            .into_iter()
            .map(|model| SpeechModelView {
                name: model.name(),
                size_in_megabytes: model.size_in_megabytes(),
                is_downloaded: store.downloaded_path(model).is_some(),
            })
            .collect(),
        default_model: SpeechModel::DEFAULT.name(),
        source: MODEL_SOURCE_DESCRIPTION,
        folder: store.folder().display().to_string(),
    })
}

/// What the dialog asks for.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionSettings {
    /// `"fast"`, `"balanced"` or `"accurate"`.
    pub model: String,
    /// `"fr"`, `"en"`…, or `None` to detect the language.
    pub language: Option<String>,
    /// The part of the timeline, or `None` for all of it.
    pub range: Option<TickRange>,
    /// The user agreed to download the model if it is missing.
    pub allow_model_download: bool,
}

/// What a transcription is doing, for the dialog's progress bar.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionProgressView {
    /// `"downloadingModel"`, `"loadingModel"`, `"mixingSound"` or
    /// `"recognisingSpeech"`.
    pub stage: &'static str,
    /// How far that stage is, from 0 to 1.
    pub fraction: f64,
}

/// One cue found, on the timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribedCue {
    /// When it appears.
    pub start_ticks: u64,
    /// When it disappears.
    pub end_ticks: u64,
    /// Its words.
    pub text: String,
}

/// What a transcription found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptView {
    /// The cues, in time order.
    pub cues: Vec<TranscribedCue>,
    /// The language spoken.
    pub language: String,
    /// The part of the timeline transcribed.
    pub range: TickRange,
}

/// Downloads the model if needed (and allowed), then transcribes `project`.
/// `on_progress` receives what it is doing.
///
/// # Errors
///
/// When the settings are wrong, the model is missing and may not be
/// downloaded ([`ErrorCode::SpeechModelMissing`]), the download or the
/// transcription fails, or a newer transcription replaced this one
/// ([`ErrorCode::Superseded`]).
pub fn transcribe_project(
    project: &Project,
    backend: &dyn MediaBackend,
    settings: &TranscriptionSettings,
    ticket: &TranscriptionTicket,
    mut on_progress: impl FnMut(TranscriptionProgressView),
) -> CommandResult<TranscriptView> {
    let model = SpeechModel::from_name(&settings.model).ok_or_else(|| {
        CommandError::new(
            ErrorCode::EditRefused,
            format!("there is no speech model called \"{}\"", settings.model),
        )
    })?;
    let range = match settings.range {
        Some(range) => Some(
            TimeRange::new(
                Timestamp::from_ticks(range.start_ticks),
                Timestamp::from_ticks(range.end_ticks),
            )
            .ok_or_else(|| {
                CommandError::new(ErrorCode::EditRefused, "the range ends before it starts")
            })?,
        ),
        None => None,
    };
    let store = model_store()?;
    let superseded = || CommandError::new(ErrorCode::Superseded, "a newer transcription started");
    let model_path = match store.downloaded_path(model) {
        Some(path) => path,
        None if settings.allow_model_download => store
            .download(model, |progress| {
                on_progress(TranscriptionProgressView {
                    stage: "downloadingModel",
                    fraction: progress.fraction(),
                });
                ticket.is_still_wanted()
            })
            .map_err(|error| CommandError::new(ErrorCode::SpeechModelNotDownloaded, error))?
            .ok_or_else(superseded)?,
        None => {
            return Err(CommandError::new(
                ErrorCode::SpeechModelMissing,
                format!(
                    "the {model} speech model ({} MB) is not on this computer",
                    model.size_in_megabytes()
                ),
            ));
        }
    };
    let request = TranscriptionRequest {
        model_path,
        language: settings.language.clone().filter(|code| !code.is_empty()),
        range,
        maximum_characters_per_cue: None,
    };
    let transcript = transcribe_timeline(project, backend, &request, |progress| {
        on_progress(TranscriptionProgressView {
            stage: match progress.stage {
                TranscriptionStage::LoadingModel => "loadingModel",
                TranscriptionStage::MixingSound => "mixingSound",
                TranscriptionStage::RecognisingSpeech => "recognisingSpeech",
            },
            fraction: progress.fraction,
        });
        ticket.is_still_wanted()
    })
    .map_err(command_error_for)?
    .ok_or_else(superseded)?;
    Ok(TranscriptView {
        cues: transcript
            .cues
            .iter()
            .map(|cue| TranscribedCue {
                start_ticks: cue.start.ticks(),
                end_ticks: cue.end.ticks(),
                text: cue.text.clone(),
            })
            .collect(),
        language: transcript.language,
        range: TickRange::from(transcript.range),
    })
}

fn model_store() -> CommandResult<SpeechModelStore> {
    SpeechModelStore::for_this_computer().map_err(CommandError::internal)
}

fn command_error_for(error: TranscriptionError) -> CommandError {
    match error {
        TranscriptionError::NothingToTranscribe { .. } => {
            CommandError::new(ErrorCode::EditRefused, error)
        }
        TranscriptionError::Media(_) => CommandError::new(ErrorCode::MediaUnreadable, error),
        TranscriptionError::Recognition(_) => {
            CommandError::new(ErrorCode::TranscriptionFailed, error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::project::ProjectSettings;
    use kadr_media::FfmpegBackend;

    #[test]
    fn a_newer_transcription_or_a_stop_ends_the_earlier_ones() {
        let transcriptions = Transcriptions::default();
        let first = transcriptions.start_new();
        assert!(first.is_still_wanted());
        let second = transcriptions.start_new();
        assert!(!first.is_still_wanted());
        transcriptions.stop_all();
        assert!(!second.is_still_wanted());
    }

    #[test]
    fn every_model_is_listed_with_its_size() {
        let view = speech_models().unwrap();
        let names: Vec<&str> = view.models.iter().map(|model| model.name).collect();
        assert_eq!(names, vec!["fast", "balanced", "accurate"]);
        assert_eq!(view.default_model, "balanced");
        assert!(view.source.contains("huggingface.co"));
    }

    #[test]
    fn wrong_settings_are_refused_before_anything_runs() {
        let backend = FfmpegBackend::new().unwrap();
        let project = Project::new(ProjectSettings::vertical_1080x1920());
        let ticket = Transcriptions::default().start_new();
        let settings = TranscriptionSettings {
            model: "huge".to_string(),
            language: None,
            range: None,
            allow_model_download: false,
        };
        let error = transcribe_project(&project, &backend, &settings, &ticket, |_| {}).unwrap_err();
        assert_eq!(error.code, ErrorCode::EditRefused);
        let backwards = TranscriptionSettings {
            model: "fast".to_string(),
            range: Some(TickRange {
                start_ticks: 10,
                end_ticks: 5,
            }),
            ..settings
        };
        let error =
            transcribe_project(&project, &backend, &backwards, &ticket, |_| {}).unwrap_err();
        assert_eq!(error.code, ErrorCode::EditRefused);
    }
}
