//! What `ffmpeg-next` does not offer to read a stream's pictures as they are compressed,
//! and to describe a track made of several streams (decision record 0160).
//!
//! This module reads and writes FFmpeg's own structures and opts out of the workspace's
//! `unsafe` ban for that. The rules it relies on: a stream belongs to a context that a
//! `Stream`, `StreamMut`, `Parameters` or `Packet` borrows or owns, FFmpeg allocates a
//! `codecpar` with every stream, and the bytes that go with it (`extradata`, side data)
//! are allocated by FFmpeg's functions, which FFmpeg frees with the rest.

#![allow(unsafe_code)]

use std::ptr;

use ffmpeg_next as ffmpeg;
use ffmpeg_next::codec::Parameters;
use ffmpeg_next::ffi;
use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;

use crate::export_formats::VideoCodec;

/// One, and one for the last number, as a display matrix writes them.
const MATRIX_ONE: i32 = 1 << 16;
const MATRIX_LAST_ONE: i32 = 1 << 30;

/// The settings that go with a stream: an `avcC` or `hvcC` record in an MP4 file, or
/// settings after start codes.
pub(super) fn extradata_of(parameters: &Parameters) -> &[u8] {
    // SAFETY: `parameters` owns or keeps alive the structure it points to, whose
    // `extradata` is null or holds `extradata_size` bytes for as long.
    unsafe {
        let parameters = &*parameters.as_ptr();
        match usize::try_from(parameters.extradata_size) {
            Ok(size) if size > 0 && !parameters.extradata.is_null() => {
                std::slice::from_raw_parts(parameters.extradata, size)
            }
            _ => &[],
        }
    }
}

/// How many pictures FFmpeg found out of order when it examined the stream.
pub(super) fn reorder_depth_of(parameters: &Parameters) -> usize {
    // SAFETY: `parameters` owns or keeps alive the structure it points to.
    let depth = unsafe { (*parameters.as_ptr()).video_delay };
    usize::try_from(depth).unwrap_or(0)
}

/// Whether a packet only helps to decode the others: the file starts being shown later.
pub(super) fn is_left_out(packet: &ffmpeg::Packet) -> bool {
    use ffmpeg::packet::Ref as _;
    // SAFETY: `packet` owns the structure it points to.
    let flags = unsafe { (*packet.as_ptr()).flags };
    flags & ffi::AV_PKT_FLAG_DISCARD != 0
}

/// What a joined track is.
pub(super) struct JoinedTrack<'track> {
    pub(super) codec: VideoCodec,
    /// Size of the pictures as they are stored.
    pub(super) stored_size: PictureSize,
    /// How they are turned to be upright.
    pub(super) orientation: PictureOrientation,
    /// The settings of all its streams (`avcC` or `hvcC`).
    pub(super) configuration_record: &'track [u8],
    pub(super) reorder_depth: usize,
}

/// Describes `stream`, just added to a file, as `track`: 8-bit YUV 4:2:0 pictures in
/// BT.709.
pub(super) fn describe_joined_track(
    stream: &mut ffmpeg::format::stream::StreamMut<'_>,
    track: &JoinedTrack<'_>,
) -> Result<(), String> {
    let codec_id = match track.codec {
        VideoCodec::H264 => ffi::AVCodecID::AV_CODEC_ID_H264,
        VideoCodec::Hevc => ffi::AVCodecID::AV_CODEC_ID_HEVC,
    };
    let to_c_int = |number: u32| i32::try_from(number).map_err(|error| error.to_string());
    let (width, height) = (
        to_c_int(track.stored_size.width_in_pixels)?,
        to_c_int(track.stored_size.height_in_pixels)?,
    );
    let record_size =
        i32::try_from(track.configuration_record.len()).map_err(|error| error.to_string())?;
    let padding = ffi::AV_INPUT_BUFFER_PADDING_SIZE as usize;
    // SAFETY: `stream` is borrowed mutably with its context, and FFmpeg allocated its
    // `codecpar`. `av_mallocz` gives zeroed memory with the padding FFmpeg asks for, that
    // is owned by `codecpar` from then on; nothing was in `extradata` before, since the
    // stream was just added without parameters.
    unsafe {
        let parameters = (*stream.as_mut_ptr())
            .codecpar
            .as_mut()
            .ok_or("the video track has no description")?;
        let extradata = ffi::av_mallocz(track.configuration_record.len() + padding).cast::<u8>();
        if extradata.is_null() {
            return Err("no memory is left".to_string());
        }
        ptr::copy_nonoverlapping(
            track.configuration_record.as_ptr(),
            extradata,
            track.configuration_record.len(),
        );
        ffi::av_freep((&raw mut parameters.extradata).cast());
        parameters.extradata = extradata;
        parameters.extradata_size = record_size;
        parameters.codec_type = ffi::AVMediaType::AVMEDIA_TYPE_VIDEO;
        parameters.codec_id = codec_id;
        parameters.format = ffi::AVPixelFormat::AV_PIX_FMT_YUV420P as i32;
        parameters.width = width;
        parameters.height = height;
        parameters.sample_aspect_ratio = ffi::AVRational { num: 1, den: 1 };
        parameters.color_range = ffi::AVColorRange::AVCOL_RANGE_MPEG;
        parameters.color_primaries = ffi::AVColorPrimaries::AVCOL_PRI_BT709;
        parameters.color_trc = ffi::AVColorTransferCharacteristic::AVCOL_TRC_BT709;
        parameters.color_space = ffi::AVColorSpace::AVCOL_SPC_BT709;
        parameters.video_delay = i32::try_from(track.reorder_depth).unwrap_or(0);
        if !track.orientation.is_upright() {
            let side_data = ffi::av_packet_side_data_new(
                &raw mut parameters.coded_side_data,
                &raw mut parameters.nb_coded_side_data,
                ffi::AVPacketSideDataType::AV_PKT_DATA_DISPLAYMATRIX,
                size_of::<[i32; 9]>(),
                0,
            );
            let data = side_data
                .as_ref()
                .map(|side_data| side_data.data)
                .filter(|data| !data.is_null())
                .ok_or("the video's rotation cannot be written")?;
            let matrix = display_matrix_of(track.orientation);
            ptr::copy_nonoverlapping(matrix.as_ptr().cast::<u8>(), data, size_of_val(&matrix));
        }
    }
    Ok(())
}

/// The matrix that asks a player to turn pictures by `orientation`: the reverse of what
/// `display_matrix.rs` reads.
fn display_matrix_of(orientation: PictureOrientation) -> [i32; 9] {
    let direction = |is_flipped: bool| if is_flipped { -MATRIX_ONE } else { MATRIX_ONE };
    let horizontal = direction(orientation.is_flipped_horizontally);
    let vertical = direction(orientation.is_flipped_vertically);
    if orientation.is_transposed {
        [0, vertical, 0, horizontal, 0, 0, 0, 0, MATRIX_LAST_ONE]
    } else {
        [horizontal, 0, 0, 0, vertical, 0, 0, 0, MATRIX_LAST_ONE]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ffmpeg::display_matrix::orientation_from_matrix_bytes;

    #[test]
    fn the_matrix_written_is_the_one_read() {
        for flags in 0..8 {
            let orientation = PictureOrientation {
                is_transposed: flags & 1 != 0,
                is_flipped_horizontally: flags & 2 != 0,
                is_flipped_vertically: flags & 4 != 0,
            };
            let bytes: Vec<u8> = display_matrix_of(orientation)
                .iter()
                .flat_map(|number| number.to_ne_bytes())
                .collect();
            assert_eq!(orientation_from_matrix_bytes(&bytes), Some(orientation));
        }
    }
}
