//! Building the picture of the timeline at one moment.
//!
//! For each visible video track, from bottom to top, the composer finds the clip
//! under the playhead, asks that clip's video source for the right source
//! frame, and hands every picture with its placement to the renderer (GPU or CPU).
//!
//! Each clip shown has its own video source, so two clips of the same file never
//! fight over one decoder position; once over, a clip hands its source over to the
//! next clip of the same file (`open_sources.rs`, decision record 0075). A clip
//! played backwards reads its file in windows of frames decoded forwards and kept
//! (`reversed_frames.rs`, decision record 0116); a speed curve only changes which
//! source moments are asked for. Text clips are rasterised once and kept while
//! their words, style and revealed part stay the same.
//!
//! The composer does not hold the project: the export hands it the same project
//! for every frame, the preview ([`crate::preview`]) the latest version after each
//! edit. Its caches check that what they hold still matches the clip.
//!
//! Effects: tracked blurs hide their region in the source picture (at the clip's
//! source time) before it is drawn; the chroma key, sharpening, colour
//! adjustments, the colour LUT and the vignette are handed to the renderer with
//! the layer, which applies them in the order of decision record 0108. LUT
//! files are read once and kept ([`crate::color_grading`]); one that cannot be read
//! is skipped (the export report says so), so the clip is drawn without its look.
//!
//! A clip's background fill (decision record 0106) is a layer of its own, drawn
//! just under the clip and covering the canvas ([`background_fill_layer`]): it
//! gets the clip's colour adjustments and LUT, its transition motion, and a hole
//! where the clip is opaque, so the two fade as one. A clip covering the whole
//! canvas opaquely gets no fill: nothing of it would show.
//!
//! Transitions and text animations move layers (see [`super::clip_layers`]); a
//! clip shown under its neighbour's transition reads its source past its cut,
//! holding the file's first or last frame where the file ends. Transitions that
//! combine the two pictures (decision record 0154) are handed to the renderer
//! with the layers of each side, a clip's background fill on its clip's side.
//! Tracked blurs are drawn into the source pictures before either, so a
//! transition never shows what a blur hides.
//!
//! Subtitle tracks show their cue under the playhead, drawn with the track's
//! style and placed by it ([`TextRasterizer::rasterize_subtitle`]). Only the cues
//! on screen keep their picture, so a film with a thousand cues does not keep a
//! thousand pictures.
//!
//! Proxies (decision record 0055): only a composer given [`ReadyProxies`] (the
//! preview's) reads them, instead of the originals they stand for. Tracked blur
//! regions, given in the original's pixels, are then scaled to the proxy's.
//! Crops are fractions and positions are canvas pixels, so the rest of the
//! placement is the same. The export's composer has no proxies.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use kadr_core::clip::{Clip, ClipContent, TextContent};
use kadr_core::compositing::{BackgroundFill, BlendMode};
use kadr_core::effect::{ColorAdjustment, EffectKind};
use kadr_core::ids::ClipId;
use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
use kadr_core::project::Project;
use kadr_core::subtitle::SubtitleStyle;
use kadr_core::time::{FrameRate, TimeSpan, Timestamp};
use kadr_core::timeline::{Track, TrackKind};
use kadr_media::{MediaBackend, MediaError, VideoFrame};
use kadr_render::{
    BackgroundFillPicture, CanvasDescription, ColorLookupTable, CoveringWindow, FrameRenderer,
    HiddenRegion, LayerColorLut, LayerPlacement, LayerSizing, LayerTransition, PictureEffects,
    RenderError, SourceCorrection, StartedFrame, TextPose, TextRasterizer, VisualLayer,
    background_fill_layer, hide_regions, is_drawn_as_it_is,
};

use super::clip_layers::{
    PlannedClipLayer, PlannedCombination, clip_under_playhead, plan_track_picture,
};
use super::open_sources::{BackwardsReading, IdleSourceLimits, OpenVideoSources, SourceReading};
use crate::color_grading::{ColorTableLibrary, applied_color_lut_of};
use crate::proxies::{ProxyFormat, ReadyProxies, hidden_region_for_picture_size};
use crate::stabilization::{applied_stabilization_of, stabilization_correction_at};

/// A layer ready to hand to the renderer, with what it owns.
struct PreparedLayer {
    picture: Arc<VideoFrame>,
    /// What is still to hide in the picture (see [`PreparedFrame::hide_regions`]).
    regions_to_hide: Vec<HiddenRegion>,
    placement: LayerPlacement,
    color_adjustments: Vec<ColorAdjustment>,
    /// The table and its strength.
    color_lut: Option<(Arc<ColorLookupTable>, f32)>,
    picture_effects: PictureEffects,
    /// Where the clip above hides this layer (a background fill under its clip).
    covered_by: Option<CoveringWindow>,
}

/// Replaces `picture` by one where `regions` are hidden, and empties them.
fn hide_in_picture(picture: &mut Arc<VideoFrame>, regions: &mut Vec<HiddenRegion>) {
    if !regions.is_empty() {
        *picture = Arc::new(hide_regions(picture, &std::mem::take(regions)));
    }
}

/// The transition of a track whose layers are those of `layers` from
/// `first_layer` on, the arriving clip's from `first_arriving_layer` on.
///
/// It blends with the tracks below in the clips' blend mode; when they differ,
/// in the leaving clip's until halfway, then in the arriving one's.
fn transition_of_layers(
    combination: PlannedCombination,
    layers: &[PreparedLayer],
    first_layer: usize,
    first_arriving_layer: usize,
) -> LayerTransition {
    let leaving_layers = first_layer..first_arriving_layer;
    let arriving_layers = first_arriving_layer..layers.len();
    // A clip's own layer is above its background fill.
    let mode_of = |side: &std::ops::Range<usize>| {
        side.clone()
            .next_back()
            .and_then(|index| layers.get(index))
            .map(|layer| layer.placement.blend_mode)
    };
    let (leaving_mode, arriving_mode) = (mode_of(&leaving_layers), mode_of(&arriving_layers));
    let blend_mode = if combination.moment.progress() < 0.5 {
        leaving_mode.or(arriving_mode)
    } else {
        arriving_mode.or(leaving_mode)
    };
    LayerTransition {
        leaving_layers,
        arriving_layers,
        moment: combination.moment,
        blend_mode: blend_mode.unwrap_or_default(),
    }
}

/// Everything a frame shows, ready to be drawn: its pictures decoded, its texts
/// drawn. It can go to another thread, which draws it, by way of a third one
/// that hides the regions of its pictures.
pub(crate) struct PreparedFrame {
    canvas: CanvasDescription,
    /// The size to draw, the canvas's or smaller.
    drawn_size: PictureSize,
    layers: Vec<PreparedLayer>,
    transitions: Vec<LayerTransition>,
}

impl PreparedFrame {
    /// Whether some regions of its pictures are still to hide.
    pub(crate) fn has_regions_to_hide(&self) -> bool {
        self.layers
            .iter()
            .any(|layer| !layer.regions_to_hide.is_empty())
    }

    /// Hides the regions of its pictures that are not hidden yet: the tracked
    /// blurs, which take longer than all the rest. Nothing else depends on it, so
    /// that an export does it for several frames at once. [`Self::draw`] does it
    /// if nobody did: what must be hidden never shows.
    pub(crate) fn hide_regions(&mut self) {
        for layer in &mut self.layers {
            hide_in_picture(&mut layer.picture, &mut layer.regions_to_hide);
        }
    }

    /// Whether nothing is drawn: the frame is a video's picture as it is, with nothing to
    /// hide in it.
    pub(crate) fn is_shown_as_it_is(&self) -> bool {
        !self.has_regions_to_hide()
            && self.transitions.is_empty()
            && is_drawn_as_it_is(&self.canvas, &self.visual_layers())
    }

    /// The layers as the renderer takes them.
    fn visual_layers(&self) -> Vec<VisualLayer<'_>> {
        self.layers
            .iter()
            .map(|layer| VisualLayer {
                picture: &layer.picture,
                placement: layer.placement,
                color_adjustments: &layer.color_adjustments,
                color_lut: layer.color_lut.as_ref().map(|(table, strength_fraction)| {
                    LayerColorLut {
                        table,
                        strength_fraction: *strength_fraction,
                    }
                }),
                picture_effects: layer.picture_effects,
                covered_by: layer.covered_by,
            })
            .collect()
    }

    /// The finished picture, drawn by `renderer`.
    pub(crate) fn draw(
        &mut self,
        renderer: &mut dyn FrameRenderer,
    ) -> Result<Arc<VideoFrame>, RenderError> {
        self.draw_layers(|canvas, layers, transitions| {
            renderer
                .render_frame_with_transitions(canvas, layers, transitions)
                .map(Arc::new)
        })
    }

    /// Starts drawing the picture with `renderer`: the next frame can be started
    /// before this one is finished ([`FrameRenderer::start_frame`]).
    pub(crate) fn start_drawing(
        &mut self,
        renderer: &mut dyn FrameRenderer,
    ) -> Result<FrameBeingDrawn, RenderError> {
        self.draw_layers(|canvas, layers, transitions| {
            renderer
                .start_frame(canvas, layers, transitions)
                .map(FrameBeingDrawn::Started)
        })
    }

    /// Hands to `draw` the canvas, the layers and the transitions of the picture,
    /// unless a picture is shown as it is: nothing is drawn then, nor copied.
    fn draw_layers<Drawn: From<Arc<VideoFrame>>>(
        &mut self,
        draw: impl FnOnce(
            &CanvasDescription,
            &[VisualLayer<'_>],
            &[LayerTransition],
        ) -> Result<Drawn, RenderError>,
    ) -> Result<Drawn, RenderError> {
        self.hide_regions();
        let mut layers = self.visual_layers();
        if self.transitions.is_empty() && is_drawn_as_it_is(&self.canvas, &layers) {
            return Ok(Drawn::from(Arc::clone(layers[0].picture)));
        }
        if self.drawn_size == self.canvas.size {
            return draw(&self.canvas, &layers, &self.transitions);
        }
        let canvas_scale = CanvasScale::between(self.canvas.size, self.drawn_size);
        for layer in &mut layers {
            layer.placement = canvas_scale.applied_to(layer.placement);
            if let Some(window) = &mut layer.covered_by {
                window.placement = canvas_scale.applied_to(window.placement);
            }
        }
        let drawn_canvas = CanvasDescription {
            size: self.drawn_size,
            ..self.canvas
        };
        draw(&drawn_canvas, &layers, &self.transitions)
    }
}

/// A picture [`PreparedFrame::start_drawing`] started.
pub(crate) enum FrameBeingDrawn {
    /// It is there already.
    Finished(Arc<VideoFrame>),
    Started(StartedFrame),
}

impl From<Arc<VideoFrame>> for FrameBeingDrawn {
    fn from(picture: Arc<VideoFrame>) -> Self {
        Self::Finished(picture)
    }
}

impl FrameBeingDrawn {
    /// The picture, once it is drawn.
    pub(crate) fn finish(self) -> Result<Arc<VideoFrame>, RenderError> {
        match self {
            Self::Finished(picture) => Ok(picture),
            Self::Started(frame) => frame.finish().map(Arc::new),
        }
    }
}

/// Prepares the frames of a timeline, keeping decoders, text pictures and LUTs
/// between them.
pub(crate) struct FramePreparer {
    open_sources: OpenVideoSources,
    /// Created on the first text clip: loading fonts takes a moment.
    text_rasterizer: Option<TextRasterizer>,
    /// The picture of each text clip, with the content and the pose of its
    /// letters it was drawn from.
    text_pictures: HashMap<ClipId, (TextContent, TextPose, Arc<VideoFrame>)>,
    /// The picture of each subtitle cue on screen, with what it was drawn from.
    subtitle_pictures: HashMap<ClipId, (SubtitleDrawing, Arc<VideoFrame>, LayerPlacement)>,
    /// The LUT files read so far.
    color_tables: ColorTableLibrary,
    /// Proxies to read instead of their originals: the preview's only.
    proxies: Option<Arc<ReadyProxies>>,
    /// Whether a video without a proxy may show a picture from a little before the
    /// moment: the preview's only, under a finger that slides fast.
    takes_quick_pictures: bool,
}

/// Renders timeline pictures: prepares each frame, then draws it.
pub(crate) struct FrameComposer {
    preparer: FramePreparer,
    renderer: Box<dyn FrameRenderer>,
}

impl FrameComposer {
    pub(crate) fn new(renderer: Box<dyn FrameRenderer>) -> Self {
        Self {
            preparer: FramePreparer::new(),
            renderer,
        }
    }

    /// What prepares the frames.
    pub(crate) fn preparer(&mut self) -> &mut FramePreparer {
        &mut self.preparer
    }

    /// What renders the frames, for reports.
    pub(crate) fn renderer_description(&self) -> String {
        self.renderer.description()
    }

    /// The finished picture of `project`'s timeline at `timeline_time`.
    pub(crate) fn compose_frame_at<Error: From<MediaError> + From<RenderError>>(
        &mut self,
        project: &Project,
        backend: &dyn MediaBackend,
        timeline_time: Timestamp,
    ) -> Result<Arc<VideoFrame>, Error> {
        let canvas_size = project.settings().canvas_size;
        self.compose_frame_at_size(project, backend, timeline_time, canvas_size)
    }

    /// The finished picture of `project`'s timeline at `timeline_time`, drawn at
    /// `drawn_size` (see [`FramePreparer::prepare_frame_at_size`]).
    pub(crate) fn compose_frame_at_size<Error: From<MediaError> + From<RenderError>>(
        &mut self,
        project: &Project,
        backend: &dyn MediaBackend,
        timeline_time: Timestamp,
        drawn_size: PictureSize,
    ) -> Result<Arc<VideoFrame>, Error> {
        let mut frame =
            self.preparer
                .prepare_frame_at_size(project, backend, timeline_time, drawn_size)?;
        Ok(frame.draw(self.renderer.as_mut())?)
    }
}

impl FramePreparer {
    pub(crate) fn new() -> Self {
        Self {
            open_sources: OpenVideoSources::new(IdleSourceLimits::for_this_platform()),
            text_rasterizer: None,
            text_pictures: HashMap::new(),
            subtitle_pictures: HashMap::new(),
            color_tables: ColorTableLibrary::default(),
            proxies: None,
            takes_quick_pictures: false,
        }
    }

    /// Reads the proxies listed in `proxies` instead of their originals.
    pub(crate) fn use_proxies(&mut self, proxies: Arc<ReadyProxies>) {
        self.proxies = Some(proxies);
    }

    /// Lets a video without a proxy show the quickest picture near the moment asked for
    /// ([`VideoFrameSource::quick_frame_near`]), or not. A clip with a tracked blur or
    /// a stabilisation never does: both belong to the exact picture.
    pub(crate) fn take_quick_pictures(&mut self, takes_quick_pictures: bool) {
        self.takes_quick_pictures = takes_quick_pictures;
    }

    /// Closes every decoder (they reopen when needed), so their files can be
    /// deleted.
    pub(crate) fn close_open_sources(&mut self) {
        self.open_sources.close_all();
    }

    /// Whether decoders wait for a clip that is not shown yet.
    pub(crate) fn has_idle_sources(&self) -> bool {
        self.open_sources.has_idle()
    }

    /// Closes the decoders that wait for a clip that is not shown yet.
    pub(crate) fn close_idle_sources(&mut self) {
        self.open_sources.close_idle();
    }

    /// The LUT files read so far, for a report on the ones that cannot be.
    pub(crate) fn color_tables(&mut self) -> &mut ColorTableLibrary {
        &mut self.color_tables
    }

    /// Prepares the picture of `project`'s timeline at `timeline_time`.
    pub(crate) fn prepare_frame_at(
        &mut self,
        project: &Project,
        backend: &dyn MediaBackend,
        timeline_time: Timestamp,
    ) -> Result<PreparedFrame, MediaError> {
        let canvas_size = project.settings().canvas_size;
        self.prepare_frame_at_size(project, backend, timeline_time, canvas_size)
    }

    /// Prepares the picture of `project`'s timeline at `timeline_time`, drawn on a
    /// canvas of `drawn_size` (the canvas's shape, smaller: the preview's): what
    /// is measured in canvas pixels (positions, text sizes) is scaled to it,
    /// while videos fit it as they fit the canvas. At the canvas's own size, the
    /// export's picture exactly. A picture that would be handed over as it is at
    /// the canvas's size (a lone video, nothing to draw) is, whatever
    /// `drawn_size`: that is cheaper than drawing it smaller.
    pub(crate) fn prepare_frame_at_size(
        &mut self,
        project: &Project,
        backend: &dyn MediaBackend,
        timeline_time: Timestamp,
        drawn_size: PictureSize,
    ) -> Result<PreparedFrame, MediaError> {
        let settings = project.settings();
        let mut prepared_layers: Vec<PreparedLayer> = Vec::new();
        let mut transitions: Vec<LayerTransition> = Vec::new();
        let visible_tracks: Vec<_> = project
            .timeline()
            .tracks()
            .iter()
            .filter(|track| track.kind != TrackKind::Audio && !track.is_hidden)
            .map(|track| {
                let picture = (track.kind != TrackKind::Subtitle)
                    .then(|| plan_track_picture(track, timeline_time, settings.canvas_size));
                (track, picture)
            })
            .collect();
        // A clip that is not in the picture (over, transitions included, or
        // deleted) hands its decoder over, or frees it before another one is
        // opened.
        let clips_shown: HashSet<ClipId> = visible_tracks
            .iter()
            .filter_map(|(_, picture)| picture.as_ref())
            .flat_map(|picture| &picture.layers)
            .map(|layer| layer.clip.id)
            .collect();
        self.open_sources
            .show_only(project, &clips_shown, timeline_time);
        for (track, track_picture) in visible_tracks {
            let Some(track_picture) = track_picture else {
                if let Some(layer) =
                    self.subtitle_layer_of(track, timeline_time, settings.canvas_size)
                {
                    prepared_layers.push(layer);
                }
                continue;
            };
            let first_layer = prepared_layers.len();
            // Where the layers of the clip that arrives start.
            let mut first_arriving_layer = first_layer;
            for (index, planned_layer) in track_picture.layers.into_iter().enumerate() {
                let clip = planned_layer.clip;
                let picture = self.source_picture_of(
                    project,
                    backend,
                    clip,
                    timeline_time,
                    planned_layer.text_pose,
                )?;
                if let Some(SourcePicture {
                    picture,
                    source_correction,
                    regions_to_hide,
                }) = picture
                {
                    let mut placement = planned_layer.placement();
                    placement.source_correction = source_correction;
                    let clip_layer = PreparedLayer {
                        picture,
                        regions_to_hide,
                        placement,
                        color_adjustments: enabled_color_adjustments(clip),
                        color_lut: self.color_lut_of(clip),
                        picture_effects: enabled_picture_effects(clip),
                        covered_by: None,
                    };
                    prepared_layers.extend(background_fill_under(
                        &planned_layer,
                        &clip_layer,
                        settings.canvas_size,
                    ));
                    prepared_layers.push(clip_layer);
                }
                if track_picture
                    .combination
                    .is_some_and(|combination| index < combination.leaving_layer_count)
                {
                    first_arriving_layer = prepared_layers.len();
                }
            }
            transitions.extend(track_picture.combination.map(|combination| {
                transition_of_layers(
                    combination,
                    &prepared_layers,
                    first_layer,
                    first_arriving_layer,
                )
            }));
        }
        self.open_sources.close_superfluous();
        let subtitle_track_count = project.timeline().subtitle_tracks().count();
        if self.subtitle_pictures.len() > subtitle_track_count {
            self.forget_subtitle_pictures_not_shown(project, timeline_time);
        }
        self.color_tables.forget_files_unused_by(project);

        Ok(PreparedFrame {
            canvas: CanvasDescription {
                size: settings.canvas_size,
                background: settings.background_color,
            },
            drawn_size,
            layers: prepared_layers,
            transitions,
        })
    }

    /// The layer of the cue `track` shows at `timeline_time`, if any, drawn
    /// again only if its words, the track's style or the canvas changed.
    fn subtitle_layer_of(
        &mut self,
        track: &Track,
        timeline_time: Timestamp,
        canvas_size: PictureSize,
    ) -> Option<PreparedLayer> {
        let clip = clip_under_playhead(track, timeline_time)?;
        let (ClipContent::Subtitle(cue), Some(style)) = (&clip.content, &track.subtitle_style)
        else {
            return None;
        };
        let drawing = SubtitleDrawing {
            text: cue.text.clone(),
            style: style.clone(),
            canvas_size,
        };
        let (picture, placement) = match self.subtitle_pictures.get(&clip.id) {
            Some((drawn, picture, placement)) if *drawn == drawing => {
                (Arc::clone(picture), *placement)
            }
            _ => {
                let rasterizer = self.text_rasterizer.get_or_insert_with(TextRasterizer::new);
                let drawn = rasterizer.rasterize_subtitle(&cue.text, style, canvas_size);
                let picture = Arc::new(VideoFrame::Rgba(drawn.picture));
                self.subtitle_pictures
                    .insert(clip.id, (drawing, Arc::clone(&picture), drawn.placement));
                (picture, drawn.placement)
            }
        };
        Some(PreparedLayer {
            picture,
            regions_to_hide: Vec::new(),
            placement,
            color_adjustments: Vec::new(),
            color_lut: None,
            picture_effects: PictureEffects::NONE,
            covered_by: None,
        })
    }

    /// Forgets the pictures of cues that are not under the playhead.
    fn forget_subtitle_pictures_not_shown(&mut self, project: &Project, timeline_time: Timestamp) {
        let cues_shown: HashSet<ClipId> = project
            .timeline()
            .subtitle_tracks()
            .filter_map(|track| clip_under_playhead(track, timeline_time))
            .map(|clip| clip.id)
            .collect();
        self.subtitle_pictures
            .retain(|clip_id, _| cues_shown.contains(clip_id));
    }

    /// The table and strength of the LUT `clip` applies, or `None` if it applies
    /// none or its file cannot be used (the export reports it).
    fn color_lut_of(&mut self, clip: &Clip) -> Option<(Arc<ColorLookupTable>, f32)> {
        let color_lut = applied_color_lut_of(&clip.effects)?;
        let table = self.color_tables.table_at(&color_lut.file_path).ok()?;
        Some((table, color_lut.strength_fraction))
    }

    /// The source picture a clip shows at `timeline_time`, or `None` if the clip
    /// shows no picture (sound only). Outside the clip (under a transition of
    /// the clip touching it), the source continues past the clip's cut.
    ///
    /// A stabilised clip's frame is decoded at the time of its camera path
    /// sample, the same time the analysis decoded it at: the picture and its
    /// correction then always belong together, whatever the file's real frame
    /// times are. Tracked blurs are applied at that time too, on the raw
    /// picture, so they stay on what they hide.
    fn source_picture_of(
        &mut self,
        project: &Project,
        backend: &dyn MediaBackend,
        clip: &Clip,
        timeline_time: Timestamp,
        text_pose: TextPose,
    ) -> Result<Option<SourcePicture>, MediaError> {
        let media_asset_id = match &clip.content {
            ClipContent::Media(segment) => segment.media_asset_id,
            // Decided by `Clip::source_time_continued_at`: always its moment.
            ClipContent::FrozenFrame(frozen_frame) => frozen_frame.media_asset_id,
            ClipContent::Text(text_content) => {
                return Ok(Some(SourcePicture::as_it_is(self.text_picture_of(
                    clip.id,
                    text_content,
                    text_pose,
                ))));
            }
            // Drawn by `subtitle_layer_of`, with their track's style.
            ClipContent::Subtitle(_) => return Ok(None),
        };
        let Some(media_asset) = project.media_asset(media_asset_id) else {
            return Ok(None);
        };
        if !media_asset.description.has_picture() {
            return Ok(None);
        }
        let is_still_image = media_asset.description.kind == MediaKind::Image;
        let stabilization = applied_stabilization_of(clip).filter(|_| !is_still_image);
        let source_time = if is_still_image {
            Timestamp::ZERO
        } else {
            match clip.source_time_continued_at(timeline_time) {
                Some(source_time) => {
                    let source_time =
                        held_inside_file(source_time, media_asset.description.duration);
                    stabilization.map_or(source_time, |stabilization| {
                        stabilization.frame_time_for(source_time)
                    })
                }
                None => return Ok(None),
            }
        };
        // A freeze frame holds one picture: it is read forwards.
        let is_played_backwards = matches!(
            &clip.content,
            ClipContent::Media(segment) if segment.direction.is_reversed()
        );
        let backwards_reading = is_played_backwards
            .then_some(media_asset.description.frame_rate)
            .flatten()
            .map(|frame_rate| BackwardsReading {
                frame_rate,
                file_duration: media_asset.description.duration,
                picture_size: media_asset.description.picture_size,
            });
        let picture = self.picture_preferably_from_proxy(
            backend,
            clip.id,
            &media_asset.description,
            source_time,
            backwards_reading,
            self.takes_quick_pictures && !needs_exact_pictures(clip),
        )?;
        let shown_size = PictureSize {
            width_in_pixels: picture.width(),
            height_in_pixels: picture.height(),
        };
        // The correction's shift is scaled to the picture decoded, original or proxy.
        let source_correction = stabilization.map_or(SourceCorrection::IDENTITY, |stabilization| {
            stabilization_correction_at(stabilization, source_time, shown_size).source_correction
        });
        let mut hidden_regions =
            hidden_regions_of(clip, media_asset.description.frame_rate, source_time);
        // The preview's pictures may be smaller: proxies, or originals read small.
        if self.proxies.is_some()
            && let Some(original_size) = media_asset.description.picture_size
        {
            for region in &mut hidden_regions {
                *region = hidden_region_for_picture_size(region, original_size, shown_size);
            }
        }
        let mut source_picture = SourcePicture {
            picture,
            source_correction,
            regions_to_hide: hidden_regions,
        };
        // A background fill is made from the clip's picture, now: what the blur
        // hides must not show in it.
        if clip.background_fill.is_some() {
            hide_in_picture(
                &mut source_picture.picture,
                &mut source_picture.regions_to_hide,
            );
        }
        Ok(Some(source_picture))
    }

    /// The picture of the described file at `source_time`, read from its proxy when
    /// one is listed, or from the file itself: for the preview, no larger than its
    /// proxy would be, if the backend gives smaller pictures. A proxy that cannot be
    /// read, even opened again, is dropped from the list, and the original is read instead. A proxy
    /// is upright: it is not used for a project describing lying pictures, whose
    /// blurs and crops would not fit it (decision record 0070). A clip played
    /// backwards reads either in windows (`backwards_reading`). With `is_quick`, the
    /// file itself gives the quickest picture near the moment.
    fn picture_preferably_from_proxy(
        &mut self,
        backend: &dyn MediaBackend,
        clip_id: ClipId,
        description: &MediaAssetDescription,
        source_time: Timestamp,
        backwards_reading: Option<BackwardsReading>,
        is_quick: bool,
    ) -> Result<Arc<VideoFrame>, MediaError> {
        let original_path = description.file_path.as_path();
        let proxy = self
            .proxies
            .as_ref()
            .and_then(|proxies| proxies.proxy_for(original_path))
            .filter(|proxy| {
                description
                    .picture_size
                    .is_none_or(|size| size.is_landscape() == proxy.picture_size.is_landscape())
            });
        if let Some(proxy) = proxy {
            let proxy_reading = backwards_reading.map(|reading| BackwardsReading {
                picture_size: Some(proxy.picture_size),
                ..reading
            });
            let reading = SourceReading {
                media_path: original_path,
                file_path: &proxy.proxy_path,
                described_size: None,
                picture_size: Some(proxy.picture_size),
                is_proxy: true,
                sufficient_longer_side: None,
                backwards: proxy_reading,
                is_quick: false,
            };
            if let Ok(picture) =
                self.open_sources
                    .picture_read(backend, clip_id, reading, source_time)
            {
                return Ok(picture);
            }
            if let Some(proxies) = &self.proxies {
                proxies.remove(original_path);
            }
        }
        let reading = SourceReading {
            media_path: original_path,
            file_path: original_path,
            described_size: description.picture_size,
            picture_size: description.picture_size,
            is_proxy: false,
            sufficient_longer_side: self
                .proxies
                .as_ref()
                .zip(description.picture_size)
                .map(|(proxies, original_size)| sufficient_longer_side(proxies, original_size)),
            backwards: backwards_reading,
            is_quick,
        };
        self.open_sources
            .picture_read(backend, clip_id, reading, source_time)
    }

    /// The picture of a text clip, drawn again only if its words, its style or
    /// how its letters stand (letter by letter animations) changed.
    fn text_picture_of(
        &mut self,
        clip_id: ClipId,
        text_content: &TextContent,
        text_pose: TextPose,
    ) -> Arc<VideoFrame> {
        if let Some((drawn_content, drawn_pose, picture)) = self.text_pictures.get(&clip_id)
            && drawn_content == text_content
            && *drawn_pose == text_pose
        {
            return Arc::clone(picture);
        }
        let rasterizer = self.text_rasterizer.get_or_insert_with(TextRasterizer::new);
        let picture = Arc::new(VideoFrame::Rgba(rasterizer.rasterize_posed(
            &text_content.text,
            &text_content.style,
            text_pose,
        )));
        self.text_pictures.insert(
            clip_id,
            (text_content.clone(), text_pose, Arc::clone(&picture)),
        );
        picture
    }
}

/// Whether turning proxies off shows the originals with all their pixels, as the user who
/// turns them off expects (decision record 0055). A phone reads its originals small in any
/// case (decision record 0073): it only turns proxies off to measure.
const ORIGINALS_ARE_WHOLE_WITHOUT_PROXIES: bool = !cfg!(target_os = "android");

/// How many pixels are enough for the longer side of an original's pictures in the preview:
/// as many as its proxy would have, or all of them once proxies are turned off.
fn sufficient_longer_side(proxies: &ReadyProxies, original_size: PictureSize) -> u32 {
    let shown_size = if proxies.are_enabled() || !ORIGINALS_ARE_WHOLE_WITHOUT_PROXIES {
        ProxyFormat::for_this_platform().picture_size_for(original_size)
    } else {
        original_size
    };
    shown_size.width_in_pixels.max(shown_size.height_in_pixels)
}

/// The picture a clip shows, and how stabilisation moves it inside its layer.
struct SourcePicture {
    picture: Arc<VideoFrame>,
    source_correction: SourceCorrection,
    /// What the clip's tracked blurs hide, not hidden yet.
    regions_to_hide: Vec<HiddenRegion>,
}

impl SourcePicture {
    /// A picture no stabilisation moves.
    fn as_it_is(picture: Arc<VideoFrame>) -> Self {
        Self {
            picture,
            source_correction: SourceCorrection::IDENTITY,
            regions_to_hide: Vec::new(),
        }
    }
}

/// What a subtitle picture was drawn from.
#[derive(Debug, Clone, PartialEq)]
struct SubtitleDrawing {
    text: String,
    style: SubtitleStyle,
    canvas_size: PictureSize,
}

/// How much smaller than the project's canvas a picture is composed.
#[derive(Debug, Clone, Copy, PartialEq)]
struct CanvasScale {
    horizontal: f32,
    vertical: f32,
}

impl CanvasScale {
    fn between(canvas_size: PictureSize, drawn_size: PictureSize) -> Self {
        let ratio = |drawn: u32, canvas: u32| {
            if drawn == canvas || canvas == 0 {
                1.0
            } else {
                drawn as f32 / canvas as f32
            }
        };
        Self {
            horizontal: ratio(drawn_size.width_in_pixels, canvas_size.width_in_pixels),
            vertical: ratio(drawn_size.height_in_pixels, canvas_size.height_in_pixels),
        }
    }

    /// `placement`, in the canvas's pixels, in the smaller picture's pixels.
    /// At the canvas's own size it is returned untouched.
    fn applied_to(self, placement: LayerPlacement) -> LayerPlacement {
        if self.horizontal == 1.0 && self.vertical == 1.0 {
            return placement;
        }
        let scale_factor = match placement.sizing {
            // Fitted and filling pictures follow the canvas by themselves.
            LayerSizing::FitInsideCanvas | LayerSizing::FillCanvas => placement.scale_factor,
            LayerSizing::NativePixels => {
                placement.scale_factor * self.horizontal.min(self.vertical)
            }
        };
        LayerPlacement {
            offset_x_in_pixels: placement.offset_x_in_pixels * self.horizontal,
            offset_y_in_pixels: placement.offset_y_in_pixels * self.vertical,
            scale_factor,
            ..placement
        }
    }
}

/// `source_time`, moved back inside a file lasting `file_duration` if it is past
/// its end, so the last frame is held. Files without a duration (still images)
/// are left alone. `clip_geometry` maps the timeline to the file the same way.
pub(crate) fn held_inside_file(
    source_time: Timestamp,
    file_duration: Option<TimeSpan>,
) -> Timestamp {
    let Some(file_duration) = file_duration else {
        return source_time;
    };
    let last_moment = (Timestamp::ZERO + file_duration)
        .checked_sub(TimeSpan::from_ticks(1))
        .unwrap_or(Timestamp::ZERO);
    source_time.min(last_moment)
}

/// The clip's enabled colour adjustments, in order.
fn enabled_color_adjustments(clip: &Clip) -> Vec<ColorAdjustment> {
    clip.effects
        .iter()
        .filter(|effect| effect.is_enabled)
        .filter_map(|effect| match &effect.kind {
            EffectKind::ColorAdjustment(adjustment) => Some(*adjustment),
            EffectKind::ColorLut(_)
            | EffectKind::TrackedBlur(_)
            | EffectKind::Stabilization(_)
            | EffectKind::ChromaKey(_)
            | EffectKind::Sharpen(_)
            | EffectKind::Vignette(_)
            | EffectKind::Equalizer(_)
            | EffectKind::Echo(_)
            | EffectKind::Reverb(_)
            | EffectKind::PitchShift(_) => None,
        })
        .collect()
}

/// The clip's enabled chroma key, sharpening and vignette (the first of each:
/// validation allows only one).
fn enabled_picture_effects(clip: &Clip) -> PictureEffects {
    let mut picture_effects = PictureEffects::NONE;
    for effect in clip.effects.iter().filter(|effect| effect.is_enabled) {
        match &effect.kind {
            EffectKind::ChromaKey(chroma_key) => {
                picture_effects.chroma_key.get_or_insert(*chroma_key);
            }
            EffectKind::Sharpen(sharpen) => {
                picture_effects.sharpen.get_or_insert(*sharpen);
            }
            EffectKind::Vignette(vignette) => {
                picture_effects.vignette.get_or_insert(*vignette);
            }
            EffectKind::ColorAdjustment(_)
            | EffectKind::ColorLut(_)
            | EffectKind::TrackedBlur(_)
            | EffectKind::Stabilization(_)
            | EffectKind::Equalizer(_)
            | EffectKind::Echo(_)
            | EffectKind::Reverb(_)
            | EffectKind::PitchShift(_) => {}
        }
    }
    picture_effects
}

/// The background fill drawn under `clip_layer`, the layer of
/// `planned_layer`'s clip, if the clip has one and some of it shows: a
/// blurred copy gets the clip's colour adjustments and LUT (not its key,
/// sharpening or vignette), so the bands match the graded clip; a colour is
/// drawn as chosen. Neither is drawn where the clip is opaque.
fn background_fill_under(
    planned_layer: &PlannedClipLayer<'_>,
    clip_layer: &PreparedLayer,
    canvas_size: PictureSize,
) -> Option<PreparedLayer> {
    let clip = planned_layer.clip;
    let fill = clip.background_fill?;
    let covered_by = covering_window_of(planned_layer, clip_layer);
    if covered_by.is_some_and(|window| window.covers_canvas(canvas_size)) {
        return None;
    }
    let fill_layer = background_fill_layer(
        &fill,
        &clip_layer.picture,
        &clip_layer.placement,
        planned_layer.motion,
        canvas_size,
    )?;
    let picture = match fill_layer.picture {
        BackgroundFillPicture::ClipPicture => Arc::clone(&clip_layer.picture),
        BackgroundFillPicture::Made(picture) => Arc::new(picture),
    };
    let is_graded_like_the_clip = matches!(fill, BackgroundFill::BlurredCopy { .. });
    Some(PreparedLayer {
        picture,
        regions_to_hide: Vec::new(),
        placement: fill_layer.placement,
        color_adjustments: if is_graded_like_the_clip {
            clip_layer.color_adjustments.clone()
        } else {
            Vec::new()
        },
        color_lut: clip_layer
            .color_lut
            .clone()
            .filter(|_| is_graded_like_the_clip),
        picture_effects: PictureEffects::NONE,
        covered_by,
    })
}

/// The window of `clip_layer` when the clip hides what is under it there: an
/// opaque picture (YUV), at full opacity by its keyframes (a transition's
/// fade is shared with its fill), not keyed, in the normal blend mode.
fn covering_window_of(
    planned_layer: &PlannedClipLayer<'_>,
    clip_layer: &PreparedLayer,
) -> Option<CoveringWindow> {
    let clip = planned_layer.clip;
    let own_opacity = LayerPlacement::of_clip_at(clip, planned_layer.time_in_clip).opacity;
    let is_opaque = matches!(clip_layer.picture.as_ref(), VideoFrame::Yuv420(_))
        && own_opacity >= 1.0
        && clip_layer.picture_effects.chroma_key.is_none()
        && clip.blend_mode == BlendMode::Normal;
    is_opaque.then(|| CoveringWindow {
        placement: clip_layer.placement,
        picture_width: clip_layer.picture.width(),
        picture_height: clip_layer.picture.height(),
    })
}

/// Whether what is drawn on the clip's picture belongs to one exact frame.
fn needs_exact_pictures(clip: &Clip) -> bool {
    clip.effects.iter().any(|effect| {
        effect.is_enabled
            && matches!(
                effect.kind,
                EffectKind::TrackedBlur(_) | EffectKind::Stabilization(_)
            )
    })
}

/// The areas the clip's enabled tracked blurs hide on the frame of its video
/// (at `frame_rate`, when known) that shows `source_time`. Frames a blur never
/// analysed get the wider margin of lost frames (`TrackedBlur::hidden_area_at`).
pub(crate) fn hidden_regions_of(
    clip: &Clip,
    frame_rate: Option<FrameRate>,
    source_time: Timestamp,
) -> Vec<HiddenRegion> {
    clip.effects
        .iter()
        .filter(|effect| effect.is_enabled)
        .filter_map(|effect| match &effect.kind {
            EffectKind::TrackedBlur(tracked_blur) => tracked_blur
                .hidden_area_at(source_time, frame_rate)
                .map(|area| HiddenRegion {
                    area,
                    style: tracked_blur.style,
                    shape: tracked_blur.shape,
                    edge_softness_in_pixels: tracked_blur.edge_softness_in_pixels,
                }),
            EffectKind::ColorAdjustment(_)
            | EffectKind::ColorLut(_)
            | EffectKind::Stabilization(_)
            | EffectKind::ChromaKey(_)
            | EffectKind::Sharpen(_)
            | EffectKind::Vignette(_)
            | EffectKind::Equalizer(_)
            | EffectKind::Echo(_)
            | EffectKind::Reverb(_)
            | EffectKind::PitchShift(_) => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use kadr_core::clip::PlaybackDirection;
    use kadr_core::color::Color;
    use kadr_core::commands::{
        AddClip, AddEffect, AddTrack, ClipEdge, CreatedObjectsExt, ImportMedia, RemoveClip,
        SetClipBackgroundFill, SetClipDirection, SetClipTransition, TrackPosition,
    };
    use kadr_core::effect::{
        BlurShape, BlurStyle, PixelRegion, RegionSample, RegionSampleOrigin, TrackedBlur,
        TrackingConfidence,
    };
    use kadr_core::history::EditSession;
    use kadr_core::project::ProjectSettings;
    use kadr_core::transition::{Transition, TransitionStyle};
    use kadr_media::test_patterns::{BeepPattern, TestVideoDescription, write_test_video};
    use kadr_media::{YuvColorSpace, YuvPicture};

    use super::*;
    use crate::export::ExportError;
    use crate::proxies::{ReadyProxy, SourceFingerprint};
    use crate::test_media::{UnreliableVideos, test_media_backend};
    use kadr_render::{RendererPreference, create_renderer};

    /// The files played end to end, a second each.
    fn project_showing(files: &[&Path]) -> Project {
        let descriptions: Vec<_> = files
            .iter()
            .map(|file| UnreliableVideos::description_of(file))
            .collect();
        project_showing_described(&descriptions)
    }

    /// The videos described played end to end, a second each.
    fn project_showing_described(descriptions: &[MediaAssetDescription]) -> Project {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        for (second, description) in (0..).zip(descriptions) {
            let media_id = session
                .execute(ImportMedia::new(description.clone()))
                .unwrap()
                .first_media_asset_id()
                .unwrap();
            session
                .execute(AddClip::media(
                    track_id,
                    media_id,
                    Timestamp::ZERO,
                    Timestamp::from_whole_seconds(1),
                    Timestamp::from_whole_seconds(second),
                ))
                .unwrap();
        }
        session.into_project()
    }

    fn composer() -> FrameComposer {
        FrameComposer::new(create_renderer(RendererPreference::CpuOnly).unwrap())
    }

    /// Composes the frame `milliseconds` into the timeline.
    fn compose(
        composer: &mut FrameComposer,
        project: &Project,
        backend: &UnreliableVideos,
        milliseconds: u64,
    ) -> Result<Arc<VideoFrame>, ExportError> {
        let time = Timestamp::ZERO + TimeSpan::from_milliseconds(milliseconds);
        let small = PictureSize {
            width_in_pixels: 32,
            height_in_pixels: 18,
        };
        composer.compose_frame_at_size(project, backend, time, small)
    }

    #[test]
    fn a_decoder_that_stopped_working_is_replaced() {
        let video = Path::new("video.mp4");
        let project = project_showing(&[video]);
        let backend = UnreliableVideos::default();
        let mut composer = composer();
        compose(&mut composer, &project, &backend, 0).unwrap();
        compose(&mut composer, &project, &backend, 100).unwrap();
        assert_eq!(backend.files_opened(), [video]);

        backend.take_decoders_back();
        compose(&mut composer, &project, &backend, 200).unwrap();
        compose(&mut composer, &project, &backend, 300).unwrap();
        assert_eq!(backend.files_opened(), [video]);
        assert_eq!(backend.most_decoders_open(), 1, "the dead one closed first");
    }

    #[test]
    fn a_video_that_cannot_be_read_fails_after_a_second_try_and_keeps_no_decoder() {
        let video = Path::new("broken.mp4");
        let project = project_showing(&[video]);
        let backend = UnreliableVideos::with_unreadable(video);
        let mut composer = composer();
        assert!(compose(&mut composer, &project, &backend, 0).is_err());
        assert_eq!(backend.files_opened(), [video, video]);
        assert_eq!(composer.preparer.open_sources.count(), 0);
    }

    /// A video that exists on disk (a proxy is checked against it) and the
    /// list holding its proxy.
    fn video_with_proxy(folder: &Path) -> (PathBuf, PathBuf, Arc<ReadyProxies>) {
        let video = folder.join("video.mp4");
        std::fs::write(&video, b"pictures").unwrap();
        let proxy_path = folder.join("proxy.mp4");
        let proxies = Arc::new(ReadyProxies::new());
        proxies.add(ReadyProxy {
            source_path: video.clone(),
            source_fingerprint: SourceFingerprint::of(&video).unwrap(),
            proxy_path: proxy_path.clone(),
            picture_size: PictureSize {
                width_in_pixels: 16,
                height_in_pixels: 8,
            },
        });
        (video, proxy_path, proxies)
    }

    #[test]
    fn a_proxy_whose_decoder_stopped_working_is_still_the_one_read() {
        let folder = tempfile::tempdir().unwrap();
        let (video, proxy_path, proxies) = video_with_proxy(folder.path());
        let project = project_showing(&[&video]);
        let backend = UnreliableVideos::default();
        let mut composer = composer();
        composer.preparer().use_proxies(Arc::clone(&proxies));
        compose(&mut composer, &project, &backend, 0).unwrap();
        backend.take_decoders_back();
        compose(&mut composer, &project, &backend, 100).unwrap();
        assert_eq!(backend.files_opened(), [&*proxy_path, &*proxy_path]);
        assert!(proxies.proxy_for(&video).is_some());
    }

    #[test]
    fn a_proxy_that_cannot_be_read_is_dropped_for_the_original() {
        let folder = tempfile::tempdir().unwrap();
        let (video, proxy_path, proxies) = video_with_proxy(folder.path());
        let project = project_showing(&[&video]);
        let backend = UnreliableVideos::with_unreadable(&proxy_path);
        let mut composer = composer();
        composer.preparer().use_proxies(Arc::clone(&proxies));
        compose(&mut composer, &project, &backend, 0).unwrap();
        assert_eq!(
            backend.files_opened(),
            [&*proxy_path, &*proxy_path, &*video]
        );
        assert!(proxies.proxy_for(&video).is_none());
    }

    #[test]
    fn quick_pictures_are_for_originals_whose_clip_needs_no_exact_one() {
        let video = Path::new("video.mp4");
        let project = project_showing(&[video]);
        let backend = UnreliableVideos::default();
        let mut composer = composer();
        compose(&mut composer, &project, &backend, 0).unwrap();
        assert_eq!(backend.quick_pictures_asked(), 0, "nobody asked for them");

        composer.preparer().take_quick_pictures(true);
        compose(&mut composer, &project, &backend, 100).unwrap();
        assert_eq!(backend.quick_pictures_asked(), 1);

        // A blur a moment away from its face would show it.
        let (_, clip) = project.timeline().all_clips().next().unwrap();
        let clip_id = clip.id;
        let mut session = EditSession::new(project).unwrap();
        session
            .execute(AddEffect::new(
                clip_id,
                EffectKind::TrackedBlur(TrackedBlur {
                    region_samples: vec![RegionSample {
                        source_time: Timestamp::ZERO,
                        region: PixelRegion {
                            left_in_pixels: 2.0,
                            top_in_pixels: 2.0,
                            width_in_pixels: 6.0,
                            height_in_pixels: 4.0,
                        },
                        confidence: TrackingConfidence::Confident,
                        origin: RegionSampleOrigin::UserSelection,
                    }]
                    .into(),
                    ..TrackedBlur::with_default_style()
                }),
            ))
            .unwrap();
        compose(&mut composer, session.project(), &backend, 200).unwrap();
        assert_eq!(backend.quick_pictures_asked(), 1);
    }

    /// Copying it would take longer than everything else an export does for such
    /// a frame.
    #[test]
    fn a_picture_that_needs_no_drawing_is_handed_over_and_not_copied() {
        let size = PictureSize {
            width_in_pixels: 16,
            height_in_pixels: 8,
        };
        let grey = YuvPicture::from_planes(
            16,
            8,
            vec![120; 16 * 8],
            vec![128; 8 * 4],
            vec![128; 8 * 4],
            YuvColorSpace::BT709_LIMITED,
        );
        let picture = Arc::new(VideoFrame::Yuv420(grey.unwrap()));
        let mut frame = PreparedFrame {
            canvas: CanvasDescription {
                size,
                background: Color::BLACK,
            },
            drawn_size: size,
            layers: vec![PreparedLayer {
                picture: Arc::clone(&picture),
                regions_to_hide: Vec::new(),
                placement: LayerPlacement::FITTED,
                color_adjustments: Vec::new(),
                color_lut: None,
                picture_effects: PictureEffects::NONE,
                covered_by: None,
            }],
            transitions: Vec::new(),
        };
        let mut renderer = create_renderer(RendererPreference::CpuOnly).unwrap();
        let drawn = frame.draw(renderer.as_mut()).unwrap();
        assert!(Arc::ptr_eq(&drawn, &picture));

        frame.layers[0].placement.opacity = 0.5;
        let drawn = frame.draw(renderer.as_mut()).unwrap();
        assert!(*drawn != *picture, "drawn on the black canvas");
    }

    /// The fill is made while the frame is prepared, the blur may come later: a
    /// fill made from the face would show it around the hidden one.
    #[test]
    fn a_background_fill_never_shows_what_a_blur_hides() {
        let project = project_showing(&[Path::new("video.mp4")]);
        let clip_id = project.timeline().clip_ids()[0];
        let mut session = EditSession::new(project).unwrap();
        session
            .execute(SetClipBackgroundFill::new(
                clip_id,
                Some(BackgroundFill::BlurredCopy { blur_strength: 0.5 }),
            ))
            .unwrap();
        // Two bands, above and below a picture of 2:1.
        let mut composer = composer();
        let backend = UnreliableVideos::default();
        let shown = compose(&mut composer, session.project(), &backend, 0).unwrap();
        let is_black = |picture: &VideoFrame| {
            let picture = picture.to_rgba();
            picture.pixels().all(|pixel| pixel.0[..3] == [0, 0, 0])
        };
        assert!(!is_black(&shown));

        // The whole picture hidden in black: nothing else is left anywhere.
        session
            .execute(AddEffect::new(
                clip_id,
                EffectKind::TrackedBlur(TrackedBlur {
                    region_samples: vec![RegionSample {
                        source_time: Timestamp::ZERO,
                        region: PixelRegion {
                            left_in_pixels: 0.0,
                            top_in_pixels: 0.0,
                            width_in_pixels: 16.0,
                            height_in_pixels: 8.0,
                        },
                        confidence: TrackingConfidence::Confident,
                        origin: RegionSampleOrigin::UserSelection,
                    }]
                    .into(),
                    style: BlurStyle::SolidFill {
                        color: Color::BLACK,
                    },
                    shape: BlurShape::Rectangle,
                    edge_softness_in_pixels: 0.0,
                    ..TrackedBlur::with_default_style()
                }),
            ))
            .unwrap();
        let hidden = compose(&mut composer, session.project(), &backend, 0).unwrap();
        assert!(is_black(&hidden));
    }

    #[test]
    fn a_proxy_always_gives_the_exact_picture() {
        let folder = tempfile::tempdir().unwrap();
        let (video, _, proxies) = video_with_proxy(folder.path());
        let project = project_showing(&[&video]);
        let backend = UnreliableVideos::default();
        let mut composer = composer();
        composer.preparer().use_proxies(proxies);
        composer.preparer().take_quick_pictures(true);
        compose(&mut composer, &project, &backend, 0).unwrap();
        assert_eq!(backend.quick_pictures_asked(), 0);
    }

    /// A composer that keeps as many idle decoders as `limits` say, whatever the
    /// device the test runs on.
    fn composer_with(limits: IdleSourceLimits) -> FrameComposer {
        let mut composer = composer();
        composer.preparer.open_sources = OpenVideoSources::new(limits);
        composer
    }

    /// Composes a frame in the middle of each of the first `clip_count` seconds.
    fn compose_every_second(
        composer: &mut FrameComposer,
        project: &Project,
        backend: &UnreliableVideos,
        clip_count: u64,
    ) {
        for second in 0..clip_count {
            compose(composer, project, backend, second * 1_000 + 500).unwrap();
        }
    }

    #[test]
    fn on_a_phone_a_clip_that_is_over_frees_its_decoder_before_the_next_one_opens() {
        let files = [Path::new("a.mp4"), Path::new("b.mp4"), Path::new("c.mp4")];
        let project = project_showing(&files);
        let backend = UnreliableVideos::default();
        let mut composer = composer_with(IdleSourceLimits::PHONE);
        for milliseconds in [500, 1_500, 2_500] {
            compose(&mut composer, &project, &backend, milliseconds).unwrap();
        }
        assert_eq!(backend.files_opened(), files);
        assert_eq!(backend.most_decoders_open(), 1);

        // Past the end, nothing is shown and nothing stays open.
        compose(&mut composer, &project, &backend, 5_000).unwrap();
        assert_eq!(composer.preparer.open_sources.count(), 0);
    }

    #[test]
    fn a_file_cut_into_pieces_is_opened_once() {
        let video = Path::new("video.mp4");
        let project = project_showing(&[video; 5]);
        for limits in [IdleSourceLimits::PHONE, IdleSourceLimits::COMPUTER] {
            let backend = UnreliableVideos::default();
            compose_every_second(&mut composer_with(limits), &project, &backend, 5);
            assert_eq!(backend.files_opened(), [video], "{limits:?}");
            assert_eq!(backend.most_decoders_open(), 1, "{limits:?}");
        }
    }

    #[test]
    fn a_computer_keeps_a_few_decoders_for_files_shown_again() {
        let (interview, cutaway) = (Path::new("interview.mp4"), Path::new("cutaway.mp4"));
        let project = project_showing(&[interview, cutaway, interview, cutaway]);
        let backend = UnreliableVideos::default();
        let mut composer = composer_with(IdleSourceLimits::COMPUTER);
        compose_every_second(&mut composer, &project, &backend, 4);
        assert_eq!(backend.files_opened(), [interview, cutaway]);

        let names: Vec<PathBuf> = (0..9)
            .map(|index| PathBuf::from(format!("{index}.mp4")))
            .collect();
        let files: Vec<&Path> = names.iter().map(PathBuf::as_path).collect();
        let project = project_showing(&files.repeat(2));
        let backend = UnreliableVideos::default();
        let mut composer = composer_with(IdleSourceLimits::COMPUTER);
        compose_every_second(&mut composer, &project, &backend, 9);
        assert_eq!(backend.most_decoders_open(), 5, "four idle, one shown");
        composer.preparer().close_open_sources();
        assert_eq!(composer.preparer.open_sources.count(), 0);
    }

    #[test]
    fn only_one_decoder_of_large_pictures_is_kept_idle() {
        let files = [Path::new("a.mp4"), Path::new("b.mp4"), Path::new("c.mp4")];
        let descriptions = files.map(|file| MediaAssetDescription {
            picture_size: Some(PictureSize {
                width_in_pixels: 3840,
                height_in_pixels: 2160,
            }),
            ..UnreliableVideos::description_of(file)
        });
        let project = project_showing_described(&[descriptions.clone(), descriptions].concat());
        let backend = UnreliableVideos::default();
        let mut composer = composer_with(IdleSourceLimits::COMPUTER);
        compose_every_second(&mut composer, &project, &backend, 3);
        assert_eq!(backend.most_decoders_open(), 2, "one idle, one shown");
    }

    #[test]
    fn an_idle_decoder_that_stopped_working_is_replaced() {
        let (first, second) = (Path::new("a.mp4"), Path::new("b.mp4"));
        let project = project_showing(&[first, second, first]);
        let backend = UnreliableVideos::default();
        let mut composer = composer_with(IdleSourceLimits::COMPUTER);
        compose_every_second(&mut composer, &project, &backend, 2);
        backend.take_decoders_back();
        compose(&mut composer, &project, &backend, 2_500).unwrap();
        assert_eq!(backend.files_opened(), [first, second, first]);
    }

    #[test]
    fn a_file_written_again_or_whose_clip_was_deleted_keeps_no_idle_decoder() {
        let folder = tempfile::tempdir().unwrap();
        let video = folder.path().join("video.mp4");
        std::fs::write(&video, b"pictures").unwrap();
        let other = Path::new("other.mp4");
        let project = project_showing(&[&video, other, &video, other]);
        let backend = UnreliableVideos::default();
        let mut composer = composer_with(IdleSourceLimits::COMPUTER);
        compose_every_second(&mut composer, &project, &backend, 2);
        std::fs::write(&video, b"other pictures").unwrap();
        compose(&mut composer, &project, &backend, 2_500).unwrap();
        assert_eq!(backend.files_opened(), [&*video, other, &*video]);

        // The clip of the idle decoder of `other` is deleted.
        assert_eq!(composer.preparer.open_sources.count(), 2);
        let clip_id = project.timeline().clip_ids()[1];
        let mut session = EditSession::new(project).unwrap();
        session.execute(RemoveClip::new(clip_id)).unwrap();
        compose(&mut composer, session.project(), &backend, 2_600).unwrap();
        assert_eq!(composer.preparer.open_sources.count(), 1);
    }

    #[test]
    fn two_pieces_of_one_file_shown_together_never_share_a_decoder() {
        let video = Path::new("video.mp4");
        let project = project_showing(&[video, video]);
        let second_clip = project.timeline().clip_ids()[1];
        let mut session = EditSession::new(project).unwrap();
        session
            .execute(SetClipTransition::new(
                second_clip,
                ClipEdge::Start,
                Some(Transition {
                    style: TransitionStyle::Fade,
                    duration: TimeSpan::from_milliseconds(400),
                }),
            ))
            .unwrap();
        let backend = UnreliableVideos::default();
        let mut composer = composer_with(IdleSourceLimits::PHONE);
        for milliseconds in [500, 1_000, 1_100, 1_500] {
            compose(&mut composer, session.project(), &backend, milliseconds).unwrap();
        }
        assert_eq!(backend.files_opened(), [video, video]);
        assert_eq!(composer.preparer.open_sources.count(), 1);
    }

    /// A real three-second video whose frames show their number, cut into
    /// pieces of `piece_in_frames` frames starting at the frames of `starts`,
    /// the fourth one played backwards and the sixth one after a transition.
    fn project_of_pieces(folder: &Path, starts: &[u64], piece_in_frames: u64) -> Project {
        let backend = test_media_backend();
        let duration = TimeSpan::from_whole_seconds(3);
        let video = folder.join("numbered.mp4");
        write_test_video(
            &backend,
            &TestVideoDescription {
                output_path: video.clone(),
                width_in_pixels: 64,
                height_in_pixels: 48,
                frame_rate: FrameRate::FPS_30,
                duration,
                audio_sample_rate_in_hertz: 48_000,
                sound: BeepPattern::continuous(1_000.0, 0.5, duration),
            },
        )
        .unwrap();
        let mut session = EditSession::new(Project::new(ProjectSettings {
            canvas_size: PictureSize {
                width_in_pixels: 64,
                height_in_pixels: 48,
            },
            ..ProjectSettings::landscape_1080p()
        }))
        .unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let media_id = session
            .execute(ImportMedia::new(backend.probe(&video).unwrap()))
            .unwrap()
            .first_media_asset_id()
            .unwrap();
        let time_of = |frame| FrameRate::FPS_30.timestamp_of_frame(frame);
        for (index, &start) in (0..).zip(starts) {
            session
                .execute(AddClip::media(
                    track_id,
                    media_id,
                    time_of(start),
                    time_of(start + piece_in_frames),
                    time_of(index * piece_in_frames),
                ))
                .unwrap();
        }
        let clip_ids = session.project().timeline().clip_ids();
        session
            .execute(SetClipDirection::new(
                clip_ids[3],
                PlaybackDirection::ReversedWithoutSound,
            ))
            .unwrap();
        session
            .execute(SetClipTransition::new(
                clip_ids[5],
                ClipEdge::Start,
                Some(Transition {
                    style: TransitionStyle::Fade,
                    duration: time_of(4).span_since(Timestamp::ZERO).unwrap(),
                }),
            ))
            .unwrap();
        session.into_project()
    }

    #[test]
    fn decoders_handed_over_give_the_pictures_of_new_ones() {
        let folder = tempfile::tempdir().unwrap();
        // Short jumps ahead, jumps back, the same piece twice, a piece going on
        // from the one before, the start of the file again.
        let starts = [0, 12, 20, 70, 61, 40, 40, 5, 11, 33, 0, 0];
        let project = project_of_pieces(folder.path(), &starts, 6);
        let backend = test_media_backend();
        for limits in [IdleSourceLimits::PHONE, IdleSourceLimits::COMPUTER] {
            let mut composer_kept = composer_with(limits);
            for frame in 0..starts.len() as u64 * 6 {
                let time = FrameRate::FPS_30.timestamp_of_frame(frame);
                let kept = composer_kept
                    .compose_frame_at::<ExportError>(&project, &backend, time)
                    .unwrap();
                // A composer of its own opens the file for this frame alone.
                let opened_again = composer()
                    .compose_frame_at::<ExportError>(&project, &backend, time)
                    .unwrap();
                assert!(kept == opened_again, "frame {frame} with {limits:?}");
            }
        }
    }
}
