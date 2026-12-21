//! Measuring the camera's motion through a clip, to steady it (docs/ux.md,
//! "Steadying a shaky clip").
//!
//! One analysis at a time, on its own thread, with its own copy of what it
//! needs (the video file and the range), so editing goes on meanwhile. It has
//! a slot of its own: a blur can be followed at the same time. Progress goes to
//! the front end through a channel a few times a second. When the analysis
//! ends, `finish` adds its result to the project the window shows (as one undo
//! step) and says how it went; this module knows nothing of Tauri. Both apps
//! use it (phase 9n): the desktop's `AppState` and the phone's `MobileState`
//! each hold one slot.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use kadr_core::ids::{ClipId, EffectId};
use kadr_engine::{
    CameraPathReport, MediaBackend, StabilizationError, StabilizationRequest, TrackingCancellation,
    TrackingProgress, analyse_camera_path,
};
use serde::Serialize;

use crate::command_error::{CommandError, CommandResult, ErrorCode};
use crate::lock_shared;
use crate::project_view::ProjectView;

/// Progress is sent at most this often.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);

/// What the front end hears about a running analysis.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum StabilizationEvent {
    /// Frames analysed so far.
    Progress {
        /// Frames analysed.
        analysed_frame_count: u64,
        /// Frames to analyse in all.
        total_frame_count: u64,
        /// Seconds since the analysis started.
        elapsed_seconds: f64,
    },
    /// The stabilisation is in the project.
    Finished {
        /// The project with the stabilisation.
        view: Box<ProjectView>,
        /// The clip steadied.
        clip_id: ClipId,
        /// The stabilisation added or analysed again.
        effect_id: EffectId,
        /// Whether a new stabilisation was added (rather than one analysed again).
        is_new: bool,
        /// The enlargement hiding the moving edges (1 = none).
        zoom_factor: f32,
        /// Frames whose motion could not be measured.
        unmeasured_frame_count: usize,
    },
    /// The analysis failed, or its result could not be added; nothing changed.
    Failed {
        /// What went wrong, for the interface to explain.
        code: ErrorCode,
        /// The engine's explanation, in English.
        details: String,
    },
    /// The user cancelled it.
    Cancelled,
}

impl StabilizationEvent {
    /// The event of an error.
    pub fn failed(error: CommandError) -> Self {
        Self::Failed {
            code: error.code,
            details: error.details,
        }
    }
}

/// The stabilisation analysis slot.
#[derive(Default)]
pub struct StabilizationJobs {
    running: Arc<Mutex<Option<TrackingCancellation>>>,
}

impl StabilizationJobs {
    /// Starts analysing `request` on its own thread. `report` receives the
    /// progress, then the event `finish` makes of the result (or the failure).
    ///
    /// # Errors
    ///
    /// When an analysis is already running or the thread cannot start.
    pub fn start(
        &self,
        backend: Arc<dyn MediaBackend>,
        request: StabilizationRequest,
        report: impl Fn(StabilizationEvent) + Send + 'static,
        finish: impl FnOnce(CameraPathReport) -> StabilizationEvent + Send + 'static,
    ) -> CommandResult<()> {
        let mut running = lock_shared(&self.running);
        if running.is_some() {
            return Err(CommandError::new(
                ErrorCode::StabilizationAlreadyRunning,
                "a clip is already being analysed for stabilisation",
            ));
        }
        let cancellation = TrackingCancellation::new();
        *running = Some(cancellation.clone());
        drop(running);

        let running_slot = Arc::clone(&self.running);
        let spawned = thread::Builder::new()
            .name("stabilization".to_string())
            .spawn(move || {
                let event = match run_analysis(backend.as_ref(), &request, &cancellation, &report) {
                    Ok(analysis) if !cancellation.is_cancelled() => finish(analysis),
                    Ok(_) | Err(StabilizationError::Cancelled) => StabilizationEvent::Cancelled,
                    Err(error) => StabilizationEvent::failed(CommandError::from(error)),
                };
                *lock_shared(&running_slot) = None;
                report(event);
            });
        if let Err(error) = spawned {
            *lock_shared(&self.running) = None;
            return Err(CommandError::internal(error));
        }
        Ok(())
    }

    /// Asks the running analysis to stop; nothing happens when none runs.
    pub fn cancel(&self) {
        if let Some(cancellation) = lock_shared(&self.running).as_ref() {
            cancellation.cancel();
        }
    }

    /// Whether an analysis is running.
    pub fn is_running(&self) -> bool {
        lock_shared(&self.running).is_some()
    }
}

/// Runs the analysis, reporting progress at most every [`PROGRESS_INTERVAL`].
fn run_analysis(
    backend: &dyn MediaBackend,
    request: &StabilizationRequest,
    cancellation: &TrackingCancellation,
    report: &impl Fn(StabilizationEvent),
) -> Result<CameraPathReport, StabilizationError> {
    let started_at = Instant::now();
    let mut last_report_at: Option<Instant> = None;
    let mut on_progress = |progress: TrackingProgress| {
        let is_due = last_report_at.is_none_or(|last| last.elapsed() >= PROGRESS_INTERVAL);
        if is_due {
            last_report_at = Some(Instant::now());
            report(StabilizationEvent::Progress {
                analysed_frame_count: progress.analysed_frame_count,
                total_frame_count: progress.total_frame_count,
                elapsed_seconds: started_at.elapsed().as_secs_f64(),
            });
        }
    };
    analyse_camera_path(backend, request, &mut on_progress, cancellation)
}
