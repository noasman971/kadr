//! What the decoders and encoders of the Android backend share: the names of
//! format entries, reading picture layouts and colour entries from a format,
//! starting a decoder, and the synchronous "give a sample, take a result" loop of
//! `MediaCodec`.
//!
//! Codecs run in synchronous mode: Kadr asks for a free input buffer, fills it,
//! then asks for a finished output buffer, with short timeouts. A codec that
//! makes no progress for ten seconds is reported as stuck instead of blocking the
//! export forever ([`StallWatch`]).

use std::time::Duration;

use ndk::media::media_codec::{
    DequeuedInputBufferResult, DequeuedOutputBufferInfoResult, MediaCodec, MediaCodecDirection,
    OutputBuffer,
};
use ndk::media::media_format::MediaFormat;
use ndk::native_window::NativeWindow;

pub(crate) use super::codec_waiting::{CODEC_POLL_TIMEOUT, StallWatch};
use super::codec_waiting::{StartFailure, start_with_retries};
use super::color_tags::ColorEntries;
use super::extractor::MediaExtractor;
use super::picture_layout::{
    COLOR_FORMAT_YUV420_FLEXIBLE, COLOR_FORMAT_YUV420_SEMI_PLANAR, CropRectangle,
    PictureBufferLayout, PictureFormatEntries, PictureLayoutError,
};
use super::reading_report::DescribedOutput;
use super::software_decoding::{DecoderChoice, software_decoder_names};
use super::system_messages::receive_system_messages;
use crate::compressed_video::{length_prefixed_from_start_codes, nal_units};

/// Format entry: the codec type, for example `video/avc`.
pub(crate) const KEY_MIME: &str = "mime";
/// Format entries: the set-up data a decoder needs, in one or two parts (the settings of
/// the sequence then those of the pictures in H.264, all of them together in HEVC).
pub(crate) const KEY_SET_UP_DATA: [&str; 2] = ["csd-0", "csd-1"];
/// Format entry: picture width.
pub(crate) const KEY_WIDTH: &str = "width";
/// Format entry: picture height.
pub(crate) const KEY_HEIGHT: &str = "height";
/// Format entry: how pixels are stored (see `picture_layout`).
pub(crate) const KEY_COLOR_FORMAT: &str = "color-format";
/// Format entry: bytes from one row to the next.
const KEY_STRIDE: &str = "stride";
/// Format entry: rows from the Y plane to the colour planes.
const KEY_SLICE_HEIGHT: &str = "slice-height";
/// Format entry: the visible part of the coded picture (inclusive bounds).
const KEY_CROP: &str = "crop";
/// Format entry: the exact layout, as a `MediaImage2` structure.
const KEY_IMAGE_DATA: &str = "image-data";
/// Format entry (Codec 2, Android 10 and later): the layout of byte buffers when
/// `color-format` is flexible and no `image-data` describes it.
const KEY_BYTE_BUFFER_COLOR_FORMAT: &str = "android._color-format";
/// Format entry: `MediaFormat.COLOR_STANDARD_*`.
pub(crate) const KEY_COLOR_STANDARD: &str = "color-standard";
/// Format entry: `MediaFormat.COLOR_RANGE_*`.
pub(crate) const KEY_COLOR_RANGE: &str = "color-range";
/// Format entry: `MediaFormat.COLOR_TRANSFER_*`.
pub(crate) const KEY_COLOR_TRANSFER: &str = "color-transfer";
/// Format entry: the clockwise turn that shows a video track's pictures upright.
pub(crate) const KEY_ROTATION: &str = "rotation-degrees";
/// Format entry: duration of the track, in microseconds.
pub(crate) const KEY_DURATION: &str = "durationUs";
/// Format entry: samples the decoder skips at the start (an AAC encoder's priming,
/// read from the MP4 edit list, or an MP3 encoder's delay, from the LAME tag).
pub(crate) const KEY_ENCODER_DELAY: &str = "encoder-delay";
/// Format entry: samples the decoder leaves out at the end (an MP3 encoder's
/// padding, from the LAME tag).
pub(crate) const KEY_ENCODER_PADDING: &str = "encoder-padding";
/// The MIME type of MP3 tracks.
pub(crate) const MP3_MIME_TYPE: &str = "audio/mpeg";
/// Format entry: frames per second (a whole number in files, any number for encoders).
pub(crate) const KEY_FRAME_RATE: &str = "frame-rate";
/// Format entry: samples per second.
pub(crate) const KEY_SAMPLE_RATE: &str = "sample-rate";
/// Format entry: number of sound channels.
pub(crate) const KEY_CHANNEL_COUNT: &str = "channel-count";
/// Format entry: how decoded sound samples are stored (`AudioFormat.ENCODING_*`).
pub(crate) const KEY_PCM_ENCODING: &str = "pcm-encoding";
/// Format entry: target bit rate of an encoder.
pub(crate) const KEY_BIT_RATE: &str = "bitrate";
/// Format entry: seconds between two keyframes.
pub(crate) const KEY_KEYFRAME_INTERVAL: &str = "i-frame-interval";
/// Format entry: AAC profile (`MediaCodecInfo.CodecProfileLevel.AACObject*`).
pub(crate) const KEY_AAC_PROFILE: &str = "aac-profile";
/// Format entry: a video track's profile (`MediaCodecInfo.CodecProfileLevel`).
pub(crate) const KEY_PROFILE: &str = "profile";
/// Format entry: largest input buffer an encoder must accept.
pub(crate) const KEY_MAXIMUM_INPUT_SIZE: &str = "max-input-size";

/// `AMEDIACODEC_BUFFER_FLAG_KEY_FRAME`: a picture decoding may start at.
pub(crate) const BUFFER_FLAG_KEY_FRAME: u32 = 1;
/// `AMEDIACODEC_BUFFER_FLAG_CODEC_CONFIG`: set-up data, not a sample.
pub(crate) const BUFFER_FLAG_CODEC_CONFIG: u32 = 2;
/// `AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM`.
pub(crate) const BUFFER_FLAG_END_OF_STREAM: u32 = 4;

/// Describes a failed `MediaCodec` call.
pub(crate) fn codec_failure(step: &str, error: impl std::fmt::Display) -> String {
    format!("{step}: {error}")
}

/// A positive whole-number entry as a size, when present.
fn positive_size_entry(format: &MediaFormat, key: &str) -> Option<usize> {
    format
        .i32(key)
        .and_then(|value| usize::try_from(value).ok())
        .filter(|value| *value > 0)
}

/// The codec type of a track, for example `video/avc` or `audio/mp4a-latm`.
pub(crate) fn mime_type_of(format: &mut MediaFormat) -> Option<String> {
    format.str(KEY_MIME).map(str::to_owned)
}

/// Creates, configures and starts a decoder for a track, asking again for about a
/// second when it refuses: phones run few codecs at once.
///
/// # Errors
///
/// Fails when Android has no decoder for the track's codec, or it cannot start.
pub(crate) fn start_decoder(track_format: &mut MediaFormat) -> Result<MediaCodec, String> {
    start_with_retries(
        || start_decoder_once(track_format, DecoderChoice::Phone, None),
        std::thread::sleep,
    )
}

/// Creates, configures and starts a decoder for a track, or says why it did not. A
/// decoder that refuses is closed before this returns. With a `window`, the pictures
/// are shown on it instead of being given in memory.
///
/// # Errors
///
/// Fails when Android has no such decoder for the track's codec, or it cannot start.
pub(crate) fn start_decoder_once(
    track_format: &mut MediaFormat,
    choice: DecoderChoice,
    window: Option<&NativeWindow>,
) -> Result<MediaCodec, StartFailure> {
    let mime_type = mime_type_of(track_format).ok_or_else(|| {
        StartFailure::NoSuchCodec("the track does not say which codec it uses".to_string())
    })?;
    receive_system_messages();
    let decoder = match choice {
        DecoderChoice::Phone => MediaCodec::from_decoder_type(&mime_type),
        DecoderChoice::Software => software_decoder_names(&mime_type)
            .iter()
            .find_map(|name| MediaCodec::from_codec_name(name)),
    }
    .ok_or_else(|| {
        StartFailure::NoSuchCodec(format!("this phone has no decoder for {mime_type}"))
    })?;
    decoder
        .configure(track_format, window, MediaCodecDirection::Decoder)
        .map_err(|error| StartFailure::Refused(codec_failure("setting up the decoder", error)))?;
    decoder
        .start()
        .map_err(|error| StartFailure::Refused(codec_failure("starting the decoder", error)))?;
    Ok(decoder)
}

/// The layout of the pictures a decoder's format describes.
///
/// # Errors
///
/// Fails when the layout is not one Kadr can read.
pub(crate) fn picture_layout_of(
    format: &MediaFormat,
) -> Result<PictureBufferLayout, PictureLayoutError> {
    let entries = PictureFormatEntries {
        width: positive_size_entry(format, KEY_WIDTH).unwrap_or(0),
        height: positive_size_entry(format, KEY_HEIGHT).unwrap_or(0),
        color_format: format.i32(KEY_COLOR_FORMAT).unwrap_or(0),
        byte_buffer_color_format: format.i32(KEY_BYTE_BUFFER_COLOR_FORMAT),
        stride: positive_size_entry(format, KEY_STRIDE),
        slice_height: positive_size_entry(format, KEY_SLICE_HEIGHT),
    };
    PictureBufferLayout::from_format(entries, format.buffer(KEY_IMAGE_DATA))
}

/// What a decoder's format says of its pictures, for the log.
pub(crate) fn described_output_of(format: &MediaFormat) -> DescribedOutput {
    DescribedOutput {
        color_format: format.i32(KEY_COLOR_FORMAT),
        byte_buffer_color_format: format.i32(KEY_BYTE_BUFFER_COLOR_FORMAT),
        has_image_data: format.buffer(KEY_IMAGE_DATA).is_some(),
        colors: color_entries_of(format),
    }
}

/// The colour format to ask `encoder` to take pictures in.
///
/// "Any layout" (flexible) lets the phone's own encoder say which it prefers. Android's
/// must be told: on a phone of Android 17 it answered with one layout (planar) and read
/// another (semi-planar), and the colours it wrote were scrambled.
pub(crate) fn input_color_format_for(encoder: &MediaCodec) -> i32 {
    let is_androids_own = encoder
        .name()
        .is_ok_and(|name| name.starts_with("c2.android.") || name.starts_with("OMX.google."));
    if is_androids_own {
        COLOR_FORMAT_YUV420_SEMI_PLANAR
    } else {
        COLOR_FORMAT_YUV420_FLEXIBLE
    }
}

/// The layout an encoder's format expects pictures in.
///
/// # Errors
///
/// Fails when the layout is not one Kadr can write.
pub(crate) fn encoder_picture_layout_of(
    format: &MediaFormat,
) -> Result<PictureBufferLayout, PictureLayoutError> {
    picture_layout_of(format)?.for_an_encoder()
}

/// The visible part of the pictures: the `crop` entry, or the whole coded picture.
pub(crate) fn crop_of(format: &MediaFormat, layout: &PictureBufferLayout) -> CropRectangle {
    format
        .rect(KEY_CROP)
        .and_then(|(left, top, right, bottom)| {
            CropRectangle::from_inclusive_bounds(left, top, right, bottom)
        })
        .unwrap_or_else(|| CropRectangle::whole_picture(layout.coded_width, layout.coded_height))
}

/// The size of what is shown of a decoder's pictures, whatever their layout.
pub(crate) fn shown_size_of(format: &MediaFormat) -> Option<(usize, usize)> {
    let cropped = format
        .rect(KEY_CROP)
        .and_then(|(left, top, right, bottom)| {
            CropRectangle::from_inclusive_bounds(left, top, right, bottom)
        })
        .map(|crop| (crop.width, crop.height));
    let whole = || {
        Some((
            usize::try_from(format.i32(KEY_WIDTH)?).ok()?,
            usize::try_from(format.i32(KEY_HEIGHT)?).ok()?,
        ))
    };
    cropped.or_else(whole)
}

/// The colour entries of a track's or a decoder's format.
pub(crate) fn color_entries_of(format: &MediaFormat) -> ColorEntries {
    ColorEntries {
        standard: format.i32(KEY_COLOR_STANDARD),
        range: format.i32(KEY_COLOR_RANGE),
        transfer: format.i32(KEY_COLOR_TRANSFER),
    }
}

/// The settings H.264 or HEVC pictures are decoded with, from a track's or an encoder's
/// format, each set apart. Empty when the format has none.
///
/// # Errors
///
/// Fails when they are damaged.
pub(crate) fn parameter_sets_of(format: &MediaFormat) -> Result<Vec<Vec<u8>>, String> {
    let mut sets = Vec::new();
    for key in KEY_SET_UP_DATA {
        if let Some(data) = format.buffer(key) {
            sets.extend(parameter_sets_in(data)?);
        }
    }
    Ok(sets)
}

/// The sets of settings in `data`, each after a start code, as Android gives them.
///
/// # Errors
///
/// Fails when they are damaged.
pub(crate) fn parameter_sets_in(data: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let sets = length_prefixed_from_start_codes(data)?;
    nal_units(&sets)
        .map(|set| set.map(<[u8]>::to_vec))
        .collect()
}

/// The memory of a codec's buffer, as `buffer_memory` gives it.
///
/// Android may take a codec back for another app at any moment. It then answers with
/// an error code where a buffer's number is expected, and the `ndk` crate, which
/// takes it for a number, panics when the memory of that buffer is asked for: said
/// here as the failure it is, so that the codec is replaced.
///
/// # Errors
///
/// Fails when the codec no longer has that buffer.
pub(crate) fn codec_memory<Memory>(
    buffer_memory: impl FnOnce() -> Memory,
) -> Result<Memory, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(buffer_memory))
        .map_err(|_| "the phone took the codec back".to_string())
}

/// What feeding a decoder did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FeedOutcome {
    /// One compressed sample was handed over.
    SampleGiven,
    /// The file is finished; the decoder was told so.
    EndOfStreamGiven,
    /// The decoder had no free input buffer.
    DecoderBusy,
}

/// Hands the extractor's current sample to the decoder and moves to the next.
///
/// # Errors
///
/// Fails when the sample cannot be read or the decoder refuses it.
pub(crate) fn feed_decoder(
    decoder: &MediaCodec,
    extractor: &mut MediaExtractor,
) -> Result<FeedOutcome, String> {
    let mut input_buffer = match decoder
        .dequeue_input_buffer(Duration::ZERO)
        .map_err(|error| codec_failure("waiting for the decoder", error))?
    {
        DequeuedInputBufferResult::Buffer(input_buffer) => input_buffer,
        DequeuedInputBufferResult::TryAgainLater => return Ok(FeedOutcome::DecoderBusy),
    };
    let sample = extractor.read_sample(codec_memory(|| input_buffer.buffer_mut())?)?;
    match sample {
        Some(sample) => {
            // The NDK takes the time unsigned but MediaCodec keeps it signed: a
            // negative time (the samples an edit list moves before zero) goes
            // through as its two's complement and comes back out negative.
            let presentation_time = sample.presentation_time_in_microseconds.cast_unsigned();
            decoder
                .queue_input_buffer(input_buffer, 0, sample.size_in_bytes, presentation_time, 0)
                .map_err(|error| codec_failure("giving a sample to the decoder", error))?;
            extractor.advance();
            Ok(FeedOutcome::SampleGiven)
        }
        None => {
            decoder
                .queue_input_buffer(input_buffer, 0, 0, 0, BUFFER_FLAG_END_OF_STREAM)
                .map_err(|error| codec_failure("ending the decoder's input", error))?;
            Ok(FeedOutcome::EndOfStreamGiven)
        }
    }
}

/// What a decoder or encoder produced.
pub(crate) enum CodecOutput<'codec> {
    /// A finished buffer: a picture, sound, or compressed data.
    Buffer(OutputBuffer<'codec>),
    /// The format of the next buffers changed: read it with `output_format()`.
    FormatChanged,
    /// Nothing ready within the timeout.
    NothingYet,
}

/// Waits up to `timeout` for the next output of `codec`.
///
/// # Errors
///
/// Fails when the codec reports an error.
pub(crate) fn next_output(
    codec: &MediaCodec,
    timeout: Duration,
) -> Result<CodecOutput<'_>, String> {
    match codec
        .dequeue_output_buffer(timeout)
        .map_err(|error| codec_failure("waiting for the codec's output", error))?
    {
        DequeuedOutputBufferInfoResult::Buffer(buffer) => Ok(CodecOutput::Buffer(buffer)),
        DequeuedOutputBufferInfoResult::OutputFormatChanged => Ok(CodecOutput::FormatChanged),
        DequeuedOutputBufferInfoResult::TryAgainLater
        | DequeuedOutputBufferInfoResult::OutputBuffersChanged => Ok(CodecOutput::NothingYet),
    }
}
