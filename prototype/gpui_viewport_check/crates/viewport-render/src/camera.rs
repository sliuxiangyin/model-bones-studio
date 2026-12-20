//! Camera state and projection helpers shared by the WGPU renderer and the
//! UI-side picking code, so overlays and hit tests never disagree.

use glam::{Mat4, Vec3};

use crate::config::{HEIGHT, WIDTH, WORLD_UP_SWITCH_DOT};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraState {
    /// Explicit axis view, independent of the angles used by perspective snapshots.
    pub orthographic: bool,
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
}

impl CameraState {
    pub fn distance(self, radius: f32) -> f32 {
        radius * 3.2 / self.zoom
    }

    pub fn set_axis_view(&mut self, yaw: f32, pitch: f32) {
        self.yaw = yaw;
        self.pitch = pitch;
        self.orthographic = true;
    }
}

/// Viewport lighting preset selected from the topbar light menu.
///
/// The numeric discriminants are the shader's `camera.shading_mode` values:
/// keep them in sync with `character.wgsl`. `Standard` is the original formula
/// and the baseline the headless checks and artifacts pin, so they stay
/// byte-identical. `MaterialPreview` and `Solid` use the camera-relative
/// studio rig, the way Blender's Material Preview lights a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum ShadingMode {
    #[default]
    Standard = 0,
    MaterialPreview = 1,
    Flat = 2,
    /// Blender's solid mode: the material colour only, no texture, lit by the
    /// studio rig.
    Solid = 3,
}

impl ShadingMode {
    /// Shader uniform value (`camera.shading_mode.x`).
    pub fn as_u32(self) -> u32 {
        self as u32
    }

    /// Parse a persisted numeric value; unknown values fall back to `Standard`.
    pub fn from_u32(value: u32) -> Self {
        match value {
            1 => Self::MaterialPreview,
            2 => Self::Flat,
            3 => Self::Solid,
            _ => Self::Standard,
        }
    }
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
    let view = compute_view(camera, center, radius);
    let projection = if camera.orthographic {
        // Match the perspective scale at the orbit target, not at the face.
        let half_h = camera.distance(radius) * std::f32::consts::FRAC_PI_8.tan();
        let half_w = half_h * aspect;
        Mat4::orthographic_rh(-half_w, half_w, -half_h, half_h, radius * 0.01, radius * 10.0)
    } else {
        Mat4::perspective_rh(45_f32.to_radians(), aspect, radius * 0.01, radius * 10.0)
    };
    projection * view
}

/// The world-to-view matrix for the given camera state.
///
/// The shader needs it separately from the projection: the studio light rig
/// is defined relative to the viewer (the way Blender's studio HDRI follows
/// the camera), so the fragment stage transforms the normal into view space.
pub fn compute_view(camera: CameraState, center: Vec3, radius: f32) -> Mat4 {
    let direction = Vec3::new(camera.yaw.sin() * camera.pitch.cos(), camera.pitch.sin(), camera.yaw.cos() * camera.pitch.cos());
    let distance = camera.distance(radius);
    let world_up = if direction.dot(Vec3::Y).abs() > WORLD_UP_SWITCH_DOT { Vec3::Z } else { Vec3::Y };
    let right = world_up.cross(direction).normalize_or_zero();
    let up = direction.cross(right).normalize_or_zero();
    let target = center
        + right * (camera.pan_x * distance * 0.8284271)
        + up * (camera.pan_y * distance * 0.8284271);
    // Orthographic zoom changes scale only. Keep the eye outside the model.
    let eye_distance = if camera.orthographic { radius * 3.2 } else { distance };
    let eye = target + direction * eye_distance;
    Mat4::look_at_rh(eye, target, world_up)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    fn panned_camera() -> CameraState {
        CameraState {
            orthographic: false,
            yaw: 0.0,
            pitch: 0.0,
            zoom: 3.0,
            pan_x: 0.22,
            pan_y: -0.15,
        }
    }

    #[test]
    fn front_view_keeps_off_center_face_aligned() {
        let mut camera = panned_camera();
        let project = |c| compute_view_projection_aspect(c, Vec3::ZERO, 1.0, 1.6);
        let perspective = project(camera);
        let nose = Vec3::Z * 0.25;
        let mid = perspective.project_point3(Vec3::ZERO).truncate();
        assert!((perspective.project_point3(nose).truncate() - mid).length() > 0.01);
        camera.set_axis_view(0.0, 0.0);
        let front = project(camera);
        assert!((front.project_point3(nose).truncate() - mid).length() < 1e-5);
        assert!((front.project_point3(Vec3::ZERO).truncate() - mid).length() < 1e-5);
    }

    #[test]
    fn all_axes_keep_depth_in_frame_at_high_zoom() {
        let mut camera = panned_camera();
        for (yaw, pitch, axis) in [
            (0.0, 0.0, Vec3::Z),
            (PI, 0.0, -Vec3::Z),
            (FRAC_PI_2, 0.0, Vec3::X),
            (-FRAC_PI_2, 0.0, -Vec3::X),
            (0.0, FRAC_PI_2, Vec3::Y),
            (0.0, -FRAC_PI_2, -Vec3::Y),
        ] {
            camera.set_axis_view(yaw, pitch);
            camera.zoom = 40.0;
            let vp = compute_view_projection_aspect(camera, Vec3::ZERO, 1.0, 1.5);
            let near = vp.project_point3(axis);
            let far = vp.project_point3(-axis);
            assert!(near.z > 0.0 && near.z < far.z && far.z < 1.0);
            assert!((near.truncate() - far.truncate()).length() < 1e-5);
        }
    }
}
