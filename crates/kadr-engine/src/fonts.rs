//! What the fonts offer a title: the ones Kadr brings with it, the computer's
//! or phone's own, whether a family's bold and italic are its own faces or made
//! by Kadr (thickened or slanted letters), for interfaces and Claude to say
//! which; and how large a title is, for interfaces drawing its box on the
//! preview.

use std::sync::{Mutex, OnceLock, PoisonError};

use kadr_core::clip::TextStyle;
use kadr_core::media_asset::PictureSize;
use kadr_render::TextRasterizer;
pub use kadr_render::{
    BUNDLED_FONT_FAMILY, BundledFont, FontCategory, FontFaceSupport, bundled_fonts,
    installed_font_families,
};

/// Lends the one rasteriser that measures titles and draws the tiles of an
/// interface, for the whole program: it keeps the last texts laid out, and a
/// finger moving a title, or a list of moving tiles, asks for the same ones
/// again and again.
pub(crate) fn with_shared_rasterizer<Answer>(
    question: impl FnOnce(&mut TextRasterizer) -> Answer,
) -> Answer {
    static SHARED: OnceLock<Mutex<TextRasterizer>> = OnceLock::new();
    let shared = SHARED.get_or_init(|| Mutex::new(TextRasterizer::new()));
    question(&mut shared.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Which faces `family` has. The first question about a family Kadr does not
/// bring looks for the system's fonts, which takes a moment; fonts installed
/// after that are not seen until the program restarts.
pub fn font_face_support(family: &str) -> FontFaceSupport {
    with_shared_rasterizer(|rasterizer| rasterizer.font_face_support(family))
}

/// The size of the picture the renderer draws for a title of `text` in
/// `style`: the words, their effects and a small margin, before the clip's
/// own scale (one picture pixel per canvas pixel).
pub fn title_picture_size(text: &str, style: &TextStyle) -> PictureSize {
    let (width_in_pixels, height_in_pixels) =
        with_shared_rasterizer(|rasterizer| rasterizer.picture_size(text, style));
    PictureSize {
        width_in_pixels,
        height_in_pixels,
    }
}

/// How wide the widest line of a title is, in canvas pixels, without the
/// effects around it.
pub fn width_of_title_lines(text: &str, style: &TextStyle) -> f32 {
    with_shared_rasterizer(|rasterizer| rasterizer.size_of_lines(text, style)).0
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

    #[test]
    fn a_title_is_measured_as_it_is_drawn() {
        let style = TextStyle::default();
        let size = title_picture_size("Lisbonne", &style);
        let picture = TextRasterizer::new().rasterize("Lisbonne", &style);
        assert_eq!(
            (size.width_in_pixels, size.height_in_pixels),
            picture.dimensions()
        );
        let width = width_of_title_lines("Lisbonne", &style);
        assert!(width > 200.0 && width < size.width_in_pixels as f32);
    }
}
