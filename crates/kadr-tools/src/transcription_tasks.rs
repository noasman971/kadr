//! Speech transcriptions running in the background, followed by a task
//! identifier (decision record 0057).
//!
//! Recognising a minute of speech takes 5 to 60 seconds depending on the model,
//! and a model may have to be downloaded first. `transcribe_speech` starts one
//! of these tasks and answers at once with its identifier (`"speech-1"`);
//! `get_transcription_status` follows it and `cancel_transcription` stops it.
//!
//! The task works on its own copy of the project, taken when it starts. As with
//! tracking analyses (`blur_tasks.rs`), its cues are **added to the project by
//! the toolbox**, at the start of the next tool call or when its host asks;
//! only to the same opening of the project, recorded when the task starts
//! (a renamed project, or one saved under another name, keeps the cues; a
//! project closed or opened again does not), and only if the sound heard is
//! still where it was ([`SoundLayout`]), since the cues are timeline times.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use kadr_core::ids::TrackId;
use kadr_core::project::Project;
use kadr_engine::MediaBackend;
use kadr_engine::automatic_subtitles::{
    SoundLayout, SpeechModel, SpeechModelStore, Transcript, TranscriptDestination,
    TranscriptionRequest, TranscriptionStage, transcribe_timeline,
};

use crate::output::ToolError;

/// What a task is doing while it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TranscriptionTaskStage {
    /// Downloading the model, once.
    DownloadingModel,
    /// One of the transcription's own stages.
    Transcribing(TranscriptionStage),
}

/// Where a transcription stands.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TranscriptionTaskState {
    /// Still working.
    Running {
        /// What it is doing.
        stage: TranscriptionTaskStage,
        /// How far that stage is, from 0 to 1.
        fraction: f64,
    },
    /// Transcribed; waiting to be added to the project by the toolbox.
    Transcribed {
        /// What was found.
        transcript: Arc<Transcript>,
        /// How long it took.
        duration: Duration,
    },
    /// Added to the project (or nothing was said: no cue, nothing changed).
    Applied {
        /// The subtitle track holding the cues, if any were found.
        track_id: Option<TrackId>,
        /// How many cues were added.
        cue_count: usize,
        /// The language spoken.
        language: String,
        /// How long it took.
        duration: Duration,
    },
    /// The transcription failed, or its cues could not be added; nothing changed.
    Failed {
        /// Why, in plain words.
        reason: String,
    },
    /// Cancelled; nothing changed.
    Cancelled,
}

/// One task, as seen by the tools.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TranscriptionTaskStatus {
    /// For example `"speech-1"`.
    pub(crate) task_id: String,
    /// The model used.
    pub(crate) model: SpeechModel,
    /// Time since the task started (its duration once finished).
    pub(crate) elapsed: Duration,
    /// Where it stands.
    pub(crate) state: TranscriptionTaskState,
}

/// A finished transcription to add to the project.
#[derive(Debug, Clone)]
pub(crate) struct FinishedTranscription {
    /// The task's number.
    pub(crate) task_number: u64,
    /// For example `"speech-1"`.
    pub(crate) task_id: String,
    /// The opening of the project transcribed
    /// ([`crate::EditableProject::opening_identity`]): the cues are only added
    /// to that one.
    pub(crate) project_opening: u64,
    /// The project's file when the transcription started, to name it.
    pub(crate) project_file: PathBuf,
    /// Where the cues go.
    pub(crate) destination: TranscriptDestination,
    /// Where the sound heard was on the timeline: the cues fit only a project
    /// whose sound is still there.
    pub(crate) sound_layout: Arc<SoundLayout>,
    /// What was found.
    pub(crate) transcript: Arc<Transcript>,
    /// How long it took.
    pub(crate) duration: Duration,
}

/// What a new task needs.
pub(crate) struct TranscriptionTaskRequest {
    /// The project as it is now.
    pub(crate) project: Project,
    /// Its opening ([`crate::EditableProject::opening_identity`]).
    pub(crate) project_opening: u64,
    /// Its file.
    pub(crate) project_file: PathBuf,
    /// Where models are kept.
    pub(crate) model_store: SpeechModelStore,
    /// The model to use (downloaded first if missing).
    pub(crate) model: SpeechModel,
    /// What to transcribe; its `model_path` is filled by the task.
    pub(crate) transcription: TranscriptionRequest,
    /// Where the cues go.
    pub(crate) destination: TranscriptDestination,
}

#[derive(Debug)]
struct TranscriptionTask {
    project_opening: u64,
    project_file: PathBuf,
    model: SpeechModel,
    destination: TranscriptDestination,
    sound_layout: Arc<SoundLayout>,
    started_at: Instant,
    state: Arc<Mutex<TranscriptionTaskState>>,
    stop_requested: Arc<AtomicBool>,
}

impl TranscriptionTask {
    fn state(&self) -> TranscriptionTaskState {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_state(&self, new_state: TranscriptionTaskState) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = new_state;
    }

    /// Stops the task if its cues were not added yet (still running, or
    /// finished and waiting), and returns whether it did. The thread keeps a
    /// cancellation as its outcome.
    fn stop_if_unfinished(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let is_unfinished = matches!(
            *state,
            TranscriptionTaskState::Running { .. } | TranscriptionTaskState::Transcribed { .. }
        );
        if is_unfinished {
            self.stop_requested.store(true, Ordering::SeqCst);
            *state = TranscriptionTaskState::Cancelled;
        }
        is_unfinished
    }
}

/// A transcription stopped before its cues were added to the project.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StoppedTranscription {
    /// For example `"speech-1"`.
    pub(crate) task_id: String,
    /// The project file it transcribed.
    pub(crate) project_file: PathBuf,
}

/// The transcriptions started since the toolbox was created, by number.
#[derive(Debug, Default)]
pub(crate) struct TranscriptionTasks {
    tasks: BTreeMap<u64, TranscriptionTask>,
    last_task_number: u64,
}

impl TranscriptionTasks {
    /// Starts `request` on a background thread and returns the task identifier
    /// at once.
    ///
    /// # Errors
    ///
    /// Fails when another transcription is still running (they would compete for
    /// the processor), or the thread cannot be started. One running on another
    /// opening of a project can never be added: the refusal says to cancel it
    /// rather than wait for it.
    pub(crate) fn start(
        &mut self,
        request: TranscriptionTaskRequest,
        backend: Arc<dyn MediaBackend>,
    ) -> Result<String, ToolError> {
        if let Some((running, task)) = self.unfinished_task() {
            return Err(ToolError::new(
                if task.project_opening == request.project_opening {
                    format!(
                        "{running} is still transcribing: wait for it (get_transcription_status) \
                         or cancel it (cancel_transcription) first"
                    )
                } else {
                    format!(
                        "{running} is still transcribing \"{}\", which was closed or opened again \
                         since, so its cues will never be added: cancel it (cancel_transcription), \
                         then call transcribe_speech again",
                        task.project_file.display()
                    )
                },
            ));
        }
        let state = Arc::new(Mutex::new(TranscriptionTaskState::Running {
            stage: TranscriptionTaskStage::Transcribing(TranscriptionStage::LoadingModel),
            fraction: 0.0,
        }));
        let stop_requested = Arc::new(AtomicBool::new(false));
        let started_at = Instant::now();
        let task = TranscriptionTask {
            project_opening: request.project_opening,
            project_file: request.project_file.clone(),
            model: request.model,
            destination: request.destination.clone(),
            sound_layout: Arc::new(SoundLayout::of(&request.project)),
            started_at,
            state: Arc::clone(&state),
            stop_requested: Arc::clone(&stop_requested),
        };
        spawn_transcription_thread(request, backend, state, stop_requested, started_at)?;
        self.last_task_number += 1;
        self.tasks.insert(self.last_task_number, task);
        Ok(task_identifier(self.last_task_number))
    }

    /// The status of one task.
    ///
    /// # Errors
    ///
    /// Fails when no task has this identifier; the message lists the existing ones.
    pub(crate) fn status(&self, task_id: &str) -> Result<TranscriptionTaskStatus, ToolError> {
        let task_number = self.require_task_number(task_id)?;
        Ok(self.status_of(task_number))
    }

    /// The status of every task, oldest first.
    pub(crate) fn all_statuses(&self) -> Vec<TranscriptionTaskStatus> {
        self.tasks
            .keys()
            .map(|task_number| self.status_of(*task_number))
            .collect()
    }

    /// Asks a running transcription to stop. A finished one is not undone.
    ///
    /// # Errors
    ///
    /// Fails when no task has this identifier.
    pub(crate) fn cancel(&self, task_id: &str) -> Result<TranscriptionTaskStatus, ToolError> {
        let task_number = self.require_task_number(task_id)?;
        if let Some(task) = self.tasks.get(&task_number) {
            task.stop_requested.store(true, Ordering::SeqCst);
            match task.state() {
                TranscriptionTaskState::Running { .. }
                | TranscriptionTaskState::Transcribed { .. } => {
                    task.set_state(TranscriptionTaskState::Cancelled);
                }
                _ => {}
            }
        }
        Ok(self.status_of(task_number))
    }

    /// Stops every transcription whose cues were not added to the project yet
    /// (still running, or finished and waiting): none of them is added any
    /// more. Returns them, oldest first.
    pub(crate) fn stop_unfinished(&self) -> Vec<StoppedTranscription> {
        self.tasks
            .iter()
            .filter(|(_, task)| task.stop_if_unfinished())
            .map(|(task_number, task)| StoppedTranscription {
                task_id: task_identifier(*task_number),
                project_file: task.project_file.clone(),
            })
            .collect()
    }

    /// The finished transcriptions not yet added to the project, oldest first.
    /// Each must then get its outcome with [`Self::record_outcome`].
    pub(crate) fn finished_transcriptions(&self) -> Vec<FinishedTranscription> {
        self.tasks
            .iter()
            .filter_map(|(task_number, task)| match task.state() {
                TranscriptionTaskState::Transcribed {
                    transcript,
                    duration,
                } => Some(FinishedTranscription {
                    task_number: *task_number,
                    task_id: task_identifier(*task_number),
                    project_opening: task.project_opening,
                    project_file: task.project_file.clone(),
                    destination: task.destination.clone(),
                    sound_layout: Arc::clone(&task.sound_layout),
                    transcript,
                    duration,
                }),
                _ => None,
            })
            .collect()
    }

    /// Whether a transcription finished and waits to be added.
    pub(crate) fn has_finished_transcriptions(&self) -> bool {
        self.tasks
            .values()
            .any(|task| matches!(task.state(), TranscriptionTaskState::Transcribed { .. }))
    }

    /// Records what happened to a finished transcription: applied, or failed.
    pub(crate) fn record_outcome(&self, task_number: u64, outcome: TranscriptionTaskState) {
        if let Some(task) = self.tasks.get(&task_number) {
            task.set_state(outcome);
        }
    }

    fn status_of(&self, task_number: u64) -> TranscriptionTaskStatus {
        let task = &self.tasks[&task_number];
        let state = task.state();
        let elapsed = match &state {
            TranscriptionTaskState::Transcribed { duration, .. }
            | TranscriptionTaskState::Applied { duration, .. } => *duration,
            _ => task.started_at.elapsed(),
        };
        TranscriptionTaskStatus {
            task_id: task_identifier(task_number),
            model: task.model,
            elapsed,
            state,
        }
    }

    /// The first task whose cues were not added yet, with its identifier.
    fn unfinished_task(&self) -> Option<(String, &TranscriptionTask)> {
        self.tasks
            .iter()
            .find(|(_, task)| {
                matches!(
                    task.state(),
                    TranscriptionTaskState::Running { .. }
                        | TranscriptionTaskState::Transcribed { .. }
                )
            })
            .map(|(task_number, task)| (task_identifier(*task_number), task))
    }

    fn require_task_number(&self, task_id: &str) -> Result<u64, ToolError> {
        let task_number = task_id
            .trim()
            .strip_prefix(TASK_IDENTIFIER_PREFIX)
            .and_then(|number| number.parse::<u64>().ok())
            .filter(|number| self.tasks.contains_key(number));
        task_number.ok_or_else(|| {
            let existing: Vec<String> = self
                .tasks
                .keys()
                .map(|number| task_identifier(*number))
                .collect();
            let existing = if existing.is_empty() {
                "none (transcribe_speech was not called since Kadr started)".to_string()
            } else {
                existing.join(", ")
            };
            ToolError::new(format!(
                "there is no transcription task \"{task_id}\"; existing tasks: {existing}"
            ))
        })
    }
}

#[cfg(test)]
impl TranscriptionTasks {
    /// A transcription that has just finished, as if it had run on a copy of
    /// opening `project_opening` of `project_file`, whose sound was laid out as
    /// `sound_layout`. Returns its identifier.
    pub(crate) fn add_transcribed_for_tests(
        &mut self,
        project_opening: u64,
        project_file: PathBuf,
        sound_layout: SoundLayout,
        transcript: Transcript,
    ) -> String {
        let task = TranscriptionTask {
            project_opening,
            project_file,
            model: SpeechModel::Fast,
            destination: TranscriptDestination::NewTrack {
                track_name: None,
                style: None,
            },
            sound_layout: Arc::new(sound_layout),
            started_at: Instant::now(),
            state: Arc::new(Mutex::new(TranscriptionTaskState::Transcribed {
                transcript: Arc::new(transcript),
                duration: Duration::ZERO,
            })),
            stop_requested: Arc::new(AtomicBool::new(false)),
        };
        self.last_task_number += 1;
        self.tasks.insert(self.last_task_number, task);
        task_identifier(self.last_task_number)
    }

    /// A transcription of opening `project_opening` of `project_file` still
    /// recognising speech, as if a thread ran it. Returns its identifier, and
    /// the flag its thread would read to know it must stop.
    pub(crate) fn add_running_for_tests(
        &mut self,
        project_opening: u64,
        project_file: PathBuf,
        sound_layout: SoundLayout,
    ) -> (String, Arc<AtomicBool>) {
        let stop_requested = Arc::new(AtomicBool::new(false));
        let task = TranscriptionTask {
            project_opening,
            project_file,
            model: SpeechModel::Fast,
            destination: TranscriptDestination::NewTrack {
                track_name: None,
                style: None,
            },
            sound_layout: Arc::new(sound_layout),
            started_at: Instant::now(),
            state: Arc::new(Mutex::new(TranscriptionTaskState::Running {
                stage: TranscriptionTaskStage::Transcribing(TranscriptionStage::RecognisingSpeech),
                fraction: 0.5,
            })),
            stop_requested: Arc::clone(&stop_requested),
        };
        self.last_task_number += 1;
        self.tasks.insert(self.last_task_number, task);
        (task_identifier(self.last_task_number), stop_requested)
    }
}

const TASK_IDENTIFIER_PREFIX: &str = "speech-";

fn task_identifier(task_number: u64) -> String {
    format!("{TASK_IDENTIFIER_PREFIX}{task_number}")
}

/// Downloads the model if needed, then transcribes, on its own thread,
/// recording progress and the outcome in `state`.
fn spawn_transcription_thread(
    request: TranscriptionTaskRequest,
    backend: Arc<dyn MediaBackend>,
    state: Arc<Mutex<TranscriptionTaskState>>,
    stop_requested: Arc<AtomicBool>,
    started_at: Instant,
) -> Result<(), ToolError> {
    thread::Builder::new()
        .name("kadr-transcription".to_string())
        .spawn(move || {
            let record = |new_state: TranscriptionTaskState| {
                let mut current = state.lock().unwrap_or_else(PoisonError::into_inner);
                // A cancellation stays a cancellation.
                if *current != TranscriptionTaskState::Cancelled {
                    *current = new_state;
                }
            };
            let keep_going = || !stop_requested.load(Ordering::SeqCst);
            let outcome = run_transcription(request, backend.as_ref(), &record, &keep_going);
            let final_state = match outcome {
                Ok(Some(transcript)) => TranscriptionTaskState::Transcribed {
                    transcript: Arc::new(transcript),
                    duration: started_at.elapsed(),
                },
                Ok(None) => TranscriptionTaskState::Cancelled,
                Err(reason) => TranscriptionTaskState::Failed { reason },
            };
            record(final_state);
        })
        .map(|_| ())
        .map_err(|error| ToolError::new(format!("the transcription could not be started: {error}")))
}

fn run_transcription(
    request: TranscriptionTaskRequest,
    backend: &dyn MediaBackend,
    record: &dyn Fn(TranscriptionTaskState),
    keep_going: &dyn Fn() -> bool,
) -> Result<Option<Transcript>, String> {
    // What stopped downloads kept of a model in place, or of one not asked
    // for in a month, is deleted.
    request.model_store.remove_leftover_downloads();
    let model_path = match request.model_store.downloaded_path(request.model) {
        Some(path) => path,
        None => {
            let downloaded = request
                .model_store
                .download(request.model, |progress| {
                    record(TranscriptionTaskState::Running {
                        stage: TranscriptionTaskStage::DownloadingModel,
                        fraction: progress.fraction(),
                    });
                    keep_going()
                })
                .map_err(|error| error.to_string())?;
            match downloaded {
                Some(path) => path,
                None => return Ok(None),
            }
        }
    };
    let transcription = TranscriptionRequest {
        model_path,
        ..request.transcription
    };
    transcribe_timeline(&request.project, backend, &transcription, |progress| {
        record(TranscriptionTaskState::Running {
            stage: TranscriptionTaskStage::Transcribing(progress.stage),
            fraction: progress.fraction,
        });
        keep_going()
    })
    .map_err(|error| error.to_string())
}
