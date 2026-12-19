//! Editable body + face annotation overlay layer.
//!
//! Unlike the static skeleton/landmark overlay (baked into `overlay_sources` at
//! init), annotations are a mutable working copy shared with the UI. Instances
//! are assembled on the CPU like the pose controllers and re-uploaded only when
//! the annotation state, camera or aspect changes. Depth is passed through
//! `meta.x` so the existing post shader dims markers behind the mesh.

use super::*;
use model_core::annotation::{
    AnnotationPoint, AnnotationSet, body_connections, face_connections,
};

/// Hard cap for one frame's annotation instances (138 markers × ~4 overlays +
/// connection lines + hover/selection halos stays well below this).
pub(crate) const ANNOTATION_INSTANCE_CAPACITY: usize = 4096;

/// Working copy of both annotation sets, shared between UI, render thread and
/// the regeneration job.
#[derive(Clone, Debug, PartialEq)]
pub struct AnnotationOverlayState {
    /// True in Edit mode (and outside morph sculpting); false in Pose mode.
    pub visible: bool,
    pub show_body: bool,
    pub show_face: bool,
    /// Key (`body:<id>` / `face:<index>`) of the selected / hovered marker.
    pub selected: Option<String>,
    pub hover: Option<String>,
    pub points: Vec<AnnotationPoint>,
    pub face_available: bool,
    pub face_status: String,
    pub body_signature: String,
    /// Set once the renderer published the initial documents.
    pub loaded: bool,
    /// Bumped on every working-copy change so renderer caches invalidate.
    pub revision: u64,
}

impl Default for AnnotationOverlayState {
    fn default() -> Self {
        Self {
            visible: false,
            show_body: true,
            show_face: true,
            selected: None,
            hover: None,
            points: Vec::new(),
            face_available: false,
            face_status: "加载中…".to_string(),
            body_signature: String::new(),
            loaded: false,
            revision: 0,
        }
    }
}

impl AnnotationOverlayState {
    pub fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn find(&self, key: &str) -> Option<&AnnotationPoint> {
        self.points.iter().find(|point| point.key == key)
    }

    pub fn find_mut(&mut self, key: &str) -> Option<&mut AnnotationPoint> {
        self.points.iter_mut().find(|point| point.key == key)
    }

    pub fn current_position(&self, key: &str) -> Option<Vec3> {
        self.find(key).map(|point| point.position)
    }

    pub fn body_count(&self) -> usize {
        self.points.iter().filter(|p| p.set == AnnotationSet::Body).count()
    }

    pub fn face_count(&self) -> usize {
        self.points.iter().filter(|p| p.set == AnnotationSet::Face).count()
    }

    // Keep legacy hand endpoints for rig generation and persistence. Both
    // picking and rendering use this filter, independently for each hand.
    fn replaced_hand_tip(&self, name: &str) -> bool {
        let wrist = match name {
            "hand_tip_l" => "wrist_l",
            "hand_tip_r" => "wrist_r",
            _ => return false,
        };
        model_core::annotation::FINGER_CHAINS
            .iter()
            .filter(|chain| chain[0] == wrist)
            .flat_map(|chain| &chain[1..])
            .all(|id| {
                self.points.iter().any(|p| {
                    p.set == AnnotationSet::Body && p.valid && p.name == *id
                })
            })
    }

    pub fn visible_for(&self, point: &AnnotationPoint) -> bool {
        if !self.visible || !point.valid {
            return false;
        }
        match point.set {
            AnnotationSet::Body => self.show_body && !self.replaced_hand_tip(&point.name),
            AnnotationSet::Face => self.show_face,
        }
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct AnnotationOverlayKey {
    pub(crate) camera: CameraState,
    pub(crate) aspect: f32,
    pub(crate) state: AnnotationOverlayState,
}

#[derive(Clone, Copy)]
struct Projected {
    ndc: [f32; 2],
    depth: f32,
}

fn sha_to_scene(point: Vec3) -> Vec3 {
    Vec3::new(point.x, point.z, -point.y)
}

fn project_point(point: Vec3, view_projection: Mat4) -> Option<Projected> {
    let scene = sha_to_scene(point);
    let clip = view_projection * scene.extend(1.0);
    if clip.w <= 0.0 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    if !ndc.is_finite() || ndc.x.abs() > 1.3 || ndc.y.abs() > 1.3 {
        return None;
    }
    Some(Projected { ndc: [ndc.x, ndc.y], depth: ndc.z })
}

fn rgba(color: [u8; 3], alpha: f32) -> [f32; 4] {
    [color[0] as f32 / 255.0, color[1] as f32 / 255.0, color[2] as f32 / 255.0, alpha]
}

fn dim(color: [f32; 4]) -> [f32; 4] {
    [color[0] * 0.42, color[1] * 0.42, color[2] * 0.42, color[3].max(0.5)]
}

fn lighten(color: [f32; 4], amount: f32) -> [f32; 4] {
    [
        color[0] + (1.0 - color[0]) * amount,
        color[1] + (1.0 - color[1]) * amount,
        color[2] + (1.0 - color[2]) * amount,
        color[3],
    ]
}

fn push_dot(out: &mut Vec<OverlayInstance>, at: Projected, radius: f32, color: [f32; 4]) {
    if out.len() >= ANNOTATION_INSTANCE_CAPACITY {
        return;
    }
    out.push(OverlayInstance {
        p0: at.ndc,
        p1: at.ndc,
        color,
        occluded_color: dim(color),
        meta: [at.depth, radius, 1.0, 0.0],
    });
}

fn push_line(out: &mut Vec<OverlayInstance>, a: Projected, b: Projected, width: f32, color: [f32; 4]) {
    if out.len() >= ANNOTATION_INSTANCE_CAPACITY {
        return;
    }
    out.push(OverlayInstance {
        p0: a.ndc,
        p1: b.ndc,
        color,
        occluded_color: dim(color),
        // Conservative occlusion: a segment counts as hidden when either end is behind.
        meta: [a.depth.max(b.depth), width, 0.0, 0.0],
    });
}

fn push_marker(
    out: &mut Vec<OverlayInstance>,
    at: Projected,
    point: &AnnotationPoint,
    selected: bool,
    hovered: bool,
) {
    let base = rgba(point.color(), 0.95);
    let halo = rgba(point.color(), 0.26);
    let white = [1.0, 1.0, 1.0, 0.92];
    let (mut color, mut halo_color, mut radius) = (base, halo, match point.set {
        AnnotationSet::Body if model_core::annotation::is_finger_marker(&point.name) => 3.8,
        AnnotationSet::Body => 6.2,
        AnnotationSet::Face => 4.3,
    });
    if hovered && !selected {
        color = lighten(base, 0.25);
        halo_color = rgba(point.color(), 0.34);
        radius *= 1.15;
    }
    if selected {
        color = lighten(base, 0.35);
        // White selection halo so the picked marker stands out in any region colour.
        push_dot(out, at, radius * 2.7, [1.0, 0.96, 0.82, 0.34]);
    }
    match point.set {
        AnnotationSet::Body => {
            // Blender-like target: soft disc, coloured ring disc, core.
            // Only manually edited markers get the white core; untouched auto
            // markers keep a tinted core so edits are visible at a glance.
            push_dot(out, at, radius * 1.65, halo_color);
            push_dot(out, at, radius, color);
            let core = if point.edited { white } else { lighten(base, 0.55) };
            push_dot(out, at, radius * 0.34, core);
        }
        AnnotationSet::Face => {
            if point.derived {
                // C-tier derived points get an amber warning halo for review.
                push_dot(out, at, radius * 2.05, [1.0, 0.62, 0.25, 0.36]);
            } else {
                push_dot(out, at, radius * 1.55, halo_color);
            }
            push_dot(out, at, radius, color);
            if point.edited {
                push_dot(out, at, radius * 0.42, white);
            }
        }
    }
}

/// CPU-assemble every annotation instance for the current state/camera.
pub(crate) fn build_annotation_instances(
    state: &AnnotationOverlayState,
    view_projection: Mat4,
) -> Vec<OverlayInstance> {
    let mut out: Vec<OverlayInstance> = Vec::with_capacity(320);
    if !state.visible || state.points.is_empty() {
        return out;
    }
    let mut projected: Vec<Option<Projected>> = Vec::with_capacity(state.points.len());
    for point in &state.points {
        let visible = state.visible_for(point);
        projected.push(if visible { project_point(point.position, view_projection) } else { None });
    }

    // Connections first so markers sit above their lines.
    let mut body_index: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    let mut face_index: Vec<Option<usize>> = vec![None; 72];
    for (index, point) in state.points.iter().enumerate() {
        match point.set {
            AnnotationSet::Body => {
                body_index.insert(point.name.as_str(), index);
            }
            AnnotationSet::Face => {
                if point.index < face_index.len() {
                    face_index[point.index] = Some(index);
                }
            }
        }
    }
    if state.show_body {
        let line = [0.78, 0.82, 0.9, 0.5];
        let fingers = model_core::annotation::FINGER_CHAINS.iter()
            .flat_map(|chain| chain.windows(2).map(|pair| (pair[0], pair[1])));
        for (a, b) in body_connections().iter().copied().chain(fingers) {
            let (Some(&ia), Some(&ib)) = (body_index.get(a), body_index.get(b)) else { continue };
            let (Some(pa), Some(pb)) = (projected[ia], projected[ib]) else { continue };
            push_line(&mut out, pa, pb, 2.0, line);
        }
    }
    if state.show_face {
        for (a, b) in face_connections() {
            let (Some(ia), Some(ib)) = (
                face_index.get(a as usize).copied().flatten(),
                face_index.get(b as usize).copied().flatten(),
            ) else {
                continue;
            };
            let (Some(pa), Some(pb)) = (projected[ia], projected[ib]) else { continue };
            let color = rgba(state.points[ia].color(), 0.62);
            push_line(&mut out, pa, pb, 1.6, color);
        }
    }

    // Markers.
    for (index, point) in state.points.iter().enumerate() {
        let Some(at) = projected[index] else { continue };
        let selected = state.selected.as_deref() == Some(point.key.as_str());
        let hovered = state.hover.as_deref() == Some(point.key.as_str());
        push_marker(&mut out, at, point, selected, hovered);
    }
    out.truncate(ANNOTATION_INSTANCE_CAPACITY);
    out
}

impl GpuRenderer {
    /// Rebuild the body skeleton + skin weights in place after a saved marker
    /// edit. Re-reads the GLB (which restores `<stem>.body-landmarks.json`) and
    /// re-uploads only the buffers that depend on the skeleton/weights; GPU
    /// devices, pipelines, surface and morph data stay untouched.
    pub fn reload_body(&mut self, model_path: &std::path::Path) -> anyhow::Result<String> {
        let loaded = crate::loader::load_glb(model_path)?;
        let old_names: Vec<&str> = self.skeleton.bones.iter().map(|b| b.name.as_str()).collect();
        let new_names: Vec<&str> = loaded.skeleton.bones.iter().map(|b| b.name.as_str()).collect();
        anyhow::ensure!(old_names == new_names, "重算后的骨骼清单与当前不一致");
        anyhow::ensure!(
            loaded.vertices.len() * std::mem::size_of::<Vertex>() as usize
                == self.vertex_buffer.size() as usize,
            "重算后的顶点数与当前网格不一致"
        );
        anyhow::ensure!(loaded.indices == self.all_indices, "重算后的索引与当前网格不一致");
        let sources = resources::bone_overlay_sources(&loaded.skeleton, 3.0 * self.width as f32 / WIDTH as f32);
        anyhow::ensure!(
            sources.len() == self.overlay_instance_count as usize,
            "骨架叠加层数量与当前不一致"
        );
        self.queue.write_buffer(&self._overlay_source_buffer, 0, bytemuck::cast_slice(&sources));
        let vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-preview-vertices"),
            size: (loaded.vertices.len() * std::mem::size_of::<Vertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&vertex_buffer, 0, bytemuck::cast_slice(&loaded.vertices));
        self.vertex_buffer = vertex_buffer;
        self.rig_bind = RigBind::build(&loaded.skeleton);
        self.skeleton = loaded.skeleton;
        self.body_mesh = loaded.body_mesh;
        self.weights = loaded.weights;
        self.landmarks = loaded.landmarks;
        self.center = loaded.center;
        self.radius = loaded.radius;
        // Drop every cached GPU upload so the next frame rewrites joints,
        // overlay params and annotation instances from the new skeleton.
        self.cached_pose = None;
        self.cached_camera = None;
        self.cached_selected_bone = None;
        self.cached_hidden_bones = None;
        self.cached_annotation = None;
        self.hidden_bone_mask = [0; 2];
        Ok(format!("身体骨架/权重已重算（{} 骨）", self.skeleton.bones.len()))
    }

    /// Publish the UI-side annotation working copy. Cheap: the instance buffer
    /// is rebuilt lazily in `render_interactive` when state/camera changed.
    pub fn set_annotation_overlay(&mut self, state: AnnotationOverlayState) {
        if self.annotation_overlay != state {
            self.annotation_overlay = state;
        }
    }

    pub(crate) fn sync_annotation_overlay(&mut self, camera: CameraState, view_projection: Mat4) {
        let state = self.annotation_overlay.clone();
        let key = AnnotationOverlayKey {
            camera,
            aspect: self.aspect,
            state: state.clone(),
        };
        if self.cached_annotation.as_ref() == Some(&key) {
            return;
        }
        let instances = build_annotation_instances(&state, view_projection);
        let count = instances.len().min(ANNOTATION_INSTANCE_CAPACITY);
        if count > 0 {
            self.queue.write_buffer(
                &self.annotation_buffer,
                0,
                bytemuck::cast_slice(&instances[..count]),
            );
        }
        self.annotation_count = count as u32;
        self.cached_annotation = Some(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model_core::annotation::{AnnotationSide, body_key};

    fn sample_point(set: AnnotationSet, index: usize, name: &str, position: Vec3) -> AnnotationPoint {
        AnnotationPoint {
            set,
            key: if set == AnnotationSet::Body { body_key(name) } else { format!("face:{index}") },
            index,
            name: name.to_string(),
            side: AnnotationSide::Mid,
            derived: false,
            region: None,
            position,
            auto_position: position,
            edited: false,
            confidence: 0.0,
            confirmed: false,
            valid: true,
        }
    }

    #[test]
    fn only_complete_hands_hide_the_legacy_tip_and_its_line() {
        let mut state = AnnotationOverlayState {
            visible: true,
            ..Default::default()
        };
        for name in ["hand_tip_l", "hand_tip_r", "wrist_l", "wrist_r"] {
            state.points.push(sample_point(AnnotationSet::Body, state.points.len(), name, Vec3::ZERO));
        }
        assert!(state.visible_for(&state.points[0]));
        assert!(state.visible_for(&state.points[1]));
        for chain in model_core::annotation::FINGER_CHAINS {
            for name in &chain[1..] {
                let i = state.points.len();
                state.points.push(sample_point(AnnotationSet::Body, i, name, Vec3::X * i as f32 * 0.01));
            }
        }
        assert!(!state.visible_for(&state.points[0]));
        assert!(!state.visible_for(&state.points[1]));
        assert!(state.points[2..].iter().all(|p| state.visible_for(p)));
        state.find_mut("body:index_2_r").unwrap().valid = false;
        assert!(!state.visible_for(&state.points[0]));
        assert!(state.visible_for(&state.points[1]));
        let mut without_tip = state.clone();
        without_tip.points.remove(0);
        assert_eq!(
            build_annotation_instances(&state, Mat4::IDENTITY).len(),
            build_annotation_instances(&without_tip, Mat4::IDENTITY).len()
        );
        assert!(state.find("body:hand_tip_l").is_some());
    }

    #[test]
    fn annotation_layer_is_hidden_outside_edit_mode_and_builds_when_visible() {
        let camera = CameraState { yaw: 0.0, pitch: 0.12, zoom: 0.7, pan_x: 0.0, pan_y: 0.0 };
        let vp = compute_view_projection_aspect(camera, Vec3::ZERO, 1.0, 1.0);
        let mut state = AnnotationOverlayState::default();
        state.points.push(sample_point(AnnotationSet::Body, 0, "pelvis", Vec3::ZERO));
        assert!(build_annotation_instances(&state, vp).is_empty());
        state.visible = true;
        let instances = build_annotation_instances(&state, vp);
        assert!(instances.len() >= 3, "body marker emits halo + disc + core");
        state.show_body = false;
        assert!(build_annotation_instances(&state, vp).is_empty());
    }
}
