//! WGPU backend: device, pipeline, buffers, texture array and the readback
//! render pass. Consumes a loaded GLB and produces 8-bit frames: RGBA for the
//! headless snapshots (`render_raw`) and BGRA for the interactive viewport
//! (`render_interactive`, whose FXAA pass swizzles for GPUI's RenderImage).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Instant;

use anyhow::{Context as _, Result};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

use crate::camera::{CameraState, ShadingMode, compute_view, compute_view_projection_aspect};
use crate::config::{BoneName, HEIGHT, JOINT_COUNT, WIDTH};
use crate::gizmo::ViewGizmoState;
use crate::landmarks::LandmarkCandidate;
#[cfg(test)]
use crate::loader::load_glb;
use crate::loader::{Component, LoadedCharacter, MeshPart, NO_TEXTURE_LAYER, Vertex};
#[cfg(test)]
use crate::pose::compute_joint_matrices;
use crate::pose::{PoseOverlayState, PoseState, RigBind};
use crate::skeleton::DraftSkeleton;
use crate::skinning::{BodyMesh, SkinWeights};
use model_core::face::morph::{MORPH_WEIGHT_SLOTS, MorphRuntime, MorphState};
use model_core::face::parts::PartClassification;

/// One raw frame straight out of the GPU: colour bytes, depth samples and
/// the exact camera matrix that produced them, so a consumer can back-project
/// screen pixels into the same 3D space the mesh lives in. Used by headless
/// face snapshots; the interactive path uses `InteractiveFrame`.
pub struct RawFrame {
    pub color: Vec<u8>,
    pub depth: Vec<f32>,
    pub view_projection: Mat4,
}

/// Interactive frame: colour (already BGRA for GPUI) is always needed for
/// display in the readback path; component picking never travels as a full
/// mask, only as the ids sampled at the requested pixels.
pub struct InteractiveFrame {
    pub color: Vec<u8>,
    /// Component ids sampled at the pixels the UI asked for, in request
    /// order. `None` when this frame carried no pick request.
    pub pick_ids: Option<Vec<u32>>,
    pub elapsed_ms: f32,
}

/// A component-id answer for one pick request, tagged with the sequence of
/// the request it belongs to so the UI can drop stale answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickAnswer {
    pub sequence: u64,
    pub part_ids: Vec<u32>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FxaaParams {
    data: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct OutlineParams {
    data: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct OverlayParams {
    /// xy = framebuffer size, z = display aspect (panel width / height).
    ///
    /// The UI stretches the square framebuffer to the panel; the aspect makes
    /// the overlay shader keep line/dot radii round on screen instead of
    /// stretching them with the picture.
    viewport: [f32; 4],
}

/// One instanced quad for a bone segment (shape 0) or landmark dot (shape 1).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct OverlayInstance {
    p0: [f32; 2],
    p1: [f32; 2],
    color: [f32; 4],
    occluded_color: [f32; 4],
    /// x = NDC depth, y = radius in pixels, z = shape (0 line / 1 dot /
    /// 2 ring), w = ring inner edge as a fraction of the radius.
    meta: [f32; 4],
}

/// Static source row for the GPU projection pass: SHA-space endpoints and
/// pre-baked colours. Uploaded once at construction; the pose/camera arrive
/// through the existing uniform buffers every frame.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct OverlaySource {
    p0: [f32; 4],
    p1: [f32; 4],
    color: [f32; 4],
    dim: [f32; 4],
    selected_color: [f32; 4],
    selected_dim: [f32; 4],
    /// x = joint index, y = kind (0 line / 1 bone dot / 2 landmark dot),
    /// z = reference radius in pixels, w = 1 when selection applies.
    meta: [f32; 4],
}

/// Cache key for the CPU-built controller instance buffer: rebuilt only when
/// the pose, camera, aspect or overlay state actually changed.
#[derive(Clone, PartialEq)]
struct ControllerOverlayKey {
    pose: PoseState,
    camera: CameraState,
    aspect: f32,
    overlay: PoseOverlayState,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct OverlayComputeParams {
    /// selected bone index; u32::MAX means no selection.
    selected: u32,
    count: u32,
    pad: [u32; 2],
    /// xy = target size, z = radius scale (width / WIDTH).
    viewport: [f32; 4],
}

/// Upper bound for one frame: 30 bones + 30 head dots + landmark candidates.
const MAX_OVERLAY_INSTANCES: u64 = 192;

/// How many framebuffer pixels one pick request may sample. Hover and click
/// each need one; the extra slots keep the path general without growing the
/// readback past a single cache line.
pub const MAX_PICK_POINTS: usize = 4;

/// Bytes written by the pick compute pass: one `u32` per query point.
const PICK_RESULT_BYTES: u64 = MAX_PICK_POINTS as u64 * 4;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PickParams {
    /// xy = framebuffer pixel, z = 1 when the point is valid.
    points: [[u32; 4]; MAX_PICK_POINTS],
}

fn mip_level_count(size: u32) -> u32 {
    size.trailing_zeros() + 1
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    view_projection: [[f32; 4]; 4],
    // x = ShadingMode discriminant; y/z/w reserved for future light tweaks.
    // Kept as a vec4 so the uniform stays 16-byte aligned for WGSL.
    shading_mode: [f32; 4],
    /// World-to-view matrix. The studio light rig is defined relative to the
    /// viewer, so the fragment stage needs the view basis on its own.
    view: [[f32; 4]; 4],
}

/// Joint-matrix palette uploaded every frame: 26 SHA-space matrices.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct JointsUniform {
    matrices: [[[f32; 4]; 4]; JOINT_COUNT],
}

/// Per-shape morph weights, uploaded only when they change.
///
/// 16 x vec4 = 64 slots, matching `MORPH_WEIGHT_SLOTS`; the shader indexes it
/// as a flat array so an entry's `w` component can address a shape directly.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MorphWeightsUniform {
    weights: [[f32; 4]; MORPH_WEIGHT_SLOTS / 4],
}

/// Interactive skin inspection, group(3) binding 3.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WeightHeatUniform {
    selected: u32,
    mode: u32,
}

pub struct GpuRenderer {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    camera_buffer: wgpu::Buffer,
    camera_group: wgpu::BindGroup,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    /// Headless path: one pass writes colour + part id at sample count 1.
    pipeline: wgpu::RenderPipeline,
    /// Interactive path: 4x colour resolve and single-sample part mask.
    pipeline_msaa: wgpu::RenderPipeline,
    pipeline_part: wgpu::RenderPipeline,
    /// Final single-sample target read back for display. The mesh/overlay/
    /// outline passes render into `scene`; FXAA resolves into `output`.
    output: wgpu::Texture,
    scene: wgpu::Texture,
    depth: wgpu::Texture,
    /// P3 MSAA: mesh colour is rendered at 4x into `scene_msaa` / `depth_msaa`
    /// and resolved into `scene`. The integer part mask stays single-sample in
    /// its own pass, so picking and outlines keep exact per-pixel ids.
    scene_msaa: wgpu::Texture,
    depth_msaa: wgpu::Texture,
    /// R32Uint attachment holding the component id of each fragment. Written
    /// by the single-sample companion pass in the interactive path.
    part_texture: wgpu::Texture,
    readback: wgpu::Buffer,
    depth_readback: wgpu::Buffer,
    row_bytes: u32,
    /// GPU point pick: samples `part_texture` at a few pixels and returns one
    /// component id each, so hover/click never read the whole mask back.
    pick_pipeline: wgpu::ComputePipeline,
    pick_group: wgpu::BindGroup,
    pick_params_buffer: wgpu::Buffer,
    pick_result_buffer: wgpu::Buffer,
    pick_readback: wgpu::Buffer,
    pub(crate) center: Vec3,
    pub(crate) radius: f32,
    /// Head-shell mesh in scene space for face-landmark surface snapping.
    pub(crate) face_snap: Option<std::sync::Arc<crate::service::FaceSnapMesh>>,
    pub(crate) landmarks: Vec<LandmarkCandidate>,
    pub(crate) skeleton: Arc<DraftSkeleton>,
    pub(crate) body_mesh: Arc<BodyMesh>,
    pub(crate) region_bits: Vec<u32>,
    pub(crate) region_masks: [u32; 2],
    pub(crate) weights: Arc<SkinWeights>,
    /// Final GPU influences in body vertex order, including eyelid overrides.
    pub(crate) body_slots: Vec<([u32; 4], [f32; 4])>,
    /// Bind data (B/L matrices) for joint evaluation.
    rig_bind: RigBind,
    joints_buffer: wgpu::Buffer,
    joints_group: wgpu::BindGroup,
    /// Kept alive: the texture view/sampler are referenced by `texture_group`,
    /// but the owning texture must outlive the bind group.
    _texture_array: wgpu::Texture,
    light: illumination::DeferredLight,
    streaming: progressive::Stream,
    texture_group: wgpu::BindGroup,
    /// Layout of the base-colour texture group. Kept so a model swap can
    /// rebuild the group on the same device (see backend/reload.rs).
    texture_layout: wgpu::BindGroupLayout,
    /// GPU mip-chain generator for the base-colour array. A swapped model
    /// gets its own chain, so the generator has to outlive one model.
    mip_chain: resources::MipChain,
    /// P2-5 S5: ARKit BlendShape CSR table (static) + per-shape weights
    /// (re-uploaded only when they change). `morph_runtime` is `None` when the
    /// model has no morph sidecar; the buffers still exist and stay all-zero
    /// so the shader needs no optional binding.
    pub(crate) morph_runtime: Option<MorphRuntime>,
    morph_layout: wgpu::BindGroupLayout,
    pub(crate) sculpt: Option<Arc<std::sync::Mutex<sculpt::StudioSculpt>>>,
    pub(crate) sculpt_active: bool,
    blink_marks: Vec<(Vec3, Vec3, usize)>,
    morph_state: MorphState,
    /// Kept alive: referenced only by `morph_group`.
    _morph_offsets_buffer: wgpu::Buffer,
    _morph_entries_buffer: wgpu::Buffer,
    morph_weights_buffer: wgpu::Buffer,
    morph_group: wgpu::BindGroup,
    cached_morph: Option<MorphState>,
    /// Weight-heat overlay header and per-vertex body bitset,
    /// bound as group(3) binding 3 inside `morph_group`.
    weight_heat_buffer: wgpu::Buffer,
    skin: skin_view::SkinView,
    cached_weight_heat: Option<(u32, u32)>,
    // GPU post chain: FXAA resolve, component outline, data overlays.
    fxaa_pipeline: wgpu::RenderPipeline,
    // Stage-C swapchain variants: same FXAA, but without the BGRA swizzle
    // used by the GPUI readback path. Selected by `prepare_surface_format`.
    surface_fxaa_rgba_pipeline: wgpu::RenderPipeline,
    surface_fxaa_bgra_pipeline: wgpu::RenderPipeline,
    active_surface_format: Option<wgpu::TextureFormat>,
    fxaa_group: wgpu::BindGroup,
    /// Optional post-FXAA 2D text line.
    overlay_text: Option<String>,
    text_layer: Option<text::OverlayTextLayer>,
    /// Per-frame corner view-gizmo state (drawn after FXAA, transparent corner).
    view_gizmo: ViewGizmoState,
    gizmo_layer: Option<gizmo_overlay::GizmoOverlayLayer>,
    /// Physical pixel size of the current swapchain target (surface path).
    surface_pixel_size: (u32, u32),
    outline_pipeline: wgpu::RenderPipeline,
    outline_group: wgpu::BindGroup,
    outline_buffer: wgpu::Buffer,
    overlay_pipeline: wgpu::RenderPipeline,
    overlay_params_buffer: wgpu::Buffer,
    overlay_params_group: wgpu::BindGroup,
    overlay_depth_group: wgpu::BindGroup,
    overlay_buffer: wgpu::Buffer,
    /// Screen-space view gizmo (six axes × line+dot). Written on camera change
    /// and drawn in the same overlay pass, after the skeleton instances. It is
    /// separate from `overlay_buffer` so it never collides with the compute
    /// projection or its regression readback.
    gizmo_buffer: wgpu::Buffer,
    /// Pose-mode controller overlay (Blender-style rings / boxes / arcs). CPU
    /// assembled from the shared controller layout and drawn in the overlay
    /// pass after the skeleton instances.
    controller_buffer: wgpu::Buffer,
    controller_count: u32,
    /// 权重涂抹的笔刷光标（参考帧像素 x/y、半径、是否擦除）。变化即触发重绘，
    /// 圆圈实例复用 `gizmo_buffer`，在非雕刻分支的最后绘制。
    pub(crate) partition_lines:Option<Vec<OverlayInstance>>,
    pub(crate) brush_cursor: Option<crate::BrushCursor>,
    pose_overlay: PoseOverlayState,
    cached_controller_overlay: Option<ControllerOverlayKey>,
    /// Editable body/face annotation markers (CPU-assembled, depth-tested).
    annotation_buffer: wgpu::Buffer,
    annotation_count: u32,
    pub(crate) preview_geometry: Option<std::sync::Arc<model_core::loader::expression_preview::PreviewGeometry>>,
    expression_gpu: Option<expression_mesh::PreviewGpu>,
    pub(crate) face_locators: std::sync::Arc<model_core::face::rig_fit::LocatorInputs>,
    annotation_overlay: AnnotationOverlayState,
    cached_annotation: Option<annotations::AnnotationOverlayKey>,
    /// P2: static source table + compute pass that projects endpoints into
    /// `overlay_buffer`. The vertex shader reads the GPU-written instances
    /// directly; no CPU-side projection or per-frame instance upload remains.
    /// Kept alive for the source bind group; projection now reads it on GPU.
    _overlay_source_buffer: wgpu::Buffer,
    /// Layout of the overlay-source group, kept for the same reason as
    /// `texture_layout`.
    overlay_source_layout: wgpu::BindGroupLayout,
    overlay_compute_pipeline: wgpu::ComputePipeline,
    overlay_compute_group: wgpu::BindGroup,
    overlay_compute_params_buffer: wgpu::Buffer,
    overlay_compute_params_group: wgpu::BindGroup,
    /// Fixed number of baked source entries: two per bone plus one per
    /// landmark. Invalid projections collapse to degenerate quads on the GPU.
    overlay_instance_count: u32,
    /// P1 frame caches: nothing is recomputed or re-uploaded unless the pose,
    /// camera or selection actually changed since the previous frame.
    cached_pose: Option<PoseState>,
    cached_camera: Option<CameraState>,
    cached_shading: Option<ShadingMode>,
    cached_selected_bone: Option<Option<usize>>,
    cached_selected_part: Option<Option<u32>>,
    /// Bone-visibility bitmask (low/high 32 bones), mirrored into the overlay
    /// compute params. A set bit hides that bone's overlay segment + dot.
    hidden_bone_mask: [u32; 2],
    cached_hidden_bones: Option<HashSet<String>>,
    pub adapter_name: String,
    /// Kept so a wgpu surface can be created on this same instance/adapter/device
    /// trio for the stage-C child window (a surface must share the device).
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    /// Every index of the file, kept so the draw set can be filtered without
    /// re-uploading vertices.
    all_indices: Vec<u32>,
    /// Inventory of the primitives in the file.
    parts: Vec<MeshPart>,
    /// Named components indexed by component id (index 0 = background).
    components: Vec<Component>,
    /// P2-0 部件分类结果（含人工确认），发布给 UI 做部件确认入口。
    pub(crate) classifications: Vec<PartClassification>,
    /// 部件几何签名：UI 写 `<stem>.part-classification.json` 时必须带上，
    /// 部件变了旧的人工确认就整份作废。
    pub(crate) part_signature: String,
    /// 当前加载的文件；sidecar 只能写在它旁边。
    pub(crate) model_path: PathBuf,
    /// Framebuffer size of this renderer.
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Aspect ratio of the displayed panel. The framebuffer stays square;
    /// projection and screen-space overlays use this so a wide panel shows a
    /// wider field of view with the picture stretched to fill it, instead of
    /// letterboxing or squeezing the model.
    aspect: f32,
}

impl GpuRenderer {
    pub async fn new(model_path: &Path) -> Result<Self> {
        Self::new_with_size(model_path, WIDTH, HEIGHT).await
    }

    /// Set the panel aspect used by projection and screen-space overlays.
    ///
    /// The framebuffer itself stays at `WIDTH × HEIGHT`; the UI stretches it
    /// to the panel, so the camera must branch on the same aspect to keep the
    /// model's proportions. Rewriting the overlay uniform and clearing the
    /// camera/gizmo cache also refreshes the projection for the next frame.
    pub fn set_viewport_aspect(&mut self, aspect: f32) {
        if !aspect.is_finite() || aspect <= 0.0 || (self.aspect - aspect).abs() < 1e-4 {
            return;
        }
        self.aspect = aspect;
        let params = OverlayParams {
            viewport: [self.width as f32, self.height as f32, aspect, 0.0],
        };
        self.queue
            .write_buffer(&self.overlay_params_buffer, 0, bytemuck::bytes_of(&params));
        // Forces the projection uniform, gizmo instances and overlay compute
        // params to be rebuilt with the new aspect on the next frame.
        self.cached_camera = None;
        self.cached_selected_bone = None;
    }

    /// Publish the pose-mode controller overlay state (active flag, visible
    /// controller group, selection/hover, face values). Cheap state write: the
    /// instance buffer is rebuilt lazily inside `render_interactive` when the
    /// pose, camera, aspect or this state changed.
    pub fn set_pose_overlay(&mut self, overlay: PoseOverlayState) {
        if self.pose_overlay != overlay {
            self.pose_overlay = overlay;
        }
    }

    /// Hide/show skeleton overlay bones by name. Names not in the skeleton are
    /// ignored; the resulting bitmask is uploaded on the next frame's compute
    /// dispatch, so this stays a cheap state write.
    pub fn set_hidden_bones(&mut self, hidden: &HashSet<String>) {
        if self.cached_hidden_bones.as_ref() == Some(hidden) {
            return;
        }
        let mut mask = [0u32; 2];
        for (index, bone) in self.skeleton.bones.iter().enumerate() {
            if hidden.contains(&bone.name) {
                if index < 32 {
                    mask[0] |= 1 << index;
                } else if index < 60 {
                    mask[1] |= 1 << (index - 32);
                }
            }
        }
        self.hidden_bone_mask = mask;
        self.cached_hidden_bones = Some(hidden.clone());
        // Force the overlay compute params (which carry the mask) to re-upload.
        self.cached_selected_bone = None;
    }

    /// Handles a GUI-hosted surface can use without moving the renderer off
    /// its render thread. Surface creation/configuration stays on the thread
    /// that owns the HWND; only the acquired `SurfaceTexture` crosses over.
    /// Set or clear the post-FXAA 2D text overlay line. The line is drawn
    /// with a translucent rounded panel after FXAA so glyph edges stay crisp.
    pub fn set_overlay_text(&mut self, text: Option<&str>) {
        self.overlay_text = text
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned);
    }

    /// Current post-FXAA 2D overlay text line, if any.
    pub fn overlay_text(&self) -> Option<&str> {
        self.overlay_text.as_deref()
    }

    /// Publish the corner view-gizmo state used by the next frame.
    pub fn set_view_gizmo(&mut self, state: ViewGizmoState) {
        self.view_gizmo = state;
    }

    /// Current corner view-gizmo state.
    pub fn view_gizmo(&self) -> ViewGizmoState {
        self.view_gizmo
    }

    /// Physical pixel size of the current swapchain target. The native surface
    /// path rasterizes the 2D overlay at this size; the offscreen reference
    /// path ignores it.
    pub fn set_surface_pixel_size(&mut self, width: u32, height: u32) {
        self.surface_pixel_size = (width.max(1), height.max(1));
    }

    pub fn context(&self) -> GpuContext {
        GpuContext {
            instance: self.instance.clone(),
            adapter: self.adapter.clone(),
            device: self.device.clone(),
        }
    }
}

mod annotations;
mod material;
mod expression_mesh;
mod controllers;
mod draw;
mod gizmo_overlay;
mod gizmo_overlay_shapes;
mod init;
mod progressive;
mod raw;
mod reload;
mod resources;
pub mod sculpt;
mod partition_view;
mod skin_view;
mod text;
mod weight_brush;
pub(crate) use progressive::Model;
mod illumination;

/// Optional CPU wall time; GPU submission is not GPU completion.
struct LoadTick(Option<Instant>);

impl LoadTick {
    fn start() -> Self {
        Self(std::env::var_os("MBS_LOAD_PROFILE").map(|_| Instant::now()))
    }

    fn mark(&mut self, stage: &str) {
        if let Some(start) = &mut self.0 {
            println!("[load] {stage}: {} ms", start.elapsed().as_millis());
            *start = Instant::now();
        }
    }
}
mod surface;

pub use annotations::{
    ANNOTATION_FLASH_DURATION, ANNOTATION_FLASH_PULSES, AnnotationFlash, AnnotationOverlayState,
    annotation_flash_pulse,
};
pub use surface::{GpuContext, SurfaceHost};

#[cfg(test)]
mod tests {
    use super::*;

    /// Read back the GPU-written overlay instances for regression checks.
    fn read_overlay_instances(renderer: &GpuRenderer) -> Vec<OverlayInstance> {
        let size = std::mem::size_of::<OverlayInstance>() as u64 * MAX_OVERLAY_INSTANCES;
        let staging = renderer.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("test-overlay-instances-readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = renderer
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("test-overlay-readback-encoder"),
            });
        encoder.copy_buffer_to_buffer(&renderer.overlay_buffer, 0, &staging, 0, size);
        renderer.queue.submit([encoder.finish()]);
        let slice = staging.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        renderer
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll must succeed");
        rx.recv()
            .expect("overlay callback must arrive")
            .expect("overlay mapping must succeed");
        let mapped = slice
            .get_mapped_range()
            .expect("overlay range must be mapped");
        let instances = bytemuck::cast_slice::<u8, OverlayInstance>(&mapped[..]).to_vec();
        drop(mapped);
        staging.unmap();
        instances
    }

    /// P2/P3 regression gate: GPU projection must land exactly where the old
    /// CPU projection put it, selection colour must still reach the instance,
    /// and the interactive colour/depth attachments must really be 4x while
    /// the integer id mask stays single-sample.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn gpu_overlay_projection_matches_cpu_and_msaa_is_active() {
        let model_path = crate::runtime::model_path().expect("model asset must resolve");
        let mut renderer =
            pollster::block_on(GpuRenderer::new(&model_path)).expect("renderer must initialise");
        let camera = CameraState {
            orthographic: false,
            yaw: 0.0,
            pitch: 0.12,
            zoom: 0.70,
            pan_x: 0.0,
            pan_y: 0.0,
        };
        let pose = PoseState::rest(JOINT_COUNT);
        renderer
            .render_interactive(camera, &pose, None, None, None, None)
            .expect("interactive frame must render");

        assert_eq!(
            renderer.scene_msaa.sample_count(),
            4,
            "interactive colour must be real 4x MSAA"
        );
        assert_eq!(
            renderer.depth_msaa.sample_count(),
            4,
            "MSAA depth must share the 4x sample count"
        );
        assert_eq!(
            renderer.scene.sample_count(),
            1,
            "resolved scene stays single-sample for FXAA"
        );
        assert_eq!(
            renderer.part_texture.sample_count(),
            1,
            "integer part ids must not be multisampled"
        );

        let chest = renderer
            .skeleton
            .bones
            .iter()
            .position(|bone| bone.name == BoneName::Chest.as_str())
            .expect("the draft skeleton must contain the chest bone");
        let instances = read_overlay_instances(&renderer);
        let line = instances[chest * 2];
        assert_eq!(
            line.meta[2], 0.0,
            "the first baked entry per bone is the segment"
        );

        let view_projection = compute_view_projection_aspect(
            camera,
            renderer.center,
            renderer.radius,
            renderer.width as f32 / renderer.height as f32,
        );
        let joints = compute_joint_matrices(&renderer.rig_bind, &pose);
        let joint = joints[chest];
        let bone = &renderer.skeleton.bones[chest];
        let head = joint.transform_point3(bone.head);
        let tail = joint.transform_point3(bone.tail);
        let expected_head =
            crate::camera::project_to_ndc(Vec3::new(head.x, head.z, -head.y), view_projection)
                .expect("chest head must be on screen");
        let expected_tail =
            crate::camera::project_to_ndc(Vec3::new(tail.x, tail.z, -tail.y), view_projection)
                .expect("chest tail must be on screen");
        for (actual, expected, label) in [
            (line.p0, expected_head, "head"),
            (line.p1, expected_tail, "tail"),
        ] {
            assert!(
                (actual[0] - expected.0).abs() < 1e-4,
                "{label} x must match CPU projection"
            );
            assert!(
                (actual[1] - expected.1).abs() < 1e-4,
                "{label} y must match CPU projection"
            );
            assert!(
                (line.meta[0] - expected.2).abs() < 1e-4,
                "depth must match CPU projection"
            );
        }

        // Selecting the bone must recolour its GPU-written instances even
        // when nothing about the pose/camera changed.
        let plain = instances[chest * 2].color;
        renderer
            .render_interactive(camera, &pose, Some(chest), None, None, None)
            .expect("selection frame must render");
        let selected = read_overlay_instances(&renderer)[chest * 2].color;
        assert_ne!(
            plain, selected,
            "selection must reach the projected instance"
        );
    }

    /// GPU smoke test for the point-pick compute pass: every id it samples
    /// must equal what a full-mask readback holds at the same pixel. This is
    /// the regression gate that keeps hover/click selection identical to the
    /// pre-optimisation full-mask path.
    ///
    /// Needs a real adapter and a reachable model, so it is ignored by
    /// default; run it with
    /// `MODEL_BONES_STUDIO_ROOT=<workspace root> cargo test -- --ignored`
    /// (the test binary sits deeper than the app exe, so the executable-relative
    /// asset search does not reach `assets/` on its own).
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn point_pick_matches_full_mask_readback() {
        let model_path = std::env::var_os("VIEWPORT_PICK_FIXTURE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| crate::runtime::model_path().expect("model asset must resolve"));
        let mut renderer =
            pollster::block_on(GpuRenderer::new(&model_path)).expect("renderer must initialise");
        let camera = CameraState {
            orthographic: false,
            yaw: 0.0,
            pitch: 0.12,
            zoom: 0.70,
            pan_x: 0.0,
            pan_y: 0.0,
        };
        let pose = PoseState::rest(JOINT_COUNT);
        // Centre of the character, a background corner, and both edges.
        let points = [(640_u32, 640_u32), (4, 4), (1279, 1279), (640, 200)];
        let frame = renderer
            .render_interactive(camera, &pose, None, None, Some(&points), None)
            .expect("interactive frame must render");
        let picked = frame.pick_ids.expect("a pick request must be answered");
        assert_eq!(picked.len(), points.len(), "one id per requested point");

        // Reference: read the whole mask back the old way and compare.
        let buffer = renderer.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("test-part-mask-readback"),
            size: u64::from(renderer.row_bytes) * u64::from(renderer.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = renderer
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("test-mask-encoder"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &renderer.part_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(renderer.row_bytes),
                    rows_per_image: Some(renderer.height),
                },
            },
            wgpu::Extent3d {
                width: renderer.width,
                height: renderer.height,
                depth_or_array_layers: 1,
            },
        );
        renderer.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        renderer
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll must succeed");
        rx.recv()
            .expect("mask callback must arrive")
            .expect("mask mapping must succeed");
        let mapped = slice.get_mapped_range().expect("mask range must be mapped");
        for (index, (x, y)) in points.iter().enumerate() {
            let offset = *y as usize * renderer.row_bytes as usize + *x as usize * 4;
            let expected = u32::from_ne_bytes([
                mapped[offset],
                mapped[offset + 1],
                mapped[offset + 2],
                mapped[offset + 3],
            ]);
            assert_eq!(
                picked[index], expected,
                "point {index} ({x},{y}) must match the full mask"
            );
        }
    }

    /// GPU smoke test for the P1 frame caches: a frame where nothing changed
    /// must come out pixel-identical to a freshly computed one, and a camera,
    /// pose or selection change must still reach the picture.
    ///
    /// Ignored by default for the same reason as the pick test above.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn cached_frame_matches_fresh_frame_and_tracks_changes() {
        let model_path = crate::runtime::model_path().expect("model asset must resolve");
        let mut renderer =
            pollster::block_on(GpuRenderer::new(&model_path)).expect("renderer must initialise");
        let camera = CameraState {
            orthographic: false,
            yaw: 0.0,
            pitch: 0.12,
            zoom: 0.70,
            pan_x: 0.0,
            pan_y: 0.0,
        };
        let pose = PoseState::rest(JOINT_COUNT);

        let first = renderer
            .render_interactive(camera, &pose, None, None, None, None)
            .expect("first frame must render");
        let cached = renderer
            .render_interactive(camera, &pose, None, None, None, None)
            .expect("cached frame must render");
        assert!(
            !first.color.is_empty(),
            "the readback path must return colour bytes"
        );
        assert_eq!(
            first.color, cached.color,
            "an unchanged frame must be pixel-identical"
        );

        // Pick a bone that is actually on screen: the root segment projects
        // out of the framed view, so selecting it would not change a pixel.
        let chest = renderer
            .skeleton
            .bones
            .iter()
            .position(|bone| bone.name == BoneName::Chest.as_str())
            .expect("the draft skeleton must contain the chest bone");
        let selected = renderer
            .render_interactive(camera, &pose, Some(chest), None, None, None)
            .expect("selection frame must render");
        assert_ne!(
            first.color, selected.color,
            "a bone selection must recolour the overlay"
        );

        let mut posed = pose.clone();
        posed.add_axis_delta(chest, 0, 30.0);
        let reposed = renderer
            .render_interactive(camera, &posed, None, None, None, None)
            .expect("posed frame must render");
        assert_ne!(
            first.color, reposed.color,
            "a pose change must reach the picture"
        );

        let orbited = renderer
            .render_interactive(
                CameraState {
                    orthographic: false,
                    yaw: 0.6,
                    ..camera
                },
                &pose,
                None,
                None,
                None,
                None,
            )
            .expect("orbited frame must render");
        assert_ne!(
            first.color, orbited.color,
            "a camera change must reach the picture"
        );
    }

    /// A model swap must rebuild the model-dependent resources on the same
    /// device: the pipelines, the framebuffer and the native swapchain stay
    /// alive, and loading the same file again reproduces the same picture.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn reload_model_rebuilds_the_model_on_the_same_device() {
        let model_path = crate::runtime::model_path().expect("model asset must resolve");
        let mut renderer =
            pollster::block_on(GpuRenderer::new(&model_path)).expect("renderer must initialise");
        let camera = CameraState {
            orthographic: false,
            yaw: 0.0,
            pitch: 0.12,
            zoom: 0.70,
            pan_x: 0.0,
            pan_y: 0.0,
        };
        let pose = PoseState::rest(JOINT_COUNT);
        let first = renderer
            .render_interactive(camera, &pose, None, None, None, None)
            .expect("frame must render");
        let bones = renderer.skeleton.bones.len();
        let note = renderer
            .reload_model(&model_path)
            .expect("the same model must load again");
        assert!(
            note.contains("已加载"),
            "the reload must report what it loaded"
        );
        assert_eq!(
            renderer.skeleton.bones.len(),
            bones,
            "the rig of the same file must match"
        );
        let again = renderer
            .render_interactive(camera, &pose, None, None, None, None)
            .expect("frame must render");
        assert_eq!(
            first.color, again.color,
            "reloading the same file must reproduce the frame"
        );
    }

    /// A file that is not a binary GLB must be rejected with a message the
    /// user can act on, and the running model must survive the attempt.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn reload_model_rejects_a_file_without_a_binary_chunk() {
        let model_path = crate::runtime::model_path().expect("model asset must resolve");
        let mut renderer =
            pollster::block_on(GpuRenderer::new(&model_path)).expect("renderer must initialise");
        let bones = renderer.skeleton.bones.len();
        // A glTF container with a JSON chunk and no BIN chunk: the geometry
        // lives nowhere, so the loader has to refuse it.
        let broken = std::env::temp_dir().join("model-bones-no-binary-chunk.glb");
        let mut json = br#"{"asset":{"version":"2.0"}}"#.to_vec();
        while json.len() % 4 != 0 {
            json.push(b' ');
        }
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"glTF");
        bytes.extend_from_slice(&2u32.to_le_bytes());
        bytes.extend_from_slice(&((12 + 8 + json.len()) as u32).to_le_bytes());
        bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
        bytes.extend_from_slice(b"JSON");
        bytes.extend_from_slice(&json);
        std::fs::write(&broken, &bytes).expect("the probe file must be written");
        let error = renderer
            .reload_model(&broken)
            .expect_err("a file without a BIN chunk must be refused");
        assert!(
            error.to_string().contains("不是可加载的二进制 GLB"),
            "the error must explain the problem: {error:#}"
        );
        assert_eq!(
            renderer.skeleton.bones.len(),
            bones,
            "a refused reload must keep the current model"
        );
        std::fs::remove_file(&broken).ok();
    }
}
