//! The AAC encoder of the phone, and the sound given to it one frame at a time: shared by
//! every file with AAC sound, whoever writes the file (`mp4_sink`, `joined_sink`).

use ndk::media::media_codec::{MediaCodec, MediaCodecDirection};
use ndk::media::media_format::MediaFormat;

use super::codec_support::{
    BUFFER_FLAG_END_OF_STREAM, KEY_AAC_PROFILE, KEY_BIT_RATE, KEY_CHANNEL_COUNT,
    KEY_MAXIMUM_INPUT_SIZE, KEY_MIME, KEY_SAMPLE_RATE, codec_failure, codec_memory,
};
use super::encoder_output::{unsigned_time, wait_for_input_buffer};
use super::media_time::sample_start_in_microseconds;
use super::pcm::encode_signed_16_bit;
use super::system_messages::receive_system_messages;
use crate::audio_buffer::{AudioBuffer, STEREO_CHANNEL_COUNT};
use crate::error::MediaError;

/// The AAC codec type.
pub(super) const AAC_MIME_TYPE: &str = "audio/mp4a-latm";
/// AAC bit rate for stereo.
const AUDIO_BIT_RATE: i32 = 192_000;
/// `MediaCodecInfo.CodecProfileLevel.AACObjectLC`: AAC Low Complexity.
const AAC_LOW_COMPLEXITY_PROFILE: i32 = 2;
/// Android's own AAC encoders (Codec 2 since Android 10, OpenMAX before): their
/// delay is the one the sound frames are stamped with (`aac_timing`).
const KNOWN_DELAY_AAC_ENCODERS: [&str; 2] = ["c2.android.aac.encoder", "OMX.google.aac.encoder"];
/// Sound is given to the AAC encoder in pieces of this many samples per channel
/// (one AAC frame).
const AUDIO_SAMPLES_PER_INPUT: usize = 1_024;
/// Bytes of 16-bit stereo for one input piece, plus room.
const AUDIO_MAXIMUM_INPUT_SIZE: i32 =
    (AUDIO_SAMPLES_PER_INPUT * STEREO_CHANNEL_COUNT * 2 * 2) as i32;

/// The sound's half of a file: the AAC encoder, and the sound waiting to fill
/// its next input piece.
pub(super) struct SoundInput {
    audio_encoder: MediaCodec,
    audio_sample_rate_in_hertz: u32,
    pending_interleaved_samples: Vec<f32>,
    written_sample_count: u64,
}

impl SoundInput {
    /// Opens and starts the AAC encoder.
    pub(super) fn open(audio_sample_rate_in_hertz: u32) -> Result<Self, String> {
        Ok(Self {
            audio_encoder: open_audio_encoder(audio_sample_rate_in_hertz)?,
            audio_sample_rate_in_hertz,
            pending_interleaved_samples: Vec::new(),
            written_sample_count: 0,
        })
    }

    /// The AAC encoder, whose output is to be written.
    pub(super) fn encoder(&self) -> &MediaCodec {
        &self.audio_encoder
    }

    /// Samples per second of the file's sound.
    pub(super) fn sample_rate_in_hertz(&self) -> u32 {
        self.audio_sample_rate_in_hertz
    }

    /// Samples per channel given to the encoder so far.
    pub(super) fn written_sample_count(&self) -> u64 {
        self.written_sample_count
    }

    /// Checks that `audio` is at the file's sample rate.
    pub(super) fn check_sample_rate(&self, audio: &AudioBuffer) -> Result<(), MediaError> {
        if audio.sample_rate_in_hertz() == self.audio_sample_rate_in_hertz {
            return Ok(());
        }
        Err(MediaError::InvalidRequest {
            reason: format!(
                "the sound is at {} Hz but the file is at {} Hz",
                audio.sample_rate_in_hertz(),
                self.audio_sample_rate_in_hertz
            ),
        })
    }

    /// Samples per channel waiting for a whole input piece.
    pub(super) fn pending_samples_per_channel(&self) -> u64 {
        (self.pending_interleaved_samples.len() / STEREO_CHANNEL_COUNT) as u64
    }

    /// Adds sound, and gives the encoder each whole piece of it. While the encoder is
    /// busy, `write_output` writes what it (its argument) and any other have finished.
    pub(super) fn add_samples(
        &mut self,
        interleaved_samples: &[f32],
        mut write_output: impl FnMut(&MediaCodec) -> Result<(), String>,
    ) -> Result<(), String> {
        self.pending_interleaved_samples
            .extend_from_slice(interleaved_samples);
        while self.pending_interleaved_samples.len()
            >= AUDIO_SAMPLES_PER_INPUT * STEREO_CHANNEL_COUNT
        {
            self.encode_piece(AUDIO_SAMPLES_PER_INPUT, false, &mut write_output)?;
        }
        Ok(())
    }

    /// Gives the next `samples_per_channel` samples of the pending sound to the
    /// AAC encoder, marked as the end of the sound when `is_last`.
    pub(super) fn encode_piece(
        &mut self,
        samples_per_channel: usize,
        is_last: bool,
        mut write_output: impl FnMut(&MediaCodec) -> Result<(), String>,
    ) -> Result<(), String> {
        let piece: Vec<f32> = self
            .pending_interleaved_samples
            .drain(..samples_per_channel * STEREO_CHANNEL_COUNT)
            .collect();
        let bytes = encode_signed_16_bit(&piece);
        let presentation_time = sample_start_in_microseconds(
            self.written_sample_count,
            self.audio_sample_rate_in_hertz,
        );
        let flags = if is_last {
            BUFFER_FLAG_END_OF_STREAM
        } else {
            0
        };
        let audio_encoder = &self.audio_encoder;
        let mut input = wait_for_input_buffer(audio_encoder, || write_output(audio_encoder))?;
        let slots = codec_memory(|| input.buffer_mut())?;
        if bytes.len() > slots.len() {
            return Err(format!(
                "the AAC encoder's input buffer holds {} bytes, {} are needed",
                slots.len(),
                bytes.len()
            ));
        }
        for (slot, byte) in slots.iter_mut().zip(&bytes) {
            slot.write(*byte);
        }
        audio_encoder
            .queue_input_buffer(
                input,
                0,
                bytes.len(),
                unsigned_time(presentation_time),
                flags,
            )
            .map_err(|error| codec_failure("giving sound to the encoder", error))?;
        self.written_sample_count += samples_per_channel as u64;
        Ok(())
    }
}

/// Whether this phone has an AAC encoder (every Android phone should).
pub(super) fn has_aac_encoder() -> bool {
    KNOWN_DELAY_AAC_ENCODERS
        .iter()
        .any(|name| MediaCodec::from_codec_name(name).is_some())
        || MediaCodec::from_encoder_type(AAC_MIME_TYPE).is_some()
}

/// Opens and starts the AAC encoder.
fn open_audio_encoder(audio_sample_rate_in_hertz: u32) -> Result<MediaCodec, String> {
    let mut format = MediaFormat::new();
    format.set_str(KEY_MIME, AAC_MIME_TYPE);
    format.set_i32(KEY_SAMPLE_RATE, audio_sample_rate_in_hertz as i32);
    format.set_i32(KEY_CHANNEL_COUNT, STEREO_CHANNEL_COUNT as i32);
    format.set_i32(KEY_AAC_PROFILE, AAC_LOW_COMPLEXITY_PROFILE);
    format.set_i32(KEY_BIT_RATE, AUDIO_BIT_RATE);
    format.set_i32(KEY_MAXIMUM_INPUT_SIZE, AUDIO_MAXIMUM_INPUT_SIZE);
    receive_system_messages();
    // Android's own encoder first, whose delay is known. A phone without it uses
    // its usual one, whose delay may differ.
    let encoder = KNOWN_DELAY_AAC_ENCODERS
        .iter()
        .find_map(|name| MediaCodec::from_codec_name(name))
        .or_else(|| MediaCodec::from_encoder_type(AAC_MIME_TYPE))
        .ok_or("this phone has no AAC encoder")?;
    encoder
        .configure(&format, None, MediaCodecDirection::Encoder)
        .map_err(|error| codec_failure("setting up the AAC encoder", error))?;
    encoder
        .start()
        .map_err(|error| codec_failure("starting the AAC encoder", error))?;
    Ok(encoder)
}
