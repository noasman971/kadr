//! The program that stands in for yt-dlp on Windows. `video_program.rs` compiles
//! it with `rustc` and puts it beside the files that say what to do.
//!
//! A real program, as yt-dlp is: a script cannot be given a `%` (Rust refuses
//! it since 1.101), and yt-dlp is given several.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::process::{Command, Stdio, exit};
use std::thread;
use std::time::Duration;

fn main() -> io::Result<()> {
    let program = env::current_exe()?;
    let here = program.parent().expect("a program is in a folder");
    let arguments: Vec<String> = env::args().skip(1).collect();
    let mut runs = OpenOptions::new()
        .create(true)
        .append(true)
        .open(here.join("runs.txt"))?;
    writeln!(runs, "{}", arguments.join(" "))?;

    let has_engine = arguments
        .iter()
        .any(|argument| argument.starts_with("quickjs:"));
    let turn = if has_engine { "with" } else { "without" };
    let waits = here.join(format!("{turn}.waits")).exists();
    if waits {
        // Started before anything is said: a program started while this one is
        // being stopped could outlive it.
        Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()?;
    }
    io::stdout().write_all(&fs::read(here.join(format!("{turn}.out")))?)?;
    io::stdout().flush()?;
    let error = fs::read(here.join(format!("{turn}.err")))?;
    io::stderr().write_all(&error)?;
    let sound = here.join(format!("{turn}.sound"));
    if sound.exists() {
        fs::copy(sound, "sound.m4a")?;
    }
    if waits {
        thread::sleep(Duration::from_secs(60));
        fs::write(here.join("over.txt"), "over")?;
    }
    exit(i32::from(!error.is_empty()));
}
