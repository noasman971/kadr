//! The errors commands answer to the front end.
//!
//! Every failure reaches the front end as `{ code, details }`: the code says
//! what kind of failure it is (the front end may react to it), the details are
//! the engine's own words, shown as they are in this trial app.

use serde::Serialize;

/// What kind of failure a command met.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    /// A name given by the front end is not a plain file name.
    InvalidName,
    /// A request's parameters are not what it needs.
    InvalidRequest,
    /// No video of that name is in the trial folder.
    VideoNotFound,
    /// A frame was asked for before any video was opened.
    NoVideoOpen,
    /// The file is not a video the engine can show.
    NotAVideo,
    /// The media backend could not read the file.
    MediaFailed,
    /// The preview renderer failed.
    PreviewFailed,
    /// Reading or writing the trial folder failed.
    FilesFailed,
    /// Something that should not happen (a thread stopped…).
    Internal,
}

/// A failure, as the front end receives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[error("{details}")]
pub struct CommandError {
    /// What kind of failure.
    pub code: ErrorCode,
    /// What happened, in the engine's or the system's words.
    pub details: String,
}

impl CommandError {
    /// A failure of kind `code`, described by `details`.
    pub fn new(code: ErrorCode, details: impl ToString) -> Self {
        Self {
            code,
            details: details.to_string(),
        }
    }

    /// Something that should not happen.
    pub fn internal(details: impl ToString) -> Self {
        Self::new(ErrorCode::Internal, details)
    }
}

/// The result of a command.
pub type CommandResult<T> = Result<T, CommandError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_reach_the_front_end_as_a_code_and_details() {
        let error = CommandError::new(ErrorCode::NoVideoOpen, "open a video first");
        let json = serde_json_text(&error);
        assert_eq!(
            json,
            r#"{"code":"noVideoOpen","details":"open a video first"}"#
        );
    }

    fn serde_json_text(error: &CommandError) -> String {
        // `tauri` serialises command errors with serde_json.
        tauri::ipc::InvokeError::from(error.clone()).0.to_string()
    }
}
