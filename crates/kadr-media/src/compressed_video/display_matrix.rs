//! The matrix a video track's header holds to say how its stored pictures are turned to be
//! upright (ISO/IEC 14496-12, `tkhd`).

use kadr_core::picture_orientation::PictureOrientation;

/// One, and one for the last number, as the matrix writes them.
const MATRIX_ONE: i32 = 1 << 16;
const MATRIX_LAST_ONE: i32 = 1 << 30;

/// The matrix that asks a player to turn pictures by `orientation`.
pub fn display_matrix_of(orientation: PictureOrientation) -> [i32; 9] {
    let direction = |is_flipped: bool| if is_flipped { -MATRIX_ONE } else { MATRIX_ONE };
    let horizontal = direction(orientation.is_flipped_horizontally);
    let vertical = direction(orientation.is_flipped_vertically);
    if orientation.is_transposed {
        [0, vertical, 0, horizontal, 0, 0, 0, 0, MATRIX_LAST_ONE]
    } else {
        [horizontal, 0, 0, 0, vertical, 0, 0, 0, MATRIX_LAST_ONE]
    }
}
