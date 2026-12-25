//! Reading the rotation a file asks for: its *display matrix*.
//!
//! Phones store pictures as their sensor gives them and write in the file how to
//! turn them to be upright. FFmpeg gives it as nine 32-bit numbers in row order,
//! `a b u / c d v / x y w`; the point (x, y) of the stored picture, y downwards,
//! is shown at (a·x + c·y, b·x + d·y), moved back inside the frame.

use ffmpeg_next as ffmpeg;
use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;

/// Bytes of a display matrix: nine 32-bit numbers.
const MATRIX_LENGTH_IN_BYTES: usize = 36;
/// How far from an exact quarter turn a matrix may be (sine of the angle).
const LARGEST_OFF_AXIS_RATIO: f64 = 0.02;

/// How the stream's pictures, of `stored_size`, must be turned to be upright.
pub(crate) fn picture_orientation_of(
    stream: &ffmpeg::format::stream::Stream<'_>,
    stored_size: PictureSize,
) -> PictureOrientation {
    applied_orientation(asked_orientation_of(stream), stored_size)
}

/// How pictures of `stored_size` whose file asks for `asked` are turned.
///
/// Only turns that show in the size are applied: quarter turns, mirrored or not,
/// of pictures that are not square. They are how a project saved before
/// rotations were applied is recognised and its blurs corrected. A half turn would
/// silently move the old blurs of such a project off the faces they hide, so it is
/// left as it is stored, as before (decision record 0070).
pub(crate) fn applied_orientation(
    asked: PictureOrientation,
    stored_size: PictureSize,
) -> PictureOrientation {
    if asked.is_transposed && stored_size.width_in_pixels != stored_size.height_in_pixels {
        asked
    } else {
        PictureOrientation::UPRIGHT
    }
}

/// The orientation the stream's display matrix asks for.
pub(crate) fn asked_orientation_of(
    stream: &ffmpeg::format::stream::Stream<'_>,
) -> PictureOrientation {
    stream
        .side_data()
        .find(|side_data| side_data.kind() == ffmpeg::codec::packet::side_data::Type::DisplayMatrix)
        .and_then(|side_data| orientation_from_matrix_bytes(side_data.data()))
        .unwrap_or(PictureOrientation::UPRIGHT)
}

/// The orientation a display matrix asks for. `None` when it is not a whole
/// number of quarter turns, with or without a mirror: such a picture is shown as
/// it is stored.
pub(super) fn orientation_from_matrix_bytes(bytes: &[u8]) -> Option<PictureOrientation> {
    if bytes.len() < MATRIX_LENGTH_IN_BYTES {
        return None;
    }
    let (numbers, _) = bytes.as_chunks::<4>();
    let number_at = |index: usize| f64::from(i32::from_ne_bytes(numbers[index]));
    let (a, b, c, d) = (number_at(0), number_at(1), number_at(3), number_at(4));
    let along_axes = a.abs().min(d.abs());
    let across_axes = b.abs().min(c.abs());
    let is_small = |first: f64, second: f64, reference: f64| {
        first.abs().max(second.abs()) <= reference * LARGEST_OFF_AXIS_RATIO
    };
    if along_axes > 0.0 && is_small(b, c, along_axes) {
        Some(PictureOrientation {
            is_transposed: false,
            is_flipped_horizontally: a < 0.0,
            is_flipped_vertically: d < 0.0,
        })
    } else if across_axes > 0.0 && is_small(a, d, across_axes) {
        Some(PictureOrientation {
            is_transposed: true,
            is_flipped_horizontally: c < 0.0,
            is_flipped_vertically: b < 0.0,
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: i32 = 1 << 16;

    fn orientation(a: i32, b: i32, c: i32, d: i32) -> Option<PictureOrientation> {
        let bytes: Vec<u8> = [a, b, 0, c, d, 0, 0, 0, 1 << 30]
            .into_iter()
            .flat_map(i32::to_ne_bytes)
            .collect();
        orientation_from_matrix_bytes(&bytes)
    }

    #[test]
    fn quarter_turns_are_recognised() {
        assert_eq!(
            orientation(ONE, 0, 0, ONE),
            Some(PictureOrientation::UPRIGHT)
        );
        // What iPhones and Android phones write for a video filmed vertically.
        assert_eq!(
            orientation(0, ONE, -ONE, 0),
            Some(PictureOrientation::QUARTER_TURN_CLOCKWISE)
        );
        assert_eq!(
            orientation(0, -ONE, ONE, 0),
            Some(PictureOrientation::QUARTER_TURN_COUNTERCLOCKWISE)
        );
        assert_eq!(
            orientation(-ONE, 0, 0, -ONE),
            Some(PictureOrientation::HALF_TURN)
        );
    }

    #[test]
    fn mirrors_are_recognised() {
        assert_eq!(
            orientation(-ONE, 0, 0, ONE),
            Some(PictureOrientation {
                is_transposed: false,
                is_flipped_horizontally: true,
                is_flipped_vertically: false,
            })
        );
    }

    #[test]
    fn slanted_empty_and_short_matrices_are_ignored() {
        assert_eq!(orientation(ONE, ONE, -ONE, ONE), None);
        assert_eq!(orientation(0, 0, 0, 0), None);
        assert_eq!(orientation_from_matrix_bytes(&[0; 8]), None);
        // A rounding error is not a slant.
        assert_eq!(
            orientation(3, ONE, -ONE, -3),
            Some(PictureOrientation::QUARTER_TURN_CLOCKWISE)
        );
    }
}
