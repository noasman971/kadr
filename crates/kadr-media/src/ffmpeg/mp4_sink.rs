//! Writing the rendered video and sound into an MP4 file (H.264 or HEVC, with
//! AAC sound).
//!
//! The video encoder is chosen at run time (`video_encoding`): hardware
//! encoders first, then the software ones. An encoder that cannot start on
//! this machine is simply skipped.

use std::path::{Path, PathBuf};

use ffmpeg_next as ffmpeg;
use ffmpeg_next::Rational;

use super::audio_track::{AudioTrackWriter, SoundEncoder, encoding_failure};
use super::encoder_picture::EncoderPictures;
use super::stream_tag::tag_hevc_stream_as_hvc1;
use super::video_encoding::{
    frame_duration_time_base, missing_encoder_hint, open_video_encoder, video_encoder_candidates,
};
use crate::audio_buffer::AudioBuffer;
use crate::backend::{ExportSink, ExportSinkSettings};
use crate::error::MediaError;
use crate::export_formats::VideoCodec;
use crate::video_frame::{VideoFrame, YuvColorSpace};

/// An MP4 file being written.
pub(crate) struct Mp4ExportSink {
    output_path: PathBuf,
    output: ffmpeg::format::context::Output,
    video: VideoTrackWriter,
    audio: AudioTrackWriter,
}

/// The video half of the file.
struct VideoTrackWriter {
    encoder: ffmpeg::encoder::Video,
    encoder_name: String,
    stream_index: usize,
    encoder_time_base: Rational,
    stream_time_base: Rational,
    encoder_pictures: EncoderPictures,
    width: u32,
    height: u32,
    written_frame_count: i64,
}

impl Mp4ExportSink {
    /// Creates the file, starts the encoders and writes the file header.
    pub(crate) fn create(settings: &ExportSinkSettings) -> Result<Self, MediaError> {
        validate_settings(settings)?;
        let output_path = settings.output_path.clone();
        let mut output = ffmpeg::format::output_as(&output_path, "mp4")
            .map_err(|error| encoding_failure(&output_path, "creating the file", error))?;
        let needs_global_header = output
            .format()
            .flags()
            .contains(ffmpeg::format::Flags::GLOBAL_HEADER);

        let video = VideoTrackWriter::open_first_working_encoder(
            &mut output,
            settings,
            needs_global_header,
        )?;
        let audio = AudioTrackWriter::open(
            &mut output,
            &output_path,
            settings.audio_sample_rate_in_hertz,
            SoundEncoder::Aac,
            needs_global_header,
        )?;

        // "faststart" moves the index to the beginning, so the video can play
        // while it downloads.
        let mut muxer_options = ffmpeg::Dictionary::new();
        muxer_options.set("movflags", "+faststart");
        output
            .write_header_with(muxer_options)
            .map_err(|error| encoding_failure(&output_path, "writing the file header", error))?;

        let mut sink = Self {
            output_path,
            output,
            video,
            audio,
        };
        // The muxer may change the stream time bases while writing the header.
        sink.video.stream_time_base = sink.stream_time_base(sink.video.stream_index)?;
        sink.audio.stream_time_base = sink.stream_time_base(sink.audio.stream_index())?;
        Ok(sink)
    }

    fn stream_time_base(&self, stream_index: usize) -> Result<Rational, MediaError> {
        self.output
            .stream(stream_index)
            .map(|stream| stream.time_base())
            .ok_or_else(|| {
                encoding_failure(
                    &self.output_path,
                    "reading the stream time base",
                    "missing stream",
                )
            })
    }
}

fn validate_settings(settings: &ExportSinkSettings) -> Result<(), MediaError> {
    let (width, height) = (settings.width_in_pixels, settings.height_in_pixels);
    if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
        return Err(MediaError::InvalidRequest {
            reason: format!("the video size must be even and non-zero, but is {width}×{height}"),
        });
    }
    if settings.audio_sample_rate_in_hertz == 0 {
        return Err(MediaError::InvalidRequest {
            reason: "the audio sample rate is zero".to_string(),
        });
    }
    Ok(())
}

impl VideoTrackWriter {
    /// Tries each candidate encoder until one starts, then adds the video stream.
    fn open_first_working_encoder(
        output: &mut ffmpeg::format::context::Output,
        settings: &ExportSinkSettings,
        needs_global_header: bool,
    ) -> Result<Self, MediaError> {
        let mut tried_encoder_names = Vec::new();
        let mut working_encoder = None;
        let codec_choice = settings.video_codec;
        for encoder_name in
            video_encoder_candidates(codec_choice, settings.video_encoder_preference)
        {
            let Some(codec) = ffmpeg::encoder::find_by_name(encoder_name) else {
                continue;
            };
            tried_encoder_names.push(encoder_name.to_string());
            if let Some(opened) =
                open_video_encoder(codec, encoder_name, settings, needs_global_header)
            {
                working_encoder = Some((codec, encoder_name, opened));
                break;
            }
        }
        match working_encoder {
            Some((codec, encoder_name, opened)) => {
                Self::add_stream(output, settings, codec, encoder_name, opened)
            }
            None => Err(MediaError::NoUsableVideoEncoder {
                codec_name: codec_choice.display_name().to_string(),
                tried_encoder_names,
                hint: missing_encoder_hint(codec_choice),
            }),
        }
    }

    fn add_stream(
        output: &mut ffmpeg::format::context::Output,
        settings: &ExportSinkSettings,
        codec: ffmpeg::Codec,
        encoder_name: &str,
        (encoder, pixel_format): (ffmpeg::encoder::Video, ffmpeg::format::Pixel),
    ) -> Result<Self, MediaError> {
        let output_path = settings.output_path.as_path();
        let encoder_time_base = frame_duration_time_base(settings.frame_rate);
        let mut stream = output
            .add_stream(codec)
            .map_err(|error| encoding_failure(output_path, "adding the video stream", error))?;
        stream.set_parameters(&encoder);
        stream.set_time_base(encoder_time_base);
        if settings.video_codec == VideoCodec::Hevc {
            tag_hevc_stream_as_hvc1(&mut stream);
        }
        let stream_index = stream.index();

        let (width, height) = (settings.width_in_pixels, settings.height_in_pixels);
        Ok(Self {
            encoder,
            encoder_name: encoder_name.to_string(),
            stream_index,
            encoder_time_base,
            stream_time_base: encoder_time_base,
            encoder_pictures: EncoderPictures::new(pixel_format, width, height),
            width,
            height,
            written_frame_count: 0,
        })
    }

    /// Encodes one frame (converted to BT.709 YUV 4:2:0 if it is not already),
    /// then writes the packets that are ready.
    fn write_frame(
        &mut self,
        frame: &VideoFrame,
        output: &mut ffmpeg::format::context::Output,
        output_path: &Path,
    ) -> Result<(), MediaError> {
        if frame.width() != self.width || frame.height() != self.height {
            return Err(MediaError::InvalidRequest {
                reason: format!(
                    "the frame is {}×{} but the video is {}×{}",
                    frame.width(),
                    frame.height(),
                    self.width,
                    self.height
                ),
            });
        }
        let yuv_picture = frame.to_yuv420(YuvColorSpace::BT709_LIMITED);
        let encoder_picture = self
            .encoder_pictures
            .filled_with(&yuv_picture, self.written_frame_count);
        self.written_frame_count += 1;
        self.encoder
            .send_frame(encoder_picture)
            .map_err(|error| encoding_failure(output_path, "encoding a video frame", error))?;
        self.write_ready_packets(output, output_path)
    }

    fn write_ready_packets(
        &mut self,
        output: &mut ffmpeg::format::context::Output,
        output_path: &Path,
    ) -> Result<(), MediaError> {
        let mut packet = ffmpeg::Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            packet.set_stream(self.stream_index);
            // Every frame lasts one frame period (one unit of the encoder time
            // base). Without it, the last frame gets a zero duration and MP4
            // players drop it.
            if packet.duration() <= 0 {
                packet.set_duration(1);
            }
            packet.rescale_ts(self.encoder_time_base, self.stream_time_base);
            packet
                .write_interleaved(output)
                .map_err(|error| encoding_failure(output_path, "writing video data", error))?;
        }
        Ok(())
    }

    fn finish(
        &mut self,
        output: &mut ffmpeg::format::context::Output,
        output_path: &Path,
    ) -> Result<(), MediaError> {
        self.encoder
            .send_eof()
            .map_err(|error| encoding_failure(output_path, "finishing the video", error))?;
        self.write_ready_packets(output, output_path)
    }
}

impl ExportSink for Mp4ExportSink {
    fn video_encoder_name(&self) -> &str {
        &self.video.encoder_name
    }

    fn write_video_frame(&mut self, frame: &VideoFrame) -> Result<(), MediaError> {
        self.video
            .write_frame(frame, &mut self.output, &self.output_path)
    }

    fn write_audio(&mut self, audio: &AudioBuffer) -> Result<(), MediaError> {
        self.audio.write(audio, &mut self.output, &self.output_path)
    }

    fn finish(mut self: Box<Self>) -> Result<(), MediaError> {
        let output_path = self.output_path.clone();
        self.video.finish(&mut self.output, &output_path)?;
        self.audio.finish(&mut self.output, &output_path)?;
        self.output
            .write_trailer()
            .map_err(|error| encoding_failure(&output_path, "writing the end of the file", error))
    }
}
