//! Building the picture of the timeline at one moment.
//!
//! For each visible video track, from bottom to top, the composer finds the clip
//! under the playhead, asks that clip's video source for the right source
//! frame, and hands every picture with its placement to the renderer (GPU or CPU).
//!
//! Each clip gets its own video source, opened when the clip first appears and
//! closed once it is over, so two clips of the same file never fight over one
//! decoder position. The sources of clips no longer shown close before those of
//! new ones open: a phone has few decoders. A source that fails is closed and
//! opened again once before the frame is given up: Android takes the decoders of
//! an app left in the background, and what it took never works again. A clip played backwards reads its file in windows of frames
//! decoded forwards and kept (`reversed_frames.rs`, decision record 0116); a
//! speed curve only changes which source moments are asked for. Text clips are
//! rasterised once and kept while their words, style and revealed part stay the
//! same.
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
use std::path::{Path, PathBuf};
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
use kadr_media::{MediaBackend, MediaError, VideoFrame, VideoFrameSource};
use kadr_render::{
    BackgroundFillPicture, CanvasDescription, ColorLookupTable, CoveringWindow, FrameRenderer,
    HiddenRegion, LayerColorLut, LayerPlacement, LayerSizing, LayerTransition, PictureEffects,
    RenderError, SourceCorrection, TextPose, TextRasterizer, VisualLayer, background_fill_layer,
    hide_regions, is_drawn_as_it_is,
};

use super::clip_layers::{
    PlannedClipLayer, PlannedCombination, clip_under_playhead, plan_track_picture,
};
use crate::color_grading::{ColorTableError, ColorTableLibrary, applied_color_lut_of};
use crate::proxies::{ProxyFormat, ReadyProxies, hidden_region_for_picture_size};
use crate::reversed_frames::ReversedFrameSource;
use crate::stabilization::{applied_stabilization_of, stabilization_correction_at};

/// The decoder of one clip, with the file it reads.
struct OpenVideoSource {
    /// Checked on reuse: after an undo, a clip number can come back for another file.
    file_path: PathBuf,
    /// Checked on reuse too: it says whether the pictures come lying (decision record 0070).
    described_size: Option<PictureSize>,
    /// Checked on reuse too: how small the pictures may be.
    sufficient_longer_side: Option<u32>,
    /// Checked on reuse too: whether frames are read in windows for a clip
    /// played backwards (decision record 0116).
    reads_backwards: bool,
    source: Box<dyn VideoFrameSource>,
}

/// Which file a clip's pictures are read from, and how.
#[derive(Clone, Copy)]
struct SourceReading<'path> {
    file_path: &'path Path,
    /// The size the project describes the file's pictures with.
    described_size: Option<PictureSize>,
    /// Opened for quick jumps.
    is_proxy: bool,
    /// How many pixels are enough for the pictures' longer side: `None` for all of
    /// them.
    sufficient_longer_side: Option<u32>,
    /// Set for a clip played backwards.
    backwards: Option<BackwardsReading>,
    /// Whether the quickest picture near the moment will do.
    is_quick: bool,
}

/// How to read a clip's file for a clip played backwards: in windows of
/// frames numbered at the file's nominal frame rate.
#[derive(Clone, Copy)]
struct BackwardsReading {
    frame_rate: FrameRate,
    file_duration: Option<TimeSpan>,
    picture_size: Option<PictureSize>,
}

/// A layer ready to hand to the renderer, with what it owns.
struct PreparedLayer {
    picture: Arc<VideoFrame>,
    placement: LayerPlacement,
    color_adjustments: Vec<ColorAdjustment>,
    /// The table and its strength.
    color_lut: Option<(Arc<ColorLookupTable>, f32)>,
    picture_effects: PictureEffects,
    /// Where the clip above hides this layer (a background fill under its clip).
    covered_by: Option<CoveringWindow>,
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

/// Renders timeline pictures, keeping decoders, text pictures and LUTs between frames.
pub(crate) struct FrameComposer {
    renderer: Box<dyn FrameRenderer>,
    open_sources: HashMap<ClipId, OpenVideoSource>,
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

impl FrameComposer {
    pub(crate) fn new(renderer: Box<dyn FrameRenderer>) -> Self {
        Self {
            renderer,
            open_sources: HashMap::new(),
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
        self.open_sources.clear();
    }

    /// The table of a LUT file, read if it was not yet or if it changed.
    pub(crate) fn color_table_at(
        &mut self,
        file_path: &Path,
    ) -> Result<Arc<ColorLookupTable>, ColorTableError> {
        self.color_tables.table_at(file_path)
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
    ) -> Result<VideoFrame, Error> {
        let canvas_size = project.settings().canvas_size;
        self.compose_frame_at_size(project, backend, timeline_time, canvas_size)
    }

    /// The picture of `project`'s timeline at `timeline_time`, composed on a
    /// canvas of `drawn_size` (the canvas's shape, smaller: the preview's): what
    /// is measured in canvas pixels (positions, text sizes) is scaled to it,
    /// while videos fit it as they fit the canvas. At the canvas's own size, the
    /// export's picture exactly. A picture that would be handed over as it is at
    /// the canvas's size (a lone video, nothing to draw) is, whatever
    /// `drawn_size`: that is cheaper than drawing it smaller.
    pub(crate) fn compose_frame_at_size<Error: From<MediaError> + From<RenderError>>(
        &mut self,
        project: &Project,
        backend: &dyn MediaBackend,
        timeline_time: Timestamp,
        drawn_size: PictureSize,
    ) -> Result<VideoFrame, Error> {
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
        // deleted) frees its decoder before another one is opened.
        let clips_shown: HashSet<ClipId> = visible_tracks
            .iter()
            .filter_map(|(_, picture)| picture.as_ref())
            .flat_map(|picture| &picture.layers)
            .map(|layer| layer.clip.id)
            .collect();
        self.open_sources
            .retain(|clip_id, _| clips_shown.contains(clip_id));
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
                }) = picture
                {
                    let mut placement = planned_layer.placement();
                    placement.source_correction = source_correction;
                    let clip_layer = PreparedLayer {
                        picture,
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
        let subtitle_track_count = project.timeline().subtitle_tracks().count();
        if self.subtitle_pictures.len() > subtitle_track_count {
            self.forget_subtitle_pictures_not_shown(project, timeline_time);
        }
        self.color_tables.forget_files_unused_by(project);

        let full_canvas = CanvasDescription {
            size: settings.canvas_size,
            background: settings.background_color,
        };
        let mut layers: Vec<VisualLayer<'_>> = prepared_layers
            .iter()
            .map(|layer| VisualLayer {
                picture: layer.picture.as_ref(),
                placement: layer.placement,
                color_adjustments: &layer.color_adjustments,
                color_lut: layer.color_lut.as_ref().map(|(table, strength_fraction)| {
                    LayerColorLut {
                        table: table.as_ref(),
                        strength_fraction: *strength_fraction,
                    }
                }),
                picture_effects: layer.picture_effects,
                covered_by: layer.covered_by,
            })
            .collect();
        let is_drawn_whole = drawn_size == settings.canvas_size
            || (transitions.is_empty() && is_drawn_as_it_is(&full_canvas, &layers));
        if is_drawn_whole {
            return Ok(self.renderer.render_frame_with_transitions(
                &full_canvas,
                &layers,
                &transitions,
            )?);
        }
        let canvas_scale = CanvasScale::between(settings.canvas_size, drawn_size);
        for layer in &mut layers {
            layer.placement = canvas_scale.applied_to(layer.placement);
            if let Some(window) = &mut layer.covered_by {
                window.placement = canvas_scale.applied_to(window.placement);
            }
        }
        let drawn_canvas = CanvasDescription {
            size: drawn_size,
            ..full_canvas
        };
        Ok(self
            .renderer
            .render_frame_with_transitions(&drawn_canvas, &layers, &transitions)?)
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
        if hidden_regions.is_empty() {
            return Ok(Some(SourcePicture {
                picture,
                source_correction,
            }));
        }
        // The preview's pictures may be smaller: proxies, or originals read small.
        if self.proxies.is_some()
            && let Some(original_size) = media_asset.description.picture_size
        {
            for region in &mut hidden_regions {
                *region = hidden_region_for_picture_size(region, original_size, shown_size);
            }
        }
        Ok(Some(SourcePicture {
            picture: Arc::new(hide_regions(&picture, &hidden_regions)),
            source_correction,
        }))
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
                file_path: &proxy.proxy_path,
                described_size: None,
                is_proxy: true,
                sufficient_longer_side: None,
                backwards: proxy_reading,
                is_quick: false,
            };
            if let Ok(picture) = self.picture_read(backend, clip_id, reading, source_time) {
                return Ok(picture);
            }
            if let Some(proxies) = &self.proxies {
                proxies.remove(original_path);
            }
        }
        let reading = SourceReading {
            file_path: original_path,
            described_size: description.picture_size,
            is_proxy: false,
            sufficient_longer_side: self
                .proxies
                .as_ref()
                .zip(description.picture_size)
                .map(|(proxies, original_size)| sufficient_longer_side(proxies, original_size)),
            backwards: backwards_reading,
            is_quick,
        };
        self.picture_read(backend, clip_id, reading, source_time)
    }

    /// The picture at `source_time` of the file `reading` names. When that fails,
    /// the clip's decoder is closed and a new one tried once: a decoder that
    /// failed may never work again (see the module's documentation). One that
    /// fails twice is not kept either.
    fn picture_read(
        &mut self,
        backend: &dyn MediaBackend,
        clip_id: ClipId,
        reading: SourceReading<'_>,
        source_time: Timestamp,
    ) -> Result<Arc<VideoFrame>, MediaError> {
        let mut read_once = || {
            let picture = self
                .video_source_of(backend, clip_id, reading)
                .and_then(|source| {
                    if reading.is_quick {
                        source.quick_frame_near(source_time)
                    } else {
                        source.frame_at(source_time)
                    }
                });
            if picture.is_err() {
                self.open_sources.remove(&clip_id);
            }
            picture
        };
        read_once().or_else(|_| read_once())
    }

    /// The decoder of `clip_id`, opened (or opened again) if it does not read
    /// the file as `reading` says. For a clip played backwards, it reads windows
    /// of frames forwards and keeps them (`reversed_frames.rs`).
    fn video_source_of(
        &mut self,
        backend: &dyn MediaBackend,
        clip_id: ClipId,
        reading: SourceReading<'_>,
    ) -> Result<&mut Box<dyn VideoFrameSource>, MediaError> {
        let SourceReading {
            file_path,
            described_size,
            is_proxy,
            sufficient_longer_side,
            backwards,
            is_quick: _,
        } = reading;
        let reads_backwards = backwards.is_some();
        let has_matching_source = self.open_sources.get(&clip_id).is_some_and(|open_source| {
            open_source.file_path == file_path
                && open_source.described_size == described_size
                && open_source.sufficient_longer_side == sufficient_longer_side
                && open_source.reads_backwards == reads_backwards
        });
        if !has_matching_source {
            self.open_sources.remove(&clip_id);
        }
        let open_source = match self.open_sources.entry(clip_id) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let source = match sufficient_longer_side {
                    _ if is_proxy => backend.open_video_proxy(file_path)?,
                    Some(longer_side) => backend.open_video_source_for_preview(
                        file_path,
                        described_size,
                        longer_side,
                    )?,
                    None => backend.open_video_source_as_described(file_path, described_size)?,
                };
                entry.insert(OpenVideoSource {
                    file_path: file_path.to_path_buf(),
                    described_size,
                    sufficient_longer_side,
                    reads_backwards,
                    source: match backwards {
                        Some(reading) => Box::new(ReversedFrameSource::new(
                            source,
                            reading.frame_rate,
                            reading.file_duration,
                            reading.picture_size,
                        )),
                        None => source,
                    },
                })
            }
        };
        Ok(&mut open_source.source)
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
}

impl SourcePicture {
    /// A picture no stabilisation moves.
    fn as_it_is(picture: Arc<VideoFrame>) -> Self {
        Self {
            picture,
            source_correction: SourceCorrection::IDENTITY,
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
    use kadr_core::commands::{
        AddClip, AddEffect, AddTrack, CreatedObjectsExt, ImportMedia, TrackPosition,
    };
    use kadr_core::effect::{
        PixelRegion, RegionSample, RegionSampleOrigin, TrackedBlur, TrackingConfidence,
    };
    use kadr_core::history::EditSession;
    use kadr_core::project::ProjectSettings;

    use super::*;
    use crate::export::ExportError;
    use crate::proxies::{ReadyProxy, SourceFingerprint};
    use crate::test_media::UnreliableVideos;
    use kadr_render::{RendererPreference, create_renderer};

    /// The files played end to end, a second each.
    fn project_showing(files: &[&Path]) -> Project {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        for (second, file) in (0..).zip(files) {
            let media_id = session
                .execute(ImportMedia::new(UnreliableVideos::description_of(file)))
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
    ) -> Result<VideoFrame, ExportError> {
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
        assert!(composer.open_sources.is_empty());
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
        composer.use_proxies(Arc::clone(&proxies));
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
        composer.use_proxies(Arc::clone(&proxies));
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

        composer.take_quick_pictures(true);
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
                    }],
                    ..TrackedBlur::with_default_style()
                }),
            ))
            .unwrap();
        compose(&mut composer, session.project(), &backend, 200).unwrap();
        assert_eq!(backend.quick_pictures_asked(), 1);
    }

    #[test]
    fn a_proxy_always_gives_the_exact_picture() {
        let folder = tempfile::tempdir().unwrap();
        let (video, _, proxies) = video_with_proxy(folder.path());
        let project = project_showing(&[&video]);
        let backend = UnreliableVideos::default();
        let mut composer = composer();
        composer.use_proxies(proxies);
        composer.take_quick_pictures(true);
        compose(&mut composer, &project, &backend, 0).unwrap();
        assert_eq!(backend.quick_pictures_asked(), 0);
    }

    #[test]
    fn a_clip_that_is_over_frees_its_decoder_before_the_next_one_opens() {
        let files = [Path::new("a.mp4"), Path::new("b.mp4"), Path::new("c.mp4")];
        let project = project_showing(&files);
        let backend = UnreliableVideos::default();
        let mut composer = composer();
        for milliseconds in [500, 1_500, 2_500] {
            compose(&mut composer, &project, &backend, milliseconds).unwrap();
        }
        assert_eq!(backend.files_opened(), files);
        assert_eq!(backend.most_decoders_open(), 1);

        // Past the end, nothing is shown and nothing stays open.
        compose(&mut composer, &project, &backend, 5_000).unwrap();
        assert!(composer.open_sources.is_empty());
    }
}
