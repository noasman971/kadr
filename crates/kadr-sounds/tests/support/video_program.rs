//! A program that stands in for yt-dlp, so that no test asks YouTube: a script
//! that says what it is told to, gives a file, fails or waits. Also used by the
//! tests of `kadr-app-backend`.

// Each test program uses a part of it.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

/// What yt-dlp says of a video that anyone may use, before receiving its sound.
pub const FREE_VIDEO: &str = r#"KADR-VIDEO {"title": "Big Buck Bunny", "channel": "Blender", "uploader": "Blender", "duration": 38, "license": "Creative Commons Attribution license (reuse allowed)", "live_status": "not_live"}
KADR-PROGRESS {"downloaded_bytes": 1024, "total_bytes": 4000}
KADR-PROGRESS {"downloaded_bytes": 4000, "total_bytes": 4000}
"#;

/// What the program does when it is run.
#[derive(Clone, Default)]
pub struct Turn {
    /// What it writes on its output.
    pub says: String,
    /// What it writes on its error output; it then fails.
    pub fails_with: Option<String>,
    /// The bytes of the sound it leaves.
    pub gives: Option<Vec<u8>>,
    /// Waits at the end, about a minute, with another program that it started
    /// before it said anything.
    pub waits: bool,
}

impl Turn {
    /// The sound of [`FREE_VIDEO`].
    pub fn gives(sound: impl Into<Vec<u8>>) -> Self {
        Self {
            says: FREE_VIDEO.to_string(),
            gives: Some(sound.into()),
            ..Self::default()
        }
    }

    pub fn says(says: &str) -> Self {
        Self {
            says: format!("{says}\n"),
            ..Self::default()
        }
    }

    pub fn fails_with(error: &str) -> Self {
        Self {
            fails_with: Some(format!("{error}\n")),
            ..Self::default()
        }
    }

    pub fn then_waits(self) -> Self {
        Self {
            waits: true,
            ..self
        }
    }
}

/// The program, in a folder of its own.
pub struct VideoProgram {
    pub folder: PathBuf,
    pub path: PathBuf,
}

impl VideoProgram {
    /// Writes the program into `folder`: it does `without_engine`, and
    /// `with_engine` when it is told where QuickJS-ng is.
    pub fn write(folder: &Path, without_engine: &Turn, with_engine: &Turn) -> Self {
        fs::create_dir_all(folder).unwrap();
        let mut script = START_OF_SCRIPT.to_string();
        for (name, turn) in [("with", with_engine), ("without", without_engine)] {
            fs::write(folder.join(format!("{name}.out")), &turn.says).unwrap();
            let error = turn.fails_with.clone().unwrap_or_default();
            fs::write(folder.join(format!("{name}.err")), error).unwrap();
            if let Some(sound) = &turn.gives {
                fs::write(folder.join(format!("{name}.sound")), sound).unwrap();
            }
            script.push_str(&part_of_script(name, turn));
        }
        let path = folder.join(if cfg!(windows) {
            "stand-in.cmd"
        } else {
            "stand-in.sh"
        });
        fs::write(&path, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        Self {
            folder: folder.to_path_buf(),
            path,
        }
    }

    /// The same whatever it is told.
    pub fn always(folder: &Path, turn: &Turn) -> Self {
        Self::write(folder, turn, turn)
    }

    /// What it was run with, one line each time.
    pub fn runs(&self) -> Vec<String> {
        // Windows' scripts write in the system's old alphabet.
        let runs = fs::read(self.folder.join("runs.txt")).unwrap_or_default();
        String::from_utf8_lossy(&runs)
            .lines()
            .map(str::to_string)
            .collect()
    }
}

impl VideoProgram {
    /// Whether it waited to the end instead of being stopped. (A computer may
    /// be too busy for a test to judge by the time it took.)
    pub fn waited_to_the_end(&self) -> bool {
        self.folder.join("over.txt").exists()
    }

    /// Waits, half a minute at most, until the program that it started to wait
    /// ended; `work_folder` is where it stood.
    pub fn wait_for_the_end_of_what_it_started(&self, work_folder: &Path) {
        let is_over = || {
            if cfg!(windows) {
                // Windows keeps the folder that a program still running stands in.
                fs::remove_dir_all(work_folder).is_ok() || !work_folder.exists()
            } else {
                let started = fs::read_to_string(self.folder.join("started.txt")).unwrap();
                let asked = Command::new("kill").args(["-0", started.trim()]).output();
                !asked.unwrap().status.success()
            }
        };
        for _ in 0..600 {
            if is_over() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("what the program started still runs");
    }
}

/// The script finds its files beside itself: its folder's name may hold signs
/// that a script would misread.
#[cfg(windows)]
const START_OF_SCRIPT: &str = "@echo off\r\n\
    echo %*>>\"%~dp0runs.txt\"\r\n\
    echo %*| findstr /c:\"quickjs:\" >nul\r\n\
    if errorlevel 1 goto without\r\n";

#[cfg(windows)]
fn part_of_script(name: &str, turn: &Turn) -> String {
    let gives = match turn.gives {
        Some(_) => format!("copy /y \"%~dp0{name}.sound\" sound.m4a >nul\r\n"),
        None => String::new(),
    };
    // The wait itself is the script's own: a program started while it is being
    // stopped could outlive it.
    let (starts, waits) = if turn.waits {
        (
            "start \"\" /b ping -n 60 127.0.0.1 >nul\r\n",
            "for /l %%i in (1,1,100000000) do rem\r\necho over>\"%~dp0over.txt\"\r\n",
        )
    } else {
        ("", "")
    };
    let code = i32::from(turn.fails_with.is_some());
    format!(
        ":{name}\r\n{starts}type \"%~dp0{name}.out\"\r\ntype \"%~dp0{name}.err\" 1>&2\r\n\
         {gives}{waits}exit /b {code}\r\n"
    )
}

#[cfg(not(windows))]
const START_OF_SCRIPT: &str = "#!/bin/sh\n\
    here=$(dirname \"$0\")\n\
    echo \"$*\" >> \"$here/runs.txt\"\n";

#[cfg(not(windows))]
fn part_of_script(name: &str, turn: &Turn) -> String {
    let gives = match turn.gives {
        Some(_) => format!("cp \"$here/{name}.sound\" sound.m4a\n"),
        None => String::new(),
    };
    let (starts, waits) = if turn.waits {
        (
            "sleep 60 &\necho $! > \"$here/started.txt\"\n",
            "wait\necho over > \"$here/over.txt\"\n",
        )
    } else {
        ("", "")
    };
    let code = i32::from(turn.fails_with.is_some());
    let condition = if name == "with" { "*quickjs:*" } else { "*" };
    format!(
        "case \"$*\" in {condition})\n{starts}cat \"$here/{name}.out\"\ncat \"$here/{name}.err\" >&2\n\
         {gives}{waits}exit {code};;\nesac\n"
    )
}
