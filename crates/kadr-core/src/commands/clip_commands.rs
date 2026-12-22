//! Commands that place, move, cut and adjust clips.

use super::{
    ClipChangeRecord, CreatedObject, EditCommand, IdAllocatorRecord, object_vanished,
    revert_without_apply,
};
use crate::clip::{
    AnimatableProperty, Clip, ClipContent, CropInsets, MediaSegment, PlaybackDirection,
    PlaybackSpeed, TextContent, TextStyle,
};
use crate::error::EditError;
use crate::ids::{ClipId, MediaAssetId, TrackId};
use crate::media_asset::MediaKind;
use crate::project::Project;
use crate::speed_ramp::{SpeedRamp, SpeedShapePoint, speed_curve_fitting};
use crate::subtitle::SubtitleCue;
use crate::time::{TimeSpan, Timestamp};

/// Places a new clip on a track.
#[derive(Debug)]
pub struct AddClip {
    track_id: TrackId,
    content: ClipContent,
    timeline_start: Timestamp,
    id_allocator_record: IdAllocatorRecord,
    created_clip_id: Option<ClipId>,
}

impl AddClip {
    /// Prepares a clip with any content.
    pub fn new(track_id: TrackId, content: ClipContent, timeline_start: Timestamp) -> Self {
        Self {
            track_id,
            content,
            timeline_start,
            id_allocator_record: IdAllocatorRecord::default(),
            created_clip_id: None,
        }
    }

    /// Prepares a clip showing `source_start` to `source_end` of a media file at
    /// normal speed.
    pub fn media(
        track_id: TrackId,
        media_asset_id: MediaAssetId,
        source_start: Timestamp,
        source_end: Timestamp,
        timeline_start: Timestamp,
    ) -> Self {
        let segment = MediaSegment::new(media_asset_id, source_start, source_end);
        Self::new(track_id, ClipContent::Media(segment), timeline_start)
    }

    /// Prepares a text clip with the default style.
    pub fn text(
        track_id: TrackId,
        text: impl Into<String>,
        duration: TimeSpan,
        timeline_start: Timestamp,
    ) -> Self {
        let content = TextContent::new(text, duration, TextStyle::default());
        Self::new(track_id, ClipContent::Text(content), timeline_start)
    }

    /// Prepares a subtitle cue, for a subtitle track.
    pub fn subtitle_cue(
        track_id: TrackId,
        text: impl Into<String>,
        duration: TimeSpan,
        timeline_start: Timestamp,
    ) -> Self {
        let cue = SubtitleCue::new(text, duration);
        Self::new(track_id, ClipContent::Subtitle(cue), timeline_start)
    }
}

impl EditCommand for AddClip {
    fn label(&self) -> String {
        let what = match &self.content {
            ClipContent::Media(segment) => format!("media {}", segment.media_asset_id),
            ClipContent::Text(_) => "text".to_string(),
            ClipContent::Subtitle(_) => "subtitle cue".to_string(),
            ClipContent::FrozenFrame(frozen_frame) => {
                format!("a freeze frame of media {}", frozen_frame.media_asset_id)
            }
        };
        format!(
            "Add {what} to track {} at {}",
            self.track_id, self.timeline_start
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        project.require_track(self.track_id)?;
        if let Some(media_asset_id) = match &self.content {
            ClipContent::Media(segment) => Some(segment.media_asset_id),
            ClipContent::FrozenFrame(frozen_frame) => Some(frozen_frame.media_asset_id),
            ClipContent::Text(_) | ClipContent::Subtitle(_) => None,
        } {
            project.require_media_asset(media_asset_id)?;
        }
        self.id_allocator_record.remember(project);
        let clip_id = ClipId::from_raw(project.id_allocator_mut().allocate_raw_id());
        let clip = Clip::new(clip_id, self.content.clone(), self.timeline_start);
        project
            .timeline_mut()
            .track_mut(self.track_id)
            .ok_or_else(|| object_vanished(format!("track {}", self.track_id)))?
            .insert_clip(clip);
        self.created_clip_id = Some(clip_id);
        Ok(vec![CreatedObject::Clip(clip_id)])
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        let clip_id = self
            .created_clip_id
            .take()
            .ok_or_else(|| revert_without_apply(&label))?;
        remove_clip_from_its_track(project, clip_id)?;
        self.id_allocator_record.restore(project, &label)
    }
}

/// Removes a clip from wherever it is and returns it with its track.
pub(super) fn remove_clip_from_its_track(
    project: &mut Project,
    clip_id: ClipId,
) -> Result<(TrackId, Clip), EditError> {
    let track = project
        .timeline_mut()
        .track_holding_clip_mut(clip_id)
        .ok_or_else(|| object_vanished(format!("clip {clip_id}")))?;
    let track_id = track.id;
    let clip = track
        .remove_clip(clip_id)
        .ok_or_else(|| object_vanished(format!("clip {clip_id}")))?;
    Ok((track_id, clip))
}

/// Puts a clip on a track.
pub(super) fn insert_clip_on_track(
    project: &mut Project,
    track_id: TrackId,
    clip: Clip,
) -> Result<(), EditError> {
    project
        .timeline_mut()
        .track_mut(track_id)
        .ok_or_else(|| object_vanished(format!("track {track_id}")))?
        .insert_clip(clip);
    Ok(())
}

/// Deletes a clip from the timeline.
#[derive(Debug)]
pub struct RemoveClip {
    clip_id: ClipId,
    removed_clip_and_track: Option<(TrackId, Clip)>,
}

impl RemoveClip {
    /// Prepares the removal.
    pub fn new(clip_id: ClipId) -> Self {
        Self {
            clip_id,
            removed_clip_and_track: None,
        }
    }
}

impl EditCommand for RemoveClip {
    fn label(&self) -> String {
        format!("Remove clip {}", self.clip_id)
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        project.require_clip(self.clip_id)?;
        self.removed_clip_and_track = Some(remove_clip_from_its_track(project, self.clip_id)?);
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let (track_id, clip) = self
            .removed_clip_and_track
            .take()
            .ok_or_else(|| revert_without_apply(&self.label()))?;
        insert_clip_on_track(project, track_id, clip)
    }
}

/// Moves a clip to another time, and optionally to another track.
#[derive(Debug)]
pub struct MoveClip {
    clip_id: ClipId,
    destination_track_id: Option<TrackId>,
    new_timeline_start: Timestamp,
    original_clip_and_track: Option<(TrackId, Clip)>,
}

impl MoveClip {
    /// Moves the clip along its own track.
    pub fn along_track(clip_id: ClipId, new_timeline_start: Timestamp) -> Self {
        Self {
            clip_id,
            destination_track_id: None,
            new_timeline_start,
            original_clip_and_track: None,
        }
    }

    /// Moves the clip to another track.
    pub fn to_track(
        clip_id: ClipId,
        destination_track_id: TrackId,
        new_timeline_start: Timestamp,
    ) -> Self {
        Self {
            destination_track_id: Some(destination_track_id),
            ..Self::along_track(clip_id, new_timeline_start)
        }
    }
}

impl EditCommand for MoveClip {
    fn label(&self) -> String {
        match self.destination_track_id {
            Some(track_id) => format!(
                "Move clip {} to track {track_id} at {}",
                self.clip_id, self.new_timeline_start
            ),
            None => format!("Move clip {} to {}", self.clip_id, self.new_timeline_start),
        }
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (source_track, _) = project.require_clip(self.clip_id)?;
        let destination_track_id = self.destination_track_id.unwrap_or(source_track.id);
        project.require_track(destination_track_id)?;

        let (source_track_id, original_clip) = remove_clip_from_its_track(project, self.clip_id)?;
        let mut moved_clip = original_clip.clone();
        moved_clip.timeline_start = self.new_timeline_start;
        insert_clip_on_track(project, destination_track_id, moved_clip)?;
        self.original_clip_and_track = Some((source_track_id, original_clip));
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let (source_track_id, original_clip) = self
            .original_clip_and_track
            .take()
            .ok_or_else(|| revert_without_apply(&self.label()))?;
        remove_clip_from_its_track(project, self.clip_id)?;
        insert_clip_on_track(project, source_track_id, original_clip)
    }
}

/// One edge of a clip: the one a trim moves, or where a transition plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipEdge {
    /// The beginning (for a trim, the end stays in place).
    Start,
    /// The end (for a trim, the beginning stays in place).
    End,
}

impl ClipEdge {
    /// `"start"` or `"end"`, for messages.
    pub fn display_name(self) -> &'static str {
        match self {
            ClipEdge::Start => "start",
            ClipEdge::End => "end",
        }
    }
}

/// Moves one edge of a clip, shortening or lengthening it.
#[derive(Debug)]
pub struct TrimClip {
    clip_id: ClipId,
    edge: ClipEdge,
    new_edge_time: Timestamp,
    change_record: ClipChangeRecord,
}

impl TrimClip {
    /// Prepares moving `edge` of the clip to `new_edge_time` on the timeline.
    pub fn new(clip_id: ClipId, edge: ClipEdge, new_edge_time: Timestamp) -> Self {
        Self {
            clip_id,
            edge,
            new_edge_time,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for TrimClip {
    fn label(&self) -> String {
        format!(
            "Move the {} of clip {} to {}",
            self.edge.display_name(),
            self.clip_id,
            self.new_edge_time
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (edge, new_edge_time) = (self.edge, self.new_edge_time);
        self.change_record
            .replace_clip(project, self.clip_id, |clip| match edge {
                ClipEdge::Start => clip.with_start_moved_to(new_edge_time),
                ClipEdge::End => clip.with_end_moved_to(new_edge_time),
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

/// Cuts a clip in two at a moment of the timeline.
#[derive(Debug)]
pub struct SplitClip {
    clip_id: ClipId,
    split_time: Timestamp,
    change_record: ClipChangeRecord,
    id_allocator_record: IdAllocatorRecord,
    created_clip_id: Option<ClipId>,
}

impl SplitClip {
    /// Prepares the cut. The part after the cut becomes a new clip.
    pub fn new(clip_id: ClipId, split_time: Timestamp) -> Self {
        Self {
            clip_id,
            split_time,
            change_record: ClipChangeRecord::default(),
            id_allocator_record: IdAllocatorRecord::default(),
            created_clip_id: None,
        }
    }
}

impl EditCommand for SplitClip {
    fn label(&self) -> String {
        format!("Split clip {} at {}", self.clip_id, self.split_time)
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (track, clip) = project.require_clip(self.clip_id)?;
        let track_id = track.id;
        let mut id_allocator_after_split = project.id_allocator();
        let (first_part, second_part) =
            clip.split_at(self.split_time, &mut id_allocator_after_split)?;
        let second_part_id = second_part.id;

        self.id_allocator_record.remember(project);
        *project.id_allocator_mut() = id_allocator_after_split;
        self.change_record
            .replace_clip(project, self.clip_id, |_| Ok(first_part))?;
        insert_clip_on_track(project, track_id, second_part)?;
        self.created_clip_id = Some(second_part_id);
        Ok(vec![CreatedObject::Clip(second_part_id)])
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        let second_part_id = self
            .created_clip_id
            .take()
            .ok_or_else(|| revert_without_apply(&label))?;
        remove_clip_from_its_track(project, second_part_id)?;
        self.change_record
            .restore_previous_version(project, &label)?;
        self.id_allocator_record.restore(project, &label)
    }
}

/// Changes how fast a media clip plays, at one speed from start to end (a speed
/// curve it followed is removed). Its start stays in place; its end moves.
#[derive(Debug)]
pub struct SetClipSpeed {
    clip_id: ClipId,
    speed: PlaybackSpeed,
    change_record: ClipChangeRecord,
}

impl SetClipSpeed {
    /// Prepares the change.
    pub fn new(clip_id: ClipId, speed: PlaybackSpeed) -> Self {
        Self {
            clip_id,
            speed,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for SetClipSpeed {
    fn label(&self) -> String {
        format!("Set the speed of clip {} to {}", self.clip_id, self.speed)
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let new_speed = self.speed;
        self.change_record
            .replace_clip(project, self.clip_id, |clip| {
                let mut new_version = clip.clone();
                match &mut new_version.content {
                    ClipContent::Media(segment) => {
                        // The same pictures stay lent, for their new length.
                        new_version.lent_to_transition = if segment.has_constant_speed() {
                            new_speed.timeline_span_for_source_span(
                                segment
                                    .speed
                                    .source_span_for_timeline_span(clip.lent_to_transition),
                            )
                        } else {
                            TimeSpan::ZERO
                        };
                        segment.speed = new_speed;
                        segment.speed_ramp = None;
                    }
                    ClipContent::FrozenFrame(_) => {
                        return Err(EditError::FrozenFrameHasNoSpeed { clip_id: clip.id });
                    }
                    ClipContent::Text(_) | ClipContent::Subtitle(_) => {
                        return Err(EditError::NotAMediaClip { clip_id: clip.id });
                    }
                }
                Ok(new_version)
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

/// The media segment of clip `clip_id`, when it shows a video or a sound
/// (something with motion to play backwards or along a speed curve): not a
/// still image, nor a freeze frame (one picture held).
fn moving_media_segment(project: &Project, clip_id: ClipId) -> Result<&MediaSegment, EditError> {
    let (_, clip) = project.require_clip(clip_id)?;
    let segment = match &clip.content {
        ClipContent::Media(segment) => segment,
        ClipContent::FrozenFrame(_) => return Err(EditError::StillImageHasNoMotion { clip_id }),
        ClipContent::Text(_) | ClipContent::Subtitle(_) => {
            return Err(EditError::NotAMediaClip { clip_id });
        }
    };
    let is_still_image = project
        .media_asset(segment.media_asset_id)
        .is_some_and(|asset| asset.description.kind == MediaKind::Image);
    if is_still_image {
        return Err(EditError::StillImageHasNoMotion { clip_id });
    }
    Ok(segment)
}

/// Plays a media clip forwards or backwards (decision record 0116). Its place,
/// its length and its range of the file stay: played backwards, it shows the
/// same frames in the other order. Keyframes, crop, blurs and stabilisation
/// stay as they are (keyframes follow the clip's time, the others the file's).
#[derive(Debug)]
pub struct SetClipDirection {
    clip_id: ClipId,
    direction: PlaybackDirection,
    change_record: ClipChangeRecord,
}

impl SetClipDirection {
    /// Prepares the change.
    pub fn new(clip_id: ClipId, direction: PlaybackDirection) -> Self {
        Self {
            clip_id,
            direction,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for SetClipDirection {
    fn label(&self) -> String {
        match self.direction {
            PlaybackDirection::Forward => format!("Play clip {} forwards", self.clip_id),
            PlaybackDirection::Reversed => format!("Play clip {} backwards", self.clip_id),
            PlaybackDirection::ReversedWithoutSound => {
                format!("Play clip {} backwards, without sound", self.clip_id)
            }
        }
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        moving_media_segment(project, self.clip_id)?;
        let direction = self.direction;
        self.change_record
            .replace_clip(project, self.clip_id, |clip| {
                let mut new_version = clip.clone();
                if let ClipContent::Media(segment) = &mut new_version.content {
                    if segment.direction.is_reversed() != direction.is_reversed() {
                        // The clip now ends where it started: what it lent is
                        // before its start.
                        new_version.lent_to_transition = TimeSpan::ZERO;
                    }
                    segment.direction = direction;
                }
                Ok(new_version)
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

/// Makes a media clip follow a speed curve, or play at normal speed again
/// (decision record 0115).
///
/// The curve is given by its shape: points placed by their share of the clip
/// ([`SpeedShapePoint`]), set along the length the clip will have at those
/// speeds ([`speed_curve_fitting`]). The clip's start and its range of the
/// file stay, give or take the last few ticks the curve cannot end on exactly;
/// its length follows from the curve, and its end moves (later clips stay
/// where they are, so a clip growing over the next one is refused).
#[derive(Debug)]
pub struct SetClipSpeedRamp {
    clip_id: ClipId,
    shape: Option<Vec<SpeedShapePoint>>,
    change_record: ClipChangeRecord,
}

impl SetClipSpeedRamp {
    /// Prepares the change: a curve of `shape`, or none (normal speed) for `None`.
    pub fn new(clip_id: ClipId, shape: Option<Vec<SpeedShapePoint>>) -> Self {
        Self {
            clip_id,
            shape,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for SetClipSpeedRamp {
    fn label(&self) -> String {
        match self.shape {
            Some(_) => format!("Set a speed curve on clip {}", self.clip_id),
            None => format!("Remove the speed curve of clip {}", self.clip_id),
        }
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let clip_id = self.clip_id;
        let segment = moving_media_segment(project, clip_id)?;
        let ramp = match &self.shape {
            Some(shape) => {
                let curve = speed_curve_fitting(shape, segment.source_span()).map_err(|error| {
                    EditError::InvalidSpeedCurve {
                        clip_id,
                        reason: error.reason,
                    }
                })?;
                Some(SpeedRamp::playing_source_span(curve, segment.source_span()))
            }
            None => None,
        };
        self.change_record.replace_clip(project, clip_id, |clip| {
            let mut new_version = clip.clone();
            if let ClipContent::Media(segment) = &mut new_version.content {
                if let Some(ramp) = &ramp {
                    let played = ramp.source_span();
                    if segment.direction.is_reversed() {
                        segment.source_start = segment
                            .source_end
                            .checked_sub(played)
                            .unwrap_or(segment.source_start);
                    } else {
                        segment.source_end = segment.source_start + played;
                    }
                }
                segment.speed = PlaybackSpeed::NORMAL;
                segment.speed_ramp = ramp;
                new_version.lent_to_transition = TimeSpan::ZERO;
            }
            Ok(new_version)
        })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

/// Sets a constant value for a clip property (volume, opacity, position, scale,
/// rotation). Refused if the property is animated: set a keyframe instead.
#[derive(Debug)]
pub struct SetClipPropertyValue {
    clip_id: ClipId,
    property: AnimatableProperty,
    value: f32,
    change_record: ClipChangeRecord,
}

impl SetClipPropertyValue {
    /// Prepares the change. The value is checked against the property's range.
    pub fn new(clip_id: ClipId, property: AnimatableProperty, value: f32) -> Self {
        Self {
            clip_id,
            property,
            value,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for SetClipPropertyValue {
    fn label(&self) -> String {
        format!(
            "Set the {} of clip {} to {}",
            self.property, self.clip_id, self.value
        )
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (property, value) = (self.property, self.value);
        self.change_record
            .replace_clip(project, self.clip_id, |clip| {
                if clip.animated_property(property).is_animated() {
                    return Err(EditError::PropertyIsAnimated {
                        clip_id: clip.id,
                        property,
                    });
                }
                let mut new_version = clip.clone();
                new_version.animated_property_mut(property).constant_value = value;
                Ok(new_version)
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

/// Sets how much of each edge of a clip's picture is cut away.
#[derive(Debug)]
pub struct SetClipCrop {
    clip_id: ClipId,
    crop: CropInsets,
    change_record: ClipChangeRecord,
}

impl SetClipCrop {
    /// Prepares the change.
    pub fn new(clip_id: ClipId, crop: CropInsets) -> Self {
        Self {
            clip_id,
            crop,
            change_record: ClipChangeRecord::default(),
        }
    }
}

impl EditCommand for SetClipCrop {
    fn label(&self) -> String {
        format!("Crop clip {}", self.clip_id)
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let crop = self.crop;
        self.change_record
            .replace_clip(project, self.clip_id, |clip| {
                let mut new_version = clip.clone();
                new_version.transform.crop = crop;
                Ok(new_version)
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

/// Mirrors a clip's picture left to right, top to bottom, or back (decision
/// record 0098). Only the directions given change.
#[derive(Debug)]
pub struct SetClipFlip {
    clip_id: ClipId,
    horizontally: Option<bool>,
    vertically: Option<bool>,
    change_record: ClipChangeRecord,
}

impl SetClipFlip {
    /// Prepares a change of nothing yet: name the directions with
    /// [`Self::horizontally`] and [`Self::vertically`].
    pub fn new(clip_id: ClipId) -> Self {
        Self {
            clip_id,
            horizontally: None,
            vertically: None,
            change_record: ClipChangeRecord::default(),
        }
    }

    /// Mirrors the picture left to right (`true`) or not (`false`).
    pub fn horizontally(mut self, is_flipped: bool) -> Self {
        self.horizontally = Some(is_flipped);
        self
    }

    /// Mirrors the picture top to bottom (`true`) or not (`false`).
    pub fn vertically(mut self, is_flipped: bool) -> Self {
        self.vertically = Some(is_flipped);
        self
    }
}

impl EditCommand for SetClipFlip {
    fn label(&self) -> String {
        format!("Flip clip {}", self.clip_id)
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (horizontally, vertically) = (self.horizontally, self.vertically);
        self.change_record
            .replace_clip(project, self.clip_id, |clip| {
                let mut new_version = clip.clone();
                if let Some(is_flipped) = horizontally {
                    new_version.transform.is_flipped_horizontally = is_flipped;
                }
                if let Some(is_flipped) = vertically {
                    new_version.transform.is_flipped_vertically = is_flipped;
                }
                Ok(new_version)
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

/// Changes the words (and optionally the style) of a text clip.
#[derive(Debug)]
pub struct SetClipText {
    clip_id: ClipId,
    new_text: String,
    new_style: Option<TextStyle>,
    change_record: ClipChangeRecord,
}

impl SetClipText {
    /// Prepares new words, keeping the current style.
    pub fn new(clip_id: ClipId, new_text: impl Into<String>) -> Self {
        Self {
            clip_id,
            new_text: new_text.into(),
            new_style: None,
            change_record: ClipChangeRecord::default(),
        }
    }

    /// Also changes the style.
    pub fn with_style(mut self, new_style: TextStyle) -> Self {
        self.new_style = Some(new_style);
        self
    }
}

impl EditCommand for SetClipText {
    fn label(&self) -> String {
        format!("Edit the text of clip {}", self.clip_id)
    }

    fn apply(&mut self, project: &mut Project) -> Result<Vec<CreatedObject>, EditError> {
        let (new_text, new_style) = (self.new_text.clone(), self.new_style.clone());
        self.change_record
            .replace_clip(project, self.clip_id, |clip| {
                let mut new_version = clip.clone();
                let ClipContent::Text(text_content) = &mut new_version.content else {
                    return Err(EditError::NotATextClip { clip_id: clip.id });
                };
                text_content.text = new_text;
                if let Some(style) = new_style {
                    text_content.style = style;
                }
                Ok(new_version)
            })?;
        Ok(Vec::new())
    }

    fn revert(&mut self, project: &mut Project) -> Result<(), EditError> {
        let label = self.label();
        self.change_record.restore_previous_version(project, &label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::test_support::{apply_and_check_revert, apply_expecting_error};
    use crate::commands::{AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition};
    use crate::media_asset::test_samples::ten_second_video;
    use crate::project::ProjectSettings;
    use crate::speed_ramp::{SpeedInterpolation, SpeedRampPreset};
    use crate::timeline::TrackKind;

    fn seconds(value: u64) -> Timestamp {
        Timestamp::from_whole_seconds(value)
    }

    /// A project with one video track holding clip `0–6 s of the video` at 0 s
    /// and a text clip from 10 s to 14 s.
    struct Fixture {
        project: Project,
        track_id: TrackId,
        video_clip_id: ClipId,
        text_clip_id: ClipId,
    }

    fn fixture() -> Fixture {
        let project = Project::new(ProjectSettings::landscape_1080p());
        let (project, created) =
            apply_and_check_revert(&project, ImportMedia::new(ten_second_video()));
        let media_asset_id = created.first_media_asset_id().unwrap();
        let (project, created) = apply_and_check_revert(
            &project,
            AddTrack::new(TrackKind::Video, TrackPosition::Top),
        );
        let track_id = created.first_track_id().unwrap();
        let (project, created) = apply_and_check_revert(
            &project,
            AddClip::media(track_id, media_asset_id, seconds(0), seconds(6), seconds(0)),
        );
        let video_clip_id = created.first_clip_id().unwrap();
        let (project, created) = apply_and_check_revert(
            &project,
            AddClip::text(
                track_id,
                "Title",
                TimeSpan::from_whole_seconds(4),
                seconds(10),
            ),
        );
        let text_clip_id = created.first_clip_id().unwrap();
        Fixture {
            project,
            track_id,
            video_clip_id,
            text_clip_id,
        }
    }

    fn clip(project: &Project, clip_id: ClipId) -> &Clip {
        project.timeline().find_clip(clip_id).unwrap().1
    }

    #[test]
    fn adding_a_clip_to_a_missing_track_or_media_fails() {
        let fixture = fixture();
        let missing_track = AddClip::text(
            TrackId::from_raw(99),
            "x",
            TimeSpan::from_whole_seconds(1),
            seconds(0),
        );
        assert!(matches!(
            apply_expecting_error(&fixture.project, missing_track),
            EditError::TrackNotFound { .. }
        ));
        let missing_media = AddClip::media(
            fixture.track_id,
            MediaAssetId::from_raw(99),
            seconds(0),
            seconds(1),
            seconds(20),
        );
        assert!(matches!(
            apply_expecting_error(&fixture.project, missing_media),
            EditError::MediaAssetNotFound { .. }
        ));
    }

    #[test]
    fn removing_and_moving_clips_are_reversible() {
        let fixture = fixture();
        let (project, _) =
            apply_and_check_revert(&fixture.project, RemoveClip::new(fixture.video_clip_id));
        assert!(
            project
                .timeline()
                .find_clip(fixture.video_clip_id)
                .is_none()
        );

        let (project, _) = apply_and_check_revert(
            &fixture.project,
            MoveClip::along_track(fixture.text_clip_id, seconds(20)),
        );
        assert_eq!(
            clip(&project, fixture.text_clip_id).timeline_start,
            seconds(20)
        );
    }

    #[test]
    fn moving_a_clip_to_another_track_is_reversible() {
        let fixture = fixture();
        let (project, created) = apply_and_check_revert(
            &fixture.project,
            AddTrack::new(TrackKind::Video, TrackPosition::Top),
        );
        let second_track_id = created.first_track_id().unwrap();

        let (moved_project, _) = apply_and_check_revert(
            &project,
            MoveClip::to_track(fixture.text_clip_id, second_track_id, seconds(1)),
        );
        let (track, _) = moved_project
            .timeline()
            .find_clip(fixture.text_clip_id)
            .unwrap();
        assert_eq!(track.id, second_track_id);
    }

    #[test]
    fn trimming_and_splitting_are_reversible() {
        let fixture = fixture();
        let (trimmed_project, _) = apply_and_check_revert(
            &fixture.project,
            TrimClip::new(fixture.video_clip_id, ClipEdge::End, seconds(4)),
        );
        assert_eq!(
            clip(&trimmed_project, fixture.video_clip_id).timeline_end(),
            seconds(4)
        );

        let (split_project, created) = apply_and_check_revert(
            &fixture.project,
            SplitClip::new(fixture.video_clip_id, seconds(2)),
        );
        let second_part_id = created.first_clip_id().unwrap();
        assert_eq!(
            clip(&split_project, second_part_id).timeline_start,
            seconds(2)
        );
        assert_eq!(
            clip(&split_project, fixture.video_clip_id).timeline_end(),
            seconds(2)
        );
    }

    #[test]
    fn speed_property_crop_and_text_changes_are_reversible() {
        let fixture = fixture();
        let double_speed = PlaybackSpeed::from_fraction(2, 1).unwrap();
        let (project, _) = apply_and_check_revert(
            &fixture.project,
            SetClipSpeed::new(fixture.video_clip_id, double_speed),
        );
        assert_eq!(
            clip(&project, fixture.video_clip_id).timeline_end(),
            seconds(3)
        );

        let (project, _) = apply_and_check_revert(
            &fixture.project,
            SetClipPropertyValue::new(fixture.video_clip_id, AnimatableProperty::Opacity, 0.5),
        );
        assert_eq!(
            clip(&project, fixture.video_clip_id).opacity.constant_value,
            0.5
        );

        let crop = CropInsets {
            left_fraction: 0.1,
            ..CropInsets::default()
        };
        let (project, _) = apply_and_check_revert(
            &fixture.project,
            SetClipCrop::new(fixture.video_clip_id, crop),
        );
        assert_eq!(clip(&project, fixture.video_clip_id).transform.crop, crop);

        let (project, _) = apply_and_check_revert(
            &fixture.project,
            SetClipText::new(fixture.text_clip_id, "New title"),
        );
        let ClipContent::Text(text_content) = &clip(&project, fixture.text_clip_id).content else {
            panic!("expected a text clip");
        };
        assert_eq!(text_content.text, "New title");
    }

    #[test]
    fn clip_kind_specific_commands_refuse_the_wrong_kind() {
        let fixture = fixture();
        assert!(matches!(
            apply_expecting_error(
                &fixture.project,
                SetClipSpeed::new(fixture.text_clip_id, PlaybackSpeed::NORMAL)
            ),
            EditError::NotAMediaClip { .. }
        ));
        assert!(matches!(
            apply_expecting_error(
                &fixture.project,
                SetClipText::new(fixture.video_clip_id, "x")
            ),
            EditError::NotATextClip { .. }
        ));
    }

    #[test]
    fn a_title_takes_a_whole_new_look_and_gives_it_back_on_undo() {
        use crate::text_style::built_in_title_style_presets;

        let fixture = fixture();
        for preset in built_in_title_style_presets() {
            let ClipContent::Text(before) = &clip(&fixture.project, fixture.text_clip_id).content
            else {
                panic!("the fixture's text clip is a text");
            };
            let styled = preset.applied_to(&before.style);
            let (project, _) = apply_and_check_revert(
                &fixture.project,
                SetClipText::new(fixture.text_clip_id, "Styled").with_style(styled.clone()),
            );
            let ClipContent::Text(after) = &clip(&project, fixture.text_clip_id).content else {
                panic!("still a text");
            };
            assert_eq!(after.style, styled, "{}", preset.name);
            assert_eq!(after.text, "Styled");
        }
    }

    fn segment(project: &Project, clip_id: ClipId) -> &MediaSegment {
        match &clip(project, clip_id).content {
            ClipContent::Media(segment) => segment,
            other => panic!("expected a media clip, got {other:?}"),
        }
    }

    #[test]
    fn playing_backwards_keeps_the_place_and_mirrors_the_frames() {
        let fixture = fixture();
        let (project, _) = apply_and_check_revert(
            &fixture.project,
            SetClipDirection::new(fixture.video_clip_id, PlaybackDirection::Reversed),
        );
        let reversed = clip(&project, fixture.video_clip_id);
        assert_eq!(reversed.timeline_end(), seconds(6));
        // The first moment shows the tick before the range's end, the last
        // second shows the range's first second.
        assert_eq!(
            reversed.source_time_at(seconds(0)),
            Some(Timestamp::from_ticks(seconds(6).ticks() - 1))
        );
        assert_eq!(
            reversed.timeline_range_showing_source(seconds(0), seconds(1)),
            Some((seconds(5), seconds(6)))
        );
        let error = apply_expecting_error(
            &fixture.project,
            SetClipDirection::new(fixture.text_clip_id, PlaybackDirection::Reversed),
        );
        assert!(matches!(error, EditError::NotAMediaClip { .. }), "{error}");
    }

    #[test]
    fn a_still_image_neither_reverses_nor_ramps() {
        let fixture = fixture();
        let (project, created) = apply_and_check_revert(
            &fixture.project,
            ImportMedia::new(crate::media_asset::test_samples::logo_image()),
        );
        let image_id = created.first_media_asset_id().unwrap();
        let (project, created) = apply_and_check_revert(
            &project,
            AddClip::media(
                fixture.track_id,
                image_id,
                seconds(0),
                seconds(2),
                seconds(20),
            ),
        );
        let image_clip_id = created.first_clip_id().unwrap();
        let error = apply_expecting_error(
            &project,
            SetClipDirection::new(image_clip_id, PlaybackDirection::Reversed),
        );
        assert!(
            matches!(error, EditError::StillImageHasNoMotion { .. }),
            "{error}"
        );
        let error = apply_expecting_error(
            &project,
            SetClipSpeedRamp::new(image_clip_id, Some(SpeedRampPreset::Hero.shape())),
        );
        assert!(
            matches!(error, EditError::StillImageHasNoMotion { .. }),
            "{error}"
        );
    }

    #[test]
    fn a_speed_curve_sets_the_length_and_keeps_the_range() {
        let fixture = fixture();
        // From 1× to 3× linearly over the whole clip: mean speed 2, so the 6 s
        // of the file last 3 s.
        let shape = vec![
            SpeedShapePoint {
                position: 0.0,
                speed: PlaybackSpeed::NORMAL,
                interpolation_to_next: SpeedInterpolation::Linear,
            },
            SpeedShapePoint {
                position: 1.0,
                speed: PlaybackSpeed::from_fraction(3, 1).unwrap(),
                interpolation_to_next: SpeedInterpolation::Linear,
            },
        ];
        let (project, _) = apply_and_check_revert(
            &fixture.project,
            SetClipSpeedRamp::new(fixture.video_clip_id, Some(shape)),
        );
        let ramped = clip(&project, fixture.video_clip_id);
        assert_eq!(ramped.timeline_end(), seconds(3));
        assert_eq!(
            segment(&project, fixture.video_clip_id).source_span(),
            TimeSpan::from_whole_seconds(6)
        );
        // At 1 s, ∫₀¹ (1 + 2t/3) dt = 4/3 s of the file has played.
        assert_eq!(
            ramped.source_time_at(seconds(1)),
            Some(Timestamp::from_ticks(seconds(4).ticks() / 3))
        );

        // A constant speed removes the curve; removing it gives normal speed.
        let (constant, _) = apply_and_check_revert(
            &project,
            SetClipSpeed::new(
                fixture.video_clip_id,
                PlaybackSpeed::from_fraction(2, 1).unwrap(),
            ),
        );
        assert!(
            segment(&constant, fixture.video_clip_id)
                .speed_ramp
                .is_none()
        );
        assert_eq!(
            clip(&constant, fixture.video_clip_id).timeline_end(),
            seconds(3)
        );
        let (normal, _) =
            apply_and_check_revert(&project, SetClipSpeedRamp::new(fixture.video_clip_id, None));
        assert_eq!(
            clip(&normal, fixture.video_clip_id).timeline_end(),
            seconds(6)
        );
    }

    #[test]
    fn a_curve_making_the_clip_longer_than_the_room_left_is_refused() {
        let fixture = fixture();
        // At a constant 0.5×, the 6 s clip would last 12 s, over the title at 10 s.
        let slow = vec![SpeedShapePoint {
            position: 0.0,
            speed: PlaybackSpeed::from_fraction(1, 2).unwrap(),
            interpolation_to_next: SpeedInterpolation::Hold,
        }];
        let mut session = crate::history::EditSession::new(fixture.project.clone()).unwrap();
        let error = session
            .execute(SetClipSpeedRamp::new(fixture.video_clip_id, Some(slow)))
            .unwrap_err();
        assert!(
            matches!(error, EditError::WouldMakeProjectInvalid(_)),
            "{error}"
        );
        assert_eq!(session.project(), &fixture.project);
    }

    #[test]
    fn splitting_and_trimming_a_reversed_ramped_clip_keeps_every_frame_in_place() {
        let fixture = fixture();
        let (project, _) = apply_and_check_revert(
            &fixture.project,
            SetClipSpeedRamp::new(
                fixture.video_clip_id,
                Some(SpeedRampPreset::Montage.shape()),
            ),
        );
        let (project, _) = apply_and_check_revert(
            &project,
            SetClipDirection::new(fixture.video_clip_id, PlaybackDirection::Reversed),
        );
        let whole = clip(&project, fixture.video_clip_id).clone();
        let cut = Timestamp::from_ticks(whole.timeline_duration().ticks() / 3 + 12_345);
        let (split, created) =
            apply_and_check_revert(&project, SplitClip::new(fixture.video_clip_id, cut));
        let second_id = created.first_clip_id().unwrap();
        let (first, second) = (clip(&split, fixture.video_clip_id), clip(&split, second_id));
        assert_eq!(first.timeline_end(), cut);
        assert_eq!(second.timeline_start, cut);
        assert_eq!(second.timeline_end(), whole.timeline_end());
        let samples = (0..40).map(|index| {
            Timestamp::from_ticks(whole.timeline_duration().ticks() * index / 40 + 777)
        });
        for moment in samples {
            let part = if moment < cut { first } else { second };
            assert_eq!(
                part.source_time_at(moment),
                whole.source_time_at(moment),
                "{moment}"
            );
        }

        // Trimming the start removes what plays first: the end of the range.
        let trim_to = Timestamp::from_ticks(cut.ticks() / 2);
        let (trimmed, _) = apply_and_check_revert(
            &project,
            TrimClip::new(fixture.video_clip_id, ClipEdge::Start, trim_to),
        );
        let trimmed_clip = clip(&trimmed, fixture.video_clip_id);
        assert_eq!(
            trimmed_clip.source_time_at(trim_to),
            whole.source_time_at(trim_to)
        );
        assert_eq!(
            segment(&trimmed, fixture.video_clip_id).source_start,
            segment(&project, fixture.video_clip_id).source_start
        );
        // Extending it back shows the same frames again.
        let (extended, _) = apply_and_check_revert(
            &trimmed,
            TrimClip::new(fixture.video_clip_id, ClipEdge::Start, Timestamp::ZERO),
        );
        let extended_clip = clip(&extended, fixture.video_clip_id);
        for moment in [Timestamp::ZERO, trim_to, cut] {
            assert_eq!(
                extended_clip.source_time_at(moment),
                whole.source_time_at(moment),
                "{moment}"
            );
        }
    }

    #[test]
    fn a_change_of_speed_keeps_the_same_pictures_lent() {
        let fixture = fixture();
        let lent = |milliseconds| TimeSpan::from_milliseconds(milliseconds);
        let lent_after = |project: &Project| {
            let (_, clip) = project.require_clip(fixture.video_clip_id).unwrap();
            clip.lent_to_transition
        };
        let (project, _) = apply_and_check_revert(
            &fixture.project,
            crate::commands::SetLentPictures::new(fixture.video_clip_id, lent(600)),
        );
        let double_speed = PlaybackSpeed::from_fraction(2, 1).unwrap();
        let (faster, _) = apply_and_check_revert(
            &project,
            SetClipSpeed::new(fixture.video_clip_id, double_speed),
        );
        assert_eq!(lent_after(&faster), lent(300));
        let (backwards, _) = apply_and_check_revert(
            &project,
            SetClipDirection::new(fixture.video_clip_id, PlaybackDirection::Reversed),
        );
        assert_eq!(lent_after(&backwards), TimeSpan::ZERO);
    }
}
