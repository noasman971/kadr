//! [`KadrToolbox`]: the state shared by the tools, and the entry point that runs
//! a tool call by name.
//!
//! The toolbox keeps what lasts between calls (the allowed folders, the media
//! backend, the background exports and analyses). The project comes from a
//! [`ProjectHost`]: the toolbox's own `.kadr` file host in file mode
//! ([`KadrToolbox::call_tool`]), or the host a desktop app passes for each call
//! ([`KadrToolbox::call_tool_on`]). During a call, the tools see both through a
//! [`ToolCall`].

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use kadr_core::history::Transaction;
use kadr_core::project::Project;
use kadr_engine::MediaBackend;
use serde_json::Value;

use crate::blur_tasks::BlurTasks;
use crate::catalog::{ToolDefinition, ToolEffect, ToolEntry};
use crate::export_tasks::ExportTasks;
use crate::file_access::AllowedFolders;
use crate::output::{ToolContent, ToolError, ToolOutput};
use crate::project_host::{EditableProject, FileProjectHost, ProjectHost};
use crate::stabilization_tasks::StabilizationTasks;
use crate::tools::all_tools;
use crate::tools::blur_tools::{
    BLUR_STATUS_TOOL_NAME, add_analysed_blurs_to_project, stop_unfinished_blurs,
};
use crate::tools::project_tools::OPEN_PROJECT_TOOL_NAME;
use crate::tools::speech_tools::{
    TRANSCRIPTION_STATUS_TOOL_NAME, add_finished_transcriptions_to_project,
    stop_unfinished_transcriptions,
};
use crate::tools::stabilization_tools::{
    STABILIZATION_STATUS_TOOL_NAME, add_analysed_stabilizations_to_project,
    stop_unfinished_stabilizations,
};
use crate::transcription_tasks::TranscriptionTasks;

/// The status tools: their answers tell the state of the background tasks
/// themselves, so they need no "Meanwhile" notice.
const STATUS_TOOL_NAMES: [&str; 3] = [
    BLUR_STATUS_TOOL_NAME,
    STABILIZATION_STATUS_TOOL_NAME,
    TRANSCRIPTION_STATUS_TOOL_NAME,
];

/// Every tool, built once.
static TOOLS: LazyLock<Vec<ToolEntry>> = LazyLock::new(all_tools);

/// Runs Kadr's tools.
///
/// The toolbox owns the folders the user allowed, the media backend, the
/// background exports, tracking analyses and transcriptions, and, for file mode, the open
/// `.kadr` file. Calls are made one after the other (`&mut self`); exports and
/// analyses run on their own threads.
pub struct KadrToolbox {
    services: ToolServices,
    file_host: FileProjectHost,
}

/// What the tools use besides the project.
struct ToolServices {
    allowed_folders: AllowedFolders,
    /// Where the user's saved title styles are (`title-style-presets.json`);
    /// without one, only the built-in styles are offered and none can be saved.
    title_style_presets_file: Option<PathBuf>,
    backend: Arc<dyn MediaBackend>,
    export_tasks: ExportTasks,
    blur_tasks: BlurTasks,
    stabilization_tasks: StabilizationTasks,
    transcription_tasks: TranscriptionTasks,
    /// What happened in the background since the last call, told with the next answer.
    background_notices: Vec<String>,
}

impl std::fmt::Debug for KadrToolbox {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("KadrToolbox")
            .field("allowed_folders", &self.services.allowed_folders)
            .field("open_project_file", &self.file_host.file_path())
            .finish_non_exhaustive()
    }
}

impl KadrToolbox {
    /// A toolbox with no project open, reading and writing files only inside
    /// `allowed_folders`, decoding and encoding with `backend`.
    pub fn new(allowed_folders: AllowedFolders, backend: Arc<dyn MediaBackend>) -> Self {
        Self {
            services: ToolServices {
                allowed_folders,
                title_style_presets_file: None,
                backend,
                export_tasks: ExportTasks::default(),
                blur_tasks: BlurTasks::default(),
                stabilization_tasks: StabilizationTasks::default(),
                transcription_tasks: TranscriptionTasks::default(),
                background_notices: Vec::new(),
            },
            file_host: FileProjectHost::default(),
        }
    }

    /// The definitions of every tool, in a stable order.
    pub fn tool_definitions() -> Vec<ToolDefinition> {
        TOOLS.iter().map(|entry| entry.definition.clone()).collect()
    }

    /// What the tool `tool_name` may change, or `None` for an unknown tool.
    pub fn tool_effect(tool_name: &str) -> Option<ToolEffect> {
        TOOLS
            .iter()
            .find(|entry| entry.definition.name == tool_name)
            .map(|entry| entry.definition.effect)
    }

    /// Whether the tool `tool_name` only reads the open project, so that a host
    /// may give it a copy: true for the tools that read only, except
    /// `open_project`, which changes which project is open.
    pub fn only_reads_the_open_project(tool_name: &str) -> bool {
        tool_name != OPEN_PROJECT_TOOL_NAME
            && Self::tool_effect(tool_name) == Some(ToolEffect::ReadsOnly)
    }

    /// The folders the tools may use.
    pub fn allowed_folders(&self) -> &AllowedFolders {
        &self.services.allowed_folders
    }

    /// Replaces the folders the tools may use (a desktop app applies the
    /// folders of each call's client).
    pub fn set_allowed_folders(&mut self, allowed_folders: AllowedFolders) {
        self.services.allowed_folders = allowed_folders;
    }

    /// The file of the user's saved title styles, if any.
    pub fn title_style_presets_file(&self) -> Option<&Path> {
        self.services.title_style_presets_file.as_deref()
    }

    /// Sets where the user's saved title styles are: the app's
    /// `title-style-presets.json` (decision record 0091). Tests give a file
    /// in a temporary folder, never the user's.
    pub fn set_title_style_presets_file(&mut self, file_path: Option<PathBuf>) {
        self.services.title_style_presets_file = file_path;
    }

    /// In file mode, the open project's file.
    pub fn file_mode_project_file(&self) -> Option<&Path> {
        self.file_host.file_path()
    }

    /// Closes the project open in file mode (it is already saved). `kadr-mcp`
    /// does it when calls come back from the desktop app without the app's
    /// project: tools must not go on with the project opened before the app,
    /// which Claude stopped working on.
    pub fn close_file_mode_project(&mut self) {
        self.file_host.close();
    }

    /// Runs the tool `tool_name` with `arguments` (a JSON object, or null for
    /// none) on the toolbox's own project file (file mode). Failures are
    /// returned as an output with `is_error` set and a message saying what to do.
    ///
    /// Finished analyses (blurs, stabilisations) and transcriptions are added to
    /// the project first (each as its own undo step), and the answer ends with a
    /// note about them, except the answers of the status tools
    /// (`get_blur_status`, `get_stabilization_status` and
    /// `get_transcription_status`), which tell their state themselves.
    pub fn call_tool(&mut self, tool_name: &str, arguments: Value) -> ToolOutput {
        self.apply_finished_background_work();
        let Self {
            services,
            file_host,
        } = self;
        services.run_tool(file_host, tool_name, arguments)
    }

    /// Runs the tool `tool_name` on the project of `host` (the desktop app's).
    /// The host adds finished analyses itself
    /// ([`Self::apply_finished_background_work_on`]); notes about them end the
    /// answer as with [`Self::call_tool`].
    pub fn call_tool_on(
        &mut self,
        host: &mut dyn ProjectHost,
        tool_name: &str,
        arguments: Value,
    ) -> ToolOutput {
        self.services.run_tool(host, tool_name, arguments)
    }

    /// Adds the analyses and transcriptions that finished to the toolbox's own project,
    /// each as one undo step, and saves it. [`Self::call_tool`] does it before
    /// every call; a host calls it regularly so that the project file is up to
    /// date even when Claude makes no further call.
    pub fn apply_finished_background_work(&mut self) {
        let Self {
            services,
            file_host,
        } = self;
        services.apply_finished_background_work(file_host);
    }

    /// Same as [`Self::apply_finished_background_work`], on `host`'s project.
    /// Returns what was done, in sentences (the next answer tells Claude too).
    pub fn apply_finished_background_work_on(&mut self, host: &mut dyn ProjectHost) -> Vec<String> {
        self.services.apply_finished_background_work(host)
    }

    /// Whether an analysis has finished and waits to be added to the project.
    pub fn has_finished_background_work(&self) -> bool {
        !self.services.blur_tasks.analysed_blurs().is_empty()
            || !self
                .services
                .stabilization_tasks
                .analysed_stabilizations()
                .is_empty()
            || self
                .services
                .transcription_tasks
                .has_finished_transcriptions()
    }

    /// The background transcriptions, for tests that make one finish.
    #[cfg(test)]
    pub(crate) fn transcription_tasks_for_tests(&mut self) -> &mut TranscriptionTasks {
        &mut self.services.transcription_tasks
    }

    /// In file mode, the opening of the open project, for tests of what
    /// background work started on it becomes.
    #[cfg(test)]
    pub(crate) fn file_mode_opening_identity(&self) -> Option<u64> {
        self.file_host
            .open_project()
            .map(|project| project.opening_identity())
    }

    /// Stops the blur and stabilisation analyses and the transcriptions whose
    /// result was not added to the project yet (still running, or finished and
    /// waiting), so that none is added any more, and names each for Claude
    /// (`blur-1 (a new blur on clip 3 of "trip.kadr")`). `kadr-mcp` does it
    /// when calls go to the desktop app: the app may have the same project
    /// open, would erase at its next save an effect or cues written to the file
    /// behind its back, and does not know these tasks.
    pub fn stop_unfinished_analyses(&mut self) -> Vec<String> {
        let mut stopped = stop_unfinished_blurs(&self.services.blur_tasks);
        stopped.extend(stop_unfinished_stabilizations(
            &self.services.stabilization_tasks,
        ));
        stopped.extend(stop_unfinished_transcriptions(
            &self.services.transcription_tasks,
        ));
        stopped
    }

    /// Takes what happened in the background that Claude was not told yet:
    /// the notes [`Self::call_tool`] would add to its next answer.
    pub fn take_background_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.services.background_notices)
    }

    /// The background tracking analyses, for tests to add finished ones.
    #[cfg(test)]
    pub(crate) fn blur_tasks_mut(&mut self) -> &mut BlurTasks {
        &mut self.services.blur_tasks
    }

    /// The background stabilisation analyses, for tests to add finished ones.
    #[cfg(test)]
    pub(crate) fn stabilization_tasks_mut(&mut self) -> &mut StabilizationTasks {
        &mut self.services.stabilization_tasks
    }
}

impl ToolServices {
    fn run_tool(
        &mut self,
        host: &mut dyn ProjectHost,
        tool_name: &str,
        arguments: Value,
    ) -> ToolOutput {
        let mut output = ToolCall {
            services: self,
            host,
        }
        .run(tool_name, arguments);
        let notices = std::mem::take(&mut self.background_notices);
        if !notices.is_empty() && !STATUS_TOOL_NAMES.contains(&tool_name) {
            output.content.push(ToolContent::Text(format!(
                "Meanwhile, in the background: {}",
                notices.join(" ")
            )));
        }
        output
    }

    fn apply_finished_background_work(&mut self, host: &mut dyn ProjectHost) -> Vec<String> {
        let mut call = ToolCall {
            services: self,
            host,
        };
        let mut notices = add_analysed_blurs_to_project(&mut call);
        notices.extend(add_analysed_stabilizations_to_project(&mut call));
        notices.extend(add_finished_transcriptions_to_project(&mut call));
        self.background_notices.extend(notices.iter().cloned());
        notices
    }
}

/// What a tool sees during a call: the toolbox's services and the project host.
pub(crate) struct ToolCall<'call> {
    services: &'call mut ToolServices,
    host: &'call mut dyn ProjectHost,
}

impl ToolCall<'_> {
    fn run(&mut self, tool_name: &str, arguments: Value) -> ToolOutput {
        let Some(entry) = TOOLS
            .iter()
            .find(|entry| entry.definition.name == tool_name)
        else {
            let known_names: Vec<&str> = TOOLS.iter().map(|entry| entry.definition.name).collect();
            return ToolOutput::from_error(&ToolError::new(format!(
                "there is no tool called \"{tool_name}\"; Kadr's tools are: {}",
                known_names.join(", ")
            )));
        };
        match (entry.run)(self, arguments) {
            Ok(output) => output,
            Err(error) => ToolOutput::from_error(&error),
        }
    }

    /// The folders the user allowed.
    pub(crate) fn allowed_folders(&self) -> &AllowedFolders {
        &self.services.allowed_folders
    }

    /// The file of the user's saved title styles, if any.
    pub(crate) fn title_style_presets_file(&self) -> Option<&Path> {
        self.services.title_style_presets_file.as_deref()
    }

    /// The media backend (FFmpeg on desktop).
    pub(crate) fn backend(&self) -> &dyn MediaBackend {
        self.services.backend.as_ref()
    }

    /// A shared handle on the media backend, for background tasks.
    pub(crate) fn shared_backend(&self) -> Arc<dyn MediaBackend> {
        Arc::clone(&self.services.backend)
    }

    /// The background exports.
    pub(crate) fn export_tasks(&mut self) -> &mut ExportTasks {
        &mut self.services.export_tasks
    }

    /// The background tracking analyses.
    pub(crate) fn blur_tasks(&self) -> &BlurTasks {
        &self.services.blur_tasks
    }

    /// The background tracking analyses, to start one.
    pub(crate) fn blur_tasks_mut(&mut self) -> &mut BlurTasks {
        &mut self.services.blur_tasks
    }

    /// The background stabilisation analyses.
    pub(crate) fn stabilization_tasks(&self) -> &StabilizationTasks {
        &self.services.stabilization_tasks
    }

    /// The background stabilisation analyses, to start one.
    pub(crate) fn stabilization_tasks_mut(&mut self) -> &mut StabilizationTasks {
        &mut self.services.stabilization_tasks
    }

    /// The background transcriptions.
    pub(crate) fn transcription_tasks(&self) -> &TranscriptionTasks {
        &self.services.transcription_tasks
    }

    /// The background transcriptions, to start one.
    pub(crate) fn transcription_tasks_mut(&mut self) -> &mut TranscriptionTasks {
        &mut self.services.transcription_tasks
    }

    /// Where the project lives, to open or create one.
    pub(crate) fn host_mut(&mut self) -> &mut dyn ProjectHost {
        self.host
    }

    /// The open project, if any.
    pub(crate) fn open_project(&self) -> Option<&dyn EditableProject> {
        self.host.open_project()
    }

    /// The open project, or an error saying how to open one. In file mode, an
    /// error too when another program changed its file meanwhile
    /// ([`EditableProject::ensure_not_out_of_date`]): nothing is read from an
    /// old copy.
    pub(crate) fn require_project_session(&self) -> Result<&dyn EditableProject, ToolError> {
        let project = self.host.open_project().ok_or_else(no_project_open)?;
        project.ensure_not_out_of_date()?;
        Ok(project)
    }

    /// Same as [`Self::require_project_session`], to change it.
    pub(crate) fn require_project_session_mut(
        &mut self,
    ) -> Result<&mut dyn EditableProject, ToolError> {
        self.host.open_project_mut().ok_or_else(no_project_open)
    }

    /// The open project's content, or an error saying how to open one.
    pub(crate) fn require_project(&self) -> Result<&Project, ToolError> {
        Ok(self.require_project_session()?.project())
    }

    /// Applies `steps` to the open project as one undo step labelled
    /// `"Claude: " + label`, and saves it (see [`EditableProject::change_in_one_step`]).
    pub(crate) fn change_project<Output>(
        &mut self,
        label: &str,
        steps: impl FnOnce(&mut Transaction<'_>) -> Result<Output, ToolError>,
    ) -> Result<Output, ToolError> {
        let mut steps = Some(steps);
        let mut output = None;
        self.require_project_session_mut()?
            .change_in_one_step(label, &mut |transaction| {
                let steps = steps
                    .take()
                    .ok_or_else(|| ToolError::new("internal error: a tool's steps ran twice"))?;
                output = Some(steps(transaction)?);
                Ok(())
            })?;
        output.ok_or_else(|| ToolError::new("internal error: a tool's steps did not run"))
    }
}

fn no_project_open() -> ToolError {
    ToolError::new(
        "no project is open. Call open_project with the full path of a .kadr file, or \
         create_project to start a new one (ask the user where to save it)",
    )
}
