//! Proxies: small, easy-to-decode copies of a video's pictures for the preview
//! (decision record 0055), and the description of a video stream that tells
//! whether a file is heavy enough to need one.
//!
//! A proxy keeps **every frame at the same time** as its source. Frame times are
//! read exactly as `video_source.rs` reads them (from the start of the stream,
//! negative times counting as zero, and the last of several frames at the same
//! time winning), so asking either file for the frame at a time gives the same
//! frame. The pictures are shrunk with swscale and stored as H.264 without
//! B-frames, with a keyframe at least every few frames and libx264's
//! `fastdecode` tuning, tagged with the colour space the source's pictures were
//! read in. No sound: the preview's sound always comes from the source. The
//! pictures are turned upright, so a proxy carries no rotation of its own.
//!
//! YUV pictures keep their values (swscale only resizes them). RGB pictures,
//! which the reader gives as RGBA with no matrix at all, are shrunk as RGBA and
//! turned into YUV by Kadr itself ([`YuvPicture::from_rgba`]) with BT.709, the
//! very conversion the export applies to its canvas: the preview shows the
//! colours the export writes. (swscale alone would use BT.601 coefficients.)
//!
//! HDR and BT.2020 pictures are shrunk with their 10 bits, then converted to SDR
//! (decision record 0072) as the reader converts them: their proxy is an ordinary
//! BT.709 video.
//!
//! Videos whose pictures may be transparent get no proxy: H.264 pictures are
//! opaque, and the preview would draw what lies under the alpha.
//! [`VideoStreamDetails::has_transparency`] says so before, and making one is
//! refused.

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use ffmpeg_next as ffmpeg;
use ffmpeg_next::Rational;
use ffmpeg_next::format::Pixel;
use kadr_core::media_asset::PictureSize;
use kadr_core::picture_orientation::PictureOrientation;
use kadr_core::time::Timestamp;

use super::display_matrix::picture_orientation_of;
use super::known_files::{StreamKind, open_stream};
use super::picture_conversion::{
    FORMAT_CONVERTED_TO_SDR, color_space_of, colors_after_scaling, colors_to_convert_of,
    converted_to_sdr, copy_rgba_plane, has_transparency, is_full_range_format, is_read_as_rgba,
};
use super::probe::read_frame_rate;
use super::time_conversion::timestamp_from_stream_units;
use super::{
    DecoderThreading, PictureDecoder, decoding_failure, find_picture_stream, open_input_file,
    open_picture_decoder,
};
use crate::backend::{
    ChromaSubsampling, VideoProxyOutcome, VideoProxySettings, VideoStreamDetails,
};
use crate::dynamic_range::SdrConverter;
use crate::error::MediaError;
use crate::picture_turning::{SourcePlane, turn_plane};
use crate::video_frame::{YuvColorSpace, YuvMatrix, YuvPicture, YuvRange};

/// Encoders tried in order: libx264 takes the `fastdecode` tuning; OpenH264 is
/// there for FFmpeg builds without it.
const PROXY_VIDEO_ENCODERS: [&str; 2] = ["libx264", "libopenh264"];
/// libx264's speed preset: proxies must be quick to make.
const LIBX264_PRESET: &str = "veryfast";
/// libx264's constant quality (lower is better): plenty for a preview.
const LIBX264_CONSTANT_RATE_FACTOR: &str = "23";
/// No CABAC, no deblocking, no weighted prediction: much less work per frame.
const LIBX264_TUNING: &str = "fastdecode";
/// Each frame is cut into this many slices, which the decoder of
/// `open_video_proxy` decodes in parallel without delaying the frame.
const PROXY_SLICES_PER_FRAME: u32 = 4;
/// Bits per pixel per frame given to OpenH264, which is driven by bit rate.
const OPENH264_BITS_PER_PIXEL: f64 = 0.15;
/// Frame rate assumed for the last frame's duration when the file gives none.
const FALLBACK_FRAMES_PER_SECOND: i64 = 30;
/// The colour space of proxies of pictures Kadr converts itself. For RGB ones, it
/// is the export's, so that the same coefficients turn the source's RGB into YUV
/// for the preview and the export; HDR ones are converted to it wherever they are
/// read.
const CONVERTED_PROXY_COLOR_SPACE: YuvColorSpace = YuvColorSpace::BT709_LIMITED;

/// Describes the picture stream of `file_path`.
pub(crate) fn describe_video_stream(file_path: &Path) -> Result<VideoStreamDetails, MediaError> {
    let input = open_input_file(file_path)?;
    let stream = find_picture_stream(&input).ok_or_else(|| MediaError::NoVideoStream {
        file_path: file_path.to_path_buf(),
    })?;
    let codec_name = stream.parameters().id().name().to_string();
    let stream_bit_rate = stream.parameters().bit_rate();
    let decoder = ffmpeg::codec::context::Context::from_parameters(stream.parameters())
        .and_then(|context| context.decoder().video())
        .map_err(|error| decoding_failure(file_path, "reading the video parameters", error))?;
    let (bits_per_sample, chroma_subsampling) = sample_layout_of(decoder.format());
    let bit_rate_in_bits_per_second = [stream_bit_rate, input.bit_rate()]
        .into_iter()
        .find(|&bit_rate| bit_rate > 0)
        .and_then(|bit_rate| u64::try_from(bit_rate).ok());
    let stored_size = PictureSize {
        width_in_pixels: decoder.width(),
        height_in_pixels: decoder.height(),
    };
    let orientation = picture_orientation_of(&stream, stored_size);
    Ok(VideoStreamDetails {
        codec_name,
        picture_size: orientation.turned_size(stored_size),
        orientation,
        frame_rate: read_frame_rate(&stream),
        bits_per_sample,
        chroma_subsampling,
        bit_rate_in_bits_per_second,
        has_transparency: has_transparency(decoder.format()),
    })
}

/// Bits per sample and colour subsampling of a pixel format. An unknown format
/// counts as 8-bit 4:2:0, the common case, so missing information never makes a
/// file look heavy.
fn sample_layout_of(format: Pixel) -> (u8, ChromaSubsampling) {
    let Some(descriptor) = format.descriptor() else {
        return (8, ChromaSubsampling::Yuv420);
    };
    let component_count = i32::from(descriptor.nb_components()).max(1);
    let bits_per_pixel = descriptor.bits_per_pixel().max(0);
    if component_count != 3 {
        // Grey levels, palettes, or a fourth (alpha) plane.
        let bits_per_sample = bits_per_pixel / component_count;
        return (
            u8::try_from(bits_per_sample).unwrap_or(8),
            ChromaSubsampling::Other,
        );
    }
    let (log2_width, log2_height) = (descriptor.log2_chroma_w(), descriptor.log2_chroma_h());
    let chroma_subsampling = match (log2_width, log2_height) {
        (1, 1) => ChromaSubsampling::Yuv420,
        (1, 0) => ChromaSubsampling::Yuv422,
        (0, 0) => ChromaSubsampling::Yuv444,
        _ => ChromaSubsampling::Other,
    };
    // One full-size plane and two planes `pixels_per_chroma_sample` times smaller:
    // bits per pixel = depth × (1 + 2 / pixels_per_chroma_sample).
    let pixels_per_chroma_sample = 1_i32 << (log2_width + log2_height);
    let bits_per_sample = (bits_per_pixel * pixels_per_chroma_sample
        + (pixels_per_chroma_sample + 2) / 2)
        / (pixels_per_chroma_sample + 2);
    (
        u8::try_from(bits_per_sample).unwrap_or(8),
        chroma_subsampling,
    )
}

/// Decoded pictures waiting to be shrunk: enough for a slow picture not to stop the
/// decoder. Each is 12 MB in 4K, 25 MB with 10 bits.
const DECODED_PICTURES_AHEAD: usize = 2;
/// Shrunk pictures waiting to be encoded (3 MB each).
const SHRUNK_PICTURES_AHEAD: usize = 4;

/// Writes the proxy `settings` describes.
///
/// Three threads work at once, each on another picture: one decodes, one shrinks and
/// converts, and the caller's own encodes, writes and says how far it is (decision
/// record 0078). Pictures go from one to the next through short queues, in order: the
/// file is the same as if one thread did everything. An error follows the pictures
/// before it. Whichever stops first closes its queues, which stops the others, and
/// both threads have ended when this returns.
pub(crate) fn make_video_proxy(
    settings: &VideoProxySettings,
    on_progress: &mut dyn FnMut(Timestamp) -> ControlFlow<()>,
) -> Result<VideoProxyOutcome, MediaError> {
    settings.check()?;
    let source = ProxySource::open(&settings.source_path)?;
    let timing = source.timing;
    let orientation = source.orientation;
    std::thread::scope(|scope| {
        let (decoded_sender, decoded_pictures) = sync_channel(DECODED_PICTURES_AHEAD);
        let (shrunk_sender, shrunk_pictures) = sync_channel(SHRUNK_PICTURES_AHEAD);
        start_step(scope, settings, "kadr-proxy-decoding", move || {
            send_decoded_pictures(source, &decoded_sender);
        })?;
        start_step(scope, settings, "kadr-proxy-shrinking", move || {
            // Made here: a swscale context stays on the thread that made it.
            let shrinking = PictureShrinking::new(settings, orientation);
            send_shrunk_pictures(shrinking, decoded_pictures, &shrunk_sender);
        })?;
        write_proxy(settings, timing, shrunk_pictures, on_progress)
    })
}

/// Starts the thread of one step of the work.
fn start_step<'scope>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    settings: &VideoProxySettings,
    name: &str,
    work: impl FnOnce() + Send + 'scope,
) -> Result<(), MediaError> {
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn_scoped(scope, work)
        .map(drop)
        .map_err(|error| encoding_failure(&settings.output_path, "starting a thread", error))
}

/// Decodes every picture of `source`. Ends early when nobody takes them any more.
fn send_decoded_pictures(
    mut source: ProxySource,
    decoded_pictures: &SyncSender<Result<TimedPicture, MediaError>>,
) {
    while let Some(decoded) = source.next_frame().transpose() {
        let is_last = decoded.is_err();
        if decoded_pictures.send(decoded).is_err() || is_last {
            return;
        }
    }
}

/// A picture ready to encode.
struct ShrunkPicture {
    timed_picture: TimedPicture,
    /// The colour space the proxy is tagged with, when this is its first picture.
    color_space: YuvColorSpace,
}

/// Shrinks every decoded picture. Ends early when nobody takes them any more.
fn send_shrunk_pictures(
    mut shrinking: PictureShrinking,
    decoded_pictures: Receiver<Result<TimedPicture, MediaError>>,
    shrunk_pictures: &SyncSender<Result<ShrunkPicture, MediaError>>,
) {
    for decoded in decoded_pictures {
        let shrunk = decoded.and_then(|decoded| {
            Ok(ShrunkPicture {
                color_space: proxy_color_space_of(&decoded.picture),
                timed_picture: TimedPicture {
                    time_in_stream_units: decoded.time_in_stream_units,
                    picture: shrinking.shrink(&decoded.picture)?,
                },
            })
        });
        let is_last = shrunk.is_err();
        if shrunk_pictures.send(shrunk).is_err() || is_last {
            return;
        }
    }
}

/// Encodes the pictures and writes the file, telling `on_progress` the time of each.
fn write_proxy(
    settings: &VideoProxySettings,
    timing: SourceTiming,
    shrunk_pictures: Receiver<Result<ShrunkPicture, MediaError>>,
    on_progress: &mut dyn FnMut(Timestamp) -> ControlFlow<()>,
) -> Result<VideoProxyOutcome, MediaError> {
    let mut writer: Option<ProxyWriter> = None;
    // Held back one frame: a later frame at the same time replaces it, as in
    // `video_source.rs`, where the last frame starting at a time is shown.
    let mut held_frame: Option<TimedPicture> = None;
    for shrunk in shrunk_pictures {
        let ShrunkPicture {
            timed_picture:
                TimedPicture {
                    time_in_stream_units,
                    picture,
                },
            color_space,
        } = shrunk?;
        let writer = match &mut writer {
            Some(writer) => writer,
            None => writer.insert(ProxyWriter::create(settings, timing, color_space)?),
        };
        held_frame = match held_frame.take() {
            Some(previous) if time_in_stream_units > previous.time_in_stream_units => {
                writer.encode(previous)?;
                Some(TimedPicture {
                    time_in_stream_units,
                    picture,
                })
            }
            Some(previous) => Some(TimedPicture {
                time_in_stream_units: previous.time_in_stream_units,
                picture,
            }),
            None => Some(TimedPicture {
                time_in_stream_units,
                picture,
            }),
        };
        let source_time =
            timestamp_from_stream_units(time_in_stream_units, timing.stream_time_base);
        if on_progress(source_time).is_break() {
            return Ok(VideoProxyOutcome::Cancelled);
        }
    }
    let Some(mut writer) = writer else {
        return Err(decoding_failure(
            &settings.source_path,
            "making a proxy",
            "the video has no frame",
        ));
    };
    if let Some(last_frame) = held_frame {
        writer.encode(last_frame)?;
    }
    writer.finish()?;
    Ok(VideoProxyOutcome::Finished)
}

/// A picture with its time, in the source stream's units, from the stream's start.
struct TimedPicture {
    time_in_stream_units: i64,
    picture: ffmpeg::frame::Video,
}

/// The units of the source's frame times, and how many frames it has per second.
#[derive(Debug, Clone, Copy)]
struct SourceTiming {
    stream_time_base: Rational,
    frame_rate: Option<Rational>,
}

/// The source's pictures, in presentation order, with their times.
struct ProxySource {
    input: ffmpeg::format::context::Input,
    file_path: std::path::PathBuf,
    stream_index: usize,
    timing: SourceTiming,
    stream_start_in_stream_units: i64,
    /// How the decoded pictures must be turned to be upright.
    orientation: PictureOrientation,
    decoder: ffmpeg::decoder::Video,
    end_of_file_reached: bool,
}

impl ProxySource {
    fn open(file_path: &Path) -> Result<Self, MediaError> {
        let (input, stream) = open_stream(file_path, StreamKind::Pictures)?;
        let PictureDecoder {
            stream_index,
            stream_time_base,
            stream_start_in_stream_units,
            nominal_frame_rate,
            orientation,
            decoder,
            ..
        } = open_picture_decoder(stream, file_path, DecoderThreading::Frames)?;
        let frame_rate = nominal_frame_rate
            .map(|rate| Rational::new(rate.numerator() as i32, rate.denominator() as i32));
        Ok(Self {
            input,
            file_path: file_path.to_path_buf(),
            stream_index,
            timing: SourceTiming {
                stream_time_base,
                frame_rate,
            },
            stream_start_in_stream_units,
            orientation,
            decoder,
            end_of_file_reached: false,
        })
    }

    /// The next decoded picture, or `None` at the end of the file.
    fn next_frame(&mut self) -> Result<Option<TimedPicture>, MediaError> {
        loop {
            let mut picture = ffmpeg::frame::Video::empty();
            if self.decoder.receive_frame(&mut picture).is_ok() {
                let presentation_time = picture
                    .timestamp()
                    .unwrap_or(self.stream_start_in_stream_units);
                let time_in_stream_units =
                    (presentation_time - self.stream_start_in_stream_units).max(0);
                return Ok(Some(TimedPicture {
                    time_in_stream_units,
                    picture,
                }));
            }
            if self.end_of_file_reached {
                return Ok(None);
            }
            self.feed_decoder_with_next_packet()?;
        }
    }

    fn feed_decoder_with_next_packet(&mut self) -> Result<(), MediaError> {
        for (stream, packet) in self.input.packets() {
            if stream.index() != self.stream_index {
                continue;
            }
            return self.decoder.send_packet(&packet).map_err(|error| {
                decoding_failure(&self.file_path, "decoding a video packet", error)
            });
        }
        self.end_of_file_reached = true;
        self.decoder.send_eof().map_err(|error| {
            decoding_failure(&self.file_path, "finishing the video decoding", error)
        })
    }
}

/// The proxy file being written.
struct ProxyWriter {
    output_path: std::path::PathBuf,
    output: ffmpeg::format::context::Output,
    encoder: ffmpeg::encoder::Video,
    stream_index: usize,
    /// The source stream's time base: frame times are copied as they are.
    encoder_time_base: Rational,
    stream_time_base: Rational,
    /// One frame period in `encoder_time_base` units, for the last frame's duration.
    frame_duration_in_time_base_units: i64,
}

/// What turns the source's pictures into the proxy's.
struct PictureShrinking {
    /// The files' names, for errors.
    source_path: std::path::PathBuf,
    output_path: std::path::PathBuf,
    /// Size of the proxy's pictures, upright.
    picture_size: PictureSize,
    /// How the source's pictures are turned, once shrunk.
    orientation: PictureOrientation,
    shrinker: Option<PictureShrinker>,
    sdr_converter: SdrConverter,
}

/// A swscale context for one source format and size.
struct PictureShrinker {
    source_format: Pixel,
    target_format: Pixel,
    source_width: u32,
    source_height: u32,
    scaler: ffmpeg::software::scaling::Context,
}

fn encoding_failure(output_path: &Path, step: &str, error: impl std::fmt::Display) -> MediaError {
    MediaError::EncodingFailed {
        file_path: output_path.to_path_buf(),
        reason: format!("{step}: {error}"),
    }
}

impl PictureShrinking {
    fn new(settings: &VideoProxySettings, orientation: PictureOrientation) -> Self {
        Self {
            source_path: settings.source_path.clone(),
            output_path: settings.output_path.clone(),
            picture_size: settings.picture_size,
            orientation,
            shrinker: None,
            sdr_converter: SdrConverter::default(),
        }
    }

    /// Fails when `picture` may be transparent: a proxy's pictures are opaque.
    fn refuse_transparency(&self, picture: &ffmpeg::frame::Video) -> Result<(), MediaError> {
        if !has_transparency(picture.format()) {
            return Ok(());
        }
        Err(MediaError::InvalidRequest {
            reason: format!(
                "\"{}\" may be transparent, which a proxy would lose: the preview shows it from the original",
                self.source_path.display()
            ),
        })
    }

    /// `picture` at the proxy's size, upright, as 8-bit YUV 4:2:0. It is shrunk
    /// first: there is then less to convert and to turn. RGB pictures are shrunk as
    /// RGBA, HDR and BT.2020 ones with 10 bits, then converted to
    /// [`CONVERTED_PROXY_COLOR_SPACE`].
    fn shrink(
        &mut self,
        picture: &ffmpeg::frame::Video,
    ) -> Result<ffmpeg::frame::Video, MediaError> {
        self.refuse_transparency(picture)?;
        let is_rgb = is_read_as_rgba(picture.format());
        let colors_to_convert = colors_to_convert_of(picture);
        let target_format = if is_rgb {
            Pixel::RGBA
        } else if colors_to_convert.is_some() {
            FORMAT_CONVERTED_TO_SDR
        } else {
            Pixel::YUV420P
        };
        let matches_picture = self.shrinker.as_ref().is_some_and(|shrinker| {
            shrinker.source_format == picture.format()
                && shrinker.target_format == target_format
                && shrinker.source_width == picture.width()
                && shrinker.source_height == picture.height()
        });
        if !matches_picture {
            let shrunk_size = self.orientation.turned_size(self.picture_size);
            let scaler = ffmpeg::software::scaling::Context::get(
                picture.format(),
                picture.width(),
                picture.height(),
                target_format,
                shrunk_size.width_in_pixels,
                shrunk_size.height_in_pixels,
                ffmpeg::software::scaling::Flags::BICUBIC,
            )
            .map_err(|error| {
                encoding_failure(&self.output_path, "preparing the picture scaler", error)
            })?;
            self.shrinker = Some(PictureShrinker {
                source_format: picture.format(),
                target_format,
                source_width: picture.width(),
                source_height: picture.height(),
                scaler,
            });
        }
        let shrinker = self.shrinker.as_mut().ok_or_else(|| {
            encoding_failure(
                &self.output_path,
                "preparing the picture scaler",
                "no scaler",
            )
        })?;
        let mut shrunk = ffmpeg::frame::Video::empty();
        shrinker
            .scaler
            .run(picture, &mut shrunk)
            .map_err(|error| encoding_failure(&self.output_path, "shrinking a picture", error))?;
        if is_rgb {
            shrunk = yuv420p_picture_from_rgba(&shrunk, &self.output_path)?;
        } else if let Some(colors) = colors_to_convert {
            let colors = colors_after_scaling(picture.format(), colors);
            let converted =
                converted_to_sdr(&mut self.sdr_converter, &shrunk, colors).map_err(|error| {
                    encoding_failure(&self.output_path, "converting an HDR picture", error)
                })?;
            shrunk = yuv420p_picture_of(&converted);
        }
        if self.orientation.is_upright() {
            Ok(shrunk)
        } else {
            Ok(turned_yuv420p_picture(
                &shrunk,
                self.orientation,
                self.picture_size,
            ))
        }
    }
}

impl ProxyWriter {
    /// Creates the file and its encoder, for pictures in `color_space`.
    fn create(
        settings: &VideoProxySettings,
        timing: SourceTiming,
        color_space: YuvColorSpace,
    ) -> Result<Self, MediaError> {
        let output_path = settings.output_path.clone();
        let mut output = ffmpeg::format::output_as(&output_path, "mp4")
            .map_err(|error| encoding_failure(&output_path, "creating the file", error))?;
        let needs_global_header = output
            .format()
            .flags()
            .contains(ffmpeg::format::Flags::GLOBAL_HEADER);
        let request = EncoderRequest {
            settings,
            time_base: timing.stream_time_base,
            frame_rate: timing.frame_rate,
            color_space,
            needs_global_header,
        };
        let mut tried_encoder_names = Vec::new();
        let mut opened = None;
        for encoder_name in PROXY_VIDEO_ENCODERS {
            let Some(codec) = ffmpeg::encoder::find_by_name(encoder_name) else {
                continue;
            };
            tried_encoder_names.push(encoder_name.to_string());
            if let Some(encoder) = open_proxy_encoder(codec, encoder_name, &request) {
                opened = Some((codec, encoder));
                break;
            }
        }
        let Some((codec, encoder)) = opened else {
            return Err(MediaError::NoUsableVideoEncoder {
                codec_name: "H.264".to_string(),
                tried_encoder_names,
                hint: "check that FFmpeg was built with libx264".to_string(),
            });
        };
        let mut stream = output
            .add_stream(codec)
            .map_err(|error| encoding_failure(&output_path, "adding the video stream", error))?;
        stream.set_parameters(&encoder);
        stream.set_time_base(timing.stream_time_base);
        let stream_index = stream.index();
        output
            .write_header()
            .map_err(|error| encoding_failure(&output_path, "writing the file header", error))?;
        // The muxer may change the stream time base while writing the header.
        let stream_time_base = output
            .stream(stream_index)
            .map(|stream| stream.time_base())
            .ok_or_else(|| {
                encoding_failure(
                    &output_path,
                    "reading the stream time base",
                    "missing stream",
                )
            })?;
        Ok(Self {
            output_path,
            output,
            encoder,
            stream_index,
            encoder_time_base: timing.stream_time_base,
            stream_time_base,
            frame_duration_in_time_base_units: frame_duration_in_units(
                timing.stream_time_base,
                timing.frame_rate,
            ),
        })
    }

    /// Encodes one picture at its time, then writes the packets that are ready.
    fn encode(&mut self, timed_picture: TimedPicture) -> Result<(), MediaError> {
        let TimedPicture {
            time_in_stream_units,
            mut picture,
        } = timed_picture;
        picture.set_pts(Some(time_in_stream_units));
        self.encoder
            .send_frame(&picture)
            .map_err(|error| encoding_failure(&self.output_path, "encoding a frame", error))?;
        self.write_ready_packets()
    }

    fn write_ready_packets(&mut self) -> Result<(), MediaError> {
        let mut packet = ffmpeg::Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            packet.set_stream(self.stream_index);
            // Without a duration, the last frame gets none and players drop it.
            if packet.duration() <= 0 {
                packet.set_duration(self.frame_duration_in_time_base_units);
            }
            packet.rescale_ts(self.encoder_time_base, self.stream_time_base);
            packet
                .write_interleaved(&mut self.output)
                .map_err(|error| {
                    encoding_failure(&self.output_path, "writing video data", error)
                })?;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(), MediaError> {
        self.encoder
            .send_eof()
            .map_err(|error| encoding_failure(&self.output_path, "finishing the video", error))?;
        self.write_ready_packets()?;
        self.output.write_trailer().map_err(|error| {
            encoding_failure(&self.output_path, "writing the end of the file", error)
        })
    }
}

/// An FFmpeg RGBA picture as 8-bit YUV 4:2:0 in [`CONVERTED_PROXY_COLOR_SPACE`],
/// converted by [`YuvPicture::from_rgba`] as the export converts its canvas.
fn yuv420p_picture_from_rgba(
    rgba_picture: &ffmpeg::frame::Video,
    output_path: &Path,
) -> Result<ffmpeg::frame::Video, MediaError> {
    let image = copy_rgba_plane(rgba_picture, output_path)
        .map_err(|error| encoding_failure(output_path, "converting a picture", error))?;
    Ok(yuv420p_picture_of(&YuvPicture::from_rgba(
        &image,
        CONVERTED_PROXY_COLOR_SPACE,
    )))
}

/// A picture as an FFmpeg one, to encode it.
fn yuv420p_picture_of(converted: &YuvPicture) -> ffmpeg::frame::Video {
    let (width, height) = (converted.width(), converted.height());
    let mut picture = ffmpeg::frame::Video::new(Pixel::YUV420P, width, height);
    let (matrix, range) = color_tags_of(converted.color_space());
    picture.set_color_space(matrix);
    picture.set_color_range(range);
    let chroma_width = YuvPicture::chroma_width(width) as usize;
    let planes = [
        (converted.y_plane(), width as usize),
        (converted.u_plane(), chroma_width),
        (converted.v_plane(), chroma_width),
    ];
    for (plane_index, (plane, row_length)) in planes.into_iter().enumerate() {
        let stride = picture.stride(plane_index);
        let destination = picture.data_mut(plane_index);
        for (row, values) in plane.chunks_exact(row_length).enumerate() {
            destination[row * stride..row * stride + row_length].copy_from_slice(values);
        }
    }
    picture
}

/// An 8-bit YUV 4:2:0 picture turned by `orientation`, of `turned_size`.
fn turned_yuv420p_picture(
    picture: &ffmpeg::frame::Video,
    orientation: PictureOrientation,
    turned_size: PictureSize,
) -> ffmpeg::frame::Video {
    let mut turned = ffmpeg::frame::Video::new(
        Pixel::YUV420P,
        turned_size.width_in_pixels,
        turned_size.height_in_pixels,
    );
    turned.set_color_space(picture.color_space());
    turned.set_color_range(picture.color_range());
    let (width, height) = (picture.width(), picture.height());
    let plane_sizes = [
        (width, height),
        (
            YuvPicture::chroma_width(width),
            YuvPicture::chroma_height(height),
        ),
        (
            YuvPicture::chroma_width(width),
            YuvPicture::chroma_height(height),
        ),
    ];
    for (plane, (plane_width, plane_height)) in plane_sizes.into_iter().enumerate() {
        let turned_stride = turned.stride(plane);
        turn_plane::<1>(
            SourcePlane {
                bytes: picture.data(plane),
                stride: picture.stride(plane),
                width: plane_width as usize,
                height: plane_height as usize,
            },
            orientation,
            turned.data_mut(plane),
            turned_stride,
        );
    }
    turned
}

/// What an encoder is opened with.
struct EncoderRequest<'settings> {
    settings: &'settings VideoProxySettings,
    time_base: Rational,
    frame_rate: Option<Rational>,
    color_space: YuvColorSpace,
    needs_global_header: bool,
}

/// Configures and opens one encoder; `None` if it cannot start here.
fn open_proxy_encoder(
    codec: ffmpeg::Codec,
    encoder_name: &str,
    request: &EncoderRequest<'_>,
) -> Option<ffmpeg::encoder::Video> {
    let mut encoder = ffmpeg::codec::context::Context::new_with_codec(codec)
        .encoder()
        .video()
        .ok()?;
    let PictureSize {
        width_in_pixels: width,
        height_in_pixels: height,
    } = request.settings.picture_size;
    encoder.set_width(width);
    encoder.set_height(height);
    encoder.set_format(Pixel::YUV420P);
    encoder.set_time_base(request.time_base);
    encoder.set_frame_rate(request.frame_rate);
    encoder.set_gop(request.settings.frames_per_keyframe);
    // Without B-frames, frames come out in order and a jump decodes fewer of them.
    encoder.set_max_b_frames(0);
    // Every core: FFmpeg's default for encoders is a single thread.
    encoder.set_threading(ffmpeg::codec::threading::Config::kind(
        ffmpeg::codec::threading::Type::Frame,
    ));
    let (matrix, range) = color_tags_of(request.color_space);
    encoder.set_colorspace(matrix);
    encoder.set_color_range(range);
    if request.needs_global_header {
        encoder.set_flags(ffmpeg::codec::Flags::GLOBAL_HEADER);
    }
    let mut options = ffmpeg::Dictionary::new();
    if encoder_name == "libx264" {
        options.set("preset", LIBX264_PRESET);
        options.set("tune", LIBX264_TUNING);
        options.set("crf", LIBX264_CONSTANT_RATE_FACTOR);
        options.set("x264-params", &format!("slices={PROXY_SLICES_PER_FRAME}"));
    } else {
        let frames_per_second = request
            .frame_rate
            .map_or(FALLBACK_FRAMES_PER_SECOND as f64, f64::from);
        let bits_per_second =
            f64::from(width) * f64::from(height) * frames_per_second * OPENH264_BITS_PER_PIXEL;
        encoder.set_bit_rate(bits_per_second as usize);
    }
    encoder.open_with(options).ok()
}

/// The colour space a proxy of `picture`'s video is tagged with: for YUV
/// pictures, the one they are read in (`picture_conversion.rs`), as the scaler
/// keeps the values, except the old full-range `yuvj` formats, which it turns
/// into limited range; for RGB, HDR and BT.2020 pictures, the one they are
/// converted to.
fn proxy_color_space_of(picture: &ffmpeg::frame::Video) -> YuvColorSpace {
    if is_read_as_rgba(picture.format()) || colors_to_convert_of(picture).is_some() {
        return CONVERTED_PROXY_COLOR_SPACE;
    }
    let mut color_space = color_space_of(picture);
    if is_full_range_format(picture.format()) {
        color_space.range = YuvRange::Limited;
    }
    color_space
}

/// FFmpeg's tags for a colour space. Both matrices are tagged explicitly: an
/// untagged proxy smaller than HD would otherwise be read as BT.601.
fn color_tags_of(color_space: YuvColorSpace) -> (ffmpeg::color::Space, ffmpeg::color::Range) {
    let matrix = match color_space.matrix {
        YuvMatrix::Bt709 => ffmpeg::color::Space::BT709,
        YuvMatrix::Bt601 => ffmpeg::color::Space::SMPTE170M,
    };
    let range = match color_space.range {
        YuvRange::Limited => ffmpeg::color::Range::MPEG,
        YuvRange::Full => ffmpeg::color::Range::JPEG,
    };
    (matrix, range)
}

/// One frame period in `time_base` units (at least one unit).
fn frame_duration_in_units(time_base: Rational, frame_rate: Option<Rational>) -> i64 {
    let (frames, seconds) = frame_rate
        .filter(|rate| rate.numerator() > 0 && rate.denominator() > 0)
        .map_or((FALLBACK_FRAMES_PER_SECOND, 1), |rate| {
            (i64::from(rate.numerator()), i64::from(rate.denominator()))
        });
    let (units_numerator, units_denominator) = (
        i64::from(time_base.numerator()).max(1),
        i64::from(time_base.denominator()).max(1),
    );
    // seconds per frame / seconds per unit = (seconds / frames) × (denominator / numerator).
    ((seconds * units_denominator) / (frames * units_numerator)).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shrinking step that makes pictures of 32 by 18 pixels.
    fn small_shrinking() -> PictureShrinking {
        let settings = VideoProxySettings {
            source_path: "source.mp4".into(),
            output_path: "proxy.mp4".into(),
            picture_size: PictureSize {
                width_in_pixels: 32,
                height_in_pixels: 18,
            },
            frames_per_keyframe: 5,
        };
        PictureShrinking::new(&settings, PictureOrientation::UPRIGHT)
    }

    fn decoded_picture(time_in_stream_units: i64) -> TimedPicture {
        TimedPicture {
            time_in_stream_units,
            picture: ffmpeg::frame::Video::new(Pixel::YUV420P, 64, 36),
        }
    }

    #[test]
    fn an_error_comes_after_the_pictures_before_it_and_ends_the_step() {
        let (decoded_sender, decoded_pictures) = sync_channel(4);
        for decoded in [
            Ok(decoded_picture(0)),
            Ok(decoded_picture(1)),
            Err(decoding_failure(
                Path::new("source.mp4"),
                "decoding a video packet",
                "damaged",
            )),
            Ok(decoded_picture(3)),
        ] {
            decoded_sender.send(decoded).ok();
        }
        // The sender stays open: only the error ends the step.
        let (shrunk_sender, shrunk_pictures) = sync_channel(4);
        send_shrunk_pictures(small_shrinking(), decoded_pictures, &shrunk_sender);
        drop(shrunk_sender);
        let given: Vec<Option<i64>> = shrunk_pictures
            .iter()
            .map(|shrunk| Some(shrunk.ok()?.timed_picture.time_in_stream_units))
            .collect();
        assert_eq!(given, [Some(0), Some(1), None]);
        // The decoding step finds nobody to take its next picture, and stops.
        assert!(decoded_sender.send(Ok(decoded_picture(4))).is_err());
    }

    #[test]
    fn a_step_ends_when_nobody_takes_its_pictures() {
        let (decoded_sender, decoded_pictures) = sync_channel(4);
        for time in 0..4 {
            decoded_sender.send(Ok(decoded_picture(time))).ok();
        }
        let (shrunk_sender, shrunk_pictures) = sync_channel(1);
        drop(shrunk_pictures);
        send_shrunk_pictures(small_shrinking(), decoded_pictures, &shrunk_sender);
        assert!(decoded_sender.send(Ok(decoded_picture(4))).is_err());
    }

    #[test]
    fn sample_layouts_are_read_from_pixel_formats() {
        assert_eq!(
            sample_layout_of(Pixel::YUV420P),
            (8, ChromaSubsampling::Yuv420)
        );
        assert_eq!(
            sample_layout_of(Pixel::NV12),
            (8, ChromaSubsampling::Yuv420)
        );
        assert_eq!(
            sample_layout_of(Pixel::YUV420P10LE),
            (10, ChromaSubsampling::Yuv420)
        );
        assert_eq!(
            sample_layout_of(Pixel::YUV422P10LE),
            (10, ChromaSubsampling::Yuv422)
        );
        assert_eq!(
            sample_layout_of(Pixel::YUV444P12LE),
            (12, ChromaSubsampling::Yuv444)
        );
        assert_eq!(
            sample_layout_of(Pixel::P010LE),
            (10, ChromaSubsampling::Yuv420)
        );
        assert_eq!(
            sample_layout_of(Pixel::GRAY8),
            (8, ChromaSubsampling::Other)
        );
        assert_eq!(sample_layout_of(Pixel::RGBA), (8, ChromaSubsampling::Other));
        assert_eq!(
            sample_layout_of(Pixel::None),
            (8, ChromaSubsampling::Yuv420)
        );
    }

    #[test]
    fn frame_durations_follow_the_time_base() {
        let thirty = Some(Rational::new(30, 1));
        assert_eq!(
            frame_duration_in_units(Rational::new(1, 15_360), thirty),
            512
        );
        assert_eq!(
            frame_duration_in_units(Rational::new(1, 90_000), thirty),
            3_000
        );
        let ntsc = Some(Rational::new(30_000, 1_001));
        assert_eq!(
            frame_duration_in_units(Rational::new(1, 30_000), ntsc),
            1_001
        );
        assert_eq!(frame_duration_in_units(Rational::new(1, 600), None), 20);
    }

    #[test]
    fn proxies_are_always_tagged_with_their_matrix() {
        let (matrix, range) = color_tags_of(YuvColorSpace {
            matrix: YuvMatrix::Bt601,
            range: YuvRange::Full,
        });
        assert_eq!(matrix, ffmpeg::color::Space::SMPTE170M);
        assert_eq!(range, ffmpeg::color::Range::JPEG);
    }
}
