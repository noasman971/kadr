//! Cutting a long clip's sound into parts, decoded one at a time.
//!
//! Playback asks for a second of sound at a time. Decoding a whole clip for it
//! made an hour-long video wait for its whole sound at each first Play, and hold
//! 1.4 GB of it, which a phone does not have. A clip whose decoded sound is played
//! as it is (at normal speed, forwards, without any effect) is decoded in parts
//! of a few seconds instead; any other needs the sound before it (an echo, a
//! time stretch) and stays whole ([`parts_of`]).
//!
//! The parts put end to end are the whole sound, sample for sample:
//!
//! - They start a whole number of seconds after the clip's start, which is a
//!   whole number of samples in the file and in the result, whatever the two
//!   rates. Their samples fall exactly where the whole sound's do.
//! - Each part but the first is decoded from a second earlier ([`WARM_UP`]), left
//!   out. A compressed frame needs the ones before it, and a filter the samples
//!   before it: by then both give what they give when reading on.
//! - Each goes a little past its end ([`SOUND_AFTER_PART`]), for the filters
//!   again.
//!
//! What may still differ is the decoder's own memory: some AAC decoders fill
//! noisy bands with random numbers drawn since they started, and a file whose
//! container rounds its times (to the millisecond in Matroska) may place a part a
//! few samples off. So a part also keeps its first samples after its end
//! ([`SoundPart::overlap_in_samples`]), and the mixer fades from one part to the
//! next over them: no click, and nothing changed where the two are equal.

use kadr_core::time::TimeSpan;
use kadr_media::AudioSegmentRequest;

use crate::clip_sound::ClipSoundRecipe;

/// Sound decoded before a part and left out: a whole second is a whole number
/// of samples at every rate.
const WARM_UP: TimeSpan = TimeSpan::from_whole_seconds(WARM_UP_IN_SECONDS);
const WARM_UP_IN_SECONDS: u64 = 1;
/// Sound decoded after a part: the overlap (10 ms) and what a filter needs of
/// the sound after it.
const SOUND_AFTER_PART: TimeSpan = TimeSpan::from_milliseconds(100);
/// The overlap of two parts, as a fraction of a second.
const OVERLAPS_PER_SECOND: usize = 100;

/// A part of a clip's sound, from its start to its end, with what makes it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SoundPart {
    /// What gives the part, the samples left out before it and the overlap after
    /// it included.
    pub(crate) recipe: ClipSoundRecipe,
    /// Samples per channel to leave out at the start of what `recipe` gives.
    pub(crate) samples_before: usize,
    /// The clip's sample the part starts on.
    pub(crate) first_sample: usize,
    /// The clip's sample the part ends before.
    pub(crate) end_sample: usize,
    /// Samples per channel given after the end, to fade into the next part.
    pub(crate) overlap_in_samples: usize,
}

/// How a clip's sound is cut into parts.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SoundParts {
    whole: ClipSoundRecipe,
    /// `None` when the sound is made whole.
    part_length: Option<PartLength>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct PartLength {
    in_seconds: u64,
    in_samples: usize,
}

/// The parts of the sound `recipe` makes, each lasting `part_length_in_seconds`
/// but the last. A sound that needs what comes before it, or no longer than a
/// part, has a single one: itself.
pub(crate) fn parts_of(recipe: ClipSoundRecipe, part_length_in_seconds: u64) -> SoundParts {
    let sample_rate = recipe.decoding.output_sample_rate_in_hertz as usize;
    let length = PartLength {
        in_seconds: part_length_in_seconds,
        in_samples: sample_rate * part_length_in_seconds as usize,
    };
    let is_cut = length.in_samples > 0
        && !recipe.needs_the_whole_sound()
        && recipe.samples_per_channel() > length.in_samples;
    SoundParts {
        whole: recipe,
        part_length: is_cut.then_some(length),
    }
}

impl SoundParts {
    /// The parts heard in the clip's samples from `first_sample` to `end_sample`
    /// (excluded), in order.
    pub(crate) fn heard_between(
        &self,
        first_sample: usize,
        end_sample: usize,
    ) -> impl Iterator<Item = SoundPart> + '_ {
        let end_sample = end_sample.min(self.whole.samples_per_channel());
        let indices = match self.part_length {
            _ if first_sample >= end_sample => 0..0,
            Some(length) => {
                first_sample / length.in_samples..end_sample.div_ceil(length.in_samples)
            }
            None => 0..1,
        };
        indices.map(|index| self.part(index))
    }

    /// The parts [`Self::heard_between`] gives, after the one before them when it
    /// still fades into the first: every part these samples are made of.
    pub(crate) fn needed_between(&self, first_sample: usize, end_sample: usize) -> Vec<SoundPart> {
        let mut needed: Vec<SoundPart> = self.heard_between(first_sample, end_sample).collect();
        let fading = needed
            .first()
            .and_then(|first_part| self.part_before(first_part))
            .filter(|before| before.end_sample + before.overlap_in_samples > first_sample);
        if let Some(before) = fading {
            needed.insert(0, before);
        }
        needed
    }

    /// The part before `part`, if it does not start the clip.
    pub(crate) fn part_before(&self, part: &SoundPart) -> Option<SoundPart> {
        let length = self.part_length?;
        let index = (part.first_sample / length.in_samples).checked_sub(1)?;
        Some(self.part(index))
    }

    fn part(&self, index: usize) -> SoundPart {
        let clip_samples = self.whole.samples_per_channel();
        let Some(length) = self.part_length else {
            return SoundPart {
                recipe: self.whole.clone(),
                samples_before: 0,
                first_sample: 0,
                end_sample: clip_samples,
                overlap_in_samples: 0,
            };
        };
        let whole_decoding = &self.whole.decoding;
        let sample_rate = whole_decoding.output_sample_rate_in_hertz as usize;
        let first_sample = index * length.in_samples;
        let end_sample = (first_sample + length.in_samples).min(clip_samples);
        let overlap_in_samples = (sample_rate / OVERLAPS_PER_SECOND).min(clip_samples - end_sample);
        let part_start = whole_decoding.source_start
            + TimeSpan::from_whole_seconds(index as u64 * length.in_seconds);
        let is_first = index == 0;
        let decoded_from = if is_first {
            part_start
        } else {
            part_start.checked_sub(WARM_UP).unwrap_or(part_start)
        };
        let decoded_until = if end_sample + overlap_in_samples == clip_samples {
            whole_decoding.source_end
        } else {
            let part_end = part_start + TimeSpan::from_whole_seconds(length.in_seconds);
            (part_end + SOUND_AFTER_PART).min(whole_decoding.source_end)
        };
        let samples_before = if is_first {
            0
        } else {
            sample_rate * WARM_UP_IN_SECONDS as usize
        };
        SoundPart {
            recipe: ClipSoundRecipe {
                decoding: AudioSegmentRequest {
                    source_start: decoded_from,
                    source_end: decoded_until,
                    output_samples_per_channel: samples_before + end_sample - first_sample
                        + overlap_in_samples,
                    ..whole_decoding.clone()
                },
                ..self.whole.clone()
            },
            samples_before,
            first_sample,
            end_sample,
            overlap_in_samples,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::clip::PlaybackSpeed;
    use kadr_core::time::Timestamp;
    use kadr_media::sound_processing::SoundEffectChain;

    const RATE: usize = 48_000;

    /// A clip from 0.5 s of its file, lasting `seconds`, played as it is.
    fn plain_recipe(seconds: u64) -> ClipSoundRecipe {
        ClipSoundRecipe {
            decoding: AudioSegmentRequest {
                file_path: "long.mp4".into(),
                source_start: Timestamp::from_ticks(Timestamp::from_whole_seconds(1).ticks() / 2),
                source_end: Timestamp::from_ticks(Timestamp::from_whole_seconds(1).ticks() / 2)
                    + TimeSpan::from_whole_seconds(seconds),
                speed: PlaybackSpeed::NORMAL,
                output_sample_rate_in_hertz: RATE as u32,
                output_samples_per_channel: RATE * seconds as usize,
            },
            retiming: None,
            effects: SoundEffectChain::default(),
        }
    }

    fn milliseconds(time: Timestamp) -> u64 {
        time.ticks() / TimeSpan::from_milliseconds(1).ticks()
    }

    #[test]
    fn the_parts_follow_each_other_to_the_clip_s_end() {
        let recipe = plain_recipe(25);
        let parts: Vec<SoundPart> = parts_of(recipe.clone(), 10)
            .heard_between(0, usize::MAX)
            .collect();
        let ranges: Vec<_> = parts
            .iter()
            .map(|part| (part.first_sample, part.end_sample, part.overlap_in_samples))
            .collect();
        assert_eq!(
            ranges,
            [
                (0, 10 * RATE, RATE / 100),
                (10 * RATE, 20 * RATE, RATE / 100),
                (20 * RATE, 25 * RATE, 0)
            ]
        );
        let decoded: Vec<_> = parts
            .iter()
            .map(|part| {
                (
                    milliseconds(part.recipe.decoding.source_start),
                    milliseconds(part.recipe.decoding.source_end),
                    part.recipe.decoding.output_samples_per_channel,
                )
            })
            .collect();
        assert_eq!(
            decoded,
            [
                (500, 10_600, 10 * RATE + RATE / 100),
                (9_500, 20_600, 11 * RATE + RATE / 100),
                (19_500, 25_500, 6 * RATE)
            ]
        );
    }

    #[test]
    fn only_the_parts_heard_are_given() {
        let parts = parts_of(plain_recipe(60), 10);
        let heard = |first: usize, end: usize| -> Vec<usize> {
            parts
                .heard_between(first, end)
                .map(|part| part.first_sample / RATE)
                .collect()
        };
        assert_eq!(heard(0, RATE), [0]);
        assert_eq!(heard(9 * RATE, 10 * RATE), [0]);
        assert_eq!(heard(10 * RATE - 1, 10 * RATE + 1), [0, 10]);
        assert_eq!(heard(59 * RATE, 80 * RATE), [50]);
        assert!(heard(60 * RATE, 70 * RATE).is_empty());
    }

    #[test]
    fn the_part_that_fades_into_the_first_one_heard_is_needed_too() {
        let parts = parts_of(plain_recipe(60), 10);
        let needed = |first: usize, end: usize| -> Vec<usize> {
            parts
                .needed_between(first, end)
                .iter()
                .map(|part| part.first_sample / RATE)
                .collect()
        };
        let overlap = RATE / 100;
        assert_eq!(needed(0, RATE), [0]);
        assert_eq!(needed(10 * RATE, 11 * RATE), [0, 10]);
        assert_eq!(needed(10 * RATE + overlap - 1, 11 * RATE), [0, 10]);
        assert_eq!(needed(10 * RATE + overlap, 11 * RATE), [10]);
        assert_eq!(needed(9 * RATE, 21 * RATE), [0, 10, 20]);
        assert!(needed(60 * RATE, 61 * RATE).is_empty());
    }

    #[test]
    fn a_short_or_processed_sound_stays_whole() {
        let whole_of = |recipe: ClipSoundRecipe| {
            let parts: Vec<SoundPart> = parts_of(recipe.clone(), 10)
                .heard_between(0, usize::MAX)
                .collect();
            parts.len() == 1 && parts[0].recipe == recipe && parts[0].samples_before == 0
        };
        assert!(whole_of(plain_recipe(10)));
        assert!(!whole_of(plain_recipe(11)));
        let faster = |speed| ClipSoundRecipe {
            decoding: AudioSegmentRequest {
                speed,
                ..plain_recipe(60).decoding
            },
            ..plain_recipe(60)
        };
        assert!(whole_of(faster(
            PlaybackSpeed::from_fraction(3, 2).unwrap()
        )));
        assert!(!whole_of(faster(PlaybackSpeed::NORMAL)));
    }
}
