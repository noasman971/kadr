//! The `transcribe` command: subtitles made from the speech of a project, on
//! this computer (decision record 0057).

use std::error::Error;
use std::path::PathBuf;

use kadr_core::history::EditSession;
use kadr_engine::MediaBackend;
use kadr_engine::automatic_subtitles::{
    MODEL_SOURCE_DESCRIPTION, SpeechModel, SpeechModelStore, TranscriptDestination,
    TranscriptionProgress, TranscriptionRequest, TranscriptionStage, add_transcript_to_project,
    transcribe_timeline,
};
use kadr_engine::project_files::{load_project_file, save_project_file};

/// Progress is printed every this many percent.
const PROGRESS_STEP_IN_PERCENT: u32 = 10;

/// Everything the `transcribe` command was asked to do.
#[derive(Debug, Clone)]
pub struct TranscribeCommand {
    /// The `.kadr` project, changed in place.
    pub project: PathBuf,
    /// The spoken language, or `None` to detect it.
    pub language: Option<String>,
    /// The recognition model.
    pub model: SpeechModel,
    /// Whether the model may be downloaded if it is missing.
    pub download_model: bool,
}

/// Runs `transcribe`.
pub fn transcribe(
    backend: &dyn MediaBackend,
    command: &TranscribeCommand,
) -> Result<(), Box<dyn Error>> {
    let project = load_project_file(&command.project)?;
    let store = SpeechModelStore::for_this_computer()?;
    let model = command.model;
    // What stopped downloads kept of a model in place, or of one not asked
    // for in a month, is deleted.
    store.remove_leftover_downloads();
    let model_path = match store.downloaded_path(model) {
        Some(path) => path,
        None if command.download_model => {
            eprintln!(
                "Downloading the {model} speech model ({} MB) from {MODEL_SOURCE_DESCRIPTION}…",
                model.size_in_megabytes()
            );
            let mut printer = ProgressPrinter::default();
            store
                .download(model, |progress| {
                    printer.print("downloading", progress.fraction());
                    true
                })?
                .ok_or("the download stopped")?
        }
        None => {
            return Err(format!(
                "the {model} speech model ({} MB) is not on this computer: run again with \
                 --download-model to download it once from {MODEL_SOURCE_DESCRIPTION} (into {})",
                model.size_in_megabytes(),
                store.folder().display()
            )
            .into());
        }
    };
    let mut printer = ProgressPrinter::default();
    let transcript = transcribe_timeline(
        &project,
        backend,
        &TranscriptionRequest {
            model_path,
            language: command.language.clone(),
            range: None,
            maximum_characters_per_cue: None,
        },
        |progress: TranscriptionProgress| {
            let stage = match progress.stage {
                TranscriptionStage::LoadingModel => "loading the model",
                TranscriptionStage::MixingSound => "mixing the sound",
                TranscriptionStage::RecognisingSpeech => "recognising the speech",
            };
            printer.print(stage, progress.fraction);
            true
        },
    )?
    .ok_or("the transcription stopped")?;
    let mut session = EditSession::new(project)?;
    let added = session.transaction("Transcribe the speech", |transaction| {
        add_transcript_to_project(
            transaction,
            &transcript,
            &TranscriptDestination::NewTrack {
                track_name: None,
                style: None,
            },
        )
    })?;
    match added {
        None => println!(
            "No speech was found; {} is unchanged.",
            command.project.display()
        ),
        Some(added) => {
            save_project_file(session.project(), &command.project)?;
            println!(
                "Transcribed {} subtitle cue(s) ({}) into track {} of {}.",
                added.cue_ids.len(),
                transcript.language,
                added.track_id,
                command.project.display()
            );
        }
    }
    Ok(())
}

/// Prints a stage's progress on the error stream, every 10 %.
#[derive(Debug, Default)]
struct ProgressPrinter {
    last_stage: String,
    last_percent: Option<u32>,
}

impl ProgressPrinter {
    fn print(&mut self, stage: &str, fraction: f64) {
        let percent = (fraction.clamp(0.0, 1.0) * 100.0) as u32;
        let step = percent / PROGRESS_STEP_IN_PERCENT * PROGRESS_STEP_IN_PERCENT;
        if stage != self.last_stage || self.last_percent != Some(step) {
            eprintln!("{stage}: {step} %");
            self.last_stage = stage.to_string();
            self.last_percent = Some(step);
        }
    }
}
