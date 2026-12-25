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
    /// The rectangle around its own place on the canvas (left, top, right and
    /// bottom edges, in canvas pixels), without its animation: what lines up with
    /// the canvas and the other clips.
    pub resting_bounds: [f32; 4],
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
            resting_bounds: placement.resting_bounds,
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

    /// The middle of the picture drawn at `overlay`'s moment.
    fn drawn_centre(overlay: &TitleOverlay) -> (f32, f32) {
        let [a, b, c, d, e, f] = overlay.picture_to_canvas;
        let (x, y) = (
            overlay.picture_width as f32 / 2.0,
            overlay.picture_height as f32 / 2.0,
        );
        (a * x + c * y + e, b * x + d * y + f)
    }

    #[test]
    fn an_animated_title_rests_at_its_own_place_wherever_it_is_drawn() {
        let animations = [
            serde_json::json!({ "type": "setTextLoop", "changes": { "kind": "float" } }),
            serde_json::json!({ "type": "setTextLoop", "changes": { "kind": "swing" } }),
            serde_json::json!({
                "type": "setTextAnimation", "edge": "start", "changes": { "kind": "slide" },
            }),
        ];
        for animation in animations {
            let mut session =
                EditSession::new(Project::new(ProjectSettings::landscape_1080p())).unwrap();
            let add_title = EditRequest::AddTitle {
                start_ticks: 0,
                text: "Hello".to_string(),
                style: TitleStyle::Title,
            };
            let clip_id = apply_edit_request(&mut session, &mut false, &add_title)
                .unwrap()
                .created_clip_ids[0];
            let mut request = animation.clone();
            request["clipId"] = serde_json::json!(clip_id);
            let request: EditRequest = serde_json::from_value(request).unwrap();
            apply_edit_request(&mut session, &mut false, &request).unwrap();

            let overlays: Vec<TitleOverlay> = [50, 700, 1_300, 1_900]
                .into_iter()
                .map(|milliseconds| {
                    let time = Timestamp::from_milliseconds(milliseconds);
                    title_overlay_at(session.project(), clip_id, time)
                        .unwrap()
                        .unwrap()
                })
                .collect();
            let farthest = overlays
                .iter()
                .map(|overlay| {
                    let (x, y) = drawn_centre(overlay);
                    (x - 960.0).hypot(y - 540.0)
                })
                .fold(0.0, f32::max);
            assert!(farthest > 5.0, "{animation} does not move the title");

            for overlay in &overlays {
                // A new title is in the middle of the canvas, upright, at its own size.
                let [left, top, right, bottom] = overlay.resting_bounds;
                assert_eq!(((left + right) / 2.0, (top + bottom) / 2.0), (960.0, 540.0));
                assert_eq!(
                    (right - left, bottom - top),
                    (overlay.picture_width as f32, overlay.picture_height as f32)
                );
            }
        }
    }
}
