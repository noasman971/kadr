//! Reading a video's pictures as they are compressed, to copy them (decision record 0160).
//!
//! Only MP4 and MOV files: their header gives the settings of the pictures and lists every
//! picture with its times. The times given here are those [`super::video_source`] gives
//! the same pictures once decoded.

use std::path::{Path, PathBuf};

use ffmpeg_next as ffmpeg;
use ffmpeg_next::Rational;
use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};

use super::joined_stream::{extradata_of, is_left_out, reorder_depth_of};
use super::known_files::{StreamKind, header_lists_pictures, open_stream};
use super::picture_conversion::has_export_colors;
use super::time_conversion::{
    frame_time_on_grid, frame_time_rounding, microseconds_from_timestamp,
    timestamp_from_stream_units,
};
use super::{decoding_failure, display_matrix};
use crate::compressed_video::{
    CompressedPicture, CompressedVideoSource, CompressedVideoStream, CopyObstacle,
    SequenceSettings, with_four_byte_lengths,
};
use crate::error::MediaError;
use crate::export_formats::VideoCodec;

/// How much before the moment asked for a jump aims, in turn, when it has landed after it:
/// FFmpeg finds keyframes by the time they are decoded at.
const JUMP_MARGINS_IN_MICROSECONDS: [i64; 4] = [0, 600_000, 3_000_000, 12_000_000];

/// The compressed pictures of one file, read with FFmpeg.
pub(super) struct FfmpegCompressedSource {
    file_path: PathBuf,
    input: ffmpeg::format::context::Input,
    stream_index: usize,
    time_base: Rational,
    start_in_stream_units: i64,
    nominal_frame_rate: Option<FrameRate>,
    frame_time_rounding: TimeSpan,
    length_size: usize,
    stream: CompressedVideoStream,
    /// Read to see where a jump landed, not given yet.
    picture_ahead: Option<CompressedPicture>,
}

impl FfmpegCompressedSource {
    pub(super) fn open(
        file_path: &Path,
        described_size: Option<PictureSize>,
    ) -> Result<Self, CopyObstacle> {
        let (input, examined) =
            open_stream(file_path, StreamKind::Pictures).map_err(|_| CopyObstacle::Unreadable)?;
        if !header_lists_pictures(&input, examined.index) {
            return Err(CopyObstacle::FileFormat);
        }
        let codec = match examined.parameters.id() {
            ffmpeg::codec::Id::H264 => VideoCodec::H264,
            ffmpeg::codec::Id::HEVC => VideoCodec::Hevc,
            _ => return Err(CopyObstacle::Compression),
        };
        let (parameter_sets, length_size) = CompressedVideoStream::read_configuration_record(
            codec,
            extradata_of(&examined.parameters),
        )
        .map_err(|_| CopyObstacle::FileFormat)?;
        let settings = SequenceSettings::read_from(codec, &parameter_sets)
            .map_err(|_| CopyObstacle::PictureLayout)?;
        if !settings.is_progressive || !settings.has_square_pixels {
            return Err(CopyObstacle::PictureLayout);
        }
        let reorder_depth = reorder_depth_of(&examined.parameters);
        let bit_rate = [examined.parameters.bit_rate(), input.bit_rate()]
            .into_iter()
            .find_map(|rate| u64::try_from(rate).ok().filter(|rate| *rate > 0));
        let decoder = ffmpeg::codec::context::Context::from_parameters(examined.parameters)
            .and_then(|context| context.decoder().video())
            .map_err(|_| CopyObstacle::Unreadable)?;
        if !settings.is_eight_bit_yuv420 || !has_export_colors(&decoder) {
            return Err(CopyObstacle::Colours);
        }
        let stored_size = PictureSize {
            width_in_pixels: decoder.width(),
            height_in_pixels: decoder.height(),
        };
        if stored_size != settings.picture_size {
            return Err(CopyObstacle::PictureLayout);
        }
        let orientation = if described_size == Some(stored_size) {
            PictureOrientation::UPRIGHT
        } else {
            display_matrix::applied_orientation(examined.asked_orientation, stored_size)
        };
        Ok(Self {
            file_path: file_path.to_path_buf(),
            input,
            stream_index: examined.index,
            time_base: examined.time_base,
            start_in_stream_units: examined.start_in_stream_units,
            nominal_frame_rate: examined.nominal_frame_rate,
            frame_time_rounding: frame_time_rounding(examined.time_base),
            length_size,
            stream: CompressedVideoStream {
                codec,
                stored_size,
                orientation,
                parameter_sets,
                reorder_depth: settings.reorder_depth.or(Some(reorder_depth)),
                bit_rate_in_bits_per_second: bit_rate,
            },
            picture_ahead: None,
        })
    }

    fn failure(&self, step: &str, error: impl std::fmt::Display) -> MediaError {
        decoding_failure(&self.file_path, step, error)
    }

    /// The picture in `packet`, with the time its decoded frame would have.
    fn picture_in(&self, packet: &ffmpeg::Packet) -> Result<CompressedPicture, MediaError> {
        let changes_settings = packet.side_data().any(|side_data| {
            side_data.kind() == ffmpeg::codec::packet::side_data::Type::NewExtraData
        });
        if changes_settings {
            return Err(self.failure("copying a picture", "the video's settings change"));
        }
        let shown_at = packet
            .pts()
            .ok_or_else(|| self.failure("copying a picture", "it has no time"))?
            - self.start_in_stream_units;
        let data = packet.data().unwrap_or_default().to_vec();
        Ok(CompressedPicture {
            start: frame_time_on_grid(
                timestamp_from_stream_units(shown_at, self.time_base),
                self.nominal_frame_rate,
                self.frame_time_rounding,
            ),
            is_shown: !is_left_out(packet) && shown_at >= 0,
            is_keyframe: packet.is_key(),
            data: with_four_byte_lengths(data, self.length_size)
                .map_err(|error| self.failure("copying a picture", error))?,
        })
    }

    fn read_picture(&mut self) -> Result<Option<CompressedPicture>, MediaError> {
        let packet = self
            .input
            .packets()
            .find(|(stream, _)| stream.index() == self.stream_index)
            .map(|(_, packet)| packet);
        packet.map(|packet| self.picture_in(&packet)).transpose()
    }
}

impl CompressedVideoSource for FfmpegCompressedSource {
    fn stream(&self) -> &CompressedVideoStream {
        &self.stream
    }

    fn jump_to(&mut self, source_time: Timestamp) -> Result<(), MediaError> {
        self.picture_ahead = None;
        let stream_start = timestamp_from_stream_units(self.start_in_stream_units, self.time_base);
        let target =
            microseconds_from_timestamp(stream_start + TimeSpan::from_ticks(source_time.ticks()));
        for margin in JUMP_MARGINS_IN_MICROSECONDS {
            let earlier = target - margin;
            if self.input.seek(earlier, ..earlier).is_err() {
                break;
            }
            let picture = self.read_picture()?;
            if picture.as_ref().is_some_and(|picture| {
                picture.is_keyframe && (picture.start <= source_time || !picture.is_shown)
            }) {
                self.picture_ahead = picture;
                return Ok(());
            }
        }
        // From its first picture, which may be shown a little after the file's start.
        self.input = open_stream(&self.file_path, StreamKind::Pictures)?.0;
        Ok(())
    }

    fn next_picture(&mut self) -> Result<Option<CompressedPicture>, MediaError> {
        match self.picture_ahead.take() {
            Some(picture) => Ok(Some(picture)),
            None => self.read_picture(),
        }
    }
}
