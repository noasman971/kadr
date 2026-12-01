//! Turning decoded pictures upright (decision record 0070), plane by plane.
//!
//! Every pixel value is copied, never mixed with its neighbours: turning a
//! picture loses nothing, in YUV as in RGBA.

use image::RgbaImage;
use kadr_core::picture_orientation::PictureOrientation;
use rayon::prelude::*;

use crate::video_frame::{VideoFrame, YuvPicture};

/// Side of the square blocks a plane is turned by. Reading a whole column for
/// each row would jump a full row ahead at every pixel and miss the processor's
/// cache; a block's rows all stay in it.
const BLOCK_SIDE: usize = 32;

/// A plane of samples to read: rows of `width` samples, `stride` bytes apart.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SourcePlane<'bytes> {
    /// The bytes of the rows.
    pub bytes: &'bytes [u8],
    /// Distance between the starts of two rows, in bytes.
    pub stride: usize,
    /// Samples per row.
    pub width: usize,
    /// Number of rows.
    pub height: usize,
}

/// Writes `source`, turned by `orientation`, into `target`, whose rows are
/// `target_stride` bytes apart. Samples are `BYTES` bytes each.
///
/// `target` must hold the rows of the turned plane; its blocks of rows are
/// written in parallel.
pub(crate) fn turn_plane<const BYTES: usize>(
    source: SourcePlane<'_>,
    orientation: PictureOrientation,
    target: &mut [u8],
    target_stride: usize,
) {
    let (target_width, target_height) = if orientation.is_transposed {
        (source.height, source.width)
    } else {
        (source.width, source.height)
    };
    target
        .par_chunks_mut((target_stride * BLOCK_SIDE).max(1))
        .enumerate()
        .for_each(|(block_index, rows)| {
            let first_row = block_index * BLOCK_SIDE;
            let row_count = BLOCK_SIDE.min(target_height.saturating_sub(first_row));
            for first_column in (0..target_width).step_by(BLOCK_SIDE) {
                let last_column = (first_column + BLOCK_SIDE).min(target_width);
                for row_in_block in 0..row_count {
                    let row = mirrored(
                        first_row + row_in_block,
                        target_height,
                        orientation.is_flipped_vertically,
                    );
                    let target_row = &mut rows[row_in_block * target_stride..];
                    for target_column in first_column..last_column {
                        let column = mirrored(
                            target_column,
                            target_width,
                            orientation.is_flipped_horizontally,
                        );
                        let (source_column, source_row) = if orientation.is_transposed {
                            (row, column)
                        } else {
                            (column, row)
                        };
                        let from = source_row * source.stride + source_column * BYTES;
                        let to = target_column * BYTES;
                        target_row[to..to + BYTES]
                            .copy_from_slice(&source.bytes[from..from + BYTES]);
                    }
                }
            }
        });
}

/// `index`, counted from the other end of `length` when `is_mirrored`.
fn mirrored(index: usize, length: usize, is_mirrored: bool) -> usize {
    if is_mirrored {
        length - 1 - index
    } else {
        index
    }
}

/// `source` turned by `orientation`, in tightly packed rows.
fn turned_plane<const BYTES: usize>(
    bytes: &[u8],
    width: u32,
    height: u32,
    orientation: PictureOrientation,
) -> Vec<u8> {
    let (width, height) = (width as usize, height as usize);
    let turned_width = if orientation.is_transposed {
        height
    } else {
        width
    };
    let mut turned = vec![0; width * height * BYTES];
    turn_plane::<BYTES>(
        SourcePlane {
            bytes,
            stride: width * BYTES,
            width,
            height,
        },
        orientation,
        &mut turned,
        turned_width * BYTES,
    );
    turned
}

/// `frame`, turned by `orientation`. An upright frame is returned as it is.
pub(crate) fn turned_upright(frame: VideoFrame, orientation: PictureOrientation) -> VideoFrame {
    if orientation.is_upright() {
        return frame;
    }
    match frame {
        VideoFrame::Yuv420(picture) => match turned_yuv_picture(&picture, orientation) {
            Some(turned) => VideoFrame::Yuv420(turned),
            None => VideoFrame::Yuv420(picture),
        },
        VideoFrame::Rgba(image) => match turned_rgba_image(&image, orientation) {
            Some(turned) => VideoFrame::Rgba(turned),
            None => VideoFrame::Rgba(image),
        },
    }
}

/// `None` never happens: the turned planes have the sizes the turned picture needs.
fn turned_yuv_picture(picture: &YuvPicture, orientation: PictureOrientation) -> Option<YuvPicture> {
    let (width, height) = (picture.width(), picture.height());
    let (chroma_width, chroma_height) = (
        YuvPicture::chroma_width(width),
        YuvPicture::chroma_height(height),
    );
    let (turned_width, turned_height) = turned_sides(width, height, orientation);
    let turned_chroma =
        |plane: &[u8]| turned_plane::<1>(plane, chroma_width, chroma_height, orientation);
    YuvPicture::from_planes(
        turned_width,
        turned_height,
        turned_plane::<1>(picture.y_plane(), width, height, orientation),
        turned_chroma(picture.u_plane()),
        turned_chroma(picture.v_plane()),
        picture.color_space(),
    )
    .ok()
}

/// `None` never happens: the turned pixels have the size the turned image needs.
fn turned_rgba_image(image: &RgbaImage, orientation: PictureOrientation) -> Option<RgbaImage> {
    let (width, height) = image.dimensions();
    let (turned_width, turned_height) = turned_sides(width, height, orientation);
    RgbaImage::from_raw(
        turned_width,
        turned_height,
        turned_plane::<4>(image.as_raw(), width, height, orientation),
    )
}

fn turned_sides(width: u32, height: u32, orientation: PictureOrientation) -> (u32, u32) {
    if orientation.is_transposed {
        (height, width)
    } else {
        (width, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_frame::YuvColorSpace;

    /// A 3 × 2 plane: rows `1 2 3` and `4 5 6`.
    const PLANE: [u8; 6] = [1, 2, 3, 4, 5, 6];

    fn turned(orientation: PictureOrientation) -> Vec<u8> {
        turned_plane::<1>(&PLANE, 3, 2, orientation)
    }

    #[test]
    fn planes_turn_and_mirror() {
        assert_eq!(turned(PictureOrientation::UPRIGHT), PLANE);
        assert_eq!(
            turned(PictureOrientation::QUARTER_TURN_CLOCKWISE),
            [4, 1, 5, 2, 6, 3]
        );
        assert_eq!(
            turned(PictureOrientation::QUARTER_TURN_COUNTERCLOCKWISE),
            [3, 6, 2, 5, 1, 4]
        );
        assert_eq!(turned(PictureOrientation::HALF_TURN), [6, 5, 4, 3, 2, 1]);
        assert_eq!(
            turned(PictureOrientation {
                is_transposed: false,
                is_flipped_horizontally: true,
                is_flipped_vertically: false,
            }),
            [3, 2, 1, 6, 5, 4]
        );
        assert_eq!(
            turned(PictureOrientation {
                is_transposed: true,
                is_flipped_horizontally: false,
                is_flipped_vertically: false,
            }),
            [1, 4, 2, 5, 3, 6]
        );
    }

    #[test]
    fn planes_larger_than_a_block_turn_back_to_themselves() {
        let (width, height) = (131_u32, 77_u32);
        let plane: Vec<u8> = (0..width * height)
            .map(|index| (index * 37 % 251) as u8)
            .collect();
        let clockwise = turned_plane::<1>(
            &plane,
            width,
            height,
            PictureOrientation::QUARTER_TURN_CLOCKWISE,
        );
        assert_ne!(clockwise, plane);
        let back = turned_plane::<1>(
            &clockwise,
            height,
            width,
            PictureOrientation::QUARTER_TURN_COUNTERCLOCKWISE,
        );
        assert_eq!(back, plane);
    }

    #[test]
    fn row_padding_is_skipped_on_both_sides() {
        // Two padding bytes after each source row, one after each target row.
        let padded_source = [1, 2, 3, 0, 0, 4, 5, 6, 0, 0];
        let mut target = [9; 9];
        turn_plane::<1>(
            SourcePlane {
                bytes: &padded_source,
                stride: 5,
                width: 3,
                height: 2,
            },
            PictureOrientation::QUARTER_TURN_CLOCKWISE,
            &mut target,
            3,
        );
        assert_eq!(target, [4, 1, 9, 5, 2, 9, 6, 3, 9]);
    }

    #[test]
    fn yuv_pictures_with_odd_sides_keep_their_colour_space() {
        let picture = YuvPicture::from_planes(
            3,
            2,
            PLANE.to_vec(),
            vec![10, 20],
            vec![30, 40],
            YuvColorSpace::BT709_LIMITED,
        )
        .unwrap();
        let VideoFrame::Yuv420(turned) = turned_upright(
            VideoFrame::Yuv420(picture),
            PictureOrientation::QUARTER_TURN_CLOCKWISE,
        ) else {
            panic!("a YUV picture stays YUV");
        };
        assert_eq!((turned.width(), turned.height()), (2, 3));
        assert_eq!(turned.y_plane(), [4, 1, 5, 2, 6, 3]);
        assert_eq!(turned.u_plane(), [10, 20]);
        assert_eq!(turned.v_plane(), [30, 40]);
        assert_eq!(turned.color_space(), YuvColorSpace::BT709_LIMITED);
    }

    #[test]
    fn rgba_pixels_stay_whole() {
        let image = RgbaImage::from_fn(2, 1, |x, _| image::Rgba([x as u8, 50, 60, 70]));
        let VideoFrame::Rgba(turned) = turned_upright(
            VideoFrame::Rgba(image),
            PictureOrientation::QUARTER_TURN_COUNTERCLOCKWISE,
        ) else {
            panic!("an RGBA picture stays RGBA");
        };
        assert_eq!(turned.dimensions(), (1, 2));
        assert_eq!(turned.get_pixel(0, 0).0, [1, 50, 60, 70]);
        assert_eq!(turned.get_pixel(0, 1).0, [0, 50, 60, 70]);
    }
}
