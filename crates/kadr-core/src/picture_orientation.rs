//! How a file's stored pictures must be turned to be upright.
//!
//! A phone held vertically stores pictures lying on their side and writes "turn
//! by 90° to show" in the file. Kadr turns the pictures as soon as they are
//! decoded: picture sizes, crops and blur regions are always those of the
//! **upright** picture (decision record 0070). This module also turns what
//! projects saved before that rule hold.

use crate::clip::CropInsets;
use crate::effect::{CameraPathSample, PixelRegion, Stabilization};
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

    /// How to turn an upright picture back as it is stored: the same steps undone, the
    /// last one first. Mirroring then exchanging rows and columns is exchanging them
    /// first, then mirroring the other way.
    pub fn undone(self) -> Self {
        if self.is_transposed {
            Self {
                is_transposed: true,
                is_flipped_horizontally: self.is_flipped_vertically,
                is_flipped_vertically: self.is_flipped_horizontally,
            }
        } else {
            self
        }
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

    /// Whether turning the picture upright also mirrors it: a transposition and
    /// each flip exchange the picture's sides, so an odd number of them mirrors
    /// it, and a clockwise turn of the stored picture is counterclockwise on the
    /// upright one.
    pub fn mirrors(self) -> bool {
        self.is_transposed ^ self.is_flipped_horizontally ^ self.is_flipped_vertically
    }

    /// The same motion of the camera seen on the upright picture: the content's
    /// shift is turned like the picture (rows and columns exchanged, then each
    /// flipped axis reversed), its turn is reversed if the picture is mirrored,
    /// and its size change stays.
    pub fn upright_camera_sample(self, stored: CameraPathSample) -> CameraPathSample {
        let (mut shift_x, mut shift_y) = (stored.shift_x_in_pixels, stored.shift_y_in_pixels);
        if self.is_transposed {
            std::mem::swap(&mut shift_x, &mut shift_y);
        }
        if self.is_flipped_horizontally {
            shift_x = -shift_x;
        }
        if self.is_flipped_vertically {
            shift_y = -shift_y;
        }
        CameraPathSample {
            shift_x_in_pixels: shift_x,
            shift_y_in_pixels: shift_y,
            rotation_in_degrees: if self.mirrors() {
                -stored.rotation_in_degrees
            } else {
                stored.rotation_in_degrees
            },
            ..stored
        }
    }

    /// A stabilisation measured on the stored pictures, for the upright ones: its
    /// analysed size and every sample of its camera path turned.
    ///
    /// The smoothing and the enlargement stay: the enlargement that hides the
    /// moving edges of a picture is the same once the picture and its motion are
    /// turned together.
    pub fn upright_stabilization(self, stored: &Stabilization) -> Stabilization {
        Stabilization {
            smoothing_in_seconds: stored.smoothing_in_seconds,
            zoom_factor: stored.zoom_factor,
            analysed_picture_size: self.turned_size(stored.analysed_picture_size),
            camera_path: stored
                .camera_path
                .iter()
                .map(|&sample| self.upright_camera_sample(sample))
                .collect(),
        }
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
    fn a_turn_undone_gives_the_stored_picture_back() {
        let (stored_size, upright_size) = (
            PictureSize {
                width_in_pixels: 1920,
                height_in_pixels: 1080,
            },
            UPRIGHT_SIZE,
        );
        let stored = region(100.0, 20.0, 30.0, 400.0);
        for flags in 0..4 {
            let orientation = PictureOrientation {
                is_transposed: true,
                is_flipped_horizontally: flags & 1 == 1,
                is_flipped_vertically: flags & 2 == 2,
            };
            let upright = orientation.upright_region(stored, upright_size);
            assert_eq!(
                orientation.undone().upright_region(upright, stored_size),
                stored
            );
        }
        assert_eq!(
            PictureOrientation::QUARTER_TURN_CLOCKWISE.undone(),
            PictureOrientation::QUARTER_TURN_COUNTERCLOCKWISE
        );
        assert_eq!(
            PictureOrientation::HALF_TURN.undone(),
            PictureOrientation::HALF_TURN
        );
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

    fn camera_sample(shift: (f32, f32), rotation_in_degrees: f32) -> CameraPathSample {
        CameraPathSample {
            source_time: crate::time::Timestamp::from_milliseconds(500),
            shift_x_in_pixels: shift.0,
            shift_y_in_pixels: shift.1,
            rotation_in_degrees,
            scale_factor: 1.01,
            motion_was_measured: true,
        }
    }

    #[test]
    fn camera_motions_turn_with_the_picture() {
        let stored = camera_sample((3.0, 1.0), 0.5);
        // Turned clockwise, the stored picture's right is the upright one's
        // bottom, and its bottom is the left. A turn stays a turn.
        assert_eq!(
            PictureOrientation::QUARTER_TURN_CLOCKWISE.upright_camera_sample(stored),
            camera_sample((-1.0, 3.0), 0.5)
        );
        assert_eq!(
            PictureOrientation::QUARTER_TURN_COUNTERCLOCKWISE.upright_camera_sample(stored),
            camera_sample((1.0, -3.0), 0.5)
        );
        assert_eq!(
            PictureOrientation::HALF_TURN.upright_camera_sample(stored),
            camera_sample((-3.0, -1.0), 0.5)
        );
        assert_eq!(
            PictureOrientation::UPRIGHT.upright_camera_sample(stored),
            stored
        );
    }

    /// Every orientation, mirrors included: the content's point `u` of the
    /// path's first frame, at `C + scale · R(rotation) · (u − C) + shift` in a
    /// later frame, is there on the upright pictures too, with the turned motion.
    #[test]
    fn camera_motions_move_the_same_content_on_the_upright_picture() {
        let stored_size = PictureSize {
            width_in_pixels: 1920,
            height_in_pixels: 1080,
        };
        let stored = camera_sample((7.0, -4.0), 2.0);
        let moved = |sample: CameraPathSample, size: PictureSize, (x, y): (f32, f32)| {
            let (center_x, center_y) = (
                size.width_in_pixels as f32 / 2.0,
                size.height_in_pixels as f32 / 2.0,
            );
            let (sine, cosine) = sample.rotation_in_degrees.to_radians().sin_cos();
            let (from_x, from_y) = (x - center_x, y - center_y);
            (
                center_x
                    + sample.scale_factor * (cosine * from_x - sine * from_y)
                    + sample.shift_x_in_pixels,
                center_y
                    + sample.scale_factor * (sine * from_x + cosine * from_y)
                    + sample.shift_y_in_pixels,
            )
        };
        for bits in 0..8 {
            let orientation = PictureOrientation {
                is_transposed: bits & 1 != 0,
                is_flipped_horizontally: bits & 2 != 0,
                is_flipped_vertically: bits & 4 != 0,
            };
            let upright_size = orientation.turned_size(stored_size);
            let upright_point = |(x, y): (f32, f32)| {
                let point = orientation.upright_region(region(x, y, 0.0, 0.0), upright_size);
                (point.left_in_pixels, point.top_in_pixels)
            };
            let upright_sample = orientation.upright_camera_sample(stored);
            for content_point in [(100.0, 200.0), (1500.0, 900.0), (960.0, 540.0)] {
                let expected = upright_point(moved(stored, stored_size, content_point));
                let found = moved(upright_sample, upright_size, upright_point(content_point));
                assert!(
                    (expected.0 - found.0).abs() < 1e-2 && (expected.1 - found.1).abs() < 1e-2,
                    "{orientation:?}: {expected:?} != {found:?}"
                );
            }
        }
    }
}
