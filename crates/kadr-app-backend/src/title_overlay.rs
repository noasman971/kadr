//! Where a title is drawn on the preview (phase 9l, decision record 0150): the
//! size of its picture and the renderer's mapping from that picture onto the
//! canvas, so a front end draws the title's box exactly where the export shows
//! it, and turns a finger moving or pinching it into a new position or scale.

use kadr_core::ids::ClipId;
use kadr_core::project::Project;
use kadr_core::time::Timestamp;
use kadr_engine::clip_geometry::title_placement;
use serde::Serialize;

use crate::command_error::CommandResult;

/// What the preview needs to draw a title's box at one moment.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleOverlay {
    /// The title.
    pub clip_id: ClipId,
    /// The width of its picture (its words, their effects and a small
    /// margin), in pixels, before its own scale.
    pub picture_width: u32,
    /// The height of its picture, in pixels.
    pub picture_height: u32,
    /// Picture pixels to canvas pixels, in SVG's `matrix(a, b, c, d, e, f)`
    /// order: its position, scale, rotation and animation at that moment.
    pub picture_to_canvas: [f32; 6],
}

/// The box of title `clip_id` at `timeline_time`, or `None` when the clip is
/// not a title or does not show then.
///
/// # Errors
///
/// When the clip does not exist.
pub fn title_overlay_at(
    project: &Project,
    clip_id: ClipId,
    timeline_time: Timestamp,
) -> CommandResult<Option<TitleOverlay>> {
    Ok(
        title_placement(project, clip_id, timeline_time)?.map(|placement| TitleOverlay {
            clip_id,
            picture_width: placement.picture_size.width_in_pixels,
            picture_height: placement.picture_size.height_in_pixels,
            picture_to_canvas: placement.mapping.matrix,
        }),
    )
}

#[cfg(test)]
mod tests {
    use kadr_core::history::EditSession;
    use kadr_core::project::ProjectSettings;

    use super::*;
    use crate::editing::{EditRequest, TitleStyle, apply_edit_request};

    #[test]
    fn a_title_has_a_box_where_it_shows_and_none_elsewhere() {
        let mut session =
            EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
        let request = EditRequest::AddTitle {
            start_ticks: 0,
            text: "Hello".to_string(),
            style: TitleStyle::Title,
        };
        let outcome = apply_edit_request(&mut session, &mut false, &request).unwrap();
        let clip_id = outcome.created_clip_ids[0];

        let overlay =
            title_overlay_at(session.project(), clip_id, Timestamp::from_whole_seconds(1))
                .unwrap()
                .unwrap();
        assert_eq!(overlay.clip_id, clip_id);
        assert!(overlay.picture_width > overlay.picture_height);
        // A new title is centred on the canvas, at its own size.
        let [a, _, _, d, e, f] = overlay.picture_to_canvas;
        assert!((a - 1.0).abs() < 1e-4 && (d - 1.0).abs() < 1e-4);
        let centre_x = e + overlay.picture_width as f32 / 2.0;
        let centre_y = f + overlay.picture_height as f32 / 2.0;
        assert!((centre_x - 960.0).abs() < 1.0 && (centre_y - 540.0).abs() < 1.0);

        assert!(
            title_overlay_at(session.project(), clip_id, Timestamp::from_whole_seconds(4))
                .unwrap()
                .is_none()
        );
    }
}
