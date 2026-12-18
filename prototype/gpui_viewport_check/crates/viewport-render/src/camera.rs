//! Camera state and projection helpers shared by the WGPU renderer and the
//! UI-side picking code, so overlays and hit tests never disagree.

use glam::{Mat4, Vec3};

use crate::config::{HEIGHT, WIDTH, WORLD_UP_SWITCH_DOT};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraState {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
}

/// Shared camera math: identical in the renderer and in the UI-side bone
/// picking so screen-space overlays and hit tests never disagree.
pub fn compute_view_projection(camera: CameraState, center: Vec3, radius: f32) -> Mat4 {
    compute_view_projection_aspect(camera, center, radius, WIDTH as f32 / HEIGHT as f32)
}

/// Same projection with an explicit aspect ratio.
///
/// The viewport is 640x640, but the offscreen face snapshot renders at its own
/// resolution; the projection must follow the framebuffer or the picture is
/// stretched.
pub fn compute_view_projection_aspect(camera: CameraState, center: Vec3, radius: f32, aspect: f32) -> Mat4 {
    let direction = Vec3::new(camera.yaw.sin() * camera.pitch.cos(), camera.pitch.sin(), camera.yaw.cos() * camera.pitch.cos());
    let distance = radius * 3.2 / camera.zoom;
    let world_up = if direction.dot(Vec3::Y).abs() > WORLD_UP_SWITCH_DOT { Vec3::Z } else { Vec3::Y };
    let right = world_up.cross(direction).normalize_or_zero();
    let up = direction.cross(right).normalize_or_zero();
    let target = center
        + right * (camera.pan_x * distance * 0.8284271)
        + up * (camera.pan_y * distance * 0.8284271);
    let eye = target + direction * distance;
    let view = Mat4::look_at_rh(eye, target, world_up);
    let projection = Mat4::perspective_rh(45_f32.to_radians(), aspect, radius * 0.01, radius * 10.0);
    projection * view
}


/// Project a GLB scene-space point to NDC. Shared by the GPU overlay pass and
/// UI picking so both agree on where a bone or landmark lands on screen.
pub fn project_to_ndc(scene_position: Vec3, view_projection: Mat4) -> Option<(f32, f32, f32)> {
    let clip = view_projection * scene_position.extend(1.0);
    if clip.w <= 0.0 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    if ndc.x.abs() > 1.3 || ndc.y.abs() > 1.3 {
        return None;
    }
    Some((ndc.x, ndc.y, ndc.z))
}

/// Project a GLB scene-space point to overlay pixel coordinates. Returns
/// (x, y, ndc_z); `ndc_z` is used for the same depth-occlusion test as the
/// landmark dots. Public for the UI-side bone picking, which must use the
/// identical mapping.
pub fn project_to_screen(scene_position: Vec3, view_projection: Mat4) -> Option<(i32, i32, f32)> {
    project_to_screen_size(scene_position, view_projection, WIDTH, HEIGHT)
}

/// Same NDC -> pixel mapping at an explicit framebuffer size.
///
/// The interactive viewport keeps a square 1280² framebuffer and stretches it
/// to the panel, with the projection aspect set to the panel's aspect; picking
/// therefore has to map NDC into that same reference framebuffer before the
/// UI maps it back to the panel. Face snapshots use their own real size.
pub fn project_to_screen_size(
    scene_position: Vec3,
    view_projection: Mat4,
    width: u32,
    height: u32,
) -> Option<(i32, i32, f32)> {
    let (nx, ny, nz) = project_to_ndc(scene_position, view_projection)?;
    let x = ((nx * 0.5 + 0.5) * width as f32).round() as i32;
    let y = ((1.0 - (ny * 0.5 + 0.5)) * height as f32).round() as i32;
    Some((x, y, nz))
}
