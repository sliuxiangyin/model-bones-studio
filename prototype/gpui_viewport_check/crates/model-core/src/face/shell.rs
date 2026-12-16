//! Welded head shell topology and lip-curve geometry (P2-1).
//!
//! Split into `geometry` (welding, boundary loops, lip windows/curves)
//! and `mouth` (ownership partitioning and slice walking). Public items
//! are re-exported so existing `crate::face_shell::X` paths keep working.

mod geometry;
mod mouth;

pub use geometry::*;
pub use mouth::*;

