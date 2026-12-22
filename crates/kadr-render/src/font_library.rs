//! The fonts Kadr brings with it, and how fonts are found (decision record 0155).
//!
//! [`bundled_fonts`] lists the families whose files are part of the program
//! (`assets/fonts/`, each with its licence in `assets/fonts/licences/`): a
//! title in one of them looks the same on every computer and phone. To add one,
//! put its files and its licence there and add a line to the table (and to
//! `THIRD_PARTY_LICENSES.md`); the tests check that the family is really found
//! under its name and has the letters French needs.
//!
//! The files are read from the program's own memory, without a copy: the system
//! brings their pages in when a font is first used. The computer's (or the
//! phone's) fonts are looked for **once per program**, and only when a text
//! asks for a family, or a character, the bundled fonts lack.

use std::sync::{Arc, OnceLock};

use cosmic_text::{Fallback, Family, FontSystem, PlatformFallback, Style, SwashCache, Weight};
use cosmic_text::{fontdb, skrifa};

/// The family name of the default font of new texts.
pub const BUNDLED_FONT_FAMILY: &str = "Inter";
/// The family name Inter's file itself declares: Inter 4's variable font calls
/// itself "Inter Variable".
const INTER_FILE_FAMILY: &str = "Inter Variable";

/// Where Android keeps the fonts every app may use.
#[cfg(target_os = "android")]
const ANDROID_SYSTEM_FONT_FOLDER: &str = "/system/fonts";

/// What a font is good for: how the font lists are sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontCategory {
    /// Strong letters for titles that must be read at a glance.
    Bold,
    /// Serifs and fine lines.
    Elegant,
    /// Scripts, markers and pens.
    Handwritten,
    /// Letters of another time, or just playful.
    Retro,
    /// Typewriters, terminals and machines.
    Mono,
}

impl FontCategory {
    /// Every category, in the order they are offered.
    pub const ALL: [Self; 5] = [
        Self::Bold,
        Self::Elegant,
        Self::Handwritten,
        Self::Retro,
        Self::Mono,
    ];

    /// The category's name for interfaces and tools, for example `"bold"`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Bold => "bold",
            Self::Elegant => "elegant",
            Self::Handwritten => "handwritten",
            Self::Retro => "retro",
            Self::Mono => "mono",
        }
    }
}

/// A font family that is part of Kadr.
#[derive(Debug)]
pub struct BundledFont {
    /// The name users and projects know it by.
    pub family: &'static str,
    /// The categories it is listed in, the main one first.
    pub categories: &'static [FontCategory],
    /// The family name its files declare, when it is another one.
    file_family: Option<&'static str>,
    /// Its files: one per weight or slant, or a variable font.
    files: &'static [&'static [u8]],
}

impl BundledFont {
    /// The family name to ask the font database for.
    fn family_in_files(&self) -> &'static str {
        self.file_family.unwrap_or(self.family)
    }
}

macro_rules! font_files {
    ($($name:literal),+ $(,)?) => {
        &[$(include_bytes!(concat!("../assets/fonts/", $name))),+]
    };
}

macro_rules! bundled_fonts {
    ($($family:literal [$($category:ident),+] $($file:literal),+;)+) => {
        &[$(BundledFont {
            family: $family,
            categories: &[$(FontCategory::$category),+],
            file_family: None,
            files: font_files!($($file),+),
        }),+]
    };
}

/// Inter, the default font: first in every list.
static INTER: BundledFont = BundledFont {
    family: BUNDLED_FONT_FAMILY,
    categories: &[FontCategory::Bold],
    file_family: Some(INTER_FILE_FAMILY),
    files: font_files!("InterVariable.ttf"),
};

/// The other families, in the order they are offered. One line per family:
/// its name (as its files declare it), its categories, its files.
static DISPLAY_FONTS: &[BundledFont] = bundled_fonts! {
    "Anton" [Bold] "Anton-Regular.ttf";
    "Bebas Neue" [Bold] "BebasNeue-Regular.ttf";
    "Archivo Black" [Bold] "ArchivoBlack-Regular.ttf";
    "Oswald" [Bold] "Oswald-Variable.ttf";
    "League Spartan" [Bold] "LeagueSpartan-Variable.ttf";
    "Poppins" [Bold] "Poppins-SemiBold.ttf", "Poppins-Bold.ttf";
    "Lilita One" [Bold, Retro] "LilitaOne-Regular.ttf";
    "Titan One" [Bold, Retro] "TitanOne-Regular.ttf";
    "Bowlby One" [Bold, Retro] "BowlbyOne-Regular.ttf";
    "Alfa Slab One" [Bold, Retro] "AlfaSlabOne-Regular.ttf";
    "Abril Fatface" [Elegant, Bold] "AbrilFatface-Regular.ttf";
    "DM Serif Display" [Elegant] "DMSerifDisplay-Regular.ttf", "DMSerifDisplay-Italic.ttf";
    "Playfair Display" [Elegant] "PlayfairDisplay-Variable.ttf", "PlayfairDisplay-Italic-Variable.ttf";
    "Prata" [Elegant] "Prata-Regular.ttf";
    "Libre Caslon Text" [Elegant] "LibreCaslonText-Variable.ttf";
    "Cinzel" [Elegant] "Cinzel-Variable.ttf";
    "Great Vibes" [Handwritten, Elegant] "GreatVibes-Regular.ttf";
    "Pinyon Script" [Handwritten, Elegant] "PinyonScript-Regular.ttf";
    "Dancing Script" [Handwritten] "DancingScript-Variable.ttf";
    "Caveat" [Handwritten] "Caveat-Variable.ttf";
    "Amatic SC" [Handwritten] "AmaticSC-Bold.ttf";
    "Permanent Marker" [Handwritten] "PermanentMarker-Regular.ttf";
    "Pacifico" [Handwritten, Retro] "Pacifico-Regular.ttf";
    "Lobster" [Handwritten, Retro] "Lobster-Regular.ttf";
    "Bangers" [Retro, Bold] "Bangers-Regular.ttf";
    "Shrikhand" [Retro] "Shrikhand-Regular.ttf";
    "Righteous" [Retro] "Righteous-Regular.ttf";
    "Monoton" [Retro] "Monoton-Regular.ttf";
    "Courier Prime" [Mono] "CourierPrime-Regular.ttf", "CourierPrime-Bold.ttf";
    "Special Elite" [Mono, Retro] "SpecialElite-Regular.ttf";
    "VT323" [Mono, Retro] "VT323-Regular.ttf";
    "Rubik Mono One" [Mono, Bold] "RubikMonoOne-Regular.ttf";
    "Orbitron" [Mono] "Orbitron-Variable.ttf";
};

/// The fonts that are part of Kadr, in the order they are offered: Inter first.
pub fn bundled_fonts() -> impl Iterator<Item = &'static BundledFont> {
    std::iter::once(&INTER).chain(DISPLAY_FONTS)
}

/// The bundled family of this name, whatever its letter case.
fn bundled_font_named(family: &str) -> Option<&'static BundledFont> {
    bundled_fonts().find(|font| font.family.eq_ignore_ascii_case(family.trim()))
}

/// The families installed on this computer (or phone) that Kadr does not bring
/// itself, sorted by name. The first call looks for them, which takes a moment
/// (about a tenth of a second): not on an interface's thread.
pub fn installed_font_families() -> Vec<String> {
    let mut families: Vec<String> = every_font()
        .database
        .faces()
        .filter_map(|face| face.families.first().map(|(name, _)| name.clone()))
        // Vertical writing variants ("@…") and hidden system fonts (".…").
        .filter(|name| !name.starts_with(['@', '.']) && name != INTER_FILE_FAMILY)
        .filter(|name| bundled_font_named(name).is_none())
        .collect();
    families.sort_by_key(|name| name.to_lowercase());
    families.dedup();
    families
}

/// Fonts that were looked for, with the language used to choose between fonts
/// for the characters Chinese, Japanese and Korean share.
struct FoundFonts {
    database: fontdb::Database,
    locale: String,
}

/// The bundled fonts, read from the program's memory.
fn bundled_font_database() -> &'static FoundFonts {
    static DATABASE: OnceLock<FoundFonts> = OnceLock::new();
    DATABASE.get_or_init(|| {
        let mut database = fontdb::Database::new();
        add_bundled_fonts(&mut database);
        FoundFonts {
            database,
            locale: "en-US".to_string(),
        }
    })
}

/// The system's fonts and the bundled ones. Fonts installed while Kadr runs are
/// seen after a restart.
fn every_font() -> &'static FoundFonts {
    static DATABASE: OnceLock<FoundFonts> = OnceLock::new();
    DATABASE.get_or_init(|| {
        let (locale, mut database) = FontSystem::new().into_locale_and_db();
        // fontdb looks for no system fonts on Android: read the system's folder.
        #[cfg(target_os = "android")]
        database.load_fonts_dir(ANDROID_SYSTEM_FONT_FOLDER);
        add_bundled_fonts(&mut database);
        FoundFonts { database, locale }
    })
}

fn add_bundled_fonts(database: &mut fontdb::Database) {
    for font in bundled_fonts() {
        for file in font.files {
            // The database shares the program's own bytes.
            database.load_font_source(fontdb::Source::Binary(Arc::new(*file)));
        }
    }
    database.set_sans_serif_family(INTER_FILE_FAMILY);
}

/// Where characters a font lacks come from: Inter first, then the platform's
/// usual fonts.
struct InterFirst {
    common_families: Vec<&'static str>,
}

impl InterFirst {
    fn new() -> Self {
        let mut common_families = vec![INTER_FILE_FAMILY];
        common_families.extend(PlatformFallback.common_fallback());
        Self { common_families }
    }
}

impl Fallback for InterFirst {
    fn common_fallback(&self) -> &[&'static str] {
        &self.common_families
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        PlatformFallback.forbidden_fallback()
    }

    fn script_fallback(&self, script: unicode_script::Script, locale: &str) -> &[&'static str] {
        PlatformFallback.script_fallback(script, locale)
    }
}

/// Which faces a font family has, so bold and italic can say whether they are
/// the font's own or made by Kadr.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontFaceSupport {
    /// Whether the family is installed (or bundled). Otherwise Inter draws the
    /// text, with its own faces.
    pub is_installed: bool,
    /// Whether bold uses a bold face (or a variable font's weight axis);
    /// otherwise the letters are thickened.
    pub has_bold_face: bool,
    /// Whether italic uses an italic face; otherwise the letters are slanted.
    pub has_italic_face: bool,
}

/// The weight from which a face counts as bold.
const BOLD_WEIGHT: u16 = 600;

/// The face a style's letters are taken from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChosenFace {
    /// The family name to ask `cosmic-text` for.
    pub(crate) family: String,
    /// The weight to ask for: one the family has (`cosmic-text` takes another
    /// font altogether when it is asked for a weight a family lacks).
    pub(crate) weight: Weight,
}

/// Fonts ready to lay out and draw text.
pub(crate) struct FontSet {
    pub(crate) font_system: FontSystem,
    pub(crate) glyph_cache: SwashCache,
}

impl FontSet {
    fn of(fonts: &FoundFonts) -> Self {
        Self {
            font_system: FontSystem::new_with_locale_and_db_and_fallback(
                fonts.locale.clone(),
                fonts.database.clone(),
                InterFirst::new(),
            ),
            glyph_cache: SwashCache::new(),
        }
    }

    /// The face of `family` (in the database under `file_family`) closest to a
    /// weight and a slant, Inter's when the family is not installed.
    fn chosen_face(&self, family: &str, weight: Weight, is_italic: bool) -> ChosenFace {
        let database = self.font_system.db();
        let name = name_in_database(database, family).unwrap_or(INTER_FILE_FAMILY);
        let closest = database.query(&fontdb::Query {
            families: &[Family::Name(name)],
            weight,
            stretch: fontdb::Stretch::Normal,
            style: if is_italic {
                Style::Italic
            } else {
                Style::Normal
            },
        });
        let chosen_weight = closest
            .and_then(|id| database.face(id))
            .map_or(weight, |face| match weight_axis(database, face.id) {
                Some((lightest, heaviest)) => {
                    Weight((f32::from(weight.0).clamp(lightest, heaviest)) as u16)
                }
                None => face.weight,
            });
        ChosenFace {
            family: name.to_string(),
            weight: chosen_weight,
        }
    }

    /// Whether `family` or Inter has every character of `text`.
    fn can_write(&mut self, family: &str, text: &str) -> bool {
        let faces: Vec<fontdb::ID> = [family, BUNDLED_FONT_FAMILY]
            .into_iter()
            .filter_map(|family| {
                let database = self.font_system.db();
                let name = name_in_database(database, family)?;
                database.query(&fontdb::Query {
                    families: &[Family::Name(name)],
                    ..fontdb::Query::default()
                })
            })
            .collect();
        let fonts: Vec<_> = faces
            .into_iter()
            .filter_map(|id| self.font_system.get_font(id, Weight::NORMAL))
            .collect();
        text.chars()
            .filter(|character| !character.is_whitespace() && !character.is_control())
            .all(|character| {
                fonts
                    .iter()
                    .any(|font| font.as_swash().charmap().map(character) != 0)
            })
    }
}

/// The exact name `family` has in `database`, whatever the letter case it was
/// asked in, and Inter's own name for "Inter".
fn name_in_database<'database>(
    database: &'database fontdb::Database,
    family: &str,
) -> Option<&'database str> {
    let wanted = match bundled_font_named(family) {
        Some(font) => font.family_in_files(),
        None => family.trim(),
    };
    database
        .faces()
        .flat_map(|face| &face.families)
        .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
        .map(|(name, _)| name.as_str())
}

/// The lightest and heaviest weights of a variable font, `None` for a font with
/// one weight.
fn weight_axis(database: &fontdb::Database, id: fontdb::ID) -> Option<(f32, f32)> {
    use skrifa::MetadataProvider;
    database
        .with_face_data(id, |data, index| {
            let font = skrifa::FontRef::from_index(data, index).ok()?;
            let axis = font.axes().get_by_tag(skrifa::Tag::new(b"wght"))?;
            Some((axis.min_value(), axis.max_value()))
        })
        .flatten()
}

/// The fonts of a [`TextRasterizer`](crate::TextRasterizer): the bundled ones,
/// and every font once a text needs one of the system's.
pub(crate) struct Fonts {
    bundled: FontSet,
    every: Option<FontSet>,
}

impl Fonts {
    pub(crate) fn new() -> Self {
        Self {
            bundled: FontSet::of(bundled_font_database()),
            every: None,
        }
    }

    /// The fonts to write `text` in `family` with: the bundled ones when they
    /// are enough, so that a bundled family looks the same everywhere and the
    /// system's fonts are looked for only when they are needed.
    pub(crate) fn font_set_for(&mut self, text: &str, family: &str) -> &mut FontSet {
        if bundled_font_named(family).is_some() && self.bundled.can_write(family, text) {
            &mut self.bundled
        } else {
            self.every.get_or_insert_with(|| FontSet::of(every_font()))
        }
    }
}

impl FontSet {
    /// The face to write in for a style, bold or not, italic or not.
    pub(crate) fn face_for(&self, family: &str, is_bold: bool, is_italic: bool) -> ChosenFace {
        let weight = if is_bold {
            Weight::BOLD
        } else {
            Weight::NORMAL
        };
        self.chosen_face(family, weight, is_italic)
    }

    /// Like [`FontSet::face_for`], for any weight.
    pub(crate) fn face_of_weight(
        &self,
        family: &str,
        weight: Weight,
        is_italic: bool,
    ) -> ChosenFace {
        self.chosen_face(family, weight, is_italic)
    }
}

/// The database `family` is taken from.
fn database_of(family: &str) -> &'static fontdb::Database {
    if bundled_font_named(family).is_some() {
        &bundled_font_database().database
    } else {
        &every_font().database
    }
}

/// Whether a font of this family is available (bundled or installed).
pub(crate) fn has_font_family(family: &str) -> bool {
    name_in_database(database_of(family), family).is_some()
}

/// Which faces `family` has (see [`FontFaceSupport`]). A family that is not
/// installed is drawn in Inter, whose own faces are used: nothing is made then.
pub(crate) fn font_face_support(family: &str) -> FontFaceSupport {
    let database = database_of(family);
    let Some(name) = name_in_database(database, family) else {
        return FontFaceSupport {
            is_installed: false,
            has_bold_face: true,
            has_italic_face: true,
        };
    };
    let faces: Vec<_> = database
        .faces()
        .filter(|face| face.families.iter().any(|(family, _)| family == name))
        .collect();
    FontFaceSupport {
        is_installed: true,
        has_bold_face: faces.iter().any(|face| {
            face.weight.0 >= BOLD_WEIGHT
                || weight_axis(database, face.id)
                    .is_some_and(|(_, heaviest)| heaviest >= f32::from(BOLD_WEIGHT))
        }),
        has_italic_face: faces.iter().any(|face| face.style != fontdb::Style::Normal),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::TextRasterizer;
    use kadr_core::clip::TextStyle;

    /// French, with everything it writes above and around its letters.
    const FRENCH_SAMPLE: &str = "Été à Noël, ça œuvre 0123";
    const FRENCH_LETTERS: &str = "ÀÂÇÉÈÊËÎÏÔÙÛÜŒÆàâçéèêëîïôùûüÿœæ’";

    #[test]
    fn every_bundled_family_is_found_under_its_name() {
        let rasterizer = TextRasterizer::new();
        for font in bundled_fonts() {
            assert!(rasterizer.has_font_family(font.family), "{}", font.family);
            assert!(!font.categories.is_empty(), "{}", font.family);
            let support = rasterizer.font_face_support(font.family);
            assert!(support.is_installed, "{}", font.family);
        }
        assert_eq!(
            bundled_fonts().next().map(|font| font.family),
            Some("Inter")
        );
        assert_eq!(bundled_fonts().count(), 34);
    }

    /// The fonts the glyphs of `text` come from, and whether one is missing.
    fn fonts_writing(text: &str, family: &str, is_bold: bool) -> (Vec<String>, bool) {
        let mut fonts = Fonts::new();
        assert!(
            fonts.bundled.can_write(family, text),
            "{family} and Inter lack a letter of {text}"
        );
        let set = fonts.font_set_for(text, family);
        let face = set.face_for(family, is_bold, false);
        let mut buffer =
            cosmic_text::Buffer::new(&mut set.font_system, cosmic_text::Metrics::new(64.0, 77.0));
        let attributes = cosmic_text::Attrs::new()
            .family(Family::Name(&face.family))
            .weight(face.weight);
        buffer.set_text(text, &attributes, cosmic_text::Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut set.font_system, false);
        let mut families = Vec::new();
        let mut is_missing = false;
        for run in buffer.layout_runs() {
            for glyph in run.glyphs {
                is_missing |= glyph.glyph_id == 0;
                let face = set.font_system.db().face(glyph.font_id).unwrap();
                families.push(face.families[0].0.clone());
            }
        }
        families.dedup();
        (families, is_missing)
    }

    #[test]
    fn every_bundled_family_writes_french_with_its_own_letters() {
        for font in bundled_fonts() {
            for text in [FRENCH_SAMPLE, FRENCH_LETTERS] {
                // Prata has no Ÿ: Kadr writes that one in Inter.
                for is_bold in [false, true] {
                    let (families, is_missing) = fonts_writing(text, font.family, is_bold);
                    assert!(!is_missing, "{} lacks a glyph of {text}", font.family);
                    assert_eq!(families, [font.family_in_files()], "{}", font.family);
                }
            }
        }
    }

    #[test]
    fn a_family_without_a_regular_weight_uses_the_closest_it_has() {
        let fonts = Fonts::new();
        let weight_of = |family, is_bold| fonts.bundled.face_for(family, is_bold, false).weight.0;
        assert_eq!(
            (weight_of("Poppins", false), weight_of("Poppins", true)),
            (600, 700)
        );
        assert_eq!(
            (weight_of("Amatic SC", false), weight_of("Amatic SC", true)),
            (700, 700)
        );
        assert_eq!(
            (weight_of("Anton", false), weight_of("Anton", true)),
            (400, 400)
        );
        assert_eq!(
            (weight_of("oswald", false), weight_of("Oswald", true)),
            (400, 700)
        );
        assert_eq!(
            fonts.bundled.face_for("No Such Font", false, false).family,
            INTER_FILE_FAMILY
        );
    }

    #[test]
    fn bundled_families_differ_from_inter() {
        let mut rasterizer = TextRasterizer::new();
        let mut drawn_in = |family: &str| {
            rasterizer.rasterize(
                "Kadr",
                &TextStyle {
                    font_family: family.to_string(),
                    ..TextStyle::default()
                },
            )
        };
        let inter = drawn_in(BUNDLED_FONT_FAMILY);
        for font in bundled_fonts().skip(1) {
            assert_ne!(drawn_in(font.family), inter, "{}", font.family);
        }
    }

    #[test]
    fn installed_families_leave_out_the_bundled_ones() {
        let installed = installed_font_families();
        for font in bundled_fonts() {
            assert!(!installed.iter().any(|name| name == font.family));
        }
        assert!(installed.is_sorted_by_key(|name| name.to_lowercase()));
    }
}
