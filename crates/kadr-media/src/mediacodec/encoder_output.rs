//! Taking what the phone's encoders give back, and giving them more without ever waiting
//! for each other: shared by the files Android's MP4 writer makes (`mp4_sink`) and by
//! those with copied pictures (`joined_sink`).

use std::time::Duration;

use ndk::media::media_codec::{DequeuedInputBufferResult, InputBuffer, MediaCodec};
use ndk::media::media_format::MediaFormat;

use super::codec_support::{
    BUFFER_FLAG_CODEC_CONFIG, BUFFER_FLAG_END_OF_STREAM, CodecOutput, StallWatch, codec_failure,
    codec_memory, next_output,
};

/// Something an encoder gave back.
pub(super) enum Encoded<'encoder> {
    /// The description of its output, its set-up data included: once, before the samples.
    Format(&'encoder MediaFormat),
    /// The set-up data alone, which most encoders give before their first sample too.
    SetUpData(&'encoder [u8]),
    /// A compressed picture or frame of sound.
    Sample {
        /// Its bytes.
        data: &'encoder [u8],
        /// The time the encoder gives it.
        presentation_time_in_microseconds: i64,
        /// Android's flags for it, "end of the stream" left out.
        flags: u32,
    },
}

/// Gives `take` everything `encoder` has finished, waiting up to `timeout` for more.
/// Returns whether it reached the end of its stream.
///
/// # Errors
///
/// Fails when the encoder does, or when `take` does.
pub(super) fn drain_encoder(
    encoder: &MediaCodec,
    timeout: Duration,
    mut take: impl FnMut(Encoded<'_>) -> Result<(), String>,
) -> Result<bool, String> {
    loop {
        let buffer = match next_output(encoder, timeout)? {
            CodecOutput::Buffer(buffer) => buffer,
            CodecOutput::FormatChanged => {
                take(Encoded::Format(&encoder.output_format()))?;
                continue;
            }
            CodecOutput::NothingYet => return Ok(false),
        };
        let information = *buffer.info();
        let flags = information.flags();
        if information.size() > 0 {
            let offset = usize::try_from(information.offset()).unwrap_or(0);
            let size = usize::try_from(information.size()).unwrap_or(0);
            let data = codec_memory(|| buffer.buffer())?
                .get(offset..offset + size)
                .unwrap_or_default();
            take(if flags & BUFFER_FLAG_CODEC_CONFIG != 0 {
                Encoded::SetUpData(data)
            } else {
                Encoded::Sample {
                    data,
                    presentation_time_in_microseconds: information.presentation_time_us(),
                    flags: flags & !BUFFER_FLAG_END_OF_STREAM,
                }
            })?;
        }
        encoder
            .release_output_buffer(buffer, false)
            .map_err(|error| codec_failure("handing a buffer back to the encoder", error))?;
        if flags & BUFFER_FLAG_END_OF_STREAM != 0 {
            return Ok(true);
        }
    }
}

/// Waits for a free input buffer of `encoder`, calling `while_waiting` (which
/// writes the encoders' output, so they never block each other) in between.
pub(super) fn wait_for_input_buffer<'codec>(
    encoder: &'codec MediaCodec,
    mut while_waiting: impl FnMut() -> Result<(), String>,
) -> Result<InputBuffer<'codec>, String> {
    let stall_watch = StallWatch::new();
    loop {
        match encoder
            .dequeue_input_buffer(Duration::ZERO)
            .map_err(|error| codec_failure("waiting for an encoder", error))?
        {
            DequeuedInputBufferResult::Buffer(buffer) => return Ok(buffer),
            DequeuedInputBufferResult::TryAgainLater => {
                while_waiting()?;
                stall_watch.check("waiting for an encoder")?;
            }
        }
    }
}

/// A presentation time as MediaCodec takes it (never negative).
pub(super) fn unsigned_time(presentation_time_in_microseconds: i64) -> u64 {
    u64::try_from(presentation_time_in_microseconds).unwrap_or(0)
}
