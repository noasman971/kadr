//! The link of a YouTube video, and what is known of the video.
//!
//! Only the eleven signs that name the video are kept of what was pasted: every
//! address asked afterwards is written again from them, so that nothing typed is
//! ever handed to another program.

use crate::found_sound::{FoundSound, SoundKind, SoundSite};
use crate::licence::SoundLicence;
use crate::text::{readable_line, words_of};

/// How many signs name a video.
const VIDEO_NAME_LENGTH: usize = 11;
/// What YouTube says of a video its author lets others use. Any other licence
/// is YouTube's own.
const CREATIVE_COMMONS_WORDS: &str = "creative commons";
/// YouTube's Creative Commons licence.
const CREATIVE_COMMONS_URL: &str = "https://creativecommons.org/licenses/by/4.0/";
/// The licence of every other video: it may be watched, not used again.
const STANDARD_LICENCE_NAME: &str = "Standard YouTube License";
const STANDARD_LICENCE_URL: &str = "https://www.youtube.com/t/terms";

/// The link of a YouTube video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoLink {
    video_name: String,
}

impl VideoLink {
    /// The first link to a video in `text`, which a phone or a browser may have
    /// copied with a sentence around it. `None` when there is none: a playlist
    /// or a channel is not a video.
    pub fn read(text: &str) -> Option<Self> {
        text.split_whitespace().find_map(Self::from_address)
    }

    /// The video at `address`, in any of the forms YouTube gives: `watch?v=`,
    /// `youtu.be/`, `shorts/`, `live/`, `embed/`, YouTube Music's.
    fn from_address(address: &str) -> Option<Self> {
        let address = address.trim_matches(['<', '>', '"', '\'', '(', ')', ',', ';']);
        let address = strip_prefix_ignoring_case(address, "https://")
            .or_else(|| strip_prefix_ignoring_case(address, "http://"))
            .unwrap_or(address);
        let end_of_host = address.find(['/', '?', '#']).unwrap_or(address.len());
        let (host, rest) = address.split_at(end_of_host);
        let host = host.to_ascii_lowercase();
        let host = ["www.", "m.", "music."]
            .iter()
            .find_map(|start| host.strip_prefix(start))
            .unwrap_or(&host);
        let rest = rest.split('#').next().unwrap_or_default();
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let mut folders = path.split('/').filter(|folder| !folder.is_empty());
        let video_name = match host {
            "youtu.be" => folders.next(),
            "youtube.com" | "youtube-nocookie.com" => match folders.next()? {
                "watch" => query
                    .split('&')
                    .find_map(|setting| setting.strip_prefix("v=")),
                "shorts" | "live" | "embed" | "v" => folders.next(),
                _ => None,
            },
            _ => None,
        }?;
        is_video_name(video_name).then(|| Self {
            video_name: video_name.to_string(),
        })
    }

    /// The name of the video's sound among all the sounds: `youtube:aqz-KE-bpKQ`.
    pub fn sound_id(&self) -> String {
        format!("youtube:{}", self.video_name)
    }

    /// The page of the video.
    pub fn page_url(&self) -> String {
        format!("https://www.youtube.com/watch?v={}", self.video_name)
    }

    /// The sound of the video, once `facts` are known.
    pub fn sound(&self, facts: &VideoFacts) -> FoundSound {
        let licence = match facts.licence() {
            Some(licence) => licence,
            None => SoundLicence {
                allowed_use: crate::licence::SoundUse::Credit,
                name: STANDARD_LICENCE_NAME.to_string(),
                url: STANDARD_LICENCE_URL.to_string(),
            },
        };
        FoundSound {
            id: self.sound_id(),
            title: self.title_of(facts),
            author: Some(readable_line(&facts.author))
                .filter(|author| !author.is_empty())
                .unwrap_or_else(|| "YouTube".to_string()),
            duration_in_seconds: facts.duration_in_seconds,
            size_in_bytes: None,
            // Laid as music is: it ends with the video's last picture.
            kind: SoundKind::Music,
            tags: Vec::new(),
            allowed_use: licence.allowed_use,
            licence_name: licence.name,
            licence_url: licence.url,
            page_url: self.page_url(),
            source: SoundSite::YouTube,
            audio_url: String::new(),
        }
    }

    /// The video's title, or its name when the title has no word in it.
    fn title_of(&self, facts: &VideoFacts) -> String {
        let title = readable_line(&facts.title);
        if words_of(&title).is_empty() {
            format!("YouTube {}", self.video_name)
        } else {
            title
        }
    }
}

/// What YouTube says of a video.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VideoFacts {
    /// Its title.
    pub title: String,
    /// The channel that published it.
    pub author: String,
    /// How long it lasts.
    pub duration_in_seconds: Option<f64>,
    /// Its licence in YouTube's words, empty when it is YouTube's own.
    pub licence: String,
}

impl VideoFacts {
    /// Whether its author lets others use it, if they are credited.
    pub fn is_creative_commons(&self) -> bool {
        self.licence
            .to_ascii_lowercase()
            .contains(CREATIVE_COMMONS_WORDS)
    }

    fn licence(&self) -> Option<SoundLicence> {
        self.is_creative_commons()
            .then(|| SoundLicence::from_address(CREATIVE_COMMONS_URL))
            .flatten()
    }
}

fn is_video_name(name: &str) -> bool {
    name.len() == VIDEO_NAME_LENGTH
        && name
            .bytes()
            .all(|sign| sign.is_ascii_alphanumeric() || matches!(sign, b'-' | b'_'))
}

fn strip_prefix_ignoring_case<'a>(text: &'a str, start: &str) -> Option<&'a str> {
    text.get(..start.len())
        .filter(|beginning| beginning.eq_ignore_ascii_case(start))
        .map(|_| &text[start.len()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_of_a_video_s_link_is_read() {
        for text in [
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "http://youtube.com/watch?v=aqz-KE-bpKQ&t=42s",
            "https://m.youtube.com/watch?app=desktop&v=aqz-KE-bpKQ",
            "https://music.youtube.com/watch?v=aqz-KE-bpKQ&list=RDAMVM",
            "https://youtu.be/aqz-KE-bpKQ?si=xyz",
            "youtu.be/aqz-KE-bpKQ",
            "HTTPS://YouTu.be/aqz-KE-bpKQ#t=3",
            "https://www.youtube.com/shorts/aqz-KE-bpKQ?feature=share",
            "https://www.youtube.com/live/aqz-KE-bpKQ",
            "https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ",
            "  Regarde ça : <https://youtu.be/aqz-KE-bpKQ>, c'est beau  ",
        ] {
            let link = VideoLink::read(text);
            assert_eq!(
                link.map(|link| link.page_url()).as_deref(),
                Some("https://www.youtube.com/watch?v=aqz-KE-bpKQ"),
                "{text}"
            );
        }
    }

    #[test]
    fn nothing_else_is_a_video_s_link() {
        for text in [
            "",
            "lofi",
            "aqz-KE-bpKQ",
            "https://www.youtube.com/",
            "https://www.youtube.com/watch",
            "https://www.youtube.com/watch?v=short",
            "https://www.youtube.com/watch?v=aqz-KE-bpKQQ",
            "https://www.youtube.com/watch?v=aqz-KE%20pKQ",
            "https://www.youtube.com/playlist?list=PLaqz-KE-bpKQ",
            "https://www.youtube.com/@blender",
            "https://youtube.com.example.org/watch?v=aqz-KE-bpKQ",
            "https://youtube.com@example.org/watch?v=aqz-KE-bpKQ",
            "https://example.org/watch?v=aqz-KE-bpKQ",
            "https://vimeo.com/12345678901",
        ] {
            assert_eq!(VideoLink::read(text), None, "{text}");
        }
    }

    #[test]
    fn a_video_s_sound_says_what_its_licence_allows() {
        let link = VideoLink::read("youtu.be/aqz-KE-bpKQ").unwrap();
        let facts = VideoFacts {
            title: "Big  Buck Bunny\n4K".to_string(),
            author: "Blender".to_string(),
            duration_in_seconds: Some(635.0),
            licence: "Creative Commons Attribution license (reuse allowed)".to_string(),
        };
        let sound = link.sound(&facts);
        assert_eq!(sound.id, "youtube:aqz-KE-bpKQ");
        assert_eq!(sound.title, "Big Buck Bunny 4K");
        assert_eq!(sound.licence_name, "CC BY 4.0");
        assert_eq!(sound.source, SoundSite::YouTube);

        let protected = link.sound(&VideoFacts {
            licence: String::new(),
            ..facts
        });
        assert_eq!(protected.licence_name, "Standard YouTube License");
        assert!(SoundLicence::from_address(&protected.licence_url).is_none());
    }

    #[test]
    fn a_video_without_words_still_has_a_name() {
        let link = VideoLink::read("youtu.be/aqz-KE-bpKQ").unwrap();
        let sound = link.sound(&VideoFacts {
            title: "🎵🎵".to_string(),
            ..VideoFacts::default()
        });
        assert_eq!(sound.title, "YouTube aqz-KE-bpKQ");
        assert_eq!(sound.author, "YouTube");
    }
}
