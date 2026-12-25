//! The notes that come with a picture (*supplemental enhancement information*): only one is
//! copied with it.
//!
//! In H.264, the keyframes of many cameras do not start everything anew: a note beside each
//! says that a player may start there (a *recovery point*). Without it, a player that jumps
//! into the video shows nothing before the next picture that stands alone, and there may
//! be none. HEVC says the same in the picture itself.

use super::bits::{escaped, unescaped};
use crate::export_formats::VideoCodec;

/// The unit that holds notes in H.264.
const H264_NOTES_UNIT: u8 = 6;
/// The number of the note that says where a player may start.
const RECOVERY_POINT: usize = 6;
/// The byte that ends a unit whose data fills whole bytes.
const END_OF_UNIT: u8 = 0x80;
/// A number or a length goes on after a byte of this value.
const GOES_ON: u8 = 0xff;

/// The note of `unit`, a unit of notes, that says that a player may start at its picture,
/// alone in a unit. It names no settings, unlike the others. `None` when there is none, or
/// when the unit is damaged.
pub(super) fn recovery_point_note(codec: VideoCodec, unit: &[u8]) -> Option<Vec<u8>> {
    if codec != VideoCodec::H264 {
        return None;
    }
    let bytes = unescaped(unit);
    let mut rest = bytes.get(1..)?;
    // The end of the unit takes a byte.
    while rest.len() > 1 {
        let number = take_number(&mut rest)?;
        let length = take_number(&mut rest)?;
        let (note, after) = rest.split_at_checked(length)?;
        if number == RECOVERY_POINT {
            // Shorter than a byte of length can say, in any file.
            let length = u8::try_from(length)
                .ok()
                .filter(|length| *length != GOES_ON)?;
            let mut kept = vec![H264_NOTES_UNIT, RECOVERY_POINT as u8, length];
            kept.extend_from_slice(note);
            kept.push(END_OF_UNIT);
            return Some(escaped(&kept));
        }
        rest = after;
    }
    None
}

/// The next number of `bytes`: the sum of its bytes, up to the first that is not 255.
fn take_number(bytes: &mut &[u8]) -> Option<usize> {
    let mut number = 0;
    loop {
        let (first, rest) = bytes.split_first()?;
        *bytes = rest;
        number += usize::from(*first);
        if *first != GOES_ON {
            return Some(number);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note_of(unit: &[u8]) -> Option<Vec<u8>> {
        recovery_point_note(VideoCodec::H264, unit)
    }

    #[test]
    fn the_recovery_point_is_found_after_other_notes() {
        assert_eq!(
            note_of(&[6, 6, 1, 0xc4, 0x80]).unwrap(),
            [6, 6, 1, 0xc4, 0x80]
        );
        // After a long note of the maker's own.
        let mut unit = vec![6, 5, 0xff, 3];
        unit.extend([7; 258]);
        unit.extend([6, 1, 0xc4, 0x80]);
        assert_eq!(note_of(&unit).unwrap(), [6, 6, 1, 0xc4, 0x80]);
    }

    #[test]
    fn a_note_that_looks_like_the_start_of_a_unit_is_escaped_again() {
        let unit = [6, 6, 4, 0, 0, 3, 1, 9, 0x80];
        assert_eq!(note_of(&unit).unwrap(), unit);
    }

    #[test]
    fn other_or_damaged_notes_give_nothing() {
        assert_eq!(note_of(&[6, 1, 1, 0xc4, 0x80]), None);
        assert_eq!(note_of(&[6, 6, 9, 0xc4, 0x80]), None);
        assert_eq!(note_of(&[6]), None);
        assert_eq!(note_of(&[6, 0xff, 0xff]), None);
        let unit = [0x4e, 1, 6, 1, 0xc4, 0x80];
        assert_eq!(recovery_point_note(VideoCodec::Hevc, &unit), None);
    }
}
