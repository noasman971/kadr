//! Proxies made with the phone's codecs (decision records 0055 and 0046): a
//! small, easy-to-decode copy of a video's pictures for the preview.
//!
//! - The source is decoded in order with the decoder the preview uses
//!   (`video_source`), each picture upright and at its own time. Another thread
//!   encodes them, so that a picture is encoded while the next ones are decoded and
//!   shrunk (decision record 0073).
//! - The GPU shrinks a large video's pictures and converts their colours where it can
//!   (`gpu_reading`, decision record 0074). Elsewhere they are shrunk with Kadr's box filter
//!   ([`crate::picture_shrinking`]): Android has no picture scaler such as
//!   FFmpeg's swscale. They keep their colour space, which the proxy is tagged
//!   with; HDR ones are shrunk first, then converted to SDR, so their proxy is an
//!   ordinary BT.709 video (decision record 0072).
//! - The phone's H.264 encoder writes them (the hardware one first, then
//!   Android's own), Baseline profile when the encoder takes it (no B-frames, no
//!   CABAC), with a keyframe at least every `frames_per_keyframe` frames, which is the
//!   most a jump decodes. Android's MP4 writer stores them, with no sound.
//! - Every source frame keeps its time, read exactly as `video_source` reads it
//!   (from the first frame, negative times counting as zero, the last of
//!   several frames at the same time winning), so asking either file for the
//!   frame at a time gives the same frame.
//!
//! Android's decoders give no transparency: every video can have a proxy here.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;
use std::time::Duration;

use kadr_core::media_asset::PictureSize;
use kadr_core::time::FrameRate;
use ndk::media::media_codec::{MediaCodec, MediaCodecDirection};
use ndk::media::media_format::MediaFormat;

use super::codec_support::{
    BUFFER_FLAG_CODEC_CONFIG, BUFFER_FLAG_END_OF_STREAM, CODEC_POLL_TIMEOUT, CodecOutput,
    KEY_BIT_RATE, KEY_COLOR_FORMAT, KEY_COLOR_RANGE, KEY_COLOR_STANDARD, KEY_COLOR_TRANSFER,
    KEY_FRAME_RATE, KEY_HEIGHT, KEY_KEYFRAME_INTERVAL, KEY_MIME, KEY_PROFILE, KEY_WIDTH,
    StallWatch, codec_failure, codec_memory, encoder_picture_layout_of, input_color_format_for,
    next_output,
};
use super::color_tags::{
    COLOR_RANGE_FULL, COLOR_RANGE_LIMITED, COLOR_STANDARD_BT601_NTSC, COLOR_STANDARD_BT709,
    COLOR_TRANSFER_SDR_VIDEO,
};
use super::encoder_output::{unsigned_time, wait_for_input_buffer};
use super::media_time::timestamp_from_microseconds;
use super::mp4_sink::software_video_encoders;
use super::muxer::Mp4Muxer;
use super::picture_layout::PictureBufferLayout;
use super::probe;
use super::reading_report::send_line;
use super::system_messages::receive_system_messages;
use super::video_source::{FrameInOrder, MediaCodecVideoFrameSource};
use super::writing_report::{Given, WritingClock};
use crate::backend::{VideoProxyOutcome, VideoProxySettings};
use crate::error::MediaError;
use crate::export_formats::VideoCodec;
use crate::video_frame::{YuvColorSpace, YuvMatrix, YuvPicture, YuvRange};

/// The codec type of H.264 pictures.
const H264_MIME_TYPE: &str = "video/avc";
/// `MediaCodecInfo.CodecProfileLevel.AVCProfileBaseline`: no B-frames, no CABAC,
/// the cheapest H.264 to decode.
const AVC_BASELINE_PROFILE: i32 = 1;
/// Bits per pixel and frame. With a keyframe every 8 frames, a detailed 4K video keeps
/// its fine print in its proxy; with a keyframe on every frame, the same bits leave
/// visible blocks (decision record 0074).
const BITS_PER_PIXEL: f64 = 0.3;
/// Frame rate assumed when a file gives none.
const ASSUMED_FRAMES_PER_SECOND: f64 = 30.0;
/// How many pictures may wait for the encoder: enough to keep it busy while a
/// larger frame is decoded, few enough for a phone's memory.
const PICTURES_WAITING_FOR_THE_ENCODER: usize = 4;

/// Writes the proxy `settings` describes.
///
/// The video is decoded and shrunk on the calling thread, whose rayon threads
/// share the work, and encoded on another one.
pub(crate) fn make_video_proxy(
    settings: &VideoProxySettings,
    on_progress: &mut dyn FnMut(kadr_core::time::Timestamp) -> ControlFlow<()>,
) -> Result<VideoProxyOutcome, MediaError> {
    settings.check()?;
    let frame_rate = probe::describe_video_stream(&settings.source_path)?.frame_rate;
    let mut source =
        MediaCodecVideoFrameSource::open_reduced(&settings.source_path, settings.picture_size)?;
    thread::scope(|scope| {
        let (sender, work) = sync_channel(PICTURES_WAITING_FOR_THE_ENCODER);
        let writing = thread::Builder::new()
            .name("kadr-proxy-write".to_string())
            .spawn_scoped(scope, move || write_proxy(settings, frame_rate, &work))
            .map_err(|error| {
                encoding_failure(
                    &settings.output_path,
                    format!("starting a thread to write the proxy: {error}"),
                )
            })?;
        let read = send_pictures(&mut source, sender, on_progress);
        let written = writing.join().unwrap_or_else(|_| {
            Err(encoding_failure(
                &settings.output_path,
                "the thread writing the proxy stopped".to_string(),
            ))
        });
        // A video that could not be read to its end leaves a proxy without one: the
        // reason is the reader's.
        read.and(written)
    })
}

/// What the thread writing the proxy is given.
enum ProxyWork {
    /// The next picture of the video.
    Picture(TimedPicture),
    /// The video is finished. Without it, the proxy was cancelled or its video could
    /// not be read to its end.
    End,
}

/// Reads the pictures of the video in order and sends them to the thread writing the
/// proxy, until the last one, or until `on_progress` says to stop.
fn send_pictures(
    source: &mut MediaCodecVideoFrameSource,
    work: SyncSender<ProxyWork>,
    on_progress: &mut dyn FnMut(kadr_core::time::Timestamp) -> ControlFlow<()>,
) -> Result<(), MediaError> {
    while let Some(FrameInOrder {
        time_in_microseconds,
        picture,
    }) = source.next_frame_in_order()?
    {
        // `video_source` counts a time before the first frame as zero.
        let time_in_microseconds = time_in_microseconds.max(0);
        let is_taken = work.send(ProxyWork::Picture(TimedPicture {
            time_in_microseconds,
            picture,
        }));
        // Not taken: writing failed, and says why itself.
        if is_taken.is_err()
            || on_progress(timestamp_from_microseconds(time_in_microseconds)).is_break()
        {
            return Ok(());
        }
    }
    // Not taken: as above.
    let _ = work.send(ProxyWork::End);
    Ok(())
}

/// Encodes the pictures of a video into its proxy as they come.
fn write_proxy(
    settings: &VideoProxySettings,
    frame_rate: Option<FrameRate>,
    work: &Receiver<ProxyWork>,
) -> Result<VideoProxyOutcome, MediaError> {
    let mut writer: Option<ProxyWriter> = None;
    // Held back one frame: a later frame at the same time replaces it, as in
    // `video_source`, where the last frame starting at a time is shown.
    let mut held_frame: Option<TimedPicture> = None;
    loop {
        let mut frame = match work.recv() {
            Ok(ProxyWork::Picture(frame)) => frame,
            Ok(ProxyWork::End) => break,
            Err(_) => return Ok(VideoProxyOutcome::Cancelled),
        };
        let writer = match &mut writer {
            Some(writer) => writer,
            None => writer.insert(ProxyWriter::create(
                settings,
                frame_rate,
                frame.picture.color_space(),
            )?),
        };
        if let Some(previous) = held_frame.take() {
            if frame.time_in_microseconds > previous.time_in_microseconds {
                writer.write(&previous)?;
            } else {
                frame.time_in_microseconds = previous.time_in_microseconds;
            }
        }
        held_frame = Some(frame);
    }
    let (Some(mut writer), Some(last_frame)) = (writer, held_frame) else {
        return Err(MediaError::DecodingFailed {
            file_path: settings.source_path.clone(),
            reason: "making a proxy: the video has no frame".to_string(),
        });
    };
    writer.write(&last_frame)?;
    writer.finish()?;
    Ok(VideoProxyOutcome::Finished)
}

/// A picture with its time from the first frame.
struct TimedPicture {
    time_in_microseconds: i64,
    picture: YuvPicture,
}

/// What the proxy's encoder is set up with.
struct ProxyEncoding {
    picture_size: PictureSize,
    frames_per_second: f64,
    frames_per_keyframe: u32,
    color_space: YuvColorSpace,
}

impl ProxyEncoding {
    /// The encoder's format, with the Baseline profile when `with_profile`. Pictures
    /// are given in `input_color_format`.
    fn format(&self, with_profile: bool, input_color_format: i32) -> MediaFormat {
        let (width, height) = (
            self.picture_size.width_in_pixels,
            self.picture_size.height_in_pixels,
        );
        let bit_rate =
            f64::from(width) * f64::from(height) * self.frames_per_second * BITS_PER_PIXEL;
        let mut format = MediaFormat::new();
        format.set_str(KEY_MIME, H264_MIME_TYPE);
        format.set_i32(KEY_WIDTH, i32::try_from(width).unwrap_or(i32::MAX));
        format.set_i32(KEY_HEIGHT, i32::try_from(height).unwrap_or(i32::MAX));
        format.set_i32(KEY_COLOR_FORMAT, input_color_format);
        format.set_i32(KEY_BIT_RATE, bit_rate.min(f64::from(i32::MAX)) as i32);
        format.set_f32(KEY_FRAME_RATE, self.frames_per_second as f32);
        if self.frames_per_keyframe == 1 {
            // "A zero value means a stream containing all key frames is
            // requested" (Android's `MediaFormat.KEY_I_FRAME_INTERVAL`).
            format.set_i32(KEY_KEYFRAME_INTERVAL, 0);
        } else {
            let seconds = f64::from(self.frames_per_keyframe) / self.frames_per_second;
            format.set_f32(KEY_KEYFRAME_INTERVAL, seconds as f32);
        }
        if with_profile {
            format.set_i32(KEY_PROFILE, AVC_BASELINE_PROFILE);
        }
        let standard = match self.color_space.matrix {
            YuvMatrix::Bt709 => COLOR_STANDARD_BT709,
            YuvMatrix::Bt601 => COLOR_STANDARD_BT601_NTSC,
        };
        let range = match self.color_space.range {
            YuvRange::Limited => COLOR_RANGE_LIMITED,
            YuvRange::Full => COLOR_RANGE_FULL,
        };
        format.set_i32(KEY_COLOR_STANDARD, standard);
        format.set_i32(KEY_COLOR_RANGE, range);
        format.set_i32(KEY_COLOR_TRANSFER, COLOR_TRANSFER_SDR_VIDEO);
        format
    }
}

/// The MP4 writer of a proxy, which starts once the encoder has described its
/// output.
struct ProxyOutput {
    muxer: Mp4Muxer,
    track_index: Option<usize>,
}

/// The proxy file being written.
struct ProxyWriter {
    output_path: PathBuf,
    encoder: MediaCodec,
    layout: PictureBufferLayout,
    output: ProxyOutput,
    last_time_in_microseconds: i64,
    clock: WritingClock,
}

impl ProxyWriter {
    /// Creates the file and starts an encoder for pictures in `color_space`.
    fn create(
        settings: &VideoProxySettings,
        frame_rate: Option<FrameRate>,
        color_space: YuvColorSpace,
    ) -> Result<Self, MediaError> {
        let output_path = settings.output_path.clone();
        let encoding = ProxyEncoding {
            picture_size: settings.picture_size,
            frames_per_second: frame_rate
                .map(FrameRate::as_frames_per_second)
                .filter(|rate| rate.is_finite() && *rate > 0.0)
                .unwrap_or(ASSUMED_FRAMES_PER_SECOND),
            frames_per_keyframe: settings.frames_per_keyframe,
            color_space,
        };
        let (encoder, layout) = open_proxy_encoder(&encoding)
            .map_err(|reason| encoding_failure(&output_path, reason))?;
        let muxer = Mp4Muxer::create(&output_path)
            .map_err(|reason| encoding_failure(&output_path, reason))?;
        Ok(Self {
            output_path,
            encoder,
            layout,
            output: ProxyOutput {
                muxer,
                track_index: None,
            },
            last_time_in_microseconds: 0,
            clock: WritingClock::start(),
        })
    }

    /// Writes one picture.
    fn write(&mut self, frame: &TimedPicture) -> Result<(), MediaError> {
        self.clock.is_given(Given::Picture);
        let encoded = self.encode(frame);
        self.clock.is_done_with(Given::Picture);
        encoded
    }

    /// Gives one picture to the encoder, and writes what it has finished.
    fn encode(&mut self, frame: &TimedPicture) -> Result<(), MediaError> {
        let (encoder, output) = (&self.encoder, &mut self.output);
        let mut input = wait_for_input_buffer(encoder, || {
            drain_encoder(encoder, output, CODEC_POLL_TIMEOUT).map(|_| ())
        })
        .map_err(|reason| encoding_failure(&self.output_path, reason))?;
        let size = self
            .layout
            .write_picture(
                &frame.picture,
                codec_memory(|| input.buffer_mut())
                    .map_err(|reason| encoding_failure(&self.output_path, reason))?,
            )
            .map_err(|error| encoding_failure(&self.output_path, error.to_string()))?;
        encoder
            .queue_input_buffer(input, 0, size, unsigned_time(frame.time_in_microseconds), 0)
            .map_err(|error| {
                encoding_failure(
                    &self.output_path,
                    codec_failure("giving a picture to the encoder", error),
                )
            })?;
        self.last_time_in_microseconds = frame.time_in_microseconds;
        drain_encoder(encoder, output, Duration::ZERO)
            .map(|_| ())
            .map_err(|reason| encoding_failure(&self.output_path, reason))
    }

    /// Ends the pictures, writes what is left and closes the file.
    fn finish(mut self) -> Result<(), MediaError> {
        let output_path = self.output_path.clone();
        self.end_input_and_drain()
            .map_err(|reason| encoding_failure(&output_path, reason))?;
        let Self {
            encoder,
            layout,
            output,
            clock,
            ..
        } = self;
        let encoder_name = encoder
            .name()
            .unwrap_or_else(|_| H264_MIME_TYPE.to_string());
        // The encoder closes first: the MP4 writer must be the last.
        drop(encoder);
        output
            .muxer
            .stop()
            .map_err(|reason| encoding_failure(&output_path, reason))?;
        let size = (layout.coded_width, layout.coded_height);
        send_line(&clock.report("proxy", &encoder_name, size).to_string());
        Ok(())
    }

    fn end_input_and_drain(&mut self) -> Result<(), String> {
        let (encoder, output) = (&self.encoder, &mut self.output);
        let input = wait_for_input_buffer(encoder, || {
            drain_encoder(encoder, output, CODEC_POLL_TIMEOUT).map(|_| ())
        })?;
        encoder
            .queue_input_buffer(
                input,
                0,
                0,
                unsigned_time(self.last_time_in_microseconds),
                BUFFER_FLAG_END_OF_STREAM,
            )
            .map_err(|error| codec_failure("ending the pictures", error))?;
        let stall_watch = StallWatch::new();
        loop {
            if drain_encoder(encoder, output, CODEC_POLL_TIMEOUT)? {
                break;
            }
            stall_watch.check("finishing the proxy")?;
        }
        if output.track_index.is_none() {
            return Err("the encoder gave no picture".to_string());
        }
        Ok(())
    }
}

/// Writes the encoder's finished pictures, waiting up to `timeout` for the
/// first. Returns whether it reached the end of its stream.
fn drain_encoder(
    encoder: &MediaCodec,
    output: &mut ProxyOutput,
    timeout: Duration,
) -> Result<bool, String> {
    loop {
        let buffer = match next_output(encoder, timeout)? {
            CodecOutput::Buffer(buffer) => buffer,
            CodecOutput::FormatChanged => {
                let track_index = output.muxer.add_track(&encoder.output_format())?;
                output.muxer.start()?;
                output.track_index = Some(track_index);
                continue;
            }
            CodecOutput::NothingYet => return Ok(false),
        };
        let information = *buffer.info();
        let is_set_up_data = information.flags() & BUFFER_FLAG_CODEC_CONFIG != 0;
        if !is_set_up_data && information.size() > 0 {
            let track_index = output
                .track_index
                .ok_or("the encoder gave a picture before describing its output")?;
            let offset = usize::try_from(information.offset()).unwrap_or(0);
            let size = usize::try_from(information.size()).unwrap_or(0);
            let data = codec_memory(|| buffer.buffer())?
                .get(offset..offset + size)
                .unwrap_or_default();
            output.muxer.write_sample(
                track_index,
                data,
                information.presentation_time_us(),
                information.flags() & !BUFFER_FLAG_END_OF_STREAM,
            )?;
        }
        encoder
            .release_output_buffer(buffer, false)
            .map_err(|error| codec_failure("handing a buffer back to the encoder", error))?;
        if information.flags() & BUFFER_FLAG_END_OF_STREAM != 0 {
            return Ok(true);
        }
    }
}

/// Opens the first H.264 encoder that starts with the proxy's settings: the
/// one Android prefers (the phone's hardware one), then Android's own; each
/// with the Baseline profile, then without (an encoder may refuse it).
fn open_proxy_encoder(
    encoding: &ProxyEncoding,
) -> Result<(MediaCodec, PictureBufferLayout), String> {
    let candidates = std::iter::once(None).chain(
        software_video_encoders(VideoCodec::H264)
            .iter()
            .copied()
            .map(Some),
    );
    let mut failures = Vec::new();
    for candidate in candidates {
        for with_profile in [true, false] {
            match start_proxy_encoder(candidate, encoding, with_profile) {
                Ok(opened) => return Ok(opened),
                Err(reason) => failures.push(format!(
                    "{}{} ({reason})",
                    candidate.unwrap_or("the preferred H.264 encoder"),
                    if with_profile { ", Baseline" } else { "" }
                )),
            }
        }
    }
    Err(format!(
        "no H.264 encoder of this device could make the proxy: {}",
        failures.join(", ")
    ))
}

/// Creates, configures and starts one encoder (`None`: the one Android
/// prefers), and reads the layout it expects pictures in.
fn start_proxy_encoder(
    candidate: Option<&str>,
    encoding: &ProxyEncoding,
    with_profile: bool,
) -> Result<(MediaCodec, PictureBufferLayout), String> {
    receive_system_messages();
    let encoder = match candidate {
        Some(name) => MediaCodec::from_codec_name(name),
        None => MediaCodec::from_encoder_type(H264_MIME_TYPE),
    }
    .ok_or("not on this device")?;
    encoder
        .configure(
            &encoding.format(with_profile, input_color_format_for(&encoder)),
            None,
            MediaCodecDirection::Encoder,
        )
        .map_err(|error| codec_failure("setting up", error))?;
    encoder
        .start()
        .map_err(|error| codec_failure("starting", error))?;
    let input_format = encoder.input_format();
    let layout = encoder_picture_layout_of(&input_format)
        .map_err(|error| format!("{error}; its input format: {input_format}"))?;
    Ok((encoder, layout))
}

/// Builds the "could not write" error for the proxy file.
fn encoding_failure(output_path: &Path, reason: impl Into<String>) -> MediaError {
    MediaError::EncodingFailed {
        file_path: output_path.to_path_buf(),
        reason: reason.into(),
    }
}

#[cfg(test)]
mod tests {
    use kadr_core::media_asset::MediaKind;
    use kadr_core::time::Timestamp;

    use super::super::MediaCodecBackend;
    use super::super::extractor::MediaExtractor;
    use super::super::media_time::FRAME_START_TOLERANCE;
    use super::super::probe::{TrackKind, find_track};
    use super::*;
    use crate::audio_buffer::AudioBuffer;
    use crate::backend::{
        EncodingSpeed, ExportSinkSettings, MediaBackend, VideoEncoderPreference, VideoFrameSource,
    };
    use crate::export_formats::VideoQuality;
    use crate::test_patterns::{frame_index_barcode_yuv, read_frame_index_barcode};
    use crate::video_frame::VideoFrame;

    const SAMPLE_RATE: u32 = 48_000;

    fn size(width_in_pixels: u32, height_in_pixels: u32) -> PictureSize {
        PictureSize {
            width_in_pixels,
            height_in_pixels,
        }
    }

    /// Writes `frame_count` barcode frames (each shows its number) with
    /// silence, a keyframe every two seconds (the export's).
    fn write_barcode_video(
        path: &Path,
        picture_size: PictureSize,
        frame_rate: FrameRate,
        frame_count: u32,
    ) {
        let mut sink = MediaCodecBackend::new()
            .create_export_sink(&ExportSinkSettings {
                output_path: path.to_path_buf(),
                width_in_pixels: picture_size.width_in_pixels,
                height_in_pixels: picture_size.height_in_pixels,
                frame_rate,
                audio_sample_rate_in_hertz: SAMPLE_RATE,
                video_codec: VideoCodec::H264,
                video_quality: VideoQuality::Recommended,
                video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
                encoding_speed: EncodingSpeed::Fast,
            })
            .unwrap();
        for frame_index in 0..frame_count {
            sink.write_video_frame(&frame_index_barcode_yuv(
                picture_size.width_in_pixels,
                picture_size.height_in_pixels,
                frame_index,
            ))
            .unwrap();
        }
        let duration = frame_rate.timestamp_of_frame(u64::from(frame_count));
        let samples = (duration.as_seconds() * f64::from(SAMPLE_RATE)) as usize;
        sink.write_audio(&AudioBuffer::silence(SAMPLE_RATE, samples))
            .unwrap();
        sink.finish().unwrap();
    }

    fn make_proxy(source: &Path, proxy_size: PictureSize, frames_per_keyframe: u32) -> PathBuf {
        let output_path = source.with_extension("proxy.mp4");
        let outcome = MediaCodecBackend::new()
            .make_video_proxy(
                &VideoProxySettings {
                    source_path: source.to_path_buf(),
                    output_path: output_path.clone(),
                    picture_size: proxy_size,
                    frames_per_keyframe,
                },
                &mut |_| ControlFlow::Continue(()),
            )
            .unwrap();
        assert_eq!(outcome, VideoProxyOutcome::Finished);
        output_path
    }

    /// Whether each video sample of `file` is a keyframe, in order.
    fn keyframe_flags_of(file: &Path) -> Vec<bool> {
        let mut extractor = MediaExtractor::open(file).unwrap();
        let (track_index, _) = find_track(&extractor, TrackKind::Video).unwrap();
        extractor.select_track(track_index).unwrap();
        let mut flags = Vec::new();
        while extractor.sample_time_in_microseconds().is_some() {
            flags.push(extractor.sample_is_keyframe());
            if !extractor.advance() {
                break;
            }
        }
        flags
    }

    /// The frame number shown at `time`.
    fn frame_number_at(source: &mut dyn VideoFrameSource, time: Timestamp) -> u32 {
        read_frame_index_barcode(&source.frame_at(time).unwrap())
    }

    /// Times inside each frame: its start, and just before the next one starts.
    /// MediaCodec times are whole microseconds, rounded down, and the reader
    /// takes a frame starting up to a microsecond late as started
    /// (`FRAME_START_TOLERANCE`): in the last two microseconds of a frame, any
    /// file read through MediaCodec, original or proxy, may show the next one.
    fn times_inside_frames(frame_rate: FrameRate, frame_count: u32) -> Vec<(u32, Timestamp)> {
        let unsure_end = FRAME_START_TOLERANCE + FRAME_START_TOLERANCE;
        (0..frame_count)
            .flat_map(|frame_index| {
                let start = frame_rate.timestamp_of_frame(u64::from(frame_index));
                let next = frame_rate.timestamp_of_frame(u64::from(frame_index) + 1);
                let last_moment = next.checked_sub(unsure_end).unwrap();
                [(frame_index, start), (frame_index, last_moment)]
            })
            .collect()
    }

    #[test]
    fn every_frame_of_a_phones_proxy_is_a_keyframe_and_shows_the_same_frame() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("barcode_720p.mp4");
        let frame_count = 45;
        write_barcode_video(&source, size(1280, 720), FrameRate::FPS_30, frame_count);

        let proxy = make_proxy(&source, size(640, 360), 1);

        let backend = MediaCodecBackend::new();
        let description = backend.probe(&proxy).unwrap();
        assert_eq!(description.kind, MediaKind::Video);
        assert_eq!(description.picture_size, Some(size(640, 360)));
        assert_eq!(description.frame_rate, Some(FrameRate::FPS_30));
        assert!(!description.has_audio(), "proxies carry no sound");
        let keyframes = keyframe_flags_of(&proxy);
        assert_eq!(keyframes.len(), frame_count as usize);
        assert!(
            keyframes.iter().all(|&is_keyframe| is_keyframe),
            "{keyframes:?}"
        );

        let mut original_frames = backend.open_video_source(&source).unwrap();
        let mut proxy_frames = backend.open_video_proxy(&proxy).unwrap();
        for (frame_index, time) in times_inside_frames(FrameRate::FPS_30, frame_count) {
            assert_eq!(
                frame_number_at(proxy_frames.as_mut(), time),
                frame_index,
                "at {time}"
            );
        }
        // Out of order: backwards, a few frames ahead, far ahead, then back again.
        for frame_index in [30, 3, 5, 17, 16, 44, 0, 11, 29, 2] {
            let time = FrameRate::FPS_30.timestamp_of_frame(frame_index);
            let shown_by_proxy = frame_number_at(proxy_frames.as_mut(), time);
            assert_eq!(u64::from(shown_by_proxy), frame_index, "at {time}");
            assert_eq!(
                frame_number_at(original_frames.as_mut(), time),
                shown_by_proxy
            );
        }
        // Past the end, the proxy holds its last frame.
        let after_the_end = FrameRate::FPS_30.timestamp_of_frame(u64::from(frame_count) + 5);
        assert_eq!(
            frame_number_at(proxy_frames.as_mut(), after_the_end),
            frame_count - 1
        );
    }

    #[test]
    fn keyframes_asked_every_few_frames_are_at_most_that_far_apart() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("barcode.mp4");
        write_barcode_video(&source, size(640, 360), FrameRate::FPS_30, 40);

        let proxy = make_proxy(&source, size(320, 180), 5);

        let keyframes = keyframe_flags_of(&proxy);
        assert_eq!(keyframes.len(), 40);
        let keyframe_indices: Vec<usize> = keyframes
            .iter()
            .enumerate()
            .filter_map(|(index, &is_keyframe)| is_keyframe.then_some(index))
            .collect();
        assert_eq!(keyframe_indices.first(), Some(&0));
        assert!(
            keyframe_indices
                .windows(2)
                .all(|pair| pair[1] - pair[0] <= 5)
                && 40 - keyframe_indices.last().unwrap() <= 5,
            "{keyframe_indices:?}"
        );
    }

    #[test]
    fn ntsc_frame_times_are_kept() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("barcode_ntsc.mp4");
        let frame_count = 40;
        write_barcode_video(&source, size(640, 360), FrameRate::FPS_29_97, frame_count);

        let proxy = make_proxy(&source, size(320, 180), 1);

        let mut proxy_frames = MediaCodecBackend::new().open_video_proxy(&proxy).unwrap();
        for (frame_index, time) in times_inside_frames(FrameRate::FPS_29_97, frame_count) {
            assert_eq!(
                frame_number_at(proxy_frames.as_mut(), time),
                frame_index,
                "at {time}"
            );
        }
    }

    #[test]
    fn small_proxies_keep_the_colour_matrix_of_their_source() {
        // A 720p source is read as BT.709; an untagged 180-line file would be
        // read as BT.601, so the proxy must say BT.709 itself.
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("barcode_720p.mp4");
        write_barcode_video(&source, size(1280, 720), FrameRate::FPS_30, 5);

        let proxy = make_proxy(&source, size(320, 180), 1);

        let frame = MediaCodecBackend::new()
            .open_video_proxy(&proxy)
            .unwrap()
            .frame_at(Timestamp::ZERO)
            .unwrap();
        let VideoFrame::Yuv420(picture) = frame.as_ref() else {
            panic!("a proxy's pictures are YUV 4:2:0");
        };
        assert_eq!(picture.color_space(), YuvColorSpace::BT709_LIMITED);
    }

    #[test]
    fn making_a_proxy_stops_when_asked() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("barcode.mp4");
        write_barcode_video(&source, size(640, 360), FrameRate::FPS_30, 30);
        let mut frames_seen = 0;

        let outcome = MediaCodecBackend::new()
            .make_video_proxy(
                &VideoProxySettings {
                    source_path: source.clone(),
                    output_path: folder.path().join("proxy.mp4"),
                    picture_size: size(320, 180),
                    frames_per_keyframe: 1,
                },
                &mut |_| {
                    frames_seen += 1;
                    if frames_seen == 3 {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                },
            )
            .unwrap();

        assert_eq!(outcome, VideoProxyOutcome::Cancelled);
        assert_eq!(frames_seen, 3);
    }

    #[test]
    fn odd_or_empty_proxy_sizes_are_refused() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("barcode.mp4");
        write_barcode_video(&source, size(640, 360), FrameRate::FPS_30, 3);
        for picture_size in [size(321, 180), size(0, 180)] {
            let result = MediaCodecBackend::new().make_video_proxy(
                &VideoProxySettings {
                    source_path: source.clone(),
                    output_path: folder.path().join("proxy.mp4"),
                    picture_size,
                    frames_per_keyframe: 1,
                },
                &mut |_| ControlFlow::Continue(()),
            );
            assert!(result.is_err(), "{picture_size:?}");
        }
    }
}
