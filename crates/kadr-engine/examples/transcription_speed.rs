//! Measures speech recognition (decision records 0057 and 0125): how long a
//! whisper.cpp model takes to load and to transcribe a minute of speech with
//! each number of threads, and the most memory the program used. It runs on the
//! computer and on Android (`docs/android.md`, "Speech recognition"), with the
//! platform's media backend.
//!
//! ```powershell
//! cargo run --release -p kadr-engine --example transcription_speed -- tests/fixtures/speech/jfk.ogg ggml-tiny-q5_1.bin
//! cargo run --release -p kadr-engine --example transcription_speed -- jfk.ogg ggml-base-q5_1.bin --seconds 60 --threads 2,4,8
//! ```
//!
//! The clip's sound is decoded at 16 kHz in mono, as the automatic subtitles mix
//! it, and repeated until it lasts `--seconds` (60 by default). Each thread count
//! (`--threads`, by default 1, 2, 4 and the processor's cores) transcribes it once,
//! in English, after a first short run that warms the model up.

use std::error::Error;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::time::Instant;

use kadr_core::clip::PlaybackSpeed;
use kadr_core::time::Timestamp;
use kadr_engine::{MediaBackend, create_platform_media_backend};
use kadr_media::AudioSegmentRequest;
use kadr_speech::{RecognitionSettings, SPEECH_SAMPLE_RATE_IN_HERTZ, SpeechRecognizer};

/// Subtitle-sized segments, as on a landscape canvas.
const MAXIMUM_CHARACTERS_PER_SEGMENT: u32 = 84;
/// The warm-up's length.
const WARM_UP_SECONDS: usize = 5;

struct Options {
    clip: PathBuf,
    model: PathBuf,
    seconds: usize,
    thread_counts: Vec<NonZeroUsize>,
}

impl Options {
    fn from_arguments() -> Result<Self, Box<dyn Error>> {
        let usage = "usage: transcription_speed <clip> <model> [--seconds 60] [--threads 1,2,4]";
        let mut arguments = std::env::args().skip(1);
        let clip = PathBuf::from(arguments.next().ok_or(usage)?);
        let model = PathBuf::from(arguments.next().ok_or(usage)?);
        let cores = std::thread::available_parallelism()?;
        let mut options = Self {
            clip,
            model,
            seconds: 60,
            thread_counts: [1, 2, 4, cores.get()]
                .into_iter()
                .filter_map(NonZeroUsize::new)
                .collect(),
        };
        while let Some(argument) = arguments.next() {
            let value = arguments.next().ok_or(usage)?;
            match argument.as_str() {
                "--seconds" => options.seconds = value.parse()?,
                "--threads" => {
                    options.thread_counts =
                        value.split(',').map(str::parse).collect::<Result<_, _>>()?;
                }
                _ => return Err(usage.into()),
            }
        }
        options.thread_counts.sort();
        options.thread_counts.dedup();
        Ok(options)
    }
}

/// The clip's sound at 16 kHz in mono, repeated to `seconds`.
fn speech_samples(
    backend: &dyn MediaBackend,
    options: &Options,
) -> Result<Vec<f32>, Box<dyn Error>> {
    let duration = backend
        .probe(&options.clip)?
        .duration
        .ok_or("the clip has no duration")?;
    let sample_rate = SPEECH_SAMPLE_RATE_IN_HERTZ;
    let clip_samples = (duration.as_seconds() * f64::from(sample_rate)) as usize;
    let sound = backend.decode_audio_segment(&AudioSegmentRequest {
        file_path: options.clip.clone(),
        source_start: Timestamp::ZERO,
        source_end: Timestamp::ZERO + duration,
        speed: PlaybackSpeed::NORMAL,
        output_sample_rate_in_hertz: sample_rate,
        output_samples_per_channel: clip_samples,
    })?;
    let clip = sound.to_mono();
    let wanted = options.seconds * sample_rate as usize;
    Ok(clip.iter().copied().cycle().take(wanted).collect())
}

/// The most memory the program has used, in megabytes, where the system says.
fn peak_memory_in_megabytes() -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    let kilobytes: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kilobytes / 1024.0)
}

fn main() -> Result<(), Box<dyn Error>> {
    let options = Options::from_arguments()?;
    let backend = create_platform_media_backend()?;
    let samples = speech_samples(backend.as_ref(), &options)?;
    let model_megabytes = std::fs::metadata(&options.model)?.len() as f64 / 1_000_000.0;

    let loading = Instant::now();
    let recognizer = SpeechRecognizer::load(&options.model)?;
    let loading_seconds = loading.elapsed().as_secs_f64();
    let settings = |thread_count| RecognitionSettings {
        language: Some("en".to_string()),
        maximum_characters_per_segment: MAXIMUM_CHARACTERS_PER_SEGMENT,
        thread_count: Some(thread_count),
    };
    let warm_up_samples = WARM_UP_SECONDS * SPEECH_SAMPLE_RATE_IN_HERTZ as usize;
    let warm_up = &samples[..samples.len().min(warm_up_samples)];
    recognizer.recognize(warm_up, &settings(options.thread_counts[0]), |_| true)?;

    println!(
        "Model {} ({model_megabytes:.0} MB), loaded in {loading_seconds:.2} s; {} s of speech; {} cores",
        options.model.display(),
        options.seconds,
        std::thread::available_parallelism()?
    );
    println!();
    println!("| Threads | Time | Per minute of speech | Faster than real time | Segments |");
    println!("|---:|---:|---:|---:|---:|");
    for &thread_count in &options.thread_counts {
        let started = Instant::now();
        let recognition = recognizer
            .recognize(&samples, &settings(thread_count), |_| true)?
            .ok_or("the recognition stopped")?;
        let seconds = started.elapsed().as_secs_f64();
        let per_minute = seconds * 60.0 / options.seconds as f64;
        println!(
            "| {thread_count} | {seconds:.1} s | {per_minute:.1} s | {:.1} × | {} |",
            options.seconds as f64 / seconds,
            recognition.segments.len()
        );
    }
    match peak_memory_in_megabytes() {
        Some(megabytes) => println!("\nPeak memory of the program: {megabytes:.0} MB"),
        None => println!("\nPeak memory: not reported on this system"),
    }
    Ok(())
}
