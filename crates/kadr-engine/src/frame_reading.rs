//! Reading a video's frames as the small grey images the analyses work on
//! (region tracking and stabilisation).

use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;
use std::thread;

use kadr_core::media_asset::PictureSize;
use kadr_core::time::FrameRate;
use kadr_media::{MediaBackend, MediaError, VideoFrame, VideoFrameSource};
use kadr_vision::{CompactGreyImage, GreyImage};

/// Why a frame could not be read as a grey image.
#[derive(Debug, thiserror::Error)]
pub(crate) enum FrameReadingError {
    /// The video's pictures changed size after the first frame.
    #[error("the video's pictures change size")]
    SizeChanged,
    /// Reading the video failed.
    #[error(transparent)]
    Media(#[from] MediaError),
}

/// How many threads the processor Kadr runs on runs at once.
pub(crate) fn threads_of_this_processor() -> usize {
    thread::available_parallelism().map_or(1, NonZeroUsize::get)
}

/// BT.709 weights of red, green and blue in brightness, for RGBA frames.
const LUMA_WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// Decodes frames by index for an analysis, which shrinks their brightness with
/// [`shrink_brightness_into`], or [`shrink_brightness_compactly`] to keep many.
pub(crate) struct FrameReader {
    source: Box<dyn VideoFrameSource>,
    frame_rate: FrameRate,
}

impl FrameReader {
    /// Opens the video at `video_path`, whose frames follow `frame_rate` and
    /// whose pictures the project describes as `picture_size` (see
    /// [`MediaBackend::open_video_source_as_described`]), to decode it on
    /// `most_threads` threads at most: the user goes on editing during an analysis,
    /// and a decoder left to itself starts as many threads as the processor runs,
    /// however many decoders there are. The preview's then waits for its turn, and
    /// its frames come late (decision record 0079).
    ///
    /// It must be called on the thread that reads the frames: a source is not
    /// `Send`.
    pub(crate) fn open(
        backend: &dyn MediaBackend,
        video_path: &Path,
        frame_rate: FrameRate,
        picture_size: PictureSize,
        most_threads: NonZeroUsize,
    ) -> Result<Self, MediaError> {
        Ok(Self {
            source: backend.open_video_source_for_analysis(
                video_path,
                Some(picture_size),
                most_threads,
            )?,
            frame_rate,
        })
    }

    /// Frame number `frame_index` of the file as decoded. On a 4K video, shrinking
    /// it takes a quarter as long as decoding: another thread is worth it.
    pub(crate) fn picture(&mut self, frame_index: u64) -> Result<Arc<VideoFrame>, MediaError> {
        self.source
            .frame_at(self.frame_rate.timestamp_of_frame(frame_index))
    }
}

/// Makes `image` the brightness of `frame`, shrunk by `shrink_factor`, in the
/// memory it has.
///
/// # Errors
///
/// [`FrameReadingError::SizeChanged`] when the picture is too small to be shrunk
/// so much: the video's pictures were larger when it was chosen.
pub(crate) fn shrink_brightness_into(
    image: &mut GreyImage,
    frame: &VideoFrame,
    shrink_factor: usize,
) -> Result<(), FrameReadingError> {
    shrink_with(frame, |width, height, luma| {
        image.refill_from_luma_shrunk(width, height, width, luma, shrink_factor)
    })
}

/// [`shrink_brightness_into`] for an image kept in half the memory.
///
/// # Errors
///
/// Those of [`shrink_brightness_into`].
pub(crate) fn shrink_brightness_compactly(
    image: &mut CompactGreyImage,
    frame: &VideoFrame,
    shrink_factor: usize,
) -> Result<(), FrameReadingError> {
    shrink_with(frame, |width, height, luma| {
        image.refill_from_luma_shrunk(width, height, width, luma, shrink_factor)
    })
}

/// Has `shrink` read the width, height and brightness plane of `frame`; `false`
/// means that the picture is too small. YUV frames give their Y plane as is; RGBA
/// frames are converted with the BT.709 weights.
fn shrink_with(
    frame: &VideoFrame,
    shrink: impl FnOnce(usize, usize, &[u8]) -> bool,
) -> Result<(), FrameReadingError> {
    let (width, height) = (frame.width() as usize, frame.height() as usize);
    let luma_of_rgba: Vec<u8>;
    let luma = match frame {
        VideoFrame::Yuv420(picture) => picture.y_plane(),
        VideoFrame::Rgba(picture) => {
            luma_of_rgba = picture
                .pixels()
                .map(|pixel| {
                    let [red, green, blue, _] = pixel.0;
                    let brightness = LUMA_WEIGHTS[0] * f32::from(red)
                        + LUMA_WEIGHTS[1] * f32::from(green)
                        + LUMA_WEIGHTS[2] * f32::from(blue);
                    brightness.round().clamp(0.0, 255.0) as u8
                })
                .collect();
            &luma_of_rgba
        }
    };
    if shrink(width, height, luma) {
        Ok(())
    } else {
        Err(FrameReadingError::SizeChanged)
    }
}

/// The brightness of `frame` as an image of its own, for tests (see
/// [`shrink_brightness_into`]).
#[cfg(test)]
pub(crate) fn shrunk_grey_image(
    frame: &VideoFrame,
    shrink_factor: usize,
) -> Result<GreyImage, FrameReadingError> {
    let mut image = GreyImage::default();
    shrink_brightness_into(&mut image, frame, shrink_factor)?;
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};
    use kadr_media::{YuvColorSpace, YuvPicture};

    #[test]
    fn rgba_and_yuv_frames_give_their_brightness() {
        let white = VideoFrame::Rgba(RgbaImage::from_pixel(8, 4, Rgba([255, 255, 255, 255])));
        let grey = shrunk_grey_image(&white, 2).unwrap();
        assert_eq!((grey.width(), grey.height()), (4, 2));
        assert_eq!(grey.value(1, 1), 255.0);

        let black = RgbaImage::from_pixel(8, 4, Rgba([0, 0, 0, 255]));
        let yuv = VideoFrame::Yuv420(YuvPicture::from_rgba(&black, YuvColorSpace::BT709_LIMITED));
        // Limited range: black is 16.
        assert_eq!(shrunk_grey_image(&yuv, 1).unwrap().value(3, 2), 16.0);
        // Too small to be shrunk so much.
        assert!(matches!(
            shrunk_grey_image(&yuv, 5),
            Err(FrameReadingError::SizeChanged)
        ));
    }
}
