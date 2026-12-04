//! Turning a phone's pictures upright on Android (decision record 0070).
//!
//! Android's `MediaExtractor` reads the rotation of a video track from its MP4
//! header and gives it as the `rotation-degrees` entry: the clockwise turn that
//! shows the stored pictures upright, 0, 90, 180 or 270. The decoder hands the
//! pictures over as they are stored, so the backend turns them itself, like the
//! FFmpeg backend does with its display matrix.
//!
//! The rules are the FFmpeg backend's (`ffmpeg/display_matrix.rs`): only quarter
//! turns of pictures that are not square are applied, since they show in the
//! picture's size and are how a project saved before rotations were applied is
//! recognised. A half turn is left as stored. Android reports no mirror: a
//! mirrored matrix gives no rotation at all, so such a video is read as stored.

use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;

/// A quarter turn, in degrees.
const QUARTER_TURN_IN_DEGREES: i32 = 90;
/// Three quarter turns clockwise: a quarter turn counterclockwise.
const THREE_QUARTER_TURNS_IN_DEGREES: i32 = 270;
/// A full turn, in degrees.
const FULL_TURN_IN_DEGREES: i32 = 360;

/// How the pictures of a track, of `stored_size`, must be turned to be upright,
/// from its `rotation-degrees` entry (`None` when the track has none).
pub(crate) fn picture_orientation_for(
    rotation_in_degrees: Option<i32>,
    stored_size: PictureSize,
) -> PictureOrientation {
    let is_square = stored_size.width_in_pixels == stored_size.height_in_pixels;
    if is_square {
        return PictureOrientation::UPRIGHT;
    }
    match rotation_in_degrees.map(|degrees| degrees.rem_euclid(FULL_TURN_IN_DEGREES)) {
        Some(QUARTER_TURN_IN_DEGREES) => PictureOrientation::QUARTER_TURN_CLOCKWISE,
        Some(THREE_QUARTER_TURNS_IN_DEGREES) => PictureOrientation::QUARTER_TURN_COUNTERCLOCKWISE,
        _ => PictureOrientation::UPRIGHT,
    }
}

/// The orientation to read pictures with, for a project that describes them as
/// `described_size`: as stored when that is their stored size (a project saved
/// before rotations were applied), otherwise upright (see
/// [`MediaBackend::open_video_source_as_described`](crate::MediaBackend::open_video_source_as_described)).
pub(crate) fn orientation_for_described_size(
    upright_orientation: PictureOrientation,
    stored_size: PictureSize,
    described_size: Option<PictureSize>,
) -> PictureOrientation {
    if described_size == Some(stored_size) {
        PictureOrientation::UPRIGHT
    } else {
        upright_orientation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LANDSCAPE: PictureSize = PictureSize {
        width_in_pixels: 1920,
        height_in_pixels: 1080,
    };
    const SQUARE: PictureSize = PictureSize {
        width_in_pixels: 720,
        height_in_pixels: 720,
    };

    #[test]
    fn quarter_turns_are_applied() {
        assert_eq!(
            picture_orientation_for(Some(90), LANDSCAPE),
            PictureOrientation::QUARTER_TURN_CLOCKWISE
        );
        assert_eq!(
            picture_orientation_for(Some(270), LANDSCAPE),
            PictureOrientation::QUARTER_TURN_COUNTERCLOCKWISE
        );
        assert_eq!(
            picture_orientation_for(Some(-90), LANDSCAPE),
            PictureOrientation::QUARTER_TURN_COUNTERCLOCKWISE
        );
        assert_eq!(
            picture_orientation_for(Some(450), LANDSCAPE),
            PictureOrientation::QUARTER_TURN_CLOCKWISE
        );
    }

    #[test]
    fn half_turns_square_pictures_and_odd_angles_are_left_as_stored() {
        for (rotation, size) in [
            (None, LANDSCAPE),
            (Some(0), LANDSCAPE),
            (Some(180), LANDSCAPE),
            (Some(45), LANDSCAPE),
            (Some(90), SQUARE),
            (Some(270), SQUARE),
        ] {
            assert_eq!(
                picture_orientation_for(rotation, size),
                PictureOrientation::UPRIGHT,
                "{rotation:?} on {size:?}"
            );
        }
    }

    #[test]
    fn a_project_describing_the_stored_size_gets_pictures_as_stored() {
        let turned = PictureOrientation::QUARTER_TURN_CLOCKWISE;
        let upright_size = turned.turned_size(LANDSCAPE);

        assert_eq!(
            orientation_for_described_size(turned, LANDSCAPE, Some(LANDSCAPE)),
            PictureOrientation::UPRIGHT
        );
        for described_size in [Some(upright_size), None] {
            assert_eq!(
                orientation_for_described_size(turned, LANDSCAPE, described_size),
                turned
            );
        }
    }
}
