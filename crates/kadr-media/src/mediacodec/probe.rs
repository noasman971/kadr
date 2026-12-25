//! Describing a media file on Android: kind, duration, picture size, frame
//! rate, sound format; and how a video's pictures are stored
//! ([`describe_video_stream`]).
//!
//! The picture size is the upright one: a phone's video filmed vertically is
//! described as it is shown, not as it is stored (decision record 0070).

use std::path::Path;

use kadr_core::media_asset::{AudioFormat, MediaAssetDescription, MediaKind, PictureSize};
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::{FrameRate, Timestamp};
use ndk::media::media_format::MediaFormat;

use super::codec_support::{
    KEY_BIT_RATE, KEY_CHANNEL_COUNT, KEY_COLOR_TRANSFER, KEY_DURATION, KEY_ENCODER_DELAY,
    KEY_ENCODER_PADDING, KEY_FRAME_RATE, KEY_HEIGHT, KEY_PROFILE, KEY_ROTATION, KEY_SAMPLE_RATE,
    KEY_WIDTH, MP3_MIME_TYPE, mime_type_of,
};
use super::extractor::MediaExtractor;
use super::frame_rate::{FRAMES_MEASURED_FOR_FRAME_RATE, measure_frame_rate};
use super::media_time::{mp3_sound_end_in_microseconds, timestamp_from_microseconds};
use super::rotation::picture_orientation_for;
use super::stream_details::{
    average_bit_rate, codec_name_for, sample_layout_for, video_track_to_read,
};
use super::{display_name_of, still_image};
use crate::backend::VideoStreamDetails;
use crate::error::MediaError;

/// The kind of a track, from the start of its codec type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrackKind {
    /// `video/…`.
    Video,
    /// `audio/…`.
    Audio,
}

/// The track of `kind` that Kadr reads in the file, with its index and format: the
/// first one, or the plain video track beside a Dolby Vision one
/// ([`video_track_to_read`]).
pub(crate) fn find_track(
    extractor: &MediaExtractor,
    kind: TrackKind,
) -> Option<(usize, MediaFormat)> {
    let mime_types: Vec<Option<String>> = (0..extractor.track_count())
        .map(|track_index| mime_type_of(&mut extractor.track_format(track_index)?))
        .collect();
    let track_index = match kind {
        TrackKind::Video => video_track_to_read(&mime_types),
        TrackKind::Audio => mime_types.iter().position(|mime_type| {
            mime_type
                .as_deref()
                .is_some_and(|mime_type| mime_type.starts_with("audio/"))
        }),
    }?;
    Some((track_index, extractor.track_format(track_index)?))
}

/// Describes the file at `file_path`.
pub(crate) fn probe_media_file(file_path: &Path) -> Result<MediaAssetDescription, MediaError> {
    if still_image::picture_format_of(file_path).is_some() {
        return still_image::probe_picture(file_path);
    }
    let extractor = MediaExtractor::open(file_path)?;
    let video_track = find_track(&extractor, TrackKind::Video);
    let mut audio_track = find_track(&extractor, TrackKind::Audio);
    let kind = match (&video_track, &audio_track) {
        (Some(_), _) => MediaKind::Video,
        (None, Some(_)) => MediaKind::Audio,
        (None, None) => {
            return Err(MediaError::NoUsableStream {
                file_path: file_path.to_path_buf(),
            });
        }
    };

    let picture_size = video_track.as_ref().map(|(_, format)| {
        let stored_size = read_stored_picture_size(format);
        picture_orientation_of(format, stored_size).turned_size(stored_size)
    });
    let frame_rate = match &video_track {
        Some((track_index, format)) => read_frame_rate(file_path, *track_index, format)?,
        None => None,
    };
    let audio_format = audio_track
        .as_ref()
        .map(|(_, format)| read_audio_format(format));
    let video_end = video_track
        .as_ref()
        .and_then(|(_, format)| format.i64(KEY_DURATION));
    let audio_end = audio_track
        .as_mut()
        .and_then(|(track_index, format)| read_sound_end(file_path, *track_index, format));
    let duration = video_end
        .into_iter()
        .chain(audio_end)
        .max()
        .map(timestamp_from_microseconds)
        .and_then(|end| end.span_since(Timestamp::ZERO))
        .filter(|duration| !duration.is_zero())
        .ok_or_else(|| MediaError::DecodingFailed {
            file_path: file_path.to_path_buf(),
            reason: "reading the duration: the file reports no duration".to_string(),
        })?;

    Ok(MediaAssetDescription {
        file_path: file_path.to_path_buf(),
        display_name: display_name_of(file_path),
        kind,
        duration: Some(duration),
        picture_size,
        frame_rate,
        audio_format,
    })
}

/// Describes how the pictures of the video at `file_path` are stored (decision
/// record 0055), and how they are turned upright (decision record 0070).
///
/// # Errors
///
/// Fails when the file cannot be opened or has no pictures.
pub(crate) fn describe_video_stream(file_path: &Path) -> Result<VideoStreamDetails, MediaError> {
    let extractor = MediaExtractor::open(file_path)?;
    let (track_index, mut format) =
        find_track(&extractor, TrackKind::Video).ok_or_else(|| MediaError::NoVideoStream {
            file_path: file_path.to_path_buf(),
        })?;
    let mime_type = mime_type_of(&mut format).unwrap_or_default();
    let stored_size = read_stored_picture_size(&format);
    let orientation = picture_orientation_of(&format, stored_size);
    let (bits_per_sample, chroma_subsampling) = sample_layout_for(
        &mime_type,
        format.i32(KEY_PROFILE),
        format.i32(KEY_COLOR_TRANSFER),
    );
    Ok(VideoStreamDetails {
        codec_name: codec_name_for(&mime_type),
        picture_size: orientation.turned_size(stored_size),
        orientation,
        frame_rate: read_frame_rate(file_path, track_index, &format)?,
        bits_per_sample,
        chroma_subsampling,
        bit_rate_in_bits_per_second: read_bit_rate(file_path, &format),
        // Android's decoders give no transparency.
        has_transparency: false,
    })
}

/// The video track's bit rate, or the whole file's when the track does not say.
pub(crate) fn read_bit_rate(file_path: &Path, format: &MediaFormat) -> Option<u64> {
    let track_bit_rate = format
        .i32(KEY_BIT_RATE)
        .and_then(|bit_rate| u64::try_from(bit_rate).ok())
        .filter(|bit_rate| *bit_rate > 0);
    track_bit_rate.or_else(|| {
        let file_size = std::fs::metadata(file_path).ok()?.len();
        average_bit_rate(file_size, format.i64(KEY_DURATION)?)
    })
}

/// The size of the pictures as the file stores them (without the codec's
/// padding, but before any rotation).
pub(crate) fn read_stored_picture_size(format: &MediaFormat) -> PictureSize {
    let dimension = |key: &str| {
        format
            .i32(key)
            .and_then(|value| u32::try_from(value).ok())
            .unwrap_or(0)
    };
    PictureSize {
        width_in_pixels: dimension(KEY_WIDTH),
        height_in_pixels: dimension(KEY_HEIGHT),
    }
}

/// How a video track's pictures, of `stored_size`, must be turned to be upright.
pub(crate) fn picture_orientation_of(
    format: &MediaFormat,
    stored_size: PictureSize,
) -> PictureOrientation {
    picture_orientation_for(format.i32(KEY_ROTATION), stored_size)
}

/// The frame rate, measured from the first frames' times (Android only announces
/// a whole number).
fn read_frame_rate(
    file_path: &Path,
    track_index: usize,
    format: &MediaFormat,
) -> Result<Option<FrameRate>, MediaError> {
    let frame_starts = read_first_frame_starts(file_path, track_index)?;
    Ok(frame_rate_of(&frame_starts, format))
}

/// The frame rate of a track whose first frames start at `frame_starts`, in
/// microseconds.
pub(crate) fn frame_rate_of(frame_starts: &[i64], format: &MediaFormat) -> Option<FrameRate> {
    let announced = format
        .i32(KEY_FRAME_RATE)
        .map(f64::from)
        .or_else(|| format.f32(KEY_FRAME_RATE).map(f64::from));
    measure_frame_rate(frame_starts, announced)
}

/// The times of the first frames of a video track, in microseconds, in the order they are
/// decoded in: enough of them to measure the frame rate.
pub(crate) fn read_first_frame_starts(
    file_path: &Path,
    track_index: usize,
) -> Result<Vec<i64>, MediaError> {
    let mut extractor = MediaExtractor::open(file_path)?;
    extractor
        .select_track(track_index)
        .map_err(|reason| MediaError::DecodingFailed {
            file_path: file_path.to_path_buf(),
            reason,
        })?;
    let mut frame_starts = Vec::with_capacity(FRAMES_MEASURED_FOR_FRAME_RATE);
    while frame_starts.len() < FRAMES_MEASURED_FOR_FRAME_RATE {
        let Some(frame_start) = extractor.sample_time_in_microseconds() else {
            break;
        };
        frame_starts.push(frame_start);
        if !extractor.advance() {
            break;
        }
    }
    Ok(frame_starts)
}

/// When the sound ends, in microseconds.
///
/// Android's MP4 writer counts an AAC encoder's priming in the track's duration
/// (43 ms at 48 kHz) even though the edit list it writes skips it, and the
/// extractor reports that duration. When the sound has such a delay, its end is
/// read from its last samples instead: the last one's start plus the gap before
/// it, never more than the reported duration (FFmpeg's files report the right
/// one, and their last frame is shorter). An MP3's end is the reported one less
/// the encoder's delay and padding its LAME tag names, which the decoder leaves
/// out.
fn read_sound_end(file_path: &Path, track_index: usize, format: &mut MediaFormat) -> Option<i64> {
    let reported_end = format.i64(KEY_DURATION)?;
    if mime_type_of(format).as_deref() == Some(MP3_MIME_TYPE) {
        let entry = |key| {
            format
                .i32(key)
                .and_then(|value| u32::try_from(value).ok())
                .unwrap_or(0)
        };
        return Some(mp3_sound_end_in_microseconds(
            reported_end,
            entry(KEY_ENCODER_DELAY),
            entry(KEY_ENCODER_PADDING),
            entry(KEY_SAMPLE_RATE),
        ));
    }
    if format.i32(KEY_ENCODER_DELAY).unwrap_or(0) <= 0 {
        return Some(reported_end);
    }
    let last_sample_end = || -> Option<i64> {
        let mut extractor = MediaExtractor::open(file_path).ok()?;
        extractor.select_track(track_index).ok()?;
        extractor
            .seek_to_keyframe_before(reported_end - SOUND_END_SEARCH_IN_MICROSECONDS)
            .ok()?;
        let (mut previous_start, mut last_start) = (None, None);
        while let Some(sample_start) = extractor.sample_time_in_microseconds() {
            (previous_start, last_start) = (last_start, Some(sample_start));
            if !extractor.advance() {
                break;
            }
        }
        let (previous_start, last_start) = (previous_start?, last_start?);
        Some(last_start + (last_start - previous_start))
    };
    Some(last_sample_end().map_or(reported_end, |end| end.min(reported_end)))
}

/// How far before the reported end the last sound samples are looked for.
const SOUND_END_SEARCH_IN_MICROSECONDS: i64 = 200_000;

/// The sound's sample rate and channel count.
fn read_audio_format(format: &MediaFormat) -> AudioFormat {
    AudioFormat {
        sample_rate_in_hertz: format
            .i32(KEY_SAMPLE_RATE)
            .and_then(|rate| u32::try_from(rate).ok())
            .unwrap_or(0),
        channel_count: format
            .i32(KEY_CHANNEL_COUNT)
            .and_then(|count| u16::try_from(count).ok())
            .unwrap_or(2)
            .max(1),
    }
}
