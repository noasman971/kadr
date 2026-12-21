//! What the computer's fonts offer a title: whether a family is installed, and
//! whether its bold and italic are the font's own faces or made by Kadr
//! (thickened or slanted letters), for interfaces and Claude to say which; and
//! how large a title's picture is, for interfaces drawing its box on the
//! preview.

use std::sync::{Mutex, OnceLock, PoisonError};

use kadr_core::clip::TextStyle;
use kadr_core::media_asset::PictureSize;
pub use kadr_render::FontFaceSupport;
use kadr_render::TextRasterizer;

/// One font list for the whole program: reading the computer's fonts takes a
/// moment, so it is done once, on the first question.
static FONT_CHECKER: OnceLock<Mutex<TextRasterizer>> = OnceLock::new();

/// The last title measured, and its picture's size: a finger moving a title
/// asks for the same one again and again.
static LAST_TITLE_MEASURED: Mutex<Option<(String, TextStyle, PictureSize)>> = Mutex::new(None);

/// Which faces `family` has. Fonts installed after the first question are
/// not seen until the program restarts.
pub fn font_face_support(family: &str) -> FontFaceSupport {
    let checker = FONT_CHECKER.get_or_init(|| Mutex::new(TextRasterizer::new()));
    let mut rasterizer = checker.lock().unwrap_or_else(PoisonError::into_inner);
    rasterizer.font_face_support(family)
}

/// The size of the picture the renderer draws for a title of `text` in
/// `style`: the words, their effects and a small margin, before the clip's
/// own scale (one picture pixel per canvas pixel).
pub fn title_picture_size(text: &str, style: &TextStyle) -> PictureSize {
    let mut last = LAST_TITLE_MEASURED
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some((last_text, last_style, size)) = last.as_ref()
        && last_text == text
        && last_style == style
    {
        return *size;
    }
    let checker = FONT_CHECKER.get_or_init(|| Mutex::new(TextRasterizer::new()));
    let picture = checker
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .rasterize(text, style);
    let size = PictureSize {
        width_in_pixels: picture.width(),
        height_in_pixels: picture.height(),
    };
    *last = Some((text.to_string(), style.clone(), size));
    size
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
