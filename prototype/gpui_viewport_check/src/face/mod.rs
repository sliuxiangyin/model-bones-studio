//! Face domain: part classification, runtime annotation, facial bones,
//! welded head shell, face poses and offscreen face shots.

pub mod annotate;
pub mod annotation_overlay;
pub mod pose;
pub mod shot;

// `parts::format_report` is used by the CLI; other pure face types are exported
// directly from model-core via the crate-root aliases in main.rs.
pub use model_core::face::parts::format_report;
