//! Exporting the timeline, or a range of it, as an animated GIF (decision
//! record 0101).
//!
//! The GIF is written in Rust (the `gif` crate), the same on every platform:
//!
//! 1. the project is drawn at the GIF's size (its shorter side 240, 320 or
//!    480 pixels: GIFs are for small, short loops);
//! 2. frames spread over the range teach the palette its 255 colours
//!    (`gif_palette`);
//! 3. every frame is drawn at the GIF's frame rate, dithered into the
//!    palette, and only the rectangle that changed since the previous frame
//!    is written, its unchanged pixels transparent; a frame that changes
//!    nothing lengthens the previous one;
//! 4. frame delays are counted in hundredths of a second from the range's
//!    start, so 15 fps (6.67 cs a frame) alternates 7, 6 and 7 without
//!    drifting.

use std::borrow::Cow;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use kadr_core::media_asset::PictureSize;
use kadr_core::project::Project;
use kadr_core::time::{FrameRate, TICKS_PER_SECOND, TimeRange, TimeSpan, Timestamp};
use kadr_media::{MediaBackend, MediaError};
use kadr_render::{RendererPreference, create_renderer};

use super::frame_composer::FrameComposer;
use super::gif_palette::{GifPalette, MAXIMUM_PALETTE_SAMPLE_PIXELS, TRANSPARENT_INDEX};
use super::{
    ExportCancellation, ExportError, ExportProgress, ExportReport, describe_unrendered_parts,
    write_then_place,
};
use crate::export_presets::{picture_size_with_shorter_side, project_at_export_size};

/// The GIF sizes interfaces offer, by their shorter side, in pixels.
pub const GIF_SHORTER_SIDE_CHOICES: [u32; 3] = [240, 320, 480];
/// The GIF size interfaces start with, by its shorter side.
pub const DEFAULT_GIF_SHORTER_SIDE_IN_PIXELS: u32 = 320;
/// The smallest shorter side a GIF may have.
pub const MINIMUM_GIF_SHORTER_SIDE_IN_PIXELS: u32 = 64;
/// The largest shorter side a GIF may have: larger GIFs are huge files that
/// a video does far better.
pub const MAXIMUM_GIF_SHORTER_SIDE_IN_PIXELS: u32 = 480;
/// The frame rates interfaces offer.
pub const GIF_FRAME_RATE_CHOICES: [u32; 4] = [10, 15, 20, 25];
/// The frame rate interfaces start with.
pub const DEFAULT_GIF_FRAMES_PER_SECOND: u32 = 15;
/// The highest frame rate: GIF delays count hundredths of a second, and
/// browsers slow down frames shorter than two.
pub const MAXIMUM_GIF_FRAMES_PER_SECOND: u32 = 50;
/// The longest GIF: past a minute, a video is far smaller.
pub const MAXIMUM_GIF_DURATION: TimeSpan = TimeSpan::from_whole_seconds(60);
/// Frames spread over the range that teach the palette its colours.
const PALETTE_SAMPLE_FRAME_COUNT: u64 = 16;
/// The name reported as the encoder.
const GIF_ENCODER_NAME: &str = "gif";
/// GIF delays count hundredths of a second.
const CENTISECONDS_PER_SECOND: u64 = 100;

/// What to export as an animated GIF.
#[derive(Debug, Clone, PartialEq)]
pub struct GifExportRequest {
    /// The GIF file to create. Replaced only if the export succeeds.
    pub output_path: PathBuf,
    /// The shorter side of the GIF's pictures, in pixels (64 to 480; the
    /// project's own size when it is smaller). The longer side keeps the
    /// project's shape.
    pub shorter_side_in_pixels: u32,
    /// Frames per second (1 to 50).
    pub frames_per_second: u32,
    /// The part of the timeline to export; `None` for all of it. At most
    /// [`MAXIMUM_GIF_DURATION`] long.
    pub range: Option<TimeRange>,
    /// GPU when available, or always CPU.
    pub renderer_preference: RendererPreference,
}

/// The size of a GIF of a project of `canvas_size` whose shorter side is
/// `shorter_side_in_pixels`: the project's shape, never larger than the project.
pub fn gif_picture_size(canvas_size: PictureSize, shorter_side_in_pixels: u32) -> PictureSize {
    let project_shorter_side = canvas_size
        .width_in_pixels
        .min(canvas_size.height_in_pixels);
    if shorter_side_in_pixels >= project_shorter_side {
        return canvas_size;
    }
    picture_size_with_shorter_side(canvas_size, shorter_side_in_pixels).unwrap_or(canvas_size)
}

/// When each frame of the GIF starts and how long it lasts.
#[derive(Debug, Clone, Copy)]
struct GifFrameTimes {
    range: TimeRange,
    frame_rate: FrameRate,
    frame_count: u64,
}

impl GifFrameTimes {
    fn new(range: TimeRange, frames_per_second: u32) -> Result<Self, ExportError> {
        let frame_rate =
            FrameRate::new(frames_per_second, 1).map_err(|error| ExportError::InvalidSettings {
                reason: error.to_string(),
            })?;
        Ok(Self {
            range,
            frame_rate,
            frame_count: frame_rate.frame_count_covering(range.duration()),
        })
    }

    /// From the range's start to frame `frame_index`'s start.
    fn offset_of_frame(self, frame_index: u64) -> TimeSpan {
        let offset = TimeSpan::from_ticks(self.frame_rate.timestamp_of_frame(frame_index).ticks());
        offset.min(self.range.duration())
    }

    /// Where frame `frame_index` starts on the timeline.
    fn start_of_frame(self, frame_index: u64) -> Timestamp {
        self.range.start() + self.offset_of_frame(frame_index)
    }

    /// How long frame `frame_index` shows, in hundredths of a second, counted
    /// from the range's start so that rounding never drifts (at least one).
    fn delay_in_centiseconds(self, frame_index: u64) -> u16 {
        let centiseconds = |span: TimeSpan| {
            (u128::from(span.ticks()) * u128::from(CENTISECONDS_PER_SECOND)
                + u128::from(TICKS_PER_SECOND / 2))
                / u128::from(TICKS_PER_SECOND)
        };
        let start = centiseconds(self.offset_of_frame(frame_index));
        let end = centiseconds(self.offset_of_frame(frame_index + 1));
        u16::try_from(end.saturating_sub(start))
            .unwrap_or(u16::MAX)
            .max(1)
    }

    /// The frames that teach the palette: spread evenly, first and last included.
    fn palette_sample_frames(self) -> Vec<u64> {
        let count = PALETTE_SAMPLE_FRAME_COUNT.min(self.frame_count);
        if count <= 1 {
            return (0..count).collect();
        }
        let mut frames: Vec<u64> = (0..count)
            .map(|sample| sample * (self.frame_count - 1) / (count - 1))
            .collect();
        frames.dedup();
        frames
    }
}

/// The range a request exports, checked against the project.
fn checked_range(project: &Project, request: &GifExportRequest) -> Result<TimeRange, ExportError> {
    let timeline_end = Timestamp::ZERO + project.timeline().duration();
    let whole_timeline =
        TimeRange::new(Timestamp::ZERO, timeline_end).ok_or(ExportError::EmptyTimeline)?;
    let range = request.range.unwrap_or(whole_timeline);
    if range.end() > timeline_end {
        return Err(ExportError::InvalidSettings {
            reason: format!(
                "the GIF's range ends at {:.2} s, after the timeline's end ({:.2} s)",
                range.end().as_seconds(),
                timeline_end.as_seconds()
            ),
        });
    }
    if range.duration() > MAXIMUM_GIF_DURATION {
        return Err(ExportError::InvalidSettings {
            reason: format!(
                "a GIF lasts at most {} s, and this one would last {:.1} s: choose a shorter \
                 range, or export a video",
                MAXIMUM_GIF_DURATION.as_seconds(),
                range.duration().as_seconds()
            ),
        });
    }
    Ok(range)
}

/// Refuses sizes and frame rates GIFs do not take.
fn check_gif_settings(request: &GifExportRequest) -> Result<(), ExportError> {
    let sides = MINIMUM_GIF_SHORTER_SIDE_IN_PIXELS..=MAXIMUM_GIF_SHORTER_SIDE_IN_PIXELS;
    if !sides.contains(&request.shorter_side_in_pixels) {
        return Err(ExportError::InvalidSettings {
            reason: format!(
                "a GIF's shorter side is from {MINIMUM_GIF_SHORTER_SIDE_IN_PIXELS} to \
                 {MAXIMUM_GIF_SHORTER_SIDE_IN_PIXELS} pixels, not {}",
                request.shorter_side_in_pixels
            ),
        });
    }
    if !(1..=MAXIMUM_GIF_FRAMES_PER_SECOND).contains(&request.frames_per_second) {
        return Err(ExportError::InvalidSettings {
            reason: format!(
                "a GIF plays from 1 to {MAXIMUM_GIF_FRAMES_PER_SECOND} frames per second, not {}",
                request.frames_per_second
            ),
        });
    }
    Ok(())
}

/// Refuses what a GIF cannot hold; the range to export otherwise.
pub(super) fn check_request(
    project: &Project,
    request: &GifExportRequest,
) -> Result<TimeRange, ExportError> {
    if project.timeline().duration().is_zero() {
        return Err(ExportError::EmptyTimeline);
    }
    check_gif_settings(request)?;
    checked_range(project, request)
}

/// How many steps a GIF export's progress counts: the palette's sample
/// frames, then every frame.
pub(super) fn total_step_count(project: &Project, request: &GifExportRequest) -> u64 {
    checked_range(project, request)
        .and_then(|range| GifFrameTimes::new(range, request.frames_per_second))
        .map_or(0, |times| {
            times.palette_sample_frames().len() as u64 + times.frame_count
        })
}

/// Renders `request`'s range of `project` to an animated GIF that loops.
///
/// `on_progress` is called after every frame drawn. `cancellation` is checked
/// before every frame.
///
/// # Errors
///
/// See [`ExportError`]; [`ExportError::InvalidSettings`] for a size, frame
/// rate or range a GIF does not take. On error the requested output file is
/// left untouched.
pub fn export_animated_gif(
    project: &Project,
    backend: &dyn MediaBackend,
    request: &GifExportRequest,
    on_progress: &mut dyn FnMut(ExportProgress),
    cancellation: &ExportCancellation,
) -> Result<ExportReport, ExportError> {
    let range = check_request(project, request)?;
    let times = GifFrameTimes::new(range, request.frames_per_second)?;
    let picture_size = gif_picture_size(
        project.settings().canvas_size,
        request.shorter_side_in_pixels,
    );
    let drawn_project = project_at_export_size(project, picture_size).map_err(|error| {
        ExportError::InvalidSettings {
            reason: error.to_string(),
        }
    })?;
    write_then_place(&request.output_path, |temporary_path| {
        write_gif(
            &drawn_project,
            backend,
            request,
            times,
            temporary_path,
            on_progress,
            cancellation,
        )
    })
}

fn gif_failure(output_path: &Path, error: impl std::fmt::Display) -> ExportError {
    ExportError::Media(MediaError::EncodingFailed {
        file_path: output_path.to_path_buf(),
        reason: error.to_string(),
    })
}

fn write_gif(
    project: &Project,
    backend: &dyn MediaBackend,
    request: &GifExportRequest,
    times: GifFrameTimes,
    temporary_path: &Path,
    on_progress: &mut dyn FnMut(ExportProgress),
    cancellation: &ExportCancellation,
) -> Result<ExportReport, ExportError> {
    let canvas = project.settings().canvas_size;
    let mut composer = FrameComposer::new(create_renderer(request.renderer_preference)?);
    let renderer_description = composer.renderer_description();
    let sample_frames = times.palette_sample_frames();
    let total_frame_count = sample_frames.len() as u64 + times.frame_count;
    let mut steps_done = 0;
    let mut report_step = |on_progress: &mut dyn FnMut(ExportProgress)| {
        steps_done += 1;
        on_progress(ExportProgress {
            encoded_frame_count: steps_done,
            total_frame_count,
        });
    };

    // 1. The palette, from frames spread over the range.
    let pixels_per_sample_frame = MAXIMUM_PALETTE_SAMPLE_PIXELS / sample_frames.len().max(1);
    let mut samples = Vec::new();
    for frame_index in &sample_frames {
        if cancellation.is_cancelled() {
            return Err(ExportError::Cancelled);
        }
        let frame = composer.compose_frame_at::<ExportError>(
            project,
            backend,
            times.start_of_frame(*frame_index),
        )?;
        append_sample_pixels(
            &mut samples,
            frame.to_rgba().as_raw(),
            pixels_per_sample_frame,
        );
        report_step(on_progress);
    }
    let mut palette = GifPalette::learn_from(&samples);

    // 2. Every frame, dithered into the palette.
    let file = File::create(temporary_path).map_err(|error| gif_failure(temporary_path, error))?;
    let mut encoder = gif::Encoder::new(
        BufWriter::new(file),
        gif_side(canvas.width_in_pixels, temporary_path)?,
        gif_side(canvas.height_in_pixels, temporary_path)?,
        &palette.color_table(),
    )
    .map_err(|error| gif_failure(temporary_path, error))?;
    encoder
        .set_repeat(gif::Repeat::Infinite)
        .map_err(|error| gif_failure(temporary_path, error))?;
    let mut frames = ChangedAreaWriter::new(encoder, canvas);
    for frame_index in 0..times.frame_count {
        if cancellation.is_cancelled() {
            return Err(ExportError::Cancelled);
        }
        let frame = composer.compose_frame_at::<ExportError>(
            project,
            backend,
            times.start_of_frame(frame_index),
        )?;
        let indices = palette.indices_of(&frame.to_rgba());
        frames
            .add_frame(indices, times.delay_in_centiseconds(frame_index))
            .map_err(|error| gif_failure(temporary_path, error))?;
        report_step(on_progress);
    }
    frames
        .finish()
        .map_err(|error| gif_failure(temporary_path, error))?;

    Ok(ExportReport {
        output_path: temporary_path.to_path_buf(),
        frame_count: times.frame_count,
        duration: times.range.duration(),
        encoder_name: GIF_ENCODER_NAME.to_string(),
        renderer_description,
        warnings: describe_unrendered_parts(project, composer.preparer().color_tables()),
        copied_frame_count: 0,
    })
}

/// A side of the GIF, which holds 16 bits.
fn gif_side(side_in_pixels: u32, output_path: &Path) -> Result<u16, ExportError> {
    u16::try_from(side_in_pixels).map_err(|_| {
        gif_failure(
            output_path,
            format!("{side_in_pixels} pixels is too wide for a GIF"),
        )
    })
}

/// Adds about `pixel_count` pixels of `rgba` (taken evenly) to `samples`.
fn append_sample_pixels(samples: &mut Vec<u8>, rgba: &[u8], pixel_count: usize) {
    let pixels = rgba.as_chunks::<4>().0;
    let step = (pixels.len() / pixel_count.max(1)).max(1);
    samples.extend(pixels.iter().step_by(step).flatten());
}

/// Writes frames as the rectangle that changed since the previous one, and
/// lengthens the previous frame when nothing changed. A frame is written
/// once the next one is known, when its delay is final.
struct ChangedAreaWriter {
    encoder: gif::Encoder<BufWriter<File>>,
    width: usize,
    /// The indices on screen after the frames written or waiting.
    shown: Option<Vec<u8>>,
    /// The last frame, waiting for its delay to be final.
    waiting: Option<gif::Frame<'static>>,
}

/// The smallest rectangle holding every pixel that differs: left, top,
/// width, height.
type ChangedArea = (usize, usize, usize, usize);

impl ChangedAreaWriter {
    fn new(encoder: gif::Encoder<BufWriter<File>>, canvas: PictureSize) -> Self {
        Self {
            encoder,
            width: canvas.width_in_pixels as usize,
            shown: None,
            waiting: None,
        }
    }

    fn add_frame(&mut self, indices: Vec<u8>, delay: u16) -> Result<(), gif::EncodingError> {
        let Some(shown) = &self.shown else {
            let height = indices.len() / self.width.max(1);
            self.waiting = Some(self.frame((0, 0, self.width, height), &indices, None, delay));
            self.shown = Some(indices);
            return Ok(());
        };
        let Some(area) = changed_area(shown, &indices, self.width) else {
            if let Some(waiting) = &mut self.waiting {
                waiting.delay = waiting.delay.saturating_add(delay);
            }
            return Ok(());
        };
        let frame = self.frame(area, &indices, Some(shown), delay);
        self.write_waiting()?;
        self.waiting = Some(frame);
        self.shown = Some(indices);
        Ok(())
    }

    /// The frame drawing `area` of `indices`, its pixels equal to `shown`
    /// transparent.
    fn frame(
        &self,
        (left, top, width, height): ChangedArea,
        indices: &[u8],
        shown: Option<&Vec<u8>>,
        delay: u16,
    ) -> gif::Frame<'static> {
        let mut buffer = Vec::with_capacity(width * height);
        for row in top..top + height {
            let start = row * self.width + left;
            let new_row = &indices[start..start + width];
            match shown {
                Some(shown) => buffer.extend(
                    new_row
                        .iter()
                        .zip(&shown[start..start + width])
                        .map(|(new, old)| if new == old { TRANSPARENT_INDEX } else { *new }),
                ),
                None => buffer.extend_from_slice(new_row),
            }
        }
        gif::Frame {
            delay,
            dispose: gif::DisposalMethod::Keep,
            transparent: Some(TRANSPARENT_INDEX),
            left: left as u16,
            top: top as u16,
            width: width as u16,
            height: height as u16,
            buffer: Cow::Owned(buffer),
            ..gif::Frame::default()
        }
    }

    fn write_waiting(&mut self) -> Result<(), gif::EncodingError> {
        match self.waiting.take() {
            Some(frame) => self.encoder.write_frame(&frame),
            None => Ok(()),
        }
    }

    fn finish(mut self) -> Result<(), gif::EncodingError> {
        self.write_waiting()?;
        self.encoder.into_inner().map(|_| ())
    }
}

/// The rectangle of pixels that differ between two pictures `width` wide, or
/// `None` when they are the same.
fn changed_area(old: &[u8], new: &[u8], width: usize) -> Option<ChangedArea> {
    let mut bounds: Option<(usize, usize, usize, usize)> = None;
    for (row, (old_row, new_row)) in old
        .chunks_exact(width)
        .zip(new.chunks_exact(width))
        .enumerate()
    {
        let Some(first) = old_row.iter().zip(new_row).position(|(a, b)| a != b) else {
            continue;
        };
        let last = old_row
            .iter()
            .zip(new_row)
            .rposition(|(a, b)| a != b)
            .unwrap_or(first);
        bounds = Some(match bounds {
            None => (first, row, last, row),
            Some((left, top, right, _)) => (left.min(first), top, right.max(last), row),
        });
    }
    bounds.map(|(left, top, right, bottom)| (left, top, right - left + 1, bottom - top + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width_in_pixels: u32, height_in_pixels: u32) -> PictureSize {
        PictureSize {
            width_in_pixels,
            height_in_pixels,
        }
    }

    fn times(seconds: u64, frames_per_second: u32) -> GifFrameTimes {
        let range = TimeRange::new(
            Timestamp::ZERO,
            Timestamp::ZERO + TimeSpan::from_whole_seconds(seconds),
        )
        .unwrap();
        GifFrameTimes::new(range, frames_per_second).unwrap()
    }

    #[test]
    fn gif_sizes_keep_the_project_shape_and_never_grow_it() {
        assert_eq!(gif_picture_size(size(1920, 1080), 320), size(568, 320));
        assert_eq!(gif_picture_size(size(1080, 1920), 480), size(480, 854));
        assert_eq!(gif_picture_size(size(1080, 1080), 240), size(240, 240));
        assert_eq!(gif_picture_size(size(400, 300), 480), size(400, 300));
    }

    #[test]
    fn delays_add_up_to_the_range_without_drifting() {
        let fifteen = times(2, 15);
        assert_eq!(fifteen.frame_count, 30);
        let delays: Vec<u16> = (0..30)
            .map(|frame| fifteen.delay_in_centiseconds(frame))
            .collect();
        assert_eq!(&delays[..3], &[7, 6, 7]);
        assert_eq!(
            delays.iter().map(|delay| u64::from(*delay)).sum::<u64>(),
            200
        );
        let ten = times(1, 10);
        assert!((0..10).all(|frame| ten.delay_in_centiseconds(frame) == 10));
    }

    #[test]
    fn the_palette_learns_from_frames_spread_over_the_range() {
        assert_eq!(times(10, 15).palette_sample_frames().first(), Some(&0));
        assert_eq!(times(10, 15).palette_sample_frames().last(), Some(&149));
        assert_eq!(times(10, 15).palette_sample_frames().len(), 16);
        let short = TimeRange::new(Timestamp::ZERO, Timestamp::from_milliseconds(200)).unwrap();
        assert_eq!(
            GifFrameTimes::new(short, 10)
                .unwrap()
                .palette_sample_frames(),
            vec![0, 1]
        );
    }

    #[test]
    fn the_changed_area_is_the_smallest_rectangle_holding_every_change() {
        let old = vec![0_u8; 5 * 4];
        assert_eq!(changed_area(&old, &old, 5), None);
        let mut new = old.clone();
        new[5 + 3] = 1;
        new[2 * 5 + 1] = 2;
        assert_eq!(changed_area(&old, &new, 5), Some((1, 1, 3, 2)));
    }
}
