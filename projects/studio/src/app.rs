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
mod startup_groups;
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
    pub(crate) ik_sliders: Option<[Entity<SliderState>; 3]>,
    pub(crate) fk_segment: usize,
    pub(crate) fk_sliders: Option<[Entity<SliderState>; 3]>,
    pub(crate) fk_length_sliders: [Option<Entity<SliderState>>; 2],
    pub(crate) fk_toe_sliders: Option<[Entity<SliderState>; 3]>,
    pub(crate) fk_blend_slider: Option<Entity<SliderState>>,
    pub(crate) foot_sliders: Option<[Entity<SliderState>; 5]>,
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
    pub(crate) body_attachments: std::cell::RefCell<Option<model_core::arp::attachments::Editor>>,
    pub(crate) binding_face_tab: bool,
    pub(crate) binding_search: Entity<InputState>,
    pub(crate) binding_query: String,
    pub(crate) binding_scroll: gpui_kit::ScrollHandle,
    pub(crate) drawer_scroll: [gpui_kit::ScrollHandle; 2],
    pub(crate) close_binding_prompt: bool,
    pub(crate) binding_eyes: [bool; 3],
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
    pub(crate) validator_open: bool,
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
    pub(crate) body_attempted: bool,
    pub(crate) bottom: crate::ui::bottom::Bottom,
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

mod startup;

mod selection;

mod picking;

mod camera;
