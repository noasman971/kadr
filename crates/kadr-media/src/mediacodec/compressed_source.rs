//! Reading a video's pictures as they are compressed, to copy them (decision record 0160),
//! with Android's extractor.
//!
//! Only MP4 and MOV files whose header lists every picture (`mp4_boxes`), as on the
//! computer. A picture's time is the first moment at which
//! [`super::video_source`] shows it once decoded
//! ([`first_moment_on_screen`](super::media_time::first_moment_on_screen)): whoever copies
//! pictures compares these times with the moments a clip shows.

use std::fs::File;
use std::path::{Path, PathBuf};

use kadr_core::media_asset::PictureSize;
use kadr_core::time::{FrameRate, Timestamp};
use ndk::media::media_format::MediaFormat;

use super::codec_support::{color_entries_of, mime_type_of, parameter_sets_of};
use super::color_tags::has_export_colors;
use super::extractor::MediaExtractor;
use super::media_time::{
    first_moment_on_screen, microseconds_from_timestamp, timestamp_from_microseconds,
};
use super::mp4_boxes::header_lists_every_picture;
use super::probe::{
    TrackKind, find_track, frame_rate_of, picture_orientation_of, read_bit_rate,
    read_first_frame_starts, read_stored_picture_size,
};
use super::rotation::orientation_for_described_size;
use crate::compressed_video::{
    CompressedPicture, CompressedVideoSource, CompressedVideoStream, CopyObstacle, PicturePlace,
    SequenceSettings, length_prefixed_from_start_codes, reorder_depth,
};
use crate::error::MediaError;
use crate::export_formats::VideoCodec;

/// How much before the moment asked for a jump aims, in turn, when it has landed after it:
/// Android gives the keyframe *decoded* before the picture asked for, which is shown after
/// it when that picture is one of the few shown ahead of their keyframe.
const JUMP_MARGINS_IN_MICROSECONDS: [i64; 4] = [0, 600_000, 3_000_000, 12_000_000];
/// Added to the moment a jump aims at: a time turned into ticks and back loses up to a
/// microsecond, twice, and the jump would land on the keyframe before the one asked for.
const JUMP_ROUNDING_IN_MICROSECONDS: i64 = 2;

/// The compressed pictures of one file, read with Android's extractor.
pub(super) struct MediaCodecCompressedSource {
    file_path: PathBuf,
    extractor: MediaExtractor,
    /// Presentation time of the first picture, taken off every time as when decoding.
    stream_start_in_microseconds: i64,
    frame_rate: Option<FrameRate>,
    stream: CompressedVideoStream,
    /// Read to see where a jump landed, not given yet.
    picture_ahead: Option<CompressedPicture>,
}

impl MediaCodecCompressedSource {
    /// Opens the video at `file_path`, whose pictures are turned as
    /// [`open_video_source_as_described`](crate::MediaBackend::open_video_source_as_described)
    /// turns them for `described_size`.
    ///
    /// # Errors
    ///
    /// Returns what prevents its pictures from being copied.
    pub(super) fn open(
        file_path: &Path,
        described_size: Option<PictureSize>,
    ) -> Result<Self, CopyObstacle> {
        let lists_every_picture = File::open(file_path)
            .and_then(|mut file| header_lists_every_picture(&mut file))
            .map_err(|_| CopyObstacle::Unreadable)?;
        if !lists_every_picture {
            return Err(CopyObstacle::FileFormat);
        }
        let mut extractor =
            MediaExtractor::open(file_path).map_err(|_| CopyObstacle::Unreadable)?;
        let (track_index, mut format) =
            find_track(&extractor, TrackKind::Video).ok_or(CopyObstacle::Unreadable)?;
        extractor
            .select_track(track_index)
            .map_err(|_| CopyObstacle::Unreadable)?;
        let frame_starts = read_first_frame_starts(file_path, track_index)
            .map_err(|_| CopyObstacle::Unreadable)?;
        let mut stream = describe_stream(&mut format, described_size)?;
        stream.reorder_depth = stream
            .reorder_depth
            .or_else(|| Some(measured_reorder_depth(&frame_starts)));
        stream.bit_rate_in_bits_per_second = read_bit_rate(file_path, &format);
        Ok(Self {
            file_path: file_path.to_path_buf(),
            // As `video_source` counts it.
            stream_start_in_microseconds: extractor
                .sample_time_in_microseconds()
                .unwrap_or(0)
                .max(0),
            extractor,
            frame_rate: frame_rate_of(&frame_starts, &format),
            stream,
            picture_ahead: None,
        })
    }

    fn failure(&self, reason: String) -> MediaError {
        MediaError::DecodingFailed {
            file_path: self.file_path.clone(),
            reason: format!("copying a picture: {reason}"),
        }
    }

    fn read_picture(&mut self) -> Result<Option<CompressedPicture>, MediaError> {
        let Some(time) = self.extractor.sample_time_in_microseconds() else {
            return Ok(None);
        };
        let is_keyframe = self.extractor.sample_is_keyframe();
        let sample = self
            .extractor
            .read_whole_sample()
            .map_err(|reason| self.failure(reason))?;
        let Some(sample) = sample else {
            return Ok(None);
        };
        // Whether there is another one is asked by the next call.
        self.extractor.advance();
        let shown_at = time - self.stream_start_in_microseconds;
        Ok(Some(CompressedPicture {
            start: first_moment_on_screen(timestamp_from_microseconds(shown_at), self.frame_rate),
            is_shown: shown_at >= 0,
            is_keyframe,
            data: length_prefixed_from_start_codes(&sample)
                .map_err(|reason| self.failure(reason))?,
        }))
    }
}

/// The settings of the track described by `format`, without its bit rate, when its pictures
/// can be copied.
fn describe_stream(
    format: &mut MediaFormat,
    described_size: Option<PictureSize>,
) -> Result<CompressedVideoStream, CopyObstacle> {
    let codec = match mime_type_of(format).as_deref() {
        Some("video/avc") => VideoCodec::H264,
        Some("video/hevc") => VideoCodec::Hevc,
        _ => return Err(CopyObstacle::Compression),
    };
    let parameter_sets = parameter_sets_of(format).map_err(|_| CopyObstacle::FileFormat)?;
    let settings = SequenceSettings::read_from(codec, &parameter_sets)
        .map_err(|_| CopyObstacle::PictureLayout)?;
    let stored_size = read_stored_picture_size(format);
    if !settings.is_progressive
        || !settings.has_square_pixels
        || settings.picture_size != stored_size
    {
        return Err(CopyObstacle::PictureLayout);
    }
    if !has_export_colors(&settings, color_entries_of(format)) {
        return Err(CopyObstacle::Colours);
    }
    Ok(CompressedVideoStream {
        codec,
        stored_size,
        orientation: orientation_for_described_size(
            picture_orientation_of(format, stored_size),
            stored_size,
            described_size,
        ),
        parameter_sets,
        reorder_depth: settings.reorder_depth,
        bit_rate_in_bits_per_second: None,
    })
}

/// How far out of order the first pictures of a video are, from their times in the order
/// they are decoded in: for the videos that do not say it, as phones film them.
fn measured_reorder_depth(frame_starts: &[i64]) -> usize {
    let places: Vec<_> = frame_starts
        .iter()
        .map(|start| PicturePlace {
            start: timestamp_from_microseconds(*start),
            is_shown: true,
            stands_alone: false,
        })
        .collect();
    reorder_depth(&places)
}

impl CompressedVideoSource for MediaCodecCompressedSource {
    fn stream(&self) -> &CompressedVideoStream {
        &self.stream
    }

    fn jump_to(&mut self, source_time: Timestamp) -> Result<(), MediaError> {
        self.picture_ahead = None;
        let target = self.stream_start_in_microseconds
            + microseconds_from_timestamp(source_time)
            + JUMP_ROUNDING_IN_MICROSECONDS;
        for margin in JUMP_MARGINS_IN_MICROSECONDS {
            self.extractor
                .seek_to_keyframe_before(target - margin)
                .map_err(|reason| self.failure(reason))?;
            let picture = self.read_picture()?;
            if picture.as_ref().is_some_and(|picture| {
                picture.is_keyframe && (picture.start <= source_time || !picture.is_shown)
            }) {
                self.picture_ahead = picture;
                return Ok(());
            }
        }
        // From its first picture, which may be shown a little after the file's start.
        self.extractor
            .seek_to_keyframe_before(0)
            .map_err(|reason| self.failure(reason))
    }

    fn next_picture(&mut self) -> Result<Option<CompressedPicture>, MediaError> {
        match self.picture_ahead.take() {
            Some(picture) => Ok(Some(picture)),
            None => self.read_picture(),
        }
    }
}
