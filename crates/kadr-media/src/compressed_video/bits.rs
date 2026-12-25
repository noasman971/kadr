//! Reading and writing the bits of a parameter set or of a picture's header.
//!
//! In a file, a third byte `3` follows two zero bytes wherever the data itself would look
//! like the start of a unit: it is taken out before the bits are read, and put
//! back once they are written.

/// The byte put after two zero bytes.
const ESCAPE_BYTE: u8 = 3;

/// `raw` without its escape bytes.
pub(super) fn unescaped(raw: &[u8]) -> Vec<u8> {
    unescaped_head(raw, raw.len()).0
}

/// The first bytes of `raw` without their escape bytes, at least `least_length` of them,
/// and how many bytes of `raw` they were. They end with a byte that is not zero (or with
/// `raw`): what follows can be appended to other bytes that end so without being
/// escaped again.
pub(super) fn unescaped_head(raw: &[u8], least_length: usize) -> (Vec<u8>, usize) {
    let mut head = Vec::with_capacity(least_length.min(raw.len()) + 8);
    let mut zero_count = 0;
    for (index, byte) in raw.iter().copied().enumerate() {
        if zero_count >= 2 && byte == ESCAPE_BYTE {
            zero_count = 0;
            continue;
        }
        head.push(byte);
        zero_count = if byte == 0 { zero_count + 1 } else { 0 };
        if head.len() >= least_length && byte != 0 {
            return (head, index + 1);
        }
    }
    (head, raw.len())
}

/// `bytes` with the escape bytes they need in a file.
pub(super) fn escaped(bytes: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(bytes.len() + 8);
    let mut zero_count = 0;
    for byte in bytes.iter().copied() {
        if zero_count >= 2 && byte <= ESCAPE_BYTE {
            raw.push(ESCAPE_BYTE);
            zero_count = 0;
        }
        raw.push(byte);
        zero_count = if byte == 0 { zero_count + 1 } else { 0 };
    }
    raw
}

/// Reads bits, the most significant of each byte first.
#[derive(Debug, Clone)]
pub(super) struct BitReader<'bytes> {
    bytes: &'bytes [u8],
    position: usize,
}

impl<'bytes> BitReader<'bytes> {
    pub(super) fn new(bytes: &'bytes [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    /// How many bits were read.
    pub(super) fn position(&self) -> usize {
        self.position
    }

    /// The next bit; `None` after the last one.
    pub(super) fn bit(&mut self) -> Option<bool> {
        let byte = self.bytes.get(self.position / 8)?;
        let bit = byte >> (7 - self.position % 8) & 1 == 1;
        self.position += 1;
        Some(bit)
    }

    /// The next `count` bits (32 at most) as a number.
    pub(super) fn bits(&mut self, count: usize) -> Option<u32> {
        let mut number = 0;
        for _ in 0..count {
            number = number << 1 | u32::from(self.bit()?);
        }
        Some(number)
    }

    /// Passes over `count` bits.
    pub(super) fn skip(&mut self, count: usize) -> Option<()> {
        self.position += count;
        (self.position <= self.bytes.len() * 8).then_some(())
    }

    /// The next number written with as many zeros as it has bits after its first one
    /// (*Exp-Golomb*): 0 is `1`, 1 is `010`, 2 is `011`, 3 is `00100`…
    pub(super) fn exponential_golomb(&mut self) -> Option<u32> {
        let mut zero_count = 0;
        while !self.bit()? {
            zero_count += 1;
            if zero_count > 31 {
                return None;
            }
        }
        let rest = self.bits(zero_count)?;
        Some((1_u32 << zero_count) - 1 + rest)
    }
}

/// How many bits [`BitWriter::push_exponential_golomb`] takes for `number`.
pub(super) fn exponential_golomb_length(number: u32) -> usize {
    2 * (u64::from(number) + 1).ilog2() as usize + 1
}

/// Writes bits, the most significant of each byte first.
#[derive(Debug, Default)]
pub(super) struct BitWriter {
    bytes: Vec<u8>,
    bit_count: usize,
}

impl BitWriter {
    pub(super) fn push_bit(&mut self, bit: bool) {
        if self.bit_count.is_multiple_of(8) {
            self.bytes.push(0);
        }
        if bit && let Some(last_byte) = self.bytes.last_mut() {
            *last_byte |= 1 << (7 - self.bit_count % 8);
        }
        self.bit_count += 1;
    }

    /// The `count` lowest bits of `number`, the most significant first.
    pub(super) fn push_bits(&mut self, number: u64, count: usize) {
        for shift in (0..count).rev() {
            self.push_bit(number >> shift & 1 == 1);
        }
    }

    /// The bits of `bytes` from `start` to `end` (excluded). `None` if there are fewer.
    pub(super) fn push_bits_of(&mut self, bytes: &[u8], start: usize, end: usize) -> Option<()> {
        let mut reader = BitReader::new(bytes);
        reader.skip(start)?;
        for _ in start..end {
            self.push_bit(reader.bit()?);
        }
        Some(())
    }

    /// See [`BitReader::exponential_golomb`].
    pub(super) fn push_exponential_golomb(&mut self, number: u32) {
        self.push_bits(u64::from(number) + 1, exponential_golomb_length(number));
    }

    /// The end of a unit: a one, then zeros up to a whole byte.
    pub(super) fn push_end_of_unit(&mut self) {
        self.push_bit(true);
        while !self.bit_count.is_multiple_of(8) {
            self.push_bit(false);
        }
    }

    /// What was written, if it fills whole bytes.
    pub(super) fn into_whole_bytes(self) -> Option<Vec<u8>> {
        self.bit_count.is_multiple_of(8).then_some(self.bytes)
    }
}

/// How many bits `bytes` hold before the one and the zeros that end a unit.
pub(super) fn bit_count_before_end_of_unit(bytes: &[u8]) -> Option<usize> {
    let last = bytes.iter().rposition(|byte| *byte != 0)?;
    Some(last * 8 + 7 - bytes[last].trailing_zeros() as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_bytes_are_taken_out_and_put_back() {
        let bytes = [0, 0, 0, 1, 0, 0, 3, 0, 0, 2, 7, 0, 0, 4, 0, 0];
        let raw = escaped(&bytes);
        assert_eq!(
            raw,
            [0, 0, 3, 0, 1, 0, 0, 3, 3, 0, 0, 3, 2, 7, 0, 0, 4, 0, 0]
        );
        assert_eq!(unescaped(&raw), bytes);
    }

    #[test]
    fn a_head_ends_after_a_byte_that_is_not_zero() {
        let raw = [9, 0, 0, 3, 1, 5, 6];
        assert_eq!(unescaped_head(&raw, 2), (vec![9, 0, 0, 1], 5));
        assert_eq!(unescaped_head(&raw, 1), (vec![9], 1));
        assert_eq!(unescaped_head(&raw, 50), (vec![9, 0, 0, 1, 5, 6], 7));
    }

    #[test]
    fn numbers_come_back_as_they_were_written() {
        let mut writer = BitWriter::default();
        let numbers = [0, 1, 2, 3, 14, 15, 30, 31, 254, 255, 100_000];
        for number in numbers {
            writer.push_exponential_golomb(number);
        }
        writer.push_bits(0b101, 3);
        let bit_count = writer.bit_count;
        writer.push_end_of_unit();
        let bytes = writer.into_whole_bytes().unwrap();
        assert_eq!(bit_count_before_end_of_unit(&bytes), Some(bit_count));
        let mut reader = BitReader::new(&bytes);
        for number in numbers {
            let start = reader.position();
            assert_eq!(reader.exponential_golomb(), Some(number));
            assert_eq!(reader.position() - start, exponential_golomb_length(number));
        }
        assert_eq!(reader.bits(3), Some(0b101));
    }

    #[test]
    fn reading_past_the_end_gives_nothing() {
        let mut reader = BitReader::new(&[0]);
        assert_eq!(reader.clone().exponential_golomb(), None);
        assert_eq!(reader.bits(9), None);
        assert_eq!(BitReader::new(&[0]).skip(9), None);
        assert_eq!(bit_count_before_end_of_unit(&[0, 0]), None);
    }
}
