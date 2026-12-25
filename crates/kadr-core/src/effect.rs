//! Effects applied to a clip: colour adjustment, colour LUT, chroma key,
//! sharpening, vignette, tracked blur and stabilisation on its picture;
//! equaliser, echo, reverb and pitch shift on its sound
//! ([`crate::sound_effect`]).
//!
//! Effects only *describe* what to do. Rendering them is the job of
//! `kadr-render`, reading LUT files the job of `kadr-engine`, computing the
//! tracked regions and the camera's path the job of `kadr-vision`, and computing
//! the sound effects the job of `kadr-media`'s `sound_processing`.
//!
//! Whatever the order of a clip's effects list, they apply in a fixed order
//! (decision record 0108): tracked blurs hide their areas on the source
//! picture, then the stabilisation moves the picture inside the layer's window;
//! once the picture is sampled, the sharpening, the chroma key, the colour
//! adjustments (in list order), the colour LUT and the vignette apply, in that
//! order.
//!
//! The sound effects apply in their own fixed order (see
//! [`crate::sound_effect`]).

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::color::Color;
use crate::ids::EffectId;
use crate::media_asset::PictureSize;
use crate::sound_effect::{Echo, Equalizer, PitchShift, Reverb};
use crate::time::{FrameRate, TimeSpan, Timestamp};

/// An effect attached to a clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    /// Identifier inside the project.
    pub id: EffectId,
    /// A disabled effect is kept but not rendered.
    pub is_enabled: bool,
    /// What the effect does.
    pub kind: EffectKind,
}

/// The different effects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EffectKind {
    /// Exposure, contrast, saturation and temperature.
    ColorAdjustment(ColorAdjustment),
    /// A look from a colour lookup table file (`.cube`), after the colour adjustments.
    ColorLut(ColorLut),
    /// Hides a moving region (usually a face) by following it through the clip.
    TrackedBlur(TrackedBlur),
    /// Steadies a shaky camera: its measured path, smoothed when the clip is drawn.
    Stabilization(Stabilization),
    /// Makes one colour transparent (a green screen), with its spill removed.
    ChromaKey(ChromaKey),
    /// Makes fine details crisper.
    Sharpen(Sharpen),
    /// Darkens the picture's corners.
    Vignette(Vignette),
    /// Boosts or cuts the sound's lows, middle and highs.
    Equalizer(Equalizer),
    /// Repeats the sound after a delay.
    Echo(Echo),
    /// Gives the sound a room.
    Reverb(Reverb),
    /// Raises or lowers the sound's pitch, keeping its length.
    PitchShift(PitchShift),
}

impl EffectKind {
    /// A short name for messages, for example `"tracked blur"`.
    pub fn display_name(&self) -> &'static str {
        match self {
            EffectKind::ColorAdjustment(_) => "colour adjustment",
            EffectKind::ColorLut(_) => "colour LUT",
            EffectKind::TrackedBlur(_) => "tracked blur",
            EffectKind::Stabilization(_) => "stabilisation",
            EffectKind::ChromaKey(_) => "chroma key",
            EffectKind::Sharpen(_) => "sharpening",
            EffectKind::Vignette(_) => "vignette",
            EffectKind::Equalizer(_) => "equaliser",
            EffectKind::Echo(_) => "echo",
            EffectKind::Reverb(_) => "reverb",
            EffectKind::PitchShift(_) => "pitch shift",
        }
    }

    /// Whether the effect needs pictures (it cannot apply to sound or text alone).
    pub fn needs_picture(&self) -> bool {
        match self {
            EffectKind::ColorAdjustment(_)
            | EffectKind::ColorLut(_)
            | EffectKind::TrackedBlur(_)
            | EffectKind::Stabilization(_)
            | EffectKind::ChromaKey(_)
            | EffectKind::Sharpen(_)
            | EffectKind::Vignette(_) => true,
            EffectKind::Equalizer(_)
            | EffectKind::Echo(_)
            | EffectKind::Reverb(_)
            | EffectKind::PitchShift(_) => false,
        }
    }

    /// Whether the effect changes the sound (it needs a clip with sound).
    pub fn is_sound_effect(&self) -> bool {
        match self {
            EffectKind::Equalizer(_)
            | EffectKind::Echo(_)
            | EffectKind::Reverb(_)
            | EffectKind::PitchShift(_) => true,
            EffectKind::ColorAdjustment(_)
            | EffectKind::ColorLut(_)
            | EffectKind::TrackedBlur(_)
            | EffectKind::Stabilization(_)
            | EffectKind::ChromaKey(_)
            | EffectKind::Sharpen(_)
            | EffectKind::Vignette(_) => false,
        }
    }

    /// Whether a clip takes at most one effect of this kind: a second
    /// stabilisation would steady twice, a second LUT, chroma key,
    /// sharpening or vignette would not be drawn, and a sound effect applies
    /// once, at its place in the sound effects' order.
    pub fn is_one_per_clip(&self) -> bool {
        match self {
            EffectKind::ColorAdjustment(_) | EffectKind::TrackedBlur(_) => false,
            EffectKind::ColorLut(_)
            | EffectKind::Stabilization(_)
            | EffectKind::ChromaKey(_)
            | EffectKind::Sharpen(_)
            | EffectKind::Vignette(_)
            | EffectKind::Equalizer(_)
            | EffectKind::Echo(_)
            | EffectKind::Reverb(_)
            | EffectKind::PitchShift(_) => true,
        }
    }
}

/// Colour correction. [`ColorAdjustment::NEUTRAL`] changes nothing.
///
/// The settings apply in this order (decision record 0108): exposure,
/// contrast, highlights and shadows, saturation, hue, temperature, tint.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColorAdjustment {
    /// Brightness change in photographic stops: +1 doubles the light, −1 halves it.
    pub exposure_in_stops: f32,
    /// Contrast multiplier: 1 unchanged, 0 flat grey, 2 strong.
    pub contrast_multiplier: f32,
    /// Saturation multiplier: 1 unchanged, 0 black and white, 2 vivid.
    pub saturation_multiplier: f32,
    /// White balance shift: negative is cooler (bluer), positive warmer (more orange).
    /// From −1 to 1.
    pub temperature_shift: f32,
    /// The other white balance axis: negative is greener, positive more
    /// magenta. From −1 to 1.
    pub tint_shift: f32,
    /// Turns every hue around the colour wheel (red towards yellow for
    /// positive angles), keeping brightness. From −180 to 180 degrees.
    pub hue_shift_in_degrees: f32,
    /// Brightens (positive) or darkens (negative) the light tones, leaving
    /// white and black where they are. From −1 to 1.
    pub highlights_shift: f32,
    /// Brightens (positive) or darkens (negative) the dark tones, leaving
    /// white and black where they are. From −1 to 1.
    pub shadows_shift: f32,
}

impl ColorAdjustment {
    /// No change at all.
    pub const NEUTRAL: Self = Self {
        exposure_in_stops: 0.0,
        contrast_multiplier: 1.0,
        saturation_multiplier: 1.0,
        temperature_shift: 0.0,
        tint_shift: 0.0,
        hue_shift_in_degrees: 0.0,
        highlights_shift: 0.0,
        shadows_shift: 0.0,
    };

    /// Whether the adjustment changes nothing at all.
    pub fn is_neutral(&self) -> bool {
        *self == Self::NEUTRAL
    }
}

/// Makes one colour transparent: classic colour keying (a green or blue
/// screen), no AI (decision record 0107).
///
/// A pixel is compared with the key colour by its **chroma** alone (BT.709
/// Cb and Cr, each from −0.5 to 0.5), so a shadow on the screen is keyed
/// like the lit screen. Pixels whose chroma is within `similarity` of the
/// key's become transparent; beyond it, they become opaque over `softness`.
/// Pixels just past that keep some of the screen's colour reflected on the
/// subject (the "spill"): `spill_suppression` removes that colour's part of
/// their chroma, keeping their brightness.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChromaKey {
    /// The colour made transparent, usually picked on the picture (its
    /// transparency is ignored).
    pub key_color: Color,
    /// How far from the key's chroma a colour is still made fully
    /// transparent, from 0 (only the exact chroma) to 1 (almost every colour).
    pub similarity: f32,
    /// Over how much more chroma distance the edge goes from transparent to
    /// opaque, from 0 (a hard edge) to 1.
    pub softness: f32,
    /// How much of the key's colour is removed from the pixels near it, from
    /// 0 (none) to 1 (all of it, over a wide band of colours).
    pub spill_suppression: f32,
}

impl ChromaKey {
    /// The similarity new keys get: a well-lit green screen's shadows and
    /// folds stay within it, while greys (about 0.36 away from a green or
    /// blue screen's chroma) stay opaque with the default softness.
    pub const DEFAULT_SIMILARITY: f32 = 0.2;
    /// The softness new keys get.
    pub const DEFAULT_SOFTNESS: f32 = 0.1;
    /// The spill suppression new keys get.
    pub const DEFAULT_SPILL_SUPPRESSION: f32 = 0.5;

    /// A key for `key_color` with the settings that suit a well-lit screen.
    pub fn for_color(key_color: Color) -> Self {
        Self {
            key_color,
            similarity: Self::DEFAULT_SIMILARITY,
            softness: Self::DEFAULT_SOFTNESS,
            spill_suppression: Self::DEFAULT_SPILL_SUPPRESSION,
        }
    }
}

/// Makes fine details crisper by strengthening the difference between each
/// pixel's brightness and its neighbours' (an unsharp mask on brightness only,
/// so colours do not fringe).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sharpen {
    /// From 0 (unchanged) to 1 (strong).
    pub amount: f32,
}

/// Darkens the corners of the clip's picture (what its crop keeps).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Vignette {
    /// How dark the corners become, from 0 (unchanged) to 1 (black).
    pub amount: f32,
    /// Where the darkening starts: 0 near the edges (a narrow, sharp
    /// vignette), 1 from the centre (a wide, gradual one).
    pub softness: f32,
}

impl Vignette {
    /// The softness new vignettes get.
    pub const DEFAULT_SOFTNESS: f32 = 0.5;
}

/// A look from a colour lookup table (LUT) in the `.cube` format, the format
/// DaVinci Resolve, Premiere and most grading tools export.
///
/// Only the path is stored, never the table: a 33 × 33 × 33 table holds 35 937
/// colours, and every change of the project is kept in the undo history and
/// saved. Reading and checking the file is the engine's job (a moved file must
/// not make the project impossible to open); the rules only check that the
/// path names a `.cube` file and that the strength is between 0 and 1.
///
/// It applies after the clip's colour adjustments, whatever the order of the
/// effects list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorLut {
    /// Where the `.cube` file is, as a full path.
    pub file_path: PathBuf,
    /// How much of the look is applied: 0 keeps the picture as the colour
    /// adjustments leave it, 1 applies the LUT fully.
    pub strength_fraction: f32,
}

impl ColorLut {
    /// The extension of LUT files, without the dot.
    pub const FILE_EXTENSION: &'static str = "cube";

    /// The LUT of `file_path`, fully applied.
    pub fn at_full_strength(file_path: impl Into<PathBuf>) -> Self {
        Self {
            file_path: file_path.into(),
            strength_fraction: 1.0,
        }
    }
}

/// Hides a region that moves, such as a face, by following it frame after frame.
///
/// The region is chosen by the user (or by Claude looking at a frame) and then
/// followed by the classic tracker of `kadr-vision`. The result is a list of
/// [`RegionSample`]s indexed by **source time**, so the blur stays on the face
/// even if the clip is trimmed, split or moved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackedBlur {
    /// How the region is hidden.
    pub style: BlurStyle,
    /// Shape of the hidden area.
    pub shape: BlurShape,
    /// Extra space around the tracked region, as a percentage of its size.
    /// Better to hide too much than to reveal a face.
    pub margin_in_percent: f32,
    /// Width of the soft transition at the edge of the hidden area.
    pub edge_softness_in_pixels: f32,
    /// Where the region is over time, sorted by source time (empty until tracked).
    /// Shared, never changed in place: a clip is copied at each change of it, and
    /// half an hour of blur is 54,000 samples (decision record 0076).
    pub region_samples: Arc<[RegionSample]>,
    /// Boxes placed by hand, in strictly increasing source time (decision
    /// record 0130): on its frame the blur is exactly there, and the tracked
    /// path around it is shifted towards it ([`TrackedBlur::region_shown_at`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hand_placed_boxes: Vec<HandPlacedBox>,
    /// Where the blur hides nothing, in increasing source time, never
    /// overlapping (decision record 0130): the face has left the picture.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub off_stretches: Vec<BlurOffStretch>,
}

impl TrackedBlur {
    /// A gaussian-blurred ellipse with a 20 % margin, before any tracking.
    pub fn with_default_style() -> Self {
        Self {
            style: BlurStyle::GaussianBlur {
                radius_in_pixels: 30.0,
            },
            shape: BlurShape::Ellipse,
            margin_in_percent: 20.0,
            edge_softness_in_pixels: 8.0,
            region_samples: Arc::from([]),
            hand_placed_boxes: Vec::new(),
            off_stretches: Vec::new(),
        }
    }

    /// Whether the blur hides nothing at `source_time`: the moment is in one
    /// of its stretches without blur.
    pub fn is_off_at(&self, source_time: Timestamp) -> bool {
        self.off_stretches
            .iter()
            .any(|stretch| stretch.contains(source_time))
    }

    /// The box placed by hand on the frame of a video at `frame_rate` that
    /// shows `source_time` (without a frame rate, only a box at exactly that
    /// time).
    pub fn hand_placed_box_on_frame_of(
        &self,
        source_time: Timestamp,
        frame_rate: Option<FrameRate>,
    ) -> Option<&HandPlacedBox> {
        self.hand_placed_boxes
            .iter()
            .find(|placed| match frame_rate {
                Some(frame_rate) => {
                    frame_rate.frame_index_at(placed.source_time)
                        == frame_rate.frame_index_at(source_time)
                }
                None => placed.source_time == source_time,
            })
    }

    /// This blur with `placed` as its box placed by hand on its frame (at
    /// `frame_rate`), replacing any box already on that frame.
    pub fn with_hand_placed_box(
        &self,
        placed: HandPlacedBox,
        frame_rate: FrameRate,
    ) -> TrackedBlur {
        let mut changed = self.without_hand_placed_box_on_frame_of(placed.source_time, frame_rate);
        let index = changed
            .hand_placed_boxes
            .partition_point(|other| other.source_time < placed.source_time);
        changed.hand_placed_boxes.insert(index, placed);
        changed
    }

    /// This blur without the box placed by hand on the frame (at `frame_rate`)
    /// that shows `source_time`, if there is one.
    pub fn without_hand_placed_box_on_frame_of(
        &self,
        source_time: Timestamp,
        frame_rate: FrameRate,
    ) -> TrackedBlur {
        let frame = frame_rate.frame_index_at(source_time);
        let mut changed = self.clone();
        changed
            .hand_placed_boxes
            .retain(|placed| frame_rate.frame_index_at(placed.source_time) != frame);
        changed
    }

    /// This blur hiding (`is_shown`) or not hiding the face from the frame
    /// `frame` on, in the direction the clip plays its file, up to where the
    /// blur already changes: the next stretch without blur when turning it
    /// off, the end of the stretch the frame is in when turning it back on.
    /// Unchanged when the blur already is so on that frame.
    pub fn shown_from(
        &self,
        frame: SourceFrame,
        is_shown: bool,
        direction: SourceDirection,
    ) -> TrackedBlur {
        if self.is_off_at(frame.start) != is_shown {
            return self.clone();
        }
        let mut changed = self.clone();
        let stretches = &mut changed.off_stretches;
        match (is_shown, direction) {
            (false, SourceDirection::Forward) => {
                match stretches
                    .iter_mut()
                    .find(|stretch| stretch.start_source_time > frame.start)
                {
                    Some(next) => next.start_source_time = frame.start,
                    None => stretches.push(BlurOffStretch {
                        start_source_time: frame.start,
                        end_source_time: None,
                    }),
                }
            }
            (false, SourceDirection::Backward) => {
                match stretches.iter_mut().rev().find(|stretch| {
                    stretch
                        .end_source_time
                        .is_some_and(|end| end <= frame.start)
                }) {
                    Some(previous) => previous.end_source_time = Some(frame.end),
                    None => stretches.insert(
                        0,
                        BlurOffStretch {
                            start_source_time: Timestamp::ZERO,
                            end_source_time: Some(frame.end),
                        },
                    ),
                }
            }
            (true, direction) => {
                if let Some(index) = stretches
                    .iter()
                    .position(|stretch| stretch.contains(frame.start))
                {
                    let stretch = &mut stretches[index];
                    match direction {
                        SourceDirection::Forward => stretch.end_source_time = Some(frame.start),
                        SourceDirection::Backward => stretch.start_source_time = frame.end,
                    }
                    if stretch
                        .end_source_time
                        .is_some_and(|end| end <= stretch.start_source_time)
                    {
                        stretches.remove(index);
                    }
                }
            }
        }
        // Stretches that now touch become one.
        changed.with_off_stretches_added(&[])
    }

    /// This blur hiding nothing in `added` as well, stretches that touch or
    /// overlap merged into one.
    pub fn with_off_stretches_added(&self, added: &[BlurOffStretch]) -> TrackedBlur {
        let mut all: Vec<BlurOffStretch> =
            self.off_stretches.iter().chain(added).copied().collect();
        all.sort_by_key(|stretch| stretch.start_source_time);
        let mut merged: Vec<BlurOffStretch> = Vec::with_capacity(all.len());
        for stretch in all {
            match merged.last_mut() {
                Some(last)
                    if last
                        .end_source_time
                        .is_none_or(|end| stretch.start_source_time <= end) =>
                {
                    last.end_source_time = match (last.end_source_time, stretch.end_source_time) {
                        (Some(first), Some(second)) => Some(first.max(second)),
                        _ => None,
                    };
                }
                _ => merged.push(stretch),
            }
        }
        TrackedBlur {
            off_stretches: merged,
            ..self.clone()
        }
    }

    /// Where the region is at `source_time`, interpolated between the two
    /// nearest samples, with the confidence of the less sure of the two.
    /// Before the first sample or after the last one, the nearest sample is kept,
    /// with its confidence: those frames were never analysed, and what a frame
    /// shows there is [`TrackedBlur::region_shown_at`]. `None` without samples.
    pub fn region_at(&self, source_time: Timestamp) -> Option<(PixelRegion, TrackingConfidence)> {
        let samples = &self.region_samples;
        let index_of_next = samples.partition_point(|sample| sample.source_time <= source_time);
        let (previous, next) = match (
            index_of_next
                .checked_sub(1)
                .and_then(|index| samples.get(index)),
            samples.get(index_of_next),
        ) {
            (Some(previous), Some(next)) => (previous, next),
            (Some(only), None) | (None, Some(only)) => return Some((only.region, only.confidence)),
            (None, None) => return None,
        };
        let elapsed = source_time.span_since(previous.source_time)?;
        let between = next.source_time.span_since(previous.source_time)?;
        let fraction = elapsed.fraction_of(between) as f32;
        Some((
            previous.region.interpolated_towards(&next.region, fraction),
            previous.confidence.least_sure(next.confidence),
        ))
    }

    /// The region on the frame of a video at `frame_rate` that shows
    /// `source_time`, and how sure the blur is there: what the preview draws
    /// and the render hides. On the frames the samples span, as
    /// [`TrackedBlur::region_at`] gives it. A frame before the first sample's
    /// or after the last sample's was never analysed: the clip shows it since
    /// the blur was made (a transition set or made longer beside it, the clip
    /// made longer). The nearest sample's region is held there (better to hide
    /// too much than to reveal a face), and it is **lost**, whatever that
    /// sample says, since the face may have moved. A time inside the last
    /// sample's own frame is that frame, which was analysed. Without a frame
    /// rate (a file that gave none), only times before the first sample are
    /// known to be on other frames. `None` without samples.
    ///
    /// Boxes placed by hand (decision record 0130) pin that path: on a box's
    /// frame the region is the box, confident; elsewhere the path is shifted
    /// by the difference between the boxes and the path on their frames, the
    /// shift going in a straight line from one pin to the next. The first
    /// selection and the corrections are pins with no shift; before the first
    /// pin and after the last, its shift stays.
    pub fn region_shown_at(
        &self,
        source_time: Timestamp,
        frame_rate: Option<FrameRate>,
    ) -> Option<(PixelRegion, TrackingConfidence)> {
        let (tracked, confidence) = self.tracked_region_shown_at(source_time, frame_rate)?;
        if self.hand_placed_boxes.is_empty() {
            return Some((tracked, confidence));
        }
        if let Some(placed) = self.hand_placed_box_on_frame_of(source_time, frame_rate) {
            return Some((placed.region, TrackingConfidence::Confident));
        }
        let shift = self.hand_placed_shift_at(source_time, frame_rate);
        Some((shift.applied_to(&tracked), confidence))
    }

    /// How the boxes placed by hand shift the tracked path at `source_time`.
    fn hand_placed_shift_at(
        &self,
        source_time: Timestamp,
        frame_rate: Option<FrameRate>,
    ) -> RegionShift {
        let pins = self.pins(frame_rate);
        let index_of_next = pins.partition_point(|(time, _)| *time <= source_time);
        let previous = index_of_next
            .checked_sub(1)
            .and_then(|index| pins.get(index));
        match (previous, pins.get(index_of_next)) {
            (Some((previous_time, previous_shift)), Some((next_time, next_shift))) => {
                let fraction = source_time
                    .span_since(*previous_time)
                    .zip(next_time.span_since(*previous_time))
                    .map_or(0.0, |(elapsed, between)| {
                        elapsed.fraction_of(between) as f32
                    });
                previous_shift.mixed_with(*next_shift, fraction)
            }
            (Some((_, only)), None) | (None, Some((_, only))) => *only,
            (None, None) => RegionShift::NONE,
        }
    }

    /// The moments the shown path is pinned to, in time order, with the shift
    /// each asks for: the boxes placed by hand, and the samples someone placed
    /// (the selection, the corrections) with no shift, unless a box is on
    /// their frame.
    fn pins(&self, frame_rate: Option<FrameRate>) -> Vec<(Timestamp, RegionShift)> {
        let mut pins: Vec<(Timestamp, RegionShift)> = self
            .hand_placed_boxes
            .iter()
            .filter_map(|placed| {
                let (tracked, _) = self.tracked_region_shown_at(placed.source_time, frame_rate)?;
                Some((
                    placed.source_time,
                    RegionShift::between(&tracked, &placed.region),
                ))
            })
            .collect();
        pins.extend(
            self.region_samples
                .iter()
                .filter(|sample| sample.origin != RegionSampleOrigin::Tracker)
                .filter(|sample| {
                    self.hand_placed_box_on_frame_of(sample.source_time, frame_rate)
                        .is_none()
                })
                .map(|sample| (sample.source_time, RegionShift::NONE)),
        );
        pins.sort_by_key(|(time, _)| *time);
        pins
    }

    /// [`TrackedBlur::region_shown_at`] without the boxes placed by hand: the
    /// tracker's path, held past its samples.
    fn tracked_region_shown_at(
        &self,
        source_time: Timestamp,
        frame_rate: Option<FrameRate>,
    ) -> Option<(PixelRegion, TrackingConfidence)> {
        let (first, last) = (self.region_samples.first()?, self.region_samples.last()?);
        let (is_before_first, is_after_last) = match frame_rate {
            Some(frame_rate) => {
                let frame_index = frame_rate.frame_index_at(source_time);
                (
                    frame_index < frame_rate.frame_index_at(first.source_time),
                    frame_index > frame_rate.frame_index_at(last.source_time),
                )
            }
            None => (source_time < first.source_time, false),
        };
        if is_before_first {
            Some((first.region, TrackingConfidence::Lost))
        } else if is_after_last {
            Some((last.region, TrackingConfidence::Lost))
        } else {
            self.region_at(source_time)
        }
    }

    /// The area to hide on the frame of a video at `frame_rate` that shows
    /// `source_time`: the region [`TrackedBlur::region_shown_at`] gives, grown
    /// by the margin, and by half as much again where the blur is not
    /// confident (frames it never analysed included). `None` in a stretch
    /// without blur.
    pub fn hidden_area_at(
        &self,
        source_time: Timestamp,
        frame_rate: Option<FrameRate>,
    ) -> Option<PixelRegion> {
        if self.is_off_at(source_time) {
            return None;
        }
        let (region, confidence) = self.region_shown_at(source_time, frame_rate)?;
        let margin_in_percent = match confidence {
            TrackingConfidence::Confident => self.margin_in_percent,
            TrackingConfidence::Uncertain | TrackingConfidence::Lost => {
                self.margin_in_percent * UNSURE_MARGIN_FACTOR
            }
        };
        Some(region.grown_by_percent(margin_in_percent))
    }

    /// The blur reduced to the samples [`TrackedBlur::region_shown_at`] reads
    /// at `source_time`: the last one at or before it and the first one after
    /// it (a sample's own time takes the less sure of it and the next one). A
    /// freeze frame, which shows only that moment, keeps this copy (decision
    /// record 0097): it draws and hides exactly the same there, without the
    /// rest of the clip's ranges to check.
    ///
    /// With boxes placed by hand, the kept samples are shifted as the boxes
    /// shift them, and a sample at `source_time` holds the region shown there:
    /// the copy needs no boxes. Its stretches without blur are kept.
    pub fn reduced_to_moment(&self, source_time: Timestamp) -> TrackedBlur {
        let samples = &self.region_samples;
        let index_of_next = samples.partition_point(|sample| sample.source_time <= source_time);
        let kept = index_of_next.saturating_sub(1)..(index_of_next + 1).min(samples.len());
        let mut region_samples = samples[kept].to_vec();
        if !self.hand_placed_boxes.is_empty() {
            for sample in &mut region_samples {
                if let Some((region, _)) = self.region_shown_at(sample.source_time, None) {
                    sample.region = region;
                }
            }
            if let Some((region, confidence)) = self.region_shown_at(source_time, None) {
                let moment = RegionSample {
                    source_time,
                    region,
                    confidence,
                    origin: RegionSampleOrigin::ManualCorrection,
                };
                match region_samples
                    .iter()
                    .position(|sample| sample.source_time >= source_time)
                {
                    Some(index) if region_samples[index].source_time == source_time => {
                        region_samples[index] = moment;
                    }
                    Some(index) => region_samples.insert(index, moment),
                    None => region_samples.push(moment),
                }
            }
        }
        TrackedBlur {
            style: self.style,
            shape: self.shape,
            margin_in_percent: self.margin_in_percent,
            edge_softness_in_pixels: self.edge_softness_in_pixels,
            region_samples: region_samples.into(),
            hand_placed_boxes: Vec::new(),
            off_stretches: self.off_stretches.clone(),
        }
    }

    /// The stretches of samples where the tracker was not confident, in time
    /// order: what the timeline highlights and what Claude checks.
    pub fn unsure_ranges(&self) -> Vec<UnsureRange> {
        let mut ranges = Vec::new();
        let mut current: Option<UnsureRange> = None;
        for sample in self.region_samples.iter() {
            if sample.confidence == TrackingConfidence::Confident {
                ranges.extend(current.take());
                continue;
            }
            current = Some(match current {
                Some(range) => UnsureRange {
                    last_source_time: sample.source_time,
                    confidence: range.confidence.least_sure(sample.confidence),
                    ..range
                },
                None => UnsureRange {
                    first_source_time: sample.source_time,
                    last_source_time: sample.source_time,
                    confidence: sample.confidence,
                },
            });
        }
        ranges.extend(current);
        ranges
    }
}

/// A stretch of a tracked blur where the tracker was not confident, or of a
/// stabilisation's camera path where the motion could not be measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsureRange {
    /// Source time of the first unsure sample.
    pub first_source_time: Timestamp,
    /// Source time of the last unsure sample.
    pub last_source_time: Timestamp,
    /// The least sure confidence in the stretch: uncertain or lost.
    pub confidence: TrackingConfidence,
}

/// A box placed by hand on one frame of a tracked blur (decision record 0130):
/// the blur is exactly there on that frame, and the tracked path around it is
/// shifted towards it ([`TrackedBlur::region_shown_at`]). The tracker's own
/// samples are kept as they are: removing the box gives the tracked path back.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HandPlacedBox {
    /// The start of the frame it is on, in the source file's time.
    pub source_time: Timestamp,
    /// Where the region is on that frame.
    pub region: PixelRegion,
}

/// A stretch of the source where a tracked blur hides nothing (decision record
/// 0130): the face has left the picture, and the user said so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlurOffStretch {
    /// Where it starts, in the source file's time (included).
    pub start_source_time: Timestamp,
    /// Where it ends (excluded); `None` to the end of the file.
    pub end_source_time: Option<Timestamp>,
}

/// One frame of a video, in its file's time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceFrame {
    /// Where the frame starts.
    pub start: Timestamp,
    /// Where the next frame starts.
    pub end: Timestamp,
}

impl SourceFrame {
    /// The frame of a video at `frame_rate` that shows `source_time`.
    pub fn showing(source_time: Timestamp, frame_rate: FrameRate) -> SourceFrame {
        let index = frame_rate.frame_index_at(source_time);
        SourceFrame {
            start: frame_rate.timestamp_of_frame(index),
            end: frame_rate.timestamp_of_frame(index + 1),
        }
    }
}

/// Which way a clip plays its file: "from here" goes the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceDirection {
    /// From earlier to later moments of the file.
    Forward,
    /// From later to earlier moments (a reversed clip).
    Backward,
}

impl BlurOffStretch {
    /// Whether `source_time` is in the stretch.
    pub fn contains(&self, source_time: Timestamp) -> bool {
        self.start_source_time <= source_time
            && self.end_source_time.is_none_or(|end| source_time < end)
    }
}

/// How a box placed by hand moves the tracked region: its centre by an offset,
/// its size by a factor, so a box keeps fitting a face the tracker sees grow.
#[derive(Debug, Clone, Copy, PartialEq)]
struct RegionShift {
    centre_offset_x_in_pixels: f32,
    centre_offset_y_in_pixels: f32,
    width_factor: f32,
    height_factor: f32,
}

impl RegionShift {
    /// No change.
    const NONE: RegionShift = RegionShift {
        centre_offset_x_in_pixels: 0.0,
        centre_offset_y_in_pixels: 0.0,
        width_factor: 1.0,
        height_factor: 1.0,
    };

    /// The shift that takes `tracked` to `placed`.
    fn between(tracked: &PixelRegion, placed: &PixelRegion) -> RegionShift {
        let factor = |placed: f32, tracked: f32| {
            if tracked > 0.0 { placed / tracked } else { 1.0 }
        };
        let (tracked_x, tracked_y) = centre_of(tracked);
        let (placed_x, placed_y) = centre_of(placed);
        RegionShift {
            centre_offset_x_in_pixels: placed_x - tracked_x,
            centre_offset_y_in_pixels: placed_y - tracked_y,
            width_factor: factor(placed.width_in_pixels, tracked.width_in_pixels),
            height_factor: factor(placed.height_in_pixels, tracked.height_in_pixels),
        }
    }

    /// The shift `fraction` of the way to `other` (0 = this one, 1 = `other`).
    fn mixed_with(self, other: RegionShift, fraction: f32) -> RegionShift {
        let mix = |from: f32, to: f32| from + (to - from) * fraction;
        RegionShift {
            centre_offset_x_in_pixels: mix(
                self.centre_offset_x_in_pixels,
                other.centre_offset_x_in_pixels,
            ),
            centre_offset_y_in_pixels: mix(
                self.centre_offset_y_in_pixels,
                other.centre_offset_y_in_pixels,
            ),
            width_factor: mix(self.width_factor, other.width_factor),
            height_factor: mix(self.height_factor, other.height_factor),
        }
    }

    /// `region` moved and resized by this shift.
    fn applied_to(self, region: &PixelRegion) -> PixelRegion {
        let (centre_x, centre_y) = centre_of(region);
        let width = region.width_in_pixels * self.width_factor;
        let height = region.height_in_pixels * self.height_factor;
        PixelRegion {
            left_in_pixels: centre_x + self.centre_offset_x_in_pixels - width / 2.0,
            top_in_pixels: centre_y + self.centre_offset_y_in_pixels - height / 2.0,
            width_in_pixels: width,
            height_in_pixels: height,
        }
    }
}

/// The centre of `region`, in pixels.
fn centre_of(region: &PixelRegion) -> (f32, f32) {
    (
        region.left_in_pixels + region.width_in_pixels / 2.0,
        region.top_in_pixels + region.height_in_pixels / 2.0,
    )
}

/// How much the margin grows where the tracker was not confident.
const UNSURE_MARGIN_FACTOR: f32 = 1.5;

/// How a region is hidden.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BlurStyle {
    /// Soft blur.
    GaussianBlur {
        /// Blur strength.
        radius_in_pixels: f32,
    },
    /// Big square pixels.
    Pixelate {
        /// Size of each square.
        block_size_in_pixels: u32,
    },
    /// A plain colour over the region.
    SolidFill {
        /// The colour of the mask.
        color: Color,
    },
}

/// Shape of the hidden area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlurShape {
    /// Follows the tracked box exactly.
    Rectangle,
    /// An ellipse inside the tracked box, closer to the shape of a face.
    Ellipse,
}

/// A rectangle in the pixels of the **source** picture. Origin at the top-left
/// corner, x to the right, y downwards. Fractions allow smooth sub-pixel motion.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PixelRegion {
    /// Distance from the left edge of the picture.
    pub left_in_pixels: f32,
    /// Distance from the top edge of the picture.
    pub top_in_pixels: f32,
    /// Width of the region.
    pub width_in_pixels: f32,
    /// Height of the region.
    pub height_in_pixels: f32,
}

impl PixelRegion {
    /// Whether every number is finite and the size is positive.
    pub fn is_well_formed(&self) -> bool {
        let all_finite = [
            self.left_in_pixels,
            self.top_in_pixels,
            self.width_in_pixels,
            self.height_in_pixels,
        ]
        .iter()
        .all(|value| value.is_finite());
        all_finite && self.width_in_pixels > 0.0 && self.height_in_pixels > 0.0
    }

    /// The region `fraction` of the way to `target` (0 = this one, 1 = `target`).
    pub fn interpolated_towards(&self, target: &PixelRegion, fraction: f32) -> PixelRegion {
        let mix = |from: f32, to: f32| from + (to - from) * fraction;
        PixelRegion {
            left_in_pixels: mix(self.left_in_pixels, target.left_in_pixels),
            top_in_pixels: mix(self.top_in_pixels, target.top_in_pixels),
            width_in_pixels: mix(self.width_in_pixels, target.width_in_pixels),
            height_in_pixels: mix(self.height_in_pixels, target.height_in_pixels),
        }
    }

    /// The same region, wider and taller by `percent` of its size, around the same centre.
    pub fn grown_by_percent(&self, percent: f32) -> PixelRegion {
        let growth_factor = 1.0 + percent / 100.0;
        let (new_width, new_height) = (
            self.width_in_pixels * growth_factor,
            self.height_in_pixels * growth_factor,
        );
        PixelRegion {
            left_in_pixels: self.left_in_pixels - (new_width - self.width_in_pixels) / 2.0,
            top_in_pixels: self.top_in_pixels - (new_height - self.height_in_pixels) / 2.0,
            width_in_pixels: new_width,
            height_in_pixels: new_height,
        }
    }
}

/// How sure the tracker was about a region.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackingConfidence {
    /// The region was clearly found.
    Confident,
    /// The region was probably found; the margin is widened and the range is
    /// highlighted on the timeline for the user to check.
    Uncertain,
    /// The region was lost (hidden or out of frame); the user should check it.
    Lost,
}

impl TrackingConfidence {
    /// The less sure of two confidences.
    pub fn least_sure(self, other: TrackingConfidence) -> TrackingConfidence {
        let rank = |confidence| match confidence {
            TrackingConfidence::Confident => 0,
            TrackingConfidence::Uncertain => 1,
            TrackingConfidence::Lost => 2,
        };
        if rank(other) > rank(self) {
            other
        } else {
            self
        }
    }
}

/// Who decided where a region is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionSampleOrigin {
    /// The region the tracking started from.
    UserSelection,
    /// Computed by the tracker.
    Tracker,
    /// Moved or resized by hand afterwards.
    ManualCorrection,
}

/// Where the tracked region is at one moment of the source file.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RegionSample {
    /// The moment, in the source file's time.
    pub source_time: Timestamp,
    /// The region at that moment.
    pub region: PixelRegion,
    /// How sure the tracker was.
    pub confidence: TrackingConfidence,
    /// Who placed it.
    pub origin: RegionSampleOrigin,
}

/// Steadies a shaky camera.
///
/// The analysis (`kadr-engine`, with the algorithms of `kadr-vision`) measures
/// how the camera moved from one frame to the next and stores the **raw**
/// cumulative path: one [`CameraPathSample`] per analysed frame, indexed by
/// **source time** like the tracked blur's regions. The path is smoothed when
/// the clip is drawn, so changing the smoothing needs no new analysis, and a
/// split, a trim or a speed change never changes how a frame is corrected.
///
/// The analysis covers the clip's source range and a margin around it. Frames
/// outside the analysed part keep no correction (they are only enlarged by the
/// zoom); [`Stabilization::covers`] tells whether a range was analysed.
///
/// The path is shared, not copied, by splits and undo records (an hour of
/// video at 60 fps holds 216 000 samples); comparing two stabilisations
/// compares the paths' contents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stabilization {
    /// Standard deviation of the Gaussian smoothing the camera's path, in
    /// seconds of the source file. From
    /// [`Stabilization::MINIMUM_SMOOTHING_IN_SECONDS`] to
    /// [`Stabilization::MAXIMUM_SMOOTHING_IN_SECONDS`].
    pub smoothing_in_seconds: f32,
    /// How much the steadied picture is enlarged so its moving edges stay
    /// outside the frame (1 = not enlarged, at most
    /// [`Stabilization::MAXIMUM_ZOOM_FACTOR`]). Derived from the path and the
    /// smoothing by `kadr-engine`, never set by hand; the renderer never shows
    /// an edge, even if it is stale.
    pub zoom_factor: f32,
    /// Size of the pictures the path was measured in (the file's picture size),
    /// in pixels.
    pub analysed_picture_size: PictureSize,
    /// The camera's measured path: one sample per analysed frame, in strictly
    /// increasing source time, never empty. Never simplified or interpolated:
    /// the small motions it would drop are the shake itself.
    pub camera_path: Arc<[CameraPathSample]>,
}

/// Frame starts are rounded up to whole ticks (`FrameRate::timestamp_of_frame`),
/// so two spacings of the same frame rate can differ by one tick: the end of the
/// last analysed frame, estimated from the last spacing, can be a tick early.
const FRAME_START_ROUNDING: TimeSpan = TimeSpan::from_ticks(1);

impl Stabilization {
    /// The smoothing of a new stabilisation, in seconds.
    pub const DEFAULT_SMOOTHING_IN_SECONDS: f32 = 0.5;
    /// The lightest smoothing, in seconds.
    pub const MINIMUM_SMOOTHING_IN_SECONDS: f32 = 0.1;
    /// The strongest smoothing, in seconds.
    pub const MAXIMUM_SMOOTHING_IN_SECONDS: f32 = 10.0;
    /// The zoom factor of a picture that is not enlarged.
    pub const MINIMUM_ZOOM_FACTOR: f32 = 1.0;
    /// The largest enlargement: a shake needing more is only partly corrected.
    pub const MAXIMUM_ZOOM_FACTOR: f32 = 1.2;
    /// The smallest size a camera path sample may have, relative to the first frame.
    pub const MINIMUM_PATH_SCALE_FACTOR: f32 = 0.25;
    /// The largest size a camera path sample may have, relative to the first frame.
    pub const MAXIMUM_PATH_SCALE_FACTOR: f32 = 4.0;

    /// The index of the sample whose frame shows at `source_time`: the last
    /// sample at or before it (the decoder's rule), or the first sample for a
    /// time before the path starts. Never interpolated: a frame shown twice (a
    /// slowed-down clip) gets the same correction twice. 0 for an empty path.
    pub fn sample_index_at(&self, source_time: Timestamp) -> usize {
        self.camera_path
            .partition_point(|sample| sample.source_time <= source_time)
            .saturating_sub(1)
    }

    /// The moment to decode to show `source_time`: inside the analysed part
    /// (from the first sample to the end of the last sample's frame), the time
    /// of the sample whose frame shows then; outside it, `source_time` itself.
    ///
    /// The analysis decoded each frame at its sample's time, so decoding at the
    /// same time shows exactly the frame that was measured, even in files whose
    /// frames are not evenly spaced.
    pub fn frame_time_for(&self, source_time: Timestamp) -> Timestamp {
        let (first_time, _) = self.analysed_range();
        let is_inside = self
            .analysed_end()
            .is_some_and(|analysed_end| first_time <= source_time && source_time < analysed_end);
        if !is_inside {
            return source_time;
        }
        self.camera_path
            .get(self.sample_index_at(source_time))
            .map_or(source_time, |sample| sample.source_time)
    }

    /// The times of the first and last samples (both zero for an empty path).
    pub fn analysed_range(&self) -> (Timestamp, Timestamp) {
        match (self.camera_path.first(), self.camera_path.last()) {
            (Some(first), Some(last)) => (first.source_time, last.source_time),
            _ => (Timestamp::ZERO, Timestamp::ZERO),
        }
    }

    /// Whether every frame shown from `source_start` to `source_end` (excluded)
    /// was analysed: the range starts at or after the first sample and ends by
    /// the end of the last sample's frame.
    pub fn covers(&self, source_start: Timestamp, source_end: Timestamp) -> bool {
        let (first_time, _) = self.analysed_range();
        self.analysed_end().is_some_and(|analysed_end| {
            first_time <= source_start && source_end <= analysed_end + FRAME_START_ROUNDING
        })
    }

    /// The stretches where the camera's motion could not be measured (a cut, a
    /// frame too blurred or too uniform to follow): the samples after the first
    /// whose `motion_was_measured` is false, consecutive ones joined, each with
    /// the confidence [`TrackingConfidence::Lost`].
    pub fn unmeasured_ranges(&self) -> Vec<UnsureRange> {
        let mut ranges = Vec::new();
        let mut current: Option<UnsureRange> = None;
        for sample in self.camera_path.iter().skip(1) {
            if sample.motion_was_measured {
                ranges.extend(current.take());
                continue;
            }
            current = Some(match current {
                Some(range) => UnsureRange {
                    last_source_time: sample.source_time,
                    ..range
                },
                None => UnsureRange {
                    first_source_time: sample.source_time,
                    last_source_time: sample.source_time,
                    confidence: TrackingConfidence::Lost,
                },
            });
        }
        ranges.extend(current);
        ranges
    }

    /// Where the last sample's frame ends (excluded), estimated from the spacing
    /// of the last two samples: the last sample's time for a one-sample path,
    /// `None` for an empty one.
    fn analysed_end(&self) -> Option<Timestamp> {
        let last = self.camera_path.last()?;
        let last_spacing = match self.camera_path.last_chunk::<2>() {
            Some([before_last, last]) => last
                .source_time
                .span_since(before_last.source_time)
                .unwrap_or(TimeSpan::ZERO),
            None => TimeSpan::ZERO,
        };
        Some(last.source_time + last_spacing)
    }
}

/// Where the camera was at one analysed frame, relative to the path's first
/// frame, about the centre of the picture, in the pixels of
/// [`Stabilization::analysed_picture_size`].
///
/// A point of the content seen in the path's first frame at `u` is at
/// `C + scale · R(rotation) · (u − C) + shift` in this frame, `C` being the
/// picture's centre and `R` a clockwise rotation (y downwards).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CameraPathSample {
    /// Start of the analysed frame in the file: the time the analysis decoded
    /// it at (`FrameRate::timestamp_of_frame` of its index).
    pub source_time: Timestamp,
    /// How far the content moved right (positive) since the path's first
    /// frame, in source pixels.
    pub shift_x_in_pixels: f32,
    /// How far the content moved down (positive) since the path's first frame,
    /// in source pixels.
    pub shift_y_in_pixels: f32,
    /// How much the content turned clockwise (y downwards) since the path's
    /// first frame, in degrees.
    pub rotation_in_degrees: f32,
    /// The content's size relative to the path's first frame (1 = same size).
    pub scale_factor: f32,
    /// Whether the motion since the previous sample was measured. False on the
    /// first sample, and after a cut or a frame that could not be followed: the
    /// smoothing restarts there.
    pub motion_was_measured: bool,
}

#[cfg(test)]
pub(crate) mod test_samples {
    //! Ready-made stabilisations for the tests of every module.

    use super::*;

    /// A stabilisation of a 1080p, 30 fps file whose path has one sample per
    /// frame from `first_frame` to `last_frame` (included), drifting right by a
    /// pixel per frame, every motion measured.
    pub(crate) fn stabilization_of_frames(first_frame: u64, last_frame: u64) -> Stabilization {
        let camera_path: Vec<CameraPathSample> = (first_frame..=last_frame)
            .map(|frame_index| CameraPathSample {
                source_time: FrameRate::FPS_30.timestamp_of_frame(frame_index),
                shift_x_in_pixels: (frame_index - first_frame) as f32,
                shift_y_in_pixels: 0.0,
                rotation_in_degrees: 0.0,
                scale_factor: 1.0,
                motion_was_measured: frame_index != first_frame,
            })
            .collect();
        Stabilization {
            smoothing_in_seconds: Stabilization::DEFAULT_SMOOTHING_IN_SECONDS,
            zoom_factor: 1.05,
            analysed_picture_size: PictureSize {
                width_in_pixels: 1920,
                height_in_pixels: 1080,
            },
            camera_path: camera_path.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_samples::stabilization_of_frames;
    use super::*;

    fn region(left: f32, top: f32, width: f32, height: f32) -> PixelRegion {
        PixelRegion {
            left_in_pixels: left,
            top_in_pixels: top,
            width_in_pixels: width,
            height_in_pixels: height,
        }
    }

    fn assert_regions_close(found: PixelRegion, expected: PixelRegion) {
        let pairs = [
            (found.left_in_pixels, expected.left_in_pixels),
            (found.top_in_pixels, expected.top_in_pixels),
            (found.width_in_pixels, expected.width_in_pixels),
            (found.height_in_pixels, expected.height_in_pixels),
        ];
        assert!(
            pairs.iter().all(|(a, b)| (a - b).abs() < 1e-3),
            "{found:?} vs {expected:?}"
        );
    }

    fn sample(at_second: u64, area: PixelRegion, confidence: TrackingConfidence) -> RegionSample {
        RegionSample {
            source_time: Timestamp::from_whole_seconds(at_second),
            region: area,
            confidence,
            origin: RegionSampleOrigin::Tracker,
        }
    }

    #[test]
    fn unsure_stretches_are_listed_with_their_least_sure_confidence() {
        use TrackingConfidence::{Confident, Lost, Uncertain};
        let area = region(0.0, 0.0, 10.0, 10.0);
        let blur = TrackedBlur {
            region_samples: [Confident, Uncertain, Lost, Uncertain, Confident, Uncertain]
                .into_iter()
                .enumerate()
                .map(|(second, confidence)| sample(second as u64, area, confidence))
                .collect(),
            ..TrackedBlur::with_default_style()
        };
        let at = Timestamp::from_whole_seconds;
        assert_eq!(
            blur.unsure_ranges(),
            vec![
                UnsureRange {
                    first_source_time: at(1),
                    last_source_time: at(3),
                    confidence: Lost,
                },
                UnsureRange {
                    first_source_time: at(5),
                    last_source_time: at(5),
                    confidence: Uncertain,
                },
            ]
        );
        assert!(TrackedBlur::with_default_style().unsure_ranges().is_empty());
    }

    fn blur_with_samples(samples: Vec<RegionSample>) -> TrackedBlur {
        TrackedBlur {
            region_samples: samples.into(),
            ..TrackedBlur::with_default_style()
        }
    }

    #[test]
    fn regions_are_interpolated_between_samples() {
        let blur = blur_with_samples(vec![
            sample(
                1,
                region(100.0, 100.0, 50.0, 50.0),
                TrackingConfidence::Confident,
            ),
            sample(
                3,
                region(200.0, 100.0, 70.0, 50.0),
                TrackingConfidence::Uncertain,
            ),
        ]);
        let (halfway, confidence) = blur.region_at(Timestamp::from_whole_seconds(2)).unwrap();
        assert_eq!(halfway, region(150.0, 100.0, 60.0, 50.0));
        assert_eq!(confidence, TrackingConfidence::Uncertain);
    }

    #[test]
    fn a_blur_reduced_to_a_moment_hides_the_same_area_there() {
        use TrackingConfidence::{Confident, Lost, Uncertain};
        let blur = blur_with_samples(
            [Confident, Uncertain, Lost, Confident]
                .into_iter()
                .enumerate()
                .map(|(index, confidence)| {
                    let left = 100.0 * (index + 1) as f32;
                    sample(
                        2 * index as u64 + 1,
                        region(left, 0.0, 50.0, 50.0),
                        confidence,
                    )
                })
                .collect(),
        );
        let kept_seconds = |at: Timestamp| -> Vec<u64> {
            blur.reduced_to_moment(at)
                .region_samples
                .iter()
                .map(|sample| sample.source_time.ticks() / Timestamp::from_whole_seconds(1).ticks())
                .collect()
        };
        let at = Timestamp::from_whole_seconds;
        let between = Timestamp::from_milliseconds(4_500);
        // On a sample, between two, before the first and after the last.
        assert_eq!(kept_seconds(at(3)), vec![3, 5]);
        assert_eq!(kept_seconds(between), vec![3, 5]);
        assert_eq!(kept_seconds(at(0)), vec![1]);
        assert_eq!(kept_seconds(at(9)), vec![7]);
        for moment in [at(0), at(3), between, at(9)] {
            let frame_rate = Some(FrameRate::FPS_30);
            assert_eq!(
                blur.reduced_to_moment(moment)
                    .region_shown_at(moment, frame_rate),
                blur.region_shown_at(moment, frame_rate)
            );
        }
        assert!(
            TrackedBlur::with_default_style()
                .reduced_to_moment(at(1))
                .region_samples
                .is_empty()
        );
    }

    #[test]
    fn the_nearest_sample_is_kept_outside_the_tracked_range() {
        let first = region(10.0, 10.0, 20.0, 20.0);
        let last = region(90.0, 10.0, 20.0, 20.0);
        let blur = blur_with_samples(vec![
            sample(2, first, TrackingConfidence::Confident),
            sample(4, last, TrackingConfidence::Confident),
        ]);
        assert_eq!(blur.region_at(Timestamp::ZERO).unwrap().0, first);
        assert_eq!(
            blur.region_at(Timestamp::from_whole_seconds(9)).unwrap().0,
            last
        );
        assert_eq!(
            blur.region_at(Timestamp::from_whole_seconds(4)).unwrap().0,
            last
        );
        assert!(
            blur_with_samples(Vec::new())
                .region_at(Timestamp::ZERO)
                .is_none()
        );
    }

    #[test]
    fn the_margin_grows_where_the_tracker_was_unsure() {
        let tracked = region(100.0, 100.0, 100.0, 100.0);
        let confident = blur_with_samples(vec![sample(0, tracked, TrackingConfidence::Confident)]);
        let unsure = blur_with_samples(vec![sample(0, tracked, TrackingConfidence::Lost)]);
        // Default margin 20 %: 120 px wide; unsure: 30 %, 130 px wide. Same centre.
        assert_regions_close(
            confident
                .hidden_area_at(Timestamp::ZERO, Some(FrameRate::FPS_30))
                .unwrap(),
            region(90.0, 90.0, 120.0, 120.0),
        );
        assert_regions_close(
            unsure
                .hidden_area_at(Timestamp::ZERO, Some(FrameRate::FPS_30))
                .unwrap(),
            region(85.0, 85.0, 130.0, 130.0),
        );
    }

    #[test]
    fn frames_past_the_samples_were_never_analysed_and_are_shown_lost() {
        let frame_rate = FrameRate::FPS_30;
        let frame_start = |frame_index| frame_rate.timestamp_of_frame(frame_index);
        let tracked = region(100.0, 100.0, 100.0, 100.0);
        // Analysed, confidently, on frames 60 to 119 (2 s to 4 s).
        let blur = blur_with_samples(
            [60, 90, 119]
                .into_iter()
                .map(|frame_index| RegionSample {
                    source_time: frame_start(frame_index),
                    region: tracked,
                    confidence: TrackingConfidence::Confident,
                    origin: RegionSampleOrigin::Tracker,
                })
                .collect(),
        );
        let shown_at = |time| blur.region_shown_at(time, Some(frame_rate)).unwrap().1;
        // Frames a transition set later shows, before and after: never analysed.
        assert_eq!(shown_at(frame_start(59)), TrackingConfidence::Lost);
        assert_eq!(shown_at(frame_start(120)), TrackingConfidence::Lost);
        assert_eq!(shown_at(frame_start(134)), TrackingConfidence::Lost);
        // The analysed frames, the last one to its end (a faster timeline shows
        // it at times past its start), keep the tracker's answer.
        assert_eq!(shown_at(frame_start(60)), TrackingConfidence::Confident);
        assert_eq!(shown_at(frame_start(119)), TrackingConfidence::Confident);
        let end_of_the_last_frame = frame_start(120)
            .checked_sub(TimeSpan::from_ticks(1))
            .unwrap();
        assert_eq!(
            shown_at(end_of_the_last_frame),
            TrackingConfidence::Confident
        );
        // The region is held, and hidden with the wider margin.
        assert_eq!(
            blur.region_shown_at(frame_start(130), Some(frame_rate))
                .unwrap()
                .0,
            tracked
        );
        assert_regions_close(
            blur.hidden_area_at(frame_start(130), Some(frame_rate))
                .unwrap(),
            region(85.0, 85.0, 130.0, 130.0),
        );
        assert_regions_close(
            blur.hidden_area_at(frame_start(118), Some(frame_rate))
                .unwrap(),
            region(90.0, 90.0, 120.0, 120.0),
        );
        // Without a frame rate, only the frames before the first sample are
        // known to be outside it.
        assert_eq!(
            blur.region_shown_at(frame_start(59), None).unwrap().1,
            TrackingConfidence::Lost
        );
        assert_eq!(
            blur.region_shown_at(end_of_the_last_frame, None).unwrap().1,
            TrackingConfidence::Confident
        );
        assert!(
            blur_with_samples(Vec::new())
                .region_shown_at(Timestamp::ZERO, Some(frame_rate))
                .is_none()
        );
    }

    fn one_tick_before(time: Timestamp) -> Timestamp {
        time.checked_sub(TimeSpan::from_ticks(1)).unwrap()
    }

    fn milliseconds(count: u64) -> Timestamp {
        Timestamp::from_milliseconds(count)
    }

    /// Selected at 0 s at (100, 100), tracked to (200, 100) at 10 s, with a
    /// box placed by hand at 5 s, 20 px right and down of the path and 20 %
    /// larger.
    fn blur_with_a_box_at_5_seconds() -> TrackedBlur {
        let mut selection = sample(
            0,
            region(100.0, 100.0, 50.0, 50.0),
            TrackingConfidence::Confident,
        );
        selection.origin = RegionSampleOrigin::UserSelection;
        let blur = blur_with_samples(vec![
            selection,
            sample(
                10,
                region(200.0, 100.0, 50.0, 50.0),
                TrackingConfidence::Confident,
            ),
        ]);
        blur.with_hand_placed_box(
            HandPlacedBox {
                source_time: Timestamp::from_whole_seconds(5),
                region: region(170.0, 120.0, 60.0, 60.0),
            },
            FrameRate::FPS_30,
        )
    }

    #[test]
    fn a_box_placed_by_hand_is_shown_on_its_frame_and_shifts_the_path_around_it() {
        let blur = blur_with_a_box_at_5_seconds();
        let frame_rate = Some(FrameRate::FPS_30);
        let shown = |time| blur.region_shown_at(time, frame_rate).unwrap();

        // On its frame, the box itself, sure, even 10 ms into the frame.
        for time in [milliseconds(5_000), milliseconds(5_010)] {
            let (region_there, confidence) = shown(time);
            assert_regions_close(region_there, region(170.0, 120.0, 60.0, 60.0));
            assert_eq!(confidence, TrackingConfidence::Confident);
        }
        // The tracker's own path is kept.
        assert_regions_close(
            blur.region_at(milliseconds(5_000)).unwrap().0,
            region(150.0, 100.0, 50.0, 50.0),
        );
        // Halfway from the selection (no shift) to the box: half the shift.
        assert_regions_close(
            shown(milliseconds(2_500)).0,
            region(135.0, 110.0, 55.0, 55.0),
        );
        // After the last pin, its shift stays.
        assert_regions_close(
            shown(milliseconds(10_000)).0,
            region(220.0, 120.0, 60.0, 60.0),
        );
        // At the selection, no shift.
        assert_regions_close(shown(Timestamp::ZERO).0, region(100.0, 100.0, 50.0, 50.0));

        // Removing the box gives the tracked path back.
        let without =
            blur.without_hand_placed_box_on_frame_of(milliseconds(5_020), FrameRate::FPS_30);
        assert!(without.hand_placed_boxes.is_empty());
        assert_regions_close(
            without
                .region_shown_at(milliseconds(5_000), frame_rate)
                .unwrap()
                .0,
            region(150.0, 100.0, 50.0, 50.0),
        );
    }

    #[test]
    fn a_new_box_on_the_same_frame_replaces_the_old_one() {
        let blur = blur_with_a_box_at_5_seconds().with_hand_placed_box(
            HandPlacedBox {
                source_time: milliseconds(5_000),
                region: region(10.0, 10.0, 40.0, 40.0),
            },
            FrameRate::FPS_30,
        );
        assert_eq!(blur.hand_placed_boxes.len(), 1);
        assert_regions_close(
            blur.hand_placed_boxes[0].region,
            region(10.0, 10.0, 40.0, 40.0),
        );
    }

    #[test]
    fn the_blur_hides_nothing_in_its_stretches_without_blur() {
        let blur = blur_with_samples(vec![
            sample(
                0,
                region(0.0, 0.0, 10.0, 10.0),
                TrackingConfidence::Confident,
            ),
            sample(10, region(0.0, 0.0, 10.0, 10.0), TrackingConfidence::Lost),
        ])
        .with_off_stretches_added(&[BlurOffStretch {
            start_source_time: milliseconds(2_000),
            end_source_time: Some(milliseconds(4_000)),
        }]);
        let frame_rate = Some(FrameRate::FPS_30);
        assert!(
            blur.hidden_area_at(milliseconds(1_999), frame_rate)
                .is_some()
        );
        assert!(
            blur.hidden_area_at(milliseconds(2_000), frame_rate)
                .is_none()
        );
        assert!(
            blur.hidden_area_at(milliseconds(3_999), frame_rate)
                .is_none()
        );
        assert!(
            blur.hidden_area_at(milliseconds(4_000), frame_rate)
                .is_some()
        );
        // The region is still known there, for the preview to draw faintly.
        assert!(
            blur.region_shown_at(milliseconds(3_000), frame_rate)
                .is_some()
        );
    }

    #[test]
    fn the_blur_turns_off_and_back_on_from_a_frame() {
        let frame_at = |time| SourceFrame::showing(time, FrameRate::FPS_30);
        let stretch = |start, end: Option<u64>| BlurOffStretch {
            start_source_time: milliseconds(start),
            end_source_time: end.map(milliseconds),
        };
        let forward = SourceDirection::Forward;
        let blur = TrackedBlur::with_default_style();

        let blur = blur.shown_from(frame_at(milliseconds(3_000)), false, forward);
        assert_eq!(blur.off_stretches, vec![stretch(3_000, None)]);
        let blur = blur.shown_from(frame_at(milliseconds(6_000)), true, forward);
        assert_eq!(blur.off_stretches, vec![stretch(3_000, Some(6_000))]);
        let blur = blur.shown_from(frame_at(milliseconds(8_000)), false, forward);
        assert_eq!(
            blur.off_stretches,
            vec![stretch(3_000, Some(6_000)), stretch(8_000, None)]
        );
        // Off from 1 s: up to where it already is off, then on as before.
        let blur = blur.shown_from(frame_at(milliseconds(1_000)), false, forward);
        assert_eq!(
            blur.off_stretches,
            vec![stretch(1_000, Some(6_000)), stretch(8_000, None)]
        );
        // Already off at 9 s: nothing changes.
        assert_eq!(
            blur.shown_from(frame_at(milliseconds(9_000)), false, forward),
            blur
        );
        // Back on from the stretch's first frame: the whole stretch goes.
        let blur = blur.shown_from(frame_at(milliseconds(1_000)), true, forward);
        assert_eq!(blur.off_stretches, vec![stretch(8_000, None)]);

        // A reversed clip goes to earlier moments of its file.
        let backward = SourceDirection::Backward;
        let one_frame = FrameRate::FPS_30
            .timestamp_of_frame(1)
            .span_since(Timestamp::ZERO)
            .unwrap();
        let blur = TrackedBlur::with_default_style().shown_from(
            frame_at(milliseconds(3_000)),
            false,
            backward,
        );
        assert_eq!(
            blur.off_stretches,
            vec![BlurOffStretch {
                start_source_time: Timestamp::ZERO,
                end_source_time: Some(milliseconds(3_000) + one_frame),
            }]
        );
        let blur = blur.shown_from(frame_at(milliseconds(1_000)), true, backward);
        assert_eq!(
            blur.off_stretches,
            vec![BlurOffStretch {
                start_source_time: milliseconds(1_000) + one_frame,
                end_source_time: Some(milliseconds(3_000) + one_frame),
            }]
        );
    }

    #[test]
    fn stretches_without_blur_that_touch_become_one() {
        let stretch = |start, end: Option<u64>| BlurOffStretch {
            start_source_time: milliseconds(start),
            end_source_time: end.map(milliseconds),
        };
        let blur = TrackedBlur::with_default_style().with_off_stretches_added(&[
            stretch(6_000, Some(7_000)),
            stretch(1_000, Some(2_000)),
            stretch(2_000, Some(3_000)),
            stretch(5_000, None),
        ]);
        assert_eq!(
            blur.off_stretches,
            vec![stretch(1_000, Some(3_000)), stretch(5_000, None)]
        );
    }

    #[test]
    fn a_blur_with_a_box_reduced_to_a_moment_shows_the_same_region_there() {
        let blur = blur_with_a_box_at_5_seconds().with_off_stretches_added(&[BlurOffStretch {
            start_source_time: milliseconds(8_000),
            end_source_time: None,
        }]);
        for moment in [
            milliseconds(5_000),
            milliseconds(2_500),
            milliseconds(7_000),
        ] {
            let still = blur.reduced_to_moment(moment);
            assert!(still.hand_placed_boxes.is_empty());
            assert_eq!(still.off_stretches, blur.off_stretches);
            assert_eq!(
                still.hidden_area_at(moment, None),
                blur.hidden_area_at(moment, None),
                "at {moment}"
            );
        }
    }

    #[test]
    fn a_blur_without_boxes_or_stretches_is_written_as_before() {
        let blur = blur_with_samples(vec![sample(
            0,
            region(0.0, 0.0, 10.0, 10.0),
            TrackingConfidence::Confident,
        )]);
        let json_text = serde_json::to_string(&EffectKind::TrackedBlur(blur.clone())).unwrap();
        assert!(!json_text.contains("hand_placed"), "{json_text}");
        assert!(!json_text.contains("off_stretches"), "{json_text}");
        let with_both =
            blur_with_a_box_at_5_seconds().with_off_stretches_added(&[BlurOffStretch {
                start_source_time: milliseconds(8_000),
                end_source_time: None,
            }]);
        let json_text = serde_json::to_string(&EffectKind::TrackedBlur(with_both.clone())).unwrap();
        let read_back: EffectKind = serde_json::from_str(&json_text).unwrap();
        assert_eq!(read_back, EffectKind::TrackedBlur(with_both));
    }

    #[test]
    fn stabilization_lookup_is_a_step() {
        // At 2997/100 fps (how some files give 29.97), frames do not start on
        // whole ticks: the lookup must still find each frame's own sample at its
        // start, and the previous one a tick before.
        let frame_rate = FrameRate::new(2_997, 100).unwrap();
        let camera_path: Vec<CameraPathSample> = (30..=40)
            .map(|frame_index| CameraPathSample {
                source_time: frame_rate.timestamp_of_frame(frame_index),
                ..stabilization_of_frames(0, 0).camera_path[0]
            })
            .collect();
        let stabilization = Stabilization {
            camera_path: camera_path.into(),
            ..stabilization_of_frames(0, 0)
        };
        for frame_index in 31..=40 {
            let frame_start = frame_rate.timestamp_of_frame(frame_index);
            let expected_index = (frame_index - 30) as usize;
            assert_eq!(stabilization.sample_index_at(frame_start), expected_index);
            assert_eq!(
                stabilization.sample_index_at(one_tick_before(frame_start)),
                expected_index - 1
            );
        }
        assert_eq!(stabilization.sample_index_at(Timestamp::ZERO), 0);
        assert_eq!(
            stabilization.sample_index_at(Timestamp::from_whole_seconds(60)),
            10
        );
    }

    #[test]
    fn frame_time_snaps_only_inside_the_analysed_range() {
        let frame_start = |frame_index| FrameRate::FPS_30.timestamp_of_frame(frame_index);
        let stabilization = stabilization_of_frames(30, 40);
        assert_eq!(
            stabilization.analysed_range(),
            (frame_start(30), frame_start(40))
        );

        let inside_frame_35 = frame_start(35) + TimeSpan::from_milliseconds(10);
        assert_eq!(
            stabilization.frame_time_for(inside_frame_35),
            frame_start(35)
        );
        // The last sample's frame lasts until the next frame would start.
        let inside_frame_40 = one_tick_before(frame_start(41));
        assert_eq!(
            stabilization.frame_time_for(inside_frame_40),
            frame_start(40)
        );
        // Outside the analysed part, times are decoded as they are.
        for outside in [
            frame_start(41),
            frame_start(41) + TimeSpan::from_milliseconds(10),
            one_tick_before(frame_start(30)),
            Timestamp::ZERO,
        ] {
            assert_eq!(stabilization.frame_time_for(outside), outside);
        }
    }

    #[test]
    fn a_path_covers_its_frames_up_to_the_end_of_the_last_one() {
        let frame_start = |frame_index| FrameRate::FPS_30.timestamp_of_frame(frame_index);
        let stabilization = stabilization_of_frames(30, 40);
        assert!(stabilization.covers(frame_start(30), frame_start(41)));
        assert!(stabilization.covers(frame_start(32), frame_start(35)));
        assert!(!stabilization.covers(frame_start(29), frame_start(35)));
        assert!(!stabilization.covers(frame_start(32), frame_start(42)));

        // When frames do not start on whole ticks, the last spacing can be a
        // tick shorter than the next one: a range ending at the next frame's
        // start is still covered.
        let frame_rate = FrameRate::new(2_997, 100).unwrap();
        for last_frame in 1..40 {
            let camera_path: Vec<CameraPathSample> = (0..=last_frame)
                .map(|frame_index| CameraPathSample {
                    source_time: frame_rate.timestamp_of_frame(frame_index),
                    ..stabilization.camera_path[0]
                })
                .collect();
            let ntsc_stabilization = Stabilization {
                camera_path: camera_path.into(),
                ..stabilization.clone()
            };
            assert!(
                ntsc_stabilization.covers(
                    Timestamp::ZERO,
                    frame_rate.timestamp_of_frame(last_frame + 1)
                ),
                "{last_frame}"
            );
        }
    }

    #[test]
    fn unmeasured_ranges_skip_the_first_sample() {
        let measured = [false, true, false, false, true, false];
        let base = stabilization_of_frames(0, 5);
        let camera_path: Vec<CameraPathSample> = base
            .camera_path
            .iter()
            .zip(measured)
            .map(|(sample, motion_was_measured)| CameraPathSample {
                motion_was_measured,
                ..*sample
            })
            .collect();
        let stabilization = Stabilization {
            camera_path: camera_path.into(),
            ..base
        };
        let frame_start = |frame_index| FrameRate::FPS_30.timestamp_of_frame(frame_index);
        assert_eq!(
            stabilization.unmeasured_ranges(),
            vec![
                UnsureRange {
                    first_source_time: frame_start(2),
                    last_source_time: frame_start(3),
                    confidence: TrackingConfidence::Lost,
                },
                UnsureRange {
                    first_source_time: frame_start(5),
                    last_source_time: frame_start(5),
                    confidence: TrackingConfidence::Lost,
                },
            ]
        );
        assert!(stabilization_of_frames(0, 5).unmeasured_ranges().is_empty());
    }

    #[test]
    fn a_stabilization_reads_back_from_json_with_its_path() {
        let stabilization = EffectKind::Stabilization(stabilization_of_frames(0, 2));
        let json_text = serde_json::to_string(&stabilization).unwrap();
        assert!(
            json_text.starts_with(r#"{"type":"stabilization","#),
            "{json_text}"
        );
        let read_back: EffectKind = serde_json::from_str(&json_text).unwrap();
        assert_eq!(read_back, stabilization);
    }
}
