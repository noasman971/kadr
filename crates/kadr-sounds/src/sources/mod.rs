//! The sites asked, each behind the same trait. One that fails never stops the
//! others.

pub(crate) mod effects_index;
pub(crate) mod incompetech;
pub(crate) mod internet_archive;
pub(crate) mod wikimedia_commons;

use serde::Serialize;

use crate::found_sound::{FoundSound, SoundSite};
use crate::query::SoundQuery;
use crate::web::WebError;

/// Why a site gave no result, in the terms the interfaces explain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceTrouble {
    /// The computer has no connection.
    Offline,
    /// The site is busy, too slow, or answers something else.
    Busy,
}

/// What stopped a source.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SoundSourceError {
    #[error(transparent)]
    Web(#[from] WebError),
    /// The site answered, but not what it usually does.
    #[error("the answer cannot be read: {0}")]
    Unreadable(String),
}

impl SoundSourceError {
    /// What to tell the user; `None` when the search was stopped.
    pub(crate) fn trouble(&self) -> Option<SourceTrouble> {
        match self {
            Self::Web(WebError::Stopped) => None,
            Self::Web(WebError::Offline(_)) => Some(SourceTrouble::Offline),
            Self::Web(_) | Self::Unreadable(_) => Some(SourceTrouble::Busy),
        }
    }
}

impl From<serde_json::Error> for SoundSourceError {
    fn from(error: serde_json::Error) -> Self {
        Self::Unreadable(error.to_string())
    }
}

/// One page of a search.
pub(crate) struct SourceSearch<'a> {
    pub(crate) query: &'a SoundQuery,
    /// From 1.
    pub(crate) page: u32,
    /// Whether sounds with limited use are wanted too.
    pub(crate) shows_restricted: bool,
    /// Whether the results are still wanted.
    pub(crate) wanted: &'a (dyn Fn() -> bool + Sync),
}

/// A site that can be searched.
pub(crate) trait SoundSource: Sync {
    /// The site, to name it when it fails.
    fn site(&self) -> SoundSite;

    /// Looks for a page of sounds, best first, handing them over as soon as
    /// they are known. Returns whether there is another page.
    fn search(
        &self,
        search: &SourceSearch<'_>,
        on_found: &mut dyn FnMut(Vec<FoundSound>),
    ) -> Result<bool, SoundSourceError>;
}

/// The `page`th page (from 1) of `rows`, and whether another follows.
pub(crate) fn page_of<Row>(rows: Vec<Row>, page: u32, rows_per_page: usize) -> (Vec<Row>, bool) {
    let first = (page.max(1) as usize - 1).saturating_mul(rows_per_page);
    let has_more = rows.len() > first.saturating_add(rows_per_page);
    let rows = rows.into_iter().skip(first).take(rows_per_page).collect();
    (rows, has_more)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_follow_each_other() {
        let rows = || (1..=5).collect::<Vec<_>>();
        assert_eq!(page_of(rows(), 1, 2), (vec![1, 2], true));
        assert_eq!(page_of(rows(), 3, 2), (vec![5], false));
        assert_eq!(page_of(rows(), 9, 2), (vec![], false));
    }
}
