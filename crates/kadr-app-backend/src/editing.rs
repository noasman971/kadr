//! What the interface can ask to change, and how each request becomes commands.
//!
//! One user gesture is one [`EditRequest`], applied as **one** undo step. The
//! rules a gesture follows ("add at the end of the first video track, creating it
//! if needed") live here, in Rust, where they are tested; the front end only
//! sends the gesture.
//!
//! Undo labels are **keys** (`addClip`, `importMedia`…) the front end translates;
//! steps made elsewhere (by Claude, in phase 7) keep the engine's English labels.

use kadr_core::commands::{
    AddClip, AddTrack, ChangeProjectSettings, CreatedObjectsExt, ImportMedia, InsertTimeInTrack,
    MoveClipInTrackOrder, TrackPosition,
};
use kadr_core::error::EditError;
use kadr_core::history::{EditSession, Transaction};
use kadr_core::ids::{ClipId, EffectId, MediaAssetId, TrackId};
use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
use kadr_core::project::{Project, ProjectSettings};
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_core::timeline::TrackKind;
use kadr_engine::export_presets::refit_clips_to_canvas;
use serde::{Deserialize, Serialize};

use crate::project_view::ProjectView;

mod arrangement;
mod beats;
mod blur_boxes;
mod blur_settings;
mod clip_operations;
mod clip_settings;
mod compositing;
mod copied_settings;
mod cut_transitions;
mod found_sounds;
mod keyframes;
mod later_clips;
mod overlays;
mod project_settings;
mod silences;
mod sound;
mod sound_effects;
mod stabilization_settings;
mod subtitles;
mod text_animations;
mod time_settings;
mod title_style_settings;
mod titles;
mod transitions;

pub use arrangement::TrimEdge;
pub use beats::{REMOVE_BEATS_UNDO_LABEL, remove_beats};
pub use blur_settings::{
    BlurChanges, BlurSettings, BlurShapeChoice, BlurStyleChoice, tracked_blur_of,
};
pub use clip_settings::{
    ClipValue, ClipValueChange, ColorChanges, CropChanges, LutChanges, TextAlignmentChoice,
    TextChanges,
};
pub use compositing::{
    BackgroundFillChanges, BackgroundFillKindChoice, BlendModeChoice, ChromaKeyChanges,
};
pub use copied_settings::CopiedSetting;
pub(crate) use cut_transitions::LongestTransitions;
pub use found_sounds::{FoundSoundLength, add_found_sound, start_still_in_video};
pub use keyframes::KeyframeCurve;
pub use project_settings::{FrameRateChoice, ProjectSettingsChanges};
pub use silences::TickRange;
pub use sound::SoundFadeChanges;
pub use sound_effects::{SoundEffectChanges, VoicePresetChoice};
pub use stabilization_settings::StabilizationChanges;
pub use subtitles::{
    BackdropChoice, CueChanges, NEW_CUE_DURATION, PlacementChoice, SUBTITLES_TRACK_NAME,
    SubtitleStyleChanges, import_subtitles,
};
#[cfg(feature = "speech")]
pub use subtitles::{TranscribedCue, add_transcribed_subtitles};
pub use text_animations::{
    NEW_TEXT_ANIMATION_DURATION, TextAnimationChanges, TextAnimationKindChoice, TextAnimationView,
    TextAnimationsView, TextLoopChanges, TextLoopKindChoice, TextLoopView,
    TextSlideDirectionChoice,
};
pub use time_settings::{
    DirectionChoice, SpeedCurveShape, SpeedCurveView, SpeedPointChanges, SpeedPointRequest,
    SpeedPointView, SpeedPresetChoice, source_time_map_of,
};
pub use title_style_settings::{
    APPLY_TITLE_STYLE_UNDO_LABEL, BackgroundChange, BackgroundView, GlowChange, GlowView,
    LetterCaseChoice, OutlineChange, OutlineView, ShadowChange, ShadowView,
    apply_title_style_preset,
};
pub use titles::{
    TITLE_DURATION, TITLES_TRACK_NAME, TextEffectChoice, TextTemplateChoice, TitleStyle,
};
pub use transitions::{
    EdgeChoice, NEW_TRANSITION_DURATION, TransitionChanges, TransitionDirectionChoice,
    TransitionKindChoice, TransitionScope, TransitionSource, TransitionView,
};

/// How long a still picture lasts when it is placed on the timeline.
pub const STILL_IMAGE_DURATION: TimeSpan = TimeSpan::from_whole_seconds(5);

/// Undo label of the step that placed the first video in an "Automatic" format
/// project. Undoing it makes the format automatic again; redoing it does not.
pub const ADD_FIRST_VIDEO_UNDO_LABEL: &str = "addFirstVideo";
/// Undo label of the other steps that place a media file.
const ADD_CLIP_UNDO_LABEL: &str = "addClip";
/// The undo label of adding several files at once.
const ADD_CLIPS_UNDO_LABEL: &str = "addClips";
/// The undo label of laying files over the main video.
const ADD_OVERLAY_UNDO_LABEL: &str = "addOverlay";

/// The smallest and largest canvas sides the engine accepts (see `kadr_core::validation`).
const MINIMUM_CANVAS_SIDE_IN_PIXELS: u32 = 16;
const MAXIMUM_CANVAS_SIDE_IN_PIXELS: u32 = 8192;
/// The fastest frame rate the engine accepts.
const MAXIMUM_FRAMES_PER_SECOND: f64 = 240.0;

/// A change asked by the interface.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum EditRequest {
    /// Places a media file at the end of the first track of its kind (videos and
    /// pictures on the first video track, sounds on the first audio track),
    /// creating the track if there is none.
    AddMediaAtEnd {
        /// The imported file to place.
        media_id: MediaAssetId,
    },
    /// Places a media file at `start_ticks` on a track, or on a new track of its
    /// kind added on top when `track_id` is `None` (a drop from the library).
    AddMediaAt {
        /// The imported file to place.
        media_id: MediaAssetId,
        /// The destination track, or `None` for a new one.
        track_id: Option<TrackId>,
        /// Where the clip starts on the timeline.
        start_ticks: u64,
    },
    /// Moves a clip to `start_ticks` on a track, or on a new track of its kind
    /// added on top when `track_id` is `None`.
    MoveClip {
        /// The clip to move.
        clip_id: ClipId,
        /// The destination track, or `None` for a new one.
        track_id: Option<TrackId>,
        /// Where the clip starts after the move.
        start_ticks: u64,
    },
    /// Moves a clip to place `new_place` (from 0, in time order) of its track,
    /// the clips between laid end to end and the subtitles following their
    /// clip: the phone's main track reordered by a long press and a drag
    /// (decision record 0141).
    MoveClipInTrackOrder {
        /// The clip to move.
        clip_id: ClipId,
        /// Its new place in the track's order.
        new_place: usize,
    },
    /// Moves one edge of a clip to `time_ticks` on the timeline.
    TrimClip {
        /// The clip to trim.
        clip_id: ClipId,
        /// The edge that moves.
        edge: TrimEdge,
        /// Where that edge goes.
        time_ticks: u64,
    },
    /// Trims one edge of a clip so it lasts `duration_ticks`, its start staying
    /// in place, and moves the later clips of its track by the difference
    /// (decision record 0047: the mobile editor's magnetic main track).
    RippleTrimClip {
        /// The clip to trim.
        clip_id: ClipId,
        /// The edge that is cut or uncovered: at the start, the clip begins
        /// later or earlier in its file.
        edge: TrimEdge,
        /// How long the clip lasts after the trim.
        duration_ticks: u64,
    },
    /// Cuts clips in two at `time_ticks`: the given clips, or every clip under
    /// that time when the list is empty.
    SplitClips {
        /// The clips to cut (empty: every clip under the time).
        clip_ids: Vec<ClipId>,
        /// Where to cut.
        time_ticks: u64,
    },
    /// Deletes clips. The gaps they leave stay, unless `close_gaps` (Shift+Delete):
    /// the later clips of their tracks then move earlier, and subtitle cues lose
    /// the same moments.
    RemoveClips {
        /// The clips to delete.
        clip_ids: Vec<ClipId>,
        /// Whether to close the gaps.
        #[serde(default)]
        close_gaps: bool,
    },
    /// Copies clips with everything they have, each on its track right after
    /// itself or at the first free place after it (Ctrl+D).
    DuplicateClips {
        /// The clips to copy.
        clip_ids: Vec<ClipId>,
    },
    /// Makes a clip show another media in its place, keeping its settings.
    ReplaceClipMedia {
        /// The clip.
        clip_id: ClipId,
        /// The media it shows instead.
        media_id: MediaAssetId,
    },
    /// Holds the picture a video clip shows at `time_ticks` for `duration_ticks`,
    /// pushing the rest of its track later.
    FreezeFrame {
        /// The video clip.
        clip_id: ClipId,
        /// The moment held, inside the clip or at its end (its last picture).
        time_ticks: u64,
        /// How long it is held.
        duration_ticks: u64,
    },
    /// Mirrors a clip's picture: the sides given change, the other keeps the
    /// value it has in the project when the request is applied.
    SetClipFlip {
        /// The clip.
        clip_id: ClipId,
        /// Left to right.
        horizontally: Option<bool>,
        /// Top to bottom.
        vertically: Option<bool>,
    },
    /// Turns a track's sound off or on.
    SetTrackMuted {
        /// The track.
        track_id: TrackId,
        /// `true` to mute.
        is_muted: bool,
    },
    /// Hides or shows a track's pictures.
    SetTrackHidden {
        /// The track.
        track_id: TrackId,
        /// `true` to hide.
        is_hidden: bool,
    },
    /// Mutes or unmutes every track that plays sound, in one step.
    SetAllTracksMuted {
        /// `true` to mute.
        is_muted: bool,
    },
    /// Changes how a clip's sound fades in and out: the fades given change,
    /// the other keeps the length it has in the project when the request is
    /// applied.
    SetSoundFades {
        /// The clip.
        clip_id: ClipId,
        /// The fades that change.
        changes: SoundFadeChanges,
    },
    /// Moves a video's sound to a sound clip on an audio track (a new track if
    /// none is free there) and silences the video.
    ExtractAudio {
        /// The video clip.
        clip_id: ClipId,
    },
    /// Removes an empty track.
    RemoveTrack {
        /// The track.
        track_id: TrackId,
    },
    /// Sets one value of a clip (inspector number fields and sliders). When the
    /// value is animated, sets its keyframe at `time_ticks` (the playhead),
    /// adding one there if needed.
    SetClipValue {
        /// The clip.
        clip_id: ClipId,
        /// Which value.
        value: ClipValue,
        /// The new value, in the value's own unit (multiplier, pixels, degrees).
        amount: f32,
        /// The playhead, on the timeline; used only when the value is animated.
        time_ticks: Option<u64>,
    },
    /// Sets several values of a clip as one undo step (a finger moving a
    /// title on the phone's preview changes both its positions, decision
    /// record 0150), each as `SetClipValue` does.
    SetClipValues {
        /// The clip.
        clip_id: ClipId,
        /// The values and their new amounts.
        changes: Vec<ClipValueChange>,
        /// The playhead, on the timeline; used only for animated values.
        time_ticks: Option<u64>,
    },
    /// Adds a keyframe at `time_ticks` (the playhead) holding the value the
    /// property has there. The first one turns the animation on.
    AddKeyframe {
        /// The clip.
        clip_id: ClipId,
        /// Which value.
        value: ClipValue,
        /// Where, on the timeline.
        time_ticks: u64,
    },
    /// Adds a keyframe of each of `values` at `time_ticks` (the playhead), each
    /// holding the value it has there, as one undo step (the phone's diamond,
    /// decision record 0144).
    AddKeyframes {
        /// The clip.
        clip_id: ClipId,
        /// Which values.
        values: Vec<ClipValue>,
        /// Where, on the timeline.
        time_ticks: u64,
    },
    /// Moves keyframes in time: those of `values` at `from_offset_ticks`, or every
    /// keyframe there when `values` is empty.
    MoveKeyframe {
        /// The clip.
        clip_id: ClipId,
        /// Which values (empty: all of those with a keyframe there).
        values: Vec<ClipValue>,
        /// Where the keyframes are, from the clip's start.
        from_offset_ticks: u64,
        /// Where they go, from the clip's start.
        to_offset_ticks: u64,
    },
    /// Changes the curve from a keyframe to the next one.
    SetKeyframeCurve {
        /// The clip.
        clip_id: ClipId,
        /// Which value.
        value: ClipValue,
        /// The keyframe, from the clip's start.
        offset_ticks: u64,
        /// The new curve.
        curve: KeyframeCurve,
    },
    /// Changes the curve from keyframes to the next ones: those of `values` at
    /// `offset_ticks`, or every keyframe there when `values` is empty, as one
    /// undo step (decision record 0144).
    SetKeyframesCurve {
        /// The clip.
        clip_id: ClipId,
        /// Which values (empty: all of those with a keyframe there).
        values: Vec<ClipValue>,
        /// The keyframes, from the clip's start.
        offset_ticks: u64,
        /// The new curve.
        curve: KeyframeCurve,
    },
    /// Removes keyframes: those of `values` at `offset_ticks`, or every keyframe
    /// there when `values` is empty. A value losing its last keyframe keeps its
    /// value.
    RemoveKeyframe {
        /// The clip.
        clip_id: ClipId,
        /// Which values (empty: all of those with a keyframe there).
        values: Vec<ClipValue>,
        /// The keyframes, from the clip's start.
        offset_ticks: u64,
    },
    /// Crops a clip's picture: the sides given change, the others keep the value
    /// they have in the project when the request is applied.
    SetClipCrop {
        /// The clip.
        clip_id: ClipId,
        /// The sides to change.
        changes: CropChanges,
    },
    /// Puts a clip's picture settings back to their defaults.
    ResetClipPicture {
        /// The clip.
        clip_id: ClipId,
    },
    /// Changes a clip's speed (its length changes with it).
    SetClipSpeed {
        /// The clip.
        clip_id: ClipId,
        /// Multiplier: 0.5 slower, 2 faster.
        speed: f64,
        /// The later clips of its track follow its end (a phone's magnetic
        /// main track, decision record 0142); they stay where they are by
        /// default, and a longer clip may then not run into the next one.
        #[serde(default)]
        moves_later_clips: bool,
    },
    /// Plays a clip backwards or forwards.
    SetClipDirection {
        /// The clip.
        clip_id: ClipId,
        /// Which way.
        direction: DirectionChoice,
    },
    /// Makes a clip's speed follow a ready-made curve or the points given, or
    /// removes its curve when neither is given (its length changes with it).
    SetClipSpeedCurve {
        /// The clip.
        clip_id: ClipId,
        /// A ready-made curve.
        #[serde(default)]
        preset: Option<SpeedPresetChoice>,
        /// The points of a curve, from 0 (the clip's start) to 1 (its end).
        #[serde(default)]
        points: Option<Vec<SpeedPointRequest>>,
        /// The later clips of its track follow its end, as with
        /// [`EditRequest::SetClipSpeed`].
        #[serde(default)]
        moves_later_clips: bool,
    },
    /// Changes one point of a clip's speed curve (its index in the project
    /// view): the settings given change, the others keep the value they have in
    /// the project when the request is applied.
    SetSpeedCurvePoint {
        /// The clip.
        clip_id: ClipId,
        /// The point, in the order the project view lists them.
        index: usize,
        /// What changes.
        changes: SpeedPointChanges,
    },
    /// Adds a point to a clip's speed curve, with the speed the clip has there
    /// (a clip at one speed gets a curve holding it).
    AddSpeedCurvePoint {
        /// The clip.
        clip_id: ClipId,
        /// Where, from 0 (the clip's start) to 1 (its end).
        position: f64,
    },
    /// Removes one point of a clip's speed curve (the last one removes it).
    RemoveSpeedCurvePoint {
        /// The clip.
        clip_id: ClipId,
        /// The point, in the order the project view lists them.
        index: usize,
    },
    /// Changes a clip's colour adjustment (added on the first change): the
    /// settings given change, the others keep the value they have in the project
    /// when the request is applied.
    SetClipColor {
        /// The clip.
        clip_id: ClipId,
        /// The settings to change.
        changes: ColorChanges,
    },
    /// Removes a clip's colour adjustment, sharpening and vignette. Its look (a
    /// colour LUT) stays: `RemoveClipLut` takes it away.
    ResetClipColor {
        /// The clip.
        clip_id: ClipId,
    },
    /// Sets how a clip's colours combine with what is below.
    SetClipBlendMode {
        /// The clip.
        clip_id: ClipId,
        /// The blend mode.
        blend_mode: BlendModeChoice,
    },
    /// Changes what fills the canvas behind a clip: the settings given change,
    /// the others keep the value they have in the project when the request is
    /// applied.
    SetClipBackgroundFill {
        /// The clip.
        clip_id: ClipId,
        /// The settings to change.
        changes: BackgroundFillChanges,
    },
    /// Changes a clip's chroma key (added when a key colour is given and it
    /// has none): the settings given change, the others keep the value they
    /// have in the project when the request is applied.
    SetClipChromaKey {
        /// The clip.
        clip_id: ClipId,
        /// The settings to change.
        changes: ChromaKeyChanges,
    },
    /// Removes a clip's chroma key.
    RemoveClipChromaKey {
        /// The clip.
        clip_id: ClipId,
    },
    /// Changes a clip's colour LUT: the settings given change, the others keep the
    /// value they have in the project when the request is applied. The front end
    /// only sends the strength: a file is chosen with `choose_clip_lut_file`.
    SetClipLut {
        /// The clip.
        clip_id: ClipId,
        /// The settings to change.
        changes: LutChanges,
    },
    /// Removes a clip's colour LUT.
    RemoveClipLut {
        /// The clip.
        clip_id: ClipId,
    },
    /// Gives the other clips of the clip's track that show a video or a picture its
    /// colours, its look or its background: the same as this clip, one undo step.
    CopySettingsToClips {
        /// The clip to be like.
        clip_id: ClipId,
        /// What is given.
        setting: CopiedSetting,
    },
    /// Changes a title's words or style: the settings given change, the others
    /// keep the value they have in the project when the request is applied.
    SetClipText {
        /// The title.
        clip_id: ClipId,
        /// The settings to change.
        changes: TextChanges,
    },
    /// Sets or changes how a title appears (`start`) or disappears (`end`): the
    /// settings given change, the others keep the value they have in the project
    /// when the request is applied (a fade of 0.8 s when there is none).
    SetTextAnimation {
        /// The title.
        clip_id: ClipId,
        /// Its start (entry) or its end (exit).
        edge: EdgeChoice,
        /// The settings that change.
        changes: TextAnimationChanges,
    },
    /// Removes how a title appears or disappears: it then does so at once.
    RemoveTextAnimation {
        /// The title.
        clip_id: ClipId,
        /// Its start (entry) or its end (exit).
        edge: EdgeChoice,
    },
    /// Sets or changes what a title does while it stays, again and again: the
    /// settings given change, the others keep the value they have in the project
    /// when the request is applied (a pulse at its own speed when there is
    /// none).
    SetTextLoop {
        /// The title.
        clip_id: ClipId,
        /// The settings that change.
        changes: TextLoopChanges,
    },
    /// Removes what a title does while it stays: it then stands still.
    RemoveTextLoop {
        /// The title.
        clip_id: ClipId,
    },
    /// Gives a title a text template: its look, size, animations and, unless
    /// the title was moved, its place. The words and the timing stay.
    ApplyTextTemplate {
        /// The title.
        clip_id: ClipId,
        /// The template's id.
        template_id: TextTemplateChoice,
    },
    /// Adds a title made from a text template at `start_ticks` on a *Titles*
    /// track.
    AddTextTemplate {
        /// Where it starts.
        start_ticks: u64,
        /// Its words.
        text: String,
        /// The template's id.
        template_id: TextTemplateChoice,
    },
    /// Gives a title one of Kadr's letterings; its words, size, place, timing
    /// and animations stay.
    ApplyTextEffect {
        /// The title.
        clip_id: ClipId,
        /// The lettering's id.
        effect_id: TextEffectChoice,
    },
    /// Adds a title in one of Kadr's letterings at `start_ticks` on a *Titles*
    /// track.
    AddTextEffect {
        /// Where it starts.
        start_ticks: u64,
        /// Its words.
        text: String,
        /// The lettering's id.
        effect_id: TextEffectChoice,
    },
    /// Adds a title at `start_ticks` on a *Titles* track.
    AddTitle {
        /// Where it starts.
        start_ticks: u64,
        /// Its words.
        text: String,
        /// One of the ready-made styles.
        style: TitleStyle,
    },
    /// Changes a subtitle cue's words or times: the ones given change, the
    /// others keep the value they have in the project when the request is applied.
    SetSubtitleCue {
        /// The cue.
        clip_id: ClipId,
        /// What changes.
        changes: CueChanges,
    },
    /// Adds a cue at `start_ticks` (two seconds long, less if the next cue
    /// starts sooner) on `track_id`, the top subtitle track, or a new one.
    AddSubtitleCue {
        /// Where it starts.
        start_ticks: u64,
        /// The subtitle track, or `None` for the top one.
        track_id: Option<TrackId>,
        /// Its words.
        text: String,
    },
    /// Merges a cue with the next cue of its track.
    MergeSubtitleWithNext {
        /// The first cue.
        clip_id: ClipId,
    },
    /// Changes some settings of a subtitle track's style: only the ones named.
    SetSubtitleStyle {
        /// The subtitle track.
        track_id: TrackId,
        /// The settings that change.
        changes: SubtitleStyleChanges,
    },
    /// Cuts parts out of a clip and closes the gaps (the silences the silence
    /// dialog found), moving the later clips of its track earlier.
    RemoveSilences {
        /// The clip.
        clip_id: ClipId,
        /// The parts to cut, on the timeline as the clip is now.
        cuts: Vec<TickRange>,
    },
    /// Changes the canvas size (the project inspector's format, an export preset
    /// of another shape). The format is no longer automatic afterwards.
    SetCanvasSize {
        /// New width in pixels (made even, within the engine's limits); the
        /// project's width when the request is applied if `None`.
        width: Option<u32>,
        /// New height in pixels (made even, within the engine's limits); the
        /// project's height when the request is applied if `None`.
        height: Option<u32>,
    },
    /// Changes the frame rate or the background colour: only the settings named.
    SetProjectSettings {
        /// The settings that change.
        changes: ProjectSettingsChanges,
    },
    /// Changes some of a tracked blur's settings (style, strength, mask colour,
    /// shape, margin): only the ones named.
    SetBlurSettings {
        /// The clip.
        clip_id: ClipId,
        /// The blur.
        effect_id: EffectId,
        /// The settings that change.
        changes: BlurChanges,
    },
    /// Turns a tracked blur off (kept, not drawn) or back on.
    SetBlurEnabled {
        /// The clip.
        clip_id: ClipId,
        /// The blur.
        effect_id: EffectId,
        /// `false` to turn it off.
        is_enabled: bool,
    },
    /// Removes a tracked blur.
    RemoveBlur {
        /// The clip.
        clip_id: ClipId,
        /// The blur.
        effect_id: EffectId,
    },
    /// Places a tracked blur's box by hand on the frame shown at `time_ticks`
    /// (decision record 0130), replacing a box already placed there.
    PlaceBlurBox {
        /// The clip.
        clip_id: ClipId,
        /// The blur.
        effect_id: EffectId,
        /// The moment on the timeline (the playhead).
        time_ticks: u64,
        /// The box, in the source video's pixels.
        region: crate::blur_overlay::SourceRegion,
    },
    /// Removes the box placed by hand on the frame shown at `time_ticks`.
    RemoveBlurBox {
        /// The clip.
        clip_id: ClipId,
        /// The blur.
        effect_id: EffectId,
        /// The moment on the timeline (the playhead).
        time_ticks: u64,
    },
    /// Turns a tracked blur off (`is_shown` false) or back on from the frame
    /// shown at `time_ticks`, up to where it already changes.
    SetBlurShownFrom {
        /// The clip.
        clip_id: ClipId,
        /// The blur.
        effect_id: EffectId,
        /// The moment on the timeline (the playhead).
        time_ticks: u64,
        /// `false` to hide nothing from there.
        is_shown: bool,
    },
    /// Turns a tracked blur off wherever the face was lost.
    RemoveBlurWhereLost {
        /// The clip.
        clip_id: ClipId,
        /// The blur.
        effect_id: EffectId,
    },
    /// Sets or changes the transition at one edge of a clip (at a cut, the
    /// cut's own): the settings given change, the others keep the value they
    /// have in the project when the request is applied (a half-second fade when
    /// there is none).
    SetEdgeTransition {
        /// The clip.
        clip_id: ClipId,
        /// Its start or its end.
        edge: EdgeChoice,
        /// The settings that change.
        changes: TransitionChanges,
    },
    /// Removes the transition at one edge of a clip (at a cut, the cut's).
    RemoveEdgeTransition {
        /// The clip.
        clip_id: ClipId,
        /// Its start or its end.
        edge: EdgeChoice,
    },
    /// Puts a transition at every cut of `scope`: one chosen in the interface,
    /// or the one at a clip edge as the project has it when the request is
    /// applied.
    ApplyTransitionToCuts {
        /// The transition.
        source: TransitionSource,
        /// Where it goes.
        scope: TransitionScope,
    },
    /// Removes every transition of `scope`.
    RemoveTransitions {
        /// The timeline, a track or clips.
        scope: TransitionScope,
    },
    /// Sets or changes the transition at one edge of a clip (at a cut, the
    /// cut's own) without ever holding a picture (decision record 0154): on the
    /// phone's main track, the clip before the cut ends earlier when its file
    /// has too few pictures left, and the later clips close up. The duration is
    /// shortened to `transitions.longestTransitionTicks` of the view.
    SetTransitionAtCut {
        /// The clip.
        clip_id: ClipId,
        /// Its start or its end.
        edge: EdgeChoice,
        /// The settings that change.
        changes: TransitionChanges,
    },
    /// Removes the transition at one edge of a clip (at a cut, the cut's), and
    /// gives back the pictures lent to it.
    RemoveTransitionAtCut {
        /// The clip.
        clip_id: ClipId,
        /// Its start or its end.
        edge: EdgeChoice,
    },
    /// Puts a transition at every cut of a track as `SetTransitionAtCut` does,
    /// each shortened to the longest one its clips allow.
    ApplyTransitionAtEveryCut {
        /// The track.
        track_id: TrackId,
        /// The transition.
        source: TransitionSource,
    },
    /// Removes the transitions at every cut of a track, and gives back the
    /// pictures lent to them.
    RemoveTransitionsAtEveryCut {
        /// The track.
        track_id: TrackId,
    },
    /// Changes how strongly a stabilisation smooths the camera's motion (the
    /// enlargement follows): only the settings named.
    SetStabilizationSettings {
        /// The clip.
        clip_id: ClipId,
        /// The stabilisation.
        effect_id: EffectId,
        /// The settings that change.
        changes: StabilizationChanges,
    },
    /// Turns a stabilisation off (kept, not drawn) or back on.
    SetStabilizationEnabled {
        /// The clip.
        clip_id: ClipId,
        /// The stabilisation.
        effect_id: EffectId,
        /// `false` to turn it off.
        is_enabled: bool,
    },
    /// Removes a stabilisation.
    RemoveStabilization {
        /// The clip.
        clip_id: ClipId,
        /// The stabilisation.
        effect_id: EffectId,
    },
    /// Adds a sound effect (equaliser, echo, reverb, pitch shift) to a clip, or
    /// changes the one it has of that kind: the settings given change, the
    /// others keep the value they have in the project when the request is
    /// applied.
    SetSoundEffect {
        /// The clip.
        clip_id: ClipId,
        /// The kind of effect and the settings that change.
        changes: SoundEffectChanges,
    },
    /// Turns a sound effect off (kept, not heard) or back on.
    SetSoundEffectEnabled {
        /// The clip.
        clip_id: ClipId,
        /// The effect.
        effect_id: EffectId,
        /// `false` to turn it off.
        is_enabled: bool,
    },
    /// Removes a sound effect.
    RemoveSoundEffect {
        /// The clip.
        clip_id: ClipId,
        /// The effect.
        effect_id: EffectId,
    },
    /// Replaces a clip's sound effects with a voice preset's, or removes them
    /// all (`None`).
    ApplyVoicePreset {
        /// The clip.
        clip_id: ClipId,
        /// The preset, or none.
        preset: Option<VoicePresetChoice>,
    },
    /// Chooses whether a clip's sound keeps its pitch at its speed.
    SetSpeedKeepsPitch {
        /// The clip.
        clip_id: ClipId,
        /// `false`: the pitch rises and falls with the speed, like a tape.
        keeps_pitch: bool,
    },
    /// Forgets a clip's beat markers (found by `detect_clip_beats`).
    RemoveBeats {
        /// The clip.
        clip_id: ClipId,
    },
    /// Ends a sound with the last picture of the video, with a fade-out of one
    /// second unless it has its own.
    FitSoundToVideo {
        /// The sound's clip.
        clip_id: ClipId,
    },
    /// Moves a clip of the main track over the others, half as big, and closes
    /// up the main track (decision record 0157).
    MoveClipToOverlay {
        /// The clip.
        clip_id: ClipId,
    },
    /// Puts an overlay into the main track, filling the picture again.
    MoveOverlayToMain {
        /// The overlay.
        clip_id: ClipId,
        /// The clip of the main track it goes before, or none for after the last.
        before_clip_id: Option<ClipId>,
    },
    /// Deletes an overlay, and its track when it leaves it empty.
    RemoveOverlay {
        /// The overlay.
        clip_id: ClipId,
    },
    /// Copies an overlay after itself, or with it where the main video ends.
    DuplicateOverlay {
        /// The overlay.
        clip_id: ClipId,
    },
    /// [`EditRequest::ResetClipPicture`] for an overlay, which goes back to half
    /// its size.
    ResetOverlayPicture {
        /// The overlay.
        clip_id: ClipId,
    },
    /// [`EditRequest::SetClipSpeed`] for an overlay, which goes to a lane above
    /// rather than run into the next one.
    SetOverlaySpeed {
        /// The overlay.
        clip_id: ClipId,
        /// Multiplier: 0.5 slower, 2 faster.
        speed: f64,
    },
    /// A ready-made speed curve for an overlay, or none, finding room the same way.
    SetOverlaySpeedCurve {
        /// The overlay.
        clip_id: ClipId,
        /// The curve; none for normal speed again.
        #[serde(default)]
        preset: Option<SpeedPresetChoice>,
    },
}

/// Where a media file goes on the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MediaPlacement {
    /// After the last clip of the first track of its kind (created if needed).
    AtEndOfFirstTrack,
    /// At `start_ticks` on a track, or on a new track of its kind added on top.
    At {
        /// The destination track, or `None` for a new one.
        track_id: Option<TrackId>,
        /// Where the clip starts on the timeline.
        start_ticks: u64,
    },
    /// Just before `clip_id` on its track (at the end of the first track of its
    /// kind when `None`, the bottom one for videos), the later clips and the
    /// subtitles moving later by its length: the phone's magnetic main track
    /// (decision record 0141).
    InsertedBefore {
        /// The clip it goes before, or `None` for after the last one.
        clip_id: Option<ClipId>,
    },
    /// Over the main video from `start_ticks`, at half its size, on a track under
    /// the titles: an overlay of the phone (decision record 0157).
    Overlay {
        /// Where the clip starts on the timeline.
        start_ticks: u64,
    },
}

/// Something the interface should tell the user after an edit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum EditNotice {
    /// The project took the format of the first video ("Automatic" format).
    FormatAdopted {
        /// The video it came from.
        media_name: String,
        /// New canvas width.
        width: u32,
        /// New canvas height.
        height: u32,
    },
    /// A transition was put at every cut of a selection.
    TransitionsApplied {
        /// How many cuts got it.
        cut_count: usize,
        /// At how many of them the clip before holds its last frame, having no
        /// pictures left past the cut.
        held_frame_cut_count: usize,
        /// How many cuts got none, their clips being too short.
        skipped_cut_count: usize,
    },
    /// Tracked blurs that a transition change (one set, made longer, or a
    /// neighbour removed) made show frames they never analysed: their box
    /// stays put there whatever the face does, a red stretch to check.
    BlurFramesNeverAnalysedShown {
        /// The blurs, each with its clip.
        blurs: Vec<BlurOfClip>,
    },
    /// An `.srt` file was imported.
    SubtitlesImported {
        /// How many cues it gave.
        cue_count: usize,
        /// What was changed to read it (in English, from the engine).
        warnings: Vec<String>,
    },
    /// A clip shows another media: what it lost, so the user can redo it.
    MediaReplaced {
        /// Effects removed: tracked blurs and stabilisations, measured on the
        /// old pictures.
        removed_effect_count: usize,
        /// The new media ended sooner: the clip got shorter.
        was_shortened: bool,
    },
    /// A clip moved over the main video took its subtitles away, though it is
    /// still heard.
    SubtitlesRemoved {
        /// How many cues went.
        cue_count: usize,
    },
    /// The other clips of a track became like one of them for a setting.
    SettingsCopied {
        /// What they were given.
        setting: CopiedSetting,
        /// How many there are besides that clip.
        clip_count: usize,
        /// How many of them were not like it already: with none, no step was
        /// recorded, and there is nothing to undo.
        changed_clip_count: usize,
    },
    /// Subtitles were made from the speech.
    SubtitlesTranscribed {
        /// How many cues were added (none when no speech was found).
        cue_count: usize,
        /// The language spoken.
        language: String,
    },
}

/// One tracked blur of a clip, named in a notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlurOfClip {
    /// The clip.
    pub clip_id: ClipId,
    /// The blur.
    pub effect_id: EffectId,
}

/// What an edit produced, besides the new project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditOutcome {
    /// Clips created by the edit (the interface selects them).
    pub created_clip_ids: Vec<ClipId>,
    /// Messages for the user.
    pub notices: Vec<EditNotice>,
}

/// The answer to an edit, as both apps send it to their front ends.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditResponse {
    /// The project after the edit.
    pub view: ProjectView,
    /// Created clips and messages for the user.
    pub outcome: EditOutcome,
}

/// Applies `request` as one undo step.
///
/// `adopts_first_video_format` is the "Automatic format" flag: when set, the first
/// video placed sets the project format, and the flag is cleared.
///
/// # Errors
///
/// The engine's refusal; the project is then unchanged.
pub fn apply_edit_request(
    session: &mut EditSession,
    adopts_first_video_format: &mut bool,
    request: &EditRequest,
) -> Result<EditOutcome, EditError> {
    match request {
        EditRequest::AddMediaAtEnd { media_id } => add_media(
            session,
            adopts_first_video_format,
            *media_id,
            MediaPlacement::AtEndOfFirstTrack,
        ),
        EditRequest::AddMediaAt {
            media_id,
            track_id,
            start_ticks,
        } => add_media(
            session,
            adopts_first_video_format,
            *media_id,
            MediaPlacement::At {
                track_id: *track_id,
                start_ticks: *start_ticks,
            },
        ),
        EditRequest::MoveClip {
            clip_id,
            track_id,
            start_ticks,
        } => arrangement::move_clip(
            session,
            *clip_id,
            *track_id,
            Timestamp::from_ticks(*start_ticks),
        ),
        EditRequest::MoveClipInTrackOrder { clip_id, new_place } => {
            session.transaction("moveClipInTrackOrder", |transaction| {
                transaction.execute(MoveClipInTrackOrder::new(*clip_id, *new_place))?;
                Ok(EditOutcome::default())
            })
        }
        EditRequest::TrimClip {
            clip_id,
            edge,
            time_ticks,
        } => arrangement::trim_clip(session, *clip_id, *edge, Timestamp::from_ticks(*time_ticks)),
        EditRequest::RippleTrimClip {
            clip_id,
            edge,
            duration_ticks,
        } => arrangement::ripple_trim_clip(
            session,
            *clip_id,
            *edge,
            TimeSpan::from_ticks(*duration_ticks),
        ),
        EditRequest::SplitClips {
            clip_ids,
            time_ticks,
        } => arrangement::split_clips(session, clip_ids, Timestamp::from_ticks(*time_ticks)),
        EditRequest::RemoveClips {
            clip_ids,
            close_gaps,
        } => clip_operations::remove_clips(session, clip_ids, *close_gaps),
        EditRequest::DuplicateClips { clip_ids } => {
            clip_operations::duplicate_clips(session, clip_ids)
        }
        EditRequest::ReplaceClipMedia { clip_id, media_id } => {
            clip_operations::replace_clip_media(session, *clip_id, *media_id)
        }
        EditRequest::FreezeFrame {
            clip_id,
            time_ticks,
            duration_ticks,
        } => clip_operations::freeze_frame(
            session,
            *clip_id,
            Timestamp::from_ticks(*time_ticks),
            TimeSpan::from_ticks(*duration_ticks),
        ),
        EditRequest::SetClipFlip {
            clip_id,
            horizontally,
            vertically,
        } => clip_operations::set_clip_flip(session, *clip_id, *horizontally, *vertically),
        EditRequest::SetTrackMuted { track_id, is_muted } => {
            arrangement::set_track_muted(session, *track_id, *is_muted)
        }
        EditRequest::SetTrackHidden {
            track_id,
            is_hidden,
        } => arrangement::set_track_hidden(session, *track_id, *is_hidden),
        EditRequest::SetAllTracksMuted { is_muted } => {
            sound::set_all_tracks_muted(session, *is_muted)
        }
        EditRequest::SetSoundFades { clip_id, changes } => {
            sound::set_sound_fades(session, *clip_id, *changes)
        }
        EditRequest::ExtractAudio { clip_id } => sound::extract_audio(session, *clip_id),
        EditRequest::RemoveTrack { track_id } => arrangement::remove_track(session, *track_id),
        EditRequest::SetClipValue {
            clip_id,
            value,
            amount,
            time_ticks,
        } => clip_settings::set_clip_value(
            session,
            *clip_id,
            *value,
            *amount,
            time_ticks.map(Timestamp::from_ticks),
        ),
        EditRequest::SetClipValues {
            clip_id,
            changes,
            time_ticks,
        } => clip_settings::set_clip_values(
            session,
            *clip_id,
            changes,
            time_ticks.map(Timestamp::from_ticks),
        ),
        EditRequest::AddKeyframe {
            clip_id,
            value,
            time_ticks,
        } => keyframes::add_keyframe(
            session,
            *clip_id,
            *value,
            Timestamp::from_ticks(*time_ticks),
        ),
        EditRequest::AddKeyframes {
            clip_id,
            values,
            time_ticks,
        } => keyframes::add_keyframes(
            session,
            *clip_id,
            values,
            Timestamp::from_ticks(*time_ticks),
        ),
        EditRequest::MoveKeyframe {
            clip_id,
            values,
            from_offset_ticks,
            to_offset_ticks,
        } => keyframes::move_keyframes(
            session,
            *clip_id,
            values,
            TimeSpan::from_ticks(*from_offset_ticks),
            TimeSpan::from_ticks(*to_offset_ticks),
        ),
        EditRequest::SetKeyframeCurve {
            clip_id,
            value,
            offset_ticks,
            curve,
        } => keyframes::set_keyframe_curve(
            session,
            *clip_id,
            *value,
            TimeSpan::from_ticks(*offset_ticks),
            *curve,
        ),
        EditRequest::SetKeyframesCurve {
            clip_id,
            values,
            offset_ticks,
            curve,
        } => keyframes::set_keyframes_curve(
            session,
            *clip_id,
            values,
            TimeSpan::from_ticks(*offset_ticks),
            *curve,
        ),
        EditRequest::RemoveKeyframe {
            clip_id,
            values,
            offset_ticks,
        } => keyframes::remove_keyframes(
            session,
            *clip_id,
            values,
            TimeSpan::from_ticks(*offset_ticks),
        ),
        EditRequest::SetClipCrop { clip_id, changes } => {
            clip_settings::set_clip_crop(session, *clip_id, *changes)
        }
        EditRequest::ResetClipPicture { clip_id } => {
            clip_settings::reset_clip_picture(session, *clip_id)
        }
        EditRequest::SetClipSpeed {
            clip_id,
            speed,
            moves_later_clips,
        } => clip_settings::set_clip_speed(session, *clip_id, *speed, *moves_later_clips),
        EditRequest::SetClipDirection { clip_id, direction } => {
            time_settings::set_clip_direction(session, *clip_id, *direction)
        }
        EditRequest::SetClipSpeedCurve {
            clip_id,
            preset,
            points,
            moves_later_clips,
        } => time_settings::set_clip_speed_curve(
            session,
            *clip_id,
            *preset,
            points.as_deref(),
            *moves_later_clips,
        ),
        EditRequest::SetSpeedCurvePoint {
            clip_id,
            index,
            changes,
        } => time_settings::set_speed_curve_point(session, *clip_id, *index, *changes),
        EditRequest::AddSpeedCurvePoint { clip_id, position } => {
            time_settings::add_speed_curve_point(session, *clip_id, *position)
        }
        EditRequest::RemoveSpeedCurvePoint { clip_id, index } => {
            time_settings::remove_speed_curve_point(session, *clip_id, *index)
        }
        EditRequest::SetClipColor { clip_id, changes } => {
            clip_settings::set_clip_color(session, *clip_id, *changes)
        }
        EditRequest::ResetClipColor { clip_id } => {
            clip_settings::reset_clip_color(session, *clip_id)
        }
        EditRequest::SetClipBlendMode {
            clip_id,
            blend_mode,
        } => compositing::set_clip_blend_mode(session, *clip_id, *blend_mode),
        EditRequest::SetClipBackgroundFill { clip_id, changes } => {
            compositing::set_clip_background_fill(session, *clip_id, changes)
        }
        EditRequest::SetClipChromaKey { clip_id, changes } => {
            compositing::set_clip_chroma_key(session, *clip_id, changes)
        }
        EditRequest::RemoveClipChromaKey { clip_id } => {
            compositing::remove_clip_chroma_key(session, *clip_id)
        }
        EditRequest::SetClipLut { clip_id, changes } => {
            clip_settings::set_clip_lut(session, *clip_id, changes)
        }
        EditRequest::RemoveClipLut { clip_id } => clip_settings::remove_clip_lut(session, *clip_id),
        EditRequest::CopySettingsToClips { clip_id, setting } => {
            copied_settings::copy_settings_to_clips(session, *clip_id, *setting)
        }
        EditRequest::SetClipText { clip_id, changes } => {
            clip_settings::set_clip_text(session, *clip_id, changes)
        }
        EditRequest::AddTitle {
            start_ticks,
            text,
            style,
        } => titles::add_title(session, Timestamp::from_ticks(*start_ticks), text, *style),
        EditRequest::RemoveSilences { clip_id, cuts } => {
            silences::remove_silences(session, *clip_id, cuts)
        }
        EditRequest::SetSubtitleCue { clip_id, changes } => {
            subtitles::set_subtitle_cue(session, *clip_id, changes)
        }
        EditRequest::AddSubtitleCue {
            start_ticks,
            track_id,
            text,
        } => subtitles::add_subtitle_cue(
            session,
            Timestamp::from_ticks(*start_ticks),
            *track_id,
            text,
        ),
        EditRequest::MergeSubtitleWithNext { clip_id } => {
            subtitles::merge_subtitle_with_next(session, *clip_id)
        }
        EditRequest::SetSubtitleStyle { track_id, changes } => {
            subtitles::set_subtitle_style(session, *track_id, changes)
        }
        EditRequest::SetCanvasSize { width, height } => {
            set_canvas_size(session, adopts_first_video_format, *width, *height)
        }
        EditRequest::SetProjectSettings { changes } => {
            project_settings::set_project_settings(session, adopts_first_video_format, changes)
        }
        EditRequest::SetTextAnimation {
            clip_id,
            edge,
            changes,
        } => text_animations::set_text_animation(session, *clip_id, *edge, *changes),
        EditRequest::RemoveTextAnimation { clip_id, edge } => {
            text_animations::remove_text_animation(session, *clip_id, *edge)
        }
        EditRequest::SetTextLoop { clip_id, changes } => {
            text_animations::set_text_loop(session, *clip_id, *changes)
        }
        EditRequest::RemoveTextLoop { clip_id } => {
            text_animations::remove_text_loop(session, *clip_id)
        }
        EditRequest::ApplyTextTemplate {
            clip_id,
            template_id,
        } => titles::give_text_template(session, *clip_id, *template_id),
        EditRequest::AddTextTemplate {
            start_ticks,
            text,
            template_id,
        } => titles::add_text_template(
            session,
            Timestamp::from_ticks(*start_ticks),
            text,
            *template_id,
        ),
        EditRequest::ApplyTextEffect { clip_id, effect_id } => {
            titles::give_text_effect(session, *clip_id, effect_id)
        }
        EditRequest::AddTextEffect {
            start_ticks,
            text,
            effect_id,
        } => titles::add_text_effect(
            session,
            Timestamp::from_ticks(*start_ticks),
            text,
            effect_id,
        ),
        EditRequest::SetBlurSettings {
            clip_id,
            effect_id,
            changes,
        } => blur_settings::set_blur_settings(session, *clip_id, *effect_id, changes),
        EditRequest::SetBlurEnabled {
            clip_id,
            effect_id,
            is_enabled,
        } => blur_settings::set_blur_enabled(session, *clip_id, *effect_id, *is_enabled),
        EditRequest::RemoveBlur { clip_id, effect_id } => {
            blur_settings::remove_blur(session, *clip_id, *effect_id)
        }
        EditRequest::PlaceBlurBox {
            clip_id,
            effect_id,
            time_ticks,
            region,
        } => blur_boxes::place_blur_box(
            session,
            *clip_id,
            *effect_id,
            Timestamp::from_ticks(*time_ticks),
            *region,
        ),
        EditRequest::RemoveBlurBox {
            clip_id,
            effect_id,
            time_ticks,
        } => blur_boxes::remove_blur_box(
            session,
            *clip_id,
            *effect_id,
            Timestamp::from_ticks(*time_ticks),
        ),
        EditRequest::SetBlurShownFrom {
            clip_id,
            effect_id,
            time_ticks,
            is_shown,
        } => blur_boxes::set_blur_shown_from(
            session,
            *clip_id,
            *effect_id,
            Timestamp::from_ticks(*time_ticks),
            *is_shown,
        ),
        EditRequest::RemoveBlurWhereLost { clip_id, effect_id } => {
            blur_boxes::remove_blur_where_lost(session, *clip_id, *effect_id)
        }
        EditRequest::SetEdgeTransition {
            clip_id,
            edge,
            changes,
        } => transitions::set_edge_transition(session, *clip_id, *edge, *changes),
        EditRequest::RemoveEdgeTransition { clip_id, edge } => {
            transitions::remove_edge_transition(session, *clip_id, *edge)
        }
        EditRequest::ApplyTransitionToCuts { source, scope } => {
            transitions::apply_transition_to_cuts(session, *source, scope)
        }
        EditRequest::RemoveTransitions { scope } => transitions::remove_transitions(session, scope),
        EditRequest::SetTransitionAtCut {
            clip_id,
            edge,
            changes,
        } => cut_transitions::set_transition_at_cut(session, *clip_id, *edge, *changes),
        EditRequest::RemoveTransitionAtCut { clip_id, edge } => {
            cut_transitions::remove_transition_at_cut(session, *clip_id, *edge)
        }
        EditRequest::ApplyTransitionAtEveryCut { track_id, source } => {
            cut_transitions::apply_transition_at_every_cut(session, *track_id, *source)
        }
        EditRequest::RemoveTransitionsAtEveryCut { track_id } => {
            cut_transitions::remove_transitions_at_every_cut(session, *track_id)
        }
        EditRequest::SetStabilizationSettings {
            clip_id,
            effect_id,
            changes,
        } => stabilization_settings::set_stabilization_settings(
            session, *clip_id, *effect_id, changes,
        ),
        EditRequest::SetStabilizationEnabled {
            clip_id,
            effect_id,
            is_enabled,
        } => stabilization_settings::set_stabilization_enabled(
            session,
            *clip_id,
            *effect_id,
            *is_enabled,
        ),
        EditRequest::RemoveStabilization { clip_id, effect_id } => {
            stabilization_settings::remove_stabilization(session, *clip_id, *effect_id)
        }
        EditRequest::SetSoundEffect { clip_id, changes } => {
            sound_effects::set_sound_effect(session, *clip_id, *changes)
        }
        EditRequest::SetSoundEffectEnabled {
            clip_id,
            effect_id,
            is_enabled,
        } => sound_effects::set_sound_effect_enabled(session, *clip_id, *effect_id, *is_enabled),
        EditRequest::RemoveSoundEffect { clip_id, effect_id } => {
            sound_effects::remove_sound_effect(session, *clip_id, *effect_id)
        }
        EditRequest::ApplyVoicePreset { clip_id, preset } => {
            sound_effects::apply_voice_preset(session, *clip_id, *preset)
        }
        EditRequest::SetSpeedKeepsPitch {
            clip_id,
            keeps_pitch,
        } => sound_effects::set_speed_keeps_pitch(session, *clip_id, *keeps_pitch),
        EditRequest::RemoveBeats { clip_id } => beats::remove_beats(session, *clip_id),
        EditRequest::FitSoundToVideo { clip_id } => {
            found_sounds::fit_sound_to_video(session, *clip_id)
        }
        EditRequest::MoveClipToOverlay { clip_id } => {
            overlays::move_clip_to_overlay(session, *clip_id)
        }
        EditRequest::MoveOverlayToMain {
            clip_id,
            before_clip_id,
        } => overlays::move_overlay_to_main(session, *clip_id, *before_clip_id),
        EditRequest::RemoveOverlay { clip_id } => overlays::remove_overlay(session, *clip_id),
        EditRequest::DuplicateOverlay { clip_id } => overlays::duplicate_overlay(session, *clip_id),
        EditRequest::ResetOverlayPicture { clip_id } => {
            overlays::reset_overlay_picture(session, *clip_id)
        }
        EditRequest::SetOverlaySpeed { clip_id, speed } => {
            overlays::set_overlay_speed(session, *clip_id, *speed)
        }
        EditRequest::SetOverlaySpeedCurve { clip_id, preset } => {
            overlays::set_overlay_speed_curve(session, *clip_id, *preset)
        }
    }
}

/// Imports already-probed files as one undo step and returns their identifiers,
/// in the same order. A file already in the project is not imported twice: its
/// existing identifier is returned.
///
/// # Errors
///
/// The engine's refusal; nothing is imported then.
pub fn import_media_files(
    session: &mut EditSession,
    descriptions: Vec<MediaAssetDescription>,
) -> Result<Vec<MediaAssetId>, EditError> {
    session.transaction("importMedia", |transaction| {
        let mut media_ids = Vec::new();
        for description in descriptions {
            let existing = transaction
                .project()
                .media_assets()
                .iter()
                .find(|media_asset| media_asset.description.file_path == description.file_path)
                .map(|media_asset| media_asset.id);
            let media_id = match existing {
                Some(media_id) => media_id,
                None => transaction
                    .execute(ImportMedia::new(description))?
                    .first_media_asset_id()
                    .ok_or_else(missing_created_object)?,
            };
            media_ids.push(media_id);
        }
        Ok(media_ids)
    })
}

/// Places a media file on the timeline as one undo step; the first video of an
/// "Automatic" project also sets the project format and refits what the
/// timeline already holds (titles, subtitle styles) to it.
fn add_media(
    session: &mut EditSession,
    adopts_first_video_format: &mut bool,
    media_id: MediaAssetId,
    placement: MediaPlacement,
) -> Result<EditOutcome, EditError> {
    let description = media_description(session.project(), media_id)?;
    let should_adopt_format = *adopts_first_video_format && description.kind == MediaKind::Video;
    let outcome = session.transaction(placing_undo_label(should_adopt_format), |transaction| {
        place_media(
            transaction,
            &description,
            media_id,
            should_adopt_format,
            placement,
        )
    })?;
    if should_adopt_format {
        *adopts_first_video_format = false;
    }
    Ok(outcome)
}

/// Imports an already-probed file (or finds it, when the project has it) and
/// places it, as **one** undo step: the phone's *Add* and *Music* tools, where
/// choosing a file and placing it are one gesture (decision record 0141).
///
/// # Errors
///
/// The engine's refusal (a clip running across the insertion point, a missing
/// track or clip); nothing is imported then.
pub fn import_and_place_media(
    session: &mut EditSession,
    adopts_first_video_format: &mut bool,
    description: MediaAssetDescription,
    placement: MediaPlacement,
) -> Result<EditOutcome, EditError> {
    import_and_place_media_files(
        session,
        adopts_first_video_format,
        vec![description],
        placement,
    )
}

/// Imports several already-probed files and places them one after the other, in
/// the order given, as **one** undo step: the phone's pickers let several files
/// be chosen at once (decision record 0146). The first goes where `placement`
/// says, each next one right after the one before it. The first video among
/// them sets the format of a project that waits for one, unless it goes over the
/// main video.
///
/// # Errors
///
/// The engine's refusal, as for one file; nothing is imported then.
pub fn import_and_place_media_files(
    session: &mut EditSession,
    adopts_first_video_format: &mut bool,
    descriptions: Vec<MediaAssetDescription>,
    placement: MediaPlacement,
) -> Result<EditOutcome, EditError> {
    let is_overlay = matches!(placement, MediaPlacement::Overlay { .. });
    let first_video = descriptions
        .iter()
        .position(|description| description.kind == MediaKind::Video)
        .filter(|_| *adopts_first_video_format && !is_overlay);
    let undo_label = match (first_video, descriptions.len()) {
        _ if is_overlay => ADD_OVERLAY_UNDO_LABEL,
        (Some(_), _) => ADD_FIRST_VIDEO_UNDO_LABEL,
        (None, 0 | 1) => ADD_CLIP_UNDO_LABEL,
        (None, _) => ADD_CLIPS_UNDO_LABEL,
    };
    let outcome = session.transaction(undo_label, |transaction| {
        let mut all = EditOutcome::default();
        let mut next_placement = placement;
        for (index, description) in descriptions.iter().enumerate() {
            let media_id = imported_media_id(transaction, description)?;
            let placed = place_media(
                transaction,
                description,
                media_id,
                first_video == Some(index),
                next_placement,
            )?;
            let last_clip_id = placed.created_clip_ids.first().copied();
            all.created_clip_ids.extend(placed.created_clip_ids);
            if let (Some(first), Some(last)) = (all.created_clip_ids.first(), last_clip_id) {
                next_placement =
                    placement_after(transaction.project(), next_placement, *first, last)?;
            }
            all.notices.extend(placed.notices);
        }
        Ok(all)
    })?;
    if first_video.is_some() {
        *adopts_first_video_format = false;
    }
    Ok(outcome)
}

/// The project's media for the file `description` names, imported if needed.
fn imported_media_id(
    transaction: &mut Transaction<'_>,
    description: &MediaAssetDescription,
) -> Result<MediaAssetId, EditError> {
    let existing = transaction
        .project()
        .media_assets()
        .iter()
        .find(|media_asset| media_asset.description.file_path == description.file_path)
        .map(|media_asset| media_asset.id);
    match existing {
        Some(media_id) => Ok(media_id),
        None => transaction
            .execute(ImportMedia::new(description.clone()))?
            .first_media_asset_id()
            .ok_or_else(missing_created_object),
    }
}

/// Where the file after the one just placed as `clip_id` goes, `first_clip_id`
/// being the first of the files placed together: right after it for a moment of
/// the timeline (on its track) or over the main video (`overlays::start_after`);
/// the other placements already say so (the end of the track, or before the same
/// clip).
fn placement_after(
    project: &Project,
    placement: MediaPlacement,
    first_clip_id: ClipId,
    clip_id: ClipId,
) -> Result<MediaPlacement, EditError> {
    match placement {
        MediaPlacement::At { .. } => {
            let (track, clip) = project.require_clip(clip_id)?;
            Ok(MediaPlacement::At {
                track_id: Some(track.id),
                start_ticks: clip.timeline_end().ticks(),
            })
        }
        MediaPlacement::Overlay { .. } => {
            let start = overlays::start_after(project, first_clip_id, clip_id)?;
            Ok(MediaPlacement::Overlay {
                start_ticks: start.ticks(),
            })
        }
        MediaPlacement::AtEndOfFirstTrack | MediaPlacement::InsertedBefore { .. } => Ok(placement),
    }
}

/// The undo label of placing a file: the first video names the format it sets.
fn placing_undo_label(adopts_format: bool) -> &'static str {
    if adopts_format {
        ADD_FIRST_VIDEO_UNDO_LABEL
    } else {
        ADD_CLIP_UNDO_LABEL
    }
}

/// Places the imported file `media_id` inside a transaction, after setting the
/// project's format from it when `adopts_format`.
fn place_media(
    transaction: &mut Transaction<'_>,
    description: &MediaAssetDescription,
    media_id: MediaAssetId,
    adopts_format: bool,
    placement: MediaPlacement,
) -> Result<EditOutcome, EditError> {
    let mut notices = Vec::new();
    if adopts_format
        && let Some(settings) = settings_adopted_from(transaction.project(), description)
    {
        let old_size = transaction.project().settings().canvas_size;
        transaction.execute(ChangeProjectSettings::new(settings))?;
        // Like any change of format: titles keep their place, and subtitles
        // imported before the video move clear of a vertical app's buttons.
        refit_clips_to_canvas(transaction, old_size, settings.canvas_size)?;
        notices.push(EditNotice::FormatAdopted {
            media_name: description.display_name.clone(),
            width: settings.canvas_size.width_in_pixels,
            height: settings.canvas_size.height_in_pixels,
        });
    }
    let track_kind = track_kind_for(description.kind);
    let length = description.duration.unwrap_or(STILL_IMAGE_DURATION);
    let (track_id, start) = match placement {
        MediaPlacement::AtEndOfFirstTrack => {
            let track_id = first_track_of_kind_or_new(transaction, track_kind)?;
            (track_id, track_end(transaction.project(), track_id))
        }
        MediaPlacement::At {
            track_id: Some(track_id),
            start_ticks,
        } => (track_id, Timestamp::from_ticks(start_ticks)),
        MediaPlacement::At {
            track_id: None,
            start_ticks,
        } => (
            new_track_on_top(transaction, track_kind)?,
            Timestamp::from_ticks(start_ticks),
        ),
        MediaPlacement::InsertedBefore { clip_id } => {
            let (track_id, at) = match clip_id {
                Some(clip_id) => {
                    let (track, clip) = transaction.project().require_clip(clip_id)?;
                    (track.id, clip.timeline_start)
                }
                None => {
                    let track_id = first_track_of_kind_or_new(transaction, track_kind)?;
                    (track_id, track_end(transaction.project(), track_id))
                }
            };
            transaction.execute(InsertTimeInTrack::new(track_id, at, length))?;
            (track_id, at)
        }
        MediaPlacement::Overlay { start_ticks } => {
            let start = Timestamp::from_ticks(start_ticks);
            let clip_id = overlays::place_overlay(transaction, media_id, start, length)?;
            return Ok(EditOutcome {
                created_clip_ids: vec![clip_id],
                notices,
            });
        }
    };
    let clip_id = transaction
        .execute(AddClip::media(
            track_id,
            media_id,
            Timestamp::ZERO,
            Timestamp::ZERO + length,
            start,
        ))?
        .first_clip_id()
        .ok_or_else(missing_created_object)?;
    Ok(EditOutcome {
        created_clip_ids: vec![clip_id],
        notices,
    })
}

/// The description of an imported file.
fn media_description(
    project: &Project,
    media_id: MediaAssetId,
) -> Result<MediaAssetDescription, EditError> {
    project
        .media_asset(media_id)
        .map(|media_asset| media_asset.description.clone())
        .ok_or_else(|| EditError::MediaAssetNotFound {
            media_asset_id: media_id,
            existing_media_asset_ids: project
                .media_assets()
                .iter()
                .map(|media_asset| media_asset.id)
                .collect(),
        })
}

/// Sounds go on audio tracks, everything else on video tracks.
pub fn track_kind_for(media_kind: MediaKind) -> TrackKind {
    if media_kind == MediaKind::Audio {
        TrackKind::Audio
    } else {
        TrackKind::Video
    }
}

/// The lowest track of `kind` (the main video track, or the first audio track),
/// created at the bottom of the stack if there is none.
fn first_track_of_kind_or_new(
    transaction: &mut Transaction<'_>,
    kind: TrackKind,
) -> Result<TrackId, EditError> {
    let existing = transaction
        .project()
        .timeline()
        .tracks()
        .iter()
        .find(|track| track.kind == kind)
        .map(|track| track.id);
    match existing {
        Some(track_id) => Ok(track_id),
        None => transaction
            .execute(AddTrack::new(kind, TrackPosition::Bottom))?
            .first_track_id()
            .ok_or_else(missing_created_object),
    }
}

/// Changes the canvas size as one undo step ("changeFormat"), refitting titles.
/// A side not given keeps its value.
fn set_canvas_size(
    session: &mut EditSession,
    adopts_first_video_format: &mut bool,
    width: Option<u32>,
    height: Option<u32>,
) -> Result<EditOutcome, EditError> {
    let mut settings = *session.project().settings();
    let old_size = settings.canvas_size;
    settings.canvas_size = PictureSize {
        width_in_pixels: usable_canvas_side(width.unwrap_or(old_size.width_in_pixels)),
        height_in_pixels: usable_canvas_side(height.unwrap_or(old_size.height_in_pixels)),
    };
    session.transaction("changeFormat", |transaction| {
        transaction.execute(ChangeProjectSettings::new(settings))?;
        // Titles keep their place on the picture; videos are fitted anyway.
        refit_clips_to_canvas(transaction, old_size, settings.canvas_size)?;
        Ok(EditOutcome::default())
    })?;
    *adopts_first_video_format = false;
    Ok(EditOutcome::default())
}

/// A new track of `kind` above all the others (a drop on the "new track" zone).
fn new_track_on_top(
    transaction: &mut Transaction<'_>,
    kind: TrackKind,
) -> Result<TrackId, EditError> {
    transaction
        .execute(AddTrack::new(kind, TrackPosition::Top))?
        .first_track_id()
        .ok_or_else(missing_created_object)
}

/// The kind of the track holding `clip_id` (a moved clip's new track has the same kind).
fn clip_track_kind(project: &Project, clip_id: ClipId) -> Result<TrackKind, EditError> {
    project
        .timeline()
        .find_clip(clip_id)
        .map(|(track, _)| track.kind)
        .ok_or_else(|| EditError::ClipNotFound {
            clip_id,
            existing_clip_ids: project
                .timeline()
                .all_clips()
                .map(|(_, clip)| clip.id)
                .collect(),
        })
}

/// Where the last clip of a track ends (the start of the timeline for an empty track).
fn track_end(project: &Project, track_id: TrackId) -> Timestamp {
    project
        .timeline()
        .track(track_id)
        .map_or(Timestamp::ZERO, |track| track.end())
}

/// The project settings matching a video: its picture size (made even and kept
/// within the engine's limits) and its frame rate. `None` when the video does not
/// say, or the format would not change.
fn settings_adopted_from(
    project: &Project,
    description: &MediaAssetDescription,
) -> Option<ProjectSettings> {
    let picture_size = description.picture_size?;
    let current = *project.settings();
    let frame_rate = description
        .frame_rate
        .filter(|frame_rate| frame_rate.as_frames_per_second() <= MAXIMUM_FRAMES_PER_SECOND)
        .unwrap_or(current.frame_rate);
    let adopted = ProjectSettings {
        canvas_size: PictureSize {
            width_in_pixels: usable_canvas_side(picture_size.width_in_pixels),
            height_in_pixels: usable_canvas_side(picture_size.height_in_pixels),
        },
        frame_rate,
        ..current
    };
    (adopted != current).then_some(adopted)
}

/// `side` rounded down to an even number (H.264 needs it) within the engine's limits.
fn usable_canvas_side(side: u32) -> u32 {
    let clamped = side.clamp(MINIMUM_CANVAS_SIDE_IN_PIXELS, MAXIMUM_CANVAS_SIDE_IN_PIXELS);
    clamped - clamped % 2
}

fn missing_created_object() -> EditError {
    EditError::InternalInconsistency {
        details: "a command did not report the object it created".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::clip::{AnimatableProperty, ClipContent, TextContent};
    use kadr_core::media_asset::AudioFormat;
    use kadr_core::time::FrameRate;
    use std::path::PathBuf;

    fn video(name: &str, width: u32, height: u32, seconds: u64) -> MediaAssetDescription {
        MediaAssetDescription {
            file_path: PathBuf::from(format!("C:/videos/{name}")),
            display_name: name.to_string(),
            kind: MediaKind::Video,
            duration: Some(TimeSpan::from_whole_seconds(seconds)),
            picture_size: Some(PictureSize {
                width_in_pixels: width,
                height_in_pixels: height,
            }),
            frame_rate: Some(FrameRate::FPS_25),
            audio_format: Some(AudioFormat {
                sample_rate_in_hertz: 48_000,
                channel_count: 2,
            }),
        }
    }

    fn sound(name: &str, seconds: u64) -> MediaAssetDescription {
        MediaAssetDescription {
            file_path: PathBuf::from(format!("C:/music/{name}")),
            display_name: name.to_string(),
            kind: MediaKind::Audio,
            duration: Some(TimeSpan::from_whole_seconds(seconds)),
            picture_size: None,
            frame_rate: None,
            audio_format: Some(AudioFormat {
                sample_rate_in_hertz: 44_100,
                channel_count: 2,
            }),
        }
    }

    fn picture(name: &str) -> MediaAssetDescription {
        MediaAssetDescription {
            file_path: PathBuf::from(format!("C:/pictures/{name}")),
            display_name: name.to_string(),
            kind: MediaKind::Image,
            duration: None,
            picture_size: Some(PictureSize {
                width_in_pixels: 4000,
                height_in_pixels: 3000,
            }),
            frame_rate: None,
            audio_format: None,
        }
    }

    fn session_with(descriptions: Vec<MediaAssetDescription>) -> (EditSession, Vec<MediaAssetId>) {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let media_ids = import_media_files(&mut session, descriptions).unwrap();
        (session, media_ids)
    }

    fn add_at_end(
        session: &mut EditSession,
        adopts: &mut bool,
        media_id: MediaAssetId,
    ) -> EditOutcome {
        apply_edit_request(session, adopts, &EditRequest::AddMediaAtEnd { media_id }).unwrap()
    }

    #[test]
    fn importing_twice_reuses_the_media_and_is_one_undo_step() {
        let (mut session, first_ids) =
            session_with(vec![video("a.mp4", 1920, 1080, 3), sound("b.mp3", 9)]);
        let second_ids = import_media_files(
            &mut session,
            vec![video("a.mp4", 1920, 1080, 3), picture("c.png")],
        )
        .unwrap();
        assert_eq!(second_ids[0], first_ids[0]);
        assert_eq!(session.project().media_assets().len(), 3);
        assert_eq!(session.next_undo_label(), Some("importMedia"));
        session.undo().unwrap();
        assert_eq!(session.project().media_assets().len(), 2);
    }

    #[test]
    fn media_go_end_to_end_on_the_first_track_of_their_kind() {
        let (mut session, ids) = session_with(vec![
            video("a.mp4", 1920, 1080, 3),
            sound("music.mp3", 9),
            picture("logo.png"),
        ]);
        let mut adopts = false;
        add_at_end(&mut session, &mut adopts, ids[0]);
        add_at_end(&mut session, &mut adopts, ids[1]);
        let outcome = add_at_end(&mut session, &mut adopts, ids[2]);

        let timeline = session.project().timeline();
        assert_eq!(timeline.tracks().len(), 2);
        let video_track = timeline
            .tracks()
            .iter()
            .find(|track| track.kind == TrackKind::Video)
            .unwrap();
        let clips = video_track.clips();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[1].timeline_start, Timestamp::from_whole_seconds(3));
        assert_eq!(clips[1].timeline_duration(), STILL_IMAGE_DURATION);
        assert_eq!(outcome.created_clip_ids, vec![clips[1].id]);
        assert_eq!(session.next_undo_label(), Some("addClip"));
    }

    #[test]
    fn the_first_video_sets_the_automatic_format_once_in_the_same_undo_step() {
        let (mut session, ids) = session_with(vec![
            picture("logo.png"),
            video("phone.mp4", 1081, 1921, 4),
            video("wide.mp4", 3840, 2160, 2),
        ]);
        let mut adopts = true;

        // A picture does not decide the format.
        assert!(
            add_at_end(&mut session, &mut adopts, ids[0])
                .notices
                .is_empty()
        );
        assert!(adopts);

        let outcome = add_at_end(&mut session, &mut adopts, ids[1]);
        assert_eq!(
            outcome.notices,
            vec![EditNotice::FormatAdopted {
                media_name: "phone.mp4".to_string(),
                width: 1080,
                height: 1920,
            }]
        );
        assert!(!adopts);
        assert_eq!(session.next_undo_label(), Some(ADD_FIRST_VIDEO_UNDO_LABEL));
        let settings = session.project().settings();
        assert_eq!(settings.canvas_size.width_in_pixels, 1080);
        assert_eq!(settings.frame_rate, FrameRate::FPS_25);

        // Later videos do not change it.
        assert!(
            add_at_end(&mut session, &mut adopts, ids[2])
                .notices
                .is_empty()
        );
        assert_eq!(
            session.project().settings().canvas_size.height_in_pixels,
            1920
        );

        // One undo removes the clip and restores the format.
        session.undo().unwrap();
        session.undo().unwrap();
        assert_eq!(
            session.project().settings(),
            &ProjectSettings::landscape_1080p()
        );
    }

    #[test]
    fn subtitles_imported_before_the_first_video_follow_the_format_it_sets() {
        use kadr_core::subtitle::{SubtitleStyle, TimedSubtitleCue};

        let (mut session, ids) = session_with(vec![video("phone.mp4", 2160, 3840, 4)]);
        let mut adopts = true;
        let cue = TimedSubtitleCue {
            start: Timestamp::ZERO,
            end: Timestamp::from_whole_seconds(1),
            text: "Hello".to_string(),
        };
        import_subtitles(&mut session, "interview", &[cue], Vec::new()).unwrap();
        let subtitle_style = |session: &EditSession| {
            session
                .project()
                .timeline()
                .subtitle_tracks()
                .next()
                .and_then(|track| track.subtitle_style.clone())
                .unwrap()
        };
        let landscape_style = subtitle_style(&session);
        assert_eq!(landscape_style.margin_in_pixels, 86.0);

        add_at_end(&mut session, &mut adopts, ids[0]);

        let vertical_default = SubtitleStyle::for_canvas(PictureSize {
            width_in_pixels: 2160,
            height_in_pixels: 3840,
        });
        let refitted = subtitle_style(&session);
        assert_eq!(refitted.margin_in_pixels, vertical_default.margin_in_pixels);
        assert_eq!(
            refitted.font_size_in_pixels,
            vertical_default.font_size_in_pixels
        );
        // The same undo step gives the landscape style back.
        session.undo().unwrap();
        assert_eq!(subtitle_style(&session), landscape_style);
    }

    #[test]
    fn an_unknown_media_is_refused_without_change() {
        let (mut session, _) = session_with(vec![]);
        let mut adopts = true;
        let error = apply_edit_request(
            &mut session,
            &mut adopts,
            &EditRequest::AddMediaAtEnd {
                media_id: MediaAssetId::from_raw(99),
            },
        )
        .unwrap_err();
        assert!(matches!(error, EditError::MediaAssetNotFound { .. }));
        assert!(adopts);
        assert!(session.project().timeline().tracks().is_empty());
    }

    #[test]
    fn requests_read_from_the_front_end_json() {
        let request: EditRequest =
            serde_json::from_str(r#"{ "type": "addMediaAtEnd", "mediaId": 7 }"#).unwrap();
        assert_eq!(
            request,
            EditRequest::AddMediaAtEnd {
                media_id: MediaAssetId::from_raw(7)
            }
        );
    }

    fn apply(session: &mut EditSession, request: EditRequest) -> Result<EditOutcome, EditError> {
        apply_edit_request(session, &mut false, &request)
    }

    fn seconds(whole_seconds: u64) -> u64 {
        Timestamp::from_whole_seconds(whole_seconds).ticks()
    }

    /// Two videos end to end on one track (0–3 s and 3–7 s) and a sound on another.
    fn arranged_session() -> (EditSession, Vec<ClipId>) {
        let (mut session, ids) = session_with(vec![
            video("a.mp4", 1920, 1080, 3),
            video("b.mp4", 1920, 1080, 4),
            sound("music.mp3", 9),
        ]);
        let clip_ids = ids
            .iter()
            .flat_map(|media_id| {
                apply(
                    &mut session,
                    EditRequest::AddMediaAtEnd {
                        media_id: *media_id,
                    },
                )
                .unwrap()
                .created_clip_ids
            })
            .collect();
        (session, clip_ids)
    }

    fn clip_start_and_end(session: &EditSession, clip_id: ClipId) -> (Timestamp, Timestamp) {
        let (_, clip) = session.project().timeline().find_clip(clip_id).unwrap();
        (clip.timeline_start, clip.timeline_end())
    }

    #[test]
    fn a_drop_goes_where_it_is_dropped_or_on_a_new_track_on_top() {
        let (mut session, clip_ids) = arranged_session();
        let video_track = session
            .project()
            .timeline()
            .find_clip(clip_ids[0])
            .unwrap()
            .0
            .id;
        let media_id = session.project().media_assets()[0].id;

        let dropped = apply(
            &mut session,
            EditRequest::AddMediaAt {
                media_id,
                track_id: Some(video_track),
                start_ticks: seconds(10),
            },
        )
        .unwrap();
        assert_eq!(
            clip_start_and_end(&session, dropped.created_clip_ids[0]).0,
            Timestamp::from_whole_seconds(10)
        );

        let on_new_track = apply(
            &mut session,
            EditRequest::AddMediaAt {
                media_id,
                track_id: None,
                start_ticks: seconds(1),
            },
        )
        .unwrap();
        let tracks = session.project().timeline().tracks();
        assert_eq!(tracks.len(), 3);
        let top_track = tracks.last().unwrap();
        assert_eq!(top_track.kind, TrackKind::Video);
        assert_eq!(top_track.clips()[0].id, on_new_track.created_clip_ids[0]);

        // One undo removes both the clip and the track it created.
        session.undo().unwrap();
        assert_eq!(session.project().timeline().tracks().len(), 2);
    }

    #[test]
    fn a_drop_over_another_clip_is_refused_and_changes_nothing() {
        let (mut session, clip_ids) = arranged_session();
        let video_track = session
            .project()
            .timeline()
            .find_clip(clip_ids[0])
            .unwrap()
            .0
            .id;
        let before = session.project().clone();
        let media_id = session.project().media_assets()[0].id;
        let refused = apply(
            &mut session,
            EditRequest::AddMediaAt {
                media_id,
                track_id: Some(video_track),
                start_ticks: seconds(2),
            },
        );
        assert!(refused.is_err());
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn clips_move_along_their_track_and_to_a_new_track() {
        let (mut session, clip_ids) = arranged_session();
        apply(
            &mut session,
            EditRequest::MoveClip {
                clip_id: clip_ids[1],
                track_id: None,
                start_ticks: seconds(20),
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("moveClip"));
        let (track, clip) = session.project().timeline().find_clip(clip_ids[1]).unwrap();
        assert_eq!(clip.timeline_start, Timestamp::from_whole_seconds(20));
        assert_eq!(
            track.id,
            session.project().timeline().tracks().last().unwrap().id
        );

        // Moving back over the first clip is refused.
        let first_track = session
            .project()
            .timeline()
            .find_clip(clip_ids[0])
            .unwrap()
            .0
            .id;
        let refused = apply(
            &mut session,
            EditRequest::MoveClip {
                clip_id: clip_ids[1],
                track_id: Some(first_track),
                start_ticks: seconds(1),
            },
        );
        assert!(refused.is_err());
    }

    #[test]
    fn trimming_moves_one_edge_and_stays_within_the_file() {
        let (mut session, clip_ids) = arranged_session();
        apply(
            &mut session,
            EditRequest::TrimClip {
                clip_id: clip_ids[1],
                edge: TrimEdge::End,
                time_ticks: seconds(5),
            },
        )
        .unwrap();
        assert_eq!(
            clip_start_and_end(&session, clip_ids[1]),
            (
                Timestamp::from_whole_seconds(3),
                Timestamp::from_whole_seconds(5)
            )
        );
        apply(
            &mut session,
            EditRequest::TrimClip {
                clip_id: clip_ids[1],
                edge: TrimEdge::Start,
                time_ticks: seconds(4),
            },
        )
        .unwrap();
        let (_, clip) = session.project().timeline().find_clip(clip_ids[1]).unwrap();
        assert_eq!(clip.timeline_start, Timestamp::from_whole_seconds(4));
        let ClipContent::Media(segment) = &clip.content else {
            panic!("a video clip shows a media segment");
        };
        assert_eq!(segment.source_start, Timestamp::from_whole_seconds(1));
        assert_eq!(session.next_undo_label(), Some("trimClip"));

        // The end cannot go past the end of the 4 s file.
        let too_far = apply(
            &mut session,
            EditRequest::TrimClip {
                clip_id: clip_ids[1],
                edge: TrimEdge::End,
                time_ticks: seconds(30),
            },
        );
        assert!(too_far.is_err());
    }

    #[test]
    fn a_ripple_trim_moves_the_rest_of_the_track_in_one_step() {
        let (mut session, clip_ids) = arranged_session();
        let outcome = apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "rippleTrimClip",
                "clipId": clip_ids[0].raw(),
                "edge": "start",
                "durationTicks": seconds(2),
            })),
        )
        .unwrap();
        assert!(outcome.created_clip_ids.is_empty());
        // The first clip starts a second later in its file, stays at 0 and lasts
        // 2 s; the second clip follows it at once.
        let (_, first) = session.project().timeline().find_clip(clip_ids[0]).unwrap();
        let ClipContent::Media(segment) = &first.content else {
            panic!("a video clip shows a media segment");
        };
        assert_eq!(segment.source_start, Timestamp::from_whole_seconds(1));
        assert_eq!(
            clip_start_and_end(&session, clip_ids[0]),
            (Timestamp::ZERO, Timestamp::from_whole_seconds(2))
        );
        assert_eq!(
            clip_start_and_end(&session, clip_ids[1]),
            (
                Timestamp::from_whole_seconds(2),
                Timestamp::from_whole_seconds(6)
            )
        );
        // The sound, on its own track, does not move.
        assert_eq!(
            clip_start_and_end(&session, clip_ids[2]),
            (Timestamp::ZERO, Timestamp::from_whole_seconds(9))
        );
        assert_eq!(session.next_undo_label(), Some("rippleTrimClip"));

        // The end cannot go past the end of the 3 s file.
        let too_long = apply(
            &mut session,
            EditRequest::RippleTrimClip {
                clip_id: clip_ids[0],
                edge: TrimEdge::End,
                duration_ticks: seconds(30),
            },
        );
        assert!(too_long.is_err());
        assert_eq!(
            clip_start_and_end(&session, clip_ids[1]),
            (
                Timestamp::from_whole_seconds(2),
                Timestamp::from_whole_seconds(6)
            )
        );
    }

    #[test]
    fn a_duplicate_goes_after_its_original_or_at_the_first_free_place() {
        let (mut session, clip_ids) = arranged_session();
        let outcome = apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "duplicateClips",
                "clipIds": [clip_ids[1].raw(), clip_ids[0].raw()],
            })),
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("duplicateClips"));
        // The first clip (0–3 s) is followed by the second one: its copy goes
        // after it (7–10 s), and the second one's copy after that (10–14 s).
        let ranges: Vec<_> = outcome
            .created_clip_ids
            .iter()
            .map(|clip_id| clip_start_and_end(&session, *clip_id))
            .collect();
        assert_eq!(
            ranges,
            vec![
                (
                    Timestamp::from_whole_seconds(7),
                    Timestamp::from_whole_seconds(10)
                ),
                (
                    Timestamp::from_whole_seconds(10),
                    Timestamp::from_whole_seconds(14)
                ),
            ]
        );
        session.undo().unwrap();
        assert_eq!(session.project().timeline().clip_ids().len(), 3);
    }

    #[test]
    fn a_freeze_frame_holds_a_picture_and_pushes_the_rest_of_the_track() {
        let (mut session, clip_ids) = arranged_session();
        let outcome = apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "freezeFrame",
                "clipId": clip_ids[0].raw(),
                "timeTicks": seconds(1),
                "durationTicks": seconds(2),
            })),
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("freezeFrame"));
        let [still_id] = outcome.created_clip_ids.as_slice() else {
            panic!("the freeze frame is selected: {outcome:?}");
        };
        assert_eq!(
            clip_start_and_end(&session, *still_id),
            (
                Timestamp::from_whole_seconds(1),
                Timestamp::from_whole_seconds(3)
            )
        );
        // The second video moved 2 s later; the sound on its own track did not.
        assert_eq!(
            clip_start_and_end(&session, clip_ids[1]).0,
            Timestamp::from_whole_seconds(5)
        );
        assert_eq!(clip_start_and_end(&session, clip_ids[2]).0, Timestamp::ZERO);
        let view = crate::project_view::build_project_view(
            session.project(),
            &crate::project_view::ViewContext {
                opening_identity: 1,
                revision: 1,
                file_path: std::path::Path::new("C:/projects/frozen.kadr"),
                save_failure: None,
                adopts_first_video_format: false,
                undo_label: None,
                redo_label: None,
                files: &crate::known_files::KnownFiles::default(),
            },
        );
        let still = view
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .find(|clip| clip.id == *still_id)
            .unwrap();
        assert_eq!(still.kind, crate::project_view::ClipKindView::FreezeFrame);
        assert!(!still.has_sound);
    }

    #[test]
    fn replacing_a_clip_media_says_what_it_lost() {
        let (mut session, clip_ids) = arranged_session();
        let first_video = session.project().media_assets()[0].id;
        // The 4 s clip of b.mp4 shows the 3 s a.mp4 instead: it gets shorter.
        let outcome = apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "replaceClipMedia",
                "clipId": clip_ids[1].raw(),
                "mediaId": first_video.raw(),
            })),
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("replaceClipMedia"));
        assert_eq!(
            outcome.notices,
            vec![EditNotice::MediaReplaced {
                removed_effect_count: 0,
                was_shortened: true,
            }]
        );
        assert_eq!(
            clip_start_and_end(&session, clip_ids[1]),
            (
                Timestamp::from_whole_seconds(3),
                Timestamp::from_whole_seconds(6)
            )
        );
        // A video track takes no sound file.
        let music = session.project().media_assets()[2].id;
        assert!(
            apply(
                &mut session,
                EditRequest::ReplaceClipMedia {
                    clip_id: clip_ids[0],
                    media_id: music,
                },
            )
            .is_err()
        );
    }

    #[test]
    fn a_flip_changes_only_the_side_given_and_reset_undoes_it() {
        let (mut session, clip_ids) = arranged_session();
        let flipped = |session: &EditSession| {
            let (_, clip) = session.project().timeline().find_clip(clip_ids[0]).unwrap();
            (
                clip.transform.is_flipped_horizontally,
                clip.transform.is_flipped_vertically,
            )
        };
        apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "setClipFlip",
                "clipId": clip_ids[0].raw(),
                "horizontally": true,
            })),
        )
        .unwrap();
        apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "setClipFlip",
                "clipId": clip_ids[0].raw(),
                "vertically": true,
            })),
        )
        .unwrap();
        assert_eq!(flipped(&session), (true, true));
        assert_eq!(session.next_undo_label(), Some("flipClip"));
        apply(
            &mut session,
            EditRequest::ResetClipPicture {
                clip_id: clip_ids[0],
            },
        )
        .unwrap();
        assert_eq!(flipped(&session), (false, false));
    }

    #[test]
    fn shift_delete_closes_the_gap_in_one_step() {
        let (mut session, clip_ids) = arranged_session();
        apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "removeClips",
                "clipIds": [clip_ids[0].raw()],
                "closeGaps": true,
            })),
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("removeClipsAndCloseGaps"));
        assert_eq!(
            clip_start_and_end(&session, clip_ids[1]),
            (Timestamp::ZERO, Timestamp::from_whole_seconds(4))
        );
        // Without closeGaps, the gap stays.
        session.undo().unwrap();
        apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "removeClips",
                "clipIds": [clip_ids[0].raw()],
            })),
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("removeClips"));
        assert_eq!(
            clip_start_and_end(&session, clip_ids[1]).0,
            Timestamp::from_whole_seconds(3)
        );
    }

    #[test]
    fn removing_silences_closes_the_clip_up_in_one_step_and_keeps_its_id() {
        let (mut session, clip_ids) = arranged_session();
        let request: EditRequest = serde_json::from_value(serde_json::json!({
            "type": "removeSilences",
            "clipId": clip_ids[0].raw(),
            "cuts": [
                { "startTicks": seconds(1), "endTicks": seconds(2) },
            ],
        }))
        .unwrap();

        let outcome = apply(&mut session, request).unwrap();

        assert!(outcome.created_clip_ids.is_empty(), "the selection stays");
        assert_eq!(session.next_undo_label(), Some("removeSilences"));
        assert_eq!(
            clip_start_and_end(&session, clip_ids[0]),
            (Timestamp::ZERO, Timestamp::from_whole_seconds(1))
        );
        assert_eq!(
            clip_start_and_end(&session, clip_ids[1]).0,
            Timestamp::from_whole_seconds(2),
            "the next video of the track moved 1 s earlier"
        );
        assert_eq!(
            clip_start_and_end(&session, clip_ids[2]).0,
            Timestamp::ZERO,
            "the sound on its own track did not move"
        );

        let empty_cut = EditRequest::RemoveSilences {
            clip_id: clip_ids[1],
            cuts: vec![TickRange {
                start_ticks: seconds(3),
                end_ticks: seconds(3),
            }],
        };
        assert!(apply(&mut session, empty_cut).is_err());
        session.undo().unwrap();
        assert_eq!(
            clip_start_and_end(&session, clip_ids[1]).0,
            Timestamp::from_whole_seconds(3)
        );
    }

    #[test]
    fn splitting_cuts_the_chosen_clips_or_every_clip_under_the_time() {
        let (mut session, clip_ids) = arranged_session();

        // Nothing given: every clip under 2 s (the first video and the sound).
        let outcome = apply(
            &mut session,
            EditRequest::SplitClips {
                clip_ids: vec![],
                time_ticks: seconds(2),
            },
        )
        .unwrap();
        assert_eq!(outcome.created_clip_ids.len(), 2);
        assert_eq!(session.next_undo_label(), Some("splitClip"));
        assert_eq!(session.project().timeline().all_clips().count(), 5);

        // Only the chosen clip, and a time on its edge cuts nothing.
        let outcome = apply(
            &mut session,
            EditRequest::SplitClips {
                clip_ids: vec![clip_ids[1]],
                time_ticks: seconds(5),
            },
        )
        .unwrap();
        assert_eq!(outcome.created_clip_ids.len(), 1);
        let on_an_edge = apply(
            &mut session,
            EditRequest::SplitClips {
                clip_ids: vec![clip_ids[1]],
                time_ticks: seconds(3),
            },
        )
        .unwrap();
        assert!(on_an_edge.created_clip_ids.is_empty());
        assert_eq!(session.project().timeline().all_clips().count(), 6);

        // One undo puts the first cut's two clips back together.
        session.undo().unwrap();
        session.undo().unwrap();
        assert_eq!(session.project().timeline().all_clips().count(), 3);
    }

    #[test]
    fn deleting_clips_is_one_undo_step_and_leaves_the_gap() {
        let (mut session, clip_ids) = arranged_session();
        apply(
            &mut session,
            EditRequest::RemoveClips {
                clip_ids: vec![clip_ids[0], clip_ids[2]],
                close_gaps: false,
            },
        )
        .unwrap();
        assert_eq!(session.project().timeline().all_clips().count(), 1);
        assert_eq!(
            clip_start_and_end(&session, clip_ids[1]).0,
            Timestamp::from_whole_seconds(3)
        );
        assert_eq!(session.next_undo_label(), Some("removeClips"));
        session.undo().unwrap();
        assert_eq!(session.project().timeline().all_clips().count(), 3);
    }

    #[test]
    fn tracks_can_be_muted_hidden_and_removed() {
        let (mut session, clip_ids) = arranged_session();
        let video_track = session
            .project()
            .timeline()
            .find_clip(clip_ids[0])
            .unwrap()
            .0
            .id;
        apply(
            &mut session,
            EditRequest::SetTrackMuted {
                track_id: video_track,
                is_muted: true,
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("muteTrack"));
        apply(
            &mut session,
            EditRequest::SetTrackHidden {
                track_id: video_track,
                is_hidden: true,
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("hideTrack"));
        let track = session.project().timeline().track(video_track).unwrap();
        assert!(track.is_muted && track.is_hidden);

        // The interface offers removal on empty tracks only; the engine takes the
        // clips along, in one step that undo brings back.
        apply(
            &mut session,
            EditRequest::RemoveTrack {
                track_id: video_track,
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("removeTrack"));
        assert_eq!(session.project().timeline().tracks().len(), 1);
        session.undo().unwrap();
        assert_eq!(session.project().timeline().all_clips().count(), 3);
    }

    #[test]
    fn sound_fades_extraction_and_mute_all_are_one_step_each() {
        let (mut session, clip_ids) = arranged_session();
        let (first_video, music) = (clip_ids[0], clip_ids[2]);
        let fades = |session: &EditSession, clip_id| clip_of(session, clip_id).sound_fades;

        apply(
            &mut session,
            EditRequest::SetSoundFades {
                clip_id: music,
                changes: SoundFadeChanges {
                    fade_in_ticks: Some(seconds(1)),
                    fade_out_ticks: None,
                },
            },
        )
        .unwrap();
        apply(
            &mut session,
            EditRequest::SetSoundFades {
                clip_id: music,
                changes: SoundFadeChanges {
                    fade_in_ticks: None,
                    fade_out_ticks: Some(seconds(2)),
                },
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("setSoundFades"));
        assert_eq!(fades(&session, music).fade_in.ticks(), seconds(1));
        assert_eq!(fades(&session, music).fade_out.ticks(), seconds(2));
        let undo_count = session.undo_history_labels().len();
        // The same fades again change nothing and add no step.
        apply(
            &mut session,
            EditRequest::SetSoundFades {
                clip_id: music,
                changes: SoundFadeChanges {
                    fade_in_ticks: Some(seconds(1)),
                    fade_out_ticks: None,
                },
            },
        )
        .unwrap();
        assert_eq!(session.undo_history_labels().len(), undo_count);

        let outcome = apply(
            &mut session,
            EditRequest::ExtractAudio {
                clip_id: first_video,
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("extractAudio"));
        let sound_clip = outcome.created_clip_ids[0];
        let (sound_track, extracted) = session.project().require_clip(sound_clip).unwrap();
        assert_eq!(sound_track.kind, TrackKind::Audio);
        assert_eq!(
            (extracted.timeline_start, extracted.timeline_end()),
            clip_start_and_end(&session, first_video)
        );
        assert_eq!(
            clip_of(&session, first_video)
                .volume_multiplier
                .constant_value,
            0.0
        );
        assert!(
            apply(
                &mut session,
                EditRequest::ExtractAudio {
                    clip_id: first_video
                }
            )
            .is_err()
        );

        apply(
            &mut session,
            EditRequest::SetAllTracksMuted { is_muted: true },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("muteAllTracks"));
        // The video track and both audio tracks.
        let muted_count = |session: &EditSession| {
            session
                .project()
                .timeline()
                .tracks()
                .iter()
                .filter(|track| track.is_muted)
                .count()
        };
        assert_eq!(muted_count(&session), 3);
        let undo_count = session.undo_history_labels().len();
        apply(
            &mut session,
            EditRequest::SetAllTracksMuted { is_muted: true },
        )
        .unwrap();
        assert_eq!(session.undo_history_labels().len(), undo_count);
        session.undo().unwrap();
        assert_eq!(muted_count(&session), 0);
        session.undo().unwrap();
        assert!(session.project().require_clip(sound_clip).is_err());
        assert_eq!(
            clip_of(&session, first_video)
                .volume_multiplier
                .constant_value,
            1.0
        );
    }

    #[test]
    fn the_canvas_size_changes_in_one_undo_step_and_stops_being_automatic() {
        let (mut session, _) = arranged_session();
        let mut adopts = true;
        apply_edit_request(
            &mut session,
            &mut adopts,
            &EditRequest::SetCanvasSize {
                width: Some(1080),
                height: Some(1921),
            },
        )
        .unwrap();
        let canvas_size = session.project().settings().canvas_size;
        assert_eq!(
            (canvas_size.width_in_pixels, canvas_size.height_in_pixels),
            (1080, 1920)
        );
        assert!(!adopts);
        assert_eq!(session.next_undo_label(), Some("changeFormat"));
        session.undo().unwrap();
        assert_eq!(
            session.project().settings(),
            &ProjectSettings::landscape_1080p()
        );
    }

    #[test]
    fn a_custom_side_changes_alone_and_keeps_the_other_as_the_project_has_it() {
        let (mut session, _) = arranged_session();
        let mut adopts = false;
        let width_only: EditRequest =
            serde_json::from_str(r#"{ "type": "setCanvasSize", "width": 1001 }"#).unwrap();
        apply_edit_request(&mut session, &mut adopts, &width_only).unwrap();
        let canvas_size = session.project().settings().canvas_size;
        // Made even; the height is the project's.
        assert_eq!(
            (canvas_size.width_in_pixels, canvas_size.height_in_pixels),
            (1000, 1080)
        );
        let height_only: EditRequest =
            serde_json::from_str(r#"{ "type": "setCanvasSize", "height": 700 }"#).unwrap();
        apply_edit_request(&mut session, &mut adopts, &height_only).unwrap();
        let canvas_size = session.project().settings().canvas_size;
        assert_eq!(
            (canvas_size.width_in_pixels, canvas_size.height_in_pixels),
            (1000, 700)
        );
    }

    fn clip_of(session: &EditSession, clip_id: ClipId) -> kadr_core::clip::Clip {
        session
            .project()
            .timeline()
            .find_clip(clip_id)
            .unwrap()
            .1
            .clone()
    }

    #[test]
    fn inspector_values_change_one_step_at_a_time_and_reset() {
        let (mut session, clip_ids) = arranged_session();
        let clip_id = clip_ids[0];
        for (value, amount) in [
            (ClipValue::Opacity, 0.5),
            (ClipValue::Scale, 1.5),
            (ClipValue::PositionX, -120.0),
        ] {
            apply(
                &mut session,
                EditRequest::SetClipValue {
                    clip_id,
                    value,
                    amount,
                    time_ticks: None,
                },
            )
            .unwrap();
        }
        assert_eq!(session.next_undo_label(), Some("changePosition"));
        let clip = clip_of(&session, clip_id);
        assert!(
            (clip
                .animated_property(AnimatableProperty::Opacity)
                .constant_value
                - 0.5)
                .abs()
                < 0.001
        );
        apply(
            &mut session,
            EditRequest::SetClipCrop {
                clip_id,
                changes: CropChanges {
                    left: Some(0.1),
                    right: Some(0.1),
                    ..CropChanges::default()
                },
            },
        )
        .unwrap();
        apply(&mut session, EditRequest::ResetClipPicture { clip_id }).unwrap();
        assert_eq!(session.next_undo_label(), Some("resetPicture"));
        let clip = clip_of(&session, clip_id);
        assert!(
            (clip
                .animated_property(AnimatableProperty::Scale)
                .constant_value
                - 1.0)
                .abs()
                < 0.001
        );
        assert_eq!(
            clip.animated_property(AnimatableProperty::PositionX)
                .constant_value,
            0.0
        );
    }

    #[test]
    fn a_faster_clip_gets_shorter_and_a_longer_one_may_not_overlap() {
        let (mut session, clip_ids) = arranged_session();
        apply(
            &mut session,
            EditRequest::SetClipSpeed {
                clip_id: clip_ids[1],
                speed: 2.0,
                moves_later_clips: false,
            },
        )
        .unwrap();
        assert_eq!(
            clip_of(&session, clip_ids[1]).timeline_duration(),
            TimeSpan::from_whole_seconds(2)
        );
        assert_eq!(session.next_undo_label(), Some("changeSpeed"));
        // The first clip (0–3 s) is followed by the second at 3 s: slower would overlap.
        let refused = apply(
            &mut session,
            EditRequest::SetClipSpeed {
                clip_id: clip_ids[0],
                speed: 0.5,
                moves_later_clips: false,
            },
        );
        assert!(refused.is_err());
    }

    #[test]
    fn on_a_magnetic_track_the_later_clips_follow_a_new_speed_in_one_step() {
        let (mut session, clip_ids) = arranged_session();
        let (first, second) = (clip_ids[0], clip_ids[1]);
        // The first clip (0–3 s) played at half speed lasts 6 s: the second
        // (3–7 s) moves to 6 s, in the same undo step.
        apply(
            &mut session,
            EditRequest::SetClipSpeed {
                clip_id: first,
                speed: 0.5,
                moves_later_clips: true,
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("changeSpeed"));
        let seconds = |value| Timestamp::from_whole_seconds(value);
        assert_eq!(
            clip_start_and_end(&session, first),
            (seconds(0), seconds(6))
        );
        assert_eq!(
            clip_start_and_end(&session, second),
            (seconds(6), seconds(10))
        );
        assert_eq!(
            clip_start_and_end(&session, clip_ids[2]),
            (seconds(0), seconds(9)),
            "the music on its own track stays"
        );
        // Three times faster it lasts 1 s, and the gap closes.
        apply(
            &mut session,
            EditRequest::SetClipSpeed {
                clip_id: first,
                speed: 3.0,
                moves_later_clips: true,
            },
        )
        .unwrap();
        assert_eq!(
            clip_start_and_end(&session, second),
            (seconds(1), seconds(5))
        );
        // A curve slower on average pushes it again; removing it brings it back.
        let slower = [0.0, 1.0].map(|position| SpeedPointRequest {
            position,
            speed: 0.5,
            curve: SpeedCurveShape::Linear,
        });
        apply(
            &mut session,
            EditRequest::SetClipSpeedCurve {
                clip_id: first,
                preset: None,
                points: Some(slower.to_vec()),
                moves_later_clips: true,
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("changeSpeedCurve"));
        assert_eq!(
            clip_start_and_end(&session, second),
            (seconds(6), seconds(10))
        );
        apply(
            &mut session,
            EditRequest::SetClipSpeedCurve {
                clip_id: first,
                preset: None,
                points: None,
                moves_later_clips: true,
            },
        )
        .unwrap();
        assert_eq!(
            clip_start_and_end(&session, second),
            (seconds(3), seconds(7))
        );
        // Each change was one step.
        for _ in 0..4 {
            session.undo().unwrap();
        }
        assert_eq!(
            clip_start_and_end(&session, first),
            (seconds(0), seconds(3))
        );
        assert_eq!(
            clip_start_and_end(&session, second),
            (seconds(3), seconds(7))
        );
    }

    #[test]
    fn a_clip_plays_backwards_and_along_a_speed_curve() {
        let (mut session, clip_ids) = arranged_session();
        let second = clip_ids[1];
        apply(
            &mut session,
            EditRequest::SetClipDirection {
                clip_id: second,
                direction: DirectionChoice::Reversed,
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("changeDirection"));
        let ClipContent::Media(segment) = clip_of(&session, second).content else {
            panic!("a video clip");
        };
        assert_eq!(
            segment.direction,
            kadr_core::clip::PlaybackDirection::Reversed
        );

        // "Flash in" plays faster than normal on average: the clip gets shorter.
        apply(
            &mut session,
            EditRequest::SetClipSpeedCurve {
                clip_id: second,
                preset: Some(SpeedPresetChoice::FlashIn),
                points: None,
                moves_later_clips: false,
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("changeSpeedCurve"));
        assert!(clip_of(&session, second).timeline_duration() < TimeSpan::from_whole_seconds(4));
        let curve_points = |session: &EditSession| {
            let ClipContent::Media(segment) = clip_of(session, second).content else {
                panic!("a video clip");
            };
            segment.speed_ramp.unwrap().keyframes_in_clip()
        };
        let point_count = curve_points(&session).len();
        // One point changes; the others keep their speeds.
        apply(
            &mut session,
            EditRequest::SetSpeedCurvePoint {
                clip_id: second,
                index: 0,
                changes: SpeedPointChanges {
                    speed: Some(3.0),
                    ..SpeedPointChanges::default()
                },
            },
        )
        .unwrap();
        let changed = curve_points(&session);
        assert_eq!(changed.len(), point_count);
        assert!((changed[0].speed.as_multiplier() - 3.0).abs() < 1e-9);
        apply(
            &mut session,
            EditRequest::AddSpeedCurvePoint {
                clip_id: second,
                position: 0.9,
            },
        )
        .unwrap();
        assert_eq!(curve_points(&session).len(), point_count + 1);
        apply(
            &mut session,
            EditRequest::RemoveSpeedCurvePoint {
                clip_id: second,
                index: 1,
            },
        )
        .unwrap();
        assert_eq!(curve_points(&session).len(), point_count);
        assert!(
            apply(
                &mut session,
                EditRequest::RemoveSpeedCurvePoint {
                    clip_id: second,
                    index: 99,
                },
            )
            .is_err()
        );
        // Without a preset or points, the curve goes: normal speed again.
        apply(
            &mut session,
            EditRequest::SetClipSpeedCurve {
                clip_id: second,
                preset: None,
                points: None,
                moves_later_clips: false,
            },
        )
        .unwrap();
        assert_eq!(
            clip_of(&session, second).timeline_duration(),
            TimeSpan::from_whole_seconds(4)
        );
        // The first clip (0–3 s) is followed by the second at 3 s: a slower
        // curve would overlap it.
        let slower = [
            SpeedPointRequest {
                position: 0.0,
                speed: 0.5,
                curve: SpeedCurveShape::Linear,
            },
            SpeedPointRequest {
                position: 1.0,
                speed: 0.5,
                curve: SpeedCurveShape::Linear,
            },
        ];
        let refused = apply(
            &mut session,
            EditRequest::SetClipSpeedCurve {
                clip_id: clip_ids[0],
                preset: None,
                points: Some(slower.to_vec()),
                moves_later_clips: false,
            },
        );
        assert!(refused.is_err());
    }

    #[test]
    fn the_colour_adjustment_is_added_once_replaced_then_removed() {
        let (mut session, clip_ids) = arranged_session();
        let clip_id = clip_ids[0];
        let exposure = |exposure| EditRequest::SetClipColor {
            clip_id,
            changes: ColorChanges {
                exposure: Some(exposure),
                ..ColorChanges::default()
            },
        };
        apply(&mut session, exposure(0.5)).unwrap();
        // The settings not named start neutral.
        let mut expected = kadr_core::effect::ColorAdjustment {
            exposure_in_stops: 0.5,
            ..kadr_core::effect::ColorAdjustment::NEUTRAL
        };
        assert_eq!(color_adjustment_of(&session, clip_id), expected);
        apply(&mut session, exposure(-0.5)).unwrap();
        assert_eq!(clip_of(&session, clip_id).effects.len(), 1);
        expected.exposure_in_stops = -0.5;
        assert_eq!(color_adjustment_of(&session, clip_id), expected);
        apply(&mut session, EditRequest::ResetClipColor { clip_id }).unwrap();
        assert!(clip_of(&session, clip_id).effects.is_empty());
        assert_eq!(session.next_undo_label(), Some("resetColor"));
    }

    fn color_lut_of(session: &EditSession, clip_id: ClipId) -> Option<kadr_core::effect::ColorLut> {
        clip_of(session, clip_id)
            .effects
            .iter()
            .find_map(|effect| match &effect.kind {
                kadr_core::effect::EffectKind::ColorLut(color_lut) => Some(color_lut.clone()),
                _ => None,
            })
    }

    fn choose_lut(clip_id: ClipId, file_path: &str) -> EditRequest {
        EditRequest::SetClipLut {
            clip_id,
            changes: LutChanges {
                file_path: Some(file_path.into()),
                strength: None,
            },
        }
    }

    fn lut_strength(clip_id: ClipId, strength: f32) -> EditRequest {
        EditRequest::SetClipLut {
            clip_id,
            changes: LutChanges {
                strength: Some(strength),
                ..LutChanges::default()
            },
        }
    }

    #[test]
    fn the_lut_is_chosen_its_strength_changed_then_removed() {
        let (mut session, clip_ids) = arranged_session();
        let clip_id = clip_ids[0];

        apply(&mut session, choose_lut(clip_id, "C:/looks/film.cube")).unwrap();
        assert_eq!(session.next_undo_label(), Some("chooseLut"));
        let lut = color_lut_of(&session, clip_id).unwrap();
        assert_eq!(
            lut.file_path,
            std::path::PathBuf::from("C:/looks/film.cube")
        );
        assert_eq!(lut.strength_fraction, 1.0);

        apply(&mut session, lut_strength(clip_id, 0.5)).unwrap();
        assert_eq!(session.next_undo_label(), Some("changeLutStrength"));
        apply(&mut session, choose_lut(clip_id, "C:/looks/teal.cube")).unwrap();
        let lut = color_lut_of(&session, clip_id).unwrap();
        assert_eq!(
            (lut.file_path, lut.strength_fraction),
            ("C:/looks/teal.cube".into(), 0.5),
            "another file keeps the strength"
        );
        assert_eq!(clip_of(&session, clip_id).effects.len(), 1);
        assert!(apply(&mut session, lut_strength(clip_id, 1.5)).is_err());

        apply(&mut session, EditRequest::RemoveClipLut { clip_id }).unwrap();
        assert_eq!(session.next_undo_label(), Some("removeLut"));
        assert_eq!(color_lut_of(&session, clip_id), None);
        // A strength for a LUT removed meanwhile (by Claude) changes nothing.
        apply(&mut session, lut_strength(clip_id, 0.3)).unwrap();
        assert_eq!(color_lut_of(&session, clip_id), None);
        assert_eq!(session.next_undo_label(), Some("removeLut"));
    }

    #[test]
    fn resetting_the_colour_leaves_the_look() {
        let (mut session, clip_ids) = arranged_session();
        let clip_id = clip_ids[0];
        apply(&mut session, choose_lut(clip_id, "C:/looks/film.cube")).unwrap();
        apply(
            &mut session,
            EditRequest::SetClipColor {
                clip_id,
                changes: ColorChanges {
                    saturation: Some(0.5),
                    ..ColorChanges::default()
                },
            },
        )
        .unwrap();
        apply(
            &mut session,
            EditRequest::SetClipColor {
                clip_id,
                changes: ColorChanges {
                    vignette: Some(0.5),
                    ..ColorChanges::default()
                },
            },
        )
        .unwrap();
        apply(&mut session, EditRequest::ResetClipColor { clip_id }).unwrap();
        assert_eq!(clip_of(&session, clip_id).effects.len(), 1);
        assert!(color_lut_of(&session, clip_id).is_some());
        session.undo().unwrap();
        assert_eq!(clip_of(&session, clip_id).effects.len(), 3, "one undo step");
    }

    #[test]
    fn quick_lut_changes_each_keep_the_other() {
        let (mut session, clip_ids) = arranged_session();
        let clip_id = clip_ids[0];
        apply(&mut session, choose_lut(clip_id, "C:/looks/film.cube")).unwrap();
        // A strength, then another file chosen before the first answer arrived.
        apply(&mut session, lut_strength(clip_id, 0.4)).unwrap();
        apply(&mut session, choose_lut(clip_id, "C:/looks/teal.cube")).unwrap();
        let lut = color_lut_of(&session, clip_id).unwrap();
        assert_eq!(
            (lut.file_path, lut.strength_fraction),
            ("C:/looks/teal.cube".into(), 0.4)
        );
    }

    #[test]
    fn titles_go_on_titles_tracks_and_their_text_can_change() {
        let (mut session, _) = arranged_session();
        let first = apply(
            &mut session,
            EditRequest::AddTitle {
                start_ticks: seconds(1),
                text: "Lisbonne".to_string(),
                style: TitleStyle::Subtitle,
            },
        )
        .unwrap()
        .created_clip_ids[0];
        assert_eq!(session.next_undo_label(), Some("addTitle"));
        let tracks = session.project().timeline().tracks();
        assert_eq!(tracks.last().unwrap().name, TITLES_TRACK_NAME);
        let title = clip_of(&session, first);
        assert_eq!(title.timeline_duration(), TITLE_DURATION);
        assert!(
            title
                .animated_property(AnimatableProperty::PositionY)
                .constant_value
                > 0.0
        );

        // A second title over the first goes on a new Titles track.
        apply(
            &mut session,
            EditRequest::AddTitle {
                start_ticks: seconds(2),
                text: "Jour 1".to_string(),
                style: TitleStyle::BigWord,
            },
        )
        .unwrap();
        let titles_tracks = session
            .project()
            .timeline()
            .tracks()
            .iter()
            .filter(|track| track.name == TITLES_TRACK_NAME)
            .count();
        assert_eq!(titles_tracks, 2);

        apply(
            &mut session,
            EditRequest::SetClipText {
                clip_id: first,
                changes: TextChanges {
                    text: Some("Lisboa".to_string()),
                    font_family: Some("Inter".to_string()),
                    font_size: Some(72.0),
                    color: Some("not a colour".to_string()),
                    alignment: Some(TextAlignmentChoice::Left),
                    ..TextChanges::default()
                },
            },
        )
        .unwrap();
        let text = text_of(&session, first);
        assert_eq!(text.text, "Lisboa");
        assert!((text.style.font_size_in_pixels - 72.0).abs() < 0.001);
        // An unreadable colour keeps the current one.
        assert_eq!(
            text.style.color,
            kadr_core::clip::TextStyle::default().color
        );
    }

    fn text_of(session: &EditSession, clip_id: ClipId) -> kadr_core::clip::TextContent {
        match clip_of(session, clip_id).content {
            ClipContent::Text(text) => text,
            ClipContent::Media(_) | ClipContent::FrozenFrame(_) | ClipContent::Subtitle(_) => {
                panic!("a title is a text clip")
            }
        }
    }

    fn color_adjustment_of(
        session: &EditSession,
        clip_id: ClipId,
    ) -> kadr_core::effect::ColorAdjustment {
        clip_of(session, clip_id)
            .effects
            .iter()
            .find_map(|effect| match effect.kind {
                kadr_core::effect::EffectKind::ColorAdjustment(adjustment) => Some(adjustment),
                _ => None,
            })
            .expect("the clip has a colour adjustment")
    }

    // The inspector sends a change before the answer to the previous one has
    // arrived: each request names only what it changes, so neither puts back
    // what the other changed.
    #[test]
    fn quick_changes_to_a_title_each_keep_the_other() {
        let session_with_title = || {
            let (mut session, _) = arranged_session();
            let title = apply(
                &mut session,
                EditRequest::AddTitle {
                    start_ticks: 0,
                    text: "Titre".to_string(),
                    style: TitleStyle::Title,
                },
            )
            .unwrap()
            .created_clip_ids[0];
            (session, title)
        };
        let new_words = |clip_id| EditRequest::SetClipText {
            clip_id,
            changes: TextChanges {
                text: Some("Bonjour Kadr".to_string()),
                ..TextChanges::default()
            },
        };
        let align_left = |clip_id| EditRequest::SetClipText {
            clip_id,
            changes: TextChanges {
                alignment: Some(TextAlignmentChoice::Left),
                ..TextChanges::default()
            },
        };

        // In either order, both changes stay.
        for words_first in [true, false] {
            let (mut session, title) = session_with_title();
            let style_before = text_of(&session, title).style;
            let (first, second) = if words_first {
                (new_words(title), align_left(title))
            } else {
                (align_left(title), new_words(title))
            };
            apply(&mut session, first).unwrap();
            apply(&mut session, second).unwrap();
            let text = text_of(&session, title);
            assert_eq!(text.text, "Bonjour Kadr");
            assert_eq!(text.style.alignment, kadr_core::clip::TextAlignment::Left);
            assert_eq!(text.style.font_family, style_before.font_family);
            assert_eq!(text.style.color, style_before.color);
        }

        // One undo step per change.
        let (mut session, title) = session_with_title();
        let style_before = text_of(&session, title).style;
        apply(&mut session, new_words(title)).unwrap();
        apply(&mut session, align_left(title)).unwrap();
        session.undo().unwrap();
        let text = text_of(&session, title);
        assert_eq!(text.text, "Bonjour Kadr");
        assert_eq!(text.style, style_before);
        session.undo().unwrap();
        assert_eq!(text_of(&session, title).text, "Titre");
    }

    /// A request as the front end sends it.
    fn request_from(json: serde_json::Value) -> EditRequest {
        serde_json::from_value(json).unwrap()
    }

    fn effect_kinds_of(
        session: &EditSession,
        clip_id: ClipId,
    ) -> Vec<kadr_core::effect::EffectKind> {
        clip_of(session, clip_id)
            .effects
            .into_iter()
            .map(|effect| effect.kind)
            .collect()
    }

    // Phase 8o: blend mode, background fill and chroma key, each one undo step,
    // as the inspector sends them.
    #[test]
    fn blend_mode_background_fill_and_chroma_key_change_one_step_at_a_time() {
        use kadr_core::compositing::{BackgroundFill, BlendMode};
        use kadr_core::effect::{ChromaKey, EffectKind};

        let (mut session, clip_ids) = arranged_session();
        let clip_id = clip_ids[0].raw();
        apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "setClipBlendMode", "clipId": clip_id, "blendMode": "softLight"
            })),
        )
        .unwrap();
        assert_eq!(
            clip_of(&session, clip_ids[0]).blend_mode,
            BlendMode::SoftLight
        );
        assert_eq!(session.next_undo_label(), Some("changeBlendMode"));

        // A fill starts with its defaults, and each change keeps what it does not name.
        apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "setClipBackgroundFill", "clipId": clip_id, "changes": { "kind": "blurredCopy" }
            })),
        )
        .unwrap();
        apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "setClipBackgroundFill", "clipId": clip_id, "changes": { "blurStrength": 0.8 }
            })),
        )
        .unwrap();
        assert_eq!(
            clip_of(&session, clip_ids[0]).background_fill,
            Some(BackgroundFill::BlurredCopy { blur_strength: 0.8 })
        );
        assert_eq!(session.next_undo_label(), Some("changeBackgroundFill"));

        // Settings alone add no key; a colour does, then settings change it.
        apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "setClipChromaKey", "clipId": clip_id, "changes": { "similarity": 0.4 }
            })),
        )
        .unwrap();
        assert!(effect_kinds_of(&session, clip_ids[0]).is_empty());
        apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "setClipChromaKey", "clipId": clip_id, "changes": { "keyColor": "#00B140" }
            })),
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("pickKeyColor"));
        apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "setClipChromaKey", "clipId": clip_id,
                "changes": { "similarity": 0.4, "spillSuppression": 0.9 }
            })),
        )
        .unwrap();
        let green = kadr_core::color::Color::from_rgb(0, 177, 64);
        assert_eq!(
            effect_kinds_of(&session, clip_ids[0]),
            vec![EffectKind::ChromaKey(ChromaKey {
                similarity: 0.4,
                spill_suppression: 0.9,
                ..ChromaKey::for_color(green)
            })]
        );
        // A setting out of range is refused, nothing changes.
        let refused = apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "setClipChromaKey", "clipId": clip_id, "changes": { "softness": 3 }
            })),
        );
        assert!(refused.is_err());
        apply(
            &mut session,
            request_from(serde_json::json!({ "type": "removeClipChromaKey", "clipId": clip_id })),
        )
        .unwrap();
        assert!(effect_kinds_of(&session, clip_ids[0]).is_empty());
        session.undo().unwrap();
        assert_eq!(effect_kinds_of(&session, clip_ids[0]).len(), 1);
    }

    #[test]
    fn the_colour_section_sets_and_removes_sharpening_and_the_vignette() {
        use kadr_core::effect::{EffectKind, Sharpen, Vignette};

        let (mut session, clip_ids) = arranged_session();
        let clip_id = clip_ids[0];
        let color = |changes: serde_json::Value| {
            request_from(serde_json::json!({
                "type": "setClipColor", "clipId": clip_id.raw(), "changes": changes
            }))
        };
        apply(
            &mut session,
            color(serde_json::json!({ "sharpen": 0.3, "vignette": 0.5 })),
        )
        .unwrap();
        // One step for the two.
        assert_eq!(session.next_undo_label(), Some("changeColor"));
        // Neither touches the colour adjustment.
        assert_eq!(
            effect_kinds_of(&session, clip_id),
            vec![
                EffectKind::Sharpen(Sharpen { amount: 0.3 }),
                EffectKind::Vignette(Vignette {
                    amount: 0.5,
                    softness: Vignette::DEFAULT_SOFTNESS
                }),
            ]
        );
        apply(
            &mut session,
            color(serde_json::json!({ "vignetteSoftness": 0.9, "hue": 30 })),
        )
        .unwrap();
        let kinds = effect_kinds_of(&session, clip_id);
        assert!(kinds.contains(&EffectKind::Vignette(Vignette {
            amount: 0.5,
            softness: 0.9
        })));
        assert_eq!(
            color_adjustment_of(&session, clip_id).hue_shift_in_degrees,
            30.0
        );
        // An amount of 0 removes each one; Reset removes everything.
        apply(&mut session, color(serde_json::json!({ "sharpen": 0 }))).unwrap();
        assert!(
            !effect_kinds_of(&session, clip_id)
                .iter()
                .any(|kind| matches!(kind, EffectKind::Sharpen(_)))
        );
        apply(&mut session, EditRequest::ResetClipColor { clip_id }).unwrap();
        assert!(effect_kinds_of(&session, clip_id).is_empty());
    }

    // Effects are objects: settings given change them (turning them on with
    // defaults suited to the size), `enabled: false` removes them, and each
    // change keeps the settings it does not name.
    #[test]
    fn title_effects_turn_on_change_and_go_away_one_setting_at_a_time() {
        let (mut session, title) = session_with_a_title();
        let id = title.raw();
        let font_size = text_of(&session, title).style.font_size_in_pixels;
        apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "setClipText", "clipId": id,
                "changes": { "shadow": { "softness": 12 }, "background": { "enabled": true } }
            })),
        )
        .unwrap();
        let style = text_of(&session, title).style;
        let shadow = style.shadow.unwrap();
        assert!((shadow.softness_in_pixels - 12.0).abs() < 1e-4);
        // Defaults are rounded to a tenth of a pixel.
        assert!((shadow.offset_y_in_pixels - font_size * 0.04).abs() <= 0.05 + 1e-4);
        assert!(style.background.is_some());

        apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "setClipText", "clipId": id,
                "changes": { "shadow": { "offsetX": 3, "color": "#FF000080" },
                             "background": { "enabled": false } }
            })),
        )
        .unwrap();
        let style = text_of(&session, title).style;
        let shadow = style.shadow.unwrap();
        assert!((shadow.softness_in_pixels - 12.0).abs() < 1e-4);
        assert!((shadow.offset_x_in_pixels - 3.0).abs() < 1e-4);
        assert_eq!(shadow.color.alpha, 128);
        assert_eq!(style.background, None);

        // A misspelt setting is refused, not ignored.
        let misspelt: Result<EditRequest, _> = serde_json::from_value(serde_json::json!({
            "type": "setClipText", "clipId": id, "changes": { "shadow": { "blur": 3 } }
        }));
        assert!(misspelt.is_err());
    }

    #[test]
    fn bold_case_and_spacing_are_one_undo_step_each() {
        let (mut session, title) = session_with_a_title();
        let style_before = text_of(&session, title).style;
        apply(
            &mut session,
            request_from(serde_json::json!({
                "type": "setClipText", "clipId": title.raw(),
                "changes": { "bold": true, "italic": true, "underline": true,
                             "letterCase": "titleCase", "letterSpacing": 6, "lineSpacing": 1.5 }
            })),
        )
        .unwrap();
        let style = text_of(&session, title).style;
        assert!(style.is_bold && style.is_italic && style.is_underlined);
        assert_eq!(
            style.letter_case,
            kadr_core::text_style::LetterCase::TitleCase
        );
        assert!((style.letter_spacing_in_pixels - 6.0).abs() < 1e-4);
        assert!((style.line_spacing - 1.5).abs() < 1e-4);
        assert_eq!(
            text_of(&session, title).text,
            "Hello",
            "the words stay as typed"
        );
        session.undo().unwrap();
        assert_eq!(text_of(&session, title).style, style_before);
    }

    #[test]
    fn a_named_look_keeps_the_titles_words_size_and_alignment() {
        let (mut session, title) = session_with_a_title();
        apply(
            &mut session,
            EditRequest::SetClipText {
                clip_id: title,
                changes: TextChanges {
                    alignment: Some(TextAlignmentChoice::Right),
                    ..TextChanges::default()
                },
            },
        )
        .unwrap();
        let before = text_of(&session, title);
        let neon = kadr_core::text_style::built_in_preset_named("neon").unwrap();
        apply_title_style_preset(&mut session, title, &neon).unwrap();
        assert_eq!(
            session.next_undo_label(),
            Some(APPLY_TITLE_STYLE_UNDO_LABEL)
        );
        let after = text_of(&session, title);
        assert_eq!(after.text, before.text);
        assert_eq!(after.style, neon.applied_to(&before.style));
        assert_eq!(
            after.style.font_size_in_pixels,
            before.style.font_size_in_pixels
        );
        assert_eq!(after.style.alignment, kadr_core::clip::TextAlignment::Right);
        assert!(after.style.glow.is_some());
        session.undo().unwrap();
        assert_eq!(text_of(&session, title), before);
    }

    #[test]
    fn quick_blur_changes_each_keep_the_other() {
        use kadr_core::commands::{AddEffect, CreatedObjectsExt};
        use kadr_core::effect::{BlurShape, EffectKind, TrackedBlur};

        let (mut session, clip_ids) = arranged_session();
        let clip_id = clip_ids[0];
        let effect_id = session
            .execute(AddEffect::new(
                clip_id,
                EffectKind::TrackedBlur(TrackedBlur::with_default_style()),
            ))
            .unwrap()
            .first_effect_id()
            .unwrap();
        let blur_of = |session: &EditSession| {
            BlurSettings::of(tracked_blur_of(session.project(), clip_id, effect_id).unwrap())
        };
        let before = blur_of(&session);
        // Sent before the answer to the first one arrived: neither names the other.
        for changes in [
            BlurChanges {
                margin_in_percent: Some(45.0),
                ..BlurChanges::default()
            },
            BlurChanges {
                shape: Some(BlurShapeChoice::Rectangle),
                ..BlurChanges::default()
            },
        ] {
            apply(
                &mut session,
                EditRequest::SetBlurSettings {
                    clip_id,
                    effect_id,
                    changes,
                },
            )
            .unwrap();
        }
        let after = blur_of(&session);
        assert_eq!(after.margin_in_percent, 45.0);
        assert_eq!(after.shape, BlurShapeChoice::Rectangle);
        assert_eq!(
            (after.style, after.strength),
            (before.style, before.strength)
        );
        assert_eq!(
            tracked_blur_of(session.project(), clip_id, effect_id)
                .unwrap()
                .shape,
            BlurShape::Rectangle
        );
        // One undo step per change.
        session.undo().unwrap();
        assert_eq!(blur_of(&session).margin_in_percent, 45.0);
        assert_eq!(blur_of(&session).shape, before.shape);
    }

    /// The first clip of `arranged_session` (0–3 s of a 25 fps video) with a
    /// blur selected at 0 s, sure at 1 s, lost at 2 s and never analysed
    /// after: its effect.
    fn blur_lost_after_2_seconds(session: &mut EditSession, clip_id: ClipId) -> EffectId {
        use kadr_core::commands::{AddEffect, CreatedObjectsExt};
        use kadr_core::effect::{
            EffectKind, PixelRegion, RegionSample, RegionSampleOrigin, TrackedBlur,
            TrackingConfidence,
        };
        let sample = |second, confidence, origin| RegionSample {
            source_time: Timestamp::from_whole_seconds(second),
            region: PixelRegion {
                left_in_pixels: 100.0 + 100.0 * second as f32,
                top_in_pixels: 100.0,
                width_in_pixels: 80.0,
                height_in_pixels: 100.0,
            },
            confidence,
            origin,
        };
        let blur = TrackedBlur {
            region_samples: vec![
                sample(
                    0,
                    TrackingConfidence::Confident,
                    RegionSampleOrigin::UserSelection,
                ),
                sample(
                    1,
                    TrackingConfidence::Confident,
                    RegionSampleOrigin::Tracker,
                ),
                sample(2, TrackingConfidence::Lost, RegionSampleOrigin::Tracker),
            ]
            .into(),
            ..TrackedBlur::with_default_style()
        };
        session
            .execute(AddEffect::new(clip_id, EffectKind::TrackedBlur(blur)))
            .unwrap()
            .first_effect_id()
            .unwrap()
    }

    #[test]
    fn a_box_placed_by_hand_shows_on_its_frame_and_comes_off_in_one_step() {
        use crate::blur_overlay::{SourceRegion, clip_overlay_at};
        use kadr_core::effect::HandPlacedBox;

        let (mut session, clip_ids) = arranged_session();
        let clip_id = clip_ids[0];
        let effect_id = blur_lost_after_2_seconds(&mut session, clip_id);
        let region = SourceRegion {
            left: 500.0,
            top: 120.0,
            width: 90.0,
            height: 110.0,
        };
        // 10 ms into frame 25, which starts at 1 s.
        let in_frame_25 = Timestamp::from_milliseconds(1_010).ticks();
        apply(
            &mut session,
            EditRequest::PlaceBlurBox {
                clip_id,
                effect_id,
                time_ticks: in_frame_25,
                region,
            },
        )
        .unwrap();
        let blur = tracked_blur_of(session.project(), clip_id, effect_id).unwrap();
        assert_eq!(
            blur.hand_placed_boxes,
            vec![HandPlacedBox {
                source_time: Timestamp::from_whole_seconds(1),
                region: region.into(),
            }]
        );
        // The preview shows the box on its frame, as placed by hand.
        let overlay_at = |session: &EditSession, milliseconds| {
            clip_overlay_at(
                session.project(),
                clip_id,
                Timestamp::from_milliseconds(milliseconds),
            )
            .unwrap()
            .unwrap()
            .blur_boxes[0]
                .clone()
        };
        let there = overlay_at(&session, 1_030);
        assert!(there.is_hand_placed && there.is_hiding_here);
        assert_eq!(there.region, region);
        assert!(!overlay_at(&session, 1_100).is_hand_placed);

        apply(
            &mut session,
            EditRequest::RemoveBlurBox {
                clip_id,
                effect_id,
                time_ticks: Timestamp::from_milliseconds(1_020).ticks(),
            },
        )
        .unwrap();
        let blur = tracked_blur_of(session.project(), clip_id, effect_id).unwrap();
        assert!(blur.hand_placed_boxes.is_empty());
        session.undo().unwrap();
        let blur = tracked_blur_of(session.project(), clip_id, effect_id).unwrap();
        assert_eq!(blur.hand_placed_boxes.len(), 1);
    }

    #[test]
    fn the_blur_turns_off_from_the_playhead_or_where_the_face_was_lost() {
        use crate::blur_overlay::clip_overlay_at;
        use kadr_core::effect::BlurOffStretch;

        let (mut session, clip_ids) = arranged_session();
        let clip_id = clip_ids[0];
        let effect_id = blur_lost_after_2_seconds(&mut session, clip_id);
        let off_stretches = |session: &EditSession| {
            tracked_blur_of(session.project(), clip_id, effect_id)
                .unwrap()
                .off_stretches
                .clone()
        };
        let stretch = |start, end: Option<u64>| BlurOffStretch {
            start_source_time: Timestamp::from_milliseconds(start),
            end_source_time: end.map(Timestamp::from_milliseconds),
        };

        // Lost at 2 s, never analysed from there to the clip's end (3 s).
        apply(
            &mut session,
            EditRequest::RemoveBlurWhereLost { clip_id, effect_id },
        )
        .unwrap();
        assert_eq!(off_stretches(&session), vec![stretch(2_000, Some(3_000))]);
        let overlay = clip_overlay_at(
            session.project(),
            clip_id,
            Timestamp::from_milliseconds(2_500),
        )
        .unwrap()
        .unwrap();
        assert!(!overlay.blur_boxes[0].is_hiding_here);
        session.undo().unwrap();

        // Off from 1.5 s on, then back on from 2.5 s.
        for (milliseconds, is_shown) in [(1_500, false), (2_500, true)] {
            apply(
                &mut session,
                EditRequest::SetBlurShownFrom {
                    clip_id,
                    effect_id,
                    time_ticks: Timestamp::from_milliseconds(milliseconds).ticks(),
                    is_shown,
                },
            )
            .unwrap();
        }
        // From the start of the frames showing 1.5 s and 2.5 s (25 fps).
        assert_eq!(off_stretches(&session), vec![stretch(1_480, Some(2_480))]);

        // Outside the clip: refused.
        assert!(matches!(
            apply(
                &mut session,
                EditRequest::SetBlurShownFrom {
                    clip_id,
                    effect_id,
                    time_ticks: seconds(5),
                    is_shown: false,
                },
            ),
            Err(EditError::TimeOutsideClip { .. })
        ));
    }

    #[test]
    fn quick_colour_changes_each_keep_the_other() {
        let (mut session, clip_ids) = arranged_session();
        let clip_id = clip_ids[0];
        for changes in [
            ColorChanges {
                exposure: Some(0.5),
                ..ColorChanges::default()
            },
            ColorChanges {
                contrast: Some(1.2),
                ..ColorChanges::default()
            },
        ] {
            apply(&mut session, EditRequest::SetClipColor { clip_id, changes }).unwrap();
        }
        let both = kadr_core::effect::ColorAdjustment {
            exposure_in_stops: 0.5,
            contrast_multiplier: 1.2,
            ..kadr_core::effect::ColorAdjustment::NEUTRAL
        };
        assert_eq!(color_adjustment_of(&session, clip_id), both);
        session.undo().unwrap();
        assert_eq!(
            color_adjustment_of(&session, clip_id),
            kadr_core::effect::ColorAdjustment {
                contrast_multiplier: 1.0,
                ..both
            }
        );
    }

    #[test]
    fn quick_crop_changes_each_keep_the_other_sides() {
        let (mut session, clip_ids) = arranged_session();
        let clip_id = clip_ids[0];
        for changes in [
            CropChanges {
                left: Some(0.1),
                ..CropChanges::default()
            },
            CropChanges {
                bottom: Some(0.2),
                ..CropChanges::default()
            },
        ] {
            apply(&mut session, EditRequest::SetClipCrop { clip_id, changes }).unwrap();
        }
        let crop = clip_of(&session, clip_id).transform.crop;
        assert_eq!(
            crop,
            kadr_core::clip::CropInsets {
                left_fraction: 0.1,
                bottom_fraction: 0.2,
                ..kadr_core::clip::CropInsets::default()
            }
        );
        assert_eq!(session.next_undo_label(), Some("changeCrop"));
    }

    // ----- Keyframes (docs/ux.md, "Animate a clip") -----

    /// A 3 s title at 1 s, and its clip id.
    fn session_with_a_title() -> (EditSession, ClipId) {
        let (mut session, _) = arranged_session();
        let title = apply(
            &mut session,
            EditRequest::AddTitle {
                start_ticks: seconds(1),
                text: "Hello".to_string(),
                style: TitleStyle::Title,
            },
        )
        .unwrap()
        .created_clip_ids[0];
        (session, title)
    }

    fn text_of_clip(session: &EditSession, clip_id: ClipId) -> TextContent {
        match &clip_of(session, clip_id).content {
            ClipContent::Text(text) => text.clone(),
            _ => panic!("clip {clip_id} is a title"),
        }
    }

    fn text_request(json: serde_json::Value) -> EditRequest {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn a_template_is_given_to_a_title_in_one_step() {
        let (mut session, title) = session_with_a_title();
        let before = session.project().clone();
        apply(
            &mut session,
            text_request(serde_json::json!({
                "type": "applyTextTemplate",
                "clipId": title,
                "templateId": "name_strip",
            })),
        )
        .unwrap();
        let text = text_of_clip(&session, title);
        assert_eq!(text.text, "Hello");
        assert!(text.style.background.is_some());
        assert!(text.entry_animation.is_some() && text.exit_animation.is_some());
        assert_eq!(session.next_undo_label(), Some("applyTextTemplate"));
        session.undo().unwrap();
        assert_eq!(session.project(), &before);

        let unknown = serde_json::from_value::<EditRequest>(serde_json::json!({
            "type": "applyTextTemplate",
            "clipId": title,
            "templateId": "no_such_template",
        }));
        assert!(
            unknown
                .unwrap_err()
                .to_string()
                .contains("no_such_template")
        );
    }

    #[test]
    fn a_lettering_keeps_the_size_and_the_animations() {
        let (mut session, title) = session_with_a_title();
        apply(
            &mut session,
            text_request(serde_json::json!({
                "type": "setTextLoop",
                "clipId": title,
                "changes": { "kind": "glowPulse" },
            })),
        )
        .unwrap();
        let before = text_of_clip(&session, title);
        apply(
            &mut session,
            text_request(serde_json::json!({
                "type": "applyTextEffect",
                "clipId": title,
                "effectId": "sticker",
            })),
        )
        .unwrap();
        let after = text_of_clip(&session, title);
        assert_eq!(after.style.font_family, "Titan One");
        assert_eq!(
            after.style.font_size_in_pixels,
            before.style.font_size_in_pixels
        );
        assert_eq!(after.loop_animation, before.loop_animation);

        // A new title in a lettering has the size of an ordinary title.
        let added = apply(
            &mut session,
            text_request(serde_json::json!({
                "type": "addTextEffect",
                "startTicks": seconds(20),
                "text": "Bonjour",
                "effectId": "neon_sign",
            })),
        )
        .unwrap()
        .created_clip_ids[0];
        let neon = text_of_clip(&session, added);
        assert_eq!(neon.style.font_family, "Monoton");
        assert_eq!(
            neon.style.font_size_in_pixels,
            before.style.font_size_in_pixels
        );
        assert_eq!(session.next_undo_label(), Some("addTitle"));
    }

    #[test]
    fn several_values_change_as_one_undo_step() {
        let (mut session, title) = session_with_a_title();
        let move_to = |x: f32, y: f32| EditRequest::SetClipValues {
            clip_id: title,
            changes: vec![
                ClipValueChange {
                    value: ClipValue::PositionX,
                    amount: x,
                },
                ClipValueChange {
                    value: ClipValue::PositionY,
                    amount: y,
                },
            ],
            time_ticks: Some(seconds(2)),
        };
        let steps = session.undo_history_labels().len();
        apply(&mut session, move_to(120.0, -80.0)).unwrap();
        let clip = clip_of(&session, title);
        assert_eq!(
            clip.animated_property(AnimatableProperty::PositionX)
                .constant_value,
            120.0
        );
        assert_eq!(
            clip.animated_property(AnimatableProperty::PositionY)
                .constant_value,
            -80.0
        );
        assert_eq!(session.undo_history_labels().len(), steps + 1);
        assert_eq!(session.next_undo_label(), Some("changePosition"));

        // Values with different labels are named as a whole.
        let pinch = EditRequest::SetClipValues {
            clip_id: title,
            changes: vec![
                ClipValueChange {
                    value: ClipValue::Scale,
                    amount: 1.5,
                },
                ClipValueChange {
                    value: ClipValue::Rotation,
                    amount: 10.0,
                },
            ],
            time_ticks: None,
        };
        apply(&mut session, pinch).unwrap();
        assert_eq!(session.next_undo_label(), Some("changeTransform"));

        // A value out of range changes nothing, not even the values before it.
        let refused = EditRequest::SetClipValues {
            clip_id: title,
            changes: vec![
                ClipValueChange {
                    value: ClipValue::PositionX,
                    amount: 5.0,
                },
                ClipValueChange {
                    value: ClipValue::Scale,
                    amount: 0.0,
                },
            ],
            time_ticks: None,
        };
        assert!(apply(&mut session, refused).is_err());
        assert_eq!(
            clip_of(&session, title)
                .animated_property(AnimatableProperty::PositionX)
                .constant_value,
            120.0
        );

        session.undo().unwrap();
        session.undo().unwrap();
        let clip = clip_of(&session, title);
        assert_eq!(
            clip.animated_property(AnimatableProperty::PositionX)
                .constant_value,
            0.0
        );
        assert_eq!(
            clip.animated_property(AnimatableProperty::PositionY)
                .constant_value,
            0.0
        );

        let json = r#"{ "type": "setClipValues", "clipId": 1, "changes": [{ "value": "positionX", "amount": 3 }], "timeTicks": null }"#;
        assert!(matches!(
            serde_json::from_str::<EditRequest>(json).unwrap(),
            EditRequest::SetClipValues { changes, .. } if changes.len() == 1
        ));
    }

    fn keyframes_of(
        session: &EditSession,
        clip_id: ClipId,
        property: AnimatableProperty,
    ) -> Vec<kadr_core::animation::Keyframe> {
        clip_of(session, clip_id)
            .animated_property(property)
            .keyframes()
            .to_vec()
    }

    fn add_keyframe(session: &mut EditSession, clip_id: ClipId, value: ClipValue, at: u64) {
        apply(
            session,
            EditRequest::AddKeyframe {
                clip_id,
                value,
                time_ticks: at,
            },
        )
        .unwrap();
    }

    fn set_value_at(
        session: &mut EditSession,
        clip_id: ClipId,
        value: ClipValue,
        amount: f32,
        at: u64,
    ) {
        apply(
            session,
            EditRequest::SetClipValue {
                clip_id,
                value,
                amount,
                time_ticks: Some(at),
            },
        )
        .unwrap();
    }

    #[test]
    fn several_values_are_keyed_and_eased_as_one_undo_step() {
        use kadr_core::animation::Interpolation;

        let (mut session, title) = session_with_a_title();
        let picture = vec![
            ClipValue::PositionX,
            ClipValue::PositionY,
            ClipValue::Scale,
            ClipValue::Rotation,
        ];
        let keyed = |session: &EditSession| {
            [
                AnimatableProperty::PositionX,
                AnimatableProperty::PositionY,
                AnimatableProperty::Scale,
                AnimatableProperty::Rotation,
            ]
            .map(|property| keyframes_of(session, title, property).len())
        };
        let steps_before = session.undo_history_labels().len();
        apply(
            &mut session,
            EditRequest::AddKeyframes {
                clip_id: title,
                values: picture.clone(),
                time_ticks: seconds(2),
            },
        )
        .unwrap();
        assert_eq!(keyed(&session), [1, 1, 1, 1]);
        assert_eq!(session.undo_history_labels().len(), steps_before + 1);
        assert_eq!(session.next_undo_label(), Some("addKeyframe"));
        // Keyed already: no new step.
        apply(
            &mut session,
            EditRequest::AddKeyframes {
                clip_id: title,
                values: picture.clone(),
                time_ticks: seconds(2),
            },
        )
        .unwrap();
        assert_eq!(session.undo_history_labels().len(), steps_before + 1);

        apply(
            &mut session,
            EditRequest::SetKeyframesCurve {
                clip_id: title,
                values: picture.clone(),
                offset_ticks: seconds(1),
                curve: KeyframeCurve::Hold,
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("changeKeyframeCurve"));
        assert_eq!(session.undo_history_labels().len(), steps_before + 2);
        for property in [AnimatableProperty::PositionX, AnimatableProperty::Rotation] {
            assert_eq!(
                keyframes_of(&session, title, property)[0].interpolation_to_next,
                Interpolation::Hold
            );
        }

        session.undo().unwrap();
        session.undo().unwrap();
        assert_eq!(keyed(&session), [0, 0, 0, 0]);
        assert!(
            apply(
                &mut session,
                EditRequest::SetKeyframesCurve {
                    clip_id: title,
                    values: picture,
                    offset_ticks: seconds(1),
                    curve: KeyframeCurve::Linear,
                },
            )
            .is_err()
        );
    }

    #[test]
    fn a_title_is_animated_by_mouse_and_each_gesture_is_one_undo_step() {
        use kadr_core::animation::Interpolation;

        let (mut session, title) = session_with_a_title();
        let start_x = clip_of(&session, title)
            .animated_property(AnimatableProperty::PositionX)
            .constant_value;

        // The first keyframe, at the playhead on the title's first frame, holds
        // the current value: nothing moves yet.
        add_keyframe(&mut session, title, ClipValue::PositionX, seconds(1));
        assert_eq!(session.next_undo_label(), Some("addKeyframe"));
        let keyframes = keyframes_of(&session, title, AnimatableProperty::PositionX);
        assert_eq!(keyframes.len(), 1);
        assert_eq!(keyframes[0].time_offset, TimeSpan::ZERO);
        assert_eq!(keyframes[0].value, start_x);
        // Adding it again changes nothing and makes no undo step.
        let step_count = session.undo_history_labels().len();
        add_keyframe(&mut session, title, ClipValue::PositionX, seconds(1));
        assert_eq!(session.undo_history_labels().len(), step_count);

        // At the start, the title comes from the left; a second later it is in place.
        set_value_at(
            &mut session,
            title,
            ClipValue::PositionX,
            -600.0,
            seconds(1),
        );
        assert_eq!(session.next_undo_label(), Some("changePosition"));
        set_value_at(&mut session, title, ClipValue::PositionX, 0.0, seconds(2));
        let keyframes = keyframes_of(&session, title, AnimatableProperty::PositionX);
        assert_eq!(
            keyframes.iter().map(|it| it.value).collect::<Vec<_>>(),
            [-600.0, 0.0]
        );

        // Ease out, then a hand-drawn curve.
        apply(
            &mut session,
            EditRequest::SetKeyframeCurve {
                clip_id: title,
                value: ClipValue::PositionX,
                offset_ticks: 0,
                curve: KeyframeCurve::EaseOut,
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("changeKeyframeCurve"));
        let position_x = clip_of(&session, title).transform.position_x_in_pixels;
        assert_eq!(
            position_x.value_at(TimeSpan::from_milliseconds(500)),
            -150.0
        );
        let bezier = KeyframeCurve::Bezier {
            x1: 0.2,
            y1: 0.0,
            x2: 0.0,
            y2: 1.0,
        };
        apply(
            &mut session,
            EditRequest::SetKeyframeCurve {
                clip_id: title,
                value: ClipValue::PositionX,
                offset_ticks: 0,
                curve: bezier,
            },
        )
        .unwrap();
        let keyframes = keyframes_of(&session, title, AnimatableProperty::PositionX);
        assert!(matches!(
            keyframes[0].interpolation_to_next,
            Interpolation::CubicBezier(_)
        ));
        assert_eq!(
            KeyframeCurve::from(keyframes[0].interpolation_to_next),
            bezier
        );

        // Moving the arrival later keeps its value; undo puts it back.
        apply(
            &mut session,
            EditRequest::MoveKeyframe {
                clip_id: title,
                values: vec![ClipValue::PositionX],
                from_offset_ticks: TimeSpan::from_whole_seconds(1).ticks(),
                to_offset_ticks: TimeSpan::from_milliseconds(1_500).ticks(),
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("moveKeyframe"));
        let keyframes = keyframes_of(&session, title, AnimatableProperty::PositionX);
        assert_eq!(keyframes[1].time_offset, TimeSpan::from_milliseconds(1_500));
        assert_eq!(keyframes[1].value, 0.0);
        session.undo().unwrap();
        let keyframes = keyframes_of(&session, title, AnimatableProperty::PositionX);
        assert_eq!(keyframes[1].time_offset, TimeSpan::from_whole_seconds(1));
    }

    #[test]
    fn a_mark_on_the_timeline_moves_and_removes_every_keyframe_at_its_time() {
        let (mut session, title) = session_with_a_title();
        for value in [ClipValue::Opacity, ClipValue::Scale] {
            add_keyframe(&mut session, title, value, seconds(1));
            add_keyframe(&mut session, title, value, seconds(2));
        }
        add_keyframe(&mut session, title, ClipValue::Rotation, seconds(3));
        apply(
            &mut session,
            EditRequest::MoveKeyframe {
                clip_id: title,
                values: Vec::new(),
                from_offset_ticks: TimeSpan::from_whole_seconds(1).ticks(),
                to_offset_ticks: TimeSpan::from_milliseconds(1_200).ticks(),
            },
        )
        .unwrap();
        for property in [AnimatableProperty::Opacity, AnimatableProperty::Scale] {
            let keyframes = keyframes_of(&session, title, property);
            assert_eq!(keyframes[1].time_offset, TimeSpan::from_milliseconds(1_200));
        }
        assert_eq!(
            keyframes_of(&session, title, AnimatableProperty::Rotation)[0].time_offset,
            TimeSpan::from_whole_seconds(2)
        );

        // Changing the opacity there, then removing the mark: each value keeps
        // the value it had, the opacity keeps its keyframe at the start.
        set_value_at(&mut session, title, ClipValue::Opacity, 0.0, seconds(1));
        apply(
            &mut session,
            EditRequest::RemoveKeyframe {
                clip_id: title,
                values: Vec::new(),
                offset_ticks: TimeSpan::from_milliseconds(1_200).ticks(),
            },
        )
        .unwrap();
        assert_eq!(session.next_undo_label(), Some("removeKeyframe"));
        assert_eq!(
            keyframes_of(&session, title, AnimatableProperty::Scale).len(),
            1
        );
        assert_eq!(
            keyframes_of(&session, title, AnimatableProperty::Opacity).len(),
            1
        );
        session.undo().unwrap();
        assert_eq!(
            keyframes_of(&session, title, AnimatableProperty::Scale).len(),
            2
        );
    }

    #[test]
    fn removing_the_last_keyframe_keeps_the_value_on_screen() {
        let (mut session, title) = session_with_a_title();
        add_keyframe(&mut session, title, ClipValue::Scale, seconds(1));
        set_value_at(&mut session, title, ClipValue::Scale, 1.4, seconds(1));
        apply(
            &mut session,
            EditRequest::RemoveKeyframe {
                clip_id: title,
                values: vec![ClipValue::Scale],
                offset_ticks: 0,
            },
        )
        .unwrap();
        let scale = clip_of(&session, title).transform.scale_factor;
        assert!(!scale.is_animated());
        assert!((scale.constant_value - 1.4).abs() < 1e-6);
    }

    #[test]
    fn keyframe_gestures_outside_the_clip_or_onto_another_are_refused() {
        let (mut session, title) = session_with_a_title();
        let history_length = session.undo_history_labels().len();
        let refused = [
            // The playhead before the title, then on its end (already the next moment).
            EditRequest::AddKeyframe {
                clip_id: title,
                value: ClipValue::Opacity,
                time_ticks: seconds(0),
            },
            EditRequest::AddKeyframe {
                clip_id: title,
                value: ClipValue::Opacity,
                time_ticks: seconds(4),
            },
        ];
        for request in refused {
            assert!(apply(&mut session, request).is_err());
        }
        add_keyframe(&mut session, title, ClipValue::Opacity, seconds(1));
        add_keyframe(&mut session, title, ClipValue::Opacity, seconds(2));
        let onto_another = apply(
            &mut session,
            EditRequest::MoveKeyframe {
                clip_id: title,
                values: vec![ClipValue::Opacity],
                from_offset_ticks: 0,
                to_offset_ticks: TimeSpan::from_whole_seconds(1).ticks(),
            },
        );
        assert!(matches!(
            onto_another,
            Err(EditError::KeyframeAlreadyThere { .. })
        ));
        let past_the_end = apply(
            &mut session,
            EditRequest::MoveKeyframe {
                clip_id: title,
                values: vec![ClipValue::Opacity],
                from_offset_ticks: 0,
                to_offset_ticks: TimeSpan::from_whole_seconds(4).ticks(),
            },
        );
        assert!(matches!(
            past_the_end,
            Err(EditError::KeyframeOutsideClip { .. })
        ));
        // An animated value with no playhead given is refused, not made constant.
        let without_time = apply(
            &mut session,
            EditRequest::SetClipValue {
                clip_id: title,
                value: ClipValue::Opacity,
                amount: 0.3,
                time_ticks: None,
            },
        );
        assert!(matches!(
            without_time,
            Err(EditError::PropertyIsAnimated { .. })
        ));
        assert_eq!(session.undo_history_labels().len(), history_length + 2);
    }

    #[test]
    fn an_overlay_s_placement_reads_from_the_front_end_json() {
        let json = r#"{ "kind": "overlay", "startTicks": 10 }"#;
        let placement: MediaPlacement = serde_json::from_str(json).expect("it reads");
        assert!(matches!(
            placement,
            MediaPlacement::Overlay { start_ticks: 10 }
        ));
    }

    #[test]
    fn every_request_reads_from_the_front_end_json() {
        let requests = [
            r#"{ "type": "addMediaAt", "mediaId": 1, "trackId": null, "startTicks": 0 }"#,
            r#"{ "type": "moveClip", "clipId": 2, "trackId": 3, "startTicks": 10 }"#,
            r#"{ "type": "trimClip", "clipId": 2, "edge": "start", "timeTicks": 10 }"#,
            r#"{ "type": "splitClips", "clipIds": [], "timeTicks": 10 }"#,
            r#"{ "type": "removeClips", "clipIds": [2, 4] }"#,
            r#"{ "type": "moveClipToOverlay", "clipId": 2 }"#,
            r#"{ "type": "moveOverlayToMain", "clipId": 2, "beforeClipId": 4 }"#,
            r#"{ "type": "moveOverlayToMain", "clipId": 2, "beforeClipId": null }"#,
            r#"{ "type": "removeOverlay", "clipId": 2 }"#,
            r#"{ "type": "duplicateOverlay", "clipId": 2 }"#,
            r#"{ "type": "resetOverlayPicture", "clipId": 2 }"#,
            r#"{ "type": "setOverlaySpeed", "clipId": 2, "speed": 0.5 }"#,
            r#"{ "type": "setOverlaySpeedCurve", "clipId": 2, "preset": "hero" }"#,
            r#"{ "type": "setOverlaySpeedCurve", "clipId": 2 }"#,
            r#"{ "type": "setTrackMuted", "trackId": 3, "isMuted": true }"#,
            r#"{ "type": "setTrackHidden", "trackId": 3, "isHidden": false }"#,
            r#"{ "type": "removeTrack", "trackId": 3 }"#,
            r#"{ "type": "setAllTracksMuted", "isMuted": true }"#,
            r#"{ "type": "setSoundFades", "clipId": 2, "changes": { "fadeInTicks": 10 } }"#,
            r#"{ "type": "setSoundFades", "clipId": 2, "changes": { "fadeInTicks": 0, "fadeOutTicks": 20 } }"#,
            r#"{ "type": "extractAudio", "clipId": 2 }"#,
            r#"{ "type": "setCanvasSize", "width": 1080, "height": 1920 }"#,
            r#"{ "type": "setClipValue", "clipId": 2, "value": "positionX", "amount": -40.5 }"#,
            r#"{ "type": "setClipCrop", "clipId": 2, "changes": { "left": 0.1, "bottom": 0.2 } }"#,
            r#"{ "type": "resetClipPicture", "clipId": 2 }"#,
            r#"{ "type": "setClipSpeed", "clipId": 2, "speed": 1.5 }"#,
            r#"{ "type": "setClipDirection", "clipId": 2, "direction": "reversedWithoutSound" }"#,
            r#"{ "type": "setClipSpeedCurve", "clipId": 2, "preset": "flashIn" }"#,
            r#"{ "type": "setClipSpeedCurve", "clipId": 2, "points": [{ "position": 0, "speed": 1, "curve": "easeInOut" }, { "position": 1, "speed": 0.5, "curve": "linear" }] }"#,
            r#"{ "type": "setClipSpeedCurve", "clipId": 2 }"#,
            r#"{ "type": "setSpeedCurvePoint", "clipId": 2, "index": 1, "changes": { "speed": 2.5 } }"#,
            r#"{ "type": "addSpeedCurvePoint", "clipId": 2, "position": 0.5 }"#,
            r#"{ "type": "removeSpeedCurvePoint", "clipId": 2, "index": 0 }"#,
            r#"{ "type": "setClipColor", "clipId": 2, "changes": { "exposure": 0.3, "contrast": 1, "saturation": 1.2, "temperature": -0.1 } }"#,
            r#"{ "type": "setClipColor", "clipId": 2, "changes": { "saturation": 1.2 } }"#,
            r#"{ "type": "resetClipColor", "clipId": 2 }"#,
            r#"{ "type": "setClipColor", "clipId": 2, "changes": { "tint": 0.1, "hue": -20, "highlights": -0.2, "shadows": 0.3, "sharpen": 0.4, "vignette": 0.5, "vignetteSoftness": 0.6 } }"#,
            r#"{ "type": "setClipBlendMode", "clipId": 2, "blendMode": "difference" }"#,
            r##"{ "type": "setClipBackgroundFill", "clipId": 2, "changes": { "kind": "color", "color": "#1E1E1E" } }"##,
            r#"{ "type": "setClipBackgroundFill", "clipId": 2, "changes": { "kind": "none" } }"#,
            r##"{ "type": "setClipChromaKey", "clipId": 2, "changes": { "keyColor": "#00B140", "similarity": 0.3, "softness": 0.1, "spillSuppression": 0.5 } }"##,
            r#"{ "type": "removeClipChromaKey", "clipId": 2 }"#,
            r#"{ "type": "setClipLut", "clipId": 2, "changes": { "strength": 0.5 } }"#,
            r#"{ "type": "removeClipLut", "clipId": 2 }"#,
            r#"{ "type": "copySettingsToClips", "clipId": 2, "setting": "background" }"#,
            r##"{ "type": "setClipText", "clipId": 2, "changes": { "text": "Hi", "fontFamily": "Inter", "fontSize": 64, "color": "#ffffffff", "alignment": "center" } }"##,
            r#"{ "type": "setClipText", "clipId": 2, "changes": { "alignment": "right" } }"#,
            r#"{ "type": "addTitle", "startTicks": 0, "text": "Title", "style": "bigWord" }"#,
            r#"{ "type": "setSubtitleCue", "clipId": 2, "changes": { "text": "<i>Hi</i>" } }"#,
            r#"{ "type": "setSubtitleCue", "clipId": 2, "changes": { "startTicks": 10, "endTicks": 20 } }"#,
            r#"{ "type": "addSubtitleCue", "startTicks": 0, "trackId": null, "text": "New" }"#,
            r#"{ "type": "mergeSubtitleWithNext", "clipId": 2 }"#,
            r##"{ "type": "setSubtitleStyle", "trackId": 3, "changes": { "backdrop": "box", "backdropColor": "#000000B3", "placement": "top", "margin": 40, "maximumLineWidth": 0.9, "isBold": false } }"##,
            r#"{ "type": "setClipValue", "clipId": 2, "value": "opacity", "amount": 0.5, "timeTicks": 10 }"#,
            r#"{ "type": "addKeyframe", "clipId": 2, "value": "scale", "timeTicks": 10 }"#,
            r#"{ "type": "moveKeyframe", "clipId": 2, "values": [], "fromOffsetTicks": 0, "toOffsetTicks": 10 }"#,
            r#"{ "type": "setKeyframeCurve", "clipId": 2, "value": "positionX", "offsetTicks": 0, "curve": { "type": "easeOut" } }"#,
            r#"{ "type": "setKeyframeCurve", "clipId": 2, "value": "positionX", "offsetTicks": 0, "curve": { "type": "bezier", "x1": 0.2, "y1": 0, "x2": 0, "y2": 1 } }"#,
            r#"{ "type": "removeKeyframe", "clipId": 2, "values": ["opacity"], "offsetTicks": 0 }"#,
            r#"{ "type": "setTextAnimation", "clipId": 2, "edge": "start", "changes": { "kind": "typeOn" } }"#,
            r#"{ "type": "setTextAnimation", "clipId": 2, "edge": "end", "changes": { "kind": "slide", "direction": "up", "durationTicks": 10 } }"#,
            r#"{ "type": "setTextAnimation", "clipId": 2, "edge": "end", "changes": { "kind": "wordByWord" } }"#,
            r#"{ "type": "removeTextAnimation", "clipId": 2, "edge": "end" }"#,
            r#"{ "type": "setProjectSettings", "changes": { "frameRate": "23.976" } }"#,
            r##"{ "type": "setProjectSettings", "changes": { "backgroundColor": "#102030" } }"##,
        ];
        for json in requests {
            assert!(
                serde_json::from_str::<EditRequest>(json).is_ok(),
                "could not read {json}"
            );
        }
        let trim: EditRequest = serde_json::from_str(requests[2]).unwrap();
        assert!(matches!(
            trim,
            EditRequest::TrimClip {
                edge: TrimEdge::Start,
                ..
            }
        ));
        let alignment_only: EditRequest = serde_json::from_str(
            r#"{ "type": "setClipText", "clipId": 2, "changes": { "alignment": "right" } }"#,
        )
        .unwrap();
        assert_eq!(
            alignment_only,
            EditRequest::SetClipText {
                clip_id: ClipId::from_raw(2),
                changes: TextChanges {
                    alignment: Some(TextAlignmentChoice::Right),
                    ..TextChanges::default()
                },
            }
        );
    }

    #[test]
    fn a_misspelt_setting_is_refused_rather_than_ignored() {
        for json in [
            r#"{ "type": "setClipText", "clipId": 2, "changes": { "alignement": "left" } }"#,
            r#"{ "type": "setClipColor", "clipId": 2, "changes": { "exposition": 1 } }"#,
            r#"{ "type": "setClipBackgroundFill", "clipId": 2, "changes": { "strength": 0.5 } }"#,
            r##"{ "type": "setClipChromaKey", "clipId": 2, "changes": { "color": "#00FF00" } }"##,
            r#"{ "type": "setClipCrop", "clipId": 2, "changes": { "leftFraction": 0.1 } }"#,
            r#"{ "type": "setClipLut", "clipId": 2, "changes": { "intensity": 0.5 } }"#,
            // A file is only chosen through choose_clip_lut_file, which reads it first.
            r#"{ "type": "setClipLut", "clipId": 2, "changes": { "filePath": "C:/x.cube" } }"#,
            r#"{ "type": "setSubtitleCue", "clipId": 2, "changes": { "words": "Hi" } }"#,
            r#"{ "type": "setSubtitleStyle", "trackId": 3, "changes": { "backdrop": "shadow" } }"#,
            r#"{ "type": "setTextAnimation", "clipId": 2, "edge": "start", "changes": { "style": "fade" } }"#,
            r#"{ "type": "setProjectSettings", "changes": { "frameRate": "120" } }"#,
            r#"{ "type": "setProjectSettings", "changes": { "canvasWidth": 1280 } }"#,
            r#"{ "type": "setSoundFades", "clipId": 2, "changes": { "fadeIn": 10 } }"#,
        ] {
            assert!(
                serde_json::from_str::<EditRequest>(json).is_err(),
                "{json} was accepted"
            );
        }
    }
}
