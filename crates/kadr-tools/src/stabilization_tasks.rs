//! Stabilisation analyses running in the background, followed by a task
//! identifier.
//!
//! Measuring the camera's motion decodes the whole clip and a second around
//! it: about a second for every 60 to 80 frames of 1080p. The `stabilize_clip`
//! tool starts one of these tasks and answers at once with its identifier
//! (`"stabilize-1"`); `get_stabilization_status` follows it and
//! `cancel_stabilization` stops it.
//!
//! As for blurs (`blur_tasks.rs`), the analysis runs on its own thread, on its
//! own copy of what it needs, and its result is **added to the project by the
//! toolbox**, at the start of the next tool call or when its host asks
//! ([`crate::KadrToolbox::apply_finished_background_work`]). Only to the same
//! opening of the project, recorded with the clip when the analysis starts
//! ([`AnalysedClip`]): a renamed project, or one saved under another name,
//! keeps the result; a project closed or opened again does not.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use kadr_core::ids::{ClipId, EffectId};
use kadr_engine::{
    CameraPathReport, MediaBackend, StabilizationError, StabilizationRequest, StabilizationSummary,
    TrackingCancellation, TrackingProgress, analyse_camera_path,
};

use crate::blur_tasks::AnalysedClip;
use crate::output::ToolError;

/// Where an analysis stands.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum StabilizationTaskState {
    /// Still analysing.
    Running {
        /// Frames analysed so far, and in total.
        progress: TrackingProgress,
    },
    /// Analysed; waiting to be added to the project by the toolbox.
    Analysed {
        /// The measured camera path.
        report: Arc<CameraPathReport>,
        /// How long the analysis took.
        duration: Duration,
    },
    /// Added to the project.
    Applied {
        /// The stabilisation created or replaced.
        effect_id: EffectId,
        /// What it does to the video.
        summary: StabilizationSummary,
        /// How long the analysis took.
        duration: Duration,
    },
    /// The analysis failed, or its result could not be added; nothing changed.
    Failed {
        /// Why, in plain words.
        reason: String,
    },
    /// The analysis was cancelled; nothing changed.
    Cancelled,
}

/// One analysis, as seen by the tools.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StabilizationTaskStatus {
    /// For example `"stabilize-1"`.
    pub(crate) task_id: String,
    /// The clip being analysed.
    pub(crate) clip_id: ClipId,
    /// Time since the analysis started (its duration once finished).
    pub(crate) elapsed: Duration,
    /// Where it stands.
    pub(crate) state: StabilizationTaskState,
}

/// A finished analysis to add to the project.
#[derive(Debug, Clone)]
pub(crate) struct AnalysedStabilization {
    /// The task's number.
    pub(crate) task_number: u64,
    /// For example `"stabilize-1"`.
    pub(crate) task_id: String,
    /// The clip analysed, and its project, as they were when it started.
    pub(crate) clip: AnalysedClip,
    /// The smoothing Claude asked for. Without one, the clip's stabilisation
    /// keeps the smoothing it has when the analysis ends (a change made while it
    /// ran included), and a new one gets the default.
    pub(crate) requested_smoothing_in_seconds: Option<f32>,
    /// The measured camera path.
    pub(crate) report: Arc<CameraPathReport>,
    /// How long the analysis took.
    pub(crate) duration: Duration,
}

/// An analysis stopped before its result was added to the project.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StoppedStabilization {
    /// For example `"stabilize-1"`.
    pub(crate) task_id: String,
    /// The clip it analysed.
    pub(crate) clip_id: ClipId,
    /// The project file the clip belongs to.
    pub(crate) project_file: PathBuf,
}

#[derive(Debug)]
struct StabilizationTask {
    clip: AnalysedClip,
    requested_smoothing_in_seconds: Option<f32>,
    started_at: Instant,
    state: Arc<Mutex<StabilizationTaskState>>,
    cancellation: TrackingCancellation,
}

impl StabilizationTask {
    fn state(&self) -> StabilizationTaskState {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_state(&self, new_state: StabilizationTaskState) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = new_state;
    }

    fn is_unfinished(&self) -> bool {
        matches!(
            self.state(),
            StabilizationTaskState::Running { .. } | StabilizationTaskState::Analysed { .. }
        )
    }
}

/// The analyses started since the toolbox was created, by identifier.
#[derive(Debug, Default)]
pub(crate) struct StabilizationTasks {
    tasks: BTreeMap<u64, StabilizationTask>,
    last_task_number: u64,
}

impl StabilizationTasks {
    /// Starts analysing `request` (of `clip`, as it is now) on a background
    /// thread and returns the task identifier at once.
    ///
    /// # Errors
    ///
    /// Fails when an analysis of the same clip, in the same opening of its
    /// project, is still running, or the thread cannot be started. The same id
    /// in another project, or in the same file opened again, names another
    /// clip: the earlier analysis cannot be added there anyway.
    pub(crate) fn start(
        &mut self,
        clip: AnalysedClip,
        requested_smoothing_in_seconds: Option<f32>,
        request: StabilizationRequest,
        backend: Arc<dyn MediaBackend>,
    ) -> Result<String, ToolError> {
        let clip_id = clip.clip_id;
        if let Some((task_number, _)) = self.tasks.iter().find(|(_, task)| {
            task.clip.clip_id == clip_id
                && task.clip.project_opening == clip.project_opening
                && task.is_unfinished()
        }) {
            return Err(ToolError::new(format!(
                "{} is still stabilising clip {clip_id}: wait for it (get_stabilization_status) \
                 or cancel it (cancel_stabilization) first",
                task_identifier(*task_number)
            )));
        }
        let state = Arc::new(Mutex::new(StabilizationTaskState::Running {
            progress: TrackingProgress {
                analysed_frame_count: 0,
                total_frame_count: request.frame_count(),
            },
        }));
        let cancellation = TrackingCancellation::new();
        let started_at = Instant::now();
        spawn_analysis_thread(
            request,
            backend,
            Arc::clone(&state),
            cancellation.clone(),
            started_at,
        )?;
        Ok(self.add_task(StabilizationTask {
            clip,
            requested_smoothing_in_seconds,
            started_at,
            state,
            cancellation,
        }))
    }

    /// Records `task` under the next number, and returns its identifier.
    fn add_task(&mut self, task: StabilizationTask) -> String {
        self.last_task_number += 1;
        self.tasks.insert(self.last_task_number, task);
        task_identifier(self.last_task_number)
    }

    /// Records an analysis of `clip` still running, as if a thread ran it, and
    /// returns its identifier: for the tests of what is refused meanwhile.
    #[cfg(test)]
    pub(crate) fn add_running_task(&mut self, clip: AnalysedClip) -> String {
        self.add_task(StabilizationTask {
            clip,
            requested_smoothing_in_seconds: None,
            started_at: Instant::now(),
            state: Arc::new(Mutex::new(StabilizationTaskState::Running {
                progress: TrackingProgress {
                    analysed_frame_count: 0,
                    total_frame_count: 1,
                },
            })),
            cancellation: TrackingCancellation::new(),
        })
    }

    /// Records an analysis of `clip` that already ended with `report`, as if
    /// a thread had run it, and returns its identifier: for the tests of what
    /// is done with a result.
    #[cfg(test)]
    pub(crate) fn add_analysed_task(
        &mut self,
        clip: AnalysedClip,
        requested_smoothing_in_seconds: Option<f32>,
        report: CameraPathReport,
    ) -> String {
        self.add_task(StabilizationTask {
            clip,
            requested_smoothing_in_seconds,
            started_at: Instant::now(),
            state: Arc::new(Mutex::new(StabilizationTaskState::Analysed {
                report: Arc::new(report),
                duration: Duration::ZERO,
            })),
            cancellation: TrackingCancellation::new(),
        })
    }

    /// The status of one task.
    ///
    /// # Errors
    ///
    /// Fails when no task has this identifier; the message lists the existing ones.
    pub(crate) fn status(&self, task_id: &str) -> Result<StabilizationTaskStatus, ToolError> {
        let task_number = self.require_task_number(task_id)?;
        Ok(self.status_of(task_number))
    }

    /// The status of every task, oldest first.
    pub(crate) fn all_statuses(&self) -> Vec<StabilizationTaskStatus> {
        self.tasks
            .keys()
            .map(|task_number| self.status_of(*task_number))
            .collect()
    }

    /// Asks a running analysis to stop (within one frame). A finished analysis
    /// is not undone: use `undo` or `remove_effect` for that.
    ///
    /// # Errors
    ///
    /// Fails when no task has this identifier.
    pub(crate) fn cancel(&self, task_id: &str) -> Result<StabilizationTaskStatus, ToolError> {
        let task_number = self.require_task_number(task_id)?;
        if let Some(task) = self.tasks.get(&task_number) {
            task.cancellation.cancel();
            // An analysis that finished but was not added yet is dropped too.
            if matches!(task.state(), StabilizationTaskState::Analysed { .. }) {
                task.set_state(StabilizationTaskState::Cancelled);
            }
        }
        Ok(self.status_of(task_number))
    }

    /// Stops every analysis whose result was not added to the project yet
    /// (still running, or finished and waiting): none of them is added any
    /// more. Returns them, oldest first.
    pub(crate) fn stop_unfinished(&self) -> Vec<StoppedStabilization> {
        self.tasks
            .iter()
            .filter(|(_, task)| task.is_unfinished())
            .map(|(task_number, task)| {
                // The thread checks the cancellation after its last frame, so
                // it ends as cancelled too.
                task.cancellation.cancel();
                task.set_state(StabilizationTaskState::Cancelled);
                StoppedStabilization {
                    task_id: task_identifier(*task_number),
                    clip_id: task.clip.clip_id,
                    project_file: task.clip.project_file.clone(),
                }
            })
            .collect()
    }

    /// The finished analyses not yet added to the project, oldest first. Each
    /// must then get its outcome with [`Self::record_outcome`].
    pub(crate) fn analysed_stabilizations(&self) -> Vec<AnalysedStabilization> {
        self.tasks
            .iter()
            .filter_map(|(task_number, task)| match task.state() {
                StabilizationTaskState::Analysed { report, duration } => {
                    Some(AnalysedStabilization {
                        task_number: *task_number,
                        task_id: task_identifier(*task_number),
                        clip: task.clip.clone(),
                        requested_smoothing_in_seconds: task.requested_smoothing_in_seconds,
                        report,
                        duration,
                    })
                }
                _ => None,
            })
            .collect()
    }

    /// Records what happened to an analysed stabilisation: applied, or failed.
    pub(crate) fn record_outcome(&self, task_number: u64, outcome: StabilizationTaskState) {
        if let Some(task) = self.tasks.get(&task_number) {
            task.set_state(outcome);
        }
    }

    fn status_of(&self, task_number: u64) -> StabilizationTaskStatus {
        let task = &self.tasks[&task_number];
        let state = task.state();
        let elapsed = match &state {
            StabilizationTaskState::Analysed { duration, .. }
            | StabilizationTaskState::Applied { duration, .. } => *duration,
            _ => task.started_at.elapsed(),
        };
        StabilizationTaskStatus {
            task_id: task_identifier(task_number),
            clip_id: task.clip.clip_id,
            elapsed,
            state,
        }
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
                "none (stabilize_clip did not start an analysis since Kadr started)".to_string()
            } else {
                existing.join(", ")
            };
            ToolError::new(format!(
                "there is no stabilisation task \"{task_id}\"; existing tasks: {existing}"
            ))
        })
    }
}

const TASK_IDENTIFIER_PREFIX: &str = "stabilize-";

fn task_identifier(task_number: u64) -> String {
    format!("{TASK_IDENTIFIER_PREFIX}{task_number}")
}

/// Runs the analysis on its own thread, recording progress and the outcome in `state`.
fn spawn_analysis_thread(
    request: StabilizationRequest,
    backend: Arc<dyn MediaBackend>,
    state: Arc<Mutex<StabilizationTaskState>>,
    cancellation: TrackingCancellation,
    started_at: Instant,
) -> Result<(), ToolError> {
    thread::Builder::new()
        .name("kadr-stabilization".to_string())
        .spawn(move || {
            let progress_state = Arc::clone(&state);
            let progress_cancellation = cancellation.clone();
            let mut record_progress = move |progress: TrackingProgress| {
                // A stopped analysis stays cancelled until its thread ends.
                if !progress_cancellation.is_cancelled() {
                    *progress_state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) =
                        StabilizationTaskState::Running { progress };
                }
            };
            let result = analyse_camera_path(
                backend.as_ref(),
                &request,
                &mut record_progress,
                &cancellation,
            );
            let final_state = match result {
                Ok(report) => StabilizationTaskState::Analysed {
                    report: Arc::new(report),
                    duration: started_at.elapsed(),
                },
                Err(StabilizationError::Cancelled) => StabilizationTaskState::Cancelled,
                Err(error) => StabilizationTaskState::Failed {
                    reason: error.to_string(),
                },
            };
            let mut current = state.lock().unwrap_or_else(PoisonError::into_inner);
            // A cancellation that arrived after the last frame still wins.
            *current = if cancellation.is_cancelled() {
                StabilizationTaskState::Cancelled
            } else {
                final_state
            };
        })
        .map(|_| ())
        .map_err(|error| ToolError::new(format!("the analysis could not be started: {error}")))
}
