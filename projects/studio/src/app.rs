use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use glam::{Mat4, Vec3};
use gpui_kit::component::ResizableState;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::{Point, *};
use image::{Frame, RgbaImage};
use model_core::face::parts::PartKind;

use crate::{
    config::{
        self, BONE_PICK_RADIUS_PX, HEIGHT, RIGHT_PANEL_WIDTH, STATUS_BAR_HEIGHT, TOP_BAR_HEIGHT,
        VIEWPORT_TOOLBAR_HEIGHT, WIDTH,
    },
    pose::{PoseState, compute_joint_matrices},
    render::{
        CameraState, FrameMessage, PickRequest, ShadingMode, SharedRigHandle, SurfaceBridge,
        ViewGizmoState,
        compute_view_projection_aspect, project_to_screen_size, spawn_renderer,
    },
};

pub(crate) mod controls;
mod modes;
mod pose_controls;
pub(crate) use pose_controls::PoseView;
pub(crate) mod annotations;
mod auto_detect;
mod correction;
mod detection_draft;
pub(crate) mod hand_editor;
mod history;
#[cfg(windows)]
mod model_dialog;
pub(crate) mod model_open;
pub(crate) mod parts;
mod sculpt;
pub(crate) mod weight_brush;
pub(crate) use weight_brush::BrushTool;
pub(crate) mod native_viewport;
mod visibility;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DragMode {
    Orbit,
    Pan,
    /// Rotate the selected bone around one bind-local axis
    /// (0 = +X flexion, 1 = +Y twist, 2 = +Z bend).
    BoneRotate {
        axis: usize,
    },
}

/// Studio work mode switched from the topbar select. The viewport and camera
/// stay identical; only the left panel and the inspector cards swap.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum AppMode {
    /// 对象 / 形态键 / 候选点 / 骨架蒙皮编辑。
    Edit,
    /// 肢体探针 + 表情探针姿态验收。
    Pose,
    /// 静止模型上的标注和部件绑定。
    Annotate,
}

fn load_shading_mode() -> ShadingMode {
    crate::project::shading_mode()
        .map(ShadingMode::from_u32)
        // Material preview is the studio-lit, readable look; the standard
        // preset stays the baseline for the headless snapshots.
        .unwrap_or(ShadingMode::MaterialPreview)
}

/// Which tab of the merged inspector card is showing. Stored on
/// `StudioPrototype` so switching modes (Edit/Pose) keeps the last choice.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum InspectorTab {
    /// 「对象」：对象树 + 形态键。
    Object,
    /// 「骨骼」：搜索框 + 骨骼树 + 变形/控制图例。
    Bone,
    Region,
}

mod regions;
pub(crate) use regions::RegionView;

/// A component pick waiting for the render thread's answer.
pub(crate) struct PendingPick {
    /// Sequence of the request this answer must carry.
    pub(crate) sequence: u64,
    pub(crate) inspect: bool,
}

/// How long the scene-collection row of a freshly picked component stays
/// highlighted before the flash is cleared.
pub(crate) const SCENE_FLASH_DURATION: Duration = Duration::from_secs(1);

/// One row of the inspector's "对象" tree, in paint order.
///
/// The tree is built as data before it is drawn so the pick-reveal can map a
/// component id onto the row index `scene_scroll` expects without repeating
/// the render loop's arithmetic (expanded objects, filtered shapes, and the
/// inline editor all shift the rows below them).
#[derive(Clone)]
pub(crate) enum TreeSlot {
    /// The GLB file itself: one row, collapsible.
    Root { open: bool, count: usize },
    /// One GLB node. `shapes` is 0 for nodes without a morph target set.
    Object {
        id: u32,
        name: String,
        hidden: bool,
        open: bool,
        shapes: usize,
    },
    /// The "形态键" node under the node that owns the morph sidecar.
    Shapes { open: bool, count: usize },
    /// The filter field + match counter, only while the shapes node is open.
    Search { matched: usize, total: usize },
    /// One shape key row.
    Shape {
        index: usize,
        name: String,
        value: f32,
        editing: bool,
    },
    /// The right-click editor panel, drawn directly under its shape row.
    Editor { index: usize, name: String },
    /// "无匹配形态键" placeholder for a filter that matches nothing.
    Empty,
}

/// One row of the inspector's "骨骼列表" card, in paint order (parent-first).
/// Built from the frozen skeleton so the row index is the whole-skeleton joint
/// index used by the vertex weights and `selected_bone`.
#[derive(Clone)]
pub(crate) struct BoneRow {
    pub(crate) index: usize,
    pub(crate) name: String,
    pub(crate) depth: usize,
    pub(crate) deform: bool,
    pub(crate) hidden: bool,
    /// Parent bone name (`None` for root), used to decide whether all of a
    /// collapsed bone's descendants must be hidden from the tree.
    pub(crate) parent: Option<String>,
    /// True when at least one other bone names this one as its parent; only
    /// such rows get an expand/collapse chevron.
    pub(crate) has_children: bool,
}

pub(crate) struct StudioPrototype {
    pub(crate) camera: Arc<Mutex<CameraState>>,
    pub(crate) focus: FocusHandle,
    pub(crate) focus_initialized: bool,
    pub(crate) drag_origin: Option<(Point<Pixels>, DragMode)>,
    /// View-gizmo axis under the pointer (index into `view_gizmo_axes`), used
    /// by the wgpu-drawn corner gizmo for hover feedback.
    pub(crate) gizmo_hover: Option<usize>,
    /// Corner view-gizmo state shared with the renderer thread.
    pub(crate) view_gizmo_state: Arc<Mutex<ViewGizmoState>>,
    pub(crate) fixed_views: bool,
    /// Current topbar mode: editing, posing or annotation.
    pub(crate) app_mode: AppMode,
    /// Topbar mode dropdown open state (also drives the native-viewport
    /// cutout that lets the menu paint above the child surface).
    pub(crate) mode_menu_open: bool,
    pub(crate) mode_menu_rect: Arc<Mutex<Option<(f32, f32, f32, f32)>>>,
    /// Viewport lighting preset, shared with the render thread. Persisted
    /// across restarts; the light-menu dropdown open state is separate.
    pub(crate) shading_mode: Arc<Mutex<ShadingMode>>,
    pub(crate) light_menu_open: bool,
    /// Window-space rect of the open light dropdown, measured by the GPUI
    /// popup host every frame. The native child viewport releases the same
    /// rectangle so the dropdown paints above the wgpu surface.
    pub(crate) light_menu_rect: Arc<Mutex<Option<(f32, f32, f32, f32)>>>,
    pub(crate) frame_rx: mpsc::Receiver<FrameMessage>,
    /// UI → render thread point-pick requests. The component-id mask never
    /// leaves the GPU; only the id under the asked pixel comes back.
    pub(crate) pick_request: Arc<Mutex<PickRequest>>,
    pub(crate) frame: Option<Arc<RenderImage>>,
    pub(crate) previous_frame: Option<Arc<RenderImage>>,
    pub(crate) status: String,
    pub(crate) last_render_ms: Option<f32>,
    /// One-shot P1-1 draft-rig summary from the renderer thread: structure
    /// check results and Blender reference deviations for the inspector.
    pub(crate) rig_summary: Arc<Mutex<Vec<String>>>,
    /// One-shot P1-2 skin-weight summary for the inspector.
    pub(crate) skin_summary: Arc<Mutex<Vec<String>>>,
    /// P1-3 pose state, shared with the render thread (per-frame LBS).
    pub(crate) pose: Arc<Mutex<PoseState>>,
    /// Pose-mode controller overlay state shared with the render thread.
    pub(crate) pose_overlay: Arc<Mutex<crate::pose::PoseOverlayState>>,
    /// Selected / hovered pose controller ids.
    pub(crate) pose_selected: Option<&'static str>,
    pub(crate) pose_hover: Option<&'static str>,
    /// Pose mode "显示骨骼（叠加）" checkbox (default off: controllers replace
    /// the 60-bone skeleton overlay).
    pub(crate) pose_show_bones: bool,
    /// Pose-mode in-viewport drawer (视图/控制器/显隐/探针) expansion. It is
    /// expanded by default and collapses to a rail icon below the view gizmo.
    pub(crate) pose_panel_expanded: bool,
    /// Normalised face controller values (jaw / lids / brows / gaze).
    pub(crate) pose_values: crate::pose::ControllerValues,
    /// In-flight R/G/S modal, gizmo drag or direct controller drag.
    pub(crate) pose_modal: Option<pose_controls::PoseModal>,
    /// Last controller-layer status message and its timestamp.
    pub(crate) pose_msg: Option<(String, Instant)>,
    /// Last pointer position inside the viewport (reference pixels).
    pub(crate) pose_cursor: Option<[f32; 2]>,
    /// Dev-only preview: apply this pose view once the rig has loaded and the
    /// camera presets can be computed.
    pub(crate) pose_preview_pending: Option<PoseView>,
    /// Dev-only: `STUDIO_UI_PREVIEW=weight` waits for the model, then opens the
    /// weight brush drawer (same deferred pattern as `pose_preview_pending`).
    pub(crate) weight_preview_pending: bool,
    /// Which hand the hand close-up preset frames (true = character left).
    pub(crate) pose_hand_side: bool,
    /// Selected bone index (whole-skeleton indexing), shared for overlay
    /// highlighting.
    pub(crate) selected_bone: Arc<Mutex<Option<usize>>>,
    /// Selected component id (0 = none), shared so the renderer can outline it.
    pub(crate) selected_part: Arc<Mutex<Option<u32>>>,
    /// Rig data published by the render thread for picking and probe buttons.
    pub(crate) shared_rig: SharedRigHandle,
    /// Last-known viewport panel rect in window space: (x0, y0, width, height).
    /// The square 1280² framebuffer is stretched to fill it, so clicks map back
    /// with independent x/y scales. Updated every render.
    pub(crate) image_rect: Option<(f32, f32, f32, f32)>,
    /// Panel aspect shared with the render thread. The framebuffer stays
    /// square; this decides the projection so a wide panel shows more of the
    /// scene without letterboxing or squeezing the model.
    pub(crate) viewport_aspect: Arc<Mutex<f32>>,
    /// Horizontal split state for the scene / viewport / inspector columns.
    /// Dragging either divider updates the side panel widths here; the
    /// viewport takes the remainder.
    pub(crate) panels_state: Entity<ResizableState>,
    /// Window-space position of a click whose component selection is waiting
    /// for a fresh mask; resolved in the UI loop when that frame arrives.
    pub(crate) pending_pick: Option<PendingPick>,
    pub(crate) vertex_query: Option<u64>,
    /// Scroll target for the inspector's scene collection: a fresh component
    /// pick scrolls its row into view.
    pub(crate) scene_scroll: ScrollHandle,
    pub(crate) regions: RegionView,
    pub(crate) partition: Option<crate::ui::partition::Workspace>,
    pub(crate) initial: Option<mpsc::Sender<crate::render::RenderCommand>>,
    pub(crate) region_scroll: ScrollHandle,
    /// Scroll handle for the "骨骼列表" card, kept out of `scene_scroll` so a
    /// viewport component pick never scrolls the bone list.
    pub(crate) bone_scroll: ScrollHandle,
    /// Component id + timestamp of the last click pick. The matching scene row
    /// is highlighted until SCENE_FLASH_DURATION elapses.
    pub(crate) scene_flash: Option<(u32, Instant)>,
    /// GLB node names hidden by the inspector's scene collection. Shared with
    /// the render thread, which rebuilds the index buffer only on change.
    pub(crate) hidden_parts: Arc<Mutex<HashSet<String>>>,
    solo: Option<visibility::Solo>,
    /// Bone names hidden by the inspector's bone list. Shared with the render
    /// thread, which hides their skeleton overlay segments on the GPU.
    pub(crate) hidden_bones: Arc<Mutex<HashSet<String>>>,
    /// P2-5 S5: per-shape BlendShape weights (0..=1), indexed by shape order.
    /// Shared with the render thread, which uploads them to the GPU.
    pub(crate) morph_weights: Arc<Mutex<Vec<f32>>>,
    /// Shape names in sidecar order, published by the render thread once the
    /// morph sidecar is loaded. Empty until then, and empty when the model has
    /// no morph sidecar at all.
    pub(crate) morph_names: Arc<Mutex<Vec<String>>>,
    /// One GPUI slider entity per shape, created lazily once the render thread
    /// publishes `morph_names`. Kept here so GPUI retains the state across
    /// frames; each slider's `Change` event writes back into `morph_weights`.
    pub(crate) morph_sliders: Vec<Entity<SliderState>>,
    /// Merged inspector card: active tab (`对象` | `骨骼`). Kept across mode
    /// switches so returning to Edit mode restores the last viewed tab.
    pub(crate) inspector_tab: InspectorTab,
    /// "对象" tree: whether the GLB root row is expanded.
    pub(crate) tree_root_open: bool,
    /// "对象" tree: component ids whose children are expanded.
    pub(crate) tree_expanded: HashSet<u32>,
    /// "对象" tree: whether the "形态键" node under the shapes-owning
    /// component is expanded. Collapsing it clears the filter.
    pub(crate) shapes_open: bool,
    /// Live filter for the shape list, mirrored from `morph_search`.
    pub(crate) morph_query: String,
    /// Shape index whose editor slider is open (`右键 → 编辑`). Only one is
    /// open at a time; `None` keeps the list free of sliders.
    pub(crate) morph_edit: Option<usize>,
    /// 部件确认：类别下拉展开的是哪个部件（节点名, primitive）。
    pub(crate) part_menu_open: Option<(String, usize)>,
    /// 部件确认：选了但还没写回 sidecar 的类别。
    pub(crate) part_pending: parts::Draft,
    /// 标注面板里展开的部件分组（主体/眼球/上牙/下牙/舌头）。
    pub(crate) part_groups_open: HashSet<PartKind>,
    pub(crate) sculpt_camera: Option<CameraState>,
    pub(crate) bake_confirm: bool,
    pub(crate) bake_note: String,
    pub(crate) bake_rx: Option<std::sync::mpsc::Receiver<(bool, String)>>,
    /// A reset requested from the UI, applied on the next render where a
    /// `Window` is available (`SliderState::set_value` needs one).
    pub(crate) morph_reset: Option<usize>,
    /// Filter field inside the "形态键" node.
    pub(crate) morph_search: Entity<InputState>,
    /// Live filter for the "骨骼列表" card, mirrored from `bone_search`.
    pub(crate) bone_query: String,
    /// Filter field at the top of the "骨骼列表" card.
    pub(crate) bone_search: Entity<InputState>,
    /// Bone names whose children are collapsed in the "骨骼列表" tree.
    /// Starts with the deep finger and face branches so the first screen shows
    /// only the main trunk; a search ignores this set and lists flat matches.
    pub(crate) bone_collapsed: HashSet<String>,
    /// Dev-only: `STUDIO_UI_PREVIEW=1` starts with every object expanded and the
    /// first shape's slider open, so the inspector can be screenshot-verified
    /// without synthetic clicks. `STUDIO_UI_PREVIEW=bone` additionally starts
    /// on the 骨骼 tab (same preview behaviour, used to screenshot that tab).
    pub(crate) ui_preview: bool,
    /// Shared annotation overlay working copy (body + face markers).
    pub(crate) annotation_overlay: Arc<Mutex<crate::render::AnnotationOverlayState>>,
    /// True while 「标注」 is armed: markers become draggable.
    pub(crate) annotation_adjust_active: bool,
    /// In-memory draft retained while visiting Edit or Pose.
    pub(crate) annotation_suspended: bool,
    body_detected: bool,
    history: history::EditHistory,
    pub(crate) annotation_expanded: bool,
    pub(crate) correction: correction::CorrectionState,
    /// Face-preview drawer (four tabs) is showing instead of annotation/correction.
    pub(crate) preview_open: bool,
    pub(crate) preview_tab: annotations::FacePanelTab,
    /// Dev preview hook: bake the expression mesh once the skeleton preview lands.
    pub(crate) track_job: Option<annotations::TrackJob>,
    pub(crate) preview_mesh_pending: Option<std::path::PathBuf>,
    /// Live filter for the preview expression list.
    pub(crate) expr_query: String,
    pub(crate) expr_search: Entity<InputState>,
    pub(crate) expr_category: annotations::ExprCategory,
    /// Live filter and selected row for the preview shape-key list.
    pub(crate) shape_query: String,
    pub(crate) shape_search: Entity<InputState>,
    pub(crate) shape_selected: Option<String>,
    /// Controller-tab grouping filter (mock's 控制器分组 chips).
    pub(crate) ctrl_group: annotations::CtrlGroup,
    /// In-flight marker drag (body plane + wheel depth / face skin snap).
    pub(crate) annotation_drag: Option<annotations::AnnotationDrag>,
    pub(crate) annotation_cursor: Option<(f32, f32)>,
    pub(crate) annotation_symmetry: bool,
    /// Saved baseline of the marker set, for dirty detection and discard.
    pub(crate) annotation_saved: Option<Vec<crate::annotation::AnnotationPoint>>,
    pub(crate) face_player: Option<annotations::FacePlayer>,
    /// Background save + full-chain regenerate job receiver.
    pub(crate) annotation_job_rx: Option<mpsc::Receiver<annotations::AnnotationJobEvent>>,
    shape_restore_pending: bool,
    pub(crate) shape_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Status line shown in the annotation adjustment panel.
    pub(crate) annotation_note: String,
    /// Marker key + start time of the click-to-locate flash. Only one marker
    /// can flash at a time, so a new click replaces the previous one.
    pub(crate) annotation_flash: Option<(String, Instant)>,
    /// UI → render thread commands (body reload after sidecar write).
    pub(crate) render_command_tx: mpsc::Sender<crate::render::RenderCommand>,
    /// 编辑模式的权重涂抹工具状态（面板开关、笔刷参数、进行中的一笔、撤销通道）。
    pub(crate) weight_brush: weight_brush::WeightBrushState,
    /// 权重涂抹面板的三条滑杆实体（力度/衰减/笔刷大小），打开面板时创建。
    pub(crate) weight_sliders: Vec<Entity<SliderState>>,
    /// File the user opened in the viewport; `None` means the bundled model.
    pub(crate) model_path: Option<PathBuf>,
    /// Name of the model that is loaded, shown in the topbar.
    pub(crate) model_name: String,
    /// Result channel of the background "open another model" round.
    pub(crate) model_open_rx: Option<mpsc::Receiver<model_open::ModelOpenEvent>>,
    /// Status line of the last open/load round.
    pub(crate) model_note: String,
    pub(crate) project_alert: Option<String>,
    /// Result channel of the background auto-detection round.
    pub(crate) auto_detect_rx: Option<mpsc::Receiver<auto_detect::AutoDetectEvent>>,
    /// Stage line of the running auto-detection, shown at the right end of the status bar.
    pub(crate) auto_detect_progress: Option<String>,
    /// One-shot guard: the automatic detection runs once per loaded model.
    pub(crate) auto_detect_checked: bool,
    pub(crate) hand_editor: hand_editor::HandEditor,
    pub(crate) hand_notes: hand_editor::Notes,
    face_draft: Option<crate::faceit_landmarks::FaceItLandmarks>,
    detection_labels: [String; 4],
    #[cfg(windows)]
    dialog: model_dialog::Dialog,
    /// Fallback picker drawn inside the viewport.
    pub(crate) model_picker_open: bool,
    /// Directory the picker lists.
    pub(crate) model_picker_dir: PathBuf,
    /// .glb files found in that directory.
    pub(crate) model_picker_files: Vec<PathBuf>,
    /// Path field of the picker: a GLB file or the directory to list.
    pub(crate) model_picker_input: Entity<InputState>,
    /// Text of the path field.
    pub(crate) model_picker_query: String,
    /// Error line of the picker.
    pub(crate) model_picker_error: String,
    /// Windows child HWND + GUI-owned wgpu surface (stage C). Falls back to
    /// the readback path when disabled or when surface setup fails.
    pub(crate) native_viewport: native_viewport::NativeViewport,
}

impl StudioPrototype {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Start far enough back to keep the full character and floor/face markers visible.
        let camera = Arc::new(Mutex::new(CameraState {
            orthographic: false,
            yaw: 0.0,
            pitch: 0.12,
            zoom: 0.70,
            pan_x: 0.0,
            pan_y: 0.0,
        }));
        // Bounded channel (capacity 1) gives the render thread backpressure:
        // at 1280x1280 a full RGBA frame is ~6.5 MB, so an unbounded queue
        // would grow without limit whenever the UI lags behind.
        let (frame_tx, frame_rx) = mpsc::sync_channel(1);
        let shading_mode = Arc::new(Mutex::new(load_shading_mode()));
        let pick_request = Arc::new(Mutex::new(PickRequest::default()));
        let rig_summary = Arc::new(Mutex::new(Vec::new()));
        let skin_summary = Arc::new(Mutex::new(Vec::new()));
        let pose = Arc::new(Mutex::new(PoseState::rest(config::JOINT_COUNT)));
        let pose_overlay = Arc::new(Mutex::new(crate::pose::PoseOverlayState::default()));
        let selected_bone = Arc::new(Mutex::new(None::<usize>));
        let selected_part = Arc::new(Mutex::new(None::<u32>));
        let annotation_overlay =
            Arc::new(Mutex::new(crate::render::AnnotationOverlayState::default()));
        let (render_command_tx, render_command_rx) = mpsc::channel();
        // 权重涂抹通道：UI 提交笔刷请求，渲染线程应用后回传增量供撤销记账。
        let weight_brush_channel = crate::render::WeightBrush::new();
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active()
                && let Some(w) = this.partition.as_mut()
            {
                w.partition_deactivated();
                cx.notify();
            }
            if !window.is_window_active() && this.annotation_adjust_active {
                this.annotation_cursor = None;
                this.cancel_annotation_drag();
                cx.notify();
            }
            if !window.is_window_active() && this.weight_brush.open {
                this.end_weight_drag();
                cx.notify();
            }
        })
        .detach();
        // The bundled model stays loaded until the user opens another file.
        let model_path = crate::runtime::model_path().ok();
        let model_name = model_path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "默认模型".to_string());
        // The picker starts in the directory of the current model.
        let model_picker_dir = model_path
            .as_ref()
            .and_then(|path| path.parent())
            .map(|dir| dir.to_path_buf())
            .unwrap_or_default();
        let shared_rig: SharedRigHandle = SharedRigHandle::new();
        let hidden_parts = Arc::new(Mutex::new(HashSet::new()));
        let hidden_bones = Arc::new(Mutex::new(HashSet::new()));
        // P2-5 S5: BlendShape weights shared with the render thread, plus the
        // shape names it publishes once the sidecar is loaded.
        let morph_weights = Arc::new(Mutex::new(Vec::<f32>::new()));
        let morph_names = Arc::new(Mutex::new(Vec::<String>::new()));
        // Filter field for the "形态键" node. `InputState` needs the window, so
        // `new` takes one; its `Change` event is the only source of the query
        // text this view renders.
        let morph_search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索形态键"));
        cx.subscribe(&morph_search, |this, _entity, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.morph_query = this.morph_search.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();
        // Filter field for the "骨骼列表" card. Same Change-only pattern as the
        // morph search: no text event means no re-render for the bone list.
        let bone_search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索骨骼"));
        cx.subscribe(&bone_search, |this, _entity, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.bone_query = this.bone_search.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();
        // Face-preview panel filters. Kept separate from the inspector's shape
        // filter so editing one list never narrows the other.
        let expr_search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索表情"));
        cx.subscribe(&expr_search, |this, _entity, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.expr_query = this.expr_search.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();
        let shape_search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索形态键"));
        cx.subscribe(&shape_search, |this, _entity, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.shape_query = this.shape_search.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();
        // Path field of the in-app model picker: it takes a GLB file or the
        // directory to list. Enter applies the text.
        let model_picker_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("GLB 文件或目录"));
        cx.subscribe(
            &model_picker_input,
            |this, _entity, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    this.model_picker_query = this.model_picker_input.read(cx).value().to_string();
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.apply_model_picker_text(cx);
                }
                _ => {}
            },
        )
        .detach();
        // Stage C: the GUI thread owns the HWND/Surface; the renderer thread
        // receives swapchain textures over a bounded channel. Dropping the
        // sender on failure disconnects that channel and resumes readback.
        let (context_tx, context_rx) = mpsc::sync_channel(1);
        let (texture_tx, texture_rx) = mpsc::sync_channel(1);
        let (event_tx, event_rx) = mpsc::channel();
        let native_viewport =
            native_viewport::NativeViewport::new(context_rx, texture_tx, event_tx, event_rx);
        let viewport_aspect = Arc::new(Mutex::new(1.0_f32));
        let view_gizmo_state = Arc::new(Mutex::new(ViewGizmoState::default()));
        // Panel split state shared by the three columns. Every divider drag
        // (and the first layout pass) notifies it; observing re-renders the
        // studio so the native viewport rect and projection aspect follow the
        // new widths on the same frame as the layout.
        let panels_state = cx.new(|_| ResizableState::default());
        cx.observe(&panels_state, |_, _, cx| cx.notify()).detach();
        let measure_first = std::env::var_os("MBS_FIRST_FRAME_ONLY").is_some();
        let (initial, start) = mpsc::channel();
        spawn_renderer(
            start,
            camera.clone(),
            shading_mode.clone(),
            viewport_aspect.clone(),
            view_gizmo_state.clone(),
            frame_tx,
            pick_request.clone(),
            rig_summary.clone(),
            skin_summary.clone(),
            pose.clone(),
            pose_overlay.clone(),
            selected_bone.clone(),
            selected_part.clone(),
            shared_rig.clone(),
            hidden_parts.clone(),
            hidden_bones.clone(),
            morph_weights.clone(),
            morph_names.clone(),
            annotation_overlay.clone(),
            weight_brush_channel.clone(),
            render_command_rx,
            Some(SurfaceBridge {
                context_tx,
                texture_rx,
            }),
        );

        // Frames are produced on demand; this loop only drains what the render
        // thread sent. The blocking channel send paces the renderer to this
        // cadence, so 16 ms keeps interactive dragging at ~60 fps.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                if this
                    .update(cx, |view, cx| {
                        let mut changed = view.poll_bake();
                        // 权重涂抹：取回渲染线程应用的增量，合并进当前这一笔。
                        changed |= view.poll_weight_brush();
                        changed |= view.native_viewport.poll_context();
                        changed |= view.tick_face_clip();
                        if view.poll_annotation_job() {
                            changed = true;
                        }
                        if view.poll_model_open() {
                            changed = true;
                        }

                        #[cfg(windows)]
                        {
                            changed |= view.poll_model_dialog(cx);
                        }
                        changed |= view.poll_hand_editor();
                        // A marker flash keeps re-rendering until its ring has
                        // breathed four times; the overlay pulse alone makes the
                        // renderer redraw, so no camera or data change is needed.
                        changed |= view.tick_annotation_flash();
                        if view.poll_auto_detect() {
                            changed = true;
                        }
                        if view.partition.is_none()
                            && view.model_open_rx.is_none()
                            && view.initial.is_none()
                            && !measure_first
                            && view.maybe_start_auto_detect(cx)
                        {
                            changed = true;
                        }
                        if let Some(view_kind) = view.pose_preview_pending {
                            if view.partition.is_none() && view.shared_rig.get().is_some_and(|r| !r.loading_shapes && !r.loading_textures) {
                                view.enter_app_mode(AppMode::Pose);
                                view.pose_preview_pending = None;
                                view.set_pose_view(view_kind);
                                changed = true;
                            }
                        }
                        if view.weight_preview_pending && view.shared_rig.get().is_some() {
                            view.weight_preview_pending = false;
                            view.toggle_weight_brush(cx);
                            changed = true;
                        }
                        // Native child-window input and swapchain handoff are
                        // pumped on the GPUI UI thread, alongside frame messages.
                        while let Some(event) = view.native_viewport.next_event() {
                            use native_viewport::NativeViewportEvent as Event;
                            if let Some(w) = view.partition.as_mut() {
                                match &event {
                                    Event::KeyDown {
                                        key,
                                        is_held: false,
                                        ..
                                    } if key.eq_ignore_ascii_case(&'s') => {
                                        w.trace_input("native-s-down")
                                    }
                                    Event::MouseDown { .. } => w.trace_input("native-left-down"),
                                    Event::MouseMove { left: true, .. } => {
                                        w.trace_input("native-move-left")
                                    }
                                    Event::MouseUp { .. } => w.trace_input("native-left-up"),
                                    _ => {}
                                }
                            }

                            let Some(point) = (match event {
                                Event::MouseDown { x, y, .. }
                                | Event::RightMouseDown { x, y }
                                | Event::MouseMove { x, y, .. }
                                | Event::MouseUp { x, y } => {
                                    view.native_viewport.window_point(x, y)
                                }
                                Event::Wheel { x, y, .. } => {
                                    view.native_viewport.window_point(x, y)
                                }
                                Event::CaptureLost | Event::KeyUp(_) | Event::KeyDown { .. }
                                | Event::BrushModifier(_)
                                | Event::BrushInterrupted => Some(Point::default()),
                            }) else {
                                continue;
                            };
                            match event {
                                Event::MouseDown {
                                    shift,
                                    control,
                                    alt,
                                    ..
                                } => {
                                    view.viewport_mouse_down_at(
                                        point,
                                        controls::ViewportModifiers {
                                            shift,
                                            control,
                                            alt,
                                        },
                                        cx,
                                    );
                                }
                                Event::RightMouseDown { .. } => {
                                    view.viewport_right_mouse_down_at(point, cx);
                                }
                                Event::KeyUp(key) => {
                                    view.release_annotation_key(&key.to_string());
                                    crate::ui::partition::session::release_key(view, &key.to_string());
                                    cx.notify();
                                }
                                Event::BrushModifier(ready) => if view.partition.is_none(){view.brush_modifier(ready)},
                                Event::BrushInterrupted | Event::CaptureLost => {
                                    if matches!(event, Event::BrushInterrupted) && view.annotation_drag.is_some() {
                                        view.cancel_annotation_drag();
                                        cx.notify();
                                    }
                                    if let Some(w)=view.partition.as_mut(){if w.drag_active() || matches!(event,Event::BrushInterrupted){w.partition_deactivated();}view.drag_origin=None;}else{view.weight_brush_pointer_up();}
                                }
                                Event::MouseMove { ready, left, .. } => {
                                    view.viewport_mouse_move_at(point, ready, left, cx)
                                }
                                Event::MouseUp { .. } => view.viewport_mouse_up_at(point, cx),
                                Event::Wheel { delta_y, shift, .. } => {
                                    view.viewport_scroll_at(point, delta_y, shift, cx)
                                }
                                Event::KeyDown {
                                    key,
                                    is_held,
                                    shift,
                                    control,
                                    alt,
                                } => {
                                    let key_text = crate::app::pose_controls::normalize_pose_key(
                                        &key.to_string(),
                                    );
                                    if view.partition.is_some(){
                                        crate::ui::partition::session::press_key(view,&key_text,is_held,control,shift,alt,cx);continue;
                                    }
                                    if view.mode_key(&key_text, shift || control || alt, is_held) {
                                        cx.notify();
                                        continue;
                                    }
                                    if view.history_key(&key_text, control, shift, alt, is_held) {
                                        cx.notify();
                                        continue;
                                    }
                                    if view.sculpt_camera.is_some() {
                                        view.sculpt_key(&key_text, control, is_held);
                                        cx.notify();
                                        continue;
                                    }
                                    if view.annotation_key(&key_text, shift || control || alt, is_held) {
                                        cx.notify();
                                        continue;
                                    }
                                    // Pose layer first (it consumes R/G/S/X/Y/Z/1/2
                                    // and modal keys); fixed-view shortcuts get the rest.
                                    if !view.handle_pose_key_named(
                                        &key_text, is_held, shift, control, alt,
                                    ) {
                                        view.handle_view_key_named(
                                            &key_text,
                                            is_held,
                                            shift || control || alt,
                                        );
                                    }
                                }
                            }
                            changed = true;
                        }
                        if let Err(error) = view.native_viewport.submit_frame() {
                            view.status = error;
                            changed = true;
                        }
                        while let Ok(message) = view.frame_rx.try_recv() {
                            match message {
                                Ok((pixels, pick_answer, elapsed_ms, adapter)) => {
                                    if measure_first {
                                        cx.quit();
                                        return;
                                    }
                                    // Bytes are already BGRA: the FXAA pass swizzles
                                    // them, so there is no CPU R/B pass any more.
                                    // Only frames that answered a pick request carry
                                    // ids; drop answers to requests already superseded.
                                    if let Some(answer) = pick_answer {
                                        view.resolve_pick(answer);
                                    }
                                    // Stage-C surface frames carry no colour bytes:
                                    // the swapchain was rendered and presented on
                                    // the renderer thread. Only timing/status travel
                                    // back; keep the GPUI image untouched.
                                    if pixels.is_empty() {
                                        view.native_viewport.note_frame_returned();
                                        view.last_render_ms = Some(elapsed_ms);
                                        view.status = format!("WGPU adapter: {adapter} (surface)");
                                        changed = true;
                                    } else if let Some(image) =
                                        RgbaImage::from_raw(WIDTH, HEIGHT, pixels)
                                    {
                                        // NOTE: RgbaImage is only used as a byte
                                        // container here; bytes are already BGRA.
                                        if let Some(previous) =
                                            view.frame.replace(Arc::new(RenderImage::new(vec![
                                                Frame::new(image),
                                            ])))
                                        {
                                            view.previous_frame = Some(previous);
                                        }
                                        view.last_render_ms = Some(elapsed_ms);
                                        view.status = format!("WGPU adapter: {adapter}");
                                        changed = true;
                                    }
                                }
                                Err(error) => {
                                    view.native_viewport.note_frame_returned();
                                    if error.starts_with("Model/WGPU initialization failed") {
                                        view.project_alert = Some(error.clone());
                                    }
                                    view.status = error;
                                    changed = true;
                                }
                            }
                        }
                        // A scene-row flash fades out over SCENE_FLASH_DURATION;
                        // keep re-rendering while it is active so the fade is
                        // visible, then clear it once more so the row returns to
                        // its normal styling.
                        if let Some((_, at)) = view.scene_flash {
                            if at.elapsed() >= SCENE_FLASH_DURATION {
                                view.scene_flash = None;
                            }
                            changed = true;
                        }
                        // Expire transient controller messages after 3 s.
                        if let Some((_, at)) = &view.pose_msg {
                            if at.elapsed().as_secs_f32() >= 3.0 {
                                view.pose_msg = None;
                                changed = true;
                            }
                        }
                        if changed {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        // Dev-only screenshot hook: STUDIO_UI_PREVIEW=bone opens the merged card
        // on the 骨骼 tab; any other value opens the 对象 tab.
        let preview = std::env::var_os("STUDIO_UI_PREVIEW");
        let preview_text = preview.as_deref().and_then(|value| value.to_str());
        let annotation_preview =
            preview_text.is_some_and(|value| value.eq_ignore_ascii_case("annotation"));
        let initial_inspector_tab = match preview_text {
            Some("region") => InspectorTab::Region,
            Some(value) if value.eq_ignore_ascii_case("bone") => InspectorTab::Bone,
            _ => InspectorTab::Object,
        };

        // Closing the host must not interrupt a write or lose a pending edit.
        let owner = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            owner
                .update(cx, |studio, cx| {
                    if !studio.annotation_session_open() {
                        return true;
                    }
                    let close = studio.request_annotation_close();

                    cx.notify();
                    close
                })
                .unwrap_or(true)
        });
        let mut view = Self {
            camera,
            focus: cx.focus_handle(),
            focus_initialized: false,
            drag_origin: None,
            gizmo_hover: None,
            fixed_views: false,
            app_mode: AppMode::Edit,
            mode_menu_open: false,
            mode_menu_rect: Arc::new(Mutex::new(None)),
            shading_mode,
            light_menu_open: false,
            light_menu_rect: Arc::new(Mutex::new(None)),
            frame_rx,
            pick_request,
            frame: None,
            previous_frame: None,
            status: "Starting WGPU renderer…".to_string(),
            last_render_ms: None,
            rig_summary,
            skin_summary,
            pose,
            pose_overlay,
            pose_selected: None,
            pose_hover: None,
            pose_show_bones: false,
            pose_panel_expanded: true,
            pose_values: crate::pose::ControllerValues::default(),
            pose_modal: None,
            pose_msg: None,
            pose_cursor: None,
            pose_hand_side: true,
            pose_preview_pending: None,
            weight_preview_pending: false,
            selected_bone,
            selected_part,
            shared_rig,
            image_rect: None,
            viewport_aspect,
            view_gizmo_state,
            panels_state,
            pending_pick: None,
            vertex_query: None,
            scene_scroll: ScrollHandle::new(),
            regions: RegionView::default(),
            initial: Some(initial),
            partition: None,
            region_scroll: ScrollHandle::new(),
            bone_scroll: ScrollHandle::new(),
            scene_flash: None,
            annotation_flash: None,
            hidden_parts,
            solo: None,
            hidden_bones,
            morph_weights,
            morph_names,
            morph_sliders: Vec::new(),
            inspector_tab: initial_inspector_tab,
            tree_root_open: true,
            tree_expanded: HashSet::new(),
            shapes_open: false,
            morph_query: String::new(),
            morph_edit: None,
            part_menu_open: None,
            part_pending: Default::default(),
            part_groups_open: [PartKind::Body].into_iter().collect(),

            sculpt_camera: None,
            bake_confirm: false,
            bake_note: String::new(),
            bake_rx: None,
            morph_reset: None,
            morph_search,
            bone_query: String::new(),
            bone_search,
            bone_collapsed: ["hand_l", "hand_r", "head"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            // 标注预览不展开对象树，避免形态键滑杆干扰面板截图。
            ui_preview: preview.is_some() && !annotation_preview,
            annotation_overlay,
            annotation_adjust_active: false,
            annotation_suspended: false,
            body_detected: false,
            history: Default::default(),
            weight_brush: weight_brush::WeightBrushState::with_channel(weight_brush_channel),
            weight_sliders: Vec::new(),
            annotation_expanded: false,
            correction: Default::default(),
            preview_open: false,
            preview_tab: Default::default(),
            track_job: None,
            preview_mesh_pending: None,
            expr_query: String::new(),
            expr_search,
            expr_category: Default::default(),
            shape_query: String::new(),
            shape_search,
            shape_selected: None,
            ctrl_group: Default::default(),
            annotation_drag: None,
            annotation_cursor: None,
            annotation_symmetry: false,
            annotation_saved: None,
            face_player: None,
            annotation_job_rx: None,
            shape_restore_pending: true,
            shape_cancel: None,
            annotation_note: String::new(),
            render_command_tx,
            model_path,
            model_name,
            model_open_rx: None,
            model_note: String::new(),
            project_alert: None,
            auto_detect_rx: None,
            auto_detect_progress: None,
            auto_detect_checked: false,
            hand_editor: Default::default(),
            hand_notes: Default::default(),
            face_draft: None,
            detection_labels: Default::default(),
            #[cfg(windows)]
            dialog: Default::default(),
            model_picker_open: false,
            model_picker_dir,
            model_picker_files: Vec::new(),
            model_picker_input,
            model_picker_query: String::new(),
            model_picker_error: String::new(),
            native_viewport,
        };
        if let Some(path) = view.model_path.clone() {
            view.prepare_partition(path, false, cx);
        }
        // Dev-only: STUDIO_UI_PREVIEW=pose / pose-bones / pose-face /
        // pose-hand / pose-hand-r opens the app directly in pose mode for
        // screenshots and manual checks.
        if let Some(value) = preview.as_deref().and_then(|value| value.to_str()) {
            let lower = value.to_ascii_lowercase();
            if lower.starts_with("pose") {
                view.enter_app_mode(AppMode::Pose);
                if lower == "pose-bones" {
                    view.pose_show_bones = true;
                }
                view.pose_preview_pending = Some(match lower.as_str() {
                    "pose-face" => PoseView::Face,
                    "pose-hand" => PoseView::Hand(true),
                    "pose-hand-r" => PoseView::Hand(false),
                    _ => PoseView::Body,
                });
            } else if lower == "annotation" || lower.starts_with("face-preview") {
                // Dev-only preview of the annotation workspace / face panel:
                // deferred to `maybe_start_auto_detect` because the startup
                // model load still owns `model_open_rx` at construction time.
            } else if lower == "model" {
                // Dev-only preview of the GLB picker.
                view.open_model_picker(window, cx);
            } else if lower == "weight" {
                // Dev-only preview of the weight brush drawer; opens once the
                // model is published (pairs with `--input`).
                view.weight_preview_pending = true;
            }
        }
        view
    }

    /// Lazily create one slider entity per published shape. The names arrive
    /// from the render thread after the morph sidecar finishes loading, so the
    /// count can change from 0 to N once; after that it is stable. Each slider
    /// writes its value into the shared `morph_weights` vec (by index), which
    /// the render thread polls every 2ms. Detached subscriptions live for the
    /// lifetime of the entities.
    pub(crate) fn sync_morph_sliders(&mut self, cx: &mut Context<Self>) {
        let names: Vec<String> = self
            .morph_names
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        if names.is_empty() {
            self.morph_sliders.clear();
            return;
        }
        if names.len() == self.morph_sliders.len() {
            return;
        }
        self.morph_sliders.clear();
        for (index, _name) in names.iter().enumerate() {
            let slider = cx.new(|_| SliderState::new().min(0.0).max(1.0).step(0.01));
            let weights = self.morph_weights.clone();
            cx.subscribe(&slider, move |_this, _entity, event: &SliderEvent, cx| {
                if let SliderEvent::Change(SliderValue::Single(value)) = event {
                    if let Ok(mut guard) = weights.lock() {
                        if let Some(slot) = guard.get_mut(index) {
                            *slot = *value;
                        }
                    }
                    cx.notify();
                }
            })
            .detach();
            self.morph_sliders.push(slider);
        }
        // Ensure the shared weight vec matches the sidecar shape count before
        // any slider writes to it.
        if let Ok(mut guard) = self.morph_weights.lock() {
            guard.resize(names.len(), 0.0);
        }
    }
    pub(crate) fn shapes_owner(&self) -> Option<u32> {
        self.shared_rig.get()?.morph_owner
    }

    /// Number of GLB components shown in the object tree / object tab count.
    /// Component 0 is the pick-mask sentinel, not an object.
    pub(crate) fn object_count(&self) -> usize {
        self.shared_rig
            .get()
            .map(|rig| rig.components.len().saturating_sub(1))
            .unwrap_or(0)
    }

    pub(crate) fn morph_weight(&self, index: usize) -> f32 {
        self.morph_weights
            .lock()
            .ok()
            .and_then(|guard| guard.get(index).copied())
            .unwrap_or(0.0)
    }

    /// The "对象" tree in paint order.
    ///
    /// Pure data: the renderer draws these slots, and the pick-reveal looks a
    /// component's row up in the same list, so expansion, filtering and the
    /// inline editor can never shift the two out of step.
    pub(crate) fn tree_slots(&self) -> Vec<TreeSlot> {
        let hidden = self
            .hidden_parts
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        let names = self
            .morph_names
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        let components = self.scene_objects();
        let owner = self.shapes_owner();
        let query = self.morph_query.trim().to_lowercase();
        let mut slots = Vec::with_capacity(4 + components.len() + names.len());
        slots.push(TreeSlot::Root {
            open: self.tree_root_open,
            count: components.len(),
        });
        if !self.tree_root_open {
            return slots;
        }
        for (id, name) in components {
            let shapes = if Some(id) == owner { names.len() } else { 0 };
            let open = self.ui_preview || self.tree_expanded.contains(&id);
            slots.push(TreeSlot::Object {
                id,
                hidden: hidden.contains(&name),
                name,
                open,
                shapes,
            });
            if !open || shapes == 0 {
                continue;
            }
            slots.push(TreeSlot::Shapes {
                open: self.shapes_open || self.ui_preview,
                count: shapes,
            });
            if !self.shapes_open && !self.ui_preview {
                continue;
            }
            let matched: Vec<usize> = names
                .iter()
                .enumerate()
                .filter(|(_, name)| query.is_empty() || name.to_lowercase().contains(&query))
                .map(|(index, _)| index)
                .collect();
            slots.push(TreeSlot::Search {
                matched: matched.len(),
                total: names.len(),
            });
            if matched.is_empty() {
                slots.push(TreeSlot::Empty);
            }
            // Preview mode also opens the first row's slider (nothing was
            // clicked), so the editor's own layout is visible in a screenshot.
            let preview_edit = (self.ui_preview && self.morph_edit.is_none())
                .then(|| matched.first().copied())
                .flatten();
            for index in matched {
                let editing = self.morph_edit == Some(index) || preview_edit == Some(index);
                slots.push(TreeSlot::Shape {
                    index,
                    name: names[index].clone(),
                    value: self.morph_weight(index),
                    editing,
                });
                if editing {
                    slots.push(TreeSlot::Editor {
                        index,
                        name: names[index].clone(),
                    });
                }
            }
        }
        slots
    }

    /// Open the slider for one shape and scroll its editor into view. Both the
    /// row's left click and the context menu's 编辑 go through here, so the
    /// panel never opens off the bottom of the tree's own scroll area.
    pub(crate) fn open_morph_editor(&mut self, index: usize) {
        self.morph_edit = Some(index);
        let row = self.tree_slots().iter().position(
            |slot| matches!(slot, TreeSlot::Editor { index: edited, .. } if *edited == index),
        );
        if let Some(row) = row {
            self.scene_scroll.scroll_to_item(row);
        }
    }

    /// Apply a `归零` requested from the editor panel. Kept out of the click
    /// handler because `SliderState::set_value` needs a window: the render pass
    /// has one, and re-rendering is exactly when the thumb must move too.
    pub(crate) fn apply_pending_morph_reset(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.morph_reset.take() else {
            return;
        };
        if let Ok(mut guard) = self.morph_weights.lock() {
            if let Some(slot) = guard.get_mut(index) {
                *slot = 0.0;
            }
        }
        if let Some(slider) = self.morph_sliders.get(index).cloned() {
            slider.update(cx, |state, cx| state.set_value(0.0, window, cx));
        }
        cx.notify();
    }

    pub(crate) fn selected(&self) -> Option<usize> {
        self.selected_bone.lock().ok().and_then(|guard| *guard)
    }

    pub(crate) fn set_selected(&mut self, index: Option<usize>) {
        if self.weight_brush.open && self.selected() != index {
            self.end_weight_drag();
        }
        if let Ok(mut guard) = self.selected_bone.lock() {
            *guard = index;
        }
        // A viewport click (or a pose controller pick) must land on the row in
        // the "骨骼" tab: open every collapsed ancestor so the row is rendered,
        // then scroll it into view. `scroll_to_item` only records a pending
        // target; the list consumes it on its next prepaint, so this is safe
        // even while the "对象" tab is active (nothing happens until the user
        // switches back). Rows are in depth-first order, so the row number is
        // the position in `bone_rows()`, not the skeleton array index.
        let Some(index) = index else { return };
        // Search flattens the tree, so the depth-first row number no longer
        // matches what is on screen; skip the reveal rather than scroll to a
        // wrong row.
        if !self.bone_query.trim().is_empty() {
            return;
        }
        let Some(rig) = self.shared_rig.get() else {
            return;
        };
        let bones = &rig.skeleton.bones;
        let index_of: std::collections::HashMap<&str, usize> = bones
            .iter()
            .enumerate()
            .map(|(i, bone)| (bone.name.as_str(), i))
            .collect();
        let mut cursor = bones.get(index).and_then(|bone| bone.parent.as_deref());
        while let Some(parent) = cursor {
            self.bone_collapsed.remove(parent);
            cursor = index_of
                .get(parent)
                .and_then(|&i| bones[i].parent.as_deref());
        }
        let row = bone_tree_order(
            bones.len(),
            |i| bones[i].parent.clone(),
            |i| bones[i].name.clone(),
        )
        .iter()
        .position(|&i| i == index);
        if let Some(row) = row {
            self.bone_scroll.scroll_to_item(row);
        }
    }

    /// Bone rows in depth-first tree order, with hierarchy depth resolved
    /// from the frozen `parent` links. The render thread publishes the skeleton
    /// once; `index` stays the skeleton array offset the vertex weights and the
    /// selection/highlight/heat overlays all use.
    ///
    /// `BoneName::ALL` is parent-first but not contiguous: the 30 finger bones
    /// sit after `toe_r` while their parent `hand_l/r` sits much earlier. Listing
    /// in array order and indenting by depth made `thumb_01_l` look like a
    /// sibling of `toe_l`. Rows are therefore emitted by walking the parent
    /// links (`bone_tree_order`), children keeping their relative array order.
    pub(crate) fn bone_rows(&self) -> Vec<BoneRow> {
        let hidden = self
            .hidden_bones
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        let Some(rig) = self.shared_rig.get() else {
            return Vec::new();
        };
        let bones = &rig.skeleton.bones;
        let mut rows = Vec::with_capacity(bones.len());
        for index in bone_tree_order(
            bones.len(),
            |i| bones[i].parent.clone(),
            |i| bones[i].name.clone(),
        ) {
            let bone = &bones[index];
            rows.push(BoneRow {
                index,
                name: bone.name.clone(),
                depth: bone_depth(bones, index),
                deform: bone.deform,
                hidden: hidden.contains(&bone.name),
                parent: bone.parent.clone(),
                has_children: bones
                    .iter()
                    .any(|other| other.parent.as_deref() == Some(bone.name.as_str())),
            });
        }
        rows
    }

    pub(crate) fn set_selected_part(&mut self, id: Option<u32>) {
        let id = id.filter(|value| *value != 0);
        if let Ok(mut guard) = self.selected_part.lock() {
            *guard = id;
        }
        // A click pick reveals the matching tree row and flashes it once.
        // Points that hit empty space clear the selection without a flash.
        self.scene_flash = id.map(|part| (part, Instant::now()));
        if let Some(part) = id {
            // The picked node may sit under a collapsed root; opening it keeps
            // "click in the viewport → see the row" true.
            self.tree_root_open = true;
            let row = self
                .tree_slots()
                .iter()
                .position(|slot| matches!(slot, TreeSlot::Object { id, .. } if *id == part));
            if let Some(row) = row {
                self.scene_scroll.scroll_to_item(row);
            }
        }
    }

    /// Ask the render thread for the component under a window-space point.
    ///
    /// The component-id mask stays on the GPU: only the pixel under the
    /// cursor is sampled, and the answer arrives with the next frame. A point
    /// outside the viewport image resolves immediately, so empty space never
    /// selects anything.
    pub(crate) fn request_pick(&mut self, position: Point<Pixels>) {
        let Some((x, y)) = self.image_pixel(position) else {
            self.pending_pick = None;
            self.set_selected_part(None);
            return;
        };
        let Ok(mut request) = self.pick_request.lock() else {
            return;
        };
        let sequence = request.ask((x as u32, y as u32));
        drop(request);
        self.pending_pick = Some(PendingPick {
            sequence,
            inspect: false,
        });
    }

    /// Apply a pick answer, if it belongs to the request still outstanding.
    ///
    /// The id comes from the same frame the request was rendered with, so a
    /// click always selects what was on screen when it landed. Answers to
    /// superseded requests are dropped rather than applied late.
    pub(crate) fn resolve_pick(&mut self, answer: crate::render::PickAnswer) {
        let Some(pending) = self
            .pending_pick
            .take_if(|pending| pending.sequence == answer.sequence)
        else {
            return;
        };
        if pending.inspect {
            self.vertex_query = Some(answer.sequence);
            return;
        }
        let picked = answer.part_ids.first().copied().filter(|id| *id != 0);
        self.set_selected_part(picked);
    }

    /// Map a window-space click onto the square framebuffer's pixels.
    ///
    /// The panel stretches the framebuffer independently in x/y, so each axis
    /// needs its own scale instead of the old uniform `contain` scale.
    pub(crate) fn image_pixel(&self, click: Point<Pixels>) -> Option<(f32, f32)> {
        let (x0, y0, panel_w, panel_h) = self.image_rect?;
        let x = (click.x.as_f32() - x0) / panel_w.max(1.0) * WIDTH as f32;
        let y = (click.y.as_f32() - y0) / panel_h.max(1.0) * HEIGHT as f32;
        if x < 0.0 || y < 0.0 || x >= WIDTH as f32 || y >= HEIGHT as f32 {
            return None;
        }
        Some((x, y))
    }

    /// Pick the posed bone nearest to the click in screen space.
    pub(crate) fn pick_bone(&self, click: Point<Pixels>) -> Option<usize> {
        let (x0, y0, panel_w, panel_h) = self.image_rect?;
        // Reject clicks outside the panel first, then compare in panel pixels
        // so the hit radius stays circular after the x/y stretch.
        let _ = self.image_pixel(click)?;
        let click_x = click.x.as_f32();
        let click_y = click.y.as_f32();
        let pick_radius = BONE_PICK_RADIUS_PX;
        let rig = self.shared_rig.get()?;
        let camera = *self.camera.lock().ok()?;
        let pose = self.pose.lock().ok()?.clone();
        let joints = compute_joint_matrices(&rig.bind, &pose);
        let aspect = self
            .viewport_aspect
            .lock()
            .map(|guard| *guard)
            .unwrap_or(1.0);
        let view_projection =
            compute_view_projection_aspect(camera, rig.center, rig.radius, aspect);
        let mut best: Option<(usize, f32)> = None;
        for (index, bone) in rig.skeleton.bones.iter().enumerate() {
            let joint = joints.get(index).copied().unwrap_or(Mat4::IDENTITY);
            let posed_head = joint.transform_point3(bone.head);
            let posed_tail = joint.transform_point3(bone.tail);
            // SHA (X,Y,Z) -> GLB scene (X,Y-up,Z-forward).
            let head_scene = Vec3::new(posed_head.x, posed_head.z, -posed_head.y);
            let tail_scene = Vec3::new(posed_tail.x, posed_tail.z, -posed_tail.y);
            let Some((hx, hy, _)) =
                project_to_screen_size(head_scene, view_projection, WIDTH, HEIGHT)
            else {
                continue;
            };
            let Some((tx, ty, _)) =
                project_to_screen_size(tail_scene, view_projection, WIDTH, HEIGHT)
            else {
                continue;
            };
            let hx_panel = x0 + hx as f32 / WIDTH as f32 * panel_w;
            let hy_panel = y0 + hy as f32 / HEIGHT as f32 * panel_h;
            let tx_panel = x0 + tx as f32 / WIDTH as f32 * panel_w;
            let ty_panel = y0 + ty as f32 / HEIGHT as f32 * panel_h;
            let distance =
                point_segment_distance_2d(click_x, click_y, hx_panel, hy_panel, tx_panel, ty_panel);
            if distance < pick_radius
                && best
                    .map(|(_, best_distance)| distance < best_distance)
                    .unwrap_or(true)
            {
                best = Some((index, distance));
            }
        }
        best.map(|(index, _)| index)
    }

    pub(crate) fn orbit_angles(yaw: f32, pitch: f32, dx: f32, dy: f32) -> (f32, f32) {
        (yaw - dx * 0.012, (pitch + dy * 0.012).clamp(-1.2, 1.2))
    }

    pub(crate) fn view_zoom(zoom: f32, delta_y: f32) -> f32 {
        (zoom * (1.0 + delta_y * 0.004)).clamp(0.45, Self::VIEW_MAX_ZOOM)
    }

    pub(crate) fn orbit(&mut self, dx: f32, dy: f32) {
        if let Ok(mut camera) = self.camera.lock() {
            // Screen-space drag: dragging left (dx < 0) must turn the model left,
            // so yaw moves opposite to the pointer delta.
            camera.orthographic = false;
            (camera.yaw, camera.pitch) = Self::orbit_angles(camera.yaw, camera.pitch, dx, dy);
        }
    }

    const VIEW_MAX_ZOOM: f32 = 15.0;
    const VIEW_PAN_LIMIT: f32 = 6.0;

    pub(crate) fn pan(&mut self, dx: f32, dy: f32) {
        if let Ok(mut camera) = self.camera.lock() {
            // Use the displayed panel width, not the framebuffer width, so the
            // drag-to-pan feel follows the stretched image on a wide window.
            let (_, _, shown_w, shown_h) =
                self.image_rect
                    .unwrap_or((0.0, 0.0, WIDTH as f32, HEIGHT as f32));
            let bound = if self.sculpt_camera.is_some() {
                2.0
            } else {
                Self::VIEW_PAN_LIMIT
            };
            camera.pan_x = (camera.pan_x - dx / shown_w.max(1.0) * 0.8284271).clamp(-bound, bound);
            camera.pan_y = (camera.pan_y + dy / shown_h.max(1.0) * 0.8284271).clamp(-bound, bound);
        }
    }

    /// Wheel zoom. With a cursor position (640×640 image pixels) the world
    /// point under the cursor stays put; without one it zooms about the
    /// current view target (screen center).
    pub(crate) fn zoom(&mut self, delta_y: f32, cursor: Option<(f32, f32)>) {
        if let Ok(mut camera) = self.camera.lock() {
            // Raise the zoom-in ceiling so the face / local detail can be inspected up close.
            let previous = camera.zoom;
            let sculpt = self.sculpt_camera.is_some();
            let bound = if sculpt { 16.0 } else { Self::VIEW_PAN_LIMIT };
            camera.zoom = if sculpt {
                (previous * (1.0 + delta_y * 0.001)).clamp(0.45, 40.0)
            } else {
                Self::view_zoom(previous, delta_y)
            };
            let Some((px, py)) = cursor else { return };
            // Camera distance is proportional to 1/zoom, so d/d' = zoom'/zoom.
            let ratio = camera.zoom / previous;
            if (ratio - 1.0).abs() < f32::EPSILON {
                return;
            }
            // Same NDC convention as camera::project_to_screen.
            let ndc_x = (px / WIDTH as f32) * 2.0 - 1.0;
            let ndc_y = 1.0 - (py / HEIGHT as f32) * 2.0;
            // Pan is measured in view-plane widths (camera.rs scales it by
            // 2·tan(fov/2)·distance), so the target moves toward the cursor by
            // its NDC offset times the distance the zoom took away.
            let aspect = self
                .viewport_aspect
                .lock()
                .map(|guard| *guard)
                .unwrap_or(1.0);
            camera.pan_x =
                (camera.pan_x * ratio + ndc_x * aspect * (ratio - 1.0) * 0.5).clamp(-bound, bound);
            camera.pan_y =
                (camera.pan_y * ratio + ndc_y * (ratio - 1.0) * 0.5).clamp(-bound, bound);
        }
    }

    pub(crate) fn set_view(&mut self, yaw: f32, pitch: f32) {
        if let Ok(mut camera) = self.camera.lock() {
            camera.set_axis_view(yaw, pitch);
        }
    }

    pub(crate) fn toggle_fixed_views(&mut self) {
        self.fixed_views = !self.fixed_views;
        if self.fixed_views {
            if let Ok(mut camera) = self.camera.lock() {
                let yaw = (camera.yaw / std::f32::consts::FRAC_PI_2).round()
                    * std::f32::consts::FRAC_PI_2;
                camera.set_axis_view(yaw, 0.0);
            }
            self.drag_origin = None;
        }
    }

    /// Switch the viewport lighting preset and persist the choice so the next
    /// launch restores it. The render thread picks up the shared value on its
    /// next frame via its dirty check.
    pub(crate) fn set_shading_mode(&mut self, mode: ShadingMode) {
        if let Ok(mut guard) = self.shading_mode.lock() {
            *guard = mode;
        }
        if let Err(error) = crate::project::set_shading_mode(mode.as_u32()) {
            self.project_alert = Some(format!("光照预设保存失败。{error:#}"));
        }
        self.light_menu_open = false;
    }

    pub(crate) fn handle_view_key(&mut self, event: &gpui_kit::KeyDownEvent) {
        let key = event.keystroke.key.to_ascii_lowercase();
        self.handle_view_key_named(&key, event.is_held, event.keystroke.modifiers.modified());
    }

    /// Fixed-view number shortcuts, decoupled from GPUI events so the native
    /// child window can reuse them while it has keyboard focus.
    pub(crate) fn handle_view_key_named(&mut self, key: &str, is_held: bool, modified: bool) {
        if !self.fixed_views || is_held || modified {
            return;
        }
        match key.to_ascii_lowercase().as_str() {
            "numpad8" | "kp_8" | "kp8" | "8" => self.set_view(0.0, 0.0),
            "numpad2" | "kp_2" | "kp2" | "2" => self.set_view(std::f32::consts::PI, 0.0),
            "numpad4" | "kp_4" | "kp4" | "4" => self.set_view(std::f32::consts::FRAC_PI_2, 0.0),
            "numpad6" | "kp_6" | "kp6" | "6" => self.set_view(-std::f32::consts::FRAC_PI_2, 0.0),
            "numpad7" | "kp_7" | "kp7" | "7" => self.set_view(0.0, std::f32::consts::FRAC_PI_2),
            "numpad9" | "kp_9" | "kp9" | "9" => self.set_view(0.0, -std::f32::consts::FRAC_PI_2),
            _ => {}
        }
    }
    /// Keep the viewport rect and projection aspect in sync with the window
    /// layout. The whole panel is the image area: the square framebuffer is
    /// stretched to fill it, so wide windows no longer leave side letterboxes.
    pub(crate) fn sync_image_rect(&mut self, window: &Window, cx: &App) {
        let window_size = window.bounds().size;
        let right_w = self.right_panel_width(cx);
        let area_w = (window_size.width - px(right_w)).max(px(1.)).as_f32();
        let area_h = (window_size.height
            - px(TOP_BAR_HEIGHT)
            - px(VIEWPORT_TOOLBAR_HEIGHT)
            - px(STATUS_BAR_HEIGHT))
        .max(px(1.))
        .as_f32();
        let x0 = 0.0;
        let y0 = TOP_BAR_HEIGHT + VIEWPORT_TOOLBAR_HEIGHT;
        let rect = (x0, y0, area_w, area_h);
        if let Ok(mut guard) = self.viewport_aspect.lock() {
            *guard = (area_w / area_h).max(0.05);
        }
        self.image_rect = Some(rect);
        if let Err(error) = self.native_viewport.sync(window, Some(rect)) {
            self.status = format!("Viewport surface: {error}");
        }
        self.sync_view_gizmo_state();
    }

    /// Publish the corner gizmo's visibility, hovered axis and logical scale
    /// to the render thread, and keep the native child-window cursor in sync.
    fn sync_view_gizmo_state(&mut self) {
        let visible = self.sculpt_camera.is_none() && self.image_rect.is_some();
        let panel_scale = self
            .image_rect
            .map(|(_, _, _, height)| height / HEIGHT as f32)
            .filter(|scale| scale.is_finite() && *scale > 0.0)
            .unwrap_or(1.0);
        let hover = if visible { self.gizmo_hover } else { None };
        let state = ViewGizmoState { visible, hover, panel_scale };
        if let Ok(mut guard) = self.view_gizmo_state.lock() {
            *guard = state;
        }
        native_viewport::set_gizmo_cursor(visible && hover.is_some());
    }
    /// Live right inspector width from the resizable split state, in logical
    /// pixels. Falls back to the layout default until the first layout pass
    /// has measured the panels (the default is the panel's initial size, so
    /// the first frame matches the initial layout).
    pub(crate) fn right_panel_width(&self, cx: &App) -> f32 {
        let state = self.panels_state.read(cx);
        let sizes = state.sizes();
        if sizes.len() == 2 && state.container_size() > px(0.) {
            let right = sizes[1].as_f32();
            if right > 0.0 {
                return right;
            }
        }
        RIGHT_PANEL_WIDTH
    }
}

fn point_segment_distance_2d(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let length_squared = dx * dx + dy * dy;
    if length_squared <= 1e-9 {
        return ((px - ax) * (px - ax) + (py - ay) * (py - ay)).sqrt();
    }
    let t = (((px - ax) * dx + (py - ay) * dy) / length_squared).clamp(0.0, 1.0);
    let closest_x = ax + t * dx;
    let closest_y = ay + t * dy;
    ((px - closest_x) * (px - closest_x) + (py - closest_y) * (py - closest_y)).sqrt()
}

/// Depth-first order over the frozen parent links: every bone is followed by
/// its children in array order, so a child never appears under an unrelated
/// previous sibling. Roots (no parent, or a parent missing from `bones`) come
/// first in array order. Cycles or shared parents cannot occur in a frozen
/// skeleton; visited guards keep the walk total regardless.
fn bone_tree_order(
    len: usize,
    parent_of: impl Fn(usize) -> Option<String>,
    name_of: impl Fn(usize) -> String,
) -> Vec<usize> {
    let names: Vec<String> = (0..len).map(name_of).collect();
    let index_of: std::collections::HashMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(index, name)| (name.as_str(), index))
        .collect();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); len];
    let mut roots = Vec::new();
    for index in 0..len {
        match parent_of(index).and_then(|parent| index_of.get(parent.as_str()).copied()) {
            Some(parent) if parent != index => children[parent].push(index),
            _ => roots.push(index),
        }
    }
    let mut order = Vec::with_capacity(len);
    let mut visited = vec![false; len];
    for root in roots {
        let mut stack = vec![root];
        while let Some(index) = stack.pop() {
            if std::mem::replace(&mut visited[index], true) {
                continue;
            }
            order.push(index);
            // Reverse so children pop in array order.
            for child in children[index].iter().rev() {
                stack.push(*child);
            }
        }
    }
    // Defensive tail: a cycle or a self-parent leaves bones unreachable from
    // any root. Keep them listed (after the tree) rather than dropping rows.
    order.extend((0..len).filter(|index| !visited[*index]));
    order
}

/// Depth of a bone in the frozen hierarchy: 0 for root, parent depth + 1 otherwise.
fn bone_depth(bones: &[model_core::skeleton::SkeletonBone], index: usize) -> usize {
    let index_of: std::collections::HashMap<&str, usize> = bones
        .iter()
        .enumerate()
        .map(|(i, bone)| (bone.name.as_str(), i))
        .collect();
    let mut depth = 0usize;
    let mut cursor = bones[index].parent.as_deref();
    // Frozen hierarchy is acyclic; the cap is a defensive guard.
    while let Some(parent) = cursor {
        if depth > bones.len() {
            break;
        }
        depth += 1;
        cursor = index_of
            .get(parent)
            .and_then(|&i| bones[i].parent.as_deref());
    }
    depth
}

#[cfg(test)]
mod bone_tree_tests {
    use super::bone_tree_order;

    /// Mirrors `BoneName::ALL`: parent-first but the fingers sit after `toe_r`.
    #[test]
    fn finger_rows_follow_their_hand_not_the_feet() {
        let names = [
            "hand_l",
            "hand_r",
            "foot_l",
            "toe_l",
            "foot_r",
            "toe_r",
            "thumb_01_l",
            "thumb_02_l",
            "index_01_l",
            "thumb_01_r",
        ];
        let parents = [
            None,
            None,
            None,
            Some("foot_l"),
            None,
            Some("foot_r"),
            Some("hand_l"),
            Some("thumb_01_l"),
            Some("hand_l"),
            Some("hand_r"),
        ];
        let order = bone_tree_order(
            names.len(),
            |i| parents[i].map(str::to_string),
            |i| names[i].to_string(),
        );
        let ordered: Vec<&str> = order.iter().map(|&i| names[i]).collect();
        assert_eq!(
            ordered,
            [
                "hand_l",
                "thumb_01_l",
                "thumb_02_l",
                "index_01_l",
                "hand_r",
                "thumb_01_r",
                "foot_l",
                "toe_l",
                "foot_r",
                "toe_r"
            ]
        );
    }

    #[test]
    fn cyclic_input_still_visits_every_bone_once() {
        let names = ["a", "b", "c"];
        let parents = [Some("b"), Some("a"), None];
        let order = bone_tree_order(
            names.len(),
            |i| parents[i].map(str::to_string),
            |i| names[i].to_string(),
        );
        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..3).collect::<Vec<_>>());
    }
}
