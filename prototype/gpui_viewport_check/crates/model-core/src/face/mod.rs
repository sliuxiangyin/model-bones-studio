//! Face domain (GPU-free part): part classification, facial bone geometry,
//! welded head shell and the pure `FaceFrame` data carrier. Runtime annotation
//! and offscreen face shots stay in the GPU host crate.

pub mod bones;
pub mod faceit;
pub mod faceit_weights;
pub mod frame;
pub mod morph;
pub mod morph_bake;
pub mod sculpt;
pub mod parts;
pub mod pose_bake;
pub mod rig_fit;
pub mod shell;

pub use morph::{MorphRuntime, MorphState, MORPH_WEIGHT_SLOTS};

pub use bones::{audit_lid_band, format_lid_clip_audits, LidBand, LidClipAudit};
pub use faceit::{format_report as format_faceit_report, map as map_faceit_landmarks, FaceItLandmarks, MappedLandmark};
pub use rig_fit::{
    format_report as format_faceit_rig_report, place as place_faceit_rig, FaceItAssets, LocatorInputs,
    PlacedBone, PlacedRig, Similarity,
};
pub use parts::{
    assign_bones, check_pending, classify, format_pending, format_report, PendingReport,
    PartClassification, PartGeometry, PartKind, ACCEPTED_PENDING_PARTS,
};
