//! What a licence lets the user do with a sound, read from its address.
//!
//! Only Creative Commons licences and the public domain are understood. A sound
//! under any other licence, or none, is never shown: Kadr could not tell the
//! user what they may do. Licences without derivatives (ND) are never shown
//! either: a sound laid under a video is a derivative work.

use serde::{Deserialize, Serialize};

/// What the user may do with a sound, in the terms the interfaces explain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SoundUse {
    /// Anything, without a credit (CC0, public domain).
    Free,
    /// Anything, if the author is credited (CC BY).
    Credit,
    /// No use for money, and a credit (CC BY-NC).
    NonCommercial,
    /// The video must be shared under the same licence, with a credit (CC BY-SA).
    ShareAlike,
    /// Both limits (CC BY-NC-SA).
    NonCommercialShareAlike,
}

impl SoundUse {
    /// Whether the sound is shown only when the user asks for sounds with
    /// limited use.
    pub fn is_restricted(self) -> bool {
        !matches!(self, Self::Free | Self::Credit)
    }

    /// Whether the author must be credited.
    pub fn needs_credit(self) -> bool {
        self != Self::Free
    }
}

/// A licence Kadr understands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundLicence {
    /// What it allows.
    pub allowed_use: SoundUse,
    /// Its short name: "CC BY 3.0", "CC0 1.0".
    pub name: String,
    /// The address of its text, always in `https`.
    pub url: String,
}

const SITE: &str = "https://creativecommons.org";

impl SoundLicence {
    /// The public domain, for a work marked so without an address.
    pub(crate) fn public_domain() -> Self {
        Self {
            allowed_use: SoundUse::Free,
            name: "Public domain".to_string(),
            url: format!("{SITE}/publicdomain/mark/1.0/"),
        }
    }

    /// The licence at `address`, `http` or `https`, with or without a country
    /// (`/licenses/by/2.5/br/`). `None` when it is not one Kadr shows.
    pub fn from_address(address: &str) -> Option<Self> {
        let address = address.trim().to_ascii_lowercase();
        let address = address
            .strip_prefix("https://")
            .or_else(|| address.strip_prefix("http://"))
            .or_else(|| address.strip_prefix("//"))?;
        let path = address
            .strip_prefix("www.")
            .unwrap_or(address)
            .strip_prefix("creativecommons.org/")?;
        let mut parts = path.split(['/', '?', '#']).filter(|part| !part.is_empty());
        match (parts.next()?, parts.next()?, parts.next()) {
            ("publicdomain", "zero", version) => {
                let version = version
                    .filter(|version| is_version(version))
                    .unwrap_or("1.0");
                Some(Self {
                    allowed_use: SoundUse::Free,
                    name: format!("CC0 {version}"),
                    url: format!("{SITE}/publicdomain/zero/{version}/"),
                })
            }
            ("publicdomain", "mark", _) | ("licenses", "publicdomain", _) => {
                Some(Self::public_domain())
            }
            ("licenses", conditions, Some(version)) if is_version(version) => {
                Self::with_conditions(conditions, version, parts.next())
            }
            _ => None,
        }
    }

    /// A licence `/licenses/<conditions>/<version>/<country>/`.
    fn with_conditions(conditions: &str, version: &str, country: Option<&str>) -> Option<Self> {
        let allowed_use = match conditions {
            "by" => SoundUse::Credit,
            "by-nc" => SoundUse::NonCommercial,
            "by-sa" => SoundUse::ShareAlike,
            "by-nc-sa" => SoundUse::NonCommercialShareAlike,
            // No derivatives, or conditions Kadr does not know.
            _ => return None,
        };
        // "deed.fr" and "legalcode" are pages of the same licence, not countries.
        let country = country.filter(|country| {
            country.len() == 2 && country.bytes().all(|byte| byte.is_ascii_lowercase())
        });
        let (country_in_name, country_in_url) = country.map_or_else(Default::default, |country| {
            (
                format!(" {}", country.to_ascii_uppercase()),
                format!("{country}/"),
            )
        });
        Some(Self {
            allowed_use,
            name: format!(
                "CC {} {version}{country_in_name}",
                conditions.to_ascii_uppercase()
            ),
            url: format!("{SITE}/licenses/{conditions}/{version}/{country_in_url}"),
        })
    }
}

/// Whether `text` is a licence's version: "3.0".
fn is_version(text: &str) -> bool {
    text.split_once('.').is_some_and(|(major, minor)| {
        let is_number = |part: &str| {
            !part.is_empty() && part.len() <= 2 && part.bytes().all(|byte| byte.is_ascii_digit())
        };
        is_number(major) && is_number(minor)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn licence(address: &str) -> (SoundUse, String, String) {
        let licence = SoundLicence::from_address(address).unwrap();
        (licence.allowed_use, licence.name, licence.url)
    }

    #[test]
    fn each_licence_says_what_it_allows() {
        for (address, allowed_use, name, url) in [
            (
                "http://creativecommons.org/licenses/by/3.0/",
                SoundUse::Credit,
                "CC BY 3.0",
                "https://creativecommons.org/licenses/by/3.0/",
            ),
            (
                "https://creativecommons.org/licenses/by/2.5/br/",
                SoundUse::Credit,
                "CC BY 2.5 BR",
                "https://creativecommons.org/licenses/by/2.5/br/",
            ),
            (
                "https://creativecommons.org/licenses/by-sa/4.0/deed.fr",
                SoundUse::ShareAlike,
                "CC BY-SA 4.0",
                "https://creativecommons.org/licenses/by-sa/4.0/",
            ),
            (
                "https://creativecommons.org/licenses/by-nc/4.0",
                SoundUse::NonCommercial,
                "CC BY-NC 4.0",
                "https://creativecommons.org/licenses/by-nc/4.0/",
            ),
            (
                "http://www.creativecommons.org/licenses/by-nc-sa/3.0/",
                SoundUse::NonCommercialShareAlike,
                "CC BY-NC-SA 3.0",
                "https://creativecommons.org/licenses/by-nc-sa/3.0/",
            ),
            (
                "https://creativecommons.org/publicdomain/zero/1.0/",
                SoundUse::Free,
                "CC0 1.0",
                "https://creativecommons.org/publicdomain/zero/1.0/",
            ),
            (
                "http://creativecommons.org/publicdomain/mark/1.0/",
                SoundUse::Free,
                "Public domain",
                "https://creativecommons.org/publicdomain/mark/1.0/",
            ),
        ] {
            assert_eq!(
                licence(address),
                (allowed_use, name.to_string(), url.to_string()),
                "{address}"
            );
        }
    }

    #[test]
    fn licences_without_derivatives_or_unknown_are_never_shown() {
        for address in [
            "https://creativecommons.org/licenses/by-nd/4.0/",
            "http://creativecommons.org/licenses/by-nc-nd/3.0/",
            "https://creativecommons.org/licenses/by/",
            "https://creativecommons.org/licenses/sampling+/1.0/",
            "https://creativecommons.org.example.com/licenses/by/3.0/",
            "https://example.com/?u=creativecommons.org/licenses/by/3.0/",
            "creativecommons.org/licenses/by/3.0/",
            "All rights reserved",
            "",
        ] {
            assert_eq!(SoundLicence::from_address(address), None, "{address}");
        }
    }

    #[test]
    fn only_free_and_credited_sounds_show_by_default() {
        assert!(!SoundUse::Free.is_restricted() && !SoundUse::Free.needs_credit());
        assert!(!SoundUse::Credit.is_restricted() && SoundUse::Credit.needs_credit());
        for limited in [
            SoundUse::NonCommercial,
            SoundUse::ShareAlike,
            SoundUse::NonCommercialShareAlike,
        ] {
            assert!(limited.is_restricted() && limited.needs_credit());
        }
    }
}
