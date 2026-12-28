//! Render thread: owns the WGPU backend off the UI thread, publishes immutable
//! rig data for bone picking and streams rendered frames over a channel.

use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
};

use glam::Vec3;
mod brush;
mod geometry;
pub(crate) mod inspection;
pub use brush::{
    BrushAnswer, BrushAnswerKind, BrushCursor, BrushRequest, BrushRequestKind, BrushStroke,
    WeightBrush,
};
pub use inspection::{BoneStats, SkinView, Slots, VertexSample};

use crate::backend::{
    AnnotationOverlayState, GpuContext, GpuRenderer, MAX_PICK_POINTS, PickAnswer,
};
use crate::camera::{CameraState, ShadingMode};
use crate::gizmo::ViewGizmoState;
use crate::loader::Component;
use crate::pipeline::{emit_report, evaluate_draft_rig, evaluate_skinning};
use crate::pose::{PoseOverlayState, PoseState, RigBind};
use crate::report::ArtifactReportSink;
use crate::skeleton::DraftSkeleton;
use model_core::face::parts::PartClassification;
use model_core::skinning::brush::BrushOutcome;

/// Point-pick request shared from the UI thread to the render thread.
///
/// The UI writes framebuffer pixels it wants sampled; the renderer answers
/// with the component id under each one. The mask itself never crosses the
/// GPU→CPU boundary, so a hover costs a 16-byte map instead of a ~6.5 MB
/// texture readback.
#[derive(Default)]
pub struct PickRequest {
    points: Vec<(u32, u32)>,
    sequence: u64,
    inspect: bool,
}

impl PickRequest {
    /// Ask for the component under one framebuffer pixel. The returned
    /// sequence is echoed back in [`PickAnswer`] so the UI can tell whether
    /// an answer belongs to the request it is waiting for.
    pub fn ask(&mut self, point: (u32, u32)) -> u64 {
        self.inspect = false;
        self.points.clear();
        self.points.push(point);
        self.sequence += 1;
        self.sequence
    }

    pub fn ask_vertex(&mut self, point: (u32, u32)) -> u64 {
        let seq = self.ask(point);
        self.inspect = true;
        seq
    }

    /// Take the pending request, if any. Returns `None` when nothing was
    /// asked for since the last call.
    pub fn take(&mut self) -> Option<PickRequestData> {
        if self.points.is_empty() {
            return None;
        }
        Some(PickRequestData {
            inspect: self.inspect,
            sequence: self.sequence,
            points: std::mem::take(&mut self.points),
        })
    }
}

/// One taken pick request: the pixels to sample and the sequence to echo.
pub struct PickRequestData {
    pub inspect: bool,
    pub sequence: u64,
    pub points: Vec<(u32, u32)>,
}

/// Head-shell triangle mesh in GLB scene space, used by the UI to snap dragged
/// facial landmarks back onto the skin surface.
#[derive(Clone)]
pub struct FaceSnapMesh {
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

/// Commands sent from the annotation/regeneration job to the render thread.
pub enum RenderCommand {
    PartitionView {
        // Scene vertex offset and changed heat words. None closes the preview.
        patch: Option<(usize,Vec<u32>)>,
        lines: Vec<PartitionLine>,
        depth: Option<mpsc::Sender<PartitionDepth>>,
    },
    ApplyPartition {
        path: std::path::PathBuf,
        record: model_core::loader::partition::Record,
        reply: mpsc::SyncSender<Result<String, String>>,
    },
    Regions {
        hidden: u32,
        flash: u32,
        colored: bool,
    },
    /// Rebuild body skeleton + skin weights from the on-disk sidecars.
    ReloadBody {
        reply: mpsc::SyncSender<Result<String, String>>,
    },
    /// Load another GLB into the running renderer.
    ///
    /// The device and the swapchain stay alive, so the viewport keeps
    /// drawing while the new file is loaded.
    LoadModel {
        path: std::path::PathBuf,
        reply: mpsc::SyncSender<Result<String, String>>,
    },
}

/// Rig data shared from the render thread to the UI thread for bone picking,
/// component labels and pose buttons.
pub struct SharedRig {
    pub preview_geometry: Option<Arc<model_core::loader::expression_preview::PreviewGeometry>>,
    pub face_locators: Arc<model_core::face::rig_fit::LocatorInputs>,
    /// Actual solver after automatic selection, refreshed on model reload.
    pub binding_label: &'static str,
    pub bone_stats: Vec<BoneStats>,
    pub triangle_view_available: bool,
    pub loading_textures: bool,
    pub loading_shapes: bool,
    pub load_error: Option<String>,
    pub sculpt: Option<Arc<Mutex<crate::backend::sculpt::StudioSculpt>>>,
    pub morph_owner: Option<u32>,
    pub skeleton: Arc<DraftSkeleton>,
    pub bind: RigBind,
    pub center: Vec3,
    pub radius: f32,
    /// Component inventory indexed by id (index 0 = background).
    pub components: Vec<Component>,
    /// Head shell for face-landmark surface snapping (scene space).
    pub face_snap: Option<Arc<FaceSnapMesh>>,
    pub body_surface: Arc<model_core::skinning::BodyMesh>,
    correction: std::sync::OnceLock<model_core::correction::Geometry>,
    /// P2-0 部件分类结果（含人工确认）：对象树的部件确认入口读它。
    pub part_classifications: Vec<PartClassification>,
    /// Source GLB node for each classification, in primitive order.
    pub part_nodes: Vec<usize>,
    pub available_regions: u32,
    pub partition_source: Arc<(Vec<bool>, Vec<u32>)>,

    /// 部件几何签名：写 sidecar 时带上，部件几何变了旧确认作废。
    pub part_signature: String,
    /// 渲染线程当前加载的文件；部件确认的 sidecar 写在它旁边。
    pub model_path: std::path::PathBuf,
    pub pivot: Option<Arc<model_core::face::morph::jaw_preview::Pivot>>,
}

impl SharedRig {
    /// One spatial index per published bind mesh. Never cache across a reload.
    pub fn correction_geometry(&self) -> &model_core::correction::Geometry {
        self.correction.get_or_init(|| {
            let body = &self.body_surface;
            let skin = (&body.positions[..], body.triangles.as_flattened());
            let Some(shell) = self.face_snap.as_ref() else {
                // A joined head and torso may not have a separate head component.
                return model_core::correction::Geometry::character(skin, skin);
            };
            let face: Vec<_> = shell
                .positions
                .iter()
                .map(|p| Vec3::new(p.x, -p.z, p.y))
                .collect();
            model_core::correction::Geometry::character(
                skin,
                (&face, shell.triangles.as_flattened()),
            )
        })
    }
}

/// Replaceable shared-rig slot so a body re-bind can publish a fresh skeleton /
/// weight set without restarting the render thread.
#[derive(Clone, Default)]
pub struct SharedRigHandle {
    inner: Arc<std::sync::RwLock<Option<Arc<SharedRig>>>>,
    inspection: Arc<inspection::Inspection>,
    legacy_jaw: Arc<std::sync::atomic::AtomicBool>,
    preview_available: Arc<std::sync::atomic::AtomicBool>,
}

impl SharedRigHandle {
    pub fn heat_jaw(&self) -> Option<bool> {
        use std::sync::atomic::Ordering::Relaxed;
        self.preview_available.load(Relaxed).then(|| !self.legacy_jaw.load(Relaxed))
    }

    pub fn toggle_heat_jaw(&self) {
        self.legacy_jaw.fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self) -> Option<Arc<SharedRig>> {
        self.inner.read().ok().and_then(|guard| guard.clone())
    }

    pub fn set(&self, rig: SharedRig) {
        if let Ok(mut guard) = self.inner.write() {
            if guard
                .as_ref()
                .is_none_or(|old| !Arc::ptr_eq(&old.body_surface, &rig.body_surface))
            {
                self.clear_vertex_sample();
            }
            *guard = Some(Arc::new(rig));
        }
    }
}

/// (BGRA bytes for GPUI, optional point-pick answer, frame ms, adapter name).
///
/// In stage-C surface mode `color` is empty: the renderer drew into the
/// swapchain and presented it, so only the on-demand pick answer and
/// timing/status travel back over this channel.
pub type FrameMessage = Result<(Vec<u8>, Option<PickAnswer>, f32, String), String>;

/// Cross-thread handoff for the GUI-owned wgpu surface.
///
/// The GUI thread keeps `SurfaceHost` (and therefore the HWND/Surface) and
/// sends each acquired `SurfaceTexture` here. The renderer thread publishes
/// its `GpuContext` once so the GUI can create/configure that surface.
pub struct SurfaceBridge {
    pub context_tx: SyncSender<GpuContext>,
    pub texture_rx: Receiver<wgpu::SurfaceTexture>,
}

/// Publish the rig of the loaded model to the UI (picking, pose buttons).
fn publish_rig(renderer: &GpuRenderer, shared_rig: &SharedRigHandle) {
    let partition_source = shared_rig
        .get()
        .filter(|old| Arc::ptr_eq(&old.body_surface, &renderer.body_mesh))
        .map(|old| old.partition_source.clone())
        .unwrap_or_else(|| {
            Arc::new((
                renderer.parts().iter().map(|p| p.is_body).collect(),
                renderer.region_bits.clone(),
            ))
        });
    let morph_owner = renderer.sculpt.as_ref().map(|s| s.lock().unwrap().owner());
    shared_rig.set(SharedRig {
        preview_geometry: renderer.preview_geometry.clone(),
        face_locators: renderer.face_locators.clone(),
        partition_source,

        binding_label: match renderer.weights.solver.as_str() {
            "original" => "保留原始绑定",
            "smplx-transfer" => "SMPL-X 模板迁移",
            _ => "自适应绑定",
        },
        triangle_view_available: renderer.supports_triangle_view(),
        bone_stats: inspection::statistics(&renderer.body_slots, renderer.skeleton.bones.len()),
        loading_textures: renderer.loading_textures(),
        loading_shapes: renderer.loading_shapes(),
        load_error: (!renderer.stream_errors().is_empty())
            .then(|| renderer.stream_errors().join("；")),
        sculpt: renderer.sculpt.clone(),
        morph_owner,
        skeleton: renderer.skeleton.clone(),
        bind: RigBind::build(&renderer.skeleton),
        center: renderer.center,
        radius: renderer.radius,
        components: renderer.components().to_vec(),
        face_snap: renderer.face_snap.clone(),
        body_surface: renderer.body_mesh.clone(),
        available_regions: renderer.region_bits.iter().fold(0, |mask, bit| mask | bit),
        correction: Default::default(),
        part_classifications: renderer.classifications.clone(),
        part_nodes: renderer.parts().iter().map(|p| p.source_node).collect(),
        part_signature: renderer.part_signature.clone(),
        model_path: renderer.model_path.clone(),
        pivot: renderer.sculpt.as_ref().and_then(|s| {
            let names = &renderer.morph_runtime.as_ref()?.names;
            s.lock().ok()?.jaw_preview.as_ref()?.pivot_for(names)
        }),
    });
}

/// Publish the annotation working copy of the model that is loaded.
///
/// Keeps the show/hide flags the user picked and replaces the point set with
/// the candidates of the current file: the body landmarks generated from the
/// mesh plus the FaceIt sidecar when the model has one.
fn publish_annotations(
    renderer: &GpuRenderer,
    model_path: &std::path::Path,
    annotation_overlay: &Arc<Mutex<AnnotationOverlayState>>,
) {
    let Ok(mut state) = annotation_overlay.lock() else {
        return;
    };
    let body = model_core::annotation::body_annotation_points(&renderer.landmarks);
    let revision = state.revision.wrapping_add(1);
    let (face, face_available, face_status) =
        match model_core::face::faceit::load_document(model_path) {
            Ok(Some(set)) => {
                let mut points = model_core::annotation::face_annotation_points(&set);
                let count = points.len();
                let status = match model_core::annotation::lip_sides::append(model_path, &mut points) {
                    Ok(()) if points.len() > count => format!("{count} 个面部地标 + 2 个下唇侧点"),
                    Ok(()) => format!("{count} 个面部地标已加载"),
                    Err(e) => format!("已加载 {count} 点，下唇侧点读取失败 {e:#}"),
                };
                (points, true, status)
            }
            Ok(None) => (
                Vec::new(),
                false,
                "未找到面部标注 sidecar（<模型名>_faceit_landmarks.json）".to_string(),
            ),
            Err(error) => (Vec::new(), false, format!("面部标注读取失败：{error:#}")),
        };
    let mut points = body;
    points.extend(face);
    let keep = (state.show_body, state.show_face, state.visible);
    let mut used = vec![false; renderer.weights.palette.len()];
    for w in renderer
        .weights
        .per_vertex
        .iter()
        .flatten()
        .filter(|w| w.weight > 0.0001)
    {
        if let Some(slot) = used.get_mut(w.bone as usize) {
            *slot = true;
        }
    }
    let mut finger_issues = [Vec::new(), Vec::new()];
    let mut weighted_fingers = [0; 2];
    for (name, head, tail) in model_core::skeleton::finger_bone_segments() {
        let side = usize::from(name.ends_with("_r"));
        let reason = match renderer.weights.palette.iter().position(|b| b == name) {
            Some(i) if used[i] => {
                weighted_fingers[side] += 1;
                continue;
            }
            Some(_) => "无有效权重顶点",
            None if renderer.skeleton.bone(name).is_none() => "骨架缺少该指骨",
            None => "未加入蒙皮骨骼表",
        };
        finger_issues[side].push((name, head, tail, reason));
    }
    *state = AnnotationOverlayState {
        show_body: keep.0,
        show_fingers: state.show_fingers,
        weighted_fingers,
        finger_issues,
        show_face: keep.1,
        visible: keep.2,
        points,
        face_available,
        face_status,
        body_signature: crate::loader::body_annotation_signature(&renderer.body_mesh.positions),
        loaded: true,
        revision,
        shape_restore_pending: true,
        ..Default::default()
    };
}

pub fn spawn_renderer(
    initial: Receiver<RenderCommand>,
    camera: Arc<Mutex<CameraState>>,
    // Viewport lighting preset. Read every iteration for the dirty check.
    shading_mode: Arc<Mutex<ShadingMode>>,
    // Panel width / height. The UI updates it on every layout pass; the
    // renderer keeps projecting into the square framebuffer but branches on
    // this aspect so the stretched picture keeps the model's proportions.
    viewport_aspect: Arc<Mutex<f32>>,
    // Corner view-gizmo state (visible, hovered axis, logical panel scale).
    view_gizmo: Arc<Mutex<ViewGizmoState>>,
    // A frame is streamed whenever the picture changes; a point-pick answer is
    // only included when the UI has requested a fresh hover/click sample.
    frame_tx: SyncSender<FrameMessage>,
    pick_request: Arc<Mutex<PickRequest>>,
    rig_summary: Arc<Mutex<Vec<String>>>,
    skin_summary: Arc<Mutex<Vec<String>>>,
    pose: Arc<Mutex<PoseState>>,
    // Pose-mode controller overlay state (active, visible group, selection,
    // hover, face values). Read every iteration for the dirty check.
    pose_overlay: Arc<Mutex<PoseOverlayState>>,
    selected_bone: Arc<Mutex<Option<usize>>>,
    selected_part: Arc<Mutex<Option<u32>>>,
    shared_rig: SharedRigHandle,
    hidden_parts: Arc<Mutex<HashSet<String>>>,
    // Skeleton overlay bones hidden by the inspector's bone list. The renderer
    // turns the names into a bitmask and hides their segments on the GPU.
    hidden_bones: Arc<Mutex<HashSet<String>>>,
    // P2-5 S5: per-shape BlendShape weights, written by the UI sliders. An
    // empty vec means "no morph sidecar"; the renderer then has no shapes and
    // the weights stay irrelevant.
    morph_weights: Arc<Mutex<Vec<f32>>>,
    // Shape names in sidecar order, published back to the UI once the renderer
    // has loaded the sidecar.
    morph_names: Arc<Mutex<Vec<String>>>,
    // Editable body/face annotation working copy shared with the UI.
    annotation_overlay: Arc<Mutex<AnnotationOverlayState>>,
    // 权重涂抹通道：UI 提交请求，渲染线程（唯一持有 GpuRenderer 的线程）应用笔刷
    // 并回传增量供 UI 记账撤销。
    weight_brush: crate::service::WeightBrush,
    // Regeneration job → render thread commands (body re-bind).
    command_rx: Receiver<RenderCommand>,
    surface_bridge: Option<SurfaceBridge>,
) {
    std::thread::spawn(move || {
        let mut first_frame = Some(std::time::Instant::now());
        let geometry = geometry::Queue::new();
        let mut pending: Option<geometry::Pending> = None;
        let (mut model_path, mut renderer) = loop {
            let (path, draft, reply) = match initial.recv() {
                Ok(RenderCommand::LoadModel { path, reply }) => (path, None, reply),
                Ok(RenderCommand::ApplyPartition {
                    path,
                    record,
                    reply,
                }) => (path, Some(record), reply),
                _ => return,
            };
            let result = pollster::block_on(GpuRenderer::build(
                &path,
                crate::config::WIDTH,
                crate::config::HEIGHT,
                true,
                draft.clone(),
            ))
            .and_then(|gpu| {
                if let Some(record) = draft {
                    record.publish(&path, &[], &[], &[])?;
                }
                Ok(gpu)
            });
            match result {
                Ok(gpu) => {
                    let _ = reply.send(Ok("模型已加载".into()));
                    break (path, gpu);
                }
                Err(e) => {
                    let _ = reply.send(Err(format!("模型初始化失败：{e:#}")));
                }
            }
        };
        if let Some(bridge) = &surface_bridge {
            let _ = bridge.context_tx.send(renderer.context());
        }
        // Publish the shape names so the UI can build one slider per shape.
        // Reached only after a successful renderer init, so the list is final.
        if let Ok(mut guard) = morph_names.lock() {
            *guard = renderer.morph_names().to_vec();
        }
        // Publish the rig for UI-side picking and pose buttons.
        publish_rig(&renderer, &shared_rig);
        // Publish the initial annotation documents: body candidates generated
        // into the loaded character plus the face sidecar when present.
        publish_annotations(&renderer, &model_path, &annotation_overlay);
        // One-shot P1-1 evaluation: structure checks + Blender reference
        // comparison, printed to stdout and surfaced in the inspector panel.
        let reference_path =
            match crate::runtime::resource("assets/characters/nren-12_p1_rig_v1_sha_axes.json") {
                Ok(path) => path,
                Err(error) => {
                    let _ = frame_tx.send(Err(format!("Rig reference not found: {error:#}")));
                    return;
                }
            };
        let sink = ArtifactReportSink::new();
        let measure_first = std::env::var_os("MBS_FIRST_FRAME_ONLY").is_some();
        let (summary, full_report, _passed) =
            evaluate_draft_rig(&renderer.skeleton, &renderer.landmarks, &reference_path);
        println!("{full_report}");
        if !measure_first {
            emit_report(&sink, &full_report, "p1-1-draft-rig-report.txt");
        }
        if let Ok(mut guard) = rig_summary.lock() {
            *guard = summary;
        }
        // One-shot P1-2 evaluation: weight structure + region checks.
        let (skin_panel, skin_report, _skin_passed) =
            evaluate_skinning(&renderer.weights, &renderer.body_mesh, &renderer.skeleton);
        println!("{skin_report}");
        if !measure_first {
            emit_report(&sink, &skin_report, "p1-2-weights-report.txt");
        }
        if let Ok(mut guard) = skin_summary.lock() {
            *guard = skin_panel;
        }
        let adapter_name = renderer.adapter_name.clone();
        let mut surface_bridge = surface_bridge;
        // Legacy mode renders on demand: only camera/pose/selection/visibility
        // changes or an explicit mask request produce a frame. Stage-C mode is
        // driven by GUI-acquired swapchain textures; each arrival is rendered
        // and presented immediately, with no colour readback in the common case.
        let mut last_hidden: HashSet<String> = HashSet::new();
        let mut last_camera: Option<CameraState> = None;
        let mut last_skin_view = None;
        let mut last_shading: Option<ShadingMode> = None;
        let mut last_pose: Option<PoseState> = None;
        let mut last_selected: Option<Option<usize>> = None;
        let mut last_selected_part: Option<Option<u32>> = None;
        let mut last_morph: Vec<f32> = Vec::new();
        let mut last_hidden_bones: HashSet<String> = HashSet::new();
        let mut last_overlay: Option<PoseOverlayState> = None;
        let mut last_annotation: Option<AnnotationOverlayState> = None;
        let mut last_aspect = 1.0_f32;
        let mut last_view_gizmo: Option<ViewGizmoState> = None;
        let mut depth_request = None;
        let mut flash_until: Option<std::time::Instant> = None;
        loop {
            if flash_until.is_some_and(|end| std::time::Instant::now() >= end) {
                renderer.set_region_masks(renderer.region_masks[0], 0);
                flash_until = None;
                last_pose = None;
            }
            while let Ok(command) = command_rx.try_recv() {
                match command {
                    RenderCommand::PartitionView {patch,lines,depth} => {
                        renderer.partition_preview(patch,lines);
                        if depth.is_some() || renderer.partition_lines.is_none(){depth_request=depth;}
                        last_pose=None;
                    }
                    RenderCommand::Regions {
                        hidden,
                        flash,
                        colored,
                    } => {
                        // Bits 0..14 are region visibility. Bit 31 survives flash expiry and rebind.
                        renderer.set_region_masks(hidden | (u32::from(colored) << 31), flash);
                        flash_until = (flash != 0).then(|| {
                            std::time::Instant::now() + std::time::Duration::from_millis(1000)
                        });
                        last_pose = None;
                    }
                    RenderCommand::ReloadBody { reply } => {
                        let result = renderer
                            .reload_body(&model_path)
                            .map_err(|error| format!("身体骨架重算失败：{error:#}"));
                        if result.is_ok() {
                            weight_brush.reset();
                            publish_rig(&renderer, &shared_rig);
                            if let Ok(reference_path) = crate::runtime::resource(
                                "assets/characters/nren-12_p1_rig_v1_sha_axes.json",
                            ) {
                                let (summary, full_report, _) = evaluate_draft_rig(
                                    &renderer.skeleton,
                                    &renderer.landmarks,
                                    &reference_path,
                                );
                                emit_report(&sink, &full_report, "p1-1-draft-rig-report.txt");
                                if let Ok(mut guard) = rig_summary.lock() {
                                    *guard = summary;
                                }
                            }
                            let (skin_panel, skin_report, _) = evaluate_skinning(
                                &renderer.weights,
                                &renderer.body_mesh,
                                &renderer.skeleton,
                            );
                            emit_report(&sink, &skin_report, "p1-2-weights-report.txt");
                            if let Ok(mut guard) = skin_summary.lock() {
                                *guard = skin_panel;
                            }
                            // The candidates came from the sidecar, so the drawer
                            // has to show the new ones after a rebuild.
                            publish_annotations(&renderer, &model_path, &annotation_overlay);
                        }
                        let _ = reply.send(result);
                        // Force the next iteration to redraw everything from the new skeleton.
                        last_camera = None;
                        last_pose = None;
                        last_selected = None;
                        last_selected_part = None;
                        last_morph.clear();
                        last_hidden.clear();
                        last_hidden_bones.clear();
                        last_overlay = None;
                        last_annotation = None;
                        last_aspect = 0.0;
                        // 失败时保留原模型的待处理笔画。
                    }
                    RenderCommand::ApplyPartition {
                        path,
                        record,
                        reply,
                    } => {
                        pending = Some(geometry.prepare(path, reply, Some(record)));
                    }
                    RenderCommand::LoadModel { path, reply } => {
                        pending = Some(geometry.request(path, reply));
                    }
                }
            }
            // 权重涂抹：UI 提交请求，这里（唯一持有 GpuRenderer 的线程）按请求自带的
            // 相机/姿态快照应用笔刷，再把改动增量回传给 UI 记账撤销。
            let mut brush_changed = false;
            let mut brush_answers = Vec::new();
            for request in weight_brush.take_requests() {
                let answer = match request.kind {
                    crate::service::BrushRequestKind::Stroke(stroke) => {
                        let (outcome, changes) = renderer.apply_weight_brush(
                            stroke.bone,
                            stroke.center,
                            stroke.radius,
                            stroke.strength,
                            stroke.falloff,
                            stroke.erase,
                            request.camera,
                            &request.pose,
                            request.aspect,
                        );
                        BrushAnswer {
                            stroke_id: request.stroke_id,
                            kind: BrushAnswerKind::Stroke,
                            outcome,
                            changes,
                        }
                    }
                    crate::service::BrushRequestKind::ClearBone { bone } => {
                        let (outcome, changes) = renderer.clear_bone_weights(bone);
                        BrushAnswer {
                            stroke_id: request.stroke_id,
                            kind: BrushAnswerKind::Clear,
                            outcome,
                            changes,
                        }
                    }
                    crate::service::BrushRequestKind::Restore { changes, undo } => {
                        renderer.restore_weight_changes(&changes, undo);
                        BrushAnswer {
                            stroke_id: request.stroke_id,
                            kind: BrushAnswerKind::Restore,
                            outcome: BrushOutcome::default(),
                            changes,
                        }
                    }
                };
                brush_changed |= !answer.changes.is_empty();
                brush_answers.push(answer);
            }
            // 一批写入只发布一次，撤销、恢复和右键回滚也需要刷新统计。
            if brush_changed {
                publish_rig(&renderer, &shared_rig);
            }
            if !brush_answers.is_empty() {
                weight_brush.push_answers(brush_answers);
            }
            // 笔刷光标圆圈：与写入同一坐标口径，位置变化即触发重绘。
            let brush_cursor = weight_brush.cursor();
            if renderer.brush_cursor != brush_cursor {
                renderer.brush_cursor = brush_cursor;
                brush_changed = true;
            }
            if let Some(done) = pending.as_ref().and_then(geometry::Pending::poll) {
                let job = pending.take().unwrap();
                let path = job.path;
                let reply = job.reply;
                let result = done.and_then(|model| {
                    renderer
                        .install_candidate(&path, model, true, job.draft.as_ref())
                        .map_err(|e| format!("模型加载失败：{e:#}"))
                });
                if result.is_ok() {
                    first_frame = Some(job.start);
                }
                if result.is_ok() {
                    weight_brush.reset();
                    model_path = path.clone();
                    // Shape names and weights follow the new model.
                    let names = renderer.morph_names().to_vec();
                    if let Ok(mut guard) = morph_names.lock() {
                        *guard = names.clone();
                    }
                    if let Ok(mut guard) = morph_weights.lock() {
                        if job.draft.is_none() {
                            *guard = vec![0.0; names.len()];
                        } else {
                            guard.resize(names.len(), 0.0);
                        }
                    }
                    // The rig, the annotation candidates and the reports
                    // all have to describe the new file.
                    publish_rig(&renderer, &shared_rig);
                    publish_annotations(&renderer, &model_path, &annotation_overlay);
                    if let Ok(reference_path) = crate::runtime::resource(
                        "assets/characters/nren-12_p1_rig_v1_sha_axes.json",
                    ) {
                        let (summary, full_report, _) = evaluate_draft_rig(
                            &renderer.skeleton,
                            &renderer.landmarks,
                            &reference_path,
                        );
                        emit_report(&sink, &full_report, "p1-1-draft-rig-report.txt");
                        if let Ok(mut guard) = rig_summary.lock() {
                            *guard = summary;
                        }
                    }
                    let (skin_panel, skin_report, _) = evaluate_skinning(
                        &renderer.weights,
                        &renderer.body_mesh,
                        &renderer.skeleton,
                    );
                    emit_report(&sink, &skin_report, "p1-2-weights-report.txt");
                    if let Ok(mut guard) = skin_summary.lock() {
                        *guard = skin_panel;
                    }
                }
                let _ = reply.send(result);
                // Force the next iteration to redraw everything from the new model.
                last_camera = None;
                last_pose = None;
                last_selected = None;
                last_selected_part = None;
                last_morph.clear();
                last_hidden.clear();
                last_hidden_bones.clear();
                last_overlay = None;
                last_annotation = None;
                last_aspect = 0.0;
                // 成功时已在通知界面之前重置笔刷。
            }
            if renderer.poll_background() {
                let names = renderer.morph_names().to_vec();
                if let Ok(mut guard) = morph_names.lock() {
                    *guard = names.clone();
                }
                if let Ok(mut guard) = morph_weights.lock() {
                    guard.resize(names.len(), 0.0);
                }
                publish_rig(&renderer, &shared_rig);
                last_camera = None;
            }
            let mut bridge_disconnected = false;
            let surface_texture = if let Some(bridge) = &surface_bridge {
                match bridge.texture_rx.try_recv() {
                    Ok(texture) => Some(texture),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => {
                        bridge_disconnected = true;
                        None
                    }
                }
            } else {
                None
            };
            if bridge_disconnected {
                // The GUI dropped its surface (failed creation, or legacy
                // fallback). Resume the readback path instead of spinning.
                surface_bridge = None;
                last_camera = None;
                last_pose = None;
                last_selected = None;
                last_selected_part = None;
                last_morph.clear();
                last_hidden.clear();
                last_hidden_bones.clear();
                last_overlay = None;
            }
            if surface_bridge.is_some() && surface_texture.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            }
            let hidden = hidden_parts
                .lock()
                .map(|guard| guard.clone())
                .unwrap_or_default();
            let mut hidden_bones_snapshot = hidden_bones
                .lock()
                .map(|guard| guard.clone())
                .unwrap_or_default();
            let overlay_snapshot = pose_overlay
                .lock()
                .map(|guard| guard.clone())
                .unwrap_or_default();
            let annotation_snapshot = annotation_overlay
                .lock()
                .map(|guard| guard.clone())
                .unwrap_or_default();
            renderer.set_annotation_overlay(annotation_snapshot.clone());
            // Pose mode hides the 60-bone skeleton overlay unless the user
            // re-enables "显示骨骼（叠加）".
            if overlay_snapshot.active && overlay_snapshot.hide_skeleton {
                for bone in &renderer.skeleton.bones {
                    hidden_bones_snapshot.insert(bone.name.clone());
                }
            }
            let camera = match camera.lock() {
                Ok(camera) => *camera,
                Err(_) => {
                    let _ = frame_tx.send(Err("camera state lock was poisoned".into()));
                    return;
                }
            };
            let shading = shading_mode
                .lock()
                .map(|guard| *guard)
                .unwrap_or(ShadingMode::Standard);
            let aspect = viewport_aspect.lock().map(|guard| *guard).unwrap_or(1.0);
            // The UI may have resized the panel. Update the projection input
            // before the dirty check so a resize alone produces a fresh frame.
            renderer.set_viewport_aspect(aspect);
            let view_gizmo_snapshot = view_gizmo
                .lock()
                .map(|guard| *guard)
                .unwrap_or_default();
            renderer.set_view_gizmo(view_gizmo_snapshot);
            let pose_snapshot = match pose.lock() {
                Ok(pose) => pose.clone(),
                Err(_) => {
                    let _ = frame_tx.send(Err("pose state lock was poisoned".into()));
                    return;
                }
            };
            let selected_snapshot = selected_bone.lock().ok().and_then(|guard| *guard);
            let selected_part_snapshot = selected_part.lock().ok().and_then(|guard| *guard);
            // BlendShape weights: applied by name so the UI never has to know
            // the sidecar ordering.
            let sculpt_changed = renderer.sync_sculpt();
            // A new jaw package can reuse every morph name but has a different pivot handle.
            if sculpt_changed {
                let next = renderer.sculpt.as_ref().and_then(|s| {
                    let names = &renderer.morph_runtime.as_ref()?.names;
                    s.lock().ok()?.jaw_preview.as_ref()?.pivot_for(names)
                });
                let current = shared_rig.get().and_then(|rig| rig.pivot.clone());
                let changed = match (&current, &next) {
                    (Some(a), Some(b)) => !std::sync::Arc::ptr_eq(a, b),
                    (None, None) => false,
                    _ => true,
                };
                if changed { publish_rig(&renderer, &shared_rig); }
            }
            if sculpt_changed
                && let Ok(mut names) = morph_names.lock()
                && names.as_slice() != renderer.morph_names()
            {
                *names = renderer.morph_names().to_vec();
                morph_weights.lock().unwrap().resize(names.len(), 0.0);
            }
            let (pose_snapshot, selected_snapshot, selected_part_snapshot, morph_snapshot) =
                if renderer.partition_lines.is_some() || renderer.sculpt_active || annotation_snapshot.visible {
                    (
                        PoseState::rest(crate::config::JOINT_COUNT),
                        None,
                        None,
                        Vec::new(),
                    )
                } else {
                    (
                        pose_snapshot,
                        selected_snapshot,
                        selected_part_snapshot,
                        morph_weights
                            .lock()
                            .map(|guard| guard.clone())
                            .unwrap_or_default(),
                    )
                };
            let mut pose_snapshot = pose_snapshot;
            let mut morph_snapshot = morph_snapshot;
            use model_core::face::morph::jaw_preview;
            let preview = renderer.morph_runtime.as_ref().filter(|r| {
                r.names.last().map(String::as_str) == Some(jaw_preview::SLOT)
            });
            shared_rig.preview_available.store(preview.is_some(), std::sync::atomic::Ordering::Relaxed);
            if let Some(runtime) = preview
                && shared_rig.heat_jaw() == Some(true)
                && let Some(rig) = shared_rig.get()
                && let Some(i) = rig.bind.bone_index(crate::config::BoneName::Jaw.as_str())
            {
                if jaw_preview::route(&mut pose_snapshot.angles[i], &mut pose_snapshot.translations[i],
                    &runtime.names, &mut morph_snapshot) && let Some(pivot) = &rig.pivot {
                    pivot.apply(&runtime.names, &mut morph_snapshot);
                }
            }
            if morph_snapshot != last_morph {
                renderer.clear_morph_weights();
                for (index, weight) in morph_snapshot.iter().enumerate() {
                    if *weight > 0.0 {
                        if let Some(name) = renderer.morph_runtime.as_ref().and_then(|rt| rt.names.get(index)).cloned() {
                            renderer.set_morph_weight(&name, *weight);
                        }
                    }
                }
            }
            // The UI asks for specific pixels; the mask itself stays on the GPU.
            let pick = pick_request.lock().ok().and_then(|mut guard| guard.take());
            let skin_view = if renderer.partition_lines.is_some() || renderer.sculpt_active || annotation_snapshot.visible {
                SkinView::Off
            } else {
                shared_rig.skin_view()
            };
            let dirty = brush_changed
                || last_skin_view != Some(skin_view)
                || renderer.poll_light(shading)
                || sculpt_changed
                || surface_texture.is_some()
                || hidden != last_hidden
                || last_camera != Some(camera)
                || last_shading != Some(shading)
                || last_pose.as_ref() != Some(&pose_snapshot)
                || last_selected != Some(selected_snapshot)
                || last_selected_part != Some(selected_part_snapshot)
                || last_morph != morph_snapshot
                || hidden_bones_snapshot != last_hidden_bones
                || last_overlay.as_ref() != Some(&overlay_snapshot)
                || last_annotation.as_ref() != Some(&annotation_snapshot)
                || aspect != last_aspect
                || last_view_gizmo != Some(view_gizmo_snapshot)
                || pick.is_some();
            if !dirty {
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            }
            if hidden != last_hidden {
                // The scene collection toggles whole GLB nodes. Rebuild the index
                // buffer only when the set actually changes.
                renderer.set_visible_parts(&|node, _| !hidden.contains(node));
            }
            // Bone overlay visibility: cheap state write; the renderer caches
            // the set and only re-uploads the compute mask on a real change.
            renderer.set_skin_view(skin_view as u32);
            renderer.set_hidden_bones(&hidden_bones_snapshot);
            renderer.set_pose_overlay(overlay_snapshot.clone());
            // Pose mode selects controllers, not deform bones: keep the weight
            // heat / bone-selection highlight off while controllers are shown.
            let render_selected_snapshot = if (overlay_snapshot.active
                && skin_view != SkinView::Weight)
                || annotation_snapshot.visible
            {
                None
            } else {
                selected_snapshot
            };
            let pick_points = pick.as_ref().map(|request| {
                request
                    .points
                    .iter()
                    .copied()
                    .take(MAX_PICK_POINTS)
                    .collect::<Vec<_>>()
            });
            let frame_result = if let Some(texture) = surface_texture {
                if let Err(error) = renderer.prepare_surface_format(texture.texture.format()) {
                    renderer.present_surface(texture);
                    let _ = frame_tx.send(Err(format!("Unsupported swapchain format: {error:#}")));
                    return;
                }
                renderer
                    .set_surface_pixel_size(texture.texture.width(), texture.texture.height());
                let result = {
                    let view = texture
                        .texture
                        .create_view(&wgpu::TextureViewDescriptor::default());
                    renderer.render_interactive_with_shading(
                        camera,
                        shading,
                        &pose_snapshot,
                        render_selected_snapshot,
                        selected_part_snapshot,
                        pick_points.as_deref(),
                        Some(&view),
                    )
                };
                // Present even if render_interactive returned an error after
                // submitting its command buffer; otherwise the swapchain slot
                // would be discarded and the child window would stay blank.
                renderer.present_surface(texture);
                result
            } else {
                renderer.render_interactive_with_shading(
                    camera,
                    shading,
                    &pose_snapshot,
                    render_selected_snapshot,
                    selected_part_snapshot,
                    pick_points.as_deref(),
                    None,
                )
            };
            match frame_result {
                Ok(frame) => {
                    if let Some(start) = first_frame.take() {
                        if std::env::var_os("MBS_LOAD_PROFILE").is_some() {
                            println!(
                                "[load] first geometry {}={}ms",
                                if frame.color.is_empty() {
                                    "present"
                                } else {
                                    "readback"
                                },
                                start.elapsed().as_millis()
                            );
                        }
                        if !measure_first {
                            renderer.start_background();
                        }
                    }
                    if let Some(tx)=depth_request.take(){
                        if let Ok(frame)=renderer.partition_depth(camera,hidden.clone()) {let _=tx.send(frame);}
                    }
                    last_hidden = hidden;
                    last_camera = Some(camera);
                    if let Some(request) = pick.as_ref().filter(|r| r.inspect)
                        && let Some(&pixel) = request.points.first()
                    {
                        let part = frame
                            .pick_ids
                            .as_ref()
                            .and_then(|ids| ids.first())
                            .copied()
                            .unwrap_or(0);
                        let sample = inspection::sample(
                            &renderer,
                            &pose_snapshot,
                            camera,
                            aspect,
                            pixel,
                            part,
                        );
                        shared_rig.publish_vertex(request.sequence, sample);
                    }
                    last_skin_view = Some(skin_view);
                    last_shading = Some(shading);
                    last_pose = Some(pose_snapshot);
                    last_selected = Some(selected_snapshot);
                    last_selected_part = Some(selected_part_snapshot);
                    last_morph = morph_snapshot;
                    last_hidden_bones = hidden_bones_snapshot;
                    last_overlay = Some(overlay_snapshot);
                    last_annotation = Some(annotation_snapshot);
                    last_aspect = aspect;
                    last_view_gizmo = Some(view_gizmo_snapshot);
                    let pick_answer = match (pick, frame.pick_ids) {
                        (Some(request), Some(part_ids)) => Some(PickAnswer {
                            sequence: request.sequence,
                            part_ids,
                        }),
                        _ => None,
                    };
                    // Blocking send on a capacity-1 channel: a frame carrying a
                    // requested pick must never be dropped, and a slow UI paces
                    // the renderer instead of letting frames pile up. In
                    // surface mode `color` is empty (no readback).
                    if frame_tx
                        .send(Ok((
                            frame.color,
                            pick_answer,
                            frame.elapsed_ms,
                            adapter_name.clone(),
                        )))
                        .is_err()
                    {
                        return;
                    }
                }
                Err(error) => {
                    let _ = frame_tx.send(Err(format!("WGPU frame failed: {error:#}")));
                    return;
                }
            }
        }
    });
}

#[derive(Clone,Debug,PartialEq)]
pub struct PartitionLine {pub a:[f32;2],pub b:[f32;2],pub color:[f32;4],pub width:f32}
#[derive(Debug)]
pub struct PartitionDepth {
 pub camera:crate::CameraState,pub aspect:f32,pub hidden:std::collections::HashSet<String>,
 pub size:[u32;2],pub values:Vec<f32>,pub projection:glam::Mat4,
}
