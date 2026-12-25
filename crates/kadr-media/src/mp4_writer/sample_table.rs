//! What a track remembers of its samples (a picture, or an AAC frame) while they are
//! written: how large each is, when it is decoded and shown, and where in the file it
//! went. It is a few bytes per sample: the samples themselves are in the file.

use super::boxes::{BoxBuffer, saturating_u32};

/// How many samples in a row share a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Run {
    sample_count: u32,
    value: u32,
}

/// A value per sample, those that repeat counted together.
#[derive(Debug, Default)]
struct Runs(Vec<Run>);

impl Runs {
    fn push(&mut self, value: u32) {
        match self.0.last_mut() {
            Some(run) if run.value == value => run.sample_count += 1,
            _ => self.0.push(Run {
                sample_count: 1,
                value,
            }),
        }
    }

    fn write_list(&self, name: &[u8; 4], boxes: &mut BoxBuffer) {
        boxes.add_list(*name, self.0.len(), |list| {
            for run in &self.0 {
                list.u32(run.sample_count);
                list.u32(run.value);
            }
        });
    }
}

/// Samples of the track that follow each other in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Chunk {
    offset: u64,
    sample_count: u32,
}

/// The samples of one track.
#[derive(Debug, Default)]
pub(super) struct SampleTable {
    sizes: Vec<u32>,
    /// How long after each sample the next one is decoded.
    decoding_steps: Runs,
    /// How long after it is decoded each sample is shown.
    waits_before_shown: Runs,
    /// The numbers of the samples reading may start at, counted from 1.
    keyframes: Vec<u32>,
    chunks: Vec<Chunk>,
}

impl SampleTable {
    /// How many samples there are.
    pub(super) fn sample_count(&self) -> usize {
        self.sizes.len()
    }

    /// Adds a sample of `size` bytes, shown `wait_before_shown` units after it is
    /// decoded.
    pub(super) fn add_sample(&mut self, size: u32, wait_before_shown: u32, is_keyframe: bool) {
        self.sizes.push(size);
        self.waits_before_shown.push(wait_before_shown);
        if is_keyframe {
            self.keyframes.push(saturating_u32(self.sizes.len() as u64));
        }
    }

    /// Says how long after the last sample that has no step yet the next one is decoded.
    pub(super) fn add_decoding_step(&mut self, step: u32) {
        self.decoding_steps.push(step);
    }

    /// Says that the next `sample_count` samples without a place are at `offset`.
    pub(super) fn add_chunk(&mut self, offset: u64, sample_count: u32) {
        self.chunks.push(Chunk {
            offset,
            sample_count,
        });
    }

    /// Bytes of all the samples.
    pub(super) fn total_size(&self) -> u64 {
        self.sizes.iter().map(|size| u64::from(*size)).sum()
    }

    /// Writes the lists of the sample table box, after the description of the samples.
    pub(super) fn write_lists(&self, boxes: &mut BoxBuffer) {
        self.decoding_steps.write_list(b"stts", boxes);
        // Both lists are left out when they would say nothing.
        if self.waits_before_shown.0.iter().any(|run| run.value != 0) {
            self.waits_before_shown.write_list(b"ctts", boxes);
        }
        if self.keyframes.len() < self.sizes.len() {
            boxes.add_list(*b"stss", self.keyframes.len(), |list| {
                for number in &self.keyframes {
                    list.u32(*number);
                }
            });
        }
        self.write_chunk_lengths(boxes);
        boxes.add_versioned(*b"stsz", 0, 0, |list| {
            // No size shared by all.
            list.u32(0);
            list.u32(saturating_u32(self.sizes.len() as u64));
            for size in &self.sizes {
                list.u32(*size);
            }
        });
        self.write_chunk_offsets(boxes);
    }

    /// How many samples each chunk has, said when it changes.
    fn write_chunk_lengths(&self, boxes: &mut BoxBuffer) {
        let mut changes: Vec<(usize, u32)> = Vec::new();
        for (index, chunk) in self.chunks.iter().enumerate() {
            if changes
                .last()
                .is_none_or(|(_, sample_count)| *sample_count != chunk.sample_count)
            {
                changes.push((index + 1, chunk.sample_count));
            }
        }
        boxes.add_list(*b"stsc", changes.len(), |list| {
            for (first_chunk, sample_count) in changes {
                list.u32(saturating_u32(first_chunk as u64));
                list.u32(sample_count);
                // The first description of the samples, which is the only one.
                list.u32(1);
            }
        });
    }

    fn write_chunk_offsets(&self, boxes: &mut BoxBuffer) {
        // In order: the last one is the largest.
        let is_wide = self
            .chunks
            .last()
            .is_some_and(|chunk| chunk.offset > u64::from(u32::MAX));
        let name = if is_wide { *b"co64" } else { *b"stco" };
        boxes.add_list(name, self.chunks.len(), |list| {
            for chunk in &self.chunks {
                list.time(chunk.offset, is_wide);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers of the list `name` in what `table` writes, its count first.
    fn list_of(table: &SampleTable, name: &[u8; 4]) -> Option<Vec<u32>> {
        let mut boxes = BoxBuffer::default();
        table.write_lists(&mut boxes);
        let bytes = boxes.into_bytes();
        let mut rest = bytes.as_slice();
        while let Some((length, after)) = rest.split_first_chunk::<4>() {
            let content_length = u32::from_be_bytes(*length) as usize - 8;
            let (found, after) = after.split_at(4);
            let (content, after) = after.split_at(content_length);
            if found == name {
                let (numbers, _) = content[4..].as_chunks::<4>();
                return Some(numbers.iter().map(|n| u32::from_be_bytes(*n)).collect());
            }
            rest = after;
        }
        None
    }

    #[test]
    fn samples_that_are_alike_are_counted_together() {
        let mut table = SampleTable::default();
        for (size, step, is_keyframe) in [
            (900, 3_000, true),
            (40, 3_000, false),
            (50, 3_001, false),
            (800, 3_000, true),
        ] {
            table.add_sample(size, 0, is_keyframe);
            table.add_decoding_step(step);
        }
        table.add_chunk(48, 2);
        table.add_chunk(1_500, 1);
        table.add_chunk(1_700, 1);

        assert_eq!(
            list_of(&table, b"stts").unwrap(),
            [3, 2, 3_000, 1, 3_001, 1, 3_000]
        );
        assert_eq!(list_of(&table, b"stss").unwrap(), [2, 1, 4]);
        assert_eq!(list_of(&table, b"stsz").unwrap(), [0, 4, 900, 40, 50, 800]);
        assert_eq!(list_of(&table, b"stsc").unwrap(), [2, 1, 2, 1, 2, 1, 1]);
        assert_eq!(list_of(&table, b"stco").unwrap(), [3, 48, 1_500, 1_700]);
        assert_eq!(table.total_size(), 1_790);
        // Every picture is shown when it is decoded: nothing to say.
        assert_eq!(list_of(&table, b"ctts"), None);
    }

    #[test]
    fn a_track_whose_samples_all_stand_alone_does_not_list_them() {
        let mut table = SampleTable::default();
        for _ in 0..3 {
            table.add_sample(400, 0, true);
        }
        assert_eq!(list_of(&table, b"stss"), None);
    }

    #[test]
    fn places_past_four_gigabytes_are_written_in_eight_bytes() {
        let mut table = SampleTable::default();
        table.add_chunk(48, 1);
        table.add_chunk(5 << 32, 1);
        assert_eq!(list_of(&table, b"stco"), None);
        assert_eq!(list_of(&table, b"co64").unwrap(), [2, 0, 48, 5, 0]);
    }
}
