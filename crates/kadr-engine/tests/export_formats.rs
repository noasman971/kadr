//! Phase 8n's export formats through the engine (decision records 0100 to
//! 0102): an HEVC video, an animated GIF of the timeline or a range, the
//! sound alone, and a still picture, each read back to check its pictures
//! (barcodes), its sound (beeps) and its length.
//!
//! Every test renders on the CPU, so the files run in parallel without
//! waiting for a turn on the GPU.

// Test helpers panic with the error on failure, which is how a test should fail.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs::File;
use std::path::{Path, PathBuf};

use kadr_core::clip::PlaybackSpeed;
use kadr_core::commands::SetTrackMuted;
use kadr_core::history::EditSession;
use kadr_core::media_asset::PictureSize;
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::{FrameRate, TICKS_PER_SECOND, TimeRange, TimeSpan, Timestamp};
use kadr_engine::quick_assembly::assemble_project_from_files;
use kadr_engine::{
    ExportCancellation, ExportError, ExportReport, ExportRequest, FileExport, GifExportRequest,
    PictureFileFormat, RendererPreference, SoundExportRequest, SoundFileFormat,
    StillPictureRequest, VideoCodec, VideoQuality, export_file, timeline_has_sound,
};
use kadr_media::test_patterns::{
    BeepPattern, TestVideoDescription, find_beep_starts, read_frame_index_barcode, write_test_video,
};
use kadr_media::{
    AudioSegmentRequest, EncodingSpeed, MediaBackend, VideoEncoderPreference, VideoFrame,
};

mod support;
use support::{keep_export_for_inspection, test_media_backend};

const SAMPLE_RATE: u32 = 48_000;
const BEEP_FREQUENCY: f32 = 1_000.0;
const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
const SOURCE_SECONDS: u64 = 4;
/// Covers AAC's and MP3's delay, as in `export_sync.rs`.
const BEEP_TOLERANCE: TimeSpan = TimeSpan::from_milliseconds(20);
/// One AAC or MP3 frame of padding at most.
const LENGTH_TOLERANCE: TimeSpan = TimeSpan::from_milliseconds(30);

/// A project showing a 4 s video of barcodes that beeps every second.
fn barcode_project(directory: &Path) -> Project {
    let backend = test_media_backend();
    let source_path = directory.join("source.mp4");
    let duration = TimeSpan::from_whole_seconds(SOURCE_SECONDS);
    write_test_video(
        &backend,
        &TestVideoDescription {
            output_path: source_path.clone(),
            width_in_pixels: WIDTH,
            height_in_pixels: HEIGHT,
            frame_rate: FrameRate::FPS_30,
            duration,
            audio_sample_rate_in_hertz: SAMPLE_RATE,
            sound: BeepPattern::every_second(
                BEEP_FREQUENCY,
                0.5,
                duration,
                TimeSpan::from_milliseconds(100),
            ),
        },
    )
    .unwrap();
    assemble_project_from_files(
        &backend,
        &[source_path],
        ProjectSettings {
            canvas_size: PictureSize {
                width_in_pixels: WIDTH,
                height_in_pixels: HEIGHT,
            },
            ..ProjectSettings::landscape_1080p()
        },
        TimeSpan::from_whole_seconds(5),
    )
    .unwrap()
}

fn export(project: &Project, export: &FileExport) -> Result<ExportReport, ExportError> {
    let mut last_progress = None;
    let result = export_file(
        project,
        &test_media_backend(),
        export,
        &mut |progress| last_progress = Some(progress),
        &ExportCancellation::new(),
    );
    if result.is_ok() {
        let progress = last_progress.expect("an export reports its progress");
        assert_eq!(progress.encoded_frame_count, progress.total_frame_count);
        assert_eq!(
            progress.total_frame_count,
            export.total_step_count(project),
            "the progress counts the steps announced"
        );
    }
    result
}

fn seconds(value: u64) -> Timestamp {
    Timestamp::from_whole_seconds(value)
}

/// The pictures of a GIF, each drawn over the previous one as its disposal
/// says, with the delay of each, in hundredths of a second.
fn decode_gif(file_path: &Path) -> (PictureSize, Vec<(image::RgbaImage, u16)>) {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options.read_info(File::open(file_path).unwrap()).unwrap();
    let (width, height) = (u32::from(decoder.width()), u32::from(decoder.height()));
    let mut canvas = image::RgbaImage::new(width, height);
    let mut pictures = Vec::new();
    while let Some(frame) = decoder.read_next_frame().unwrap() {
        assert_eq!(frame.dispose, gif::DisposalMethod::Keep);
        for row in 0..u32::from(frame.height) {
            for column in 0..u32::from(frame.width) {
                let index = ((row * u32::from(frame.width) + column) * 4) as usize;
                let pixel = &frame.buffer[index..index + 4];
                if pixel[3] != 0 {
                    canvas.put_pixel(
                        u32::from(frame.left) + column,
                        u32::from(frame.top) + row,
                        image::Rgba([pixel[0], pixel[1], pixel[2], pixel[3]]),
                    );
                }
            }
        }
        pictures.push((canvas.clone(), frame.delay));
    }
    (
        PictureSize {
            width_in_pixels: width,
            height_in_pixels: height,
        },
        pictures,
    )
}

/// The source frame each GIF picture shows, read from its barcode, repeated
/// once per hundredth of a second it lasts: comparable whatever frames the
/// writer merged.
fn source_frame_every_centisecond(pictures: &[(image::RgbaImage, u16)]) -> Vec<u32> {
    pictures
        .iter()
        .flat_map(|(picture, delay)| {
            let frame_index = read_frame_index_barcode(&VideoFrame::Rgba(picture.clone()));
            std::iter::repeat_n(frame_index, usize::from(*delay))
        })
        .collect()
}

/// The source frame shown at each hundredth of a second of a GIF of
/// `frames_per_second` starting at `start_in_seconds`, from what the writer
/// was asked.
fn expected_source_frames(
    start_in_seconds: u64,
    frames_per_second: u32,
    centiseconds: usize,
) -> Vec<u32> {
    let gif_rate = FrameRate::new(frames_per_second, 1).unwrap();
    (0..centiseconds)
        .map(|centisecond| {
            // The GIF frame showing at this hundredth (delays are rounded to
            // the nearest hundredth, so its start may move by half of one).
            let moment = Timestamp::from_ticks(
                (centisecond as u64 * TICKS_PER_SECOND + TICKS_PER_SECOND / 200) / 100,
            );
            let gif_frame_start = gif_rate.frame_start_at_or_before(moment);
            let timeline_time = Timestamp::ZERO
                + TimeSpan::from_whole_seconds(start_in_seconds)
                + TimeSpan::from_ticks(gif_frame_start.ticks());
            u32::try_from(FrameRate::FPS_30.frame_index_at(timeline_time)).unwrap()
        })
        .collect()
}

fn assert_shows_expected_frames(found: &[u32], expected: &[u32]) {
    assert_eq!(found.len(), expected.len(), "total length in hundredths");
    let mismatches = found
        .iter()
        .zip(expected)
        .filter(|(found, expected)| found != expected)
        .count();
    // Rounding a delay to the nearest hundredth moves a frame change by
    // at most one hundredth.
    assert!(
        mismatches <= expected.len() / 10,
        "{mismatches} hundredths show another frame\nfound:    {found:?}\nexpected: {expected:?}"
    );
}

#[test]
fn a_gif_of_the_timeline_shows_every_frame_at_its_time_and_loops() {
    let directory = tempfile::tempdir().unwrap();
    let project = barcode_project(directory.path());
    let output_path = directory.path().join("timeline.gif");

    let report = export(
        &project,
        &FileExport::AnimatedGif(GifExportRequest {
            output_path: output_path.clone(),
            shorter_side_in_pixels: 240,
            frames_per_second: 10,
            range: None,
            renderer_preference: RendererPreference::CpuOnly,
        }),
    )
    .unwrap();

    keep_export_for_inspection(&output_path, "timeline.gif");
    assert_eq!(report.encoder_name, "gif");
    assert_eq!(report.frame_count, 40);
    let (size, pictures) = decode_gif(&output_path);
    assert_eq!(
        size,
        PictureSize {
            width_in_pixels: WIDTH,
            height_in_pixels: HEIGHT
        }
    );
    let found = source_frame_every_centisecond(&pictures);
    assert_shows_expected_frames(&found, &expected_source_frames(0, 10, 400));
    let bytes = std::fs::read(&output_path).unwrap();
    assert!(
        bytes.windows(11).any(|window| window == b"NETSCAPE2.0"),
        "the GIF loops"
    );
}

#[test]
fn a_gif_of_a_range_starts_there_and_takes_the_smaller_size() {
    let directory = tempfile::tempdir().unwrap();
    let project = barcode_project(directory.path());
    let output_path = directory.path().join("range.gif");

    export(
        &project,
        &FileExport::AnimatedGif(GifExportRequest {
            output_path: output_path.clone(),
            shorter_side_in_pixels: 120,
            frames_per_second: 15,
            range: TimeRange::new(seconds(1), seconds(3)),
            renderer_preference: RendererPreference::CpuOnly,
        }),
    )
    .unwrap();

    let (size, pictures) = decode_gif(&output_path);
    assert_eq!(
        size,
        PictureSize {
            width_in_pixels: 160,
            height_in_pixels: 120
        }
    );
    let total: u32 = pictures.iter().map(|(_, delay)| u32::from(*delay)).sum();
    assert_eq!(total, 200, "two seconds, in hundredths");
    let first = read_frame_index_barcode(&VideoFrame::Rgba(pictures[0].0.clone()));
    assert_eq!(first, 30, "the range starts at 1 s, source frame 30");
}

#[test]
fn gifs_refuse_what_they_cannot_hold() {
    let directory = tempfile::tempdir().unwrap();
    let project = barcode_project(directory.path());
    let request = GifExportRequest {
        output_path: directory.path().join("refused.gif"),
        shorter_side_in_pixels: 320,
        frames_per_second: 15,
        range: None,
        renderer_preference: RendererPreference::CpuOnly,
    };
    let refused = [
        GifExportRequest {
            frames_per_second: 60,
            ..request.clone()
        },
        GifExportRequest {
            shorter_side_in_pixels: 1080,
            ..request.clone()
        },
        GifExportRequest {
            range: TimeRange::new(seconds(2), seconds(5)),
            ..request.clone()
        },
    ];
    for request in refused {
        let error = export(&project, &FileExport::AnimatedGif(request.clone())).unwrap_err();
        assert!(
            matches!(error, ExportError::InvalidSettings { .. }),
            "{request:?}: {error}"
        );
        assert!(!request.output_path.exists());
    }
}

/// Where the beeps start in a sound file, and how long it lasts.
fn beeps_and_length_of(file_path: &Path) -> (Vec<Timestamp>, TimeSpan) {
    let backend = test_media_backend();
    let length = backend.probe(file_path).unwrap().duration.unwrap();
    let duration = TimeSpan::from_whole_seconds(SOURCE_SECONDS);
    let sound = backend
        .decode_audio_segment(&AudioSegmentRequest {
            file_path: file_path.to_path_buf(),
            source_start: Timestamp::ZERO,
            source_end: Timestamp::ZERO + duration,
            speed: PlaybackSpeed::NORMAL,
            output_sample_rate_in_hertz: SAMPLE_RATE,
            output_samples_per_channel: (SOURCE_SECONDS * u64::from(SAMPLE_RATE)) as usize,
        })
        .unwrap();
    (find_beep_starts(&sound, BEEP_FREQUENCY), length)
}

#[test]
fn the_sound_alone_keeps_every_beep_in_place_in_each_format_this_machine_writes() {
    let directory = tempfile::tempdir().unwrap();
    let project = barcode_project(directory.path());
    let capabilities = test_media_backend().export_capabilities();
    for format in SoundFileFormat::ALL {
        let output_path: PathBuf = directory
            .path()
            .join(format!("sound.{}", format.file_extension()));
        let export_request = FileExport::Sound(SoundExportRequest {
            output_path: output_path.clone(),
            format,
        });
        if let Some(reason) = capabilities.sound_unavailability_reason(format) {
            let error = export(&project, &export_request).unwrap_err();
            assert!(
                matches!(error, ExportError::FormatUnavailable { .. }),
                "{format:?}: {error}"
            );
            eprintln!("{format:?} is not written here: {reason}");
            continue;
        }

        let report = export(&project, &export_request).unwrap();

        keep_export_for_inspection(&output_path, &format!("sound.{}", format.file_extension()));
        assert_eq!(report.frame_count, 0);
        let (beeps, length) = beeps_and_length_of(&output_path);
        assert!(
            length
                .ticks()
                .abs_diff(TimeSpan::from_whole_seconds(SOURCE_SECONDS).ticks())
                <= LENGTH_TOLERANCE.ticks(),
            "{format:?} lasts {length}"
        );
        assert_eq!(beeps.len() as u64, SOURCE_SECONDS, "{format:?}: {beeps:?}");
        for (second, beep) in (0..SOURCE_SECONDS).zip(&beeps) {
            assert!(
                beep.ticks().abs_diff(seconds(second).ticks()) <= BEEP_TOLERANCE.ticks(),
                "{format:?}: beep at {beep}, expected {second} s"
            );
        }
    }
}

#[test]
fn a_timeline_with_nothing_heard_has_no_sound_to_export() {
    let directory = tempfile::tempdir().unwrap();
    let project = barcode_project(directory.path());
    assert!(timeline_has_sound(&project));
    let track_id = project.timeline().tracks()[0].id;
    let mut session = EditSession::new(project).unwrap();
    session.execute(SetTrackMuted::new(track_id, true)).unwrap();
    let muted = session.into_project();

    assert!(!timeline_has_sound(&muted));
    let error = export(
        &muted,
        &FileExport::Sound(SoundExportRequest {
            output_path: directory.path().join("silence.wav"),
            format: SoundFileFormat::Wav,
        }),
    )
    .unwrap_err();
    assert!(matches!(error, ExportError::NoSound), "{error}");
}

fn read_picture(file_path: &Path) -> image::RgbaImage {
    image::ImageReader::open(file_path)
        .unwrap()
        .with_guessed_format()
        .unwrap()
        .decode()
        .unwrap()
        .to_rgba8()
}

#[test]
fn a_still_picture_is_the_frame_at_the_playhead() {
    let directory = tempfile::tempdir().unwrap();
    let project = barcode_project(directory.path());
    let cases = [
        (
            PictureFileFormat::Png,
            Timestamp::from_milliseconds(2_510),
            75,
        ),
        // At the timeline's end, its last frame.
        (PictureFileFormat::Jpeg, seconds(SOURCE_SECONDS), 119),
    ];
    for (format, time, expected_frame) in cases {
        let output_path = directory
            .path()
            .join(format!("still.{}", format.file_extension()));

        let report = export(
            &project,
            &FileExport::StillPicture(StillPictureRequest {
                output_path: output_path.clone(),
                format,
                time,
                renderer_preference: RendererPreference::CpuOnly,
            }),
        )
        .unwrap();

        keep_export_for_inspection(&output_path, &format!("still.{}", format.file_extension()));
        assert_eq!(report.frame_count, 1);
        let picture = read_picture(&output_path);
        assert_eq!(picture.dimensions(), (WIDTH, HEIGHT));
        assert_eq!(
            read_frame_index_barcode(&VideoFrame::Rgba(picture)),
            expected_frame,
            "{format:?} at {time}"
        );
    }
}

#[test]
fn an_hevc_export_reads_back_or_says_why_it_cannot_be_written() {
    let directory = tempfile::tempdir().unwrap();
    let project = barcode_project(directory.path());
    let output_path = directory.path().join("hevc.mp4");
    let request = FileExport::Video(ExportRequest {
        output_path: output_path.clone(),
        video_codec: VideoCodec::Hevc,
        video_quality: VideoQuality::Recommended,
        video_encoder_preference: VideoEncoderPreference::HardwareFirst,
        encoding_speed: EncodingSpeed::Fast,
        renderer_preference: RendererPreference::CpuOnly,
        copies_unchanged_parts: false,
    });
    let backend = test_media_backend();
    if let Some(reason) = backend
        .export_capabilities()
        .video_unavailability_reason(VideoCodec::Hevc, VideoEncoderPreference::HardwareFirst)
    {
        let error = export(&project, &request).unwrap_err();
        assert!(matches!(error, ExportError::FormatUnavailable { .. }));
        assert!(error.to_string().contains("HEVC"), "{error}");
        eprintln!("HEVC is not written here: {reason}");
        return;
    }

    let report = export(&project, &request).unwrap();

    keep_export_for_inspection(&output_path, "hevc.mp4");
    eprintln!("HEVC written with {}", report.encoder_name);
    assert_eq!(
        backend
            .describe_video_stream(&output_path)
            .unwrap()
            .codec_name,
        "hevc"
    );
    let mut source = backend.open_video_source(&output_path).unwrap();
    for frame_index in [0, 45, 119] {
        let frame = source
            .frame_at(FrameRate::FPS_30.timestamp_of_frame(frame_index))
            .unwrap();
        assert_eq!(u64::from(read_frame_index_barcode(&frame)), frame_index);
    }
}

#[test]
fn a_custom_bit_rate_out_of_bounds_is_refused_before_writing() {
    let directory = tempfile::tempdir().unwrap();
    let project = barcode_project(directory.path());
    let output_path = directory.path().join("refused.mp4");
    let error = export(
        &project,
        &FileExport::Video(ExportRequest {
            output_path: output_path.clone(),
            video_codec: VideoCodec::H264,
            video_quality: VideoQuality::CustomBitRate {
                bits_per_second: 1_000_000_000,
            },
            video_encoder_preference: VideoEncoderPreference::SoftwareOnly,
            encoding_speed: EncodingSpeed::Fast,
            renderer_preference: RendererPreference::CpuOnly,
            copies_unchanged_parts: false,
        }),
    )
    .unwrap_err();
    assert!(
        matches!(error, ExportError::InvalidSettings { .. }),
        "{error}"
    );
    assert!(!output_path.exists());
}
