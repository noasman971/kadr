//! Measures how fast this device reads a video at the preview's size, and makes its
//! proxy: on a phone, that is how long the owner of a long video waits.
//!
//! `proxy_speed VIDEO SECONDS [FOLDER]` reads the first `SECONDS` of the video in
//! order, then makes a whole proxy. With a folder, the proxy stays there with the
//! pictures read at a few moments, as PNG files, to look at them.
//!
//! On a phone, `KADR_GPU_READING=off` leaves the GPU out, to compare (decision record
//! 0074).

use std::error::Error;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kadr_core::media_asset::PictureSize;
use kadr_core::time::Timestamp;
use kadr_engine::create_platform_media_backend;
use kadr_engine::proxies::ProxyFormat;
use kadr_media::{VideoFrameSource, VideoProxySettings};

/// The longer side of a phone's proxies and of its preview.
const LONGER_SIDE: u32 = 1280;
/// How many jumps are measured.
const JUMP_COUNT: u32 = 12;
/// The moments whose pictures are kept, in milliseconds.
const KEPT_MOMENTS: [u32; 3] = [0, 1000, 2500];

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let video = PathBuf::from(arguments.next().ok_or("give a video file")?);
    let seconds: f64 = arguments
        .next()
        .ok_or("give a number of seconds")?
        .parse()?;
    let folder = arguments.next().map(PathBuf::from);
    let backend = create_platform_media_backend()?;
    backend.report_opened_videos_to(|line| println!("{line}"));

    let description = backend.probe(&video)?;
    let size = description.picture_size.ok_or("not a video")?;
    let details = backend.describe_video_stream(&video)?;
    println!("{size:?}, {details:?}");

    let opening = Instant::now();
    let mut source = backend.open_video_source_for_preview(&video, None, LONGER_SIDE)?;
    source.frame_at(Timestamp::ZERO)?;
    println!("first picture after {:?}", opening.elapsed());
    let frame_length = 1.0 / 60.0;
    let (reading, mut count) = (Instant::now(), 0_u32);
    while f64::from(count) * frame_length < seconds {
        let moment = f64::from(count) * frame_length;
        source.frame_at(Timestamp::from_seconds(moment)?)?;
        count += 1;
    }
    print_speed("read in order", count, reading.elapsed());
    if let Some(folder) = &folder {
        for moment in KEPT_MOMENTS {
            let picture = source.frame_at(Timestamp::from_seconds(f64::from(moment) / 1000.0)?)?;
            picture
                .to_rgba()
                .save(folder.join(format!("read-{moment}.png")))?;
        }
    }
    print_jumps("original", &mut *source, seconds)?;
    drop(source);

    let output_path = folder
        .clone()
        .unwrap_or_else(std::env::temp_dir)
        .join("proxy.mp4");
    let scale = f64::from(LONGER_SIDE)
        / f64::from(size.width_in_pixels.max(size.height_in_pixels)).max(1.0);
    let even = |side: u32| ((f64::from(side) * scale / 2.0).round() as u32).max(1) * 2;
    let settings = VideoProxySettings {
        source_path: video,
        output_path: output_path.clone(),
        picture_size: PictureSize {
            width_in_pixels: even(size.width_in_pixels),
            height_in_pixels: even(size.height_in_pixels),
        },
        frames_per_keyframe: ProxyFormat::for_this_platform().frames_per_keyframe,
    };
    let (making, mut count) = (Instant::now(), 0_u32);
    backend.make_video_proxy(&settings, &mut |_| {
        count += 1;
        ControlFlow::Continue(())
    })?;
    print_speed("proxy made", count, making.elapsed());
    println!(
        "proxy: {} KB",
        std::fs::metadata(&output_path)?.len() / 1024
    );
    let mut proxy = backend.open_video_proxy(&output_path)?;
    let (reading, mut count) = (Instant::now(), 0_u32);
    while f64::from(count) * frame_length < seconds {
        proxy.frame_at(Timestamp::from_seconds(f64::from(count) * frame_length)?)?;
        count += 1;
    }
    print_speed("proxy read in order", count, reading.elapsed());
    print_jumps("proxy", &mut *proxy, seconds)?;
    if let Some(folder) = &folder {
        for moment in KEPT_MOMENTS {
            proxy
                .frame_at(Timestamp::from_seconds(f64::from(moment) / 1000.0)?)?
                .to_rgba()
                .save(folder.join(format!("proxy-{moment}.png")))?;
        }
    }
    drop(proxy);
    if folder.is_none() {
        std::fs::remove_file(output_path)?;
    }
    Ok(())
}

/// Prints how long jumps to moments of the first `seconds` take, to the frame asked for,
/// then to the keyframe before it.
fn print_jumps(
    what: &str,
    source: &mut dyn VideoFrameSource,
    seconds: f64,
) -> Result<(), Box<dyn Error>> {
    // Back and forth, over the whole range.
    let moments = (0..JUMP_COUNT)
        .map(|index| seconds * f64::from(index * 7 % JUMP_COUNT) / f64::from(JUMP_COUNT));
    let (mut exact, mut quick) = (Vec::new(), Vec::new());
    for moment in moments {
        let moment = Timestamp::from_seconds(moment)?;
        let started = Instant::now();
        source.quick_frame_near(moment)?;
        quick.push(started.elapsed());
        let started = Instant::now();
        source.frame_at(moment)?;
        exact.push(started.elapsed());
    }
    for (name, durations) in [
        ("keyframe before", &mut quick),
        ("exact frame, from there", &mut exact),
    ] {
        durations.sort();
        println!(
            "{what}, jump to the {name}: {:.1?} (median), {:.1?} (longest)",
            durations[durations.len() / 2],
            durations[durations.len() - 1]
        );
    }
    Ok(())
}

/// Prints how many frames were done in `duration`.
fn print_speed(what: &str, count: u32, duration: Duration) {
    println!(
        "{what}: {count} frames in {duration:.2?}, {:.0} per second",
        f64::from(count) / duration.as_secs_f64()
    );
}
