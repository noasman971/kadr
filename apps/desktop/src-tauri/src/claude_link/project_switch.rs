//! Telling Claude when the window shows another project than the one its calls
//! worked on.
//!
//! Claude's calls run on whatever project the window has open. When the user
//! opens another one between two calls, the clip, track and media ids Claude
//! read before belong to the previous project, and small ids usually exist in
//! the new one too: `remove_clip 5` would silently remove another clip.
//!
//! So each request names the project Claude's previous calls worked on
//! (`LinkRequest::expected_project_file`): `kadr-mcp` saw every call of the
//! conversation, including those made on the project file before the app
//! opened, and those made before the app was started again, which the app
//! cannot remember. The app also remembers the project of Claude's last call,
//! for a request that names none (the first of a conversation, or an older
//! `kadr-mcp`), and to recognise a project renamed since. Before each call:
//!
//! - a tool that changes the project (or writes from it) is **refused** once,
//!   with the name of the project now open, before it changes anything;
//! - a tool that only reads runs, with a **note** naming the project now open;
//! - `open_project`, `create_project` and `cancel_export` run as usual: they do
//!   not act on the project open before them.
//!
//! The same project opened again (the same file) or renamed (the same opening)
//! is the same project. Calls made while no project is open change nothing to
//! what is remembered: the ids of the last project would still be wrong in the
//! next one.

use std::fs;
use std::path::{Path, PathBuf};

use kadr_tools::{KadrToolbox, ToolError};

use crate::open_project::OpenProject;
use crate::project_view::project_name_of;

/// Tools that do not act on the project open before them.
const TOOLS_INDEPENDENT_OF_THE_OPEN_PROJECT: [&str; 3] =
    ["open_project", "create_project", "cancel_export"];

/// A project the window had open during one of Claude's calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSeenByClaude {
    /// [`OpenProject::identity`]: unchanged by renaming or "save as".
    pub opening_identity: u64,
    /// The `.kadr` file.
    pub file_path: PathBuf,
}

impl ProjectSeenByClaude {
    /// The project `open_project` is.
    pub fn of(open_project: &OpenProject) -> Self {
        Self {
            opening_identity: open_project.identity(),
            file_path: open_project.file_path().to_path_buf(),
        }
    }

    /// Whether `other` is the same project: the same opening (renamed or saved
    /// elsewhere since) or the same file opened again.
    fn is_the_same_project_as(&self, other: &Self) -> bool {
        self.opening_identity == other.opening_identity
            || is_the_same_file(&self.file_path, &other.file_path)
    }
}

/// Whether `first` and `second` name the same file, written the same way or
/// not (`kadr-mcp` and the app may each have been given another spelling).
fn is_the_same_file(first: &Path, second: &Path) -> bool {
    first == second
        || matches!(
            (fs::canonicalize(first), fs::canonicalize(second)),
            (Ok(first), Ok(second)) if first == second
        )
}

/// What Claude is told before a call, when the window shows another project.
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectSwitchNotice {
    /// The call runs; its answer starts with this note.
    Note(String),
    /// The call does not run: this error is its answer.
    Refusal(ToolError),
}

/// The project of Claude's last call, kept between calls.
#[derive(Debug, Default)]
pub struct ProjectOfClaudesCalls {
    last: Option<ProjectSeenByClaude>,
}

impl ProjectOfClaudesCalls {
    /// What Claude must be told before `tool_name` runs while the window shows
    /// `now_open`, when the request says Claude's previous calls worked on
    /// `expected_by_caller`; `None` when it is the project of those calls (or
    /// there is nothing to compare).
    pub fn notice_before(
        &self,
        tool_name: &str,
        now_open: Option<&ProjectSeenByClaude>,
        expected_by_caller: Option<&Path>,
    ) -> Option<ProjectSwitchNotice> {
        let now_open = now_open?;
        let is_known_tool = KadrToolbox::tool_effect(tool_name).is_some();
        if !is_known_tool || TOOLS_INDEPENDENT_OF_THE_OPEN_PROJECT.contains(&tool_name) {
            return None;
        }
        let previous_project =
            self.other_project_of_previous_calls(now_open, expected_by_caller)?;
        let switch = format!(
            "the project open in the Kadr app is now {}, not {} that your previous calls worked \
             on: the user opened it in the meantime",
            described(&now_open.file_path),
            described(previous_project),
        );
        Some(if KadrToolbox::only_reads_the_open_project(tool_name) {
            ProjectSwitchNotice::Note(format!(
                "Note: {switch}. This answer is about {}; clip, track, media and blur ids \
                 read before belong to the other project.",
                described(&now_open.file_path),
            ))
        } else {
            ProjectSwitchNotice::Refusal(ToolError::new(format!(
                "Nothing was done: {switch}, and ids read before would point at other clips \
                 here. Read this project first (get_timeline), then call {tool_name} again; or \
                 call open_project with {} to go back to it.",
                described(previous_project),
            )))
        })
    }

    /// The file of the project Claude's previous calls worked on, when it is
    /// not `now_open`.
    ///
    /// The caller's project comes first: it covers the calls this app did not
    /// see. It is still `now_open` when the app saw that file become
    /// `now_open`'s by a rename or a "save as" since.
    fn other_project_of_previous_calls<'project>(
        &'project self,
        now_open: &ProjectSeenByClaude,
        expected_by_caller: Option<&'project Path>,
    ) -> Option<&'project Path> {
        match (expected_by_caller, &self.last) {
            (Some(expected), last) => {
                let is_now_open = is_the_same_file(expected, &now_open.file_path)
                    || last.as_ref().is_some_and(|last| {
                        last.opening_identity == now_open.opening_identity
                            && is_the_same_file(expected, &last.file_path)
                    });
                (!is_now_open).then_some(expected)
            }
            (None, Some(last)) => {
                (!last.is_the_same_project_as(now_open)).then_some(last.file_path.as_path())
            }
            (None, None) => None,
        }
    }

    /// Remembers the project open after one of Claude's calls (a call refused
    /// above included: Claude knows now). A call made while no project is open
    /// changes nothing.
    pub fn remember(&mut self, now_open: Option<ProjectSeenByClaude>) {
        if let Some(now_open) = now_open {
            self.last = Some(now_open);
        }
    }
}

/// `"Name" (C:/path/Name.kadr)`.
fn described(file_path: &Path) -> String {
    format!(
        "\"{}\" ({})",
        project_name_of(file_path),
        file_path.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(opening_identity: u64, file_path: &str) -> ProjectSeenByClaude {
        ProjectSeenByClaude {
            opening_identity,
            file_path: PathBuf::from(file_path),
        }
    }

    fn after_a_call_on(seen: ProjectSeenByClaude) -> ProjectOfClaudesCalls {
        let mut calls = ProjectOfClaudesCalls::default();
        calls.remember(Some(seen));
        calls
    }

    #[test]
    fn an_edit_on_another_project_is_refused_once_with_its_name() {
        let mut calls = after_a_call_on(project(1, "C:/Kadr/Holidays.kadr"));
        let interview = project(2, "C:/Kadr/Interview.kadr");

        let Some(ProjectSwitchNotice::Refusal(error)) =
            calls.notice_before("remove_clip", Some(&interview), None)
        else {
            panic!("expected a refusal");
        };
        let message = error.to_string();
        assert!(message.contains("now \"Interview\""));
        assert!(message.contains("not \"Holidays\""));
        assert!(message.starts_with("Nothing was done"));

        // Claude knows now: its next call runs.
        calls.remember(Some(interview.clone()));
        assert_eq!(
            calls.notice_before("remove_clip", Some(&interview), None),
            None
        );
    }

    #[test]
    fn a_reading_tool_runs_and_says_which_project_is_open() {
        let calls = after_a_call_on(project(1, "C:/Kadr/Holidays.kadr"));
        let Some(ProjectSwitchNotice::Note(note)) = calls.notice_before(
            "get_timeline",
            Some(&project(2, "C:/Kadr/Interview.kadr")),
            None,
        ) else {
            panic!("expected a note");
        };
        assert!(note.contains("now \"Interview\""));
    }

    #[test]
    fn the_same_project_renamed_or_opened_again_is_not_a_switch() {
        let calls = after_a_call_on(project(1, "C:/Kadr/Holidays.kadr"));
        let renamed = project(1, "C:/Kadr/Summer.kadr");
        let opened_again = project(7, "C:/Kadr/Holidays.kadr");
        assert_eq!(
            calls.notice_before("split_clip", Some(&renamed), None),
            None
        );
        assert_eq!(
            calls.notice_before("split_clip", Some(&opened_again), None),
            None
        );
    }

    #[test]
    fn opening_a_project_or_having_none_open_is_not_refused() {
        let mut calls = after_a_call_on(project(1, "C:/Kadr/Holidays.kadr"));
        let interview = project(2, "C:/Kadr/Interview.kadr");
        assert_eq!(
            calls.notice_before("open_project", Some(&interview), None),
            None
        );
        assert_eq!(
            calls.notice_before("create_project", Some(&interview), None),
            None
        );
        assert_eq!(calls.notice_before("remove_clip", None, None), None);
        assert_eq!(
            ProjectOfClaudesCalls::default().notice_before("remove_clip", Some(&interview), None),
            None
        );

        // A call while no project is open does not forget the last project.
        calls.remember(None);
        assert!(matches!(
            calls.notice_before("remove_clip", Some(&interview), None),
            Some(ProjectSwitchNotice::Refusal(_))
        ));
    }

    /// The app was started again (or calls ran on the project file until now):
    /// it remembers nothing, but the request names the project of Claude's
    /// previous calls.
    #[test]
    fn the_project_named_by_the_request_is_checked_by_an_app_that_remembers_nothing() {
        let fresh_app = ProjectOfClaudesCalls::default();
        let interview = project(2, "C:/Kadr/Interview.kadr");
        let holidays = Path::new("C:/Kadr/Holidays.kadr");

        let Some(ProjectSwitchNotice::Refusal(error)) =
            fresh_app.notice_before("remove_clip", Some(&interview), Some(holidays))
        else {
            panic!("expected a refusal");
        };
        let message = error.to_string();
        assert!(message.contains("now \"Interview\""), "{message}");
        assert!(message.contains("not \"Holidays\""), "{message}");
        assert!(matches!(
            fresh_app.notice_before("get_timeline", Some(&interview), Some(holidays)),
            Some(ProjectSwitchNotice::Note(_))
        ));

        // The same file opened again in the new app is the same project.
        let holidays_again = project(9, "C:/Kadr/Holidays.kadr");
        assert_eq!(
            fresh_app.notice_before("remove_clip", Some(&holidays_again), Some(holidays)),
            None
        );
    }

    /// The request knows of calls the app did not see (made on the project
    /// file while the app could not be reached): it comes first.
    #[test]
    fn the_project_named_by_the_request_comes_before_the_apps_memory() {
        let calls = after_a_call_on(project(1, "C:/Kadr/Holidays.kadr"));
        let holidays = project(1, "C:/Kadr/Holidays.kadr");
        let trip = Path::new("C:/Kadr/Trip.kadr");
        assert!(matches!(
            calls.notice_before("remove_clip", Some(&holidays), Some(trip)),
            Some(ProjectSwitchNotice::Refusal(_))
        ));
    }

    #[test]
    fn a_project_renamed_since_the_request_last_saw_it_is_the_same() {
        let calls = after_a_call_on(project(1, "C:/Kadr/Holidays.kadr"));
        let renamed = project(1, "C:/Kadr/Summer.kadr");
        assert_eq!(
            calls.notice_before(
                "split_clip",
                Some(&renamed),
                Some(Path::new("C:/Kadr/Holidays.kadr"))
            ),
            None
        );
    }

    #[test]
    fn the_same_file_written_another_way_is_the_same_project() {
        let folder = tempfile::tempdir().unwrap();
        let file_path = folder.path().join("Holidays.kadr");
        fs::write(&file_path, "{}").unwrap();
        let written_another_way = folder.path().join(".").join("Holidays.kadr");
        let fresh_app = ProjectOfClaudesCalls::default();
        let open = ProjectSeenByClaude {
            opening_identity: 3,
            file_path,
        };
        assert_eq!(
            fresh_app.notice_before("remove_clip", Some(&open), Some(&written_another_way)),
            None
        );
    }
}
