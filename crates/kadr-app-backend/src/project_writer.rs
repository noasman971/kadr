//! Writing the open project to its file, just after each change, without
//! holding back the answer to the change (decision record 0076).
//!
//! A long project takes a tenth of a second and more to write. [`ProjectWriter`]
//! hands it to a thread of its own, which starts at once and always writes the
//! **newest** project: one replaced before its turn is never written. What the
//! user made comes first all the same:
//!
//! - whoever leaves, renames or closes the project waits with
//!   [`ProjectSaving::finish`] until the newest state is on the disk, and
//!   dropping the writer waits too;
//! - a failed write is remembered ([`ProjectSaving::failure`]) and tried again
//!   at the next change and at each of those waits;
//! - the file is replaced in one go (`save_project_file`), and one project file
//!   is written at a time in the whole program: two openings of the same file
//!   never write it together. A project file written elsewhere in the app goes
//!   through [`write_project_file`], which waits for its turn too.
//!
//! The thread is not needed for a project to be written: a thread that waits
//! writes what is still waiting itself.

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::JoinHandle;

use kadr_core::project::Project;
use kadr_engine::project_files::{ProjectFileIoError, save_project_file};

use crate::lock_shared;

/// Writes a project to a file, or says why it could not.
type WriteProject = dyn Fn(&Project, &Path) -> Result<(), String> + Send + Sync;

/// Held while a project file is written.
static ONE_FILE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The projects being saved in this program, for [`finish_writing_file`].
static OPEN_WRITERS: Mutex<Vec<Weak<SharedSaving>>> = Mutex::new(Vec::new());

/// Waits until the projects open on `file_path` in this program, if any, are
/// written there: the file can then be read as the user left it. What cannot be
/// written stays as it is on the disk.
pub fn finish_writing_file(file_path: &Path) {
    let writers: Vec<Arc<SharedSaving>> = {
        let mut writers = lock_shared(&OPEN_WRITERS);
        writers.retain(|writer| writer.strong_count() > 0);
        writers.iter().filter_map(Weak::upgrade).collect()
    };
    for writer in writers {
        let written_path = lock_shared(&writer.state).file_path.clone();
        if is_same_file(&written_path, file_path) {
            let _ = writer.finish();
        }
    }
}

/// Writes `project` to `file_path` now, on this thread, once no other project
/// file is being written.
///
/// # Errors
///
/// When the file cannot be written.
pub fn write_project_file(project: &Project, file_path: &Path) -> Result<(), ProjectFileIoError> {
    let _turn = lock_shared(&ONE_FILE_AT_A_TIME);
    save_project_file(project, file_path)
}

/// Whether two paths name one file, however they are spelled.
fn is_same_file(first: &Path, second: &Path) -> bool {
    first == second
        || matches!(
            (fs::canonicalize(first), fs::canonicalize(second)),
            (Ok(first), Ok(second)) if first == second
        )
}

/// Where the saving of a project stands.
struct SavingState {
    file_path: PathBuf,
    /// The newest project, not written yet.
    waiting: Option<Arc<Project>>,
    /// Whether a thread is writing now.
    is_writing: bool,
    /// The last project written, when it could not be, and why.
    failed: Option<(Arc<Project>, String)>,
    /// The writer is dropped: its thread ends once nothing waits.
    is_closing: bool,
}

/// What the writer's thread and the threads that wait for it share.
struct SharedSaving {
    state: Mutex<SavingState>,
    /// Told whenever the state changes.
    changed: Condvar,
    write: Box<WriteProject>,
}

impl SharedSaving {
    fn wait<'state>(
        &self,
        state: MutexGuard<'state, SavingState>,
    ) -> MutexGuard<'state, SavingState> {
        self.changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes the project that waits, on this thread. `state` is let go
    /// meanwhile, so that changes are not held back; `is_writing` keeps the
    /// other threads from writing too.
    fn write_waiting<'state>(
        &'state self,
        mut state: MutexGuard<'state, SavingState>,
        project: Arc<Project>,
    ) -> MutexGuard<'state, SavingState> {
        state.is_writing = true;
        let file_path = state.file_path.clone();
        drop(state);
        let written = {
            let _turn = lock_shared(&ONE_FILE_AT_A_TIME);
            // A panic is a failed write like another: the threads that wait
            // for this one would otherwise wait for ever.
            catch_unwind(AssertUnwindSafe(|| (self.write)(&project, &file_path)))
                .unwrap_or_else(|_| Err("Kadr failed while writing the project".to_string()))
        };
        let mut state = lock_shared(&self.state);
        state.is_writing = false;
        state.failed = written.err().map(|reason| (project, reason));
        self.changed.notify_all();
        state
    }

    /// Waits until nothing is left to write.
    fn wait_until_idle(&self) -> MutexGuard<'_, SavingState> {
        let mut state = lock_shared(&self.state);
        loop {
            state = if state.is_writing {
                self.wait(state)
            } else if let Some(project) = state.waiting.take() {
                self.write_waiting(state, project)
            } else {
                return state;
            };
        }
    }

    fn finish(&self) -> Result<(), String> {
        let state = lock_shared(&self.state);
        // A write that fails from now on is not tried again: it was just tried.
        let had_failed = state.failed.is_some() && state.waiting.is_none() && !state.is_writing;
        drop(state);
        let mut state = self.wait_until_idle();
        if had_failed && let Some((project, _)) = state.failed.take() {
            state.waiting = Some(project);
            drop(state);
            state = self.wait_until_idle();
        }
        match &state.failed {
            Some((_, reason)) => Err(reason.clone()),
            None => Ok(()),
        }
    }

    /// The writer's thread: writes each project that comes, until the writer is
    /// dropped and nothing waits any more.
    fn write_what_comes(&self) {
        let mut state = lock_shared(&self.state);
        loop {
            state = if state.is_writing {
                self.wait(state)
            } else if let Some(project) = state.waiting.take() {
                self.write_waiting(state, project)
            } else if state.is_closing {
                return;
            } else {
                self.wait(state)
            };
        }
    }
}

/// The saving of an open project, to follow or wait for without holding the
/// project (a project is locked while it changes: waiting for the disk then
/// would hold back everything else).
#[derive(Clone)]
pub struct ProjectSaving {
    shared: Arc<SharedSaving>,
}

impl ProjectSaving {
    /// Waits until the newest state of the project is on the disk. One that
    /// could not be written before is tried once more.
    ///
    /// # Errors
    ///
    /// Why the project could not be written.
    pub fn finish(&self) -> Result<(), String> {
        self.shared.finish()
    }

    /// Whether the newest state of the project is not on the disk: it waits, is
    /// being written, or could not be. Does not wait.
    pub fn has_unsaved_changes(&self) -> bool {
        let state = lock_shared(&self.shared.state);
        state.waiting.is_some() || state.is_writing || state.failed.is_some()
    }

    /// Waits until the writes asked so far have ended, well or not, and answers
    /// why the last one failed, if it did.
    pub fn outcome(&self) -> Option<String> {
        let state = self.shared.wait_until_idle();
        state.failed.as_ref().map(|(_, reason)| reason.clone())
    }

    /// Why the last write that ended failed, if it did, without waiting for the
    /// one going on.
    pub fn failure(&self) -> Option<String> {
        let state = lock_shared(&self.shared.state);
        state.failed.as_ref().map(|(_, reason)| reason.clone())
    }
}

/// Writes one open project to its file, on a thread of its own.
pub struct ProjectWriter {
    saving: ProjectSaving,
    /// Started at the first change: many projects are only looked at.
    thread: Option<JoinHandle<()>>,
}

impl ProjectWriter {
    /// The writer of the project saved in `file_path`.
    pub fn new(file_path: PathBuf) -> Self {
        Self::with_write(
            file_path,
            Box::new(|project, file_path| {
                save_project_file(project, file_path).map_err(|error| error.to_string())
            }),
        )
    }

    fn with_write(file_path: PathBuf, write: Box<WriteProject>) -> Self {
        let shared = Arc::new(SharedSaving {
            state: Mutex::new(SavingState {
                file_path,
                waiting: None,
                is_writing: false,
                failed: None,
                is_closing: false,
            }),
            changed: Condvar::new(),
            write,
        });
        lock_shared(&OPEN_WRITERS).push(Arc::downgrade(&shared));
        Self {
            saving: ProjectSaving { shared },
            thread: None,
        }
    }

    /// The saving, to follow or wait for elsewhere.
    pub fn saving(&self) -> &ProjectSaving {
        &self.saving
    }

    /// Has `project`, the newest state, written as soon as possible.
    pub fn write_soon(&mut self, project: Arc<Project>) {
        let shared = &self.saving.shared;
        {
            let mut state = lock_shared(&shared.state);
            state.waiting = Some(project);
            shared.changed.notify_all();
        }
        if self.thread.is_none() {
            let writer = Arc::clone(shared);
            self.thread = std::thread::Builder::new()
                .name("kadr-project-writer".to_string())
                .spawn(move || writer.write_what_comes())
                .ok();
            if self.thread.is_none() {
                // The system has no thread to give: write here, as a wait does.
                drop(shared.wait_until_idle());
            }
        }
    }

    /// From now on, the project is written to `file_path`. Call it once
    /// nothing is left to write to the file before ([`ProjectSaving::finish`]).
    pub fn follow_file(&mut self, file_path: PathBuf) {
        lock_shared(&self.saving.shared.state).file_path = file_path;
    }

    /// Forgets that the last write failed, which is not tried again: the project
    /// was written elsewhere, or is left as it is on the disk.
    pub fn forget_failure(&mut self) {
        lock_shared(&self.saving.shared.state).failed = None;
    }
}

impl Drop for ProjectWriter {
    /// The project is left: waits until its newest state is written, and its
    /// thread ended (a program must not exit under a thread still working).
    fn drop(&mut self) {
        let _ = self.saving.finish();
        lock_shared(&self.saving.shared.state).is_closing = true;
        self.saving.shared.changed.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use kadr_core::commands::{AddTrack, EditCommand, TrackPosition};
    use kadr_core::project::ProjectSettings;
    use kadr_core::timeline::TrackKind;
    use kadr_engine::project_files::load_project_file;

    use super::*;

    /// A project told apart by its number of tracks.
    fn project_with_tracks(count: usize) -> Arc<Project> {
        let mut project = Project::new(ProjectSettings::landscape_1080p());
        for _ in 0..count {
            AddTrack::new(TrackKind::Video, TrackPosition::Top)
                .apply(&mut project)
                .unwrap();
        }
        Arc::new(project)
    }

    fn track_count(project: &Project) -> usize {
        project.timeline().tracks().len()
    }

    /// A writer whose writes tell they started, then wait for a word to end;
    /// and the track counts written.
    struct HeldWriter {
        writer: ProjectWriter,
        started: mpsc::Receiver<usize>,
        go_on: mpsc::Sender<Result<(), String>>,
    }

    fn held_writer() -> HeldWriter {
        let (tell_started, started) = mpsc::channel();
        let (go_on, wait_for_word) = mpsc::channel::<Result<(), String>>();
        let wait_for_word = Mutex::new(wait_for_word);
        let writer = ProjectWriter::with_write(
            PathBuf::from("held.kadr"),
            Box::new(move |project, _| {
                tell_started.send(track_count(project)).unwrap();
                lock_shared(&wait_for_word).recv().unwrap()
            }),
        );
        HeldWriter {
            writer,
            started,
            go_on,
        }
    }

    #[test]
    fn only_the_newest_project_waits_while_another_is_written() {
        let mut held = held_writer();
        assert!(!held.writer.saving().has_unsaved_changes());
        held.writer.write_soon(project_with_tracks(1));
        assert_eq!(held.started.recv().unwrap(), 1);
        assert!(held.writer.saving().has_unsaved_changes(), "not there yet");
        // Neither of these waits for the write going on.
        held.writer.write_soon(project_with_tracks(2));
        held.writer.write_soon(project_with_tracks(3));
        held.go_on.send(Ok(())).unwrap();
        assert_eq!(held.started.recv().unwrap(), 3, "the second one is stale");
        held.go_on.send(Ok(())).unwrap();
        assert_eq!(held.writer.saving().finish(), Ok(()));
        assert!(held.started.try_recv().is_err(), "nothing else is written");
    }

    #[test]
    fn waiting_ends_only_once_the_newest_project_is_written() {
        let mut held = held_writer();
        held.writer.write_soon(project_with_tracks(1));
        held.started.recv().unwrap();
        held.writer.write_soon(project_with_tracks(2));
        let has_finished = Arc::new(AtomicBool::new(false));
        let waiting = {
            let saving = held.writer.saving().clone();
            let has_finished = Arc::clone(&has_finished);
            std::thread::spawn(move || {
                let outcome = saving.finish();
                has_finished.store(true, Ordering::SeqCst);
                outcome
            })
        };
        std::thread::sleep(Duration::from_millis(50));
        assert!(!has_finished.load(Ordering::SeqCst));
        held.go_on.send(Ok(())).unwrap();
        assert_eq!(held.started.recv().unwrap(), 2);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!has_finished.load(Ordering::SeqCst));
        held.go_on.send(Ok(())).unwrap();
        assert_eq!(waiting.join().unwrap(), Ok(()));
    }

    /// A writer whose first `failures` writes fail, and how many were made.
    fn failing_writer(failures: usize) -> (ProjectWriter, Arc<AtomicUsize>) {
        let attempts = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&attempts);
        let writer = ProjectWriter::with_write(
            PathBuf::from("failing.kadr"),
            Box::new(move |_, _| {
                if counted.fetch_add(1, Ordering::SeqCst) < failures {
                    Err("the disk is full".to_string())
                } else {
                    Ok(())
                }
            }),
        );
        (writer, attempts)
    }

    #[test]
    fn a_failed_write_is_told_and_tried_again_by_whoever_waits() {
        let (mut writer, attempts) = failing_writer(2);
        writer.write_soon(project_with_tracks(1));
        let saving = writer.saving().clone();
        assert_eq!(saving.outcome().as_deref(), Some("the disk is full"));
        assert_eq!(saving.failure().as_deref(), Some("the disk is full"));
        assert!(saving.has_unsaved_changes());
        assert_eq!(
            attempts.load(Ordering::SeqCst),
            1,
            "following is not trying"
        );
        assert_eq!(saving.finish(), Err("the disk is full".to_string()));
        assert_eq!(saving.finish(), Ok(()));
        assert_eq!(saving.failure(), None);
        assert!(!saving.has_unsaved_changes());
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
        assert_eq!(saving.finish(), Ok(()), "nothing left to write");
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn the_next_change_tries_again_after_a_failed_write() {
        let (mut writer, _) = failing_writer(1);
        writer.write_soon(project_with_tracks(1));
        assert!(writer.saving().outcome().is_some());
        writer.write_soon(project_with_tracks(2));
        assert_eq!(writer.saving().outcome(), None);
    }

    #[test]
    fn leaving_the_project_tries_a_failed_write_again() {
        let (mut writer, attempts) = failing_writer(1);
        writer.write_soon(project_with_tracks(1));
        assert!(writer.saving().outcome().is_some());
        drop(writer);
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_write_that_panics_is_a_failed_write_and_nobody_waits_for_ever() {
        let has_panicked = AtomicBool::new(false);
        let mut writer = ProjectWriter::with_write(
            PathBuf::from("panicking.kadr"),
            Box::new(move |_, _| {
                assert!(has_panicked.swap(true, Ordering::SeqCst), "on purpose");
                Ok(())
            }),
        );
        writer.write_soon(project_with_tracks(1));
        assert!(writer.saving().outcome().is_some());
        // The thread is still there for the next change.
        writer.write_soon(project_with_tracks(2));
        assert_eq!(writer.saving().outcome(), None);
    }

    #[test]
    fn dropping_the_writer_waits_for_the_newest_project() {
        let folder = tempfile::tempdir().unwrap();
        let file_path = folder.path().join("Dropped.kadr");
        for round in 0..20 {
            let mut writer = ProjectWriter::new(file_path.clone());
            for count in 0..=round {
                writer.write_soon(project_with_tracks(count));
            }
            drop(writer);
            assert_eq!(track_count(&load_project_file(&file_path).unwrap()), round);
        }
    }

    #[test]
    fn two_openings_of_a_file_never_write_it_together() {
        let is_written = Arc::new(AtomicBool::new(false));
        let mut writers: Vec<ProjectWriter> = (0..2)
            .map(|_| {
                let is_written = Arc::clone(&is_written);
                ProjectWriter::with_write(
                    PathBuf::from("shared.kadr"),
                    Box::new(move |_, _| {
                        assert!(!is_written.swap(true, Ordering::SeqCst));
                        std::thread::sleep(Duration::from_millis(5));
                        is_written.store(false, Ordering::SeqCst);
                        Ok(())
                    }),
                )
            })
            .collect();
        for count in 0..10 {
            for writer in &mut writers {
                writer.write_soon(project_with_tracks(count));
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        for writer in &writers {
            assert_eq!(writer.saving().finish(), Ok(()));
        }
    }

    #[test]
    fn a_file_about_to_be_read_is_written_first_however_it_is_named() {
        let folder = tempfile::tempdir().unwrap();
        let file_path = folder.path().join("Read.kadr");
        fs::create_dir(folder.path().join("inside")).unwrap();
        let mut writer = ProjectWriter::new(file_path.clone());
        for count in 1..20 {
            writer.write_soon(project_with_tracks(count));
            // The first write makes the file; the other name works from then on.
            let named = if count == 1 {
                file_path.clone()
            } else {
                folder.path().join("inside").join("..").join("Read.kadr")
            };
            finish_writing_file(&named);
            assert_eq!(track_count(&load_project_file(&file_path).unwrap()), count);
        }
    }
}
