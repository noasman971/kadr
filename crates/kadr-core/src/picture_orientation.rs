//! How a file's stored pictures must be turned to be upright.
//!
//! A phone held vertically stores pictures lying on their side and writes "turn
//! by 90° to show" in the file. Kadr turns the pictures as soon as they are
//! decoded: picture sizes, crops and blur regions are always those of the
//! **upright** picture (decision record 0070). This module also turns what
//! projects saved before that rule hold.

use crate::clip::CropInsets;
use crate::effect::PixelRegion;
use crate::media_asset::PictureSize;

/// How to turn a stored picture upright: first exchange its rows and columns if
/// [`is_transposed`](Self::is_transposed), then mirror the result. The eight
/// combinations are the four quarter turns, with or without a mirror.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PictureOrientation {
    /// Rows become columns.
    pub is_transposed: bool,
    /// Left and right are then exchanged.
    pub is_flipped_horizontally: bool,
    /// Top and bottom are then exchanged.
    pub is_flipped_vertically: bool,
}

impl PictureOrientation {
    /// The stored picture is already upright.
    pub const UPRIGHT: Self = Self {
        is_transposed: false,
        is_flipped_horizontally: false,
        is_flipped_vertically: false,
    };
    /// Turned a quarter turn clockwise: a phone held vertically.
    pub const QUARTER_TURN_CLOCKWISE: Self = Self {
        is_transposed: true,
        is_flipped_horizontally: true,
        is_flipped_vertically: false,
    };
    /// Turned a quarter turn counterclockwise: a phone held vertically, upside down.
    pub const QUARTER_TURN_COUNTERCLOCKWISE: Self = Self {
        is_transposed: true,
        is_flipped_horizontally: false,
        is_flipped_vertically: true,
    };
    /// Turned half a turn: a phone held horizontally, the other way round.
    pub const HALF_TURN: Self = Self {
        is_transposed: false,
        is_flipped_horizontally: true,
        is_flipped_vertically: true,
    };

    /// Whether there is nothing to turn.
    pub fn is_upright(self) -> bool {
        self == Self::UPRIGHT
    }

    /// The size of a picture once turned: upright from stored, or stored from upright.
    pub fn turned_size(self, size: PictureSize) -> PictureSize {
        if self.is_transposed {
            PictureSize {
                width_in_pixels: size.height_in_pixels,
                height_in_pixels: size.width_in_pixels,
            }
        } else {
            size
        }
    }

    /// Where a region of the stored picture is on the upright one, of `upright_size`.
    pub fn upright_region(self, stored: PixelRegion, upright_size: PictureSize) -> PixelRegion {
        let mut region = stored;
        if self.is_transposed {
            region = PixelRegion {
                left_in_pixels: stored.top_in_pixels,
                top_in_pixels: stored.left_in_pixels,
                width_in_pixels: stored.height_in_pixels,
                height_in_pixels: stored.width_in_pixels,
            };
        }
        if self.is_flipped_horizontally {
            region.left_in_pixels = upright_size.width_in_pixels as f32
                - region.left_in_pixels
                - region.width_in_pixels;
        }
        if self.is_flipped_vertically {
            region.top_in_pixels = upright_size.height_in_pixels as f32
                - region.top_in_pixels
                - region.height_in_pixels;
        }
        region
    }

    /// The edges of the upright picture that a crop of the stored one removes.
    pub fn upright_crop(self, stored: CropInsets) -> CropInsets {
        let mut crop = stored;
        if self.is_transposed {
            crop = CropInsets {
                left_fraction: stored.top_fraction,
                top_fraction: stored.left_fraction,
                right_fraction: stored.bottom_fraction,
                bottom_fraction: stored.right_fraction,
            };
        }
        if self.is_flipped_horizontally {
            std::mem::swap(&mut crop.left_fraction, &mut crop.right_fraction);
        }
        if self.is_flipped_vertically {
            std::mem::swap(&mut crop.top_fraction, &mut crop.bottom_fraction);
        }
        crop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UPRIGHT_SIZE: PictureSize = PictureSize {
        width_in_pixels: 1080,
        height_in_pixels: 1920,
    };

    fn region(left: f32, top: f32, width: f32, height: f32) -> PixelRegion {
        PixelRegion {
            left_in_pixels: left,
            top_in_pixels: top,
            width_in_pixels: width,
            height_in_pixels: height,
        }
    }

    #[test]
    fn quarter_turns_exchange_width_and_height() {
        let stored = PictureSize {
            width_in_pixels: 1920,
            height_in_pixels: 1080,
        };
        assert_eq!(
            PictureOrientation::QUARTER_TURN_CLOCKWISE.turned_size(stored),
            UPRIGHT_SIZE
        );
        assert_eq!(PictureOrientation::HALF_TURN.turned_size(stored), stored);
        assert_eq!(PictureOrientation::UPRIGHT.turned_size(stored), stored);
    }

    #[test]
    fn regions_follow_the_picture() {
        // The stored picture's bottom-left corner is the upright one's top-left
        // corner after a quarter turn clockwise.
        let bottom_left_of_stored = region(0.0, 980.0, 200.0, 100.0);
        assert_eq!(
            PictureOrientation::QUARTER_TURN_CLOCKWISE
                .upright_region(bottom_left_of_stored, UPRIGHT_SIZE),
            region(0.0, 0.0, 100.0, 200.0)
        );
        // Counterclockwise, the stored top-right corner comes to the top left.
        let top_right_of_stored = region(1720.0, 0.0, 200.0, 100.0);
        assert_eq!(
            PictureOrientation::QUARTER_TURN_COUNTERCLOCKWISE
                .upright_region(top_right_of_stored, UPRIGHT_SIZE),
            region(0.0, 0.0, 100.0, 200.0)
        );
        let anywhere = region(10.0, 20.0, 30.0, 40.0);
        assert_eq!(
            PictureOrientation::UPRIGHT.upright_region(anywhere, UPRIGHT_SIZE),
            anywhere
        );
        assert_eq!(
            PictureOrientation::HALF_TURN.upright_region(anywhere, UPRIGHT_SIZE),
            region(1040.0, 1860.0, 30.0, 40.0)
        );
    }

    #[test]
    fn crops_follow_the_picture() {
        let stored = CropInsets {
            left_fraction: 0.1,
            top_fraction: 0.2,
            right_fraction: 0.3,
            bottom_fraction: 0.4,
        };
        assert_eq!(
            PictureOrientation::QUARTER_TURN_CLOCKWISE.upright_crop(stored),
            CropInsets {
                left_fraction: 0.4,
                top_fraction: 0.1,
                right_fraction: 0.2,
                bottom_fraction: 0.3,
            }
        );
        assert_eq!(
            PictureOrientation::QUARTER_TURN_COUNTERCLOCKWISE.upright_crop(stored),
            CropInsets {
                left_fraction: 0.2,
                top_fraction: 0.3,
                right_fraction: 0.4,
                bottom_fraction: 0.1,
            }
        );
    }
}
