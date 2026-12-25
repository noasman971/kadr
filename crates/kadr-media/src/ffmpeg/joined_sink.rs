//! Writing an MP4 file whose pictures are partly copied from videos, partly encoded
//! (decision record 0160).
//!
//! The video track is described once, before its first picture, with the settings of all
//! the streams it will hold ([`JoinedStreams`]): those of the copied videos, and those
//! of the encoder. The encoder is therefore started first, even when the file begins with
//! copied pictures. Each stretch of encoded pictures has an encoder of its own: the first
//! one of a stretch must stand alone, and its last ones must not wait for the pictures of
//! the next. All are started with the same settings, and must give the same header.

use std::path::{Path, PathBuf};

use ffmpeg_next as ffmpeg;
use ffmpeg_next::Rational;
use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::Timestamp;

use super::audio_track::{AudioTrackWriter, SoundEncoder, encoding_failure};
use super::encoder_picture::EncoderPictures;
use super::joined_stream::{JoinedTrack, describe_joined_track, extradata_of};
use super::mp4_sink::validate_settings;
use super::stream_tag::tag_hevc_stream_as_hvc1;
use super::video_encoding::{StartedEncoder, open_video_encoder, start_first_working_encoder};
use crate::audio_buffer::AudioBuffer;
use crate::backend::{ExportSink, ExportSinkSettings};
use crate::compressed_video::{
    CompressedPicture, DecodingTimes, JoinedStreams, JoinedVideo, JoiningExportSink,
    SequenceSettings, TrackClock, length_prefixed_from_start_codes, nal_units,
};
use crate::error::MediaError;
use crate::export_formats::{VideoCodec, VideoQuality};
use crate::picture_turning::turned_upright;
use crate::video_frame::{VideoFrame, YuvColorSpace};

/// What the report says of a file without a single encoded picture.
const NO_ENCODER_NAME: &str = "copy";

/// An MP4 file being written, made of copied and encoded pictures.
pub(super) struct JoinedMp4Sink {
    output_path: PathBuf,
    output: ffmpeg::format::context::Output,
    track: JoinedTrackWriter,
    encoder: Option<StretchEncoder>,
    audio: AudioTrackWriter,
}

/// The video track.
struct JoinedTrackWriter {
    stream_index: usize,
    clock: TrackClock,
    streams: JoinedStreams,
    /// The index among `streams` of each copied stream.
    copied_streams: Vec<usize>,
    decoding_times: DecodingTimes,
}

/// What encodes the stretches of pictures that are not copied.
struct StretchEncoder {
    codec: ffmpeg::Codec,
    name: &'static str,
    /// The settings of the pictures as they are stored.
    settings: ExportSinkSettings,
    /// The settings its pictures are decoded with, and its index among the streams.
    parameter_sets: Vec<Vec<u8>>,
    stream: usize,
    /// How an upright picture is turned to be stored.
    turning: PictureOrientation,
    pictures: EncoderPictures,
    /// Started for the stretch being written, or ahead of the first one.
    encoder: Option<ffmpeg::encoder::Video>,
    /// The next frame, counted in the video.
    next_frame: u64,
    /// Whether the encoder has been given frames of this stretch.
    has_frames: bool,
}

impl JoinedMp4Sink {
    pub(super) fn create(
        settings: &ExportSinkSettings,
        video: &JoinedVideo,
    ) -> Result<Self, MediaError> {
        validate_settings(settings)?;
        let output_path = settings.output_path.clone();
        let refusal = |reason: String| encoding_failure(&output_path, "copying pictures", reason);

        let (stored_size, orientation) = shared_layout(settings, video).map_err(refusal)?;
        let mut streams = JoinedStreams::new(settings.video_codec);
        let copied_streams = video
            .copied_streams
            .iter()
            .map(|stream| streams.add_stream(&stream.parameter_sets))
            .collect::<Result<Vec<_>, _>>()
            .map_err(refusal)?;
        let mut reorder_depth = video
            .copied_streams
            .iter()
            .filter_map(|stream| stream.reorder_depth)
            .max()
            .unwrap_or(0);
        let encoder = if video.encodes_pictures {
            let stored_settings = ExportSinkSettings {
                width_in_pixels: stored_size.width_in_pixels,
                height_in_pixels: stored_size.height_in_pixels,
                video_quality: quality_beside_copies(settings, video),
                ..settings.clone()
            };
            let (encoder, encoder_reorder_depth) =
                StretchEncoder::start(stored_settings, orientation.undone(), &mut streams)
                    .map_err(|error| match error {
                        EncoderProblem::NoneStarts(error) => error,
                        EncoderProblem::Unusable(reason) => refusal(reason),
                    })?;
            reorder_depth = reorder_depth.max(encoder_reorder_depth);
            Some(encoder)
        } else {
            None
        };

        let mut output = ffmpeg::format::output_as(&output_path, "mp4")
            .map_err(|error| encoding_failure(&output_path, "creating the file", error))?;
        let clock = TrackClock::for_frame_rate(settings.frame_rate);
        let configuration_record = streams.configuration_record().map_err(refusal)?;
        let stream_index = add_joined_track(
            &mut output,
            clock,
            &JoinedTrack {
                codec: settings.video_codec,
                stored_size,
                orientation,
                configuration_record: &configuration_record,
                reorder_depth,
            },
        )
        .map_err(refusal)?;
        let mut audio = AudioTrackWriter::open(
            &mut output,
            &output_path,
            settings.audio_sample_rate_in_hertz,
            SoundEncoder::Aac,
            true,
        )?;

        // As for any export: the video can play while it downloads.
        let mut muxer_options = ffmpeg::Dictionary::new();
        muxer_options.set("movflags", "+faststart");
        output
            .write_header_with(muxer_options)
            .map_err(|error| encoding_failure(&output_path, "writing the file header", error))?;
        let time_base_of = |index: usize| {
            output
                .stream(index)
                .map(|stream| stream.time_base())
                .ok_or_else(|| refusal("a track is missing".to_string()))
        };
        if time_base_of(stream_index)? != time_base(clock) {
            return Err(refusal("the file counts time otherwise".to_string()));
        }
        audio.stream_time_base = time_base_of(audio.stream_index())?;
        Ok(Self {
            output_path,
            output,
            track: JoinedTrackWriter {
                stream_index,
                clock,
                streams,
                copied_streams,
                decoding_times: DecodingTimes::new(clock, reorder_depth),
            },
            encoder,
            audio,
        })
    }

    /// Writes what the encoder still holds of its stretch, and closes it.
    fn finish_encoded_stretch(&mut self) -> Result<(), MediaError> {
        let Some(encoder) = &mut self.encoder else {
            return Ok(());
        };
        if !std::mem::take(&mut encoder.has_frames) {
            return Ok(());
        }
        let Some(mut finished) = encoder.encoder.take() else {
            return Ok(());
        };
        finished
            .send_eof()
            .map_err(|error| encoding_failure(&self.output_path, "finishing the video", error))?;
        self.track.write_ready_pictures(
            &mut finished,
            encoder.stream,
            &mut self.output,
            &self.output_path,
        )
    }
}

/// The size of the pictures as they are stored and how they are turned, the same for all
/// the copied videos and for the encoded pictures.
fn shared_layout(
    settings: &ExportSinkSettings,
    video: &JoinedVideo,
) -> Result<(PictureSize, PictureOrientation), String> {
    let upright_size = PictureSize {
        width_in_pixels: settings.width_in_pixels,
        height_in_pixels: settings.height_in_pixels,
    };
    let orientation = video
        .copied_streams
        .first()
        .map_or(PictureOrientation::UPRIGHT, |stream| stream.orientation);
    let stored_size = orientation.turned_size(upright_size);
    let is_alike = video.copied_streams.iter().all(|stream| {
        stream.codec == settings.video_codec
            && stream.stored_size == stored_size
            && stream.orientation == orientation
    });
    if !is_alike {
        return Err("the videos to copy differ in codec, size or orientation".to_string());
    }
    Ok((stored_size, orientation))
}

/// The quality of the encoded pictures: as asked, but never fewer bits than the copied
/// ones have, or the picture would visibly get worse where an encoded stretch starts.
fn quality_beside_copies(settings: &ExportSinkSettings, video: &JoinedVideo) -> VideoQuality {
    let copied = video
        .copied_streams
        .iter()
        .filter_map(|stream| stream.bit_rate_in_bits_per_second)
        .max()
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

fn time_base(clock: TrackClock) -> Rational {
    Rational::new(1, clock.units_per_second() as i32)
}

fn add_joined_track(
    output: &mut ffmpeg::format::context::Output,
    clock: TrackClock,
    track: &JoinedTrack<'_>,
) -> Result<usize, String> {
    let mut stream = output
        .add_stream(None::<ffmpeg::Codec>)
        .map_err(|error| error.to_string())?;
    describe_joined_track(&mut stream, track)?;
    if track.codec == VideoCodec::Hevc {
        tag_hevc_stream_as_hvc1(&mut stream);
    }
    stream.set_time_base(time_base(clock));
    Ok(stream.index())
}

/// Why no picture can be encoded beside the copied ones.
enum EncoderProblem {
    NoneStarts(MediaError),
    Unusable(String),
}

impl StretchEncoder {
    /// Starts the first encoder that works and adds its settings to `streams`. Gives how
    /// far out of order its pictures may be, too.
    fn start(
        settings: ExportSinkSettings,
        turning: PictureOrientation,
        streams: &mut JoinedStreams,
    ) -> Result<(Self, usize), EncoderProblem> {
        let StartedEncoder {
            codec,
            name,
            encoder,
            pixel_format,
        } = start_first_working_encoder(&settings, true).map_err(EncoderProblem::NoneStarts)?;
        let parameter_sets = header_of(&encoder).map_err(EncoderProblem::Unusable)?;
        let sequence_settings = SequenceSettings::read_from(settings.video_codec, &parameter_sets)
            .map_err(EncoderProblem::Unusable)?;
        let reorder_depth = sequence_settings
            .reorder_depth
            .unwrap_or(0)
            .max(encoder_reorder_depth(&encoder));
        let stream = streams
            .add_stream(&parameter_sets)
            .map_err(EncoderProblem::Unusable)?;
        let (width, height) = (settings.width_in_pixels, settings.height_in_pixels);
        let started = Self {
            codec,
            name,
            settings,
            parameter_sets,
            stream,
            turning,
            pictures: EncoderPictures::new(pixel_format, width, height),
            encoder: Some(encoder),
            next_frame: 0,
            has_frames: false,
        };
        Ok((started, reorder_depth))
    }

    /// The encoder of the stretch being written, started if there is none.
    fn running(&mut self) -> Result<&mut ffmpeg::encoder::Video, String> {
        let encoder = match self.encoder.take() {
            Some(encoder) => encoder,
            None => {
                let (encoder, _) = open_video_encoder(self.codec, self.name, &self.settings, true)
                    .ok_or("the encoder does not start again")?;
                if header_of(&encoder)? != self.parameter_sets {
                    return Err("the encoder does not start as it did before".to_string());
                }
                encoder
            }
        };
        Ok(self.encoder.insert(encoder))
    }
}

/// The settings an encoder gives before its first picture.
fn header_of(encoder: &ffmpeg::encoder::Video) -> Result<Vec<Vec<u8>>, String> {
    let parameters = ffmpeg::codec::Parameters::from(encoder);
    let header = length_prefixed_from_start_codes(extradata_of(&parameters))?;
    nal_units(&header)
        .map(|unit| unit.map(<[u8]>::to_vec))
        .collect()
}

fn encoder_reorder_depth(encoder: &ffmpeg::encoder::Video) -> usize {
    super::joined_stream::reorder_depth_of(&ffmpeg::codec::Parameters::from(encoder))
}

impl JoinedTrackWriter {
    /// Writes a picture of stream `stream`, shown at `shown_at`.
    fn write_picture(
        &mut self,
        stream: usize,
        data: &[u8],
        shown_at: i64,
        is_keyframe: bool,
        output: &mut ffmpeg::format::context::Output,
    ) -> Result<(), String> {
        let data = self.streams.renumbered_picture(stream, data)?;
        let mut packet = ffmpeg::Packet::copy(&data);
        packet.set_stream(self.stream_index);
        packet.set_pts(Some(shown_at));
        packet.set_dts(Some(self.decoding_times.time_of_next(shown_at)?));
        // The file works out how long each picture lasts from the next one; the last one
        // has none.
        packet.set_duration(self.clock.units_per_frame());
        if is_keyframe {
            packet.set_flags(ffmpeg::packet::Flags::KEY);
        }
        packet
            .write_interleaved(output)
            .map_err(|error| error.to_string())
    }

    /// Writes the pictures `encoder` has finished.
    fn write_ready_pictures(
        &mut self,
        encoder: &mut ffmpeg::encoder::Video,
        stream: usize,
        output: &mut ffmpeg::format::context::Output,
        output_path: &Path,
    ) -> Result<(), MediaError> {
        let failure = |error: String| encoding_failure(output_path, "writing video data", error);
        let mut packet = ffmpeg::Packet::empty();
        while encoder.receive_packet(&mut packet).is_ok() {
            let frame = packet
                .pts()
                .and_then(|frame| u64::try_from(frame).ok())
                .ok_or_else(|| failure("an encoded picture has no time".to_string()))?;
            let data = length_prefixed_from_start_codes(packet.data().unwrap_or_default())
                .map_err(failure)?;
            let shown_at = self.clock.time_of_frame(frame);
            self.write_picture(stream, &data, shown_at, packet.is_key(), output)
                .map_err(failure)?;
        }
        Ok(())
    }
}

impl ExportSink for JoinedMp4Sink {
    fn video_encoder_name(&self) -> &str {
        self.encoder
            .as_ref()
            .map_or(NO_ENCODER_NAME, |encoder| encoder.name)
    }

    fn write_video_frame(&mut self, frame: &VideoFrame) -> Result<(), MediaError> {
        let failure =
            |error: String| encoding_failure(&self.output_path, "encoding a video frame", error);
        let Some(encoder) = &mut self.encoder else {
            return Err(failure(
                "the file was to have copied pictures only".to_string(),
            ));
        };
        let turned =
            (!encoder.turning.is_upright()).then(|| turned_upright(frame.clone(), encoder.turning));
        let frame = turned.as_ref().unwrap_or(frame);
        let expected = (
            encoder.settings.width_in_pixels,
            encoder.settings.height_in_pixels,
        );
        if (frame.width(), frame.height()) != expected {
            return Err(failure(format!(
                "the frame is {}×{} but the video is {}×{}",
                frame.width(),
                frame.height(),
                expected.0,
                expected.1
            )));
        }
        let yuv_picture = frame.to_yuv420(YuvColorSpace::BT709_LIMITED);
        encoder.running().map_err(failure)?;
        let Some(running) = &mut encoder.encoder else {
            return Err(failure("the encoder did not start".to_string()));
        };
        let encoder_picture = encoder
            .pictures
            .filled_with(&yuv_picture, encoder.next_frame as i64);
        running
            .send_frame(encoder_picture)
            .map_err(|error| failure(error.to_string()))?;
        encoder.next_frame += 1;
        encoder.has_frames = true;
        self.track.write_ready_pictures(
            running,
            encoder.stream,
            &mut self.output,
            &self.output_path,
        )
    }

    fn write_audio(&mut self, audio: &AudioBuffer) -> Result<(), MediaError> {
        self.audio.write(audio, &mut self.output, &self.output_path)
    }

    fn finish(mut self: Box<Self>) -> Result<(), MediaError> {
        self.finish_encoded_stretch()?;
        let output_path = self.output_path.clone();
        self.audio.finish(&mut self.output, &output_path)?;
        self.output
            .write_trailer()
            .map_err(|error| encoding_failure(&output_path, "writing the end of the file", error))
    }
}

impl JoiningExportSink for JoinedMp4Sink {
    fn encode_from_frame(&mut self, frame_index: u64) -> Result<(), MediaError> {
        self.finish_encoded_stretch()?;
        if let Some(encoder) = &mut self.encoder {
            encoder.next_frame = frame_index;
        }
        Ok(())
    }

    fn write_copied_picture(
        &mut self,
        stream_index: usize,
        picture: &CompressedPicture,
        start: Timestamp,
    ) -> Result<(), MediaError> {
        self.finish_encoded_stretch()?;
        let stream = self.track.copied_streams.get(stream_index).copied();
        let written = match stream {
            Some(stream) => self.track.write_picture(
                stream,
                &picture.data,
                self.track.clock.units_at(start),
                picture.is_keyframe,
                &mut self.output,
            ),
            None => Err("the picture is of an unknown video".to_string()),
        };
        written.map_err(|error| encoding_failure(&self.output_path, "copying a picture", error))
    }
}
