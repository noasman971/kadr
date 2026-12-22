//! Which videos still need their proxy, and in what order (decision record
//! 0146).
//!
//! A project of twenty videos wants twenty proxies. They are made one at a
//! time, the video under the playhead first, and none is forgotten. The video
//! being made is only stopped when the project that needs it is left: stopping
//! it for a more urgent one would throw away what is already done.
//!
//! While an export needs the phone's codecs, the queue is paused: the proxy being
//! made stops, which frees its decoder and its encoder, and is made again first
//! once the export ends.
//!
//! The queue also remembers every video of the open project, its proxy made or
//! not: trimming the proxies' folder leaves theirs.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// The videos waiting for their proxy, and the one being made.
#[derive(Debug, Default)]
pub struct ProxyQueue {
    /// The next one first.
    waiting: VecDeque<PathBuf>,
    /// The video whose proxy is being made.
    making: Option<PathBuf>,
    /// Whether the proxy being made is no longer wanted.
    is_making_unwanted: bool,
    /// Every video of the open project, its turn passed or not.
    project_videos: Vec<PathBuf>,
    /// How many times the queue is paused and not resumed yet.
    pause_count: u32,
}

impl ProxyQueue {
    /// Wants the proxies of `file_paths`, in that order, and no other: another
    /// project is open. Answers the videos that were waiting or being made and
    /// are not wanted any more.
    pub fn replace(&mut self, file_paths: &[PathBuf]) -> Vec<PathBuf> {
        let mut left: Vec<PathBuf> = self.waiting.drain(..).collect();
        left.extend(self.making.clone());
        left.retain(|file_path| !file_paths.contains(file_path));
        // Once stopped, it stays so: the thread may have given it up already.
        // Wanted again, it waits for another turn.
        let was_unwanted = self.is_making_unwanted;
        self.is_making_unwanted = self
            .making
            .as_ref()
            .is_some_and(|making| was_unwanted || !file_paths.contains(making));
        self.project_videos.clear();
        self.add(file_paths);
        left
    }

    /// Wants the proxies of `file_paths` too, after the ones already waiting.
    pub fn add(&mut self, file_paths: &[PathBuf]) {
        for file_path in file_paths {
            let is_being_made =
                self.making.as_deref() == Some(file_path.as_path()) && !self.is_making_unwanted;
            if !is_being_made && !self.waiting.contains(file_path) {
                self.waiting.push_back(file_path.clone());
            }
            if !self.project_videos.contains(file_path) {
                self.project_videos.push(file_path.clone());
            }
        }
    }

    /// Every video of the open project, its proxy made, waiting or refused.
    pub fn project_videos(&self) -> &[PathBuf] {
        &self.project_videos
    }

    /// Makes the proxy of `file_path` the next one, if it is waiting: the
    /// playhead is on that video.
    pub fn put_first(&mut self, file_path: &Path) {
        let position = self.waiting.iter().position(|waiting| waiting == file_path);
        if let Some(position) = position.filter(|position| *position > 0)
            && let Some(wanted) = self.waiting.remove(position)
        {
            self.waiting.push_front(wanted);
        }
    }

    /// Makes no proxy until [`Self::resume`]; the one being made stops and goes
    /// back to the head of the line.
    pub fn pause(&mut self) {
        self.pause_count += 1;
        if let Some(making) = self.making.clone()
            && !self.is_making_unwanted
        {
            self.is_making_unwanted = true;
            if !self.waiting.contains(&making) {
                self.waiting.push_front(making);
            }
        }
    }

    /// Ends one [`Self::pause`]; proxies are made again once none is left.
    pub fn resume(&mut self) {
        self.pause_count = self.pause_count.saturating_sub(1);
    }

    /// Whether a proxy is being made, or still stopping.
    pub fn is_making(&self) -> bool {
        self.making.is_some()
    }

    /// Takes the next video, whose proxy is being made from now on; none while
    /// the queue is paused.
    pub fn start_next(&mut self) -> Option<PathBuf> {
        if self.pause_count > 0 {
            return None;
        }
        self.is_making_unwanted = false;
        self.making = self.waiting.pop_front();
        self.making.clone()
    }

    /// Whether the proxy being made should stop.
    pub fn should_stop_making(&self) -> bool {
        self.is_making_unwanted
    }

    /// Whether `file_path` waits for its turn.
    pub fn is_waiting(&self, file_path: &Path) -> bool {
        self.waiting.iter().any(|waiting| waiting == file_path)
    }

    /// The proxy being made is finished, or stopped.
    pub fn finish(&mut self) {
        self.making = None;
        self.is_making_unwanted = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    fn all_in_order(queue: &mut ProxyQueue) -> Vec<PathBuf> {
        std::iter::from_fn(|| {
            let next = queue.start_next();
            queue.finish();
            next
        })
        .collect()
    }

    #[test]
    fn every_video_of_a_project_gets_its_turn_in_order() {
        let mut queue = ProxyQueue::default();
        assert!(queue.replace(&paths(&["a", "b", "c", "b"])).is_empty());
        assert_eq!(all_in_order(&mut queue), paths(&["a", "b", "c"]));
    }

    #[test]
    fn the_video_under_the_playhead_goes_next_without_stopping_the_one_being_made() {
        let mut queue = ProxyQueue::default();
        queue.replace(&paths(&["a", "b", "c", "d"]));
        assert_eq!(queue.start_next(), Some(PathBuf::from("a")));
        queue.put_first(Path::new("c"));
        queue.put_first(Path::new("not wanted"));
        assert!(!queue.should_stop_making());
        queue.finish();
        assert_eq!(all_in_order(&mut queue), paths(&["c", "b", "d"]));
    }

    #[test]
    fn a_video_added_waits_after_the_others_and_only_once() {
        let mut queue = ProxyQueue::default();
        queue.replace(&paths(&["a", "b"]));
        queue.start_next();
        queue.add(&paths(&["a", "b", "c"]));
        queue.finish();
        assert_eq!(all_in_order(&mut queue), paths(&["b", "c"]));
    }

    #[test]
    fn leaving_a_project_stops_what_the_next_one_does_not_need() {
        let mut queue = ProxyQueue::default();
        queue.replace(&paths(&["a", "b", "c"]));
        queue.start_next();
        // The next project shows "b" only: "a" stops, "c" is forgotten.
        assert_eq!(queue.replace(&paths(&["b"])), paths(&["c", "a"]));
        assert!(queue.should_stop_making());
        queue.finish();
        assert!(!queue.should_stop_making());
        assert_eq!(all_in_order(&mut queue), paths(&["b"]));
    }

    #[test]
    fn the_open_project_s_videos_are_remembered_once_their_turn_is_passed() {
        let mut queue = ProxyQueue::default();
        queue.replace(&paths(&["a", "b"]));
        queue.start_next();
        queue.finish();
        queue.add(&paths(&["c", "a"]));
        assert_eq!(queue.project_videos(), paths(&["a", "b", "c"]));
        queue.replace(&paths(&["b", "d"]));
        assert_eq!(queue.project_videos(), paths(&["b", "d"]));
    }

    #[test]
    fn a_video_both_projects_show_goes_on() {
        let mut queue = ProxyQueue::default();
        queue.replace(&paths(&["a", "b"]));
        queue.start_next();
        assert_eq!(queue.replace(&paths(&["c", "a"])), paths(&["b"]));
        assert!(!queue.should_stop_making());
        queue.finish();
        assert_eq!(all_in_order(&mut queue), paths(&["c"]));
    }

    #[test]
    fn a_pause_stops_the_proxy_being_made_which_comes_first_afterwards() {
        let mut queue = ProxyQueue::default();
        queue.replace(&paths(&["a", "b"]));
        queue.start_next();
        queue.pause();
        queue.pause();
        assert!(queue.should_stop_making());
        assert!(queue.is_making());
        queue.finish();
        assert!(!queue.is_making());
        assert_eq!(queue.start_next(), None);
        // Another project opens meanwhile: its videos wait too.
        queue.add(&paths(&["c"]));
        queue.resume();
        assert_eq!(queue.start_next(), None);
        queue.resume();
        assert_eq!(all_in_order(&mut queue), paths(&["a", "b", "c"]));
    }

    #[test]
    fn a_proxy_stopping_for_a_project_left_does_not_come_back_with_a_pause() {
        let mut queue = ProxyQueue::default();
        queue.replace(&paths(&["a"]));
        queue.start_next();
        queue.replace(&paths(&["b"]));
        queue.pause();
        queue.finish();
        queue.resume();
        assert_eq!(all_in_order(&mut queue), paths(&["b"]));
    }

    #[test]
    fn a_video_wanted_again_while_it_stops_is_made_again() {
        let mut queue = ProxyQueue::default();
        queue.replace(&paths(&["a"]));
        queue.start_next();
        queue.replace(&[]);
        assert!(queue.should_stop_making());
        queue.replace(&paths(&["a"]));
        assert!(queue.should_stop_making());
        assert!(queue.is_waiting(Path::new("a")));
        queue.finish();
        assert_eq!(all_in_order(&mut queue), paths(&["a"]));
    }
}
