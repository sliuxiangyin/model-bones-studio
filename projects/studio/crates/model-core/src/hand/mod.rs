//! Hand domain (GPU-free part): 21-point joint geometry, sidecar IO and the
//! pure landmark data types. The MediaPipe FFI wrapper and the bake pipeline
//! stay in the GPU host crate.

pub mod bones;
pub mod landmark;
