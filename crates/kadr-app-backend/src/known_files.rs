//! Which of the project's files are on the disk, without an edit waiting for a
//! disk that sleeps.
//!
//! Each view says which media files and colour LUTs cannot be found. Asking the
//! disk takes a fraction of a millisecond, unless it is asleep or on a network
//! that does not answer: then seconds, for each file, while the open project is
//! locked and every other command waits. The answers are kept here, and asked
//! again on a thread of their own that no view waits for. When one of them
//! changed, the front end is told to ask for a new view (decision record 0076).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use kadr_engine::side_by_side::answers_side_by_side;

/// How long the disk's answers are believed: the first view after that asks it
/// again, once for a whole gesture's worth of views.
const ANSWERS_BELIEVED_FOR: Duration = Duration::from_secs(2);

/// Files looked for at the same time: one that does not answer must not make
/// the others wait.
const FILES_LOOKED_FOR_AT_ONCE: usize = 4;

/// What the disk says of a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathState {
    /// Whether something is there.
    pub exists: bool,
    /// Whether that is a file (not a folder).
    pub is_file: bool,
}

impl PathState {
    /// A path the disk said nothing of yet. Kadr has just read the file, to
    /// import it or to open the project: it is there.
    const NOT_KNOWN_YET: Self = Self {
        exists: true,
        is_file: true,
    };

    /// Asks the disk.
    fn of(path: &Path) -> Self {
        fs::metadata(path).map_or(
            Self {
                exists: false,
                is_file: false,
            },
            |metadata| Self {
                exists: true,
                is_file: metadata.is_file(),
            },
        )
    }
}

/// How the disk is asked: tests put a slow one in its place.
type AskDisk = dyn Fn(&Path) -> PathState + Send + Sync;

impl AnswersState {
    fn state_of(&self, path: &Path) -> PathState {
        self.by_path
            .get(path)
            .copied()
            .unwrap_or(PathState::NOT_KNOWN_YET)
    }
}

/// What the disk said of the project's files, asked again from time to time.
pub struct KnownFiles {
    answers: Arc<Answers>,
    ask_disk: Arc<AskDisk>,
}

/// The answers, shared with the thread that asks for them.
#[derive(Default)]
struct Answers {
    state: Mutex<AnswersState>,
    /// Told when a round of questions has ended.
    round_ended: Condvar,
}

#[derive(Default)]
struct AnswersState {
    by_path: HashMap<PathBuf, PathState>,
    /// How many answers were not what the views before them said.
    changes: u64,
    /// The changes the last view knew of.
    changes_shown: u64,
    /// When the last round ended, if one did.
    last_round: Option<Instant>,
    /// Whether a thread is asking now.
    is_asking: bool,
}

impl Answers {
    /// Locks the answers, even if a thread panicked while holding them: each is
    /// written in one go.
    fn lock(&self) -> MutexGuard<'_, AnswersState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks the disk about `paths`, writing each answer as it comes.
    fn ask_about(&self, paths: &[PathBuf], ask_disk: &AskDisk) {
        answers_side_by_side(paths, FILES_LOOKED_FOR_AT_ONCE, |path| {
            let answer = ask_disk(path);
            let mut state = self.lock();
            if state.state_of(path) != answer {
                state.changes += 1;
            }
            state.by_path.insert(path.clone(), answer);
        });
    }
}

/// Tells whether the last view is still right about the files, without the
/// project it shows.
#[derive(Clone)]
pub struct MissingFileMarks(Arc<Answers>);

impl MissingFileMarks {
    /// Whether the disk said something else than the last view, once it has
    /// answered or after `longest_wait`: that view must then be asked again.
    pub fn changed_since_the_last_view(&self, longest_wait: Duration) -> bool {
        let (state, _) = self
            .0
            .round_ended
            .wait_timeout_while(self.0.lock(), longest_wait, |state| state.is_asking)
            .unwrap_or_else(PoisonError::into_inner);
        state.changes != state.changes_shown
    }
}

/// A round of questions: however it ends, the next one can start.
struct Round(Arc<Answers>);

impl Drop for Round {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.is_asking = false;
        state.last_round = Some(Instant::now());
        self.0.round_ended.notify_all();
    }
}

impl Default for KnownFiles {
    fn default() -> Self {
        Self::asking(PathState::of)
    }
}

impl KnownFiles {
    /// Knows nothing yet, and asks `ask_disk`.
    fn asking(ask_disk: impl Fn(&Path) -> PathState + Send + Sync + 'static) -> Self {
        Self {
            answers: Arc::default(),
            ask_disk: Arc::new(ask_disk),
        }
    }

    /// Asks the disk about `paths` and waits for every answer: at opening, where
    /// the media files have just been read and nothing was shown yet.
    pub fn look_for_all<'path>(&self, paths: impl Iterator<Item = &'path Path>) {
        let paths = each_once(paths);
        self.answers.lock().is_asking = true;
        let _round = Round(Arc::clone(&self.answers));
        self.answers.ask_about(&paths, &*self.ask_disk);
    }

    /// Tells that a view of `paths` is made now, with what is known of them. The
    /// disk is asked about them again if its answers are old, or if one of
    /// `paths` is new, on a thread nothing waits for here.
    ///
    /// Nor is the thread waited for when the project closes: it could be stuck for
    /// as long as a network takes to give up, and it uses nothing but the answers
    /// it shares.
    pub fn show<'path>(&self, paths: impl Iterator<Item = &'path Path> + Clone) {
        let mut state = self.answers.lock();
        state.changes_shown = state.changes;
        if state.is_asking || !needs_asking(&state, paths.clone()) {
            return;
        }
        state.is_asking = true;
        drop(state);
        let paths = each_once(paths);
        let round = Round(Arc::clone(&self.answers));
        let ask_disk = Arc::clone(&self.ask_disk);
        // If no thread can start, the round ends here and a later view tries.
        let _ = thread::Builder::new()
            .name("kadr-known-files".to_string())
            .spawn(move || {
                round.0.ask_about(&paths, &*ask_disk);
                drop(round);
            });
    }

    /// Tells whether the last view is still right, once the disk has answered.
    pub fn missing_marks(&self) -> MissingFileMarks {
        MissingFileMarks(Arc::clone(&self.answers))
    }

    /// What the disk last said of `path`.
    pub fn state_of(&self, path: &Path) -> PathState {
        self.answers.lock().state_of(path)
    }
}

/// Whether the disk must be asked again about `paths`.
fn needs_asking<'path>(state: &AnswersState, mut paths: impl Iterator<Item = &'path Path>) -> bool {
    let is_old = state
        .last_round
        .is_none_or(|ended| ended.elapsed() > ANSWERS_BELIEVED_FOR);
    if is_old {
        return paths.next().is_some();
    }
    paths.any(|path| !state.by_path.contains_key(path))
}

/// Each of `paths` once, in their order.
fn each_once<'path>(paths: impl Iterator<Item = &'path Path>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    paths
        .filter(|path| seen.insert(*path))
        .map(Path::to_path_buf)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;

    const THERE: PathState = PathState::NOT_KNOWN_YET;
    const MISSING: PathState = PathState {
        exists: false,
        is_file: false,
    };

    fn paths<'path>(names: &'path [&'path str]) -> impl Iterator<Item = &'path Path> + Clone {
        names.iter().map(Path::new)
    }

    /// Makes the answers older than they are believed.
    fn make_old(files: &KnownFiles) {
        files.answers.lock().last_round = None;
    }

    /// Shows `paths` in a view and waits for the round it may have started.
    /// Returns whether that view must be asked again.
    fn show_and_wait<'path>(
        files: &KnownFiles,
        paths: impl Iterator<Item = &'path Path> + Clone,
    ) -> bool {
        files.show(paths);
        files
            .missing_marks()
            .changed_since_the_last_view(Duration::MAX)
    }

    #[test]
    fn the_disk_says_what_is_there() {
        let folder = tempfile::tempdir().unwrap();
        let video = folder.path().join("video.mp4");
        fs::write(&video, b"video").unwrap();
        let files = KnownFiles::default();
        let gone = folder.path().join("gone.mp4");
        let shown = [video.as_path(), folder.path(), &gone];
        files.look_for_all(shown.into_iter());
        assert_eq!(files.state_of(&video), THERE);
        assert_eq!(files.state_of(&gone), MISSING);
        let folder_state = files.state_of(folder.path());
        assert!(folder_state.exists && !folder_state.is_file);
        assert!(!show_and_wait(&files, shown.into_iter()), "all was known");

        // Deleted: the first view with old answers has it looked for again, and
        // is said to be wrong; the one asked then is right.
        fs::remove_file(&video).unwrap();
        make_old(&files);
        assert!(show_and_wait(&files, shown.into_iter()));
        assert_eq!(files.state_of(&video), MISSING);
        assert!(!show_and_wait(&files, shown.into_iter()));
        // Put back.
        fs::write(&video, b"video").unwrap();
        make_old(&files);
        assert!(show_and_wait(&files, shown.into_iter()));
        assert_eq!(files.state_of(&video), THERE);
    }

    #[test]
    fn recent_answers_are_not_asked_again_but_a_new_file_is() {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let files = KnownFiles::asking(move |_| {
            count.fetch_add(1, Ordering::Relaxed);
            MISSING
        });
        files.look_for_all(paths(&["one", "two", "one"]));
        assert_eq!(asked.load(Ordering::Relaxed), 2, "each file once");
        assert!(!show_and_wait(&files, paths(&["one", "two"])));
        assert_eq!(asked.load(Ordering::Relaxed), 2);
        assert!(show_and_wait(&files, paths(&["one", "two", "three"])));
        assert_eq!(files.state_of(Path::new("three")), MISSING);
        assert_eq!(asked.load(Ordering::Relaxed), 5);
        // Nothing to look for asks nothing, however old the answers.
        make_old(&files);
        assert!(!show_and_wait(&files, paths(&[])));
        assert_eq!(asked.load(Ordering::Relaxed), 5);
    }

    #[test]
    fn no_view_waits_for_a_disk_that_does_not_answer() {
        let (answer, waits_for_answer) = mpsc::channel::<()>();
        let waits_for_answer = Mutex::new(waits_for_answer);
        let files = KnownFiles::asking(move |path| {
            if path == Path::new("on the network") {
                let _ = waits_for_answer.lock().unwrap().recv();
                return MISSING;
            }
            THERE
        });
        // The network cannot answer meanwhile: that these return is the proof.
        for _ in 0..100 {
            files.show(paths(&["on the network", "on the disk"]));
            assert_eq!(files.state_of(Path::new("on the network")), THERE);
        }
        assert!(files.answers.lock().is_asking);
        let marks = files.missing_marks();
        assert!(!marks.changed_since_the_last_view(Duration::from_millis(5)));

        // The network gives up: the front end is told, then shown.
        answer.send(()).unwrap();
        assert!(marks.changed_since_the_last_view(Duration::MAX));
        files.show(paths(&["on the network", "on the disk"]));
        assert_eq!(files.state_of(Path::new("on the network")), MISSING);
        assert!(!marks.changed_since_the_last_view(Duration::MAX));
    }

    #[test]
    fn closing_the_project_does_not_wait_for_a_stuck_disk() {
        let (answer, waits_for_answer) = mpsc::channel::<()>();
        let waits_for_answer = Mutex::new(waits_for_answer);
        let files = KnownFiles::asking(move |_| {
            let _ = waits_for_answer.lock().unwrap().recv();
            MISSING
        });
        files.show(paths(&["on the network"]));
        let marks = files.missing_marks();
        drop(files);
        assert!(marks.0.lock().is_asking, "the thread still waits");
        // Let it end before the test does.
        drop(answer);
        assert!(marks.changed_since_the_last_view(Duration::MAX));
    }

    #[test]
    fn a_question_that_panics_does_not_stop_the_next_ones() {
        let breaks = Arc::new(AtomicBool::new(true));
        let still_breaks = Arc::clone(&breaks);
        let files = KnownFiles::asking(move |_| {
            assert!(!still_breaks.load(Ordering::Relaxed), "the disk broke");
            MISSING
        });
        assert!(!show_and_wait(&files, paths(&["one"])));
        assert_eq!(files.state_of(Path::new("one")), THERE);
        breaks.store(false, Ordering::Relaxed);
        assert!(show_and_wait(&files, paths(&["one"])));
        assert_eq!(files.state_of(Path::new("one")), MISSING);
    }
}
