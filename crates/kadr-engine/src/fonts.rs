//! What the computer's fonts offer a title: whether a family is installed, and
//! whether its bold and italic are the font's own faces or made by Kadr
//! (thickened or slanted letters), for interfaces and Claude to say which.

use std::sync::{Mutex, OnceLock, PoisonError};

pub use kadr_render::FontFaceSupport;
use kadr_render::TextRasterizer;

/// One font list for the whole program: reading the computer's fonts takes a
/// moment, so it is done once, on the first question.
static FONT_CHECKER: OnceLock<Mutex<TextRasterizer>> = OnceLock::new();

/// Which faces `family` has. Fonts installed after the first question are
/// not seen until the program restarts.
pub fn font_face_support(family: &str) -> FontFaceSupport {
    let checker = FONT_CHECKER.get_or_init(|| Mutex::new(TextRasterizer::new()));
    let mut rasterizer = checker.lock().unwrap_or_else(PoisonError::into_inner);
    rasterizer.font_face_support(family)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_font_has_a_real_bold_and_a_made_italic() {
        let inter = font_face_support("Inter");
        assert!(inter.is_installed);
        assert!(inter.has_bold_face, "Inter's weight axis reaches bold");
        assert!(
            !inter.has_italic_face,
            "only Inter's upright font is bundled"
        );
        assert!(!font_face_support("No Such Font Family 1234").is_installed);
    }
}
