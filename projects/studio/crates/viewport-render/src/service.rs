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
mod brush_batch;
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
use crate::pipeline::emit_report;
use crate::pose::{PoseOverlayState, PoseState, RigBind};
use crate::report::ArtifactReportSink;
use crate::skeleton::DraftSkeleton;
use model_core::face::parts::PartClassification;
use model_core::skinning::brush::BrushOutcome;

/// 界面与重算使用的 ARP 身体校验结果（骨架摘要、蒙皮卡片、报告与错误）。
struct ArpBodyPanel {
    summary: Vec<String>,
    skin: Vec<String>,
    rig_report: String,
    skin_report: String,
    error: Option<String>,
}

/// 以 ARP 链路校验当前角色的身体骨架（标记 → 自动检测 → 变形骨）。
fn arp_body_panel(renderer: &GpuRenderer, model_path: &std::path::Path) -> ArpBodyPanel {
    use model_core::arp::body_export::{MAX_INFLUENCES, SKIN_NAME};
    match model_core::arp::body_source::prepare_body_parts(
        model_path,
        &renderer.landmarks,
        renderer.hands.as_ref(),
        &renderer.body_mesh.positions,
        &renderer.body_mesh.triangles,
    ) {
        Ok(preparation) => {
            let required = if preparation.missing.is_empty() {
                "导出必需骨：齐全".to_string()
            } else {
                format!("导出必需骨缺失：{}", preparation.missing.join("、"))
            };
            let skin = vec![
                format!("蒙皮 · {SKIN_NAME}"),
                format!(
                    "变形骨 {} 根 · 每顶点最多 {MAX_INFLUENCES} 权重",
                    preparation.deform_bones
                ),
                "HEAT_MAP 绑定在导出时执行".to_string(),
            ];
            let skin_report = format!(
                "=== ARP 身体蒙皮（导出契约） ===\n蒙皮名：{SKIN_NAME}\n变形骨 {} 根\n每顶点最多 {MAX_INFLUENCES} 个权重（归一化）\n{required}\nHEAT_MAP 绑定与权重改进在导出 GLB 时执行，失败会直接报错，不回退旧流程。\n",
                preparation.deform_bones
            );
            ArpBodyPanel {
                summary: preparation.summary_lines(),
                skin,
                rig_report: preparation.report(),
                skin_report,
                error: None,
            }
        }
        Err(error) => {
            let message = format!("ARP 准备失败：{error:#}");
            ArpBodyPanel {
                summary: vec![message.clone()],
                skin: vec![message.clone()],
                rig_report: format!("{message}\n"),
                skin_report: format!("{message}\n"),
                error: Some(format!("{error:#}")),
            }
        }
    }
}

fn emit_arp_panel(
    sink: &dyn crate::report::ReportSink,
    rig_summary: &Arc<Mutex<Vec<String>>>,
    skin_summary: &Arc<Mutex<Vec<String>>>,
    panel: &ArpBodyPanel,
    write_reports: bool,
) {
    if let Ok(mut guard) = rig_summary.lock() {
        *guard = panel.summary.clone();
    }
    if let Ok(mut guard) = skin_summary.lock() {
        *guard = panel.skin.clone();
    }
    println!("{}", panel.rig_report);
    println!("{}", panel.skin_report);
    if write_reports {
        emit_report(sink, &panel.rig_report, "arp-body-rig-report.txt");
        emit_report(sink, &panel.skin_report, "arp-body-skin-report.txt");
    }
}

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

// RenderCommand replies cross a string-only channel. Mark actionable errors before formatting.
pub const PARTITION_REQUIRED: &str = "[partition-required] ";
fn load_failure(stage: &str, error: anyhow::Error) -> String {
    let prefix = if error.is::<model_core::loader::partition::NeedsPartition>() {
        PARTITION_REQUIRED
    } else {
        ""
    };
    format!("{prefix}{stage}：{error:#}")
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
    RefreshFaceParts {
        path: std::path::PathBuf,
        reply: mpsc::SyncSender<Result<String, String>>,
    },
    BindAttachments {
        path: std::path::PathBuf,
        plan: model_core::arp::attachments::Plan,
        reply: mpsc::SyncSender<Result<String, String>>,
    },
    /// Rebuild body skeleton + skin weights from the on-disk sidecars.
    ReloadBody {
        reply: mpsc::SyncSender<Result<String, String>>,
    },
    RecalculateBinding {
        path: std::path::PathBuf,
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
    validator: crate::backend::validator::Validator,
    legacy_jaw: Arc<std::sync::atomic::AtomicBool>,
    preview_available: Arc<std::sync::atomic::AtomicBool>,
}

impl SharedRigHandle {
    pub fn start_validation(&self) { self.validator.start(); }
    pub fn validation_changed(&self) -> bool { self.validator.changed() }
    pub fn validation_status(&self) -> (bool, Vec<String>, usize, Option<usize>) { self.validator.status() }
    pub fn validation_preview(&self, index: Option<usize>) { self.validator.select(index); }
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
                self.validator.clear();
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

mod publication;
use publication::{publish_annotations, publish_rig};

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
        let mut first_frame;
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
            first_frame = Some(std::time::Instant::now());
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
                    let _ = reply.send(Err(load_failure("模型初始化失败", e)));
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
        // ARP 身体骨架校验：界面摘要与报告统一使用 ARP 流程结果。
        let sink = ArtifactReportSink::new();
        let measure_first = std::env::var_os("MBS_FIRST_FRAME_ONLY").is_some();
        let arp_panel = arp_body_panel(&renderer, &model_path);
        emit_arp_panel(
            &sink,
            &rig_summary,
            &skin_summary,
            &arp_panel,
            !measure_first,
        );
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
                let force = matches!(&command, RenderCommand::RecalculateBinding { .. });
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
                    RenderCommand::RefreshFaceParts { path, reply } => {
                        let result = if path.canonicalize().is_ok_and(|p| Some(p) == model_path.canonicalize().ok()) {
                            renderer.refresh_face_parts(&path).map(|()| {
                                publish_rig(&renderer, &shared_rig);
                                last_overlay = None;
                                "已更新面部部件".to_string()
                            }).map_err(|err| format!("刷新面部部件失败：{err:#}"))
                        } else { Err("模型已切换".into()) };
                        let _ = reply.send(result);
                    }
                    RenderCommand::BindAttachments { path, plan, reply } => {
                        let result = if path.canonicalize().is_ok_and(|p| Some(p) == model_path.canonicalize().ok()) {
                            renderer.bind_attachments(&path, &plan).map(|note| {
                                publish_rig(&renderer, &shared_rig);
                                last_overlay = None;
                                note
                            }).map_err(|e| format!("绑定失败：{e:#}"))
                        } else {
                            Err("模型已切换，请重新选择部件".into())
                        };
                        let _ = reply.send(result);
                        last_pose = None;
                    }
                    RenderCommand::RecalculateBinding { path, reply } if path != model_path || pending.is_some() => {
                        let _ = reply.send(Err("模型正在切换，请稍后重算".into()));
                    }
                    RenderCommand::ReloadBody { reply } | RenderCommand::RecalculateBinding { reply, .. } => {
                        let result = renderer
                            .reload_binding(&model_path, force)
                            .map_err(|error| format!("身体骨架重算失败：{error:#}"))
                            .and_then(|note| {
                                let panel = arp_body_panel(&renderer, &model_path);
                                emit_arp_panel(
                                    &sink,
                                    &rig_summary,
                                    &skin_summary,
                                    &panel,
                                    true,
                                );
                                match panel.error {
                                    Some(error) => Err(format!("ARP 身体骨架重算失败：{error}")),
                                    None => {
                                        weight_brush.reset();
                                        publish_rig(&renderer, &shared_rig);
                                        // The candidates came from the sidecar, so the drawer
                                        // has to show the new ones after a rebuild.
                                        publication::publish_page(&renderer, &model_path, &annotation_overlay, true);
                                        Ok(note)
                                    }
                                }
                            });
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
            let brush_changed = brush_batch::process(&mut renderer, &shared_rig, &weight_brush);
            if let Some(done) = pending.as_ref().and_then(geometry::Pending::poll) {
                let job = pending.take().unwrap();
                let path = job.path;
                let reply = job.reply;
                let mut result = done.and_then(|model| {
                    renderer
                        .install_candidate(&path, model, true, job.draft.as_ref())
                        .map_err(|e| format!("模型加载失败：{e:#}"))
                });
                if result.is_ok() {
                    first_frame = Some(job.start);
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
                    let panel = arp_body_panel(&renderer, &model_path);
                    emit_arp_panel(&sink, &rig_summary, &skin_summary, &panel, true);
                    if let (Some(error), Ok(note)) = (&panel.error, &mut result) {
                        note.push_str(&format!(" · ARP 身体准备失败：{error}"));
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
                        PoseState::rest(crate::config::RUNTIME_JOINT_CAPACITY),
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
            if brush_changed { shared_rig.validator.clear(); }
            shared_rig.validator.process(&renderer);
            let trial = shared_rig.validator.preview().filter(|_| annotation_snapshot.visible && !renderer.sculpt_active && renderer.partition_lines.is_none());
            renderer.validator_overlay(trial.is_some());
            let skin_view = if let Some(test) = trial {
                pose_snapshot = test;
                SkinView::Stretch
            } else if renderer.partition_lines.is_some() || renderer.sculpt_active || annotation_snapshot.visible {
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
                        model_core::arp::binding_store::timing(
                            &model_path, "渲染线程接单至几何首帧", start.elapsed(),
                        );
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
