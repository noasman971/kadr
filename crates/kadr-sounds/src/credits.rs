//! The credit owed to a sound's author: kept beside the file, and written as a
//! text to paste under the video.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::found_sound::{FoundSound, SoundKind, SoundSite};
use crate::licence::SoundLicence;

/// The version of the credit's fields.
const CREDIT_VERSION: u32 = 1;
const SECONDS_PER_DAY: u64 = 24 * 3600;

/// What is remembered of a sound added to a project, to credit its author.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundCredit {
    /// The version of these fields.
    pub version: u32,
    /// The sound's `FoundSound::id`.
    pub id: String,
    /// Its title.
    pub title: String,
    /// Who made it.
    pub author: String,
    /// Music or an effect.
    pub kind: SoundKind,
    /// Its licence's short name.
    pub licence_name: String,
    /// The address of the licence's text.
    pub licence_url: String,
    /// The page that presents the sound.
    pub page_url: String,
    /// The site it comes from.
    pub source: SoundSite,
    /// The day it was fetched: `2026-12-25`.
    pub fetched_on: String,
}

impl SoundCredit {
    /// The credit of `sound`, fetched at `fetched_at`.
    pub fn of(sound: &FoundSound, fetched_at: SystemTime) -> Self {
        Self {
            version: CREDIT_VERSION,
            id: sound.id.clone(),
            title: sound.title.clone(),
            author: sound.author.clone(),
            kind: sound.kind,
            licence_name: sound.licence_name.clone(),
            licence_url: sound.licence_url.clone(),
            page_url: sound.page_url.clone(),
            source: sound.source,
            fetched_on: day_of(fetched_at),
        }
    }

    /// The credit written in `json`, or `None` when it is not one.
    pub fn from_json(json: &str) -> Option<Self> {
        serde_json::from_str(json).ok()
    }

    /// The credit as JSON, on several lines: people may open the file.
    ///
    /// # Errors
    ///
    /// None in practice: every field is a text or a number.
    pub fn to_json(&self) -> std::io::Result<String> {
        serde_json::to_string_pretty(self).map_err(std::io::Error::from)
    }

    /// Whether the licence asks for the author to be credited. A licence that
    /// cannot be read counts as one that does, except YouTube's own: it gives no
    /// right to use the video, and a credit would look like one.
    pub fn is_required(&self) -> bool {
        match SoundLicence::from_address(&self.licence_url) {
            Some(licence) => licence.allowed_use.needs_credit(),
            None => self.source != SoundSite::YouTube,
        }
    }

    /// The lines to paste, in English whatever the interface's language, as the
    /// licences write them. `is_shortened`: the video does not play all of it,
    /// and a licence asks for changes to be said.
    pub fn text(&self, is_shortened: bool) -> String {
        let shortened = if is_shortened { " (shortened)" } else { "" };
        if self.source == SoundSite::Incompetech {
            // The words its author asks for.
            return format!(
                "\"{}\" {}{shortened}\nLicensed under Creative Commons: By Attribution 4.0\n{}",
                self.title, self.author, self.licence_url
            );
        }
        let what = match (self.kind, self.source) {
            // A video may hold anything: a voice, a street, a song.
            (_, SoundSite::YouTube) | (SoundKind::Effects, _) => "Sound",
            (SoundKind::Music, _) => "Music",
        };
        format!(
            "{what}: \"{}\" by {}{shortened}\nLicensed under {}: {}\n{}",
            self.title, self.author, self.licence_name, self.licence_url, self.page_url
        )
    }
}

/// The day of `time` in Greenwich, `2026-12-25`.
fn day_of(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    // Howard Hinnant's "civil from days": the year starts in March, so that the
    // leap day comes last, and years go by groups of 400.
    let days = seconds / SECONDS_PER_DAY + 719_468;
    let era = days / 146_097;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn credit() -> SoundCredit {
        SoundCredit {
            version: 1,
            id: "archive:jamendo-525294/a.mp3".to_string(),
            title: "Night Shift".to_string(),
            author: "Moonwalk".to_string(),
            kind: SoundKind::Music,
            licence_name: "CC BY 3.0".to_string(),
            licence_url: "https://creativecommons.org/licenses/by/3.0/".to_string(),
            page_url: "https://www.jamendo.com/album/525294".to_string(),
            source: SoundSite::InternetArchive,
            fetched_on: "2026-12-25".to_string(),
        }
    }

    #[test]
    fn a_credit_names_the_author_the_licence_and_the_page() {
        assert_eq!(
            credit().text(true),
            "Music: \"Night Shift\" by Moonwalk (shortened)\n\
             Licensed under CC BY 3.0: https://creativecommons.org/licenses/by/3.0/\n\
             https://www.jamendo.com/album/525294"
        );
        let effect = SoundCredit {
            kind: SoundKind::Effects,
            ..credit()
        };
        assert!(
            effect
                .text(false)
                .starts_with("Sound: \"Night Shift\" by Moonwalk\n")
        );
    }

    #[test]
    fn a_video_is_credited_only_under_creative_commons() {
        let video = SoundCredit {
            source: SoundSite::YouTube,
            page_url: "https://www.youtube.com/watch?v=aqz-KE-bpKQ".to_string(),
            ..credit()
        };
        assert!(video.is_required());
        assert_eq!(
            video.text(false),
            "Sound: \"Night Shift\" by Moonwalk\n\
             Licensed under CC BY 3.0: https://creativecommons.org/licenses/by/3.0/\n\
             https://www.youtube.com/watch?v=aqz-KE-bpKQ"
        );
        let protected = SoundCredit {
            licence_url: "https://www.youtube.com/t/terms".to_string(),
            ..video
        };
        assert!(!protected.is_required());
    }

    #[test]
    fn incompetech_is_credited_in_its_own_words() {
        let credit = SoundCredit {
            title: "Epic Unease".to_string(),
            author: "Kevin MacLeod (incompetech.com)".to_string(),
            licence_name: "CC BY 4.0".to_string(),
            licence_url: "https://creativecommons.org/licenses/by/4.0/".to_string(),
            source: SoundSite::Incompetech,
            ..credit()
        };
        assert_eq!(
            credit.text(false),
            "\"Epic Unease\" Kevin MacLeod (incompetech.com)\n\
             Licensed under Creative Commons: By Attribution 4.0\n\
             https://creativecommons.org/licenses/by/4.0/"
        );
    }

    #[test]
    fn only_free_sounds_need_no_credit() {
        assert!(credit().is_required());
        let free = SoundCredit {
            licence_url: "https://creativecommons.org/publicdomain/zero/1.0/".to_string(),
            ..credit()
        };
        assert!(!free.is_required());
        let unknown = SoundCredit {
            licence_url: "somewhere".to_string(),
            ..credit()
        };
        assert!(unknown.is_required());
    }

    #[test]
    fn a_credit_is_written_and_read_back() {
        let written = credit().to_json().unwrap();
        assert!(
            written.contains("\"licenceName\": \"CC BY 3.0\""),
            "{written}"
        );
        assert_eq!(SoundCredit::from_json(&written), Some(credit()));
        assert_eq!(SoundCredit::from_json("{}"), None);
    }

    #[test]
    fn days_are_those_of_the_calendar() {
        for (seconds, day) in [
            (0, "1970-01-01"),
            (951_782_400, "2000-02-29"),
            (1_766_620_799, "2025-12-24"),
            (1_798_156_800, "2026-12-25"),
            (4_107_542_400, "2100-03-01"),
        ] {
            assert_eq!(day_of(UNIX_EPOCH + Duration::from_secs(seconds)), day);
        }
    }
}
