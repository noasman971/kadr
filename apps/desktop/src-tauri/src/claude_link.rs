//! Claude's calls, run on the project the window shows (decision record 0030).
//!
//! `kadr-mcp`, started by Claude Desktop, passes each tool call through a local
//! pipe (`kadr-app-link`), once the app has proved itself with the link's key
//! (decision record 0071: the app creates the key file in the user's own data
//! folder when it starts listening). The app runs it with its own [`KadrToolbox`] on its
//! open project, then tells the front end what changed (the event
//! [`CLAUDE_CHANGED_EVENT`]), so Claude's work shows live, in the same undo
//! history.
//!
//! - Tools that only read get a **snapshot** of the project: a slow picture
//!   never blocks the window.
//! - Tools that change it hold the project's lock for the call: a user gesture
//!   and a Claude call never interleave.
//! - `open_project` and `create_project` open the project in the window, once the
//!   last changes of the one it shows are saved, and are refused if they cannot be.
//! - Analyses started by `blur_region` are added as soon as they end (a timer).
//! - When the user opened another project since Claude's last call (in this
//!   app, or before it was started, while calls ran on the project file), Claude
//!   is told before its ids land on it (`project_switch.rs`).
//!
//! Locks are always taken in the same order: the toolbox, then the project, then
//! the project of Claude's calls.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use kadr_app_backend::project_writer::write_project_file;
use kadr_app_link::{LinkRequest, LinkResponse};
use kadr_core::ids::ClipId;
use kadr_core::project::Project;
use kadr_engine::MediaBackend;
use kadr_engine::project_files::PictureDescriber;
use kadr_engine::title_style_presets::TITLE_STYLE_PRESETS_FILE_NAME;
use kadr_tools::{
    AllowedFolders, CLAUDE_ACCESS_FILE_NAME, CLAUDE_UNDO_LABEL_PREFIX, EditableProject,
    KadrToolbox, ProjectHost, ToolContent, ToolError, ToolOutput, ToolSteps,
    combined_allowed_folders,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::app_state::{AppState, lock_shared};
use crate::open_project::OpenProject;
use crate::project_view::ProjectView;
use crate::recent_projects::remember_recent_project;

mod project_switch;

use project_switch::{ProjectOfClaudesCalls, ProjectSeenByClaude, ProjectSwitchNotice};

/// The event telling the front end that Claude changed or opened the project.
pub const CLAUDE_CHANGED_EVENT: &str = "claude-changed-project";

/// How often finished analyses are looked for.
const BACKGROUND_WORK_INTERVAL: Duration = Duration::from_secs(1);

/// What Claude did, for the front end.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeChange {
    /// The project after the change.
    pub view: ProjectView,
    /// Claude opened (or created) this project: the window shows it now.
    pub opened_project: bool,
    /// The step Claude added to the history, without the "Claude: " prefix.
    pub step_label: Option<String>,
    /// The clips Claude added or changed, to outline for a moment.
    pub changed_clip_ids: Vec<ClipId>,
}

/// The toolbox running Claude's calls.
pub struct ClaudeToolbox {
    toolbox: Mutex<KadrToolbox>,
    /// The project Claude's last call worked on.
    project_of_calls: Mutex<ProjectOfClaudesCalls>,
}

impl ClaudeToolbox {
    /// A toolbox using the app's media backend; the allowed folders come with
    /// each call.
    pub fn new(backend: Arc<dyn kadr_media::MediaBackend>) -> Self {
        Self {
            toolbox: Mutex::new(KadrToolbox::new(AllowedFolders::default(), backend)),
            project_of_calls: Mutex::new(ProjectOfClaudesCalls::default()),
        }
    }

    /// What Claude must be told before `tool_name` runs on `now_open`, when
    /// the request says Claude's previous calls worked on `expected_by_caller`.
    fn project_switch_notice(
        &self,
        tool_name: &str,
        now_open: Option<&ProjectSeenByClaude>,
        expected_by_caller: Option<&Path>,
    ) -> Option<ProjectSwitchNotice> {
        lock_shared(&self.project_of_calls).notice_before(tool_name, now_open, expected_by_caller)
    }

    /// Remembers the project open after a call.
    fn remember_project_of_call(&self, now_open: Option<ProjectSeenByClaude>) {
        lock_shared(&self.project_of_calls).remember(now_open);
    }
}

/// Starts listening for `kadr-mcp` and adding finished analyses. Without the
/// pipe (another Kadr app already has it), the app works as before and says
/// why in its log.
pub fn start(app: AppHandle) {
    let handler_app = app.clone();
    tauri::async_runtime::spawn(async move {
        let handler = Arc::new(move |request: LinkRequest| run_call(&handler_app, request));
        if let Err(error) = kadr_app_link::server::serve(handler).await {
            eprintln!("Kadr: Claude cannot reach this window ({error}); is another Kadr open?");
        }
    });
    let spawned = thread::Builder::new()
        .name("claude-background-work".to_string())
        .spawn(move || {
            loop {
                thread::sleep(BACKGROUND_WORK_INTERVAL);
                add_finished_background_work(&app);
            }
        });
    if let Err(error) = spawned {
        eprintln!("Kadr: finished analyses for Claude will wait for its next call ({error})");
    }
}

/// Runs one call from `kadr-mcp`.
fn run_call(app: &AppHandle, request: LinkRequest) -> LinkResponse {
    let state = app.state::<AppState>();
    let mut toolbox = lock_shared(&state.claude.toolbox);
    // The folders kadr-mcp was started with, and those of Kadr's settings.
    toolbox.set_allowed_folders(AllowedFolders::new(combined_allowed_folders(
        &request.allowed_folders,
        Some(&state.configuration_folder.join(CLAUDE_ACCESS_FILE_NAME)),
    )));
    toolbox.set_title_style_presets_file(Some(
        state
            .configuration_folder
            .join(TITLE_STYLE_PRESETS_FILE_NAME),
    ));
    if KadrToolbox::only_reads_the_open_project(&request.tool_name) {
        let mut host = SnapshotHost {
            project: state.lock_open_project().as_ref().map(SnapshotProject::of),
        };
        let seen = host.project.as_ref().map(SnapshotProject::seen_by_claude);
        let notice = state.claude.project_switch_notice(
            &request.tool_name,
            seen.as_ref(),
            request.expected_project_file.as_deref(),
        );
        let output = toolbox.call_tool_on(&mut host, &request.tool_name, request.arguments);
        state.claude.remember_project_of_call(seen);
        let project_file = host.project.map(|project| project.file_path);
        return LinkResponse::from_tool_output(&with_notice(output, notice), project_file);
    }
    let mut slot = state.lock_open_project();
    let seen = slot.as_ref().map(ProjectSeenByClaude::of);
    let notice = state.claude.project_switch_notice(
        &request.tool_name,
        seen.as_ref(),
        request.expected_project_file.as_deref(),
    );
    if let Some(ProjectSwitchNotice::Refusal(error)) = notice {
        state.claude.remember_project_of_call(seen);
        let project_file = slot.as_ref().map(|open| open.file_path().to_path_buf());
        return LinkResponse::from_tool_output(&ToolOutput::from_error(&error), project_file);
    }
    let before = slot.as_ref().map(|open| (open.identity(), open.revision()));
    let mut host = AppProjectHost {
        slot: &mut slot,
        backend: Arc::clone(&state.backend),
        has_opened_a_project: false,
    };
    let output = toolbox.call_tool_on(&mut host, &request.tool_name, request.arguments);
    let has_opened_a_project = host.has_opened_a_project;
    drop(toolbox);
    let change = change_of(&mut slot, before, has_opened_a_project);
    let project_file = slot.as_ref().map(|open| open.file_path().to_path_buf());
    state
        .claude
        .remember_project_of_call(slot.as_ref().map(ProjectSeenByClaude::of));
    let saving = slot.as_ref().map(OpenProject::saving);
    drop(slot);
    if let (Some(change), Some(project_file)) = (change, &project_file) {
        if change.opened_project {
            // The previous project's analyses could not be added to it any more.
            state.stop_analyses_of_open_project();
            let _ = remember_recent_project(&state.configuration_folder, project_file, None);
        }
        let _ = app.emit(CLAUDE_CHANGED_EVENT, change);
        // Claude may have imported heavy videos, or opened another project.
        state.notice_media_of_open_project();
        // Claude is answered once its change is in the file: it may read the
        // file next, once Kadr is closed (`kadr-mcp` on its own). The window
        // shows the change already, and nothing holds the project.
        if let Some(saving) = saving {
            let _ = saving.finish();
        }
    }
    LinkResponse::from_tool_output(&with_notice(output, notice), project_file)
}

/// `output` with the note of `notice` (if any) as its first text.
fn with_notice(mut output: ToolOutput, notice: Option<ProjectSwitchNotice>) -> ToolOutput {
    if let Some(ProjectSwitchNotice::Note(note)) = notice {
        output.content.insert(0, ToolContent::Text(note));
    }
    output
}

/// Adds finished analyses to the open project, and tells the front end.
fn add_finished_background_work(app: &AppHandle) {
    let state = app.state::<AppState>();
    let mut toolbox = lock_shared(&state.claude.toolbox);
    if !toolbox.has_finished_background_work() {
        return;
    }
    let mut slot = state.lock_open_project();
    let before = slot.as_ref().map(|open| (open.identity(), open.revision()));
    let mut host = AppProjectHost {
        slot: &mut slot,
        backend: Arc::clone(&state.backend),
        has_opened_a_project: false,
    };
    toolbox.apply_finished_background_work_on(&mut host);
    drop(toolbox);
    if let Some(change) = change_of(&mut slot, before, false) {
        drop(slot);
        let _ = app.emit(CLAUDE_CHANGED_EVENT, change);
    }
}

/// What changed in the open project since `before` (its identity and revision).
fn change_of(
    slot: &mut Option<OpenProject>,
    before: Option<(u64, u64)>,
    has_opened_a_project: bool,
) -> Option<ClaudeChange> {
    let open = slot.as_mut()?;
    if has_opened_a_project {
        return Some(ClaudeChange {
            view: open.view(),
            opened_project: true,
            step_label: None,
            changed_clip_ids: Vec::new(),
        });
    }
    if before == Some((open.identity(), open.revision())) {
        return None;
    }
    let view = open.view();
    let step_label = view
        .undo_label
        .as_deref()
        .and_then(|label| label.strip_prefix(CLAUDE_UNDO_LABEL_PREFIX))
        .map(str::to_string);
    Some(ClaudeChange {
        view,
        opened_project: false,
        step_label,
        changed_clip_ids: open.take_clips_changed_by_claude(),
    })
}

/// The window's project, for tools that change it.
struct AppProjectHost<'slot> {
    slot: &'slot mut Option<OpenProject>,
    /// Reads the media files of the projects opened in the window.
    backend: Arc<dyn MediaBackend>,
    has_opened_a_project: bool,
}

impl AppProjectHost<'_> {
    /// Saves the project about to be replaced. It stays open when its last
    /// changes cannot be saved: the user, not Claude, decides to lose them.
    fn save_project_left(&mut self) -> Result<(), ToolError> {
        let Some(previous) = self.slot.as_mut() else {
            return Ok(());
        };
        previous.save_before_leaving().map_err(|reason| {
            ToolError::new(format!(
                "the project open in the Kadr window has changes that could not be saved \
                 ({reason}), and opening another project would lose them: nothing was opened or \
                 created. Ask the user to go back to Kadr's home screen, which offers to save \
                 the project elsewhere or to leave it, then try again"
            ))
        })
    }

    /// Opens the project of `file_path` in the window, in place of the one
    /// [`Self::save_project_left`] saved: that one is not written any more.
    fn show_project_of(&mut self, file_path: PathBuf) -> Result<(), ToolError> {
        // The project becomes the user's, in the window, which shows and exports all
        // its media whatever folders Claude may use: it is corrected with all of them
        // too, or the user's blurs would be left behind.
        let opened = OpenProject::open(file_path, &|media_path| {
            self.backend.describe_video_stream(media_path).ok()
        })
        .map_err(|error| ToolError::new(error.details))?;
        *self.slot = Some(opened);
        self.has_opened_a_project = true;
        Ok(())
    }
}

impl ProjectHost for AppProjectHost<'_> {
    fn open_project(&self) -> Option<&dyn EditableProject> {
        self.slot.as_ref().map(|open| open as &dyn EditableProject)
    }

    fn open_project_mut(&mut self) -> Option<&mut dyn EditableProject> {
        self.slot
            .as_mut()
            .map(|open| open as &mut dyn EditableProject)
    }

    fn create_project(&mut self, project: Project, file_path: PathBuf) -> Result<(), ToolError> {
        // First, in case it is the same file: the project left must not be written
        // over the new one.
        self.save_project_left()?;
        write_project_file(&project, &file_path)?;
        self.show_project_of(file_path)
    }

    fn open_project_file(
        &mut self,
        file_path: PathBuf,
        _: &PictureDescriber<'_>,
    ) -> Result<(), ToolError> {
        self.save_project_left()?;
        self.show_project_of(file_path)
    }
}

/// A copy of the window's project, for tools that only read.
struct SnapshotHost {
    project: Option<SnapshotProject>,
}

struct SnapshotProject {
    project: Arc<Project>,
    file_path: PathBuf,
    opening_identity: u64,
    undo_history_labels: Vec<String>,
    next_undo_label: Option<String>,
    next_redo_label: Option<String>,
}

impl SnapshotProject {
    fn seen_by_claude(&self) -> ProjectSeenByClaude {
        ProjectSeenByClaude {
            opening_identity: self.opening_identity,
            file_path: self.file_path.clone(),
        }
    }

    fn of(open: &OpenProject) -> Self {
        Self {
            project: open.snapshot(),
            file_path: open.file_path().to_path_buf(),
            opening_identity: open.identity(),
            undo_history_labels: EditableProject::undo_history_labels(open),
            next_undo_label: EditableProject::next_undo_label(open),
            next_redo_label: EditableProject::next_redo_label(open),
        }
    }
}

fn read_only() -> ToolError {
    ToolError::new("internal error: a tool that only reads tried to change the project")
}

impl ProjectHost for SnapshotHost {
    fn open_project(&self) -> Option<&dyn EditableProject> {
        self.project
            .as_ref()
            .map(|project| project as &dyn EditableProject)
    }

    fn open_project_mut(&mut self) -> Option<&mut dyn EditableProject> {
        None
    }

    fn create_project(&mut self, _: Project, _: PathBuf) -> Result<(), ToolError> {
        Err(read_only())
    }

    fn open_project_file(&mut self, _: PathBuf, _: &PictureDescriber<'_>) -> Result<(), ToolError> {
        Err(read_only())
    }
}

impl EditableProject for SnapshotProject {
    fn project(&self) -> &Project {
        &self.project
    }

    fn file_path(&self) -> &Path {
        &self.file_path
    }

    fn opening_identity(&self) -> u64 {
        self.opening_identity
    }

    fn undo_history_labels(&self) -> Vec<String> {
        self.undo_history_labels.clone()
    }

    fn next_undo_label(&self) -> Option<String> {
        self.next_undo_label.clone()
    }

    fn next_redo_label(&self) -> Option<String> {
        self.next_redo_label.clone()
    }

    fn change_in_one_step(&mut self, _: &str, _: &mut ToolSteps<'_>) -> Result<(), ToolError> {
        Err(read_only())
    }

    fn undo(&mut self) -> Result<String, ToolError> {
        Err(read_only())
    }

    fn redo(&mut self) -> Result<String, ToolError> {
        Err(read_only())
    }

    fn save(&mut self) -> Result<(), ToolError> {
        Err(read_only())
    }

    fn save_as(&mut self, _: PathBuf) -> Result<(), ToolError> {
        Err(read_only())
    }
}

#[cfg(test)]
mod tests {
    use kadr_core::commands::{AddTrack, TrackPosition};
    use kadr_core::project::ProjectSettings;
    use kadr_core::timeline::TrackKind;
    use kadr_engine::project_files::load_project_file;
    use kadr_media::FfmpegBackend;

    use super::*;

    /// `Interview.kadr` in `folder`, open in the window, with `count` tracks just
    /// added by the user.
    fn project_with_tracks_just_added(folder: &Path, count: usize) -> Option<OpenProject> {
        let mut open_project = OpenProject::create(
            folder.join("Interview.kadr"),
            ProjectSettings::landscape_1080p(),
            false,
        )
        .unwrap();
        for _ in 0..count {
            open_project
                .edit(|session, _| {
                    session.execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
                })
                .unwrap();
        }
        Some(open_project)
    }

    fn host_of(slot: &mut Option<OpenProject>) -> AppProjectHost<'_> {
        AppProjectHost {
            slot,
            backend: Arc::new(FfmpegBackend::new().unwrap()),
            has_opened_a_project: false,
        }
    }

    fn empty_project() -> Project {
        Project::new(ProjectSettings::square_1080())
    }

    fn track_count(slot: &Option<OpenProject>) -> usize {
        slot.as_ref().unwrap().project().timeline().tracks().len()
    }

    fn tracks_saved_in(file_path: &Path) -> usize {
        let project = load_project_file(file_path).unwrap();
        project.timeline().tracks().len()
    }

    #[test]
    fn an_empty_project_made_over_the_open_one_is_empty_in_the_window_and_on_the_disk() {
        for _ in 0..5 {
            let folder = tempfile::tempdir().unwrap();
            let file_path = folder.path().join("Interview.kadr");
            // The last change is still on its way to the disk.
            let mut slot = project_with_tracks_just_added(folder.path(), 40);
            host_of(&mut slot)
                .create_project(empty_project(), file_path.clone())
                .unwrap();
            assert_eq!(track_count(&slot), 0);
            assert_eq!(tracks_saved_in(&file_path), 0);
        }
    }

    #[test]
    fn claude_opens_another_project_once_the_users_changes_are_saved() {
        let folder = tempfile::tempdir().unwrap();
        let trip = folder.path().join("Trip.kadr");
        write_project_file(&empty_project(), &trip).unwrap();
        let mut slot = project_with_tracks_just_added(folder.path(), 12);
        host_of(&mut slot)
            .open_project_file(trip.clone(), &|_| None)
            .unwrap();
        assert_eq!(slot.as_ref().unwrap().file_path(), trip);
        assert_eq!(tracks_saved_in(&folder.path().join("Interview.kadr")), 12);
    }

    #[test]
    fn claude_cannot_replace_a_project_whose_changes_cannot_be_saved() {
        let folder = tempfile::tempdir().unwrap();
        let interview = folder.path().join("Interview.kadr");
        let trip = folder.path().join("Trip.kadr");
        write_project_file(&empty_project(), &trip).unwrap();
        let mut slot = project_with_tracks_just_added(folder.path(), 0);
        // A folder where the temporary file goes: nothing can be written.
        std::fs::create_dir(folder.path().join("Interview.kadr.saving")).unwrap();
        slot.as_mut()
            .unwrap()
            .edit(|session, _| session.execute(AddTrack::new(TrackKind::Video, TrackPosition::Top)))
            .unwrap();

        let mut host = host_of(&mut slot);
        let refusals = [
            host.open_project_file(trip, &|_| None),
            host.create_project(empty_project(), folder.path().join("New.kadr")),
            host.create_project(empty_project(), interview.clone()),
        ];
        assert!(!host.has_opened_a_project);
        for refusal in refusals {
            let explanation = refusal.unwrap_err().to_string();
            assert!(explanation.contains("could not be saved"), "{explanation}");
        }
        assert_eq!(slot.as_ref().unwrap().file_path(), interview);
        assert_eq!(track_count(&slot), 1, "the user's change is still there");
        assert!(!folder.path().join("New.kadr").exists());
    }
}
