//! Copying the parts of videos that nothing changes into an export, without decoding or
//! encoding them (decision record 0160).
//!
//! ```text
//! timeline:   │ clip as it is               │ clip with a title │ clip as it is    │
//! file:       │ encoded │ copied            │ encoded           │ enc. │ copied    │
//!                       ▲ first picture that stands alone in the video
//! ```
//!
//! - `unchanged_frames.rs`: which frames show a video's picture as it is;
//! - `plan.rs`: which pictures of the videos can be copied for them, and what is left to
//!   encode; what an interface can say of it before an export ([`CopySurvey`]);
//! - `copied_piece.rs`: copying them.
//!
//! The copied pictures are those the export would show, at the same times. When anything
//! goes wrong on the way, the whole export is made again without copies.

mod copied_piece;
mod plan;
mod unchanged_frames;

pub(super) use copied_piece::PictureCopier;
pub(super) use plan::{CopiedPiece, CopyPlan, ExportPiece, plan_copies};
pub use plan::{CopySurvey, NotCopiedPart, NotCopiedReason, WantedEncoding, survey_copyable_parts};
