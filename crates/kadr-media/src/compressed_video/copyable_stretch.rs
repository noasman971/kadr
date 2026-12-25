//! Finding which pictures of a video can be copied, among those a clip shows.
//!
//! A copy starts at a picture that stands alone: the decoder then needs none of those
//! before it. It may stop only where every picture decoded so far is shown before every
//! one that follows. Pictures are often decoded in another order than they are shown,
//! so that is not after any of them:
//!
//! ```text
//! decoded:  I0  P4  B2  B1  B3 │ P8  B6  B5  B7 │ I9 …
//! shown:    I0  B1  B2  B3  P4 │ B5  B6  B7  P8 │ I9 …
//!                   a copy may stop at │
//! ```
//!
//! What a clip shows before the first picture that stands alone, and after the last such
//! place, is compressed again: up to a second or two at its start (the distance between
//! two of these pictures), a few pictures at its end.

use kadr_core::time::{TimeSpan, Timestamp};

use super::{CompressedPicture, CompressedVideoSource};
use crate::error::MediaError;
use crate::export_formats::VideoCodec;

/// The most pictures that may be decoded before one shown ahead of them, in both codecs.
const MOST_PICTURES_OUT_OF_ORDER: usize = 16;

/// How long the last picture of a file with a single one lasts.
const DURATION_OF_A_LONE_PICTURE: TimeSpan = TimeSpan::from_milliseconds(33);

/// Pictures of a video that follow each other, both as they are decoded and as they are
/// shown, and that can be copied together. Times are those of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyableStretch {
    /// When its first picture in decoding order, which stands alone, is shown.
    pub first_decoded: Timestamp,
    /// When its last picture in decoding order is shown.
    pub last_decoded: Timestamp,
    /// When its last picture on screen is shown.
    pub last_shown: Timestamp,
    /// When it starts being shown.
    pub start: Timestamp,
    /// When the picture that follows it starts, or when the file ends.
    pub end: Timestamp,
    /// How many pictures were decoded before one shown ahead of them, among those read.
    pub reorder_depth: usize,
}

/// What looking for a stretch found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyableSearch {
    /// These pictures can be copied.
    Found(CopyableStretch),
    /// None between the two moments, which are too close to each other for this video.
    NothingBetween,
    /// The video goes on for long without a picture that stands alone, as those of some
    /// encoders, which write one at the beginning and none after it.
    NoPlaceToStart,
}

impl CopyableSearch {
    /// The stretch, if one was found.
    pub fn found(self) -> Option<CopyableStretch> {
        match self {
            Self::Found(stretch) => Some(stretch),
            Self::NothingBetween | Self::NoPlaceToStart => None,
        }
    }
}

/// What finding a stretch needs to know of a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PicturePlace {
    /// When it is shown.
    pub start: Timestamp,
    /// Whether it is shown at all: a file may start with pictures that only help to
    /// decode the others.
    pub is_shown: bool,
    /// Whether a copy may start with it.
    pub stands_alone: bool,
}

impl PicturePlace {
    fn of(codec: VideoCodec, picture: &CompressedPicture) -> Self {
        Self {
            start: picture.start,
            is_shown: picture.is_shown,
            stands_alone: picture.is_keyframe
                && super::nal_units::picture_stands_alone(codec, &picture.data),
        }
    }
}

/// The longest stretch of `source`'s pictures that can be copied for a clip showing them
/// from `first_moment` to `last_moment` (both are moments it shows): each of its pictures
/// is on screen at one of them, or between them. Only the pictures around the two moments
/// are read: the first one is looked for up to `longest_search` after `first_moment`.
///
/// # Errors
///
/// Fails when the file cannot be read.
pub fn read_copyable_stretch(
    source: &mut dyn CompressedVideoSource,
    first_moment: Timestamp,
    last_moment: Timestamp,
    longest_search: TimeSpan,
) -> Result<CopyableSearch, MediaError> {
    let codec = source.stream().codec;
    source.jump_to(first_moment)?;
    let mut around_start = Vec::new();
    let farthest = first_moment + longest_search;
    let limit = last_moment.min(farthest);
    let mut later_picture_count = 0;
    let mut has_refused_keyframe = false;
    while let Some(picture) = source.next_picture()? {
        let place = PicturePlace::of(codec, &picture);
        // The jump lands at a keyframe: this one is so far behind that there is too much
        // to read before the clip.
        if around_start.is_empty() && place.start + longest_search < first_moment {
            return Ok(CopyableSearch::NoPlaceToStart);
        }
        around_start.push(place);
        has_refused_keyframe |= picture.is_keyframe
            && !place.stands_alone
            && (first_moment..=last_moment).contains(&place.start);
        if place.start > first_moment {
            later_picture_count += 1;
        }
        // Whatever is still to come is shown after these: the first one is found, or is
        // too far.
        if later_picture_count > MOST_PICTURES_OUT_OF_ORDER
            && (place.start > limit || first_stand_alone(&around_start, first_moment).is_some())
        {
            break;
        }
    }
    let Some(first) = first_stand_alone(&around_start, first_moment) else {
        let has_gone_on_for_long = last_moment > farthest;
        return Ok(if has_refused_keyframe || has_gone_on_for_long {
            CopyableSearch::NoPlaceToStart
        } else {
            CopyableSearch::NothingBetween
        });
    };
    source.jump_to(last_moment)?;
    let mut around_end = Vec::new();
    let mut later_picture_count = 0;
    while later_picture_count <= MOST_PICTURES_OUT_OF_ORDER
        && let Some(picture) = source.next_picture()?
    {
        around_end.push(PicturePlace::of(codec, &picture));
        if picture.start > last_moment {
            later_picture_count += 1;
        }
    }
    let first_decoded = around_start[first].start;
    let Some(cut) = last_clean_cut(&around_end, first_decoded, last_moment) else {
        return Ok(CopyableSearch::NothingBetween);
    };
    let start = start_of_group(&around_start[first..]);
    if cut.end <= start {
        return Ok(CopyableSearch::NothingBetween);
    }
    Ok(CopyableSearch::Found(CopyableStretch {
        first_decoded,
        last_decoded: cut.last_decoded,
        last_shown: cut.last_shown,
        start,
        end: cut.end,
        reorder_depth: reorder_depth(&around_start).max(reorder_depth(&around_end)),
    }))
}

/// Among `pictures`, in decoding order, the index of the first one that a copy for a clip
/// starting at `first_moment` may start with.
fn first_stand_alone(pictures: &[PicturePlace], first_moment: Timestamp) -> Option<usize> {
    // The picture on screen at that moment: nothing shown before it may be copied.
    let on_screen = pictures
        .iter()
        .filter(|picture| picture.is_shown)
        .map(|picture| picture.start)
        .filter(|start| *start <= first_moment)
        .max()
        .unwrap_or(Timestamp::ZERO);
    (0..pictures.len()).find(|index| {
        let picture = pictures[*index];
        picture.stands_alone && picture.is_shown && start_of_group(&pictures[*index..]) >= on_screen
    })
}

/// When the pictures that start with `pictures[0]`, which stands alone, start being
/// shown: a few that are decoded after it may be shown before it.
fn start_of_group(pictures: &[PicturePlace]) -> Timestamp {
    let first = pictures[0].start;
    pictures
        .iter()
        .skip(1)
        .take_while(|picture| picture.start < first)
        .map(|picture| picture.start)
        .min()
        .unwrap_or(first)
}

/// A place where a copy may stop.
struct CleanCut {
    /// When the picture decoded just before it is shown.
    last_decoded: Timestamp,
    /// When the last picture on screen before it is shown.
    last_shown: Timestamp,
    /// When what follows is shown.
    end: Timestamp,
}

/// The last place where a copy of `pictures`, in decoding order, may stop, with none shown
/// after `last_moment`. None of those decoded before `first_decoded` counts.
fn last_clean_cut(
    pictures: &[PicturePlace],
    first_decoded: Timestamp,
    last_moment: Timestamp,
) -> Option<CleanCut> {
    let first = pictures
        .iter()
        .position(|picture| picture.start == first_decoded)
        .unwrap_or(0);
    let pictures = &pictures[first..];
    let mut latest_so_far = Timestamp::ZERO;
    let mut last_cut = None;
    for (index, picture) in pictures.iter().enumerate() {
        latest_so_far = latest_so_far.max(picture.start);
        if latest_so_far > last_moment || !picture.is_shown {
            break;
        }
        let next = pictures[index + 1..]
            .iter()
            .map(|picture| picture.start)
            .min();
        if next.is_none_or(|next| next > latest_so_far) {
            last_cut = Some(CleanCut {
                last_decoded: picture.start,
                last_shown: latest_so_far,
                end: next.unwrap_or_else(|| latest_so_far + duration_of_last(pictures)),
            });
        }
    }
    last_cut
}

/// How long the last picture shown lasts: as long as the one before it.
fn duration_of_last(pictures: &[PicturePlace]) -> TimeSpan {
    let mut starts: Vec<_> = pictures.iter().map(|picture| picture.start).collect();
    starts.sort_unstable();
    match starts[..] {
        [.., before, last] => last
            .span_since(before)
            .filter(|span| !span.is_zero())
            .unwrap_or(DURATION_OF_A_LONE_PICTURE),
        _ => DURATION_OF_A_LONE_PICTURE,
    }
}

/// The most pictures decoded before one of `pictures` that is shown ahead of them.
pub(crate) fn reorder_depth(pictures: &[PicturePlace]) -> usize {
    pictures
        .iter()
        .enumerate()
        .map(|(index, picture)| {
            pictures[index.saturating_sub(MOST_PICTURES_OUT_OF_ORDER)..index]
                .iter()
                .filter(|earlier| earlier.start > picture.start)
                .count()
        })
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compressed_video::CompressedVideoStream;
    use kadr_core::media_asset::PictureSize;
    use kadr_core::picture_orientation::PictureOrientation;

    const LONGEST_SEARCH: TimeSpan = TimeSpan::from_milliseconds(30_000);

    /// Pictures of 100 ms: `I` stands alone, `K` is a keyframe that does not, `P` and `B`
    /// are neither; the number says when each is shown.
    struct DrawnStream {
        stream: CompressedVideoStream,
        pictures: Vec<(char, u64)>,
        next: usize,
        read_count: usize,
    }

    impl DrawnStream {
        fn new(pictures: &str) -> Self {
            Self {
                stream: CompressedVideoStream {
                    codec: VideoCodec::H264,
                    stored_size: PictureSize {
                        width_in_pixels: 16,
                        height_in_pixels: 16,
                    },
                    orientation: PictureOrientation::UPRIGHT,
                    parameter_sets: Vec::new(),
                    reorder_depth: None,
                    bit_rate_in_bits_per_second: None,
                },
                pictures: pictures
                    .split_whitespace()
                    .map(|picture| {
                        let (kind, number) = picture.split_at(1);
                        (kind.chars().next().unwrap(), number.parse().unwrap())
                    })
                    .collect(),
                next: 0,
                read_count: 0,
            }
        }

        /// One that stands alone every `spacing` pictures, all in order.
        fn regular(count: u64, spacing: u64) -> Self {
            let mut stream = Self::new("");
            stream.pictures = (0..count)
                .map(|number| (if number % spacing == 0 { 'I' } else { 'P' }, number))
                .collect();
            stream
        }
    }

    fn at(number: u64) -> Timestamp {
        Timestamp::from_milliseconds(100 * number)
    }

    /// 30 ms into picture `number`.
    fn inside(number: u64) -> Timestamp {
        at(number) + TimeSpan::from_milliseconds(30)
    }

    impl CompressedVideoSource for DrawnStream {
        fn stream(&self) -> &CompressedVideoStream {
            &self.stream
        }

        fn jump_to(&mut self, source_time: Timestamp) -> Result<(), MediaError> {
            self.next = self
                .pictures
                .iter()
                .rposition(|(kind, number)| "IK".contains(*kind) && at(*number) <= source_time)
                .unwrap_or(0);
            Ok(())
        }

        fn next_picture(&mut self) -> Result<Option<CompressedPicture>, MediaError> {
            let picture = self.pictures.get(self.next).copied();
            self.next += 1;
            self.read_count += 1;
            Ok(picture.map(|(kind, number)| CompressedPicture {
                start: at(number),
                is_shown: kind != 'H',
                is_keyframe: "IK".contains(kind),
                data: vec![0, 0, 0, 2, if kind == 'I' { 0x65 } else { 0x41 }, 0x80],
            }))
        }
    }

    /// Which pictures are copied, from the first shown to the one after the last, and the
    /// last one decoded.
    fn copied(pictures: &str, first: Timestamp, last: Timestamp) -> Option<(u64, u64, u64)> {
        let mut stream = DrawnStream::new(pictures);
        let stretch = read_copyable_stretch(&mut stream, first, last, LONGEST_SEARCH)
            .unwrap()
            .found()?;
        let number = |time: Timestamp| time.ticks() / at(1).ticks();
        Some((
            number(stretch.start),
            number(stretch.end),
            number(stretch.last_decoded),
        ))
    }

    const IN_ORDER: &str = "I0 P1 P2 I3 P4 P5 I6 P7 P8";
    const OUT_OF_ORDER: &str = "I0 P4 B2 B1 B3 P8 B6 B5 B7 I9 P13 B11 B10 B12 P14";

    #[test]
    fn a_whole_file_is_copied_whole() {
        assert_eq!(copied(IN_ORDER, at(0), at(8)), Some((0, 9, 8)));
        assert_eq!(copied(IN_ORDER, inside(0), inside(8)), Some((0, 9, 8)));
        assert_eq!(copied(OUT_OF_ORDER, at(0), inside(14)), Some((0, 15, 14)));
    }

    #[test]
    fn a_copy_starts_at_the_first_picture_that_stands_alone() {
        assert_eq!(copied(IN_ORDER, at(1), at(8)), Some((3, 9, 8)));
        assert_eq!(copied(IN_ORDER, inside(3), at(8)), Some((3, 9, 8)));
        assert_eq!(copied(IN_ORDER, inside(6), at(7)), Some((6, 8, 7)));
        assert_eq!(copied(IN_ORDER, at(7), at(8)), None);
        assert_eq!(copied(OUT_OF_ORDER, at(2), at(14)), Some((9, 15, 14)));
    }

    #[test]
    fn a_copy_stops_where_no_picture_is_missing() {
        assert_eq!(copied(IN_ORDER, at(0), inside(4)), Some((0, 5, 4)));
        // 5 to 7 need 8, which the clip does not show.
        assert_eq!(copied(OUT_OF_ORDER, at(0), at(7)), Some((0, 5, 3)));
        assert_eq!(copied(OUT_OF_ORDER, at(0), at(8)), Some((0, 9, 7)));
        assert_eq!(copied(OUT_OF_ORDER, at(0), at(9)), Some((0, 10, 9)));
        assert_eq!(copied(OUT_OF_ORDER, at(0), at(3)), Some((0, 1, 0)));
    }

    #[test]
    fn a_keyframe_that_does_not_stand_alone_starts_no_copy() {
        // 4 and 5 are shown before the keyframe and need the pictures before it.
        let open_groups = "I0 P3 B1 B2 K6 B4 B5 P7 I8 P9";
        assert_eq!(copied(open_groups, at(1), at(9)), Some((8, 10, 9)));
        assert_eq!(copied(open_groups, at(0), at(7)), Some((0, 8, 7)));
        assert_eq!(copied(open_groups, at(0), at(5)), Some((0, 4, 2)));
    }

    #[test]
    fn pictures_shown_before_the_one_that_stands_alone_come_with_it() {
        // 2 and 3 only need 4 (HEVC).
        let leading = "I0 P1 I4 B2 B3 P5";
        assert_eq!(copied(leading, at(1), at(5)), Some((2, 6, 5)));
        assert_eq!(copied(leading, at(3), at(5)), None);
        assert_eq!(copied(leading, at(2), at(4)), Some((2, 5, 3)));
    }

    #[test]
    fn pictures_that_are_not_shown_are_not_copied() {
        let trimmed = "H0 H1 P2 P3 I4 P5";
        assert_eq!(copied(trimmed, at(0), at(5)), Some((4, 6, 5)));
    }

    #[test]
    fn only_the_pictures_around_the_two_moments_are_read() {
        let mut stream = DrawnStream::regular(100_000, 20);
        let stretch = read_copyable_stretch(&mut stream, at(5), at(99_000), LONGEST_SEARCH)
            .unwrap()
            .found()
            .unwrap();
        assert_eq!((stretch.start, stretch.end), (at(20), at(99_001)));
        assert!(stream.read_count < 100, "{}", stream.read_count);
    }

    #[test]
    fn a_video_without_a_picture_that_stands_alone_is_not_read_whole() {
        let mut stream = DrawnStream::regular(100_000, 100_000);
        for (first_moment, most_read) in [(at(5), 400), (at(50_000), 1)] {
            stream.read_count = 0;
            let found =
                read_copyable_stretch(&mut stream, first_moment, at(99_000), LONGEST_SEARCH);
            assert_eq!(found.unwrap(), CopyableSearch::NoPlaceToStart);
            assert!(stream.read_count <= most_read, "{}", stream.read_count);
        }
        // It is copied from its beginning all the same, even looking no further.
        let whole = read_copyable_stretch(&mut stream, at(0), at(99_999), TimeSpan::ZERO);
        assert_eq!(whole.unwrap().found().unwrap().end, at(100_000));
    }

    #[test]
    fn a_short_clip_is_told_from_a_video_with_no_place_to_start() {
        let search = |pictures: &str, first, last| {
            let mut stream = DrawnStream::new(pictures);
            read_copyable_stretch(&mut stream, first, last, LONGEST_SEARCH).unwrap()
        };
        let regular = "I0 P1 P2 P3 P4 P5 I6 P7";
        assert_eq!(
            search(regular, at(1), at(4)),
            CopyableSearch::NothingBetween
        );
        let open_groups = "I0 P1 P2 P3 K4 P5 P6 P7 K8 P9";
        assert_eq!(
            search(open_groups, at(1), at(3)),
            CopyableSearch::NothingBetween
        );
        assert_eq!(
            search(open_groups, at(1), at(9)),
            CopyableSearch::NoPlaceToStart
        );
    }

    #[test]
    fn the_last_picture_on_screen_is_not_the_last_one_decoded() {
        let mut stream = DrawnStream::new(OUT_OF_ORDER);
        let stretch = read_copyable_stretch(&mut stream, at(0), at(8), LONGEST_SEARCH)
            .unwrap()
            .found()
            .unwrap();
        assert_eq!((stretch.last_decoded, stretch.last_shown), (at(7), at(8)));
    }

    #[test]
    fn the_order_of_the_pictures_is_measured() {
        let depth = |pictures: &str| {
            let mut stream = DrawnStream::new(pictures);
            read_copyable_stretch(&mut stream, at(0), at(20), LONGEST_SEARCH)
                .unwrap()
                .found()
                .unwrap()
                .reorder_depth
        };
        assert_eq!(depth(IN_ORDER), 0);
        assert_eq!(depth("I0 P2 B1 P4 B3"), 1);
        assert_eq!(depth(OUT_OF_ORDER), 2);
    }
}
