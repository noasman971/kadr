//! Whether a file is an MP4 or MOV file whose header lists every picture, with a single
//! description of them: the only ones pictures are copied from (decision record 0160).
//!
//! Android's extractor does not say what kind of file it reads. Films cut in fragments
//! have pictures their header does not know, and a track may change its settings from one
//! sample to the next, which the extractor does not tell.
//!
//! Nothing here calls Android, so it is tested on the development machine.

use std::io::{self, Read, Seek, SeekFrom};

/// The boxes a file may start with.
const FIRST_BOXES: [&[u8; 4]; 6] = [b"ftyp", b"moov", b"mdat", b"wide", b"free", b"skip"];
/// The boxes on the way to the descriptions of the samples.
const BOXES_AROUND_DESCRIPTIONS: [&[u8; 4]; 5] = [b"moov", b"trak", b"mdia", b"minf", b"stbl"];
/// A box that announces, or holds, samples the header does not list.
const BOXES_OF_FRAGMENTS: [&[u8; 4]; 2] = [b"mvex", b"moof"];
/// Bytes of a box's length and name.
const HEADER_SIZE: u64 = 8;
/// Bytes of the longer length some boxes have after their name.
const LONG_LENGTH_SIZE: u64 = 8;

/// What the boxes looked at so far say.
#[derive(Debug, Default)]
struct Findings {
    has_header: bool,
    has_unlisted_samples: bool,
}

/// Whether `file` is an MP4 or MOV file whose header lists every picture.
///
/// # Errors
///
/// Fails when the file cannot be read.
pub(crate) fn header_lists_every_picture(file: &mut (impl Read + Seek)) -> io::Result<bool> {
    let end = file.seek(SeekFrom::End(0))?;
    let mut findings = Findings::default();
    let is_well_formed = look_at_boxes(file, 0, end, true, &mut findings)?;
    Ok(is_well_formed && findings.has_header && !findings.has_unlisted_samples)
}

/// Looks at the boxes from `start` to `end`. Returns `false` when they are no boxes.
fn look_at_boxes(
    file: &mut (impl Read + Seek),
    start: u64,
    end: u64,
    is_whole_file: bool,
    findings: &mut Findings,
) -> io::Result<bool> {
    let mut position = start;
    while end.saturating_sub(position) >= HEADER_SIZE {
        let Some(found) = read_box_header(file, position, end)? else {
            // Some writers leave a few zeros after the last box.
            return Ok(position > start);
        };
        if is_whole_file && position == start && !FIRST_BOXES.contains(&&found.name) {
            return Ok(false);
        }
        findings.has_header |= &found.name == b"moov";
        findings.has_unlisted_samples |= BOXES_OF_FRAGMENTS.contains(&&found.name);
        if &found.name == b"stsd" {
            findings.has_unlisted_samples |= read_description_count(file, &found)? != 1;
        }
        if BOXES_AROUND_DESCRIPTIONS.contains(&&found.name)
            && !look_at_boxes(file, found.content_start, found.end, false, findings)?
        {
            return Ok(false);
        }
        position = found.end;
    }
    Ok(true)
}

/// A box, and where its content is.
struct FoundBox {
    name: [u8; 4],
    content_start: u64,
    end: u64,
}

/// The box at `position`; `None` when what is there is no box, or does not fit before
/// `limit`.
fn read_box_header(
    file: &mut (impl Read + Seek),
    position: u64,
    limit: u64,
) -> io::Result<Option<FoundBox>> {
    file.seek(SeekFrom::Start(position))?;
    let short_length = u64::from(u32::from_be_bytes(read_bytes(file)?));
    let name = read_bytes(file)?;
    let (length, header_size) = match short_length {
        // Up to the end of the file.
        0 => (limit - position, HEADER_SIZE),
        1 if limit - position >= HEADER_SIZE + LONG_LENGTH_SIZE => (
            u64::from_be_bytes(read_bytes(file)?),
            HEADER_SIZE + LONG_LENGTH_SIZE,
        ),
        length => (length, HEADER_SIZE),
    };
    let fits = length >= header_size && length <= limit - position;
    Ok(
        (fits && name.iter().all(|byte| *byte != 0)).then_some(FoundBox {
            name,
            content_start: position + header_size,
            end: position + length,
        }),
    )
}

/// How many descriptions the `stsd` box `found` holds.
fn read_description_count(file: &mut (impl Read + Seek), found: &FoundBox) -> io::Result<u32> {
    if found.end - found.content_start < HEADER_SIZE {
        return Ok(0);
    }
    // After a version and flags.
    file.seek(SeekFrom::Start(found.content_start + 4))?;
    Ok(u32::from_be_bytes(read_bytes(file)?))
}

fn read_bytes<const COUNT: usize>(file: &mut impl Read) -> io::Result<[u8; COUNT]> {
    let mut bytes = [0; COUNT];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn a_box(name: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let length = u32::try_from(content.len() + 8).unwrap();
        [&length.to_be_bytes(), name.as_slice(), content].concat()
    }

    /// A header whose only track has `description_count` descriptions, then `after`.
    fn header(description_count: u32, after: &[u8]) -> Vec<u8> {
        let descriptions = [[0; 4], description_count.to_be_bytes()].concat();
        let mut boxes = a_box(b"stsd", &descriptions);
        for name in [b"stbl", b"minf", b"mdia", b"trak"] {
            boxes = a_box(name, &boxes);
        }
        a_box(b"moov", &[boxes.as_slice(), after].concat())
    }

    fn is_accepted(boxes: &[Vec<u8>]) -> bool {
        header_lists_every_picture(&mut Cursor::new(boxes.concat())).unwrap()
    }

    #[test]
    fn films_with_their_header_first_or_last_are_accepted() {
        let kind = a_box(b"ftyp", b"isom");
        let samples = a_box(b"mdat", &[7; 100]);
        assert!(is_accepted(&[
            kind.clone(),
            header(1, &[]),
            samples.clone()
        ]));
        assert!(is_accepted(&[kind.clone(), samples, header(1, &[])]));
        // Samples whose length takes eight bytes, then zeros at the end.
        let mut long = vec![0, 0, 0, 1];
        long.extend_from_slice(b"mdat");
        long.extend_from_slice(&36_u64.to_be_bytes());
        long.extend_from_slice(&[9; 20]);
        assert!(is_accepted(&[kind, long, header(1, &[]), vec![0; 12]]));
    }

    #[test]
    fn films_whose_header_does_not_say_everything_are_refused() {
        let kind = a_box(b"ftyp", b"isom");
        let samples = a_box(b"mdat", &[7; 100]);
        // No header, or one of a film in fragments.
        assert!(!is_accepted(&[kind.clone(), samples.clone()]));
        let announced = header(1, &a_box(b"mvex", &[]));
        assert!(!is_accepted(&[kind.clone(), announced]));
        let fragment = a_box(b"moof", &[]);
        assert!(!is_accepted(&[kind.clone(), header(1, &[]), fragment]));
        // Settings that change along the way.
        assert!(!is_accepted(&[kind, header(2, &[]), samples]));
    }

    #[test]
    fn other_files_are_refused() {
        assert!(!is_accepted(&[]));
        // Matroska, MPEG-TS, and a box longer than the file.
        assert!(!is_accepted(&[vec![0x1a, 0x45, 0xdf, 0xa3, 1, 2, 3, 4, 5]]));
        assert!(!is_accepted(&[vec![0x47; 188]]));
        assert!(!is_accepted(&[a_box(b"ftyp", b"isom")[..10].to_vec()]));
    }
}
