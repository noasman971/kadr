//! Export sizes: the presets every interface offers, the usual resolutions
//! (480p to 4K) in a project's own shape, and drawing a project at another size
//! of the same shape.
//!
//! An export at another size of the **same shape** (a 1280 × 720 project
//! exported in 1920 × 1080) renders a scaled copy of the project: positions and
//! text sizes, measured in canvas pixels, grow with the canvas. Another shape
//! (a vertical export of a horizontal project) is refused here: it changes the
//! framing, so the interface first changes the project itself, as an edit the
//! user can see and undo.
//!
//! "The same shape" is to the pixel (decision record 0080): sides are even
//! numbers, so 480p of a 16:9 project is 854 × 480, a third of a pixel wider
//! than the exact 853.3. A size whose width or height is within one pixel of
//! the exact one for the other side has the project's shape.

use kadr_core::animation::Keyframe;
use kadr_core::clip::{AnimatableProperty, ClipContent};
use kadr_core::commands::{
    ChangeProjectSettings, SetClipPropertyValue, SetClipText, SetKeyframe, SetSubtitleStyle,
};
use kadr_core::error::EditError;
use kadr_core::history::{EditSession, Transaction};
use kadr_core::media_asset::PictureSize;
use kadr_core::project::Project;

/// A ready-made export size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExportPreset {
    /// 1920 × 1080 landscape.
    Youtube1080p,
    /// 3840 × 2160 landscape.
    Youtube4k,
    /// 1080 × 1920 vertical: TikTok, Instagram Reels, YouTube Shorts.
    VerticalReelsShorts,
    /// 1080 × 1080.
    Square1080,
}

impl ExportPreset {
    /// Every preset, in the order interfaces list them.
    pub const ALL: [Self; 4] = [
        Self::Youtube1080p,
        Self::Youtube4k,
        Self::VerticalReelsShorts,
        Self::Square1080,
    ];

    /// The picture size of the preset.
    pub const fn picture_size(self) -> PictureSize {
        let (width_in_pixels, height_in_pixels) = match self {
            Self::Youtube1080p => (1920, 1080),
            Self::Youtube4k => (3840, 2160),
            Self::VerticalReelsShorts => (1080, 1920),
            Self::Square1080 => (1080, 1080),
        };
        PictureSize {
            width_in_pixels,
            height_in_pixels,
        }
    }
}

/// The largest canvas side the engine accepts (`kadr_core::validation`).
const MAXIMUM_SIDE_IN_PIXELS: u32 = 8192;

/// A usual video resolution, named after its shorter side ("720p"), for a
/// project of any shape: 720p is 1280 × 720 for a 16:9 project, 720 × 1280
/// for a vertical one and 720 × 900 for a 4:5 one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExportResolution {
    /// The shorter side is 480 pixels ("SD").
    P480,
    /// 720 pixels ("HD").
    P720,
    /// 1080 pixels ("Full HD").
    P1080,
    /// 1440 pixels ("2K", "QHD").
    P1440,
    /// 2160 pixels ("4K", "UHD").
    P2160,
}

impl ExportResolution {
    /// Every resolution, from the smallest.
    pub const ALL: [Self; 5] = [
        Self::P480,
        Self::P720,
        Self::P1080,
        Self::P1440,
        Self::P2160,
    ];

    /// The length of the shorter side, in pixels.
    pub const fn shorter_side_in_pixels(self) -> u32 {
        match self {
            Self::P480 => 480,
            Self::P720 => 720,
            Self::P1080 => 1080,
            Self::P1440 => 1440,
            Self::P2160 => 2160,
        }
    }

    /// The picture size of this resolution in the shape of `canvas_size`: its
    /// shorter side at [`shorter_side_in_pixels`](Self::shorter_side_in_pixels),
    /// its longer side in proportion, rounded to the nearest even number.
    /// `None` when the longer side would pass the engine's limit (8192 pixels:
    /// 4K of a very wide project).
    pub fn picture_size_for(self, canvas_size: PictureSize) -> Option<PictureSize> {
        picture_size_with_shorter_side(canvas_size, self.shorter_side_in_pixels())
    }
}

/// The picture size in the shape of `canvas_size` whose shorter side is
/// `shorter_side_in_pixels`, its longer side in proportion, rounded to the
/// nearest even number. `None` for an empty canvas, or when the longer side
/// would pass the engine's limit (8192 pixels).
pub fn picture_size_with_shorter_side(
    canvas_size: PictureSize,
    shorter_side_in_pixels: u32,
) -> Option<PictureSize> {
    let shorter = shorter_side_in_pixels;
    let (width, height) = (canvas_size.width_in_pixels, canvas_size.height_in_pixels);
    if width == 0 || height == 0 || shorter == 0 {
        return None;
    }
    let picture = if width >= height {
        PictureSize {
            width_in_pixels: nearest_even_proportion(shorter, width, height),
            height_in_pixels: shorter,
        }
    } else {
        PictureSize {
            width_in_pixels: shorter,
            height_in_pixels: nearest_even_proportion(shorter, height, width),
        }
    };
    let longer = picture.width_in_pixels.max(picture.height_in_pixels);
    (longer <= MAXIMUM_SIDE_IN_PIXELS).then_some(picture)
}

/// `side × numerator / denominator`, rounded to the nearest even number (half
/// up), in exact integers.
fn nearest_even_proportion(side: u32, numerator: u32, denominator: u32) -> u32 {
    let product = u64::from(side) * u64::from(numerator);
    let denominator = u64::from(denominator);
    // round(product / (2 × denominator)) × 2
    let halves = (product + denominator) / (2 * denominator);
    u32::try_from(halves * 2).unwrap_or(u32::MAX)
}

/// Why a project cannot be exported at a size.
#[derive(Debug, thiserror::Error)]
pub enum ExportSizeError {
    /// The export size has another shape than the project's canvas.
    #[error(
        "the project is {}×{} but the export is {}×{}, another shape",
        project_size.width_in_pixels,
        project_size.height_in_pixels,
        export_size.width_in_pixels,
        export_size.height_in_pixels
    )]
    OtherShape {
        /// The project's canvas.
        project_size: PictureSize,
        /// The size asked for.
        export_size: PictureSize,
    },
    /// Scaling the project failed (the size is outside the engine's limits, for example).
    #[error(transparent)]
    Edit(#[from] EditError),
}

/// Whether two picture sizes have exactly the same shape.
pub fn have_same_shape(first: PictureSize, second: PictureSize) -> bool {
    u64::from(first.width_in_pixels) * u64::from(second.height_in_pixels)
        == u64::from(first.height_in_pixels) * u64::from(second.width_in_pixels)
}

/// Whether `size` has the shape of `reference` to the pixel: its width is
/// within one pixel of the exact width for its height, or its height within
/// one pixel of the exact height for its width (854 × 480 has the shape of
/// 1920 × 1080; 854 × 482 does not). Sides being even numbers, the usual
/// resolutions of most shapes cannot be exact (decision record 0080).
pub fn has_shape_of(size: PictureSize, reference: PictureSize) -> bool {
    let (width, height) = (
        i128::from(size.width_in_pixels),
        i128::from(size.height_in_pixels),
    );
    let (reference_width, reference_height) = (
        i128::from(reference.width_in_pixels),
        i128::from(reference.height_in_pixels),
    );
    // |width − height × rw / rh| ≤ 1, or |height − width × rh / rw| ≤ 1,
    // multiplied through by rh (or rw) to stay in integers.
    let cross_difference = (width * reference_height - height * reference_width).abs();
    cross_difference <= reference_height || cross_difference <= reference_width
}

/// The project to export at `export_size`: the project itself at its own size, or
/// a copy scaled to a bigger or smaller canvas of the same shape (to the pixel:
/// [`has_shape_of`]).
///
/// # Errors
///
/// [`ExportSizeError::OtherShape`] for another shape; [`ExportSizeError::Edit`]
/// when the engine refuses the scaled project.
pub fn project_at_export_size(
    project: &Project,
    export_size: PictureSize,
) -> Result<Project, ExportSizeError> {
    let project_size = project.settings().canvas_size;
    if export_size == project_size {
        return Ok(project.clone());
    }
    if !has_shape_of(export_size, project_size) {
        return Err(ExportSizeError::OtherShape {
            project_size,
            export_size,
        });
    }
    Ok(project_scaled_to_canvas(project, export_size)?)
}

/// A copy of `project` drawn on a canvas of `new_size` (same shape): positions
/// and text sizes, measured in canvas pixels, are scaled by the same factor.
fn project_scaled_to_canvas(
    project: &Project,
    new_size: PictureSize,
) -> Result<Project, EditError> {
    let old_size = project.settings().canvas_size;
    let mut settings = *project.settings();
    settings.canvas_size = new_size;
    let mut session = EditSession::new(project.clone()).map_err(EditError::from)?;
    session.transaction("Scale for export", |transaction| {
        transaction.execute(ChangeProjectSettings::new(settings))?;
        refit_clips_to_canvas(transaction, old_size, new_size)
    })?;
    Ok(session.into_project())
}

/// Moves and resizes what is measured in canvas pixels when the canvas goes from
/// `old_size` to `new_size`: horizontal positions follow the width, vertical ones
/// the height, and text sizes the smaller of the two changes, so titles keep
/// their place on the picture and still fit, like videos (which are fitted to the
/// canvas whatever its size). Video scales are relative to the canvas, blur
/// regions are in source pixels and crops are fractions: they stay as they are.
/// Subtitle styles are refitted with
/// [`SubtitleStyle::refitted_from_canvas_to_canvas`](kadr_core::subtitle::SubtitleStyle::refitted_from_canvas_to_canvas).
///
/// Call it inside the transaction that changes the canvas size.
///
/// # Errors
///
/// The engine's refusal of one of the changes (the transaction is then undone).
pub fn refit_clips_to_canvas(
    transaction: &mut Transaction<'_>,
    old_size: PictureSize,
    new_size: PictureSize,
) -> Result<(), EditError> {
    let horizontal_factor = new_size.width_in_pixels as f32 / old_size.width_in_pixels as f32;
    let vertical_factor = new_size.height_in_pixels as f32 / old_size.height_in_pixels as f32;
    let text_factor = horizontal_factor.min(vertical_factor);
    let clips: Vec<_> = transaction
        .project()
        .timeline()
        .all_clips()
        .map(|(_, clip)| clip.clone())
        .collect();
    for clip in clips {
        for (property, factor) in [
            (AnimatableProperty::PositionX, horizontal_factor),
            (AnimatableProperty::PositionY, vertical_factor),
        ] {
            let value = clip.animated_property(property);
            if value.is_animated() {
                for keyframe in value.keyframes() {
                    let scaled = Keyframe {
                        value: keyframe.value * factor,
                        ..*keyframe
                    };
                    transaction.execute(SetKeyframe::new(clip.id, property, scaled))?;
                }
            } else if value.constant_value != 0.0 {
                let scaled = value.constant_value * factor;
                transaction.execute(SetClipPropertyValue::new(clip.id, property, scaled))?;
            }
        }
        if let ClipContent::Text(text_content) = &clip.content {
            let mut style = text_content.style.clone();
            style.font_size_in_pixels *= text_factor;
            transaction
                .execute(SetClipText::new(clip.id, text_content.text.clone()).with_style(style))?;
        }
    }
    // Subtitles keep their size and margin relative to the defaults of the
    // canvas: on a vertical canvas they move clear of the apps' buttons.
    let subtitle_styles: Vec<_> = transaction
        .project()
        .timeline()
        .subtitle_tracks()
        .filter_map(|track| Some((track.id, track.subtitle_style.clone()?)))
        .collect();
    for (track_id, style) in subtitle_styles {
        let refitted = style.refitted_from_canvas_to_canvas(old_size, new_size);
        transaction.execute(SetSubtitleStyle::new(track_id, refitted))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kadr_core::clip::TextStyle;
    use kadr_core::commands::{AddClip, AddTrack, CreatedObjectsExt, TrackPosition};
    use kadr_core::project::ProjectSettings;
    use kadr_core::time::{TimeSpan, Timestamp};
    use kadr_core::timeline::TrackKind;

    /// A 1280 × 720 project with a title moved 100 px right, in 40 px type.
    fn project_with_a_title() -> (Project, kadr_core::ids::ClipId) {
        let mut settings = ProjectSettings::landscape_1080p();
        settings.canvas_size = PictureSize {
            width_in_pixels: 1280,
            height_in_pixels: 720,
        };
        let mut session = EditSession::new(Project::new(settings)).unwrap();
        let track_id = session
            .execute(AddTrack::new(TrackKind::Video, TrackPosition::Top))
            .unwrap()
            .first_track_id()
            .unwrap();
        let clip_id = session
            .execute(AddClip::text(
                track_id,
                "Lisbonne",
                TimeSpan::from_whole_seconds(3),
                Timestamp::ZERO,
            ))
            .unwrap()
            .first_clip_id()
            .unwrap();
        let style = TextStyle {
            font_size_in_pixels: 40.0,
            ..TextStyle::default()
        };
        session
            .execute(SetClipText::new(clip_id, "Lisbonne").with_style(style))
            .unwrap();
        session
            .execute(SetClipPropertyValue::new(
                clip_id,
                AnimatableProperty::PositionX,
                100.0,
            ))
            .unwrap();
        (session.into_project(), clip_id)
    }

    #[test]
    fn presets_have_their_sizes_and_shapes() {
        assert_eq!(ExportPreset::Youtube4k.picture_size().width_in_pixels, 3840);
        assert!(have_same_shape(
            ExportPreset::Youtube1080p.picture_size(),
            ExportPreset::Youtube4k.picture_size()
        ));
        assert!(!have_same_shape(
            ExportPreset::Youtube1080p.picture_size(),
            ExportPreset::VerticalReelsShorts.picture_size()
        ));
        assert_eq!(ExportPreset::ALL.len(), 4);
    }

    fn size(width_in_pixels: u32, height_in_pixels: u32) -> PictureSize {
        PictureSize {
            width_in_pixels,
            height_in_pixels,
        }
    }

    #[test]
    fn resolutions_follow_the_project_shape_with_even_sides() {
        let landscape = size(1920, 1080);
        let sizes: Vec<_> = ExportResolution::ALL
            .iter()
            .map(|resolution| resolution.picture_size_for(landscape).unwrap())
            .collect();
        assert_eq!(
            sizes,
            vec![
                size(854, 480),
                size(1280, 720),
                size(1920, 1080),
                size(2560, 1440),
                size(3840, 2160)
            ]
        );
        let vertical = size(1080, 1920);
        assert_eq!(
            ExportResolution::P720.picture_size_for(vertical),
            Some(size(720, 1280))
        );
        assert_eq!(
            ExportResolution::P480.picture_size_for(vertical),
            Some(size(480, 854))
        );
        assert_eq!(
            ExportResolution::P1440.picture_size_for(size(1080, 1350)),
            Some(size(1440, 1800))
        );
        assert_eq!(
            ExportResolution::P480.picture_size_for(size(1440, 1080)),
            Some(size(640, 480))
        );
        assert_eq!(
            ExportResolution::P2160.picture_size_for(size(2560, 1080)),
            Some(size(5120, 2160))
        );
        assert_eq!(
            ExportResolution::P1080.picture_size_for(size(1080, 1080)),
            Some(size(1080, 1080))
        );
        // A custom shape: 1000 × 700 at 480p is 685.7 × 480, rounded to 686.
        assert_eq!(
            ExportResolution::P480.picture_size_for(size(1000, 700)),
            Some(size(686, 480))
        );
        // 4K of a very wide project would pass the engine's 8192 pixels.
        assert_eq!(
            ExportResolution::P2160.picture_size_for(size(8192, 1080)),
            None
        );
    }

    #[test]
    fn every_resolution_has_the_shape_of_its_project() {
        for canvas in [
            size(1920, 1080),
            size(1080, 1920),
            size(1080, 1080),
            size(1080, 1350),
            size(1440, 1080),
            size(2560, 1080),
            size(1000, 700),
            size(1366, 768),
        ] {
            for resolution in ExportResolution::ALL {
                let picture = resolution.picture_size_for(canvas).unwrap();
                assert!(
                    has_shape_of(picture, canvas),
                    "{resolution:?} of {canvas:?} gives {picture:?}"
                );
                assert_eq!(picture.width_in_pixels % 2, 0);
                assert_eq!(picture.height_in_pixels % 2, 0);
            }
        }
    }

    #[test]
    fn the_shape_is_kept_to_the_pixel() {
        let landscape = size(1920, 1080);
        assert!(has_shape_of(size(3840, 2160), landscape));
        assert!(has_shape_of(size(854, 480), landscape));
        assert!(has_shape_of(size(852, 480), landscape));
        assert!(!has_shape_of(size(856, 480), landscape));
        assert!(!has_shape_of(size(854, 482), landscape));
        assert!(!has_shape_of(size(1080, 1920), landscape));
        assert!(!has_shape_of(size(1080, 1080), landscape));
        assert!(has_shape_of(size(480, 854), size(1080, 1920)));
    }

    #[test]
    fn a_resolution_of_rounded_shape_scales_the_project() {
        let (project, clip_id) = project_with_a_title();
        let picture = ExportResolution::P480
            .picture_size_for(project.settings().canvas_size)
            .unwrap();
        assert_eq!(picture, size(854, 480));
        let exported = project_at_export_size(&project, picture).unwrap();
        assert_eq!(exported.settings().canvas_size, picture);
        let (_, clip) = exported.timeline().find_clip(clip_id).unwrap();
        // 1280 → 854 wide: 100 px right becomes 66.7 px; the text follows the
        // smaller change, 720 → 480.
        let position_x = clip.animated_property(AnimatableProperty::PositionX);
        assert!((position_x.constant_value - 100.0 * 854.0 / 1280.0).abs() < 0.001);
        let ClipContent::Text(text) = &clip.content else {
            panic!("the title is still a text clip");
        };
        assert!((text.style.font_size_in_pixels - 40.0 * 480.0 / 720.0).abs() < 0.001);
    }

    #[test]
    fn the_same_size_gives_the_project_itself() {
        let (project, _) = project_with_a_title();
        let exported = project_at_export_size(&project, project.settings().canvas_size).unwrap();
        assert_eq!(exported, project);
    }

    #[test]
    fn a_bigger_size_of_the_same_shape_scales_positions_and_text() {
        let (project, clip_id) = project_with_a_title();
        let exported =
            project_at_export_size(&project, ExportPreset::Youtube1080p.picture_size()).unwrap();
        assert_eq!(
            exported.settings().canvas_size,
            ExportPreset::Youtube1080p.picture_size()
        );
        let (_, clip) = exported.timeline().find_clip(clip_id).unwrap();
        let position_x = clip.animated_property(AnimatableProperty::PositionX);
        assert!((position_x.constant_value - 150.0).abs() < 0.001);
        let ClipContent::Text(text) = &clip.content else {
            panic!("the title is still a text clip");
        };
        assert!((text.style.font_size_in_pixels - 60.0).abs() < 0.001);
        // The project itself is untouched.
        assert_eq!(project.settings().canvas_size.width_in_pixels, 1280);
    }

    #[test]
    fn refitting_to_another_shape_keeps_titles_in_place_and_fitting() {
        let (project, clip_id) = project_with_a_title();
        let mut session = EditSession::new(project).unwrap();
        let old_size = session.project().settings().canvas_size;
        let new_size = ExportPreset::VerticalReelsShorts.picture_size();
        session
            .execute(SetClipPropertyValue::new(
                clip_id,
                AnimatableProperty::PositionY,
                270.0,
            ))
            .unwrap();
        session
            .transaction("Refit", |transaction| {
                let mut settings = *transaction.project().settings();
                settings.canvas_size = new_size;
                transaction.execute(ChangeProjectSettings::new(settings))?;
                refit_clips_to_canvas(transaction, old_size, new_size)
            })
            .unwrap();
        let (_, clip) = session.project().timeline().find_clip(clip_id).unwrap();
        // 1280 × 720 → 1080 × 1920: x × 0.84375, y × 2.666…, text × 0.84375.
        let x = clip
            .animated_property(AnimatableProperty::PositionX)
            .constant_value;
        let y = clip
            .animated_property(AnimatableProperty::PositionY)
            .constant_value;
        assert!((x - 84.375).abs() < 0.01);
        assert!((y - 720.0).abs() < 0.01);
        let ClipContent::Text(text) = &clip.content else {
            panic!("the title is still a text clip");
        };
        assert!((text.style.font_size_in_pixels - 33.75).abs() < 0.01);
    }

    #[test]
    fn another_shape_is_refused() {
        let (project, _) = project_with_a_title();
        let error =
            project_at_export_size(&project, ExportPreset::VerticalReelsShorts.picture_size())
                .unwrap_err();
        assert!(matches!(error, ExportSizeError::OtherShape { .. }));
        assert!(error.to_string().contains("1280×720"));
    }
}
