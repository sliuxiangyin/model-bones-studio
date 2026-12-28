//! Face domain (GPU-free part): part classification, facial bone geometry,
//! welded head shell and the pure `FaceFrame` data carrier. Runtime annotation
//! and offscreen face shots stay in the GPU host crate.

pub mod bones;
pub mod constraint_pose;
pub mod control_rig;
pub mod faceit;
pub mod faceit_weights;
pub mod expression_file;
pub mod expression_set;
pub mod frame;
pub mod jaw_calibration;
mod jaw_geometry;
#[path = "../loader/jaw_heat.rs"]
pub mod jaw_heat;
pub mod lip_eight;
pub mod lip_field;
pub mod jaw_native;
pub mod jaw_package;
pub mod morph;
pub mod morph_bake;
pub mod parts;
pub mod pose_bake;
pub mod rig_fit;
pub mod sculpt;
pub mod shell;

pub use morph::{MORPH_WEIGHT_SLOTS, MorphRuntime, MorphState};

pub use bones::{LidBand, LidClipAudit, audit_lid_band, format_lid_clip_audits};
pub use faceit::{
    FaceItLandmarks, MappedLandmark, format_report as format_faceit_report,
    map as map_faceit_landmarks,
};
pub use parts::{
    ACCEPTED_PENDING_PARTS, PartClassification, PartGeometry, PartKind, PendingReport,
    assign_bones, check_pending, classify, format_pending, format_report,
};
pub use rig_fit::{
    FaceItAssets, LocatorInputs, PlacedBone, PlacedRig, Similarity,
    format_report as format_faceit_rig_report, place as place_faceit_rig,
};
