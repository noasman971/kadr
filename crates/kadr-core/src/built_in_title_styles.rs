//! The title looks Kadr ships (decision records 0091 and 0155), in the order
//! they are offered. They use fonts Kadr brings with it, so they look the same
//! on every computer and phone.
//!
//! Each look is written for letters 100 pixels tall: its lengths read as
//! hundredths of the font size.

use crate::clip::TextStyle;
use crate::color::Color;
use crate::text_style::TitleStylePreset;

/// The font size the built-in looks are written for.
const WRITTEN_FOR_FONT_SIZE_IN_PIXELS: f32 = 100.0;

/// Nearly black: softer than black on a video, and as readable.
const INK: Color = Color::from_rgb(17, 17, 17);
/// A warm white, for the elegant looks.
const CREAM: Color = Color::from_rgb(255, 243, 220);

/// Black that lets the picture through.
const fn see_through_black(alpha: u8) -> Color {
    Color {
        alpha,
        ..Color::BLACK
    }
}

/// The looks Kadr ships: name, then what it looks like.
pub fn built_in_title_style_presets() -> Vec<TitleStylePreset> {
    let letters =
        |family, color| TextStyle::written_in(family, color, WRITTEN_FOR_FONT_SIZE_IN_PIXELS);
    let white = Color::WHITE;
    [
        (
            "soft_shadow",
            letters("Inter", white).with_shadow(see_through_black(140), (0.0, 4.0), 12.0),
        ),
        (
            "bold_outline",
            letters("Inter", white)
                .in_bold()
                .with_outline(Color::BLACK, 7.0),
        ),
        (
            "caption_box",
            letters("Inter", white).with_background(see_through_black(179), 22.0, 14.0),
        ),
        (
            "highlight",
            letters("Inter", INK).in_bold().with_background(
                Color::from_rgb(255, 212, 0),
                16.0,
                10.0,
            ),
        ),
        (
            "neon",
            letters("Inter", Color::from_rgb(242, 254, 255))
                .in_bold()
                .with_glow(Color::from_rgb(0, 217, 255), 28.0, 0.85),
        ),
        (
            "cinematic",
            letters("Inter", white)
                .in_uppercase()
                .with_letter_spacing(24.0)
                .with_shadow(see_through_black(153), (0.0, 2.0), 14.0),
        ),
        (
            "pop",
            letters("Inter", Color::from_rgb(255, 225, 77))
                .in_bold()
                .with_outline(Color::from_rgb(26, 26, 26), 5.0)
                .with_shadow(Color::from_rgb(26, 26, 26), (7.0, 7.0), 0.0),
        ),
        (
            "sticker",
            letters("Titan One", Color::from_rgb(255, 75, 62))
                .with_outline(white, 11.0)
                .with_shadow(see_through_black(110), (0.0, 7.0), 12.0),
        ),
        (
            "comic",
            letters("Bangers", Color::from_rgb(255, 225, 77))
                .with_letter_spacing(3.0)
                .with_outline(INK, 8.0)
                .with_shadow(Color::from_rgb(229, 55, 43), (8.0, 9.0), 0.0),
        ),
        (
            "breaking",
            letters("Anton", white)
                .in_uppercase()
                .with_letter_spacing(1.5)
                .with_background(Color::from_rgb(215, 38, 30), 28.0, 0.0),
        ),
        (
            "hollow",
            letters(
                "Archivo Black",
                Color {
                    alpha: 0,
                    ..Color::WHITE
                },
            )
            .in_uppercase()
            .with_letter_spacing(4.0)
            .with_outline(white, 3.5),
        ),
        (
            "riso_print",
            letters("Bowlby One", Color::from_rgb(255, 92, 92)).with_shadow(
                Color::from_rgb(38, 84, 255),
                (7.0, 6.0),
                0.0,
            ),
        ),
        (
            "marker",
            letters("Permanent Marker", white).with_shadow(see_through_black(150), (3.0, 4.0), 6.0),
        ),
        (
            "pill",
            letters("Poppins", INK).with_background(white, 38.0, 100.0),
        ),
        (
            "neon_sign",
            letters("Monoton", Color::from_rgb(255, 233, 243)).with_glow(
                Color::from_rgb(255, 46, 136),
                26.0,
                0.95,
            ),
        ),
        (
            "neon_script",
            letters("Pacifico", Color::from_rgb(255, 246, 232)).with_glow(
                Color::from_rgb(255, 118, 26),
                26.0,
                0.9,
            ),
        ),
        (
            "diner",
            letters("Lobster", CREAM)
                .with_outline(Color::from_rgb(187, 38, 30), 7.0)
                .with_shadow(Color::from_rgb(74, 14, 10), (6.0, 8.0), 0.0),
        ),
        (
            "western",
            letters("Alfa Slab One", Color::from_rgb(246, 196, 83))
                .in_uppercase()
                .with_letter_spacing(3.0)
                .with_outline(Color::from_rgb(84, 38, 12), 6.0),
        ),
        (
            "terminal",
            letters("VT323", Color::from_rgb(136, 255, 122)).with_glow(
                Color::from_rgb(38, 200, 70),
                16.0,
                0.6,
            ),
        ),
        (
            "typewriter",
            letters("Special Elite", Color::from_rgb(28, 26, 23)).with_background(
                Color::from_rgb(244, 236, 216),
                32.0,
                3.0,
            ),
        ),
        (
            "editorial",
            letters("DM Serif Display", CREAM).in_italics().with_shadow(
                see_through_black(90),
                (0.0, 2.0),
                16.0,
            ),
        ),
        (
            "gold",
            letters("Cinzel", Color::from_rgb(243, 210, 122))
                .in_bold()
                .in_uppercase()
                .with_letter_spacing(8.0)
                .with_shadow(Color::from_rgb(52, 36, 6), (0.0, 3.0), 5.0),
        ),
        (
            "signature",
            letters("Great Vibes", CREAM).with_shadow(see_through_black(120), (0.0, 3.0), 10.0),
        ),
    ]
    .into_iter()
    .map(|(name, style)| TitleStylePreset {
        name: name.to_string(),
        style,
        animations: None,
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validation::find_title_style_problem;

    #[test]
    fn every_look_is_one_a_title_may_have_at_any_size() {
        for preset in built_in_title_style_presets() {
            for size in [24.0, 100.0, 400.0] {
                let title = TextStyle {
                    font_size_in_pixels: size,
                    ..TextStyle::default()
                };
                let styled = preset.applied_to(&title);
                assert_eq!(find_title_style_problem(&styled), None, "{}", preset.name);
            }
        }
    }
}
