//! The sites' answers kept for a while, so that the same question is not asked
//! twice. Deleting the folder loses nothing.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Folder of the answers inside the cache folder.
const ANSWERS_FOLDER_NAME: &str = "answers";
/// The most the answers may take together; the oldest go first.
const LARGEST_CACHE_IN_BYTES: u64 = 20 * 1024 * 1024;

/// The answers kept, one file each: the question's address on the first line,
/// then the answer. A file that cannot be read or written is as if there were
/// none.
#[derive(Debug)]
pub(crate) struct AnswerCache {
    folder: PathBuf,
}

impl AnswerCache {
    /// A cache inside `cache_folder`, made when first written.
    pub(crate) fn new(cache_folder: &Path) -> Self {
        Self {
            folder: cache_folder.join(ANSWERS_FOLDER_NAME),
        }
    }

    /// The answer of `address`, kept for `longest_age` at most.
    pub(crate) fn answer(&self, address: &str, longest_age: Duration) -> Option<String> {
        let path = self.path_of(address);
        let written = fs::metadata(&path).ok()?.modified().ok()?;
        // A file from the future (the clock was changed) is not trusted.
        let age = SystemTime::now().duration_since(written).ok()?;
        (age <= longest_age).then(|| self.answer_of_any_age(address))?
    }

    /// The answer of `address`, however old.
    pub(crate) fn answer_of_any_age(&self, address: &str) -> Option<String> {
        let kept = fs::read_to_string(self.path_of(address)).ok()?;
        let (kept_address, answer) = kept.split_once('\n')?;
        // Two addresses could share a file name.
        (kept_address == address).then(|| answer.to_string())
    }

    /// Keeps the answer of `address`, then removes the oldest answers above
    /// [`LARGEST_CACHE_IN_BYTES`].
    pub(crate) fn keep(&self, address: &str, answer: &str) {
        let path = self.path_of(address);
        let being_written = path.with_extension("tmp");
        let is_written = fs::create_dir_all(&self.folder)
            .and_then(|()| fs::write(&being_written, format!("{address}\n{answer}")))
            .and_then(|()| fs::rename(&being_written, &path));
        if is_written.is_err() {
            let _ = fs::remove_file(&being_written);
        }
        self.remove_oldest_above(LARGEST_CACHE_IN_BYTES);
    }

    fn path_of(&self, address: &str) -> PathBuf {
        self.folder.join(format!("{}.json", short_name_of(address)))
    }

    fn remove_oldest_above(&self, largest_size: u64) {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return;
        };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let metadata = entry.metadata().ok()?;
                let written = metadata.modified().ok()?;
                Some((written, metadata.len(), entry.path()))
            })
            .collect();
        let mut total_size: u64 = files.iter().map(|(_, size, _)| size).sum();
        files.sort_by_key(|(written, _, _)| *written);
        for (_, size, path) in files {
            if total_size <= largest_size {
                return;
            }
            if fs::remove_file(path).is_ok() {
                total_size -= size;
            }
        }
    }
}

/// A file name for any text, the same on every run: its 64-bit FNV-1a hash.
pub(crate) fn short_name_of(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_kept_until_they_are_too_old() {
        let folder = tempfile::tempdir().unwrap();
        let cache = AnswerCache::new(folder.path());
        assert_eq!(cache.answer("https://a/?q=1", Duration::MAX), None);
        cache.keep("https://a/?q=1", "one\ntwo");
        cache.keep("https://a/?q=2", "other");
        assert_eq!(
            cache
                .answer("https://a/?q=1", Duration::from_secs(60))
                .as_deref(),
            Some("one\ntwo")
        );
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(
            cache.answer("https://a/?q=1", Duration::from_millis(5)),
            None
        );
        assert_eq!(
            cache.answer_of_any_age("https://a/?q=1").as_deref(),
            Some("one\ntwo")
        );
    }

    #[test]
    fn the_oldest_answers_go_first() {
        let folder = tempfile::tempdir().unwrap();
        let cache = AnswerCache::new(folder.path());
        for address in ["a", "b", "c"] {
            cache.keep(address, &"x".repeat(100));
            std::thread::sleep(Duration::from_millis(30));
        }
        cache.remove_oldest_above(250);
        assert_eq!(cache.answer_of_any_age("a"), None);
        assert!(cache.answer_of_any_age("b").is_some());
        assert!(cache.answer_of_any_age("c").is_some());
    }
}
