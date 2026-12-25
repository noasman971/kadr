//! The picture handed to a video encoder, filled again for each frame.
//!
//! A new one for each frame is 3 MB (12 MB in 4K) that the system finds and clears
//! first, longer than the copy into it. The same one is filled again as long as the
//! encoder has let it go; when it still reads it, that one is left to the encoder and
//! another made (decision record 0078).
//!
//! Only FFmpeg knows whether it holds a picture, and `ffmpeg-next` does not ask it:
//! this module does, and opts out of the workspace's `unsafe` ban for that single
//! question. The rule it relies on: a `frame::Video` owns an allocated `AVFrame` for as
//! long as it lives.

#![allow(unsafe_code)]

use ffmpeg_next as ffmpeg;
use ffmpeg_next::ffi::av_frame_is_writable;
use ffmpeg_next::format::Pixel;

use crate::video_frame::YuvPicture;

/// Fills the pictures of one encoder, all of one format and size.
pub(super) struct EncoderPictures {
    format: Pixel,
    width: u32,
    height: u32,
    last_filled: Option<ffmpeg::frame::Video>,
}

impl EncoderPictures {
    /// Pictures of `width` × `height` in `format`: YUV420P or NV12.
    pub(super) fn new(format: Pixel, width: u32, height: u32) -> Self {
        Self {
            format,
            width,
            height,
            last_filled: None,
        }
    }

    /// `yuv_picture`, which has the encoder's size, as a picture to encode at
    /// `presentation_time`.
    pub(super) fn filled_with(
        &mut self,
        yuv_picture: &YuvPicture,
        presentation_time: i64,
    ) -> &ffmpeg::frame::Video {
        let reusable = self.last_filled.take().filter(is_held_by_nobody_else);
        let picture =
            self.last_filled.insert(reusable.unwrap_or_else(|| {
                ffmpeg::frame::Video::new(self.format, self.width, self.height)
            }));
        fill(picture, yuv_picture);
        picture.set_pts(Some(presentation_time));
        picture
    }
}

/// Whether no encoder reads `picture` any more, so that it may be written to.
fn is_held_by_nobody_else(picture: &ffmpeg::frame::Video) -> bool {
    // SAFETY: `as_ptr` gives the frame that `picture` owns, allocated until it is
    // dropped. The function only reads how many references its buffers have, atomically.
    unsafe { av_frame_is_writable(picture.as_ptr().cast_mut()) > 0 }
}

/// Copies a YUV 4:2:0 picture into the encoder's: three planes for YUV420P, or Y plus
/// interleaved U and V for NV12 (used by hardware encoders).
fn fill(encoder_picture: &mut ffmpeg::frame::Video, yuv_picture: &YuvPicture) {
    let width = yuv_picture.width() as usize;
    let chroma_width = YuvPicture::chroma_width(yuv_picture.width()) as usize;
    let (u_plane, v_plane) = (yuv_picture.u_plane(), yuv_picture.v_plane());
    let luma_stride = encoder_picture.stride(0);
    copy_rows_into_plane(
        yuv_picture.y_plane(),
        width,
        encoder_picture.data_mut(0),
        luma_stride,
    );
    if encoder_picture.format() == Pixel::NV12 {
        let chroma_stride = encoder_picture.stride(1);
        interleave_rows_into_plane(
            [u_plane, v_plane],
            chroma_width,
            encoder_picture.data_mut(1),
            chroma_stride,
        );
    } else {
        for (index, plane) in [(1, u_plane), (2, v_plane)] {
            let stride = encoder_picture.stride(index);
            copy_rows_into_plane(plane, chroma_width, encoder_picture.data_mut(index), stride);
        }
    }
}

/// Copies rows of `row_length` bytes into a plane whose rows are `stride` apart.
fn copy_rows_into_plane(source: &[u8], row_length: usize, plane: &mut [u8], stride: usize) {
    for (source_row, row) in source
        .chunks_exact(row_length)
        .zip(plane.chunks_mut(stride))
    {
        row[..row_length].copy_from_slice(source_row);
    }
}

/// Writes the U and V planes side by side, one value of each in turn, into a plane
/// whose rows are `stride` apart.
fn interleave_rows_into_plane(
    [u_plane, v_plane]: [&[u8]; 2],
    chroma_width: usize,
    plane: &mut [u8],
    stride: usize,
) {
    let chroma_rows = u_plane
        .chunks_exact(chroma_width)
        .zip(v_plane.chunks_exact(chroma_width));
    for ((u_row, v_row), row) in chroma_rows.zip(plane.chunks_mut(stride)) {
        let (pairs, _) = row.as_chunks_mut::<2>();
        for ((pair, u), v) in pairs.iter_mut().zip(u_row).zip(v_row) {
            *pair = [*u, *v];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_frame::YuvColorSpace;

    /// A picture whose values all depend on their place, and on `seed`.
    fn picture(width: u32, height: u32, seed: usize) -> YuvPicture {
        let plane = |length: usize, first: usize| {
            (0..length)
                .map(|index| ((index * 7 + first + seed) % 251) as u8)
                .collect::<Vec<u8>>()
        };
        let luma_length = (width * height) as usize;
        let chroma_length =
            (YuvPicture::chroma_width(width) * YuvPicture::chroma_height(height)) as usize;
        YuvPicture::from_planes(
            width,
            height,
            plane(luma_length, 0),
            plane(chroma_length, 100),
            plane(chroma_length, 200),
            YuvColorSpace::BT709_LIMITED,
        )
        .unwrap()
    }

    /// The first `row_length` bytes of each row of a plane.
    fn rows_of(picture: &ffmpeg::frame::Video, plane: usize, row_length: usize) -> Vec<u8> {
        picture
            .data(plane)
            .chunks(picture.stride(plane))
            .take(picture.plane_height(plane) as usize)
            .flat_map(|row| row[..row_length].to_vec())
            .collect()
    }

    #[test]
    fn both_layouts_hold_every_value() {
        // A width that is no multiple of the encoder's row alignment.
        let source = picture(70, 38, 3);
        let mut planar = EncoderPictures::new(Pixel::YUV420P, 70, 38);
        let filled = planar.filled_with(&source, 12);
        assert_eq!(filled.pts(), Some(12));
        assert_eq!(rows_of(filled, 0, 70), source.y_plane());
        assert_eq!(rows_of(filled, 1, 35), source.u_plane());
        assert_eq!(rows_of(filled, 2, 35), source.v_plane());

        let mut interleaved = EncoderPictures::new(Pixel::NV12, 70, 38);
        let filled = interleaved.filled_with(&source, 0);
        assert_eq!(rows_of(filled, 0, 70), source.y_plane());
        let expected: Vec<u8> = source
            .u_plane()
            .iter()
            .zip(source.v_plane())
            .flat_map(|(u, v)| [*u, *v])
            .collect();
        assert_eq!(rows_of(filled, 1, 70), expected);
    }

    #[test]
    fn a_picture_let_go_is_filled_again() {
        let mut pictures = EncoderPictures::new(Pixel::YUV420P, 64, 36);
        let first = pictures
            .filled_with(&picture(64, 36, 0), 0)
            .data(0)
            .as_ptr();
        let second = pictures
            .filled_with(&picture(64, 36, 1), 1)
            .data(0)
            .as_ptr();
        assert_eq!(first, second);
    }

    #[test]
    fn a_picture_the_encoder_still_reads_is_left_alone() {
        let mut pictures = EncoderPictures::new(Pixel::YUV420P, 64, 36);
        let source = picture(64, 36, 0);
        // What an encoder does: another reference to the same memory.
        let mut held = ffmpeg::frame::Video::empty();
        let filled = pictures.filled_with(&source, 0);
        // SAFETY: both frames are allocated and owned by their variables.
        let reference =
            unsafe { ffmpeg_next::ffi::av_frame_ref(held.as_mut_ptr(), filled.as_ptr()) };
        assert_eq!(reference, 0);

        let next = pictures.filled_with(&picture(64, 36, 9), 1);
        assert_ne!(next.data(0).as_ptr(), held.data(0).as_ptr());
        assert_eq!(rows_of(&held, 0, 64), source.y_plane());
    }
}
