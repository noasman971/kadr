//! Tracking analyses running in the background, followed by a task identifier.
//!
//! Following a region through a clip decodes the whole clip: a few seconds for a
//! short clip, about ten for a minute of 1080p. The `blur_region` tool starts
//! one of these tasks and answers at once with its identifier (`"blur-1"`);
//! `get_blur_status` follows it and `cancel_blur` stops it.
//!
//! The analysis runs on its own thread, on its own copy of what it needs (the
//! video file and the selection), so editing meanwhile is fine. Its result is
//! **added to the project by the toolbox**, not by the thread: the project
//! belongs to whoever runs the tool calls. The toolbox does it as soon as it
//! can: at the start of the next tool call, or when its host asks
//! ([`crate::KadrToolbox::apply_finished_background_work`]). Only to the same
//! opening of the project, and only while the clip shows what was analysed
//! ([`AnalysedClip`]): a renamed project, a "save as" or a moved clip keeps the
//! result; a project closed or opened again, or a clip cut or trimmed
//! meanwhile, does not (the pieces cut from it would show the face).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use kadr_core::effect::TrackedBlur;
use kadr_core::ids::{ClipId, EffectId};
use kadr_engine::{
    ClipFootage, MediaBackend, RegionTrackingError, RegionTrackingReport, RegionTrackingRequest,
    TrackingCancellation, TrackingProgress, track_region,
};

use crate::output::ToolError;
use crate::project_host::EditableProject;

/// What the analysis is for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum BlurTaskPurpose {
    /// A new tracked blur on the clip, with this style (its samples are empty).
    NewBlur {
        /// Style, shape and margin of the new blur.
        style: TrackedBlur,
    },
    /// A correction of an existing tracked blur, from a redrawn region.
    Correction {
        /// The blur being corrected.
        effect_id: EffectId,
        /// The style, shape and margin to give it, if they change too.
        new_style: Option<TrackedBlur>,
    },
}

/// Where an analysis stands.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum BlurTaskState {
    /// Still analysing.
    Running {
        /// Frames analysed so far, and in total.
        progress: TrackingProgress,
    },
    /// Analysed; waiting to be added to the project by the toolbox.
    Analysed {
        /// What the tracker found.
        report: Arc<RegionTrackingReport>,
        /// How long the analysis took.
        duration: Duration,
    },
    /// Added to the project.
    Applied {
        /// The tracked blur created or corrected.
        effect_id: EffectId,
        /// Frames the tracker was confident, uncertain and lost on.
        confidence_counts: (usize, usize, usize),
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
pub(crate) struct BlurTaskStatus {
    /// For example `"blur-1"`.
    pub(crate) task_id: String,
    /// The clip being analysed.
    pub(crate) clip_id: ClipId,
    /// The project's file when the analysis started.
    pub(crate) project_file: PathBuf,
    /// New blur or correction.
    pub(crate) purpose: BlurTaskPurpose,
    /// Time since the analysis started (its duration once finished).
    pub(crate) elapsed: Duration,
    /// Where it stands.
    pub(crate) state: BlurTaskState,
}

/// The clip an analysis is about, as it was when the analysis started.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AnalysedClip {
    /// The clip.
    pub(crate) clip_id: ClipId,
    /// The opening of the project the clip belongs to
    /// ([`crate::EditableProject::opening_identity`]): the result is only added
    /// to that one.
    pub(crate) project_opening: u64,
    /// The project's file then, to name it.
    pub(crate) project_file: PathBuf,
    /// What the clip showed of its video: the result is only added while it
    /// still shows exactly that.
    pub(crate) footage: ClipFootage,
}

impl AnalysedClip {
    /// Clip `clip_id` of `session`'s project as an analysis starting now sees
    /// it. A stabilisation records it too (`stabilization_tasks.rs`).
    ///
    /// # Errors
    ///
    /// The clip does not exist, or does not show a video on a video track.
    pub(crate) fn now(
        session: &dyn EditableProject,
        clip_id: ClipId,
    ) -> Result<Self, RegionTrackingError> {
        Ok(Self {
            clip_id,
            project_opening: session.opening_identity(),
            project_file: session.file_path().to_path_buf(),
            footage: ClipFootage::of_clip(session.project(), clip_id)?,
        })
    }
}

/// A finished analysis to add to the project.
#[derive(Debug, Clone)]
pub(crate) struct AnalysedBlur {
    /// The task's number.
    pub(crate) task_number: u64,
    /// For example `"blur-1"`.
    pub(crate) task_id: String,
    /// The clip analysed, and its project.
    pub(crate) clip: AnalysedClip,
    /// New blur or correction.
    pub(crate) purpose: BlurTaskPurpose,
    /// What was analysed.
    pub(crate) request: RegionTrackingRequest,
    /// What the tracker found.
    pub(crate) report: Arc<RegionTrackingReport>,
    /// How long the analysis took.
    pub(crate) duration: Duration,
}

#[derive(Debug)]
struct BlurTask {
    clip: AnalysedClip,
    purpose: BlurTaskPurpose,
    request: RegionTrackingRequest,
    started_at: Instant,
    state: Arc<Mutex<BlurTaskState>>,
    cancellation: TrackingCancellation,
}

impl BlurTask {
    fn state(&self) -> BlurTaskState {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_state(&self, new_state: BlurTaskState) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = new_state;
    }
}

/// The analyses started since the toolbox was created, by identifier.
#[derive(Debug, Default)]
pub(crate) struct BlurTasks {
    tasks: BTreeMap<u64, BlurTask>,
    last_task_number: u64,
}

impl BlurTasks {
    /// Starts analysing `request` on a background thread and returns the task
    /// identifier at once.
    ///
    /// # Errors
    ///
    /// Fails when a correction of the same blur, in the same opening of its
    /// project, is still running, or the thread cannot be started. The same ids
    /// in another project, or in the same file opened again, name another blur:
    /// the earlier correction cannot be added there anyway.
    pub(crate) fn start(
        &mut self,
        clip: AnalysedClip,
        purpose: BlurTaskPurpose,
        request: RegionTrackingRequest,
        backend: Arc<dyn MediaBackend>,
    ) -> Result<String, ToolError> {
        let clip_id = clip.clip_id;
        if let BlurTaskPurpose::Correction { effect_id, .. } = &purpose
            && let Some(running) = self.unfinished_task_correcting(&clip, *effect_id)
        {
            return Err(ToolError::new(format!(
                "{running} is still correcting blur {effect_id} of clip {clip_id}: wait for it \
                 (get_blur_status) or cancel it (cancel_blur) before correcting it again"
            )));
        }
        let state = Arc::new(Mutex::new(BlurTaskState::Running {
            progress: TrackingProgress {
                analysed_frame_count: 0,
                total_frame_count: 0,
            },
        }));
        let cancellation = TrackingCancellation::new();
        let started_at = Instant::now();
        spawn_analysis_thread(
            request.clone(),
            backend,
            Arc::clone(&state),
            cancellation.clone(),
            started_at,
        )?;
        Ok(self.add_task(BlurTask {
            clip,
            purpose,
            request,
            started_at,
            state,
            cancellation,
        }))
    }

    /// Records `task` under the next number, and returns its identifier.
    fn add_task(&mut self, task: BlurTask) -> String {
        self.last_task_number += 1;
        self.tasks.insert(self.last_task_number, task);
        task_identifier(self.last_task_number)
    }

    /// Records an analysis of `request` still running, as if a thread ran it,
    /// and returns its identifier: for the tests of what is refused meanwhile.
    #[cfg(test)]
    pub(crate) fn add_running_task(
        &mut self,
        clip: AnalysedClip,
        purpose: BlurTaskPurpose,
        request: RegionTrackingRequest,
    ) -> String {
        self.add_task(BlurTask {
            clip,
            purpose,
            request,
            started_at: Instant::now(),
            state: Arc::new(Mutex::new(BlurTaskState::Running {
                progress: TrackingProgress {
                    analysed_frame_count: 0,
                    total_frame_count: 1,
                },
            })),
            cancellation: TrackingCancellation::new(),
        })
    }

    /// Records an analysis of `request` that already ended with `report`, as if
    /// a thread had run it, and returns its identifier: for the tests of what
    /// is done with a result.
    #[cfg(test)]
    pub(crate) fn add_analysed_task(
        &mut self,
        clip: AnalysedClip,
        purpose: BlurTaskPurpose,
        request: RegionTrackingRequest,
        report: RegionTrackingReport,
    ) -> String {
        self.add_task(BlurTask {
            clip,
            purpose,
            request,
            started_at: Instant::now(),
            state: Arc::new(Mutex::new(BlurTaskState::Analysed {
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
    pub(crate) fn status(&self, task_id: &str) -> Result<BlurTaskStatus, ToolError> {
        let task_number = self.require_task_number(task_id)?;
        Ok(self.status_of(task_number))
    }

    /// The status of every task, oldest first.
    pub(crate) fn all_statuses(&self) -> Vec<BlurTaskStatus> {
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
    pub(crate) fn cancel(&self, task_id: &str) -> Result<BlurTaskStatus, ToolError> {
        let task_number = self.require_task_number(task_id)?;
        if let Some(task) = self.tasks.get(&task_number) {
            task.cancellation.cancel();
            // An analysis that finished but was not added yet is dropped too.
            if matches!(task.state(), BlurTaskState::Analysed { .. }) {
                task.set_state(BlurTaskState::Cancelled);
            }
        }
        Ok(self.status_of(task_number))
    }

    /// Stops every analysis whose result was not added to the project yet
    /// (still running, or finished and waiting): none of them is added any
    /// more. Returns their statuses from before, oldest first.
    pub(crate) fn stop_unfinished(&self) -> Vec<BlurTaskStatus> {
        self.tasks
            .iter()
            .filter(|(_, task)| {
                matches!(
                    task.state(),
                    BlurTaskState::Running { .. } | BlurTaskState::Analysed { .. }
                )
            })
            .map(|(task_number, task)| {
                let status = self.status_of(*task_number);
                // The thread checks the cancellation after its last frame, so
                // it ends as cancelled too.
                task.cancellation.cancel();
                task.set_state(BlurTaskState::Cancelled);
                status
            })
            .collect()
    }

    /// The finished analyses not yet added to the project, oldest first. Each
    /// must then get its outcome with [`Self::record_outcome`].
    pub(crate) fn analysed_blurs(&self) -> Vec<AnalysedBlur> {
        self.tasks
            .iter()
            .filter_map(|(task_number, task)| match task.state() {
                BlurTaskState::Analysed { report, duration } => Some(AnalysedBlur {
                    task_number: *task_number,
                    task_id: task_identifier(*task_number),
                    clip: task.clip.clone(),
                    purpose: task.purpose.clone(),
                    request: task.request.clone(),
                    report,
                    duration,
                }),
                _ => None,
            })
            .collect()
    }

    /// Records what happened to an analysed blur: applied, or failed.
    pub(crate) fn record_outcome(&self, task_number: u64, outcome: BlurTaskState) {
        if let Some(task) = self.tasks.get(&task_number) {
            task.set_state(outcome);
        }
    }

    fn status_of(&self, task_number: u64) -> BlurTaskStatus {
        let task = &self.tasks[&task_number];
        let state = task.state();
        let elapsed = match &state {
            BlurTaskState::Analysed { duration, .. } | BlurTaskState::Applied { duration, .. } => {
                *duration
            }
            _ => task.started_at.elapsed(),
        };
        BlurTaskStatus {
            task_id: task_identifier(task_number),
            clip_id: task.clip.clip_id,
            project_file: task.clip.project_file.clone(),
            purpose: task.purpose.clone(),
            elapsed,
            state,
        }
    }

    /// The unfinished task correcting blur `effect_id` of `clip`, in the same
    /// opening of its project, if any.
    fn unfinished_task_correcting(
        &self,
        clip: &AnalysedClip,
        effect_id: EffectId,
    ) -> Option<String> {
        self.tasks
            .iter()
            .find(|(_, task)| {
                task.clip.clip_id == clip.clip_id
                    && task.clip.project_opening == clip.project_opening
                    && matches!(
                        task.purpose,
                        BlurTaskPurpose::Correction { effect_id: corrected, .. } if corrected == effect_id
                    )
                    && matches!(
                        task.state(),
                        BlurTaskState::Running { .. } | BlurTaskState::Analysed { .. }
                    )
            })
            .map(|(task_number, _)| task_identifier(*task_number))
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
                "none (blur_region was not called since Kadr started)".to_string()
            } else {
                existing.join(", ")
            };
            ToolError::new(format!(
                "there is no blur task \"{task_id}\"; existing tasks: {existing}"
            ))
        })
    }
}

const TASK_IDENTIFIER_PREFIX: &str = "blur-";

fn task_identifier(task_number: u64) -> String {
    format!("{TASK_IDENTIFIER_PREFIX}{task_number}")
}

/// Runs the analysis on its own thread, recording progress and the outcome in `state`.
fn spawn_analysis_thread(
    request: RegionTrackingRequest,
    backend: Arc<dyn MediaBackend>,
    state: Arc<Mutex<BlurTaskState>>,
    cancellation: TrackingCancellation,
    started_at: Instant,
) -> Result<(), ToolError> {
    thread::Builder::new()
        .name("kadr-tracking".to_string())
        .spawn(move || {
            let progress_state = Arc::clone(&state);
            let progress_cancellation = cancellation.clone();
            let mut record_progress = move |progress: TrackingProgress| {
                // A stopped analysis stays cancelled until its thread ends.
                if !progress_cancellation.is_cancelled() {
                    *progress_state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) =
                        BlurTaskState::Running { progress };
                }
            };
            let result = track_region(
                backend.as_ref(),
                &request,
                &mut record_progress,
                &cancellation,
            );
            let final_state = match result {
                Ok(report) => BlurTaskState::Analysed {
                    report: Arc::new(report),
                    duration: started_at.elapsed(),
                },
                Err(RegionTrackingError::Cancelled) => BlurTaskState::Cancelled,
                Err(error) => BlurTaskState::Failed {
                    reason: error.to_string(),
                },
            };
            let mut current = state.lock().unwrap_or_else(PoisonError::into_inner);
            // A cancellation that arrived after the last frame still wins.
            *current = if cancellation.is_cancelled() {
                BlurTaskState::Cancelled
            } else {
                final_state
            };
        })
        .map(|_| ())
        .map_err(|error| ToolError::new(format!("the analysis could not be started: {error}")))
}
