//! The sound track of an exported file: AAC (in an MP4 video or an M4A file)
//! or MP3, encoded from Kadr's interleaved stereo floats.

use std::path::Path;

use ffmpeg_next as ffmpeg;
use ffmpeg_next::Rational;

use crate::audio_buffer::{AudioBuffer, STEREO_CHANNEL_COUNT};
use crate::error::MediaError;
use crate::export_formats::{AAC_BITS_PER_SECOND, MP3_BITS_PER_SECOND};

/// The encoder of a sound track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SoundEncoder {
    /// FFmpeg's own AAC encoder.
    Aac,
    /// LAME, when FFmpeg was built with it.
    Mp3,
}

/// FFmpeg's name of the MP3 encoder.
const MP3_ENCODER_NAME: &str = "libmp3lame";

impl SoundEncoder {
    /// The FFmpeg encoder, if this build has it.
    pub(super) fn find(self) -> Option<ffmpeg::Codec> {
        match self {
            Self::Aac => ffmpeg::encoder::find(ffmpeg::codec::Id::AAC),
            Self::Mp3 => ffmpeg::encoder::find_by_name(MP3_ENCODER_NAME),
        }
    }

    fn bits_per_second(self) -> u64 {
        match self {
            Self::Aac => AAC_BITS_PER_SECOND,
            Self::Mp3 => MP3_BITS_PER_SECOND,
        }
    }

    fn display_name(self) -> &'static str {
        match self {
            Self::Aac => "AAC",
            Self::Mp3 => "MP3 (libmp3lame)",
        }
    }
}

/// Builds the "could not write" error for an output file.
pub(super) fn encoding_failure(
    output_path: &Path,
    step: &str,
    error: impl std::fmt::Display,
) -> MediaError {
    MediaError::EncodingFailed {
        file_path: output_path.to_path_buf(),
        reason: format!("{step}: {error}"),
    }
}

/// The sound half of a file.
pub(super) struct AudioTrackWriter {
    encoder: ffmpeg::encoder::Audio,
    encoder_name: String,
    stream_index: usize,
    encoder_time_base: Rational,
    pub(super) stream_time_base: Rational,
    sample_rate_in_hertz: u32,
    samples_per_encoder_frame: usize,
    /// Whether the encoder takes a shorter last frame; if not, it is padded
    /// with silence.
    takes_small_last_frame: bool,
    pending_interleaved_samples: Vec<f32>,
    written_sample_count: i64,
}

impl AudioTrackWriter {
    /// Starts the encoder and adds its stream to `output`.
    pub(super) fn open(
        output: &mut ffmpeg::format::context::Output,
        output_path: &Path,
        sample_rate_in_hertz: u32,
        sound_encoder: SoundEncoder,
        needs_global_header: bool,
    ) -> Result<Self, MediaError> {
        let failure = |step: &str, error: ffmpeg::Error| encoding_failure(output_path, step, error);
        let codec = sound_encoder.find().ok_or_else(|| {
            failure(
                &format!("finding the {} encoder", sound_encoder.display_name()),
                ffmpeg::Error::EncoderNotFound,
            )
        })?;
        let mut encoder = ffmpeg::codec::context::Context::new_with_codec(codec)
            .encoder()
            .audio()
            .map_err(|error| failure("preparing the sound encoder", error))?;
        let encoder_time_base = Rational::new(1, sample_rate_in_hertz as i32);
        encoder.set_rate(sample_rate_in_hertz as i32);
        encoder.set_channel_layout(ffmpeg::ChannelLayout::STEREO);
        encoder.set_format(ffmpeg::format::Sample::F32(
            ffmpeg::format::sample::Type::Planar,
        ));
        encoder.set_bit_rate(sound_encoder.bits_per_second() as usize);
        encoder.set_time_base(encoder_time_base);
        if needs_global_header {
            encoder.set_flags(ffmpeg::codec::Flags::GLOBAL_HEADER);
        }
        let encoder = encoder
            .open_as(codec)
            .map_err(|error| failure("starting the sound encoder", error))?;
        let samples_per_encoder_frame = (encoder.frame_size() as usize).max(1);
        let capabilities = codec.capabilities();
        let takes_small_last_frame = capabilities
            .contains(ffmpeg::codec::Capabilities::SMALL_LAST_FRAME)
            || capabilities.contains(ffmpeg::codec::Capabilities::VARIABLE_FRAME_SIZE);

        let mut stream = output
            .add_stream(codec)
            .map_err(|error| failure("adding the sound stream", error))?;
        stream.set_parameters(&encoder);
        stream.set_time_base(encoder_time_base);
        let stream_index = stream.index();

        Ok(Self {
            encoder,
            encoder_name: codec.name().to_string(),
            stream_index,
            encoder_time_base,
            stream_time_base: encoder_time_base,
            sample_rate_in_hertz,
            samples_per_encoder_frame,
            takes_small_last_frame,
            pending_interleaved_samples: Vec::new(),
            written_sample_count: 0,
        })
    }

    /// The FFmpeg name of the encoder: `"aac"`, `"libmp3lame"`.
    pub(super) fn encoder_name(&self) -> &str {
        &self.encoder_name
    }

    /// The index of the stream in the file.
    pub(super) fn stream_index(&self) -> usize {
        self.stream_index
    }

    /// Encodes the sound in whole encoder frames, keeping the rest for later.
    pub(super) fn write(
        &mut self,
        audio: &AudioBuffer,
        output: &mut ffmpeg::format::context::Output,
        output_path: &Path,
    ) -> Result<(), MediaError> {
        if audio.sample_rate_in_hertz() != self.sample_rate_in_hertz {
            return Err(MediaError::InvalidRequest {
                reason: format!(
                    "the sound is at {} Hz but the file expects {} Hz",
                    audio.sample_rate_in_hertz(),
                    self.sample_rate_in_hertz
                ),
            });
        }
        self.pending_interleaved_samples
            .extend_from_slice(audio.interleaved_samples());
        let values_per_encoder_frame = self.samples_per_encoder_frame * STEREO_CHANNEL_COUNT;
        while self.pending_interleaved_samples.len() >= values_per_encoder_frame {
            self.encode_pending_samples(self.samples_per_encoder_frame, output, output_path)?;
        }
        Ok(())
    }

    /// Encodes the first `sample_count` pending samples (per channel), padded
    /// with silence to `frame_sample_count`.
    fn encode_pending_samples_padded(
        &mut self,
        sample_count: usize,
        frame_sample_count: usize,
        output: &mut ffmpeg::format::context::Output,
        output_path: &Path,
    ) -> Result<(), MediaError> {
        let mut planar_frame = ffmpeg::frame::Audio::new(
            ffmpeg::format::Sample::F32(ffmpeg::format::sample::Type::Planar),
            frame_sample_count,
            ffmpeg::ChannelLayout::STEREO,
        );
        planar_frame.set_rate(self.sample_rate_in_hertz);
        for channel in 0..STEREO_CHANNEL_COUNT {
            let plane = planar_frame.plane_mut::<f32>(channel);
            for (sample_index, sample) in plane.iter_mut().take(frame_sample_count).enumerate() {
                *sample = if sample_index < sample_count {
                    self.pending_interleaved_samples[sample_index * STEREO_CHANNEL_COUNT + channel]
                } else {
                    0.0
                };
            }
        }
        self.pending_interleaved_samples
            .drain(..sample_count * STEREO_CHANNEL_COUNT);
        planar_frame.set_pts(Some(self.written_sample_count));
        self.written_sample_count += frame_sample_count as i64;
        self.encoder
            .send_frame(&planar_frame)
            .map_err(|error| encoding_failure(output_path, "encoding sound", error))?;
        self.write_ready_packets(output, output_path)
    }

    /// Encodes the first `sample_count` pending samples (per channel).
    fn encode_pending_samples(
        &mut self,
        sample_count: usize,
        output: &mut ffmpeg::format::context::Output,
        output_path: &Path,
    ) -> Result<(), MediaError> {
        self.encode_pending_samples_padded(sample_count, sample_count, output, output_path)
    }

    fn write_ready_packets(
        &mut self,
        output: &mut ffmpeg::format::context::Output,
        output_path: &Path,
    ) -> Result<(), MediaError> {
        let mut packet = ffmpeg::Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            packet.set_stream(self.stream_index);
            packet.rescale_ts(self.encoder_time_base, self.stream_time_base);
            packet
                .write_interleaved(output)
                .map_err(|error| encoding_failure(output_path, "writing sound data", error))?;
        }
        Ok(())
    }

    /// Encodes what is left and flushes the encoder.
    pub(super) fn finish(
        &mut self,
        output: &mut ffmpeg::format::context::Output,
        output_path: &Path,
    ) -> Result<(), MediaError> {
        let remaining_sample_count = self.pending_interleaved_samples.len() / STEREO_CHANNEL_COUNT;
        if remaining_sample_count > 0 {
            let frame_sample_count = if self.takes_small_last_frame {
                remaining_sample_count
            } else {
                self.samples_per_encoder_frame
            };
            self.encode_pending_samples_padded(
                remaining_sample_count,
                frame_sample_count,
                output,
                output_path,
            )?;
        }
        self.encoder
            .send_eof()
            .map_err(|error| encoding_failure(output_path, "finishing the sound", error))?;
        self.write_ready_packets(output, output_path)
    }
}
