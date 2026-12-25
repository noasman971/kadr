//! Measures how fast the FFmpeg backend reads a video's pictures and sound, with a
//! fingerprint of all it read: two versions of Kadr that print the same fingerprints
//! gave the same pictures and the same sound (decision record 0078).
//!
//! ```powershell
//! cargo run --release -p kadr-media --example reading_speed -- video.mp4
//! cargo run --release -p kadr-media --example reading_speed -- proxy.mp4 --proxy
//! cargo run --release -p kadr-media --example reading_speed -- video.mp4 --preview 1920
//! cargo run --release -p kadr-media --example reading_speed -- video.mp4 --sound
//! ```
//!
//! `--proxy` opens the file as a proxy, `--preview` as an original shown by the
//! preview at that size, and `--sound` reads the sound instead of the pictures.

use std::error::Error;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kadr_core::clip::PlaybackSpeed;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_media::{AudioSegmentRequest, FfmpegBackend, MediaBackend, VideoFrame, VideoFrameSource};

/// Frames read in order, after a few that are not counted.
const FRAMES_IN_ORDER: u64 = 90;
/// Random moments jumped to.
const JUMP_COUNT: u64 = 24;
/// How many times the video is opened again, up to its first picture.
const OPENING_COUNT: u32 = 12;
/// Frames stepped back, one at a time.
const STEPS_BACK: u64 = 30;
/// Moves forward, as when the playhead is dragged.
const DRAG_COUNT: u64 = 40;
/// How far each of those moves goes, in milliseconds, in turn.
const DRAG_DISTANCES_IN_MILLISECONDS: [u64; 6] = [500, 700, 1_000, 1_300, 1_600, 2_000];
/// The sample rate waveforms are made from.
const WAVEFORM_SAMPLE_RATE: u32 = 8_000;
/// The sample rate of the preview's and the export's sound.
const PLAYBACK_SAMPLE_RATE: u32 = 48_000;
/// Pieces of sound read one after the other, and their length.
const SOUND_PIECE_COUNT: u64 = 24;
const SOUND_PIECE_IN_MILLISECONDS: u64 = 2_000;

fn main() -> Result<(), Box<dyn Error>> {
    let mut video = None;
    let mut reads_sound = false;
    let mut opening = Opening::Original;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--sound" => reads_sound = true,
            "--proxy" => opening = Opening::Proxy,
            "--preview" => {
                let longer_side = arguments.next().ok_or("--preview takes a size")?;
                opening = Opening::ForPreview(longer_side.parse()?);
            }
            _ => video = Some(PathBuf::from(argument)),
        }
    }
    let video =
        video.ok_or("usage: reading_speed <video> [--proxy | --preview LONGER_SIDE] [--sound]")?;
    // As the preview reads: a pool of every processor ends with the slowest of them
    // (decision record 0131).
    let _parallel_loops_on_this_thread = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .use_current_thread()
        .build_global();
    let backend = FfmpegBackend::new()?;
    if reads_sound {
        measure_sound(&backend, &video)
    } else {
        measure_pictures(&backend, &video, opening)
    }
}

/// How the pictures are opened.
#[derive(Clone, Copy)]
enum Opening {
    Original,
    ForPreview(u32),
    Proxy,
}

impl Opening {
    fn open(
        self,
        backend: &FfmpegBackend,
        video: &Path,
    ) -> Result<Box<dyn VideoFrameSource>, Box<dyn Error>> {
        Ok(match self {
            Self::Original => backend.open_video_source(video)?,
            Self::ForPreview(longer_side) => {
                backend.open_video_source_for_preview(video, None, longer_side)?
            }
            Self::Proxy => backend.open_video_proxy(video)?,
        })
    }
}

fn measure_pictures(
    backend: &FfmpegBackend,
    video: &Path,
    opening: Opening,
) -> Result<(), Box<dyn Error>> {
    let description = backend.probe(video)?;
    let duration = description.duration.ok_or("the video has no length")?;
    let rate = description.frame_rate.unwrap_or(FrameRate::FPS_30);
    let last_frame = rate.frame_index_at(Timestamp::ZERO + duration).max(2) - 1;
    let moment = |frame: u64| rate.timestamp_of_frame(frame.min(last_frame));
    let first_frame = rate.frame_index_at(Timestamp::from_milliseconds(1_000));

    let in_order: Vec<_> = (first_frame..first_frame + FRAMES_IN_ORDER)
        .map(moment)
        .collect();
    let jumps: Vec<_> = random_numbers()
        .take(JUMP_COUNT as usize)
        .map(|number| moment(number % last_frame))
        .collect();
    let from_frame = last_frame * 2 / 3;
    let steps_back: Vec<_> = (0..=STEPS_BACK)
        .map(|step| moment(from_frame.saturating_sub(step)))
        .collect();

    for (name, moments) in [
        ("in order", in_order),
        ("jumps", jumps),
        ("steps back", steps_back),
        ("drags forward", drags_forward(duration, rate)),
    ] {
        // A source of its own, on the first moment: a series never depends on the
        // one before.
        let mut source = opening.open(backend, video)?;
        let mut series = Series::default();
        source.frame_at(moments[0])?;
        for moment in &moments[1..] {
            let started = Instant::now();
            let frame = source.frame_at(*moment)?;
            series.add(started.elapsed(), &frame);
        }
        series.print(name);
    }
    // The file has been opened several times: this is what each clip of it costs.
    let mut openings = Series::default();
    for _ in 0..OPENING_COUNT {
        let started = Instant::now();
        let frame = opening.open(backend, video)?.frame_at(moment(0))?;
        openings.add(started.elapsed(), &frame);
    }
    openings.print("opened again");
    let mut source = opening.open(backend, video)?;
    let mut series = Series::default();
    for number in random_numbers().take(JUMP_COUNT as usize) {
        let started = Instant::now();
        let frame = source.quick_frame_near(moment(number % last_frame))?;
        series.add(started.elapsed(), &frame);
    }
    series.print("quick pictures");
    Ok(())
}

/// Moments that move forward by half a second to two seconds each time, back to the
/// first second once the end of the video is reached.
fn drags_forward(duration: TimeSpan, rate: FrameRate) -> Vec<Timestamp> {
    let start = Timestamp::from_milliseconds(1_000);
    let end = Timestamp::ZERO + duration;
    let mut moments = vec![start];
    let mut moment = start;
    for index in 0..DRAG_COUNT as usize {
        let distance = DRAG_DISTANCES_IN_MILLISECONDS[index % DRAG_DISTANCES_IN_MILLISECONDS.len()];
        moment = moment + TimeSpan::from_milliseconds(distance);
        if moment >= end {
            moment = start;
        }
        moments.push(rate.timestamp_of_frame(rate.frame_index_at(moment)));
    }
    moments
}

/// A fixed pseudo-random sequence (64-bit linear congruential generator): every run
/// asks for the same moments.
fn random_numbers() -> impl Iterator<Item = u64> {
    std::iter::successors(Some(0x2545_f491_4f6c_dd1d_u64), |state| {
        Some(
            state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407),
        )
    })
    .map(|state| state >> 33)
}

/// How long each reading of a kind took, and all it gave.
#[derive(Default)]
struct Series {
    durations: Vec<Duration>,
    fingerprint: DefaultHasher,
    /// The size of the pictures, to show that a preview's are smaller.
    picture_size: (u32, u32),
}

impl Series {
    fn add(&mut self, duration: Duration, frame: &VideoFrame) {
        self.durations.push(duration);
        self.picture_size = (frame.width(), frame.height());
        match frame {
            VideoFrame::Yuv420(picture) => {
                picture.y_plane().hash(&mut self.fingerprint);
                picture.u_plane().hash(&mut self.fingerprint);
                picture.v_plane().hash(&mut self.fingerprint);
            }
            VideoFrame::Rgba(picture) => picture.as_raw().hash(&mut self.fingerprint),
        }
    }

    fn print(mut self, name: &str) {
        self.durations.sort();
        let milliseconds = |index: usize| self.durations[index].as_secs_f64() * 1_000.0;
        let last = self.durations.len() - 1;
        let total: Duration = self.durations.iter().sum();
        println!(
            "{name:>14}: median {:8.2} ms, 95 % {:8.2} ms, mean {:8.2} ms, {}x{}, {:016x}",
            milliseconds(last / 2),
            milliseconds(last * 95 / 100),
            total.as_secs_f64() * 1_000.0 / self.durations.len() as f64,
            self.picture_size.0,
            self.picture_size.1,
            self.fingerprint.finish(),
        );
    }
}

fn measure_sound(backend: &FfmpegBackend, video: &Path) -> Result<(), Box<dyn Error>> {
    let duration = backend
        .probe(video)?
        .duration
        .ok_or("the file has no length")?;
    let end = Timestamp::ZERO + duration;

    let started = Instant::now();
    let mut fingerprint = DefaultHasher::new();
    backend.stream_audio_segment(
        &sound_request(video, Timestamp::ZERO, end, WAVEFORM_SAMPLE_RATE),
        &mut |samples| hash_samples(samples, &mut fingerprint),
    )?;
    println!(
        "   whole sound: {:8.1} ms, {:016x}",
        started.elapsed().as_secs_f64() * 1_000.0,
        fingerprint.finish()
    );

    let mut durations = Vec::new();
    let mut fingerprint = DefaultHasher::new();
    let piece = TimeSpan::from_milliseconds(SOUND_PIECE_IN_MILLISECONDS);
    let last_start = duration.ticks().saturating_sub(piece.ticks()).max(1);
    for number in random_numbers().take(SOUND_PIECE_COUNT as usize) {
        let start = Timestamp::from_ticks(number.wrapping_mul(0x1_0001) % last_start);
        let started = Instant::now();
        let sound = backend.decode_audio_segment(&sound_request(
            video,
            start,
            start + piece,
            PLAYBACK_SAMPLE_RATE,
        ))?;
        durations.push(started.elapsed());
        hash_samples(sound.interleaved_samples(), &mut fingerprint);
    }
    durations.sort();
    println!(
        "  2 s of sound: median {:6.2} ms, longest {:6.2} ms, {:016x}",
        durations[durations.len() / 2].as_secs_f64() * 1_000.0,
        durations[durations.len() - 1].as_secs_f64() * 1_000.0,
        fingerprint.finish()
    );
    Ok(())
}

fn sound_request(
    video: &Path,
    source_start: Timestamp,
    source_end: Timestamp,
    sample_rate: u32,
) -> AudioSegmentRequest {
    let seconds = source_end.as_seconds() - source_start.as_seconds();
    AudioSegmentRequest {
        file_path: video.to_path_buf(),
        source_start,
        source_end,
        speed: PlaybackSpeed::NORMAL,
        output_sample_rate_in_hertz: sample_rate,
        output_samples_per_channel: (seconds * f64::from(sample_rate)) as usize,
    }
}

fn hash_samples(samples: &[f32], fingerprint: &mut DefaultHasher) {
    for sample in samples {
        sample.to_bits().hash(fingerprint);
    }
}
