//! Automatic subtitles in the background (decision records 0057 and 0125), for
//! the apps' automatic-subtitles dialogs: the desktop's and the phone's.
//!
//! A dialog asks for a transcription of the project as it is; the model is
//! downloaded first if the user agreed. Only the latest transcription matters:
//! starting another or stopping (the dialog closed, the project closed or
//! replaced) makes the running one stop. Nothing changes in the project until
//! the dialog sends the cues back ([`TranscribedSubtitles`]), and they are
//! added only to the opening transcribed, and only if the sound heard has not
//! moved on the timeline meanwhile ([`add_transcribed_subtitles_to`]).
//!
//! Each app chooses where its models live (a [`SpeechModelStore`]): the
//! computer's application data folder for the desktop, the app's own folder on
//! a phone, and the model it offers first.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kadr_core::ids::TrackId;
use kadr_core::project::Project;
use kadr_core::time::{TimeRange, Timestamp};
use kadr_engine::automatic_subtitles::{
    MODEL_SOURCE_DESCRIPTION, SoundLayout, SpeechModelError, TimelineChangedWhileTranscribing,
    TranscriptionError, TranscriptionRequest, TranscriptionStage, transcribe_timeline,
};
pub use kadr_engine::automatic_subtitles::{SpeechModel, SpeechModelStore};
use kadr_media::MediaBackend;
use serde::{Deserialize, Serialize};

use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::editing::{EditOutcome, TickRange, add_transcribed_subtitles};
use crate::open_project::OpenProject;

pub use crate::editing::TranscribedCue;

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

/// A transcription a dialog asked for, ready to run off the project.
#[derive(Debug)]
pub struct StartedTranscription {
    /// The project as it was when the transcription started.
    pub project: Arc<Project>,
    /// Its opening ([`OpenProject::identity`]), for the cues to go back to it.
    pub opening_identity: u64,
    /// Wanted until a newer transcription starts or the project is left.
    pub ticket: TranscriptionTicket,
}

/// Starts a transcription of `open_project`, asked on the view of opening
/// `shown_opening` (the dialog's): takes a snapshot of the project, then a
/// ticket from `take_ticket`.
///
/// Call it **with the project held** (inside the app's lock on its open
/// project): whatever replaces the project holds it too, and then stops the
/// transcriptions of the project left, which ends this ticket. A ticket taken
/// once the project was let go could come after that stop, and transcribe the
/// project left for nothing.
///
/// # Errors
///
/// When another opening is open now ([`ErrorCode::ProjectChanged`]: the
/// request may have waited for the project while another one was opened,
/// whose track of the same id is another). No ticket is taken then: the
/// transcription running goes on.
pub fn start_transcription_of(
    open_project: &OpenProject,
    shown_opening: Option<u64>,
    take_ticket: impl FnOnce() -> TranscriptionTicket,
) -> CommandResult<StartedTranscription> {
    let (project, opening_identity) = open_project.snapshot_of_shown_opening(shown_opening)?;
    Ok(StartedTranscription {
        project,
        opening_identity,
        ticket: take_ticket(),
    })
}

/// A model, as a dialog lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechModelView {
    /// `"fast"`, `"balanced"` or `"accurate"`.
    pub name: &'static str,
    /// Its size, in megabytes.
    pub size_in_megabytes: u64,
    /// Whether it is on this device.
    pub is_downloaded: bool,
}

/// What a dialog shows about models.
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

/// The models, whether each is in `store`, and `default_model` as the one
/// offered first.
pub fn speech_models_in(store: &SpeechModelStore, default_model: SpeechModel) -> SpeechModelsView {
    SpeechModelsView {
        models: SpeechModel::ALL
            .into_iter()
            .map(|model| SpeechModelView {
                name: model.name(),
                size_in_megabytes: model.size_in_megabytes(),
                is_downloaded: store.downloaded_path(model).is_some(),
            })
            .collect(),
        default_model: default_model.name(),
        source: MODEL_SOURCE_DESCRIPTION,
        folder: store.folder().display().to_string(),
    }
}

/// What a dialog asks for.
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

/// What a transcription is doing, for a dialog's progress bar.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionProgressView {
    /// `"downloadingModel"`, `"loadingModel"`, `"mixingSound"` or
    /// `"recognisingSpeech"`.
    pub stage: &'static str,
    /// How far that stage is, from 0 to 1.
    pub fraction: f64,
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
    /// Where the sound heard was on the timeline ([`SoundLayout::fingerprint`]):
    /// the cues are added only if it is still there.
    pub sound_layout: String,
    /// The opening of the project transcribed ([`OpenProject::identity`]): the
    /// cues are added only to it, not to a project opened since.
    pub opening_identity: u64,
}

/// The cues of a transcription, sent back by a dialog to be added.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribedSubtitles {
    /// The cues, on the timeline.
    pub cues: Vec<TranscribedCue>,
    /// The language spoken (`"fr"`…), for the new track's name.
    pub language: String,
    /// The part of the timeline transcribed.
    pub range: TickRange,
    /// The subtitle track whose cues are replaced, or `None` for a new track.
    pub track_id: Option<TrackId>,
    /// [`TranscriptView::sound_layout`], as received.
    pub sound_layout: String,
    /// [`TranscriptView::opening_identity`], as received.
    pub opening_identity: u64,
}

/// Adds the cues of `subtitles` to `open_project`, as one undo step, on a new
/// subtitle track or in place of a track's cues over the transcribed range.
///
/// # Errors
///
/// [`ErrorCode::ProjectChanged`] when `open_project` is not the opening that
/// was transcribed (another project, or the same file again, was opened
/// meanwhile: its track of the same id is another track), checked first;
/// [`ErrorCode::TimelineChangedWhileTranscribing`] when its sound moved
/// ([`check_sound_layout`]); or the edit's refusal. Nothing changes then.
pub fn add_transcribed_subtitles_to(
    open_project: &mut OpenProject,
    subtitles: &TranscribedSubtitles,
) -> CommandResult<EditOutcome> {
    open_project.check_shown_opening(Some(subtitles.opening_identity))?;
    check_sound_layout(open_project.project(), &subtitles.sound_layout)?;
    open_project.edit(|session, _| {
        add_transcribed_subtitles(
            session,
            &subtitles.cues,
            &subtitles.language,
            subtitles.range,
            subtitles.track_id,
        )
    })
}

/// Checks that `project`'s sound is where the transcription heard it.
///
/// # Errors
///
/// [`ErrorCode::TimelineChangedWhileTranscribing`] when clips with sound were
/// moved, cut, trimmed, added, removed or given another speed since, or a
/// track holding some was muted or unmuted ([`SoundLayout`]): the cues would be
/// at the wrong times.
pub fn check_sound_layout(project: &Project, sound_layout: &str) -> CommandResult<()> {
    if SoundLayout::of(project).fingerprint() == sound_layout {
        Ok(())
    } else {
        Err(CommandError::new(
            ErrorCode::TimelineChangedWhileTranscribing,
            TimelineChangedWhileTranscribing,
        ))
    }
}

/// Downloads the model into `store` if needed (and allowed), then transcribes
/// `project`, a snapshot of opening `opening_identity` (sent back with the
/// cues). `on_progress` receives what it is doing.
///
/// # Errors
///
/// When the settings are wrong, the model is missing and may not be
/// downloaded ([`ErrorCode::SpeechModelMissing`]), the download or the
/// transcription fails, or a newer transcription replaced this one
/// ([`ErrorCode::Superseded`]).
pub fn transcribe_project(
    project: &Project,
    opening_identity: u64,
    backend: &dyn MediaBackend,
    store: &SpeechModelStore,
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
    let superseded = || CommandError::new(ErrorCode::Superseded, "a newer transcription started");
    // What stopped downloads kept of a model in place, or of one not asked
    // for in a month, is deleted.
    store.remove_leftover_downloads();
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
            .map_err(command_error_for_download)?
            .ok_or_else(superseded)?,
        None => {
            return Err(CommandError::new(
                ErrorCode::SpeechModelMissing,
                format!(
                    "the {model} speech model ({} MB) is not on this device",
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
        sound_layout: SoundLayout::of(project).fingerprint(),
        opening_identity,
    })
}

/// A model download's failure, for a dialog: another download of the model
/// running (Claude's, or another Kadr program's) is not a network failure.
fn command_error_for_download(error: SpeechModelError) -> CommandError {
    let code = match error {
        SpeechModelError::BeingDownloaded { .. } => ErrorCode::SpeechModelBeingDownloaded,
        _ => ErrorCode::SpeechModelNotDownloaded,
    };
    CommandError::new(code, error)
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
    fn a_model_downloaded_meanwhile_elsewhere_is_no_network_failure() {
        let error = command_error_for_download(SpeechModelError::BeingDownloaded {
            file_name: "ggml-small-q5_1.bin".to_string(),
        });
        assert_eq!(error.code, ErrorCode::SpeechModelBeingDownloaded);
        assert!(
            error.details.contains("already being downloaded"),
            "{error}"
        );
        let cut = command_error_for_download(SpeechModelError::Download {
            url: "ggml-small-q5_1.bin".to_string(),
            message: "connection reset".to_string(),
        });
        assert_eq!(cut.code, ErrorCode::SpeechModelNotDownloaded);
    }

    #[test]
    fn every_model_is_listed_with_its_size_and_the_store_s_folder() {
        let folder = tempfile::tempdir().unwrap();
        let store = SpeechModelStore::new(folder.path());
        let view = speech_models_in(&store, SpeechModel::Fast);
        let names: Vec<&str> = view.models.iter().map(|model| model.name).collect();
        assert_eq!(names, vec!["fast", "balanced", "accurate"]);
        assert!(view.models.iter().all(|model| !model.is_downloaded));
        assert!(view.models.iter().all(|model| model.size_in_megabytes > 0));
        assert_eq!(view.default_model, "fast");
        assert!(view.source.contains("huggingface.co"));
        assert_eq!(view.folder, folder.path().display().to_string());
    }

    #[test]
    fn a_start_on_the_opening_shown_takes_a_ticket_and_another_is_refused() {
        use kadr_core::project::ProjectSettings;

        let folder = tempfile::tempdir().unwrap();
        let open_project = OpenProject::create(
            folder.path().join("Interview.kadr"),
            ProjectSettings::landscape_1080p(),
            false,
        )
        .unwrap();
        let transcriptions = Transcriptions::default();
        let shown = open_project.identity();
        let started =
            start_transcription_of(&open_project, Some(shown), || transcriptions.start_new())
                .unwrap();
        assert_eq!(started.opening_identity, shown);
        assert!(started.ticket.is_still_wanted());

        let mut ticket_taken = false;
        let refused = start_transcription_of(&open_project, Some(shown + 1), || {
            ticket_taken = true;
            transcriptions.start_new()
        })
        .unwrap_err();
        assert_eq!(refused.code, ErrorCode::ProjectChanged);
        assert!(!ticket_taken, "a refused start took a ticket");
        assert!(started.ticket.is_still_wanted());
    }
}
