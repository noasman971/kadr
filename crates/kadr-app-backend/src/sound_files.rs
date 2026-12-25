//! The files of the sounds found on the internet (decision record 0156): how
//! they are named, where they go, and the credit kept beside each.
//!
//! Once there, a sound is an ordinary media file of the project: nothing in the
//! project says where it came from. That is in `<file name>.credit.json` beside
//! it, read when the credits are written.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use kadr_sounds::{FoundSound, SoundCredit};

/// What a sound file's name ends with.
const SOUND_EXTENSION: &str = "mp3";
/// What is added to a sound's file name for its credit's.
const CREDIT_SUFFIX: &str = ".credit.json";
/// The longest name given to a file, its extension included.
const LONGEST_FILE_NAME_IN_CHARACTERS: usize = 80;
/// The longest title and author in a name, in bytes: Android counts a name in
/// bytes, 255 of them, and a letter takes up to four. What is added after
/// (` (1000).mp3.credit.json`) has room left.
const LONGEST_FILE_STEM_IN_BYTES: usize = 224;
/// A credit is a few hundred bytes: a larger file is not one.
const LARGEST_CREDIT_IN_BYTES: u64 = 64 * 1024;
/// How many files of the same name are tried ("Rain (2).mp3") before giving up.
const MOST_NAMESAKES: u32 = 1_000;
/// Names Windows keeps for its devices, whatever their extension.
const NAMES_OF_DEVICES: &[&str] = &["con", "prn", "aux", "nul"];

/// The folder of a computer's project for the sounds found for it: `Trip -
/// Sounds`, beside `Trip.kadr`.
pub fn sounds_folder_beside(project_file: &Path) -> PathBuf {
    let name = project_file
        .file_stem()
        .map_or_else(|| "Kadr".into(), |name| name.to_string_lossy());
    project_file.with_file_name(format!("{name} - Sounds"))
}

/// The credit kept beside the sound file `sound_path`, if there is one.
pub(crate) fn credit_beside(sound_path: &Path) -> Option<SoundCredit> {
    let mut json = String::new();
    File::open(credit_path_of(sound_path)?)
        .ok()?
        .take(LARGEST_CREDIT_IN_BYTES)
        .read_to_string(&mut json)
        .ok()?;
    SoundCredit::from_json(&json)
}

/// The file of the sound named `sound_id` (a `FoundSound::id`) among
/// `media_files`, else in `folder`: a sound already there is not fetched again.
pub(crate) fn file_already_there<'a>(
    sound_id: &str,
    media_files: impl Iterator<Item = &'a Path>,
    folder: &Path,
) -> Option<PathBuf> {
    let is_this_sound = |path: &Path| {
        credit_beside(path).is_some_and(|credit| credit.id == sound_id) && path.is_file()
    };
    if let Some(path) = media_files.into_iter().find(|path| is_this_sound(path)) {
        return Some(path.to_path_buf());
    }
    fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == SOUND_EXTENSION)
                && is_this_sound(path)
        })
}

/// Moves the file `received` into `folder`, named after `sound`, with its credit
/// beside it. Returns where it is.
///
/// # Errors
///
/// When the folder cannot be made or written (no space left, say); nothing is
/// left in it then.
pub(crate) fn move_into(
    folder: &Path,
    received: &Path,
    sound: &FoundSound,
    credit: &SoundCredit,
) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let path = reserve_file(folder, &file_stem_of(&sound.title, &sound.author))?;
    let written = move_file(received, &path).and_then(|()| write_credit(&path, credit));
    if let Err(error) = written {
        remove_sound_file(&path);
        return Err(error);
    }
    Ok(path)
}

/// Removes a sound's file and its credit.
pub(crate) fn remove_sound_file(path: &Path) {
    let _ = fs::remove_file(path);
    if let Some(credit) = credit_path_of(path) {
        let _ = fs::remove_file(credit);
    }
}

fn credit_path_of(sound_path: &Path) -> Option<PathBuf> {
    let mut name = sound_path.file_name()?.to_os_string();
    name.push(CREDIT_SUFFIX);
    Some(sound_path.with_file_name(name))
}

fn write_credit(sound_path: &Path, credit: &SoundCredit) -> io::Result<()> {
    let path = credit_path_of(sound_path)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "a sound without a name"))?;
    fs::write(path, credit.to_json()?)
}

/// `Title - Author`, as a file name every system takes: without the signs that
/// mean something in a path, not too long, and never a name Windows keeps.
fn file_stem_of(title: &str, author: &str) -> String {
    let longest = LONGEST_FILE_NAME_IN_CHARACTERS - SOUND_EXTENSION.len() - 1;
    let name: String = format!("{title} - {author}")
        .chars()
        .map(|character| match character {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            character if character.is_control() => ' ',
            character => character,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut name: String = name.chars().take(longest).collect();
    while name.len() > LONGEST_FILE_STEM_IN_BYTES {
        name.pop();
    }
    // Windows drops the dots and spaces that end a name.
    let name = name.trim_matches(['.', ' ']);
    let first_part = name.split('.').next().unwrap_or_default().trim();
    let is_a_device = NAMES_OF_DEVICES.contains(&first_part.to_ascii_lowercase().as_str())
        || is_a_numbered_device(first_part);
    if name.is_empty() || is_a_device {
        format!("Sound {name}").trim().to_string()
    } else {
        name.to_string()
    }
}

/// `COM1` to `COM9`, `LPT1` to `LPT9`.
fn is_a_numbered_device(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["com", "lpt"].iter().any(|port| {
        name.strip_prefix(port)
            .is_some_and(|number| number.len() == 1 && number.as_bytes()[0].is_ascii_digit())
    })
}

/// Makes an empty file `<stem>.mp3` in `folder`, or `<stem> (2).mp3` when the
/// name is taken: two sounds of the same name fetched together cannot then take
/// the same.
fn reserve_file(folder: &Path, stem: &str) -> io::Result<PathBuf> {
    for number in 1..=MOST_NAMESAKES {
        let name = if number == 1 {
            format!("{stem}.{SOUND_EXTENSION}")
        } else {
            format!("{stem} ({number}).{SOUND_EXTENSION}")
        };
        let path = folder.join(name);
        match File::create_new(&path) {
            Ok(_) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "too many sounds of this name",
    ))
}

/// Moves `from` over `to`. A cache on another drive cannot be moved from: the
/// file is copied beside `to`, then takes its name whole.
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let mut name = to.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    let copy = to.with_file_name(name);
    let copied = fs::copy(from, &copy).and_then(|_| fs::rename(&copy, to));
    if copied.is_err() {
        let _ = fs::remove_file(&copy);
    } else {
        let _ = fs::remove_file(from);
    }
    copied
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_named_after_its_title_and_its_author() {
        for (title, author, expected) in [
            ("Night Shift", "Moonwalk", "Night Shift - Moonwalk"),
            ("What? A \"test\": a/b\\c", "<x>|*", "What A test a b c - x"),
            ("Été à la mer", "Zoé", "Été à la mer - Zoé"),
            ("..hidden", "end...", "hidden - end"),
            ("a\tb\nc", "d", "a b c - d"),
        ] {
            assert_eq!(file_stem_of(title, author), expected);
        }
    }

    #[test]
    fn a_name_is_never_too_long_nor_a_device_of_windows() {
        let long = file_stem_of(&"é".repeat(200), "x");
        assert_eq!(long.chars().count(), 76);
        // Four bytes each: Android would refuse the credit's name.
        let long = file_stem_of(&"\u{20000}".repeat(80), "x");
        assert_eq!(long.len(), 224);
        assert_eq!(file_stem_of("CON.x", ""), "Sound CON.x -");
        assert_eq!(file_stem_of("com1.", ""), "Sound com1. -");
        assert_eq!(file_stem_of("???", ""), "-");
        // "CON - Someone" is an ordinary name.
        assert_eq!(file_stem_of("CON", "Someone"), "CON - Someone");
    }

    #[test]
    fn a_project_has_its_folder_of_sounds() {
        let folder = sounds_folder_beside(Path::new("C:/films/Trip.to.Rome.kadr"));
        assert_eq!(folder, Path::new("C:/films/Trip.to.Rome - Sounds"));
    }

    #[test]
    fn namesakes_get_a_number() {
        let folder = tempfile::tempdir().unwrap();
        let names: Vec<_> = (0..3)
            .map(|_| {
                let path = reserve_file(folder.path(), "Rain").unwrap();
                path.file_name().unwrap().to_string_lossy().into_owned()
            })
            .collect();
        assert_eq!(names, ["Rain.mp3", "Rain (2).mp3", "Rain (3).mp3"]);
    }
}
