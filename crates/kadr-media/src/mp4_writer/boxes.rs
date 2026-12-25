//! The *boxes* an MP4 file is made of: a length, a name of four letters, and a content
//! that may be other boxes (ISO/IEC 14496-12). Numbers are written the most significant
//! byte first.

/// Bytes of a box's length and name.
pub(super) const BOX_HEADER_SIZE: u64 = 8;

/// The name of a box.
pub(super) type BoxName = [u8; 4];

/// Boxes being put together in memory.
#[derive(Debug, Default)]
pub(super) struct BoxBuffer(Vec<u8>);

impl BoxBuffer {
    /// The bytes written so far.
    pub(super) fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    pub(super) fn bytes(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    pub(super) fn zeros(&mut self, count: usize) {
        self.0.resize(self.0.len() + count, 0);
    }

    pub(super) fn u16(&mut self, number: u16) {
        self.bytes(&number.to_be_bytes());
    }

    pub(super) fn u32(&mut self, number: u32) {
        self.bytes(&number.to_be_bytes());
    }

    pub(super) fn u64(&mut self, number: u64) {
        self.bytes(&number.to_be_bytes());
    }

    /// A number of units of time, in eight bytes when `is_wide`, otherwise in four.
    pub(super) fn time(&mut self, units: u64, is_wide: bool) {
        if is_wide {
            self.u64(units);
        } else {
            self.u32(saturating_u32(units));
        }
    }

    /// The box `name`, with what `write_content` writes in it.
    pub(super) fn add(&mut self, name: BoxName, write_content: impl FnOnce(&mut Self)) {
        let start = self.0.len();
        self.u32(0);
        self.bytes(&name);
        write_content(self);
        let length = saturating_u32((self.0.len() - start) as u64);
        self.0[start..start + 4].copy_from_slice(&length.to_be_bytes());
    }

    /// A box whose content starts with a version and flags.
    pub(super) fn add_versioned(
        &mut self,
        name: BoxName,
        version: u8,
        flags: u32,
        write_content: impl FnOnce(&mut Self),
    ) {
        self.add(name, |content| {
            content.u32(u32::from(version) << 24 | flags);
            write_content(content);
        });
    }

    /// A versioned box that lists things: their count, then what `write_items` writes.
    pub(super) fn add_list(
        &mut self,
        name: BoxName,
        count: usize,
        write_items: impl FnOnce(&mut Self),
    ) {
        self.add_versioned(name, 0, 0, |list| {
            list.u32(saturating_u32(count as u64));
            write_items(list);
        });
    }
}

/// `number`, or the largest one four bytes hold: nothing in a header comes near it but
/// times, which are then written in eight.
pub(super) fn saturating_u32(number: u64) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_says_its_length_and_its_name() {
        let mut boxes = BoxBuffer::default();
        boxes.add(*b"moov", |movie| {
            movie.add_versioned(*b"smhd", 1, 3, |sound| sound.u16(7));
        });
        assert_eq!(
            boxes.into_bytes(),
            [
                0, 0, 0, 22, b'm', b'o', b'o', b'v', //
                0, 0, 0, 14, b's', b'm', b'h', b'd', 1, 0, 0, 3, 0, 7,
            ]
        );
    }

    #[test]
    fn long_times_take_eight_bytes() {
        let mut boxes = BoxBuffer::default();
        boxes.time(5, false);
        boxes.time(1 << 32, true);
        assert_eq!(boxes.into_bytes(), [0, 0, 0, 5, 0, 0, 0, 1, 0, 0, 0, 0]);
    }
}
