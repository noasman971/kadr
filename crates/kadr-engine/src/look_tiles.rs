//! The small pictures from which a user chooses one of Kadr's looks: the clip's
//! own frame, plain and then with each look (decision record 0158).
//!
//! The picture is what the edit shows of the source: its tracked blurs are drawn,
//! what the crop removes is left out, it is mirrored like the clip, and it has the
//! clip's own colour adjustments, which come before a look. **A tile never shows a
//! face the edit hides.** Its place on the canvas, its stabilisation, its
//! sharpening and its vignette are left out: they say nothing about a look.
//!
//! A heavy video is read from its proxy when it is ready (decision record 0055),
//! as the preview does: reading one frame of a 4K original takes seconds. Without
//! one the original is read small ([`MediaBackend::open_video_source_for_preview`]).
//! The frame is shrunk before the looks: a grid costs a few milliseconds once it is
//! there.

use std::sync::Arc;

use image::{Rgba, RgbaImage, imageops};
use kadr_core::clip::{Clip, ClipTransform, CropInsets};
use kadr_core::effect::{ColorAdjustment, EffectKind};
use kadr_core::error::EditError;
use kadr_core::ids::ClipId;
use kadr_core::media_asset::{MediaAssetDescription, MediaKind, PictureSize};
use kadr_core::project::Project;
use kadr_core::time::{TimeSpan, Timestamp};
use kadr_media::{MediaBackend, MediaError, VideoFrame};
use kadr_render::color_adjustment::adjust_color_in_sequence;
use kadr_render::{LayerColorLut, hide_regions};

use crate::built_in_looks::ReadyLook;
use crate::clip_geometry::clip_source_time_shown_at;
use crate::export::frame_composer::hidden_regions_of;
use crate::picture_scaling::{shrink_frame_to_rgba, shrink_rgba_image_to_fit};
use crate::proxies::{ReadyProxies, hidden_region_for_picture_size};
use crate::still_frames::StillFrameError;

/// The longer side of a tile's picture: about the size of a tile on a phone's
/// screen, four of them in a row.
const LONGEST_TILE_SIDE_IN_PIXELS: u32 = 240;
/// The longer side a video is read at, if it is larger: enough for a blur to be
/// drawn on it as the preview draws it, and for a cropped picture to stay sharp.
const LONGEST_READ_SIDE_IN_PIXELS: u32 = 640;

/// How many pictures [`look_tiles_of_clip`] makes: the plain one and one per look.
pub const LOOK_TILE_COUNT: usize = ReadyLook::ALL.len() + 1;

/// The frame clip `clip_id` shows at `timeline_time`, small, then the same frame
/// with each look of [`ReadyLook::ALL`] at the strength it starts with. A moment
/// outside the clip gives the clip's closest frame. A video with a proxy in
/// `proxies` is read from it.
///
/// # Errors
///
/// When the clip does not exist or shows no video or picture, or when its file
/// cannot be read.
pub fn look_tiles_of_clip(
    project: &Project,
    backend: &dyn MediaBackend,
    proxies: &ReadyProxies,
    clip_id: ClipId,
    timeline_time: Timestamp,
) -> Result<Vec<RgbaImage>, StillFrameError> {
    let (_, clip) =
        project
            .timeline()
            .find_clip(clip_id)
            .ok_or_else(|| EditError::ClipNotFound {
                clip_id,
                existing_clip_ids: project.timeline().clip_ids(),
            })?;
    let moment = closest_moment_shown(project, clip, timeline_time);
    let source_picture = small_source_picture(project, backend, proxies, clip, moment)?;
    let framed = as_the_clip_frames_it(source_picture, &clip.transform);
    let mut plain = shrink_rgba_image_to_fit(&framed, square(LONGEST_TILE_SIDE_IN_PIXELS));
    adjust_picture(&mut plain, &color_adjustments_of(clip));
    let mut tiles = Vec::with_capacity(LOOK_TILE_COUNT);
    for look in ReadyLook::ALL {
        tiles.push(with_look(&plain, look));
    }
    tiles.insert(0, plain);
    Ok(tiles)
}

/// `timeline_time` brought between the clip's first and last frame.
fn closest_moment_shown(project: &Project, clip: &Clip, timeline_time: Timestamp) -> Timestamp {
    let last_moment = clip
        .timeline_end()
        .checked_sub(TimeSpan::from_ticks(1))
        .unwrap_or(clip.timeline_start);
    let last_frame = project
        .settings()
        .frame_rate
        .frame_start_at_or_before(last_moment);
    timeline_time.min(last_frame).max(clip.timeline_start)
}

/// The clip's source picture at `moment`, small, with its tracked blurs.
fn small_source_picture(
    project: &Project,
    backend: &dyn MediaBackend,
    proxies: &ReadyProxies,
    clip: &Clip,
    moment: Timestamp,
) -> Result<RgbaImage, StillFrameError> {
    let description = described_picture_of(project, clip)?;
    let source_time = if description.kind == MediaKind::Image {
        Timestamp::ZERO
    } else {
        clip_source_time_shown_at(project, clip.id, moment)?.unwrap_or(Timestamp::ZERO)
    };
    let frame = frame_of(backend, proxies, description, source_time)?;
    let mut hidden_regions = hidden_regions_of(clip, description.frame_rate, source_time);
    if let Some(original_size) = description.picture_size {
        let shown_size = PictureSize {
            width_in_pixels: frame.width(),
            height_in_pixels: frame.height(),
        };
        for region in &mut hidden_regions {
            *region = hidden_region_for_picture_size(region, original_size, shown_size);
        }
    }
    let largest_size = square(LONGEST_READ_SIDE_IN_PIXELS);
    if hidden_regions.is_empty() {
        return Ok(shrink_frame_to_rgba(&frame, largest_size));
    }
    Ok(shrink_frame_to_rgba(
        &hide_regions(&frame, &hidden_regions),
        largest_size,
    ))
}

/// The frame of the described file at `source_time`, from its proxy when there is
/// one. The exact frame in both cases: a blur is where the face is on it.
fn frame_of(
    backend: &dyn MediaBackend,
    proxies: &ReadyProxies,
    description: &MediaAssetDescription,
    source_time: Timestamp,
) -> Result<Arc<VideoFrame>, MediaError> {
    // A proxy is upright: not for a project describing lying pictures, whose blurs
    // and crops would not fit it (decision record 0070).
    let proxy = proxies.proxy_for(&description.file_path).filter(|proxy| {
        description
            .picture_size
            .is_none_or(|size| size.is_landscape() == proxy.picture_size.is_landscape())
    });
    // One that cannot be read is left for the preview to drop: it tries twice.
    let from_proxy = proxy.and_then(|proxy| {
        let mut source = backend.open_video_proxy(&proxy.proxy_path).ok()?;
        source.frame_at(source_time).ok()
    });
    if let Some(frame) = from_proxy {
        return Ok(frame);
    }
    backend
        .open_video_source_for_preview(
            &description.file_path,
            description.picture_size,
            LONGEST_READ_SIDE_IN_PIXELS,
        )?
        .frame_at(source_time)
}

const fn square(side_in_pixels: u32) -> PictureSize {
    PictureSize {
        width_in_pixels: side_in_pixels,
        height_in_pixels: side_in_pixels,
    }
}

/// The video or the picture the clip shows.
fn described_picture_of<'project>(
    project: &'project Project,
    clip: &Clip,
) -> Result<&'project MediaAssetDescription, StillFrameError> {
    let without_picture = StillFrameError::ClipHasNoPicture { clip_id: clip.id };
    let Some(media_asset_id) = clip.media_asset_id() else {
        return Err(without_picture);
    };
    let media_asset = project
        .media_asset(media_asset_id)
        .ok_or(StillFrameError::MissingMedia {
            clip_id: clip.id,
            media_asset_id,
        })?;
    if !media_asset.description.has_picture() {
        return Err(without_picture);
    }
    Ok(&media_asset.description)
}

/// `picture` without what the clip's crop removes, mirrored like the clip.
fn as_the_clip_frames_it(picture: RgbaImage, transform: &ClipTransform) -> RgbaImage {
    let mut framed = cropped(picture, &transform.crop);
    if transform.is_flipped_horizontally {
        imageops::flip_horizontal_in_place(&mut framed);
    }
    if transform.is_flipped_vertically {
        imageops::flip_vertical_in_place(&mut framed);
    }
    framed
}

fn cropped(picture: RgbaImage, crop: &CropInsets) -> RgbaImage {
    if *crop == CropInsets::default() {
        return picture;
    }
    let (width, height) = picture.dimensions();
    // What is cut away is never shown, not even half a pixel of it.
    let first_kept = |fraction: f32, side: u32| (fraction * side as f32).ceil() as u32;
    let left = first_kept(crop.left_fraction, width).min(width.saturating_sub(1));
    let top = first_kept(crop.top_fraction, height).min(height.saturating_sub(1));
    let right = first_kept(crop.right_fraction, width);
    let bottom = first_kept(crop.bottom_fraction, height);
    let kept_width = width.saturating_sub(left + right).max(1);
    let kept_height = height.saturating_sub(top + bottom).max(1);
    imageops::crop_imm(&picture, left, top, kept_width, kept_height).to_image()
}

/// The clip's enabled colour adjustments, in order.
fn color_adjustments_of(clip: &Clip) -> Vec<ColorAdjustment> {
    clip.effects
        .iter()
        .filter(|effect| effect.is_enabled)
        .filter_map(|effect| match &effect.kind {
            EffectKind::ColorAdjustment(adjustment) => Some(*adjustment),
            _ => None,
        })
        .collect()
}

fn adjust_picture(picture: &mut RgbaImage, adjustments: &[ColorAdjustment]) {
    if !adjustments.is_empty() {
        change_colors(picture, |rgb| adjust_color_in_sequence(rgb, adjustments));
    }
}

/// `plain` with `look`, at the strength it starts with.
fn with_look(plain: &RgbaImage, look: ReadyLook) -> RgbaImage {
    let mut tile = plain.clone();
    if let Ok(table) = look.table() {
        let color_lut = LayerColorLut {
            table: &table,
            strength_fraction: look.default_strength(),
        };
        change_colors(&mut tile, |rgb| color_lut.apply(rgb));
    }
    tile
}

/// Changes every pixel's colour, not its transparency.
fn change_colors(picture: &mut RgbaImage, change: impl Fn([f32; 3]) -> [f32; 3]) {
    for Rgba([red, green, blue, _]) in picture.pixels_mut() {
        let rgb = [*red, *green, *blue].map(|level| f32::from(level) / 255.0);
        [*red, *green, *blue] =
            change(rgb).map(|level| (level.clamp(0.0, 1.0) * 255.0).round() as u8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crop_keeps_the_rest_of_the_picture_and_at_least_a_pixel() {
        let picture = RgbaImage::from_fn(10, 10, |x, y| Rgba([x as u8, y as u8, 0, 255]));
        let crop = CropInsets {
            left_fraction: 0.25,
            top_fraction: 0.0,
            right_fraction: 0.5,
            bottom_fraction: 0.1,
        };
        let kept = cropped(picture.clone(), &crop);
        assert_eq!(kept.dimensions(), (2, 9));
        assert_eq!(kept.get_pixel(0, 0).0, [3, 0, 0, 255]);

        let nearly_all = CropInsets {
            left_fraction: 0.6,
            right_fraction: 0.39,
            ..CropInsets::default()
        };
        assert_eq!(cropped(picture, &nearly_all).dimensions(), (1, 10));
    }

    #[test]
    fn colours_change_and_transparency_stays() {
        let mut picture = RgbaImage::from_pixel(2, 1, Rgba([255, 0, 51, 40]));
        change_colors(&mut picture, |[red, green, blue]| [green, red, blue]);
        assert_eq!(picture.get_pixel(1, 0).0, [0, 255, 51, 40]);
    }
}
