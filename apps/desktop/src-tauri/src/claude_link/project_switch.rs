//! Telling Claude when the window shows another project than the one its calls
//! worked on.
//!
//! Claude's calls run on whatever project the window has open. When the user
//! opens another one between two calls, the clip, track and media ids Claude
//! read before belong to the previous project, and small ids usually exist in
//! the new one too: `remove_clip 5` would silently remove another clip. So the
//! app remembers the project of Claude's last call, and before the next one:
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
        self.opening_identity == other.opening_identity || self.file_path == other.file_path
    }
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
    /// `now_open`; `None` when it is the project of Claude's last call (or
    /// there is nothing to compare).
    pub fn notice_before(
        &self,
        tool_name: &str,
        now_open: Option<&ProjectSeenByClaude>,
    ) -> Option<ProjectSwitchNotice> {
        let (Some(last), Some(now_open)) = (&self.last, now_open) else {
            return None;
        };
        let is_known_tool = KadrToolbox::tool_effect(tool_name).is_some();
        if last.is_the_same_project_as(now_open)
            || !is_known_tool
            || TOOLS_INDEPENDENT_OF_THE_OPEN_PROJECT.contains(&tool_name)
        {
            return None;
        }
        let switch = format!(
            "the project open in the Kadr app is now {}, not {} that your previous calls worked \
             on: the user opened it in the meantime",
            described(&now_open.file_path),
            described(&last.file_path),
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
                described(&last.file_path),
            )))
        })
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
            calls.notice_before("remove_clip", Some(&interview))
        else {
            panic!("expected a refusal");
        };
        let message = error.to_string();
        assert!(message.contains("now \"Interview\""));
        assert!(message.contains("not \"Holidays\""));
        assert!(message.starts_with("Nothing was done"));

        // Claude knows now: its next call runs.
        calls.remember(Some(interview.clone()));
        assert_eq!(calls.notice_before("remove_clip", Some(&interview)), None);
    }

    #[test]
    fn a_reading_tool_runs_and_says_which_project_is_open() {
        let calls = after_a_call_on(project(1, "C:/Kadr/Holidays.kadr"));
        let Some(ProjectSwitchNotice::Note(note)) =
            calls.notice_before("get_timeline", Some(&project(2, "C:/Kadr/Interview.kadr")))
        else {
            panic!("expected a note");
        };
        assert!(note.contains("now \"Interview\""));
    }

    #[test]
    fn the_same_project_renamed_or_opened_again_is_not_a_switch() {
        let calls = after_a_call_on(project(1, "C:/Kadr/Holidays.kadr"));
        let renamed = project(1, "C:/Kadr/Summer.kadr");
        let opened_again = project(7, "C:/Kadr/Holidays.kadr");
        assert_eq!(calls.notice_before("split_clip", Some(&renamed)), None);
        assert_eq!(calls.notice_before("split_clip", Some(&opened_again)), None);
    }

    #[test]
    fn opening_a_project_or_having_none_open_is_not_refused() {
        let mut calls = after_a_call_on(project(1, "C:/Kadr/Holidays.kadr"));
        let interview = project(2, "C:/Kadr/Interview.kadr");
        assert_eq!(calls.notice_before("open_project", Some(&interview)), None);
        assert_eq!(
            calls.notice_before("create_project", Some(&interview)),
            None
        );
        assert_eq!(calls.notice_before("remove_clip", None), None);
        assert_eq!(
            ProjectOfClaudesCalls::default().notice_before("remove_clip", Some(&interview)),
            None
        );

        // A call while no project is open does not forget the last project.
        calls.remember(None);
        assert!(matches!(
            calls.notice_before("remove_clip", Some(&interview)),
            Some(ProjectSwitchNotice::Refusal(_))
        ));
    }
}
