//! Writing measurement summaries where a developer looks: the standard error
//! on the computer, the system log on Android (`adb logcat -s Kadr`).
//!
//! An Android app's standard error goes nowhere, and the web view only logs
//! its console in debug builds, so on Android the lines go to `liblog`
//! directly (see `android_log`).

/// The tag of Kadr's lines in Android's log.
pub const LOG_TAG: &str = "Kadr";
/// Android's log cuts lines longer than about 4 KB: longer lines are split.
const LONGEST_LOG_LINE_IN_BYTES: usize = 3_000;

/// Logs that the report at `report_path` was saved, then its summary.
pub fn log_measurement_summary(report_path: &str, summary: &str) {
    log_text(&format!("measurement report saved: {report_path}"));
    log_text(summary);
}

/// Logs that a measurement failed (`report_name`: the report it would have
/// written, when known) and why.
pub fn log_measurement_failure(report_name: Option<&str>, message: &str) {
    match report_name {
        Some(report_name) => log_text(&format!("measurement {report_name} failed: {message}")),
        None => log_text(&format!("measurement failed: {message}")),
    }
}

/// Logs `text`, line by line.
pub fn log_text(text: &str) {
    for line in text.lines() {
        for piece in pieces_of(line, LONGEST_LOG_LINE_IN_BYTES) {
            write_log_line(piece);
        }
    }
}

/// `line` cut into pieces of at most `longest` bytes, on character boundaries.
fn pieces_of(line: &str, longest: usize) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut rest = line;
    while rest.len() > longest {
        let mut cut = longest;
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        let (piece, remaining) = rest.split_at(cut);
        pieces.push(piece);
        rest = remaining;
    }
    pieces.push(rest);
    pieces
}

#[cfg(target_os = "android")]
fn write_log_line(line: &str) {
    android_log::write_info(LOG_TAG, line);
}

#[cfg(not(target_os = "android"))]
fn write_log_line(line: &str) {
    eprintln!("[{LOG_TAG}] {line}");
}

/// Android's system log, through the NDK's `liblog`.
#[cfg(target_os = "android")]
mod android_log {
    // `__android_log_write` is a C function: calling it is `unsafe` by nature.
    // It only reads the two NUL-terminated strings it is given, which live
    // until it returns.
    #![allow(unsafe_code)]

    use std::ffi::{CString, c_char, c_int};

    /// `ANDROID_LOG_INFO` in `android/log.h`.
    const ANDROID_LOG_INFO: c_int = 4;

    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    /// Writes `line` to the system log at the information level under `tag`.
    pub fn write_info(tag: &str, line: &str) {
        let (Ok(tag), Ok(text)) = (CString::new(tag), CString::new(line.replace('\0', " "))) else {
            return;
        };
        // SAFETY: both pointers come from `CString`s that outlive the call.
        unsafe {
            __android_log_write(ANDROID_LOG_INFO, tag.as_ptr(), text.as_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_are_split_on_character_boundaries() {
        assert_eq!(pieces_of("short", 10), ["short"]);
        assert_eq!(pieces_of("abcdef", 4), ["abcd", "ef"]);
        // "é" takes two bytes: the cut moves back rather than split it.
        assert_eq!(pieces_of("abcé", 4), ["abc", "é"]);
    }
}
