//! Writing an MP4 file whose pictures are partly copied from videos, partly encoded with
//! the phone's encoder (decision record 0160).
//!
//! The file is written by Kadr's own writer ([`crate::mp4_writer`]): Android's refuses
//! settings of several profiles in one track, and takes no decoding times. It needs the
//! settings of the pictures only at the end, so those of the encoder are added to the
//! track when it gives them, after its first picture.
//!
//! ```text
//! copied     encoded      copied          encoded     copied
//! ───────────┤ encoder 1 ├────────────────┤ encoder 2 ├───────
//! ```
//!
//! Each encoded stretch has an encoder of its own: it starts with a picture that stands
//! alone, and nothing of it is left when copied pictures follow. The first one starts with
//! the file, so that a phone that has none says it before anything is written.

use std::path::PathBuf;
use std::time::Duration;

use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use ndk::media::media_codec::MediaCodec;

use super::aac_timing::{AAC_ENCODER_DELAY_IN_SAMPLES, final_samples_to_encode};
use super::codec_support::{
    BUFFER_FLAG_END_OF_STREAM, BUFFER_FLAG_KEY_FRAME, CODEC_POLL_TIMEOUT, KEY_SET_UP_DATA,
    StallWatch, codec_failure, codec_memory, parameter_sets_in, parameter_sets_of,
};
use super::encoder_output::{Encoded, drain_encoder, unsigned_time, wait_for_input_buffer};
use super::media_time::{frame_start_in_microseconds, timestamp_from_microseconds};
use super::mp4_sink::{encoding_failure, open_video_encoder, validate_settings};
use super::picture_layout::PictureBufferLayout;
use super::reading_report::send_line;
use super::sound_encoding::SoundInput;
use super::writing_report::{Given, WritingClock};
use crate::audio_buffer::AudioBuffer;
use crate::backend::{ExportSink, ExportSinkSettings};
use crate::compressed_video::{
    CompressedPicture, DecodingTimes, JoinedStreams, JoinedVideo, JoiningExportSink,
    SequenceSettings, TrackClock, length_prefixed_from_start_codes,
};
use crate::error::MediaError;
use crate::mp4_writer::{Mp4Writer, PictureTrack, SoundTrack};
use crate::picture_turning::turned_upright;
use crate::video_frame::{VideoFrame, YuvColorSpace, YuvPicture};

/// An MP4 file being written, made of copied and encoded pictures.
pub(super) struct MediaCodecJoiningSink {
    output_path: PathBuf,
    file: JoinedFile,
    encoder: Option<StretchEncoder>,
    sound: SoundInput,
    clock: WritingClock,
}

/// The file: what is written in it, and what describes it at its end.
struct JoinedFile {
    writer: Mp4Writer,
    clock: TrackClock,
    stored_size: PictureSize,
    orientation: PictureOrientation,
    streams: JoinedStreams,
    /// The index among `streams` of each copied stream.
    copied_streams: Vec<usize>,
    decoding_times: DecodingTimes,
    /// The settings the sound is decoded with, once its encoder gives them.
    sound_settings: Vec<u8>,
}

/// What encodes the stretches of pictures that are not copied.
struct StretchEncoder {
    name: String,
    /// The settings of the pictures as they are stored.
    settings: ExportSinkSettings,
    /// How an upright picture is turned to be stored.
    turning: PictureOrientation,
    /// Started for the stretch being written, or ahead of the first one.
    running: Option<RunningEncoder>,
    /// The first frame of the stretch, counted in the video.
    first_frame: u64,
    /// How many frames of the stretch the encoder was given.
    frame_count: u64,
}

/// An encoder at work on one stretch.
struct RunningEncoder {
    codec: MediaCodec,
    layout: PictureBufferLayout,
    /// The index of its settings among the file's streams, once it gives them.
    stream: Option<usize>,
}

/// Where the pictures of a stretch go in the video.
#[derive(Clone, Copy)]
struct StretchPlace {
    first_frame: u64,
    frame_rate: FrameRate,
}

impl StretchPlace {
    /// The frame an encoder gives back at `time_in_microseconds`: it was given each one at
    /// its place in the stretch, rounded to a microsecond.
    fn frame_at(self, time_in_microseconds: i64) -> u64 {
        let half_a_frame = TimeSpan::from_ticks(self.frame_rate.timestamp_of_frame(1).ticks() / 2);
        let time = timestamp_from_microseconds(time_in_microseconds) + half_a_frame;
        self.first_frame + self.frame_rate.frame_index_at(time)
    }
}

impl MediaCodecJoiningSink {
    /// Creates the file and starts the encoders: the sound's, and the pictures' if some
    /// are to be encoded.
    pub(super) fn create(
        settings: &ExportSinkSettings,
        video: &JoinedVideo,
    ) -> Result<Self, MediaError> {
        validate_settings(settings)?;
        let refusal = |reason: String| {
            encoding_failure(&settings.output_path, format!("copying pictures: {reason}"))
        };
        let (stored_size, orientation) = video.shared_layout(settings).map_err(refusal)?;
        let mut streams = JoinedStreams::new(settings.video_codec);
        let copied_streams = video
            .copied_streams
            .iter()
            .map(|stream| streams.add_stream(&stream.parameter_sets))
            .collect::<Result<Vec<_>, _>>()
            .map_err(refusal)?;
        let encoder = video
            .encodes_pictures
            .then(|| {
                let stored_settings = ExportSinkSettings {
                    width_in_pixels: stored_size.width_in_pixels,
                    height_in_pixels: stored_size.height_in_pixels,
                    video_quality: video.quality_beside_copies(settings),
                    ..settings.clone()
                };
                StretchEncoder::start(stored_settings, orientation.undone())
            })
            .transpose()?;
        let sound = SoundInput::open(settings.audio_sample_rate_in_hertz)
            .map_err(|reason| encoding_failure(&settings.output_path, reason))?;
        let clock = TrackClock::for_frame_rate(settings.frame_rate);
        let writer = Mp4Writer::create(
            &settings.output_path,
            settings.video_codec,
            clock,
            settings.audio_sample_rate_in_hertz,
        )
        .map_err(|reason| encoding_failure(&settings.output_path, reason))?;
        Ok(Self {
            output_path: settings.output_path.clone(),
            file: JoinedFile {
                writer,
                clock,
                stored_size,
                orientation,
                streams,
                copied_streams,
                decoding_times: DecodingTimes::new(clock, video.reorder_depth_of_copies()),
                sound_settings: Vec::new(),
            },
            encoder,
            sound,
            clock: WritingClock::start(),
        })
    }

    fn failure(&self, step: &str, reason: String) -> MediaError {
        encoding_failure(&self.output_path, format!("{step}: {reason}"))
    }

    /// Writes what the encoder still holds of its stretch, and closes it.
    fn finish_encoded_stretch(&mut self) -> Result<(), MediaError> {
        let finished = match &mut self.encoder {
            Some(encoder) => encoder.finish_stretch(&mut self.file),
            None => Ok(()),
        };
        finished.map_err(|reason| self.failure("finishing the encoded pictures", reason))
    }

    fn encode_picture(&mut self, frame: &VideoFrame) -> Result<(), MediaError> {
        let encoded = match &mut self.encoder {
            Some(encoder) => encoder.encode(frame, &mut self.file),
            None => Err("the file was to have copied pictures only".to_string()),
        };
        encoded.map_err(|reason| self.failure("encoding a video frame", reason))
    }

    fn copy_picture(
        &mut self,
        stream_index: usize,
        picture: &CompressedPicture,
        start: Timestamp,
    ) -> Result<(), MediaError> {
        self.finish_encoded_stretch()?;
        let copied = match self.file.copied_streams.get(stream_index).copied() {
            Some(stream) => {
                let shown_at = self.file.clock.units_at(start);
                self.file
                    .write_picture(stream, &picture.data, shown_at, picture.is_keyframe)
            }
            None => Err("the picture is of an unknown video".to_string()),
        };
        copied.map_err(|reason| self.failure("copying a picture", reason))
    }

    fn encode_sound(&mut self, audio: &AudioBuffer) -> Result<(), MediaError> {
        self.sound.check_sample_rate(audio)?;
        let file = &mut self.file;
        self.sound
            .add_samples(audio.interleaved_samples(), |encoder| {
                file.take_sound(encoder, CODEC_POLL_TIMEOUT).map(|_| ())
            })
            .and_then(|()| {
                self.file
                    .take_sound(self.sound.encoder(), Duration::ZERO)
                    .map(|_| ())
            })
            .map_err(|reason| self.failure("encoding the sound", reason))
    }

    /// Encodes the end of the sound, which must not outlast the pictures by its last
    /// frame's padding (`aac_timing`), and writes what its encoder still holds.
    fn finish_sound(&mut self) -> Result<(), String> {
        let remaining_samples = final_samples_to_encode(
            self.sound.written_sample_count(),
            self.sound.pending_samples_per_channel(),
            Some(
                self.file
                    .pictures_end_in_samples(self.sound.sample_rate_in_hertz()),
            ),
        ) as usize;
        let file = &mut self.file;
        self.sound
            .encode_piece(remaining_samples, true, |encoder| {
                file.take_sound(encoder, CODEC_POLL_TIMEOUT).map(|_| ())
            })?;
        wait_for_the_end("finishing the sound", || {
            self.file
                .take_sound(self.sound.encoder(), CODEC_POLL_TIMEOUT)
        })
    }
}

/// Calls `take_output` until it says that the encoder has reached the end of its stream.
fn wait_for_the_end(
    what: &str,
    mut take_output: impl FnMut() -> Result<bool, String>,
) -> Result<(), String> {
    let stall_watch = StallWatch::new();
    while !take_output()? {
        stall_watch.check(what)?;
    }
    Ok(())
}

impl JoinedFile {
    /// Writes a picture of stream `stream`, shown at `shown_at`.
    fn write_picture(
        &mut self,
        stream: usize,
        data: &[u8],
        shown_at: i64,
        is_keyframe: bool,
    ) -> Result<(), String> {
        let data = self.streams.renumbered_picture(stream, data)?;
        let decoded_at = self.decoding_times.time_of_next(shown_at)?;
        self.writer
            .write_picture(&data, decoded_at, shown_at, is_keyframe)
    }

    /// Adds the settings of an encoder to those of the track; gives the index of its
    /// stream, the same for encoders that start alike.
    fn add_encoder_settings(
        &mut self,
        sets: &[Vec<u8>],
        codec_settings: &ExportSinkSettings,
    ) -> Result<usize, String> {
        let settings = SequenceSettings::read_from(codec_settings.video_codec, sets)?;
        if settings.picture_size != self.stored_size {
            return Err("the encoder writes pictures of another size".to_string());
        }
        self.streams.add_stream(sets)
    }

    /// Writes the sound `encoder` has finished, waiting up to `timeout` for more. Returns
    /// whether that was the end of it.
    fn take_sound(&mut self, encoder: &MediaCodec, timeout: Duration) -> Result<bool, String> {
        drain_encoder(encoder, timeout, |encoded| {
            match encoded {
                Encoded::Format(format) => {
                    if let Some(settings) = format.buffer(KEY_SET_UP_DATA[0]) {
                        self.sound_settings = settings.to_vec();
                    }
                }
                Encoded::SetUpData(settings) => self.sound_settings = settings.to_vec(),
                Encoded::Sample { data, .. } => self.writer.write_sound_frame(data)?,
            }
            Ok(())
        })
    }

    /// When the pictures end, in samples of sound (rounded down).
    fn pictures_end_in_samples(&self, sample_rate_in_hertz: u32) -> u64 {
        let units = u128::try_from(self.writer.pictures_end()).unwrap_or(0);
        let samples =
            units * u128::from(sample_rate_in_hertz) / u128::from(self.clock.units_per_second());
        u64::try_from(samples).unwrap_or(u64::MAX)
    }

    /// Writes the end of the file, once all the pictures and all the sound are in it.
    fn finish(self) -> Result<(), String> {
        let configuration_record = self.streams.configuration_record()?;
        self.writer.finish(
            PictureTrack {
                stored_size: self.stored_size,
                orientation: self.orientation,
                configuration_record: &configuration_record,
            },
            SoundTrack {
                decoder_settings: &self.sound_settings,
                priming_samples: AAC_ENCODER_DELAY_IN_SAMPLES,
            },
        )
    }
}

impl StretchEncoder {
    /// Starts the first encoder that works for pictures of `settings`, ahead of the first
    /// stretch. Upright pictures are turned by `turning` to be stored.
    fn start(
        settings: ExportSinkSettings,
        turning: PictureOrientation,
    ) -> Result<Self, MediaError> {
        let (codec, name, layout) = open_video_encoder(&settings)?;
        Ok(Self {
            name,
            settings,
            turning,
            running: Some(RunningEncoder {
                codec,
                layout,
                stream: None,
            }),
            first_frame: 0,
            frame_count: 0,
        })
    }

    fn place(&self) -> StretchPlace {
        StretchPlace {
            first_frame: self.first_frame,
            frame_rate: self.settings.frame_rate,
        }
    }

    /// Takes the encoder of the stretch being written, started if there is none. Another one
    /// may start than before, when the phone's is taken: its settings are then added to the
    /// file's.
    fn take_running(&mut self) -> Result<RunningEncoder, String> {
        if let Some(running) = self.running.take() {
            return Ok(running);
        }
        let (codec, _, layout) =
            open_video_encoder(&self.settings).map_err(|error| error.to_string())?;
        Ok(RunningEncoder {
            codec,
            layout,
            stream: None,
        })
    }

    /// Encodes the next frame of the stretch, and writes the pictures that are ready.
    fn encode(&mut self, frame: &VideoFrame, file: &mut JoinedFile) -> Result<(), String> {
        let turned =
            (!self.turning.is_upright()).then(|| turned_upright(frame.clone(), self.turning));
        let frame = turned.as_ref().unwrap_or(frame);
        let expected = (
            self.settings.width_in_pixels,
            self.settings.height_in_pixels,
        );
        if (frame.width(), frame.height()) != expected {
            return Err(format!(
                "the frame is {}×{} but the video is {}×{}",
                frame.width(),
                frame.height(),
                expected.0,
                expected.1
            ));
        }
        let picture = frame.to_yuv420(YuvColorSpace::BT709_LIMITED);
        let place = self.place();
        let time = frame_start_in_microseconds(self.frame_count, place.frame_rate);
        let mut running = self.take_running()?;
        running.give_picture(&picture, time, place, &self.settings, file)?;
        self.running = Some(running);
        self.frame_count += 1;
        Ok(())
    }

    /// Writes what the encoder still holds of the stretch, and closes it. An encoder that
    /// was given nothing is kept for the next one.
    fn finish_stretch(&mut self, file: &mut JoinedFile) -> Result<(), String> {
        let place = self.place();
        let end = frame_start_in_microseconds(self.frame_count, place.frame_rate);
        let frame_count = std::mem::take(&mut self.frame_count);
        if frame_count == 0 {
            return Ok(());
        }
        self.first_frame += frame_count;
        match self.running.take() {
            Some(mut finished) => finished.end(end, place, &self.settings, file),
            None => Ok(()),
        }
    }
}

impl RunningEncoder {
    /// Gives `picture` to the encoder, at `time_in_microseconds` of the stretch.
    fn give_picture(
        &mut self,
        picture: &YuvPicture,
        time_in_microseconds: i64,
        place: StretchPlace,
        settings: &ExportSinkSettings,
        file: &mut JoinedFile,
    ) -> Result<(), String> {
        let (codec, stream) = (&self.codec, &mut self.stream);
        let mut input = wait_for_input_buffer(codec, || {
            take_pictures(codec, stream, CODEC_POLL_TIMEOUT, place, settings, file).map(|_| ())
        })?;
        let size = self
            .layout
            .write_picture(picture, codec_memory(|| input.buffer_mut())?)
            .map_err(|error| error.to_string())?;
        codec
            .queue_input_buffer(input, 0, size, unsigned_time(time_in_microseconds), 0)
            .map_err(|error| codec_failure("giving a picture to the encoder", error))?;
        take_pictures(codec, stream, Duration::ZERO, place, settings, file).map(|_| ())
    }

    /// Tells the encoder that the stretch ends at `time_in_microseconds`, and writes all
    /// that it still holds.
    fn end(
        &mut self,
        time_in_microseconds: i64,
        place: StretchPlace,
        settings: &ExportSinkSettings,
        file: &mut JoinedFile,
    ) -> Result<(), String> {
        let (codec, stream) = (&self.codec, &mut self.stream);
        let mut is_finished = false;
        let input = wait_for_input_buffer(codec, || {
            is_finished |= take_pictures(codec, stream, CODEC_POLL_TIMEOUT, place, settings, file)?;
            Ok(())
        })?;
        codec
            .queue_input_buffer(
                input,
                0,
                0,
                unsigned_time(time_in_microseconds),
                BUFFER_FLAG_END_OF_STREAM,
            )
            .map_err(|error| codec_failure("ending the video", error))?;
        wait_for_the_end("finishing the encoded pictures", || {
            take_pictures(codec, stream, CODEC_POLL_TIMEOUT, place, settings, file)
        })
    }
}

/// Writes the pictures `codec` has finished, waiting up to `timeout` for more. Its
/// settings are added to the file's when it gives them, as `stream`. Returns whether that
/// was the end of the stretch.
fn take_pictures(
    codec: &MediaCodec,
    stream: &mut Option<usize>,
    timeout: Duration,
    place: StretchPlace,
    settings: &ExportSinkSettings,
    file: &mut JoinedFile,
) -> Result<bool, String> {
    drain_encoder(codec, timeout, |encoded| {
        match encoded {
            Encoded::Format(format) => {
                let sets = parameter_sets_of(format)?;
                if !sets.is_empty() {
                    *stream = Some(file.add_encoder_settings(&sets, settings)?);
                }
            }
            Encoded::SetUpData(data) => {
                if stream.is_none() {
                    let sets = parameter_sets_in(data)?;
                    *stream = Some(file.add_encoder_settings(&sets, settings)?);
                }
            }
            Encoded::Sample {
                data,
                presentation_time_in_microseconds,
                flags,
            } => {
                let stream = stream.ok_or("the encoder did not say its settings")?;
                let data = length_prefixed_from_start_codes(data)?;
                let frame = place.frame_at(presentation_time_in_microseconds);
                let shown_at = file.clock.time_of_frame(frame);
                let is_keyframe = flags & BUFFER_FLAG_KEY_FRAME != 0;
                file.write_picture(stream, &data, shown_at, is_keyframe)?;
            }
        }
        Ok(())
    })
}

impl ExportSink for MediaCodecJoiningSink {
    fn video_encoder_name(&self) -> &str {
        self.encoder
            .as_ref()
            .map_or(JoinedVideo::NO_ENCODER_NAME, |encoder| &encoder.name)
    }

    fn write_video_frame(&mut self, frame: &VideoFrame) -> Result<(), MediaError> {
        self.clock.is_given(Given::Picture);
        let encoded = self.encode_picture(frame);
        self.clock.is_done_with(Given::Picture);
        encoded
    }

    fn write_audio(&mut self, audio: &AudioBuffer) -> Result<(), MediaError> {
        self.clock.is_given(Given::Sound);
        let encoded = self.encode_sound(audio);
        self.clock.is_done_with(Given::Sound);
        encoded
    }

    fn finish(mut self: Box<Self>) -> Result<(), MediaError> {
        self.finish_encoded_stretch()?;
        self.finish_sound()
            .map_err(|reason| self.failure("finishing the sound", reason))?;
        let encoder_name = self.video_encoder_name().to_string();
        let Self {
            output_path,
            file,
            encoder,
            sound,
            clock,
            ..
        } = *self;
        drop(encoder);
        drop(sound);
        let size = (
            file.stored_size.width_in_pixels as usize,
            file.stored_size.height_in_pixels as usize,
        );
        file.finish()
            .map_err(|reason| encoding_failure(&output_path, reason))?;
        send_line(&clock.report("export", &encoder_name, size).to_string());
        Ok(())
    }
}

impl JoiningExportSink for MediaCodecJoiningSink {
    fn encode_from_frame(&mut self, frame_index: u64) -> Result<(), MediaError> {
        self.finish_encoded_stretch()?;
        if let Some(encoder) = &mut self.encoder {
            encoder.first_frame = frame_index;
        }
        Ok(())
    }

    fn write_copied_picture(
        &mut self,
        stream_index: usize,
        picture: &CompressedPicture,
        start: Timestamp,
    ) -> Result<(), MediaError> {
        self.clock.is_given(Given::CopiedPicture);
        let copied = self.copy_picture(stream_index, picture, start);
        self.clock.is_done_with(Given::CopiedPicture);
        copied
    }
}
