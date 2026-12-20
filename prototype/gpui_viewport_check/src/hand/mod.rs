//! Hand domain: landmark FFI, hand landmark sidecars and hand-bone baking.

pub mod bake;
pub mod capture;
pub mod geometry;
pub mod landmarker;
// Pure hand-joint module (`hand_bones`) is exported from model-core via the
// crate-root alias in main.rs; no `crate::hand::bones` path remains in the host.
