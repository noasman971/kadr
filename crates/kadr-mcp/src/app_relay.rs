//! Passing Claude's calls to the open desktop app (decision record 0030).
//!
//! Before each call, `kadr-mcp` tries the app's pipe:
//!
//! - the app answers: the call ran on the project open in its window, live;
//! - nothing listens (the app is closed): the call runs here, on the project
//!   file (file mode);
//! - a program listens but does not prove it is the app, or cannot be opened
//!   (decision record 0071): nothing was sent to it, so the call runs here,
//!   and Claude is told;
//! - the app is there but the exchange fails after the request went: the call
//!   is **not** run again here (it may have been applied in the app); Claude
//!   is told to check.
//!
//! The first answer after a switch says so, and when the app goes away its last
//! project is reopened from its file.
//!
//! Every request names the project Claude's previous calls worked on, in the
//! app or here: the app refuses to apply Claude's ids to another project it has
//! open, even one it was started again on, or opened while calls ran here.
//!
//! Work started here in file mode stays here: when calls go to the app, the
//! analyses and transcriptions not added to the project yet are stopped and
//! Claude is told to start them again (the app may have the same project open,
//! and would erase at its next save a blur or cues written to its file behind
//! its back). While a program listens where the app does, finished work waits for the next call,
//! or for that program to be gone, rather than changing the file
//! ([`AppRelay::may_change_the_file_in_the_background`]).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use kadr_app_link::client::{send_to_app_at, something_listens_at};
use kadr_app_link::{LinkEndpoint, LinkRequest, LinkResponse, PROTOCOL_VERSION, tool_output_from};
use kadr_tools::{KadrToolbox, ToolContent, ToolError, ToolOutput};
use serde_json::Value;

/// How long finished background work waits, once a program was found
/// listening where the app does, before the address is asked again: the work
/// is added to the project file once that program is gone.
pub const LISTENER_CHECK_INTERVAL: Duration = Duration::from_secs(15);

/// Where calls go, and what `kadr-mcp` remembers of the app between calls.
#[derive(Debug)]
pub struct AppRelay {
    /// Where the app listens, and its key; `None` for file mode only (tests).
    endpoint: Option<LinkEndpoint>,
    /// Whether the previous call ran in the app.
    was_in_app: bool,
    /// The project the app had open after the last call.
    last_app_project: Option<PathBuf>,
    /// The project Claude's last calls worked on, in the app or here (calls
    /// made while no project was open change nothing to it).
    project_of_previous_calls: Option<PathBuf>,
    /// When a program was last found listening where the app does, while
    /// finished work waited to be added to the project file.
    listener_seen_at: Option<Instant>,
    /// How long finished work waits before the address is asked again.
    listener_check_interval: Duration,
}

impl AppRelay {
    /// Calls go to the app listening at `endpoint` when it is open and proves
    /// it knows the key in the endpoint's key file.
    pub fn to_app_at(endpoint: LinkEndpoint) -> Self {
        Self {
            endpoint: Some(endpoint),
            ..Self::file_mode_only()
        }
    }

    /// Calls always run here, on the project file.
    pub fn file_mode_only() -> Self {
        Self {
            endpoint: None,
            was_in_app: false,
            last_app_project: None,
            project_of_previous_calls: None,
            listener_seen_at: None,
            listener_check_interval: LISTENER_CHECK_INTERVAL,
        }
    }

    /// Runs `tool_name` in the app if it is open, else with `toolbox` on the
    /// project file.
    pub fn run(
        &mut self,
        toolbox: &mut KadrToolbox,
        tool_name: &str,
        arguments: Value,
    ) -> ToolOutput {
        let Some(endpoint) = self.endpoint.clone() else {
            return toolbox.call_tool(tool_name, arguments);
        };
        // This call decides: it goes to the app, which takes over, or runs
        // here, adding the finished work first.
        self.listener_seen_at = None;
        let request = LinkRequest {
            protocol_version: PROTOCOL_VERSION,
            client: format!("kadr-mcp {}", env!("CARGO_PKG_VERSION")),
            tool_name: tool_name.to_string(),
            arguments: arguments.clone(),
            allowed_folders: toolbox.allowed_folders().folders().to_vec(),
            expected_project_file: self.project_of_previous_calls.clone(),
        };
        match send_to_app_at(&endpoint, &request) {
            Ok(Some(LinkResponse::ToolOutput {
                content,
                is_error,
                project_file,
            })) => {
                let output = tool_output_from(&content, is_error);
                let notes: Vec<String> = (!self.was_in_app)
                    .then(|| APP_OPEN_NOTE.to_string())
                    .into_iter()
                    .chain(work_left_on_the_file(toolbox))
                    .collect();
                self.was_in_app = true;
                self.remember_project_of_call(project_file.clone());
                self.last_app_project = project_file;
                with_note(output, (!notes.is_empty()).then(|| notes.join(" ")))
            }
            Ok(Some(LinkResponse::Refused { reason, .. })) => {
                tracing::warn!("the Kadr app refused the call: {reason}");
                let output = self.run_here(toolbox, tool_name, arguments);
                with_note(
                    output,
                    Some(format!(
                        "The Kadr app is open but could not take the call ({reason}), so it ran on \
                         the project file instead: the app does not show it until the project is \
                         opened again there."
                    )),
                )
            }
            Ok(None) => {
                let note = self.leave_app(toolbox);
                with_note(self.run_here(toolbox, tool_name, arguments), note)
            }
            Err(error) if error.nothing_was_sent() => {
                tracing::warn!("{error}");
                let left_app_note = self.leave_app(toolbox);
                let output = with_note(
                    self.run_here(toolbox, tool_name, arguments),
                    Some(format!(
                        "Note: {error}. The call ran on the project file instead. If the Kadr app \
                         is open, the user can restart it, and update it and Kadr's MCP server to \
                         the same version, so that the tools work in it again."
                    )),
                );
                with_note(output, left_app_note)
            }
            Err(error) => {
                tracing::error!("the link with the Kadr app failed: {error}");
                ToolOutput::from_error(&ToolError::new(format!(
                    "{error}. The call may or may not have been applied in the Kadr app: check with \
                     get_timeline or get_project_info before trying again"
                )))
            }
        }
    }

    /// Runs the call here, on the project file, and remembers its project.
    fn run_here(
        &mut self,
        toolbox: &mut KadrToolbox,
        tool_name: &str,
        arguments: Value,
    ) -> ToolOutput {
        let output = toolbox.call_tool(tool_name, arguments);
        self.remember_project_of_call(toolbox.file_mode_project_file().map(PathBuf::from));
        output
    }

    /// Remembers the project open after a call; a call made while none was
    /// open changes nothing (the ids of the last project would still be wrong
    /// in the next one).
    fn remember_project_of_call(&mut self, project_file: Option<PathBuf>) {
        if project_file.is_some() {
            self.project_of_previous_calls = project_file;
        }
    }

    /// Whether finished background work may be added to the project file now
    /// (`kadr-mcp` adds it every second). Not while a program listens where the
    /// app does: the app may have the project open, and would erase at its next
    /// save what was written to its file behind its back. The work then waits
    /// for Claude's next call, which goes to the app (that stops it and tells
    /// Claude) or runs here (that adds it first), or until that program is
    /// gone: the address is asked again every [`LISTENER_CHECK_INTERVAL`], so
    /// the work reaches the file even if Claude makes no further call. A file
    /// the app changed meanwhile is never saved over (the work then fails, and
    /// Claude is told).
    pub fn may_change_the_file_in_the_background(&mut self) -> bool {
        let Some(endpoint) = &self.endpoint else {
            return true;
        };
        if self
            .listener_seen_at
            .is_some_and(|seen_at| seen_at.elapsed() < self.listener_check_interval)
        {
            return false;
        }
        if something_listens_at(&endpoint.address) {
            self.listener_seen_at = Some(Instant::now());
            return false;
        }
        self.listener_seen_at = None;
        true
    }

    /// The app is gone: reopens its last project from its file, and says so.
    ///
    /// Without it (the app had no project open, or its file cannot be opened
    /// here), no project stays open: the project file mode had open before the
    /// app is not the one Claude was working on, and must not take its calls.
    fn leave_app(&mut self, toolbox: &mut KadrToolbox) -> Option<String> {
        if !self.was_in_app {
            return None;
        }
        self.was_in_app = false;
        let Some(project_file) = self.last_app_project.take() else {
            toolbox.close_file_mode_project();
            return Some(format!(
                "{APP_CLOSED_NOTE} No project was open in it, so none is open now: call \
                 open_project or create_project."
            ));
        };
        let reopened = toolbox.call_tool(
            "open_project",
            serde_json::json!({ "file_path": project_file }),
        );
        Some(if reopened.is_error {
            toolbox.close_file_mode_project();
            format!(
                "{APP_CLOSED_NOTE} Its project \"{}\" could not be reopened, so no project is \
                 open now: {}",
                project_file.display(),
                reopened.all_text()
            )
        } else {
            format!(
                "{APP_CLOSED_NOTE} Its project \"{}\" was reopened from its file.",
                project_file.display()
            )
        })
    }
}

const APP_OPEN_NOTE: &str = "Note: the Kadr app is open, so the tools now work on the project open \
in it, live: the user sees each change, and undo only undoes your own changes.";

const APP_CLOSED_NOTE: &str = "Note: the Kadr app was closed, so the tools now work directly on the \
project file (saved after every change).";

/// What `kadr-mcp`'s own toolbox leaves behind when a call went to the app:
/// its analyses and transcriptions not added to the project yet are stopped,
/// since the app knows nothing of them and may have their project open, and
/// Claude is told, with what happened in the background that it was not told
/// yet.
fn work_left_on_the_file(toolbox: &mut KadrToolbox) -> Option<String> {
    let stopped = toolbox.stop_unfinished_analyses();
    let notices = toolbox.take_background_notices();
    let mut notes = Vec::new();
    if !stopped.is_empty() {
        notes.push(format!(
            "Note: these analyses were started on the project file before calls went to the \
             Kadr app, and were stopped without adding their result, so that nothing changes \
             that file behind the app's back: {}. Call blur_region, stabilize_clip or \
             transcribe_speech again for each, as before: it now runs in the app.",
            stopped.join(", ")
        ));
    }
    if !notices.is_empty() {
        notes.push(format!(
            "Meanwhile, in the background, on the project file: {}",
            notices.join(" ")
        ));
    }
    (!notes.is_empty()).then(|| notes.join(" "))
}

/// `output` with `note` as its first text.
fn with_note(mut output: ToolOutput, note: Option<String>) -> ToolOutput {
    if let Some(note) = note {
        output.content.insert(0, ToolContent::Text(note));
    }
    output
}

#[cfg(test)]
mod tests {
    // Test helpers panic with the error on failure, which is how a test should fail.
    #![allow(clippy::unwrap_used)]

    use std::sync::Arc;

    use kadr_app_link::server::serve_at;
    use kadr_app_link::{LinkAddress, LinkRequest};
    use kadr_tools::ToolOutput;

    use super::*;

    fn unique_endpoint(test_name: &str, key_folder: &std::path::Path) -> LinkEndpoint {
        let unique = format!(
            "kadr-app-test-relay-unit-{test_name}-{}",
            std::process::id()
        );
        let address = if cfg!(windows) {
            LinkAddress::NamedPipe(format!(r"\\.\pipe\{unique}"))
        } else {
            LinkAddress::UnixSocket(std::env::temp_dir().join(format!("{unique}.sock")))
        };
        LinkEndpoint {
            address,
            key_file: key_folder.join("claude-link.key"),
        }
    }

    /// The app opens briefly while an analysis made on the file finishes, then
    /// closes: the result is added to the file without waiting for a call that
    /// may never come.
    #[tokio::test(flavor = "multi_thread")]
    async fn finished_work_waits_while_the_app_listens_and_not_after() {
        let key_folder = tempfile::tempdir().unwrap();
        let endpoint = unique_endpoint("recheck", key_folder.path());
        let mut relay = AppRelay::to_app_at(endpoint.clone());
        relay.listener_check_interval = Duration::from_millis(300);
        let app = tokio::spawn(serve_at(
            endpoint,
            Arc::new(|_: LinkRequest| {
                LinkResponse::from_tool_output(&ToolOutput::text("ok"), None)
            }),
        ));
        tokio::time::sleep(Duration::from_millis(200)).await;

        let (relay, may_change) = tokio::task::spawn_blocking(move || {
            let may_change = relay.may_change_the_file_in_the_background();
            (relay, may_change)
        })
        .await
        .unwrap();
        assert!(!may_change, "written while the app listens");

        app.abort();
        tokio::time::sleep(Duration::from_millis(400)).await;
        let may_change = tokio::task::spawn_blocking(move || {
            let mut relay = relay;
            relay.may_change_the_file_in_the_background()
        })
        .await
        .unwrap();
        assert!(may_change, "still waiting after the app closed");
    }
}
