//! Exports that reach their end whatever happens to the page.
//!
//! An export runs on a thread of the back end, but the page that asked for it
//! can be made again meanwhile (Android recreates the activity for some changes
//! of the phone's settings) or the whole app ended. So:
//!
//! - [`ExportFollower`] remembers how the last export stands: a page that starts
//!   takes it up again and hears the rest;
//! - [`GalleryMoves`] moves each finished export into the gallery once, whoever
//!   asks: the export's own thread as soon as the file is written, and the page,
//!   which waits for the answer to show it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use kadr_app_backend::command_error::{CommandError, CommandResult, ErrorCode};
use kadr_app_backend::export_job::ExportEvent;
use kadr_app_backend::lock_shared;
use serde::Serialize;

use crate::editor::MobileExportFormat;
use crate::gallery::GalleryVideo;

/// How the last export stands, as a page that starts takes it up again.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportStanding {
    /// What it writes.
    pub format: MobileExportFormat,
    /// The file being written.
    pub file_path: String,
    /// The last thing it said; `None` before its first progress.
    pub last_event: Option<ExportEvent>,
}

/// Hears an export's events, for the page shown.
type ExportListener = Box<dyn Fn(ExportEvent) + Send>;

/// The last export, until the page has shown how it ended.
#[derive(Default)]
pub struct ExportFollower {
    followed: Mutex<Option<FollowedExport>>,
}

struct FollowedExport {
    standing: ExportStanding,
    listener: ExportListener,
}

impl FollowedExport {
    /// Whether it has not said how it ended.
    fn is_running(&self) -> bool {
        matches!(
            self.standing.last_event,
            None | Some(ExportEvent::Progress { .. })
        )
    }
}

impl ExportFollower {
    /// An export of `format` into `file_path` starts; `listener` hears it.
    ///
    /// # Errors
    ///
    /// When the last export has not ended: it stays the one followed.
    pub fn follow(
        &self,
        format: MobileExportFormat,
        file_path: &Path,
        listener: impl Fn(ExportEvent) + Send + 'static,
    ) -> CommandResult<()> {
        let mut followed = lock_shared(&self.followed);
        if followed.as_ref().is_some_and(FollowedExport::is_running) {
            return Err(CommandError::new(
                ErrorCode::ExportAlreadyRunning,
                "an export is already running",
            ));
        }
        *followed = Some(FollowedExport {
            standing: ExportStanding {
                format,
                file_path: file_path.display().to_string(),
                last_event: None,
            },
            listener: Box::new(listener),
        });
        Ok(())
    }

    /// The export said `event`: remembered, and passed on to the page shown.
    pub fn hear(&self, event: &ExportEvent) {
        if let Some(followed) = lock_shared(&self.followed).as_mut() {
            followed.standing.last_event = Some(event.clone());
            (followed.listener)(event.clone());
        }
    }

    /// How the last export stands, whose events `listener` hears from now on
    /// instead of the page before; `None` when there is none to show.
    pub fn take_up(
        &self,
        listener: impl Fn(ExportEvent) + Send + 'static,
    ) -> Option<ExportStanding> {
        let mut followed = lock_shared(&self.followed);
        let followed = followed.as_mut()?;
        followed.listener = Box::new(listener);
        Some(followed.standing.clone())
    }

    /// The page showed how the export ended; one still running stays followed.
    pub fn forget_ended(&self) {
        let mut followed = lock_shared(&self.followed);
        if !followed.as_ref().is_some_and(FollowedExport::is_running) {
            *followed = None;
        }
    }

    /// The export followed was refused: it never started.
    pub fn forget_refused(&self) {
        *lock_shared(&self.followed) = None;
    }
}

/// The exports moved into the gallery since the app started, by the file they
/// were in the app's folder.
#[derive(Default)]
pub struct GalleryMoves {
    /// `None` for an export that stays in the app's folder (the computer, and
    /// Android 9 without the storage permission, which is asked only once).
    outcomes: Mutex<HashMap<PathBuf, Option<GalleryVideo>>>,
}

impl GalleryMoves {
    /// Moves the export `export_path` with `publish`, or answers what became of
    /// it when it was moved already. Asked twice at once, the second waits for
    /// the first. A failed move is not remembered: asking again tries again.
    ///
    /// # Errors
    ///
    /// `publish`'s own error.
    pub fn publish_once(
        &self,
        export_path: &Path,
        publish: impl FnOnce(&Path) -> CommandResult<Option<GalleryVideo>>,
    ) -> CommandResult<Option<GalleryVideo>> {
        // Held during the move, which can take a while: that is the wait.
        let mut outcomes = lock_shared(&self.outcomes);
        if let Some(outcome) = outcomes.get(export_path) {
            return Ok(outcome.clone());
        }
        let outcome = publish(export_path)?;
        outcomes.insert(export_path.to_path_buf(), outcome.clone());
        Ok(outcome)
    }

    /// Another export takes the name `export_path`.
    pub fn forget(&self, export_path: &Path) {
        lock_shared(&self.outcomes).remove(export_path);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::*;

    fn progress(encoded_frame_count: u64) -> ExportEvent {
        ExportEvent::Progress {
            encoded_frame_count,
            total_frame_count: 100,
            elapsed_seconds: 1.0,
        }
    }

    fn in_gallery(name: &str) -> GalleryVideo {
        GalleryVideo {
            uri: "content://media/external/video/media/42".to_string(),
            folder: "Movies/Kadr".to_string(),
            name: name.to_string(),
        }
    }

    #[test]
    fn a_page_that_starts_takes_up_the_export_under_way_and_hears_the_rest() {
        let follower = ExportFollower::default();
        assert_eq!(follower.take_up(|_| ()), None);

        let (first_page, first_heard) = mpsc::channel();
        follower
            .follow(
                MobileExportFormat::Mp4,
                Path::new("Holidays.mp4"),
                move |event| first_page.send(event).unwrap(),
            )
            .unwrap();
        follower.hear(&progress(10));
        assert_eq!(first_heard.try_iter().collect::<Vec<_>>(), [progress(10)]);

        let (second_page, second_heard) = mpsc::channel();
        let standing = follower
            .take_up(move |event| second_page.send(event).unwrap())
            .unwrap();
        assert_eq!(
            standing,
            ExportStanding {
                format: MobileExportFormat::Mp4,
                file_path: "Holidays.mp4".to_string(),
                last_event: Some(progress(10)),
            }
        );
        follower.hear(&ExportEvent::Cancelled);
        assert_eq!(
            second_heard.try_iter().collect::<Vec<_>>(),
            [ExportEvent::Cancelled]
        );
        assert_eq!(first_heard.try_iter().count(), 0);

        // It ended while no page listened: the next one still learns how.
        assert_eq!(
            follower.take_up(|_| ()).unwrap().last_event,
            Some(ExportEvent::Cancelled)
        );
        follower.forget_ended();
        assert_eq!(follower.take_up(|_| ()), None);
    }

    #[test]
    fn an_export_under_way_is_neither_replaced_nor_forgotten() {
        let follower = ExportFollower::default();
        let follow = |name| follower.follow(MobileExportFormat::Mp3, Path::new(name), |_| ());
        let file_path = || follower.take_up(|_| ()).map(|standing| standing.file_path);
        follow("first.mp3").unwrap();
        assert_eq!(
            follow("second.mp3").unwrap_err().code,
            ErrorCode::ExportAlreadyRunning
        );
        follower.hear(&progress(10));
        assert!(follow("second.mp3").is_err());
        follower.forget_ended();
        assert_eq!(file_path().as_deref(), Some("first.mp3"));

        follower.hear(&ExportEvent::Cancelled);
        follow("second.mp3").unwrap();
        assert_eq!(file_path().as_deref(), Some("second.mp3"));
        // Its settings were refused: it says nothing more.
        follower.forget_refused();
        follow("third.mp3").unwrap();
    }

    #[test]
    fn an_export_asked_for_twice_at_once_is_moved_once() {
        let moves = Arc::new(GalleryMoves::default());
        let path = PathBuf::from("Exports/Holidays.mp4");
        let (started, has_started) = mpsc::channel();
        let export_thread = {
            let (moves, path) = (Arc::clone(&moves), path.clone());
            thread::spawn(move || {
                moves.publish_once(&path, |_| {
                    started.send(()).unwrap();
                    thread::sleep(Duration::from_millis(50));
                    Ok(Some(in_gallery("Holidays.mp4")))
                })
            })
        };
        has_started.recv().unwrap();
        let answer = moves.publish_once(&path, |_| panic!("moved twice"));
        assert_eq!(answer.unwrap(), Some(in_gallery("Holidays.mp4")));
        assert!(export_thread.join().unwrap().is_ok());

        // The next export of the project takes the same name.
        moves.forget(&path);
        let answer = moves.publish_once(&path, |_| Ok(Some(in_gallery("Holidays (1).mp4"))));
        assert_eq!(answer.unwrap(), Some(in_gallery("Holidays (1).mp4")));
    }

    #[test]
    fn a_failed_move_is_tried_again_and_a_refused_permission_is_not() {
        let moves = GalleryMoves::default();
        let path = Path::new("Exports/Holidays.mp4");
        let failed = moves.publish_once(path, |_| {
            Err(CommandError::new(ErrorCode::ExportFailed, "no space left"))
        });
        assert!(failed.is_err());
        assert_eq!(moves.publish_once(path, |_| Ok(None)).unwrap(), None);
        let answer = moves.publish_once(path, |_| panic!("asked for the permission twice"));
        assert_eq!(answer.unwrap(), None);
    }
}
