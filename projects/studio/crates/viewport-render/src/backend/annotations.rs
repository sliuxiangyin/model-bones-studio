//! Editable body + face annotation overlay layer.
//!
//! Unlike the static skeleton/landmark overlay (baked into `overlay_sources` at
//! init), annotations are a mutable working copy shared with the UI. Instances
//! are assembled on the CPU like the pose controllers and re-uploaded only when
//! the annotation state, camera or aspect changes. Depth is passed through
//! `meta.x` so the existing post shader dims markers behind the mesh.

use super::*;
use model_core::annotation::{AnnotationPoint, AnnotationSet, body_connections, lip_sides};

/// Hard cap for one frame's annotation instances (138 markers × ~4 overlays +
/// connection lines + hover/selection halos stays well below this).
pub(crate) const ANNOTATION_INSTANCE_CAPACITY: usize = 4096;

/// Total length of the click-to-locate flash.
pub const ANNOTATION_FLASH_DURATION: std::time::Duration = std::time::Duration::from_secs(2);
/// How many times the locator ring breathes inside that duration.
pub const ANNOTATION_FLASH_PULSES: u32 = 4;
/// Outer radius of the locator ring at rest, in marker radii. It sits outside
/// the selection halo (2.7x) so the marker and the ring stay readable together.
const FLASH_RING_BASE: f32 = 3.4;
/// Inner edge of the locator ring as a fraction of its outer radius.
const FLASH_RING_INNER: f32 = 0.72;

/// One marker's "locate me" flash: the key plus the current pulse.
#[derive(Clone, Debug, PartialEq)]
pub struct AnnotationFlash {
    pub key: String,
    /// Pulse in permille: 0 = ring at rest size, 1000 = twice the rest size.
    pub pulse: u16,
}

impl AnnotationFlash {
    pub fn new(key: impl Into<String>, pulse: f32) -> Self {
        Self {
            key: key.into(),
            pulse: (pulse.clamp(0.0, 1.0) * 1000.0).round() as u16,
        }
    }

    pub fn pulse(&self) -> f32 {
        self.pulse as f32 / 1000.0
    }
}

/// Pulse (0..=1) of the locator ring `elapsed` after it started; `None` once
/// the flash is over. Every pulse starts and ends at 0 so the ring returns to
/// its rest size between breaths.
pub fn annotation_flash_pulse(elapsed: std::time::Duration) -> Option<f32> {
    if elapsed >= ANNOTATION_FLASH_DURATION {
        return None;
    }
    let period = ANNOTATION_FLASH_DURATION.as_secs_f32() / ANNOTATION_FLASH_PULSES as f32;
    let phase = (elapsed.as_secs_f32() / period).fract();
    Some(0.5 - 0.5 * (std::f32::consts::TAU * phase).cos())
}

/// Working copy of both annotation sets, shared between UI, render thread and
/// the regeneration job.
#[derive(Clone, Debug, PartialEq)]
pub struct AnnotationOverlayState {
    /// True in Edit mode (and outside morph sculpting); false in Pose mode.
    pub visible: bool,
    pub show_body: bool,
    pub show_fingers: bool,
    pub weighted_fingers: [usize; 2],
    /// SHA bone, two hand landmark indices and reason, grouped by side.
    pub finger_issues: [Vec<(&'static str, usize, usize, &'static str)>; 2],
    pub show_face: bool,
    /// Draw the preview face bones; the face landmarks stay controlled by `show_face`.
    pub show_face_bones: bool,
    pub face_preview: Option<std::sync::Arc<FacePreview>>,
    pub preview_index: usize,
    pub control_frame: u32,
    pub custom_slider: Option<std::sync::Arc<model_core::face::control_rig::CustomSlider>>,
    pub control_layout: Option<std::sync::Arc<model_core::face::control_rig::ControlLayout>>,
    /// `None` restores the pre-drag state when the drag is cancelled.
    pub gaze_grab: f32,
    pub rig_config: model_core::face::control_rig::RigConfig,
    pub control_drag: Option<(String, Option<model_core::face::control_rig::Controls>)>,
    /// Controller driver selected for viewport editing (falls back to the pose label).
    pub control_selected: Option<String>,
    pub control_hover: Option<String>,
    pub expression_set: model_core::face::expression_set::ExpressionSet,
    pub shape_selection: Vec<model_core::face::expression_set::ExpressionSet>,
    pub shape_weights: std::collections::BTreeMap<String, f32>,
    pub mixed_preview: Option<face_preview::PreviewMesh>,
    /// A freshly published overlay needs one project lookup, even on a same-model reload.
    pub shape_restore_pending: bool,
    pub saved_shape_sets: Vec<model_core::face::expression_set::ExpressionSet>,
    pub preview_controls: Option<model_core::face::control_rig::Controls>,
    pub preview_mesh: Option<face_preview::PreviewMesh>,
    /// Key (`body:<id>` / `face:<index>`) of the selected / hovered marker.
    pub selected: Option<String>,
    pub warnings: Vec<(String, model_core::annotation::DiagnosticLevel)>,
    pub hover: Option<String>,
    /// Marker currently flashing so the user can find it; `None` at rest.
    /// Changing the pulse alone invalidates the renderer caches, so this field
    /// must not be written together with `touch()`: a diagnosis started while
    /// a flash is running compares revisions and would report a false change.
    pub flash: Option<AnnotationFlash>,
    pub points: Vec<AnnotationPoint>,
    /// Derived overlay only. Never include these in landmark documents or solver rows.
    pub locators: Vec<AnnotationPoint>,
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
            show_fingers: true,
            weighted_fingers: [0; 2],
            finger_issues: Default::default(),
            show_face: true,
            show_face_bones: true,
            face_preview: None,
            preview_index: 0,
            control_frame: 1,
            custom_slider: None,
            control_layout: None,
            gaze_grab: 0.,
            rig_config: Default::default(),
            control_drag: None,
            control_selected: None,
            control_hover: None,
            expression_set: Default::default(),
            shape_selection: vec![Default::default()],
            shape_weights: Default::default(),
            mixed_preview: None,
            shape_restore_pending: false,
            saved_shape_sets: Vec::new(),
            preview_controls: None,
            preview_mesh: None,
            selected: None,
            warnings: Vec::new(),
            hover: None,
            flash: None,
            points: Vec::new(),
            locators: Vec::new(),
            face_available: false,
            face_status: "加载中…".to_string(),
            body_signature: String::new(),
            loaded: false,
            revision: 0,
        }
    }
}

#[path = "face_preview.rs"]
mod face_preview;
pub use face_preview::FacePreview;

impl AnnotationOverlayState {
    pub fn touch(&mut self) {
        if self
            .face_preview
            .as_ref()
            .is_some_and(|p| !p.matches(&self.points))
        {
            self.face_preview = None;
            self.saved_shape_sets.clear();
            self.shape_weights.clear();
            self.mixed_preview = None;
            self.preview_mesh = None;
            self.preview_controls = None;
            self.control_layout = None;
            self.control_drag = None;
            self.control_selected = None;
            self.control_hover = None;
            self.preview_index = 0;
        }
        if self.preview_controls.is_none() {
            self.custom_slider = None;
            self.control_drag = None;
        }
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn find(&self, key: &str) -> Option<&AnnotationPoint> {
        self.markers().find(|point| point.key == key)
    }

    pub fn markers(&self) -> impl Iterator<Item = &AnnotationPoint> {
        self.points.iter().chain(&self.locators)
    }

    pub fn find_mut(&mut self, key: &str) -> Option<&mut AnnotationPoint> {
        self.points
            .iter_mut()
            .chain(&mut self.locators)
            .find(|point| point.key == key)
    }

    pub fn current_position(&self, key: &str) -> Option<Vec3> {
        self.find(key).map(|point| point.position)
    }

    pub fn body_count(&self) -> usize {
        self.points
            .iter()
            .filter(|p| p.set == AnnotationSet::Body)
            .count()
    }

    pub fn face_count(&self) -> usize {
        self.points
            .iter()
            .filter(|p| p.set == AnnotationSet::Face)
            .count()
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
                self.points
                    .iter()
                    .any(|p| p.set == AnnotationSet::Body && p.valid && p.name == *id)
            })
    }

    pub fn visible_for(&self, point: &AnnotationPoint) -> bool {
        if !self.visible || !point.valid {
            return false;
        }
        match point.set {
            AnnotationSet::Body if model_core::annotation::is_finger_marker(&point.name) => {
                self.show_fingers
            }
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
    Some(Projected {
        ndc: [ndc.x, ndc.y],
        depth: ndc.z,
    })
}

fn rgba(color: [u8; 3], alpha: f32) -> [f32; 4] {
    [
        color[0] as f32 / 255.0,
        color[1] as f32 / 255.0,
        color[2] as f32 / 255.0,
        alpha,
    ]
}

fn dim(color: [f32; 4]) -> [f32; 4] {
    [
        color[0] * 0.42,
        color[1] * 0.42,
        color[2] * 0.42,
        color[3].max(0.5),
    ]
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

/// Hollow ring: shape 2 in `meta.z`, inner edge in `meta.w`.
fn push_ring(
    out: &mut Vec<OverlayInstance>,
    at: Projected,
    radius: f32,
    inner: f32,
    color: [f32; 4],
) {
    if out.len() >= ANNOTATION_INSTANCE_CAPACITY {
        return;
    }
    out.push(OverlayInstance {
        p0: at.ndc,
        p1: at.ndc,
        color,
        occluded_color: dim(color),
        meta: [at.depth, radius, 2.0, inner],
    });
}

/// Bright white locator ring for a marker picked in the diagnosis list. It
/// breathes between one and two times its rest size; the marker itself is
/// drawn afterwards so it stays visible inside the ring.
fn push_flash_ring(out: &mut Vec<OverlayInstance>, at: Projected, radius: f32, pulse: f32) {
    let outer = radius * FLASH_RING_BASE * (1.0 + pulse);
    let alpha = 0.35 + 0.65 * pulse;
    push_ring(out, at, outer, FLASH_RING_INNER, [1.0, 1.0, 1.0, alpha]);
}

fn marker_radius(point: &AnnotationPoint) -> f32 {
    match point.set {
        AnnotationSet::Body if model_core::annotation::is_finger_marker(&point.name) => 3.8,
        AnnotationSet::Body => 6.2,
        AnnotationSet::Face => 4.3,
    }
}

fn push_line(
    out: &mut Vec<OverlayInstance>,
    a: Projected,
    b: Projected,
    width: f32,
    color: [f32; 4],
) {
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
    let (mut color, mut halo_color, mut radius) = (base, halo, marker_radius(point));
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
            let core = if point.edited || point.confirmed {
                white
            } else {
                lighten(base, 0.55)
            };
            push_dot(out, at, radius * 0.34, core);
        }
        AnnotationSet::Face => {
            if point.derived && !point.confirmed {
                // C-tier derived points get an amber warning halo for review.
                push_dot(out, at, radius * 2.05, [1.0, 0.62, 0.25, 0.36]);
            } else {
                push_dot(out, at, radius * 1.55, halo_color);
            }
            push_dot(out, at, radius, color);
            if point.edited || point.confirmed {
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
    for point in state.markers() {
        let visible = state.visible_for(point);
        projected.push(if visible {
            project_point(point.position, view_projection)
        } else {
            None
        });
    }

    // Connections first so markers sit above their lines.
    let mut body_index: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    let mut face_index: Vec<Option<usize>> = vec![None; lip_sides::COUNT];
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
    if state.show_body || state.show_fingers {
        let line = [0.78, 0.82, 0.9, 0.5];
        let fingers = model_core::annotation::FINGER_CHAINS
            .iter()
            .flat_map(|chain| chain.windows(2).map(|pair| (pair[0], pair[1])));
        for (a, b) in body_connections().iter().copied().chain(fingers) {
            let (Some(&ia), Some(&ib)) = (body_index.get(a), body_index.get(b)) else {
                continue;
            };
            let (Some(pa), Some(pb)) = (projected[ia], projected[ib]) else {
                continue;
            };
            push_line(&mut out, pa, pb, 2.0, line);
        }
    }
    if state.show_face {
        if state.show_face_bones
            && let Some(preview) = state
                .preview_pose()
                .filter(|_| state.preview_controls.is_none())
        {
            for &[a, b] in &preview.lines {
                if let (Some(start), Some(end)) = (
                    project_point(a, view_projection),
                    project_point(b, view_projection),
                ) {
                    push_line(&mut out, start, end, 1.8, rgba([44, 222, 190], 0.92));
                    push_dot(&mut out, start, 2.2, rgba([255, 201, 88], 0.95));
                }
            }
        }
        for (a, b) in lip_sides::connections(&face_index) {
            let (Some(ia), Some(ib)) = (
                face_index.get(a as usize).copied().flatten(),
                face_index.get(b as usize).copied().flatten(),
            ) else {
                continue;
            };
            let (Some(pa), Some(pb)) = (projected[ia], projected[ib]) else {
                continue;
            };
            let color = rgba(state.points[ia].color(), 0.62);
            push_line(&mut out, pa, pb, 1.6, color);
        }
    }

    // Follow the same jaw landmark fallback as the baked displacement field.
    if let Some((i, neck)) = state
        .locators
        .iter()
        .enumerate()
        .find(|(_, p)| p.index == 112)
        && let Some(end) = projected[state.points.len() + i]
        && let Some(start) =
            face_index[usize::from(neck.name != "neck_anchor_chin")].and_then(|k| projected[k])
    {
        push_line(&mut out, start, end, 1.6, rgba(neck.color(), 0.75));
    }
    // Markers.
    if let Some(i) = state.locators.iter().position(|p| p.index == 102)
        && let Some(center) = projected[state.points.len() + i]
    {
        for j in [24, 25] {
            if let Some(end) = face_index[j].and_then(|k| projected[k]) {
                push_line(
                    &mut out,
                    center,
                    end,
                    1.3,
                    rgba(state.locators[i].color(), 0.55),
                );
            }
        }
    }
    for (index, point) in state.markers().enumerate() {
        let Some(at) = projected[index] else { continue };
        let selected = state.selected.as_deref() == Some(point.key.as_str());
        let hovered = state.hover.as_deref() == Some(point.key.as_str());
        // Locator ring first: it must sit under the marker, never over it.
        if let Some(flash) = state.flash.as_ref().filter(|f| f.key == point.key) {
            push_flash_ring(&mut out, at, marker_radius(point), flash.pulse());
        }
        if let Some((_, level)) = state.warnings.iter().find(|(k, _)| k == &point.key) {
            use model_core::annotation::DiagnosticLevel::*;
            let color = match level {
                Error => [1.0, 0.04, 0.05, 0.75],
                Suggestion => [1.0, 0.34, 0.02, 0.65],
                Review => [1.0, 0.86, 0.08, 0.50],
            };
            push_dot(
                &mut out,
                at,
                if point.set == AnnotationSet::Face {
                    10.0
                } else {
                    14.0
                },
                color,
            );
        }
        push_marker(&mut out, at, point, selected, hovered);
    }
    push_control_widgets(&mut out, state, view_projection);
    out.truncate(ANNOTATION_INSTANCE_CAPACITY);
    out
}

fn push_control_widgets(
    out: &mut Vec<OverlayInstance>,
    state: &AnnotationOverlayState,
    view_projection: Mat4,
) {
    let mut axes = state.control_axes();
    if !axes.is_empty()
        && let Some(layout) = &state.control_layout
        && let Some(c) = state.effective_controls()
    {
        if let Some(hover) = &state.control_hover {
            axes.sort_by_key(|(name, _)| {
                (state.control_selected.as_ref() == Some(name), name == hover)
            });
        }
        layout.attach_widgets(&c, &mut axes);
    }
    for (name, handle) in axes {
        let project = |p| project_point(p, view_projection);
        let hovered = state.control_hover.as_deref() == Some(name.as_str());
        let selected = state.control_selected.as_deref() == Some(name.as_str());
        let owns_widget = !handle.lines.is_empty();
        let (line, axis, knob, width, dot) = if selected {
            (
                rgba([255, 200, 73], 0.72),
                rgba([255, 200, 73], 0.95),
                rgba([255, 200, 73], 1.0),
                2.5,
                6.0,
            )
        } else if hovered {
            (
                rgba([79, 143, 247], 0.9),
                rgba([79, 143, 247], 0.95),
                rgba([79, 143, 247], 1.0),
                2.0,
                5.0,
            )
        } else {
            (
                rgba([74, 222, 128], 0.72),
                rgba([74, 222, 128], 0.92),
                rgba([74, 222, 128], 1.0),
                1.6,
                4.5,
            )
        };
        for [a, b] in handle.lines {
            if let (Some(from), Some(to)) = (project(a), project(b)) {
                push_line(out, from, to, width, line);
            }
        }
        if let (Some(a), Some(b)) = (project(handle.start), project(handle.end)) {
            push_line(out, a, b, width + 0.4, axis);
        }
        if owns_widget && let Some(p) = project(handle.center) {
            push_dot(out, p, dot, knob);
        }
    }
}

impl GpuRenderer {
    /// 在临时角色上计算。只上传身体部件的关节和权重，保留当前材质、姿态与表情缓冲。
    pub(crate) fn refresh_face_parts(&mut self, path: &std::path::Path) -> anyhow::Result<()> {
        let loaded = crate::loader::load_glb(path)?;
        anyhow::ensure!(
            loaded.part_signature == self.part_signature
                && loaded.indices == self.all_indices
                && loaded
                    .parts
                    .iter()
                    .map(|p| (p.source_node, p.primitive, p.is_body, p.vertex_count))
                    .eq(self.parts.iter().map(|p| (
                        p.source_node,
                        p.primitive,
                        p.is_body,
                        p.vertex_count
                    ))),
            "模型或身体主体范围已改变，无法仅刷新面部部件"
        );
        (self.face_snap, self.preview_geometry) = super::expression_mesh::capture(&loaded);
        self.face_locators =
            std::sync::Arc::new(model_core::loader::mouth::build_faceit_locators(&loaded));
        self.expression_gpu = None;
        self.annotation_overlay.clear_face_preview();
        self.classifications = loaded.classifications;
        self.cached_annotation = None;
        Ok(())
    }

    pub(crate) fn bind_attachments(
        &mut self,
        path: &std::path::Path,
        plan: &model_core::arp::attachments::Plan,
    ) -> anyhow::Result<String> {
        use model_core::arp::attachments::{Plan, eligible, key};
        use std::mem::{offset_of, size_of};
        let mut candidate = crate::loader::load_glb(path)?;
        plan.validate(&self.part_signature, &self.classifications)?;
        model_core::arp::runtime::attach_with_plan(path, &mut candidate, Some(plan))?;
        anyhow::ensure!(
            candidate.indices == self.all_indices
                && candidate.vertices.len() * size_of::<Vertex>()
                    == self.vertex_buffer.size() as usize
                && candidate.parts.len() == self.parts.len()
                && candidate.skeleton.bones.iter().map(|b| &b.name).eq(self
                    .skeleton
                    .bones
                    .iter()
                    .map(|b| &b.name)),
            "当前网格或骨架已变化，请重新加载模型"
        );
        let old = Plan::read(path, false)?;
        let mut ranges = Vec::new();
        for (i, part) in candidate.parts.iter().enumerate() {
            let class = &candidate.classifications[i];
            let k = key(class);
            if !plan.selected.contains_key(&k)
                && !old.as_ref().is_some_and(|p| p.selected.contains_key(&k))
            {
                continue;
            }
            let current = &self.parts[i];
            anyhow::ensure!(
                eligible(class.kind)
                    && eligible(self.classifications[i].kind)
                    && !part.is_body
                    && !current.is_body
                    && k == key(&self.classifications[i])
                    && part.source_node == current.source_node
                    && part.vertex_start == current.vertex_start
                    && part.vertex_count == current.vertex_count
                    && part.vertex_start + part.vertex_count <= candidate.vertices.len(),
                "部件已变化，请重新核对 {}",
                part.node
            );
            ranges.push(part.vertex_start..part.vertex_start + part.vertex_count);
        }
        // Auto selection changes the shared voxel proxy. Preserve manually painted
        // rows, and refresh untouched body slots together with the selected parts.
        let skin = full_skin::PreviewSkin::new(
            &self.device,
            &candidate.parts,
            &candidate.vertices,
            std::mem::take(&mut candidate.full_skin),
        )?;
        let mut slots = skin.baseline.clone();
        anyhow::ensure!(
            slots.len() == self.body_slots.len()
                && candidate
                    .parts
                    .iter()
                    .zip(&self.parts)
                    .all(|(a, b)| a.is_body == b.is_body
                        && a.vertex_start == b.vertex_start
                        && a.vertex_count == b.vertex_count),
            "主体范围变化，请重新加载模型"
        );
        let mut body = 0;
        for p in candidate.parts.iter().filter(|p| p.is_body) {
            let range = p.vertex_start..p.vertex_start + p.vertex_count;
            for gpu in range.clone() {
                if self.body_slots[body] != self.full_skin.baseline[body] {
                    slots[body] = self.body_slots[body];
                    (
                        candidate.vertices[gpu].joints,
                        candidate.vertices[gpu].weights,
                    ) = slots[body];
                    skin.sync(&self.queue, body, gpu, slots[body]);
                }
                body += 1;
            }
            ranges.push(range);
        }
        let mut sculpt = self
            .sculpt
            .as_ref()
            .map(|s| s.lock())
            .transpose()
            .map_err(|_| anyhow::anyhow!("雕刻编辑状态不可用"))?;
        plan.save(path, false)?;
        if let Some(s) = sculpt.as_mut() {
            s.refresh_binding(&candidate.vertices);
        }
        drop(sculpt);
        self.body_slots = slots;
        self.weights = candidate.weights;
        self.install_skin(skin);
        self.cached_weight_heat = None;
        for i in ranges.into_iter().flatten() {
            let start = offset_of!(Vertex, joints);
            let end = offset_of!(Vertex, weights) + size_of::<[f32; 4]>();
            self.queue.write_buffer(
                &self.vertex_buffer,
                (i * size_of::<Vertex>() + start) as u64,
                &bytemuck::bytes_of(&candidate.vertices[i])[start..end],
            );
        }
        Ok("身体部件绑定已应用".into())
    }

    /// Rebuild the body skeleton + skin weights in place after a saved marker
    /// edit. Re-reads the GLB (which restores `<stem>.body-landmarks.json`) and
    /// re-uploads only the buffers that depend on the skeleton/weights; GPU
    /// devices, pipelines, surface and morph data stay untouched.
    pub fn reload_body(&mut self, model_path: &std::path::Path) -> anyhow::Result<String> {
        self.reload_binding(model_path, false)
    }

    pub(crate) fn reload_binding(
        &mut self,
        model_path: &std::path::Path,
        force: bool,
    ) -> anyhow::Result<String> {
        let mut loaded = crate::loader::rebuild_body_binding(model_path)?;
        let summary = if force {
            model_core::arp::runtime::recalculate(model_path, &mut loaded)
        } else {
            model_core::arp::runtime::attach_runtime_rig(model_path, &mut loaded)
        }
        .map_err(|error| anyhow::anyhow!("ARP 身体骨架重算失败：{error:#}"))?;
        // New hand chains can add fifteen bones per side.
        anyhow::ensure!(
            loaded.vertices.len() * std::mem::size_of::<Vertex>() as usize
                == self.vertex_buffer.size() as usize,
            "重算后的顶点数与当前网格不一致"
        );
        anyhow::ensure!(
            loaded.indices == self.all_indices,
            "重算后的索引与当前网格不一致"
        );
        let full_skin = full_skin::PreviewSkin::new(
            &self.device,
            &loaded.parts,
            &loaded.vertices,
            std::mem::take(&mut loaded.full_skin),
        )?;
        let sources = resources::bone_octa_sources(&loaded.skeleton);
        anyhow::ensure!(
            sources.len() <= RUNTIME_JOINT_CAPACITY,
            "骨架叠加层超过容量"
        );
        if let Some(sculpt) = &self.sculpt {
            sculpt
                .lock()
                .map_err(|_| anyhow::anyhow!("雕刻编辑状态不可用"))?
                .refresh_binding(&loaded.vertices);
        }
        self.replace_bone_octa_sources(&sources);
        // Topology is unchanged, so both the triangle pass and morph group can
        // keep their bindings. Body classification and final influences can change.
        self.install_skin(full_skin);
        self.body_slots = crate::service::inspection::body_slots(&loaded.parts, &loaded.vertices);
        self.queue.write_buffer(
            &self.vertex_buffer,
            0,
            bytemuck::cast_slice(&loaded.vertices),
        );
        self.region_bits = skin_view::region_bits(&loaded.display_regions);
        let mut words =
            skin_view::heat_words(&loaded.parts, loaded.vertices.len(), &self.region_bits);
        words[2..4].copy_from_slice(&self.region_masks);
        self.queue
            .write_buffer(&self.weight_heat_buffer, 0, bytemuck::cast_slice(&words));
        self.cached_weight_heat = None;
        // 部件指定会改变支点及参与烘焙的网格，即使顶点和索引完全不变。
        if loaded.part_signature != self.part_signature
            || loaded
                .classifications
                .iter()
                .map(|c| c.kind)
                .ne(self.classifications.iter().map(|c| c.kind))
        {
            (self.face_snap, self.preview_geometry) = super::expression_mesh::capture(&loaded);
            self.face_locators =
                std::sync::Arc::new(model_core::loader::mouth::build_faceit_locators(&loaded));
            self.expression_gpu = None;
            self.annotation_overlay.clear_face_preview();
        }
        self.rig_bind = RigBind::build(&loaded.skeleton);
        self.rig_bind.foot_rolls = summary.foot_rolls;
        self.skeleton = loaded.skeleton;
        self.body_mesh = loaded.body_mesh;
        self.weights = loaded.weights;
        self.landmarks = loaded.landmarks;
        self.hands = loaded.hands;
        self.parts = loaded.parts;
        self.classifications = loaded.classifications;
        self.part_signature = loaded.part_signature;
        self.center = loaded.center;
        self.radius = loaded.radius;
        // Drop every cached GPU upload so the next frame rewrites joints,
        // overlay params and annotation instances from the new skeleton.
        self.cached_pose = None;
        self.cached_camera = None;
        self.cached_selected_bone = None;
        self.cached_hidden_bones = None;
        self.cached_annotation = None;
        self.cached_controller_overlay = None;
        self.hidden_bone_mask = [0; 2];
        Ok(format!(
            "身体骨架/权重已重算（{} 骨）",
            self.skeleton.bones.len()
        ))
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

    pub(super) fn sample_point(
        set: AnnotationSet,
        index: usize,
        name: &str,
        position: Vec3,
    ) -> AnnotationPoint {
        AnnotationPoint {
            set,
            key: if set == AnnotationSet::Body {
                body_key(name)
            } else {
                format!("face:{index}")
            },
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
            state.points.push(sample_point(
                AnnotationSet::Body,
                state.points.len(),
                name,
                Vec3::ZERO,
            ));
        }
        assert!(state.visible_for(&state.points[0]));
        assert!(state.visible_for(&state.points[1]));
        for chain in model_core::annotation::FINGER_CHAINS {
            for name in &chain[1..] {
                let i = state.points.len();
                state.points.push(sample_point(
                    AnnotationSet::Body,
                    i,
                    name,
                    Vec3::X * i as f32 * 0.01,
                ));
            }
        }
        assert!(!state.visible_for(&state.points[0]));
        assert!(!state.visible_for(&state.points[1]));
        assert!(state.points[2..].iter().all(|p| state.visible_for(p)));
        state.show_body = false;
        assert!(!state.visible_for(&state.points[2]) && state.visible_for(&state.points[4]));
        state.show_body = true;
        state.show_fingers = false;
        assert!(state.visible_for(&state.points[2]) && !state.visible_for(&state.points[4]));
        state.show_fingers = true;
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
        let camera = CameraState {
            orthographic: false,
            yaw: 0.0,
            pitch: 0.12,
            zoom: 0.7,
            pan_x: 0.0,
            pan_y: 0.0,
        };
        let vp = compute_view_projection_aspect(camera, Vec3::ZERO, 1.0, 1.0);
        let mut state = AnnotationOverlayState::default();
        state
            .points
            .push(sample_point(AnnotationSet::Body, 0, "pelvis", Vec3::ZERO));
        assert!(build_annotation_instances(&state, vp).is_empty());
        state.visible = true;
        let instances = build_annotation_instances(&state, vp);
        assert!(instances.len() >= 3, "body marker emits halo + disc + core");
        state.show_body = false;
        assert!(build_annotation_instances(&state, vp).is_empty());
        state.show_face = true;
        for (i, x) in [(24, -0.1), (25, 0.1)] {
            state.points.push(sample_point(
                AnnotationSet::Face,
                i,
                "jaw_hinge",
                Vec3::X * x,
            ));
        }
        let before = build_annotation_instances(&state, vp).len();
        state.locators.push(sample_point(
            AnnotationSet::Face,
            102,
            "jaw_axis",
            Vec3::ZERO,
        ));
        assert!(build_annotation_instances(&state, vp).len() >= before + 3);
        state.show_face = false;
        assert!(build_annotation_instances(&state, vp).is_empty());
    }

    #[test]
    fn locator_flash_adds_one_white_ring_that_breathes_up_to_twice() {
        let camera = CameraState {
            orthographic: false,
            yaw: 0.0,
            pitch: 0.12,
            zoom: 0.7,
            pan_x: 0.0,
            pan_y: 0.0,
        };
        let vp = compute_view_projection_aspect(camera, Vec3::ZERO, 1.0, 1.0);
        let mut state = AnnotationOverlayState {
            visible: true,
            ..Default::default()
        };
        state
            .points
            .push(sample_point(AnnotationSet::Body, 0, "pelvis", Vec3::ZERO));
        let rings = |instances: &[OverlayInstance]| -> Vec<OverlayInstance> {
            instances
                .iter()
                .copied()
                .filter(|i| (i.meta[2] - 2.0).abs() < 1e-6)
                .collect()
        };
        assert!(rings(&build_annotation_instances(&state, vp)).is_empty());

        state.flash = Some(AnnotationFlash::new("body:pelvis", 0.0));
        let rest = rings(&build_annotation_instances(&state, vp));
        assert_eq!(rest.len(), 1, "one locator ring per flashing marker");
        let base = marker_radius(&state.points[0]) * FLASH_RING_BASE;
        assert!((rest[0].meta[1] - base).abs() < 1e-4);
        assert_eq!(
            rest[0].color[..3],
            [1.0, 1.0, 1.0],
            "bright white, never a warning colour"
        );

        state.flash = Some(AnnotationFlash::new("body:pelvis", 1.0));
        let peak = rings(&build_annotation_instances(&state, vp));
        assert!(
            (peak[0].meta[1] - base * 2.0).abs() < 1e-4,
            "ring grows to twice its rest size"
        );
        assert!(
            peak[0].color[3] > rest[0].color[3],
            "peak is brighter than rest"
        );
        assert!(
            peak[0].meta[3] > 0.0 && peak[0].meta[3] < 1.0,
            "hollow, so the marker stays visible"
        );

        state.flash = Some(AnnotationFlash::new("body:missing", 1.0));
        assert!(rings(&build_annotation_instances(&state, vp)).is_empty());
    }

    #[test]
    fn flash_pulse_breathes_four_times_in_two_seconds() {
        use std::time::Duration;
        assert_eq!(annotation_flash_pulse(Duration::ZERO), Some(0.0));
        let period = ANNOTATION_FLASH_DURATION / ANNOTATION_FLASH_PULSES;
        let peak = annotation_flash_pulse(period / 2).unwrap();
        assert!(
            (peak - 1.0).abs() < 1e-4,
            "each breath peaks at the half period"
        );
        // Sample well inside the two seconds so every lookup still has a pulse.
        let peaks = (0..1990)
            .filter(|ms| {
                let before = annotation_flash_pulse(Duration::from_millis(*ms)).unwrap();
                let after = annotation_flash_pulse(Duration::from_millis(ms + 1)).unwrap();
                before < after
                    && annotation_flash_pulse(Duration::from_millis(ms + 2)).unwrap() < after
            })
            .count();
        assert_eq!(peaks, ANNOTATION_FLASH_PULSES as usize);
        assert!(annotation_flash_pulse(ANNOTATION_FLASH_DURATION).is_none());
        assert!(
            annotation_flash_pulse(ANNOTATION_FLASH_DURATION + Duration::from_millis(1)).is_none()
        );
    }
}
