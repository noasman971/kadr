//! Pictures copied from a video as they are compressed, without decoding them nor
//! compressing them again (decision record 0160).
//!
//! An edit often shows whole parts of its videos unchanged. Copying them is many times
//! faster than drawing and compressing them, and loses nothing. Two things make it
//! difficult, and this module deals with both, the same for every backend:
//!
//! - a compressed picture is mostly described by the ones before it: a copy can only
//!   start at a picture that stands alone, and stop where no copied picture needs
//!   a missing one ([`read_copyable_stretch`]);
//! - copied and encoded pictures share one track, whose settings (the *parameter
//!   sets*) are numbered. Each stream numbers its own from zero, so they are
//!   given other numbers, and the pictures that name them too ([`JoinedStreams`]).
//!
//! A backend only has to read compressed pictures ([`CompressedVideoSource`]) and to
//! write them between those it encodes ([`JoiningExportSink`]).

mod bits;
mod configuration_record;
mod copyable_stretch;
mod display_matrix;
mod joined_streams;
mod nal_units;
mod notes;
mod parameter_sets;
mod sequence_settings;
mod track_times;

use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::Timestamp;

#[cfg(all(feature = "mediacodec", target_os = "android"))]
pub(crate) use copyable_stretch::reorder_depth;
pub use copyable_stretch::{CopyableSearch, CopyableStretch, PicturePlace, read_copyable_stretch};
pub use display_matrix::display_matrix_of;
pub use joined_streams::JoinedStreams;
pub use nal_units::{
    length_prefixed_from_start_codes, nal_units, start_codes_from_length_prefixed,
    with_four_byte_lengths,
};
pub use sequence_settings::{ColourDescription, SequenceSettings};
pub use track_times::{DecodingTimes, TrackClock};

use crate::backend::{ExportSink, ExportSinkSettings};
use crate::error::MediaError;
use crate::export_formats::{VideoCodec, VideoQuality};

/// How a video's compressed pictures are described: what a track needs to hold them.
#[derive(Debug, Clone, PartialEq)]
pub struct CompressedVideoStream {
    /// The compression format.
    pub codec: VideoCodec,
    /// Size of the pictures as they are stored, before they are turned upright.
    pub stored_size: PictureSize,
    /// How the stored pictures are turned to be upright, as Kadr turns them when it
    /// decodes them.
    pub orientation: PictureOrientation,
    /// The settings the pictures are decoded with (VPS, SPS and PPS), each without a
    /// start code nor a length, in the order of the file's header.
    pub parameter_sets: Vec<Vec<u8>>,
    /// How many pictures may be decoded before one that is shown ahead of them, when the
    /// file says.
    pub reorder_depth: Option<usize>,
    /// The stream's average bit rate, when known: what is encoded beside the copy
    /// should not look worse.
    pub bit_rate_in_bits_per_second: Option<u64>,
}

/// One compressed picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompressedPicture {
    /// When it is shown, from the start of the file: the time
    /// [`crate::VideoFrameSource::frame_at`] gives this picture from.
    pub start: Timestamp,
    /// Whether it is shown: a file cut without compressing it again starts with pictures
    /// that only help to decode the others.
    pub is_shown: bool,
    /// Whether the file says that reading may start here.
    pub is_keyframe: bool,
    /// Its *NAL units*, each after its length written as four bytes, the most
    /// significant first.
    pub data: Vec<u8>,
}

/// Reads the compressed pictures of one file, in the order they are decoded.
pub trait CompressedVideoSource {
    /// How the pictures are compressed.
    fn stream(&self) -> &CompressedVideoStream;

    /// Goes to a keyframe shown at `source_time` or before: the last one if the file
    /// says where they are, possibly an earlier one. The next picture read is that one.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be read there.
    fn jump_to(&mut self, source_time: Timestamp) -> Result<(), MediaError>;

    /// The next picture in decoding order, `None` after the last one.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be read.
    fn next_picture(&mut self) -> Result<Option<CompressedPicture>, MediaError>;
}

/// What a file made of copied and encoded pictures holds, besides its
/// [`ExportSinkSettings`].
#[derive(Debug, Clone, PartialEq)]
pub struct JoinedVideo {
    /// The videos whose pictures are copied, all in the codec and at the size of the
    /// file, and turned alike.
    pub copied_streams: Vec<CompressedVideoStream>,
    /// How heavy the pictures copied are, those of the videos copied the longest counting
    /// the most; `None` when it is not known.
    pub copied_bits_per_second: Option<u64>,
    /// Whether some pictures are encoded too. Without any, no encoder is started.
    pub encodes_pictures: bool,
}

impl JoinedVideo {
    /// What the report says instead of the name of an encoder, in a file without a single
    /// encoded picture.
    pub const NO_ENCODER_NAME: &'static str = "copy";

    /// The size of the pictures as they are stored in a file of `settings` and how they are
    /// turned to be upright: the same for all the copied videos and the encoded pictures.
    ///
    /// # Errors
    ///
    /// Fails when the videos differ, or are not those of such a file.
    pub fn shared_layout(
        &self,
        settings: &ExportSinkSettings,
    ) -> Result<(PictureSize, PictureOrientation), String> {
        let upright_size = PictureSize {
            width_in_pixels: settings.width_in_pixels,
            height_in_pixels: settings.height_in_pixels,
        };
        let orientation = self
            .copied_streams
            .first()
            .map_or(PictureOrientation::UPRIGHT, |stream| stream.orientation);
        let stored_size = orientation.turned_size(upright_size);
        let is_alike = self.copied_streams.iter().all(|stream| {
            stream.codec == settings.video_codec
                && stream.stored_size == stored_size
                && stream.orientation == orientation
        });
        if !is_alike {
            return Err("the videos to copy differ in codec, size or orientation".to_string());
        }
        Ok((stored_size, orientation))
    }

    /// The quality of the encoded pictures: as `settings` asks, but never fewer bits than
    /// the copied ones have on average, or the picture would visibly get worse where an
    /// encoded stretch starts.
    pub fn quality_beside_copies(&self, settings: &ExportSinkSettings) -> VideoQuality {
        let copied = self
            .copied_bits_per_second
            .unwrap_or(0)
            .min(VideoQuality::MAXIMUM_CUSTOM_BITS_PER_SECOND);
        if copied > settings.video_bits_per_second() {
            VideoQuality::CustomBitRate {
                bits_per_second: copied,
            }
        } else {
            settings.video_quality
        }
    }

    /// The most pictures that may be decoded before one shown ahead of them, among the
    /// copied ones.
    pub fn reorder_depth_of_copies(&self) -> usize {
        self.copied_streams
            .iter()
            .filter_map(|stream| stream.reorder_depth)
            .max()
            .unwrap_or(0)
    }
}

/// An output file whose pictures are partly copied, partly encoded. They come in the
/// order they are shown, but for the copied ones of a stretch, in decoding order.
pub trait JoiningExportSink: ExportSink {
    /// The next frame given to [`ExportSink::write_video_frame`] is frame `frame_index`
    /// of the video: those before it were copied.
    ///
    /// # Errors
    ///
    /// Fails when the encoder cannot start again as it did for the first frames.
    fn encode_from_frame(&mut self, frame_index: u64) -> Result<(), MediaError>;

    /// Adds a picture of the video `stream_index` (among
    /// [`JoinedVideo::copied_streams`]), shown from `start` in the file.
    ///
    /// # Errors
    ///
    /// Fails when the picture cannot be copied, or the file cannot be written.
    fn write_copied_picture(
        &mut self,
        stream_index: usize,
        picture: &CompressedPicture,
        start: Timestamp,
    ) -> Result<(), MediaError>;
}

/// Why a file's pictures cannot be copied as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CopyObstacle {
    /// This backend cannot copy pictures.
    NotSupportedHere,
    /// The file cannot be opened, or is damaged.
    Unreadable,
    /// The file is not an MP4 or MOV file, whose header lists every picture.
    FileFormat,
    /// Its pictures are compressed in a format Kadr does not write.
    Compression,
    /// Its colours are not those of an export (HDR, 10 bits, another colour standard):
    /// they are converted when it is decoded.
    Colours,
    /// Its pictures are stored in a way Kadr does not copy (interlaced, with an alpha
    /// channel, in several layers, with pixels that are not square).
    PictureLayout,
}

impl std::fmt::Display for CopyObstacle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::NotSupportedHere => "copying pictures is not available on this device",
            Self::Unreadable => "it cannot be read",
            Self::FileFormat => "it is not an MP4 or MOV file",
            Self::Compression => "it is compressed neither in H.264 nor in HEVC",
            Self::Colours => "its colours are converted for the export",
            Self::PictureLayout => "its pictures are stored in an unusual way",
        })
    }
}
