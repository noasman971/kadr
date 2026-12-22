//! The inspector's time changes to one clip: playing it backwards and making its
//! speed follow a curve (phase 8q, decision records 0115 and 0116). Each
//! function is one undo step.
//!
//! The project view describes them back: the direction, the curve's points
//! inside the clip, and a few moments of the file along the clip
//! ([`source_time_map_of`]) for the timeline's thumbnails and waveform, which
//! cannot integrate a curve themselves.

use kadr_core::clip::{ClipContent, MediaSegment, PlaybackDirection, PlaybackSpeed};
use kadr_core::commands::{SetClipDirection, SetClipSpeedRamp};
use kadr_core::error::EditError;
use kadr_core::history::EditSession;
use kadr_core::ids::ClipId;
use kadr_core::project::Project;
use kadr_core::speed_ramp::{SpeedInterpolation, SpeedRamp, SpeedRampPreset, SpeedShapePoint};
use kadr_core::time::TICKS_PER_SECOND;
use serde::{Deserialize, Serialize};

use super::{EditOutcome, later_clips};

/// Which way a clip plays, as the interface names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DirectionChoice {
    /// As filmed.
    Forward,
    /// Backwards, pictures and sound.
    Reversed,
    /// The pictures backwards, without sound.
    ReversedWithoutSound,
}

impl From<PlaybackDirection> for DirectionChoice {
    fn from(direction: PlaybackDirection) -> Self {
        match direction {
            PlaybackDirection::Forward => Self::Forward,
            PlaybackDirection::Reversed => Self::Reversed,
            PlaybackDirection::ReversedWithoutSound => Self::ReversedWithoutSound,
        }
    }
}

impl From<DirectionChoice> for PlaybackDirection {
    fn from(choice: DirectionChoice) -> Self {
        match choice {
            DirectionChoice::Forward => Self::Forward,
            DirectionChoice::Reversed => Self::Reversed,
            DirectionChoice::ReversedWithoutSound => Self::ReversedWithoutSound,
        }
    }
}

/// How a speed goes from a point of a curve to the next, as the interface
/// names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SpeedCurveShape {
    /// At a steady rate.
    Linear,
    /// Slowly, then faster.
    EaseIn,
    /// Fast, then settling.
    EaseOut,
    /// Slowly, fast, slowly.
    EaseInOut,
    /// Keeps the speed, then jumps.
    Hold,
}

impl From<SpeedInterpolation> for SpeedCurveShape {
    fn from(interpolation: SpeedInterpolation) -> Self {
        match interpolation {
            SpeedInterpolation::Linear => Self::Linear,
            SpeedInterpolation::EaseIn => Self::EaseIn,
            SpeedInterpolation::EaseOut => Self::EaseOut,
            SpeedInterpolation::EaseInOut => Self::EaseInOut,
            SpeedInterpolation::Hold => Self::Hold,
        }
    }
}

impl From<SpeedCurveShape> for SpeedInterpolation {
    fn from(shape: SpeedCurveShape) -> Self {
        match shape {
            SpeedCurveShape::Linear => Self::Linear,
            SpeedCurveShape::EaseIn => Self::EaseIn,
            SpeedCurveShape::EaseOut => Self::EaseOut,
            SpeedCurveShape::EaseInOut => Self::EaseInOut,
            SpeedCurveShape::Hold => Self::Hold,
        }
    }
}

/// A ready-made speed curve, as the interface names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SpeedPresetChoice {
    /// Normal, fast, slow, fast, normal.
    Montage,
    /// Fast, a long slow motion, fast.
    Hero,
    /// Normal, a deep slow motion, normal.
    Bullet,
    /// Very fast, settling to normal.
    FlashIn,
    /// Normal, ending very fast.
    FlashOut,
}

impl From<SpeedPresetChoice> for SpeedRampPreset {
    fn from(choice: SpeedPresetChoice) -> Self {
        match choice {
            SpeedPresetChoice::Montage => Self::Montage,
            SpeedPresetChoice::Hero => Self::Hero,
            SpeedPresetChoice::Bullet => Self::Bullet,
            SpeedPresetChoice::FlashIn => Self::FlashIn,
            SpeedPresetChoice::FlashOut => Self::FlashOut,
        }
    }
}

/// One point of a curve the interface sends.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedPointRequest {
    /// Where, from 0 (the clip's start) to 1 (its end).
    pub position: f64,
    /// The speed there (0.1–16).
    pub speed: f64,
    /// How the speed goes to the next point.
    pub curve: SpeedCurveShape,
}

/// A clip's speed curve, for the interface.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedCurveView {
    /// The curve's points inside the clip, with one at each end.
    pub points: Vec<SpeedPointView>,
    /// The slowest speed it reaches.
    pub slowest: f64,
    /// The fastest speed it reaches.
    pub fastest: f64,
}

/// One point of a speed curve, for the interface.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedPointView {
    /// From the clip's start.
    pub time_in_clip_ticks: u64,
    /// From 0 (the clip's start) to 1 (its end).
    pub position: f64,
    /// The speed there.
    pub speed: f64,
    /// How the speed goes to the next point.
    pub curve: SpeedCurveShape,
}

impl SpeedCurveView {
    /// The view of `ramp`.
    pub fn of(ramp: &SpeedRamp) -> Self {
        let duration_in_ticks = ramp.timeline_duration.ticks().max(1) as f64;
        let (slowest, fastest) = ramp.speed_range();
        Self {
            points: ramp
                .keyframes_in_clip()
                .iter()
                .map(|keyframe| SpeedPointView {
                    time_in_clip_ticks: keyframe.time_offset.ticks(),
                    position: keyframe.time_offset.ticks() as f64 / duration_in_ticks,
                    speed: keyframe.speed.as_multiplier(),
                    curve: keyframe.interpolation_to_next.into(),
                })
                .collect(),
            slowest,
            fastest,
        }
    }
}

/// The most moments [`source_time_map_of`] gives for one clip.
const MOST_MAPPED_MOMENTS: u64 = 200;
/// Moments [`source_time_map_of`] gives per second of a clip, below the most.
const MAPPED_MOMENTS_PER_SECOND: u64 = 10;

/// For a clip played backwards or along a speed curve, moments along it with
/// the moment of the file shown then, `[time in the clip, file time]` in
/// ticks, from its start to its end: the thumbnails and the waveform
/// interpolate between them. `None` for a clip played forwards at one speed
/// (its file time is its start plus the time in the clip times its speed).
pub fn source_time_map_of(segment: &MediaSegment) -> Option<Vec<[u64; 2]>> {
    if segment.has_constant_speed() && !segment.direction.is_reversed() {
        return None;
    }
    let duration = segment.timeline_duration().ticks();
    let moment_count = if segment.has_constant_speed() {
        // Backwards at one speed: a straight line.
        2
    } else {
        (duration / (TICKS_PER_SECOND / MAPPED_MOMENTS_PER_SECOND)).clamp(2, MOST_MAPPED_MOMENTS)
    };
    Some(
        (0..moment_count)
            .map(|index| {
                let time_in_clip = u64::try_from(
                    u128::from(duration) * u128::from(index) / u128::from(moment_count - 1),
                )
                .unwrap_or(duration);
                let file_time = segment.source_time_continued_at(i128::from(time_in_clip));
                [time_in_clip, file_time.ticks()]
            })
            .collect(),
    )
}

/// Plays the clip backwards or forwards.
///
/// # Errors
///
/// When the clip does not exist, is not a media clip, or is a still image.
pub fn set_clip_direction(
    session: &mut EditSession,
    clip_id: ClipId,
    direction: DirectionChoice,
) -> Result<EditOutcome, EditError> {
    session.transaction("changeDirection", |transaction| {
        transaction.execute(SetClipDirection::new(clip_id, direction.into()))?;
        Ok(EditOutcome::default())
    })
}

/// Makes the clip's speed follow `preset` or `points` (the preset when both are
/// given), or removes its curve when neither is (normal speed). Its length
/// follows; later clips stay where they are, so a longer clip that would
/// overlap is refused, unless `moves_later_clips` (a phone's magnetic main
/// track, decision record 0142): they then follow its end.
///
/// # Errors
///
/// When the clip does not exist, is not a media clip, is a still image, the
/// points are not a curve (positions outside 0–1 or not increasing), or the
/// clip would overlap.
pub fn set_clip_speed_curve(
    session: &mut EditSession,
    clip_id: ClipId,
    preset: Option<SpeedPresetChoice>,
    points: Option<&[SpeedPointRequest]>,
    moves_later_clips: bool,
) -> Result<EditOutcome, EditError> {
    let shape = match (preset, points) {
        (Some(preset), _) => Some(SpeedRampPreset::from(preset).shape()),
        (None, Some(points)) => Some(
            points
                .iter()
                .map(|point| SpeedShapePoint {
                    position: point.position,
                    speed: speed_within_limits(point.speed),
                    interpolation_to_next: point.curve.into(),
                })
                .collect(),
        ),
        (None, None) => None,
    };
    session.transaction("changeSpeedCurve", |transaction| {
        later_clips::execute_with_later_clips_following(
            transaction,
            clip_id,
            moves_later_clips,
            || SetClipSpeedRamp::new(clip_id, shape.clone()),
        )?;
        Ok(EditOutcome::default())
    })
}

/// What changes in one point of a clip's speed curve: the settings given
/// change, the others keep the value they have in the project when the request
/// is applied.
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpeedPointChanges {
    /// Where, from 0 (the clip's start) to 1 (its end).
    #[serde(default)]
    pub position: Option<f64>,
    /// The speed there (0.1–16).
    #[serde(default)]
    pub speed: Option<f64>,
    /// How the speed goes to the next point.
    #[serde(default)]
    pub curve: Option<SpeedCurveShape>,
}

/// Changes point `index` of the clip's speed curve (as the project view lists
/// them). Its length follows, as with [`set_clip_speed_curve`].
///
/// # Errors
///
/// When the clip has no speed curve or no such point, or as
/// [`set_clip_speed_curve`].
pub fn set_speed_curve_point(
    session: &mut EditSession,
    clip_id: ClipId,
    index: usize,
    changes: SpeedPointChanges,
) -> Result<EditOutcome, EditError> {
    let mut shape = curve_shape_of(session.project(), clip_id)?;
    let point = shape
        .get_mut(index)
        .ok_or_else(|| no_such_point(clip_id, index))?;
    if let Some(position) = changes.position {
        point.position = position;
    }
    if let Some(speed) = changes.speed {
        point.speed = speed_within_limits(speed);
    }
    if let Some(curve) = changes.curve {
        point.interpolation_to_next = curve.into();
    }
    // A point dragged past a neighbour takes its place in the order.
    shape.sort_by(|first, second| first.position.total_cmp(&second.position));
    set_curve_shape(session, clip_id, shape)
}

/// Adds a point at `position` (0–1) of the clip's speed curve, with the speed
/// the clip has there; a clip at one speed gets a curve holding that speed.
///
/// # Errors
///
/// As [`set_clip_speed_curve`].
pub fn add_speed_curve_point(
    session: &mut EditSession,
    clip_id: ClipId,
    position: f64,
) -> Result<EditOutcome, EditError> {
    let mut shape = curve_shape_of(session.project(), clip_id)?;
    let position = if position.is_finite() {
        position.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let next_index = shape
        .iter()
        .position(|point| point.position > position)
        .unwrap_or(shape.len());
    let reference = shape[next_index.saturating_sub(1).min(shape.len() - 1)];
    let speed = speed_at_position(&shape, position);
    shape.insert(
        next_index,
        SpeedShapePoint {
            position,
            speed: speed_within_limits(speed),
            interpolation_to_next: reference.interpolation_to_next,
        },
    );
    set_curve_shape(session, clip_id, shape)
}

/// Removes point `index` of the clip's speed curve. Removing the last point
/// removes the curve (normal speed).
///
/// # Errors
///
/// When the clip has no speed curve or no such point, or as
/// [`set_clip_speed_curve`].
pub fn remove_speed_curve_point(
    session: &mut EditSession,
    clip_id: ClipId,
    index: usize,
) -> Result<EditOutcome, EditError> {
    let mut shape = curve_shape_of(session.project(), clip_id)?;
    if index >= shape.len() {
        return Err(no_such_point(clip_id, index));
    }
    shape.remove(index);
    if shape.is_empty() {
        return set_clip_speed_curve(session, clip_id, None, None, false);
    }
    set_curve_shape(session, clip_id, shape)
}

fn set_curve_shape(
    session: &mut EditSession,
    clip_id: ClipId,
    shape: Vec<SpeedShapePoint>,
) -> Result<EditOutcome, EditError> {
    session.transaction("changeSpeedCurve", |transaction| {
        transaction.execute(SetClipSpeedRamp::new(clip_id, Some(shape)))?;
        Ok(EditOutcome::default())
    })
}

/// The clip's speed curve as points placed by their share of the clip (those
/// the project view lists), or two points at its one speed.
fn curve_shape_of(project: &Project, clip_id: ClipId) -> Result<Vec<SpeedShapePoint>, EditError> {
    let (_, clip) = project.require_clip(clip_id)?;
    let ClipContent::Media(segment) = &clip.content else {
        return Err(EditError::NotAMediaClip { clip_id });
    };
    let Some(ramp) = &segment.speed_ramp else {
        let constant = |position| SpeedShapePoint {
            position,
            speed: segment.speed,
            interpolation_to_next: SpeedInterpolation::Linear,
        };
        return Ok(vec![constant(0.0), constant(1.0)]);
    };
    let duration_in_ticks = ramp.timeline_duration.ticks().max(1) as f64;
    Ok(ramp
        .keyframes_in_clip()
        .iter()
        .map(|keyframe| SpeedShapePoint {
            position: keyframe.time_offset.ticks() as f64 / duration_in_ticks,
            speed: keyframe.speed,
            interpolation_to_next: keyframe.interpolation_to_next,
        })
        .collect())
}

/// The speed `shape` gives at `position`, interpolated along the straight line
/// between its points (close enough for a new point the user then adjusts).
fn speed_at_position(shape: &[SpeedShapePoint], position: f64) -> f64 {
    let after = shape.iter().position(|point| point.position >= position);
    match after {
        None => shape
            .last()
            .map_or(1.0, |point| point.speed.as_multiplier()),
        Some(0) => shape[0].speed.as_multiplier(),
        Some(index) => {
            let (before, after) = (shape[index - 1], shape[index]);
            if before.interpolation_to_next == SpeedInterpolation::Hold {
                return before.speed.as_multiplier();
            }
            let span = (after.position - before.position).max(f64::EPSILON);
            let share = (position - before.position) / span;
            before.speed.as_multiplier()
                + share * (after.speed.as_multiplier() - before.speed.as_multiplier())
        }
    }
}

fn no_such_point(clip_id: ClipId, index: usize) -> EditError {
    EditError::InvalidSpeedCurve {
        clip_id,
        reason: format!("it has no speed curve point {index}"),
    }
}

/// `multiplier` as a speed, kept between the slowest and the fastest.
fn speed_within_limits(multiplier: f64) -> PlaybackSpeed {
    let clamped = if multiplier.is_finite() {
        multiplier.clamp(
            PlaybackSpeed::SLOWEST_MULTIPLIER,
            PlaybackSpeed::FASTEST_MULTIPLIER,
        )
    } else {
        1.0
    };
    PlaybackSpeed::from_multiplier(clamped).unwrap_or(PlaybackSpeed::NORMAL)
}

#[cfg(test)]
mod tests {
    use kadr_core::ids::MediaAssetId;
    use kadr_core::time::{TimeSpan, Timestamp};

    use super::*;

    fn segment(direction: PlaybackDirection) -> MediaSegment {
        MediaSegment {
            direction,
            ..MediaSegment::new(
                MediaAssetId::from_raw(1),
                Timestamp::from_whole_seconds(1),
                Timestamp::from_whole_seconds(5),
            )
        }
    }

    #[test]
    fn a_forward_clip_at_one_speed_needs_no_map() {
        assert_eq!(
            source_time_map_of(&segment(PlaybackDirection::Forward)),
            None
        );
    }

    #[test]
    fn a_reversed_clip_maps_its_start_to_the_end_of_its_range() {
        let map = source_time_map_of(&segment(PlaybackDirection::Reversed)).unwrap();
        let four_seconds = TimeSpan::from_whole_seconds(4).ticks();
        assert_eq!(
            map,
            vec![
                [0, Timestamp::from_whole_seconds(5).ticks() - 1],
                [four_seconds, Timestamp::from_whole_seconds(1).ticks() - 1],
            ]
        );
    }

    #[test]
    fn a_curved_clip_maps_moments_along_its_curve() {
        let mut curved = segment(PlaybackDirection::Forward);
        let shape = SpeedRampPreset::Hero.shape();
        let curve =
            kadr_core::speed_ramp::speed_curve_fitting(&shape, curved.source_span()).unwrap();
        curved.speed_ramp = Some(SpeedRamp::playing_source_span(curve, curved.source_span()));
        let map = source_time_map_of(&curved).unwrap();
        assert!(map.len() > 10);
        assert_eq!(map[0], [0, Timestamp::from_whole_seconds(1).ticks()]);
        assert!(map.windows(2).all(|pair| pair[0][1] < pair[1][1]));
        let last = map.last().unwrap();
        assert_eq!(last[0], curved.timeline_duration().ticks());
    }
}
