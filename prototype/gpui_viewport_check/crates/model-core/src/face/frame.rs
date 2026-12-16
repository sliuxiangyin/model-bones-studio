//! Pure data carried from an offscreen GPU render back into the domain layer.
//!
//! `FaceFrame` lives in core (not in the GPU `face::shot`) so that
//! `hand::bones::backproject` can turn a screen pixel into a SHA-space point
//! without making the core depend on the renderer. The GPU layer constructs
//! it; the domain layer only reads its matrices and buffers.

use glam::{Mat4, Vec3};

/// One rendered frame plus everything needed to turn a screen pixel back into
/// a 3D point in the same space the mesh lives in.
pub struct FaceFrame {
    /// Tightly packed RGBA8, width * height * 4 bytes.
    pub color: Vec<u8>,
    /// NDC depth per pixel, row major.
    pub depth: Vec<f32>,
    /// Column-major projection matrix the shader used.
    pub view_projection: Mat4,
    /// Its inverse, so back-projection is one matrix multiply.
    pub view_projection_inverse: Mat4,
    pub width: u32,
    pub height: u32,
    /// Scene-space camera target and framing radius.
    pub center: Vec3,
    pub radius: f32,
    pub distance: f32,
    /// Scene-space bounds of every drawn part:
    /// (node, primitive, triangles, min, max).
    pub part_bounds: Vec<(String, usize, usize, Vec3, Vec3)>,
}
