//! Pose-mode controllers (Blender-style): definitions, screen layout, hit
//! testing and pose edits written straight into \`PoseState\`.
//!
//! The same pure functions feed both the GPU overlay (renderer draws these
//! shapes as overlay instances) and the UI (hit testing / drag math), so the
//! picture and the pointer can never disagree. Nothing here touches GPU
//! skinning, export or the probes: every edit lands in the existing
//! \`PoseState\` angles / translations / root scale.
//!
//! Coordinate frame for layouts: **reference pixels** of the 1280×1280
//! framebuffer, y down (the same frame as \`project_to_screen_size\`). Sizes are
//! authored in screen-uniform reference pixels; the horizontal axis is divided
//! by the panel aspect so shapes stay round after the framebuffer is stretched
//! to the viewport (matching the overlay shader's radius convention).

use glam::{Mat3, Mat4, Quat, Vec3};

use crate::config::{HEIGHT, WIDTH};
use super::finger::{
    CURL_SIGN, FIST_DEGREES, OPPOSITION_ABDUCT, OPPOSITION_FLEX, OPPOSITION_SWING, opposition_sign,
};
use super::state::{PoseState, RigBind, compute_joint_matrices};

/// Zoom at or above which the face / hand close-up sets replace the body set
/// (mirrors Blender Rigify's zoom-to-face auto-reveal).
pub const FACE_VIEW_ZOOM: f32 = 2.2;
/// In close-up the palm must sit within this screen radius (reference px) of
/// the view centre — and clearly closer than the head — to win the hand set.
const HAND_FOCUS_RADIUS_PX: f32 = 360.0;
const HAND_FOCUS_MARGIN_PX: f32 = 60.0;
/// Finger controller stroke width / joint radius in reference px.
const FINGER_THICKNESS: f32 = 3.0;

/// Face controllers are only drawn when the zoomed-in face has a reasonable
/// on-screen size; below this eye distance the layout is skipped.
const MIN_EYE_DISTANCE_PX: f32 = 30.0;

/// Screen reference-pixel tolerance added to every hit band.
const HIT_PAD_PX: f32 = 7.0;

/// Gizmo geometry (screen reference pixels around the selected controller).
pub const GIZMO_RING_RADIUS: f32 = 60.0;
pub const GIZMO_ARROW_INNER: f32 = 68.0;
pub const GIZMO_ARROW_OUTER: f32 = 104.0;
const GIZMO_HIT_PAD: f32 = 9.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ControllerGroup {
    Body,
    Face,
    /// Finger chains (both hands; only the on-screen hand is laid out).
    Hand,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ControllerKind {
    /// FK rotation ring (spine / chest / head / COG).
    Ring,
    /// Ground ellipse (root): translate, rotate, scale.
    Ellipse,
    /// IK target box (hands / feet).
    Box,
    /// Facial slider arc (jaw / upper lids / brows).
    Arc,
    /// Eye gaze control: ring + crosshair + movable dot.
    Gaze,
    /// Finger chain (palm-side close-up): polyline through the three
    /// phalanges; drag curls the finger (thumb: vertical = opposition).
    Finger,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ControllerSide {
    Center,
    Left,
    Right,
}

/// One controller in the frozen display table.
#[derive(Debug)]
pub struct ControllerDef {
    pub id: &'static str,
    pub label: &'static str,
    pub group: ControllerGroup,
    pub kind: ControllerKind,
    pub side: ControllerSide,
    /// Primary bone this controller drives (also the selection-sync bone).
    pub bone: &'static str,
    /// Bone whose joint anchors the controller on screen.
    pub anchor_bone: &'static str,
    /// 0 = bone head, 1 = bone tail (lerp factor along the bind segment).
    pub anchor_t: f32,
    pub can_rotate: bool,
    pub can_move: bool,
    pub can_scale: bool,
    /// IK chain (root, mid, end bone) for Box controllers.
    pub ik_chain: Option<[&'static str; 3]>,
}

pub static CONTROLLERS: [ControllerDef; 27] = [
    ControllerDef { id: "root", label: "root", group: ControllerGroup::Body, kind: ControllerKind::Ellipse, side: ControllerSide::Center, bone: "root", anchor_bone: "root", anchor_t: 0.0, can_rotate: true, can_move: true, can_scale: true, ik_chain: None },
    ControllerDef { id: "cog", label: "骨盆 · COG", group: ControllerGroup::Body, kind: ControllerKind::Ring, side: ControllerSide::Center, bone: "pelvis", anchor_bone: "pelvis", anchor_t: 0.0, can_rotate: true, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "spine_01", label: "腰 · spine_01", group: ControllerGroup::Body, kind: ControllerKind::Ring, side: ControllerSide::Center, bone: "spine_01", anchor_bone: "spine_01", anchor_t: 0.0, can_rotate: true, can_move: false, can_scale: false, ik_chain: None },
    ControllerDef { id: "spine_02", label: "背 · spine_02", group: ControllerGroup::Body, kind: ControllerKind::Ring, side: ControllerSide::Center, bone: "spine_02", anchor_bone: "spine_02", anchor_t: 0.0, can_rotate: true, can_move: false, can_scale: false, ik_chain: None },
    ControllerDef { id: "chest", label: "胸 · chest", group: ControllerGroup::Body, kind: ControllerKind::Ring, side: ControllerSide::Center, bone: "chest", anchor_bone: "chest", anchor_t: 0.0, can_rotate: true, can_move: false, can_scale: false, ik_chain: None },
    ControllerDef { id: "head", label: "头 · head", group: ControllerGroup::Body, kind: ControllerKind::Ring, side: ControllerSide::Center, bone: "head", anchor_bone: "head", anchor_t: 0.45, can_rotate: true, can_move: false, can_scale: false, ik_chain: None },
    ControllerDef { id: "hand_l", label: "手 IK · 左", group: ControllerGroup::Body, kind: ControllerKind::Box, side: ControllerSide::Left, bone: "hand_l", anchor_bone: "hand_l", anchor_t: 0.0, can_rotate: true, can_move: true, can_scale: false, ik_chain: Some(["upper_arm_l", "forearm_l", "hand_l"]) },
    ControllerDef { id: "hand_r", label: "手 IK · 右", group: ControllerGroup::Body, kind: ControllerKind::Box, side: ControllerSide::Right, bone: "hand_r", anchor_bone: "hand_r", anchor_t: 0.0, can_rotate: true, can_move: true, can_scale: false, ik_chain: Some(["upper_arm_r", "forearm_r", "hand_r"]) },
    ControllerDef { id: "foot_l", label: "脚 IK · 左", group: ControllerGroup::Body, kind: ControllerKind::Box, side: ControllerSide::Left, bone: "foot_l", anchor_bone: "foot_l", anchor_t: 0.5, can_rotate: true, can_move: true, can_scale: false, ik_chain: Some(["thigh_l", "shin_l", "foot_l"]) },
    ControllerDef { id: "foot_r", label: "脚 IK · 右", group: ControllerGroup::Body, kind: ControllerKind::Box, side: ControllerSide::Right, bone: "foot_r", anchor_bone: "foot_r", anchor_t: 0.5, can_rotate: true, can_move: true, can_scale: false, ik_chain: Some(["thigh_r", "shin_r", "foot_r"]) },
    ControllerDef { id: "jaw", label: "下颌 · jaw", group: ControllerGroup::Face, kind: ControllerKind::Arc, side: ControllerSide::Center, bone: "jaw", anchor_bone: "jaw", anchor_t: 1.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "eye_l", label: "眼 · L", group: ControllerGroup::Face, kind: ControllerKind::Gaze, side: ControllerSide::Left, bone: "eye_l", anchor_bone: "eye_l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "eye_r", label: "眼 · R", group: ControllerGroup::Face, kind: ControllerKind::Gaze, side: ControllerSide::Right, bone: "eye_r", anchor_bone: "eye_r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "lid_upper_l", label: "上睑 · L", group: ControllerGroup::Face, kind: ControllerKind::Arc, side: ControllerSide::Left, bone: "lid_upper_l", anchor_bone: "eye_l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "lid_upper_r", label: "上睑 · R", group: ControllerGroup::Face, kind: ControllerKind::Arc, side: ControllerSide::Right, bone: "lid_upper_r", anchor_bone: "eye_r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "brow_l", label: "眉 · L", group: ControllerGroup::Face, kind: ControllerKind::Arc, side: ControllerSide::Left, bone: "brow_l", anchor_bone: "eye_l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "brow_r", label: "眉 · R", group: ControllerGroup::Face, kind: ControllerKind::Arc, side: ControllerSide::Right, bone: "brow_r", anchor_bone: "eye_r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "thumb_l", label: "拇指 · 左", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Left, bone: "thumb_01_l", anchor_bone: "thumb_01_l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "index_l", label: "食指 · 左", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Left, bone: "index_01_l", anchor_bone: "index_01_l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "middle_l", label: "中指 · 左", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Left, bone: "middle_01_l", anchor_bone: "middle_01_l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "ring_l", label: "无名指 · 左", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Left, bone: "ring_01_l", anchor_bone: "ring_01_l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "pinky_l", label: "小指 · 左", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Left, bone: "pinky_01_l", anchor_bone: "pinky_01_l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "thumb_r", label: "拇指 · 右", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Right, bone: "thumb_01_r", anchor_bone: "thumb_01_r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "index_r", label: "食指 · 右", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Right, bone: "index_01_r", anchor_bone: "index_01_r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "middle_r", label: "中指 · 右", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Right, bone: "middle_01_r", anchor_bone: "middle_01_r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "ring_r", label: "无名指 · 右", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Right, bone: "ring_01_r", anchor_bone: "ring_01_r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "pinky_r", label: "小指 · 右", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Right, bone: "pinky_01_r", anchor_bone: "pinky_01_r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
];

/// Finger bone chains per hand: [side][finger], side 0 = left, 1 = right,
/// finger 0 = thumb, 1..4 = index..pinky.
pub static FINGER_BONES: [[[&str; 3]; 5]; 2] = [
    [
        ["thumb_01_l", "thumb_02_l", "thumb_03_l"],
        ["index_01_l", "index_02_l", "index_03_l"],
        ["middle_01_l", "middle_02_l", "middle_03_l"],
        ["ring_01_l", "ring_02_l", "ring_03_l"],
        ["pinky_01_l", "pinky_02_l", "pinky_03_l"],
    ],
    [
        ["thumb_01_r", "thumb_02_r", "thumb_03_r"],
        ["index_01_r", "index_02_r", "index_03_r"],
        ["middle_01_r", "middle_02_r", "middle_03_r"],
        ["ring_01_r", "ring_02_r", "ring_03_r"],
        ["pinky_01_r", "pinky_02_r", "pinky_03_r"],
    ],
];

/// (side, finger) slot of a hand controller; None for other groups.
pub fn finger_slot(def: &ControllerDef) -> Option<(usize, usize)> {
    if def.group != ControllerGroup::Hand {
        return None;
    }
    for side in 0..2 {
        for finger in 0..5 {
            if def.bone == FINGER_BONES[side][finger][0] {
                return Some((side, finger));
            }
        }
    }
    None
}

fn finger_bones_of(bone: &str) -> Option<[&'static str; 3]> {
    for side in 0..2 {
        for finger in 0..5 {
            if FINGER_BONES[side][finger][0] == bone {
                return Some(FINGER_BONES[side][finger]);
            }
        }
    }
    None
}

pub fn controller_by_id(id: &str) -> Option<&'static ControllerDef> {
    CONTROLLERS.iter().find(|def| def.id == id)
}

pub fn controllers_in_group(group: ControllerGroup) -> impl Iterator<Item = &'static ControllerDef> {
    CONTROLLERS.iter().filter(move |def| def.group == group)
}

/// Normalised face controller values (the slider handles).
///
/// Body controllers are read back from \`PoseState\` directly; face controllers
/// keep their own normalised value so the slider mapping stays exact and
/// reversible (jaw 0..1, blink 0..1, brow -1..1, gaze yaw/pitch -1..1).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct ControllerValues {
    pub jaw: f32,
    pub blink_l: f32,
    pub blink_r: f32,
    /// -1 = pressed down (frown), 0 = neutral, +1 = raised.
    pub brow_l: f32,
    pub brow_r: f32,
    /// [yaw, pitch] in -1..1; +yaw looks to screen right (+X SHA), +pitch down.
    pub gaze_l: [f32; 2],
    pub gaze_r: [f32; 2],
    /// Finger curl 0..1 per hand: [side][finger], side 0 = left, 1 = right,
    /// finger 0 = thumb, 1..4 = index..pinky (1.0 = the verified fist pose).
    pub finger_curl: [[f32; 5]; 2],
    /// Thumb opposition (swing across the palm) 0..1 per hand: [left, right].
    pub thumb_opposition: [f32; 2],
}

/// Pose-mode overlay state shared between the UI thread and the render thread.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct PoseOverlayState {
    /// True while the app is in pose mode.
    pub active: bool,
    /// Hide the 60-bone skeleton overlay (pose mode, "显示骨骼" unchecked).
    pub hide_skeleton: bool,
    pub group: ControllerGroup,
    pub selected: Option<&'static str>,
    pub hovered: Option<&'static str>,
    pub values: ControllerValues,
}

impl Default for ControllerGroup {
    fn default() -> Self { ControllerGroup::Body }
}

/// Screen form of one controller in reference-pixel space (see module docs).
#[derive(Clone, Copy, Debug)]
pub enum ControllerForm {
    /// Circle/ellipse outline. \`rx\` / \`ry\` are screen reference-pixel radii.
    Ring { center: [f32; 2], rx: f32, ry: f32, thickness: f32 },
    /// Alias of Ring kept separate for hit-testing intent (root floor ellipse).
    Ellipse { center: [f32; 2], rx: f32, ry: f32, thickness: f32 },
    Box { center: [f32; 2], half_w: f32, half_h: f32, thickness: f32 },
    Arc { center: [f32; 2], radius: f32, start_deg: f32, end_deg: f32, thickness: f32 },
    Gaze { center: [f32; 2], radius: f32, dot_offset: [f32; 2], thickness: f32 },
    /// Finger chain in reference px: joint 0..2 = phalanx heads, 3 = tip.
    Finger { points: [[f32; 2]; 4], thickness: f32 },
}

impl ControllerForm {
    pub fn center(&self) -> [f32; 2] {
        match self {
            ControllerForm::Ring { center, .. }
            | ControllerForm::Ellipse { center, .. }
            | ControllerForm::Box { center, .. }
            | ControllerForm::Arc { center, .. }
            | ControllerForm::Gaze { center, .. } => *center,
            ControllerForm::Finger { points, .. } => [
                (points[0][0] + points[1][0] + points[2][0] + points[3][0]) * 0.25,
                (points[0][1] + points[1][1] + points[2][1] + points[3][1]) * 0.25,
            ],
        }
    }
}

#[derive(Clone, Debug)]
pub struct ControllerLayout {
    pub id: &'static str,
    pub def: &'static ControllerDef,
    pub form: ControllerForm,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GizmoHit {
    Rotate,
    MoveRight,
    MoveUp,
}

fn sha_to_scene(point: Vec3) -> Vec3 {
    Vec3::new(point.x, point.z, -point.y)
}

/// Project a SHA-space point into the 1280² reference pixel frame.
/// Returns (x_ref, y_ref, ndc_z).
fn project_px(view_projection: Mat4, point_sha: Vec3) -> Option<(f32, f32, f32)> {
    let clip = view_projection * sha_to_scene(point_sha).extend(1.0);
    if clip.w <= 0.0 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    if ndc.x.abs() > 1.3 || ndc.y.abs() > 1.3 {
        return None;
    }
    let x = (ndc.x * 0.5 + 0.5) * WIDTH as f32;
    let y = (1.0 - (ndc.y * 0.5 + 0.5)) * HEIGHT as f32;
    Some((x, y, ndc.z))
}

/// Posed world position (SHA) of a controller's anchor point.
pub fn controller_anchor(
    bind: &RigBind,
    joints: &[Mat4],
    def: &ControllerDef,
) -> Option<Vec3> {
    let index = bind.bone_index(def.anchor_bone)?;
    let joint = joints.get(index).copied().unwrap_or(Mat4::IDENTITY);
    let head = bind.bone_head(index);
    let tail = bind.bone_tail(index);
    Some(joint.transform_point3(head.lerp(tail, def.anchor_t)))
}

/// Camera basis in SHA space: (right, up, toward camera).
pub fn camera_basis_sha(yaw: f32, pitch: f32) -> (Vec3, Vec3, Vec3) {
    let direction = Vec3::new(
        yaw.sin() * pitch.cos(),
        pitch.sin(),
        yaw.cos() * pitch.cos(),
    );
    let world_up = if direction.dot(Vec3::Y).abs() > 0.98 { Vec3::Z } else { Vec3::Y };
    let right = world_up.cross(direction).normalize_or_zero();
    let up = direction.cross(right).normalize_or_zero();
    let to_sha = |v: Vec3| Vec3::new(v.x, -v.z, v.y);
    (to_sha(right), to_sha(up), to_sha(direction))
}

/// SHA-space axis whose positive right-handed rotation turns clockwise on
/// screen (the default axis of the R rotate modal).
pub fn camera_screen_rotation_axis_sha(yaw: f32, pitch: f32) -> Vec3 {
    -camera_basis_sha(yaw, pitch).2
}

/// Pick the controller set for the current camera: body when zoomed out,
/// otherwise face or the hand whose palm sits closest to the view centre.
/// A hand must be inside HAND_FOCUS_RADIUS_PX and clearly nearer than the
/// head, so zooming about the torso keeps showing the face set.
pub fn focus_controller_group(
    bind: &RigBind,
    pose: &PoseState,
    view_projection: Mat4,
    aspect: f32,
    zoom: f32,
) -> (ControllerGroup, Option<ControllerSide>) {
    if zoom < FACE_VIEW_ZOOM {
        return (ControllerGroup::Body, None);
    }
    let aspect = aspect.max(0.05);
    let joints = compute_joint_matrices(bind, pose);
    let center = [WIDTH as f32 * 0.5, HEIGHT as f32 * 0.5];
    let px_distance = |px: (f32, f32, f32)| ((px.0 - center[0]) * aspect).hypot(px.1 - center[1]);
    let anchor_px = |bone: &str, t: f32| -> Option<(f32, f32, f32)> {
        let index = bind.bone_index(bone)?;
        let joint = joints.get(index).copied().unwrap_or(Mat4::IDENTITY);
        let point = joint.transform_point3(bind.bone_head(index).lerp(bind.bone_tail(index), t));
        project_px(view_projection, point)
    };
    let face_dist = anchor_px("head", 0.42).map(px_distance).unwrap_or(f32::INFINITY);
    let hand_l = anchor_px("hand_l", 0.55).map(px_distance);
    let hand_r = anchor_px("hand_r", 0.55).map(px_distance);
    let (hand_dist, side) = match (hand_l, hand_r) {
        (Some(l), Some(r)) => {
            if l <= r { (l, ControllerSide::Left) } else { (r, ControllerSide::Right) }
        }
        (Some(l), None) => (l, ControllerSide::Left),
        (None, Some(r)) => (r, ControllerSide::Right),
        (None, None) => (f32::INFINITY, ControllerSide::Center),
    };
    if side != ControllerSide::Center
        && hand_dist <= HAND_FOCUS_RADIUS_PX
        && hand_dist + HAND_FOCUS_MARGIN_PX < face_dist
    {
        (ControllerGroup::Hand, Some(side))
    } else {
        (ControllerGroup::Face, None)
    }
}

/// Projected screen-uniform length (reference px, aspect-corrected) of one
/// finger chain; scales drag sensitivity so a full curl takes a consistent
/// fraction of the finger on screen.
pub fn finger_length_px(
    bind: &RigBind,
    pose: &PoseState,
    view_projection: Mat4,
    aspect: f32,
    bone: &str,
) -> Option<f32> {
    let segments = finger_bones_of(bone)?;
    let aspect = aspect.max(0.05);
    let joints = compute_joint_matrices(bind, pose);
    let mut points = [[0.0_f32; 2]; 4];
    for (index, point) in points.iter_mut().enumerate() {
        let bone_index = bind.bone_index(segments[index.min(2)])?;
        let local = if index < 3 {
            bind.bone_head(bone_index)
        } else {
            bind.bone_tail(bone_index)
        };
        let world = joints
            .get(bone_index)
            .copied()
            .unwrap_or(Mat4::IDENTITY)
            .transform_point3(local);
        let (x, y, _) = project_px(view_projection, world)?;
        *point = [x, y];
    }
    let mut length = 0.0;
    for index in 1..4 {
        let dx = (points[index][0] - points[index - 1][0]) * aspect;
        let dy = points[index][1] - points[index - 1][1];
        length += dx.hypot(dy);
    }
    (length > 1.0).then_some(length)
}

/// On-screen eye separation in screen reference pixels, used to scale the
/// face controllers. \`None\` when neither eye projects onto the screen.
pub fn face_scale_px(
    bind: &RigBind,
    pose: &PoseState,
    view_projection: Mat4,
    aspect: f32,
) -> Option<f32> {
    let joints = compute_joint_matrices(bind, pose);
    let eye_l = bind.bone_index("eye_l")?;
    let eye_r = bind.bone_index("eye_r")?;
    let left = joints[eye_l].transform_point3(bind.bone_head(eye_l));
    let right = joints[eye_r].transform_point3(bind.bone_head(eye_r));
    let (lx, ly, _) = project_px(view_projection, left)?;
    let (rx, ry, _) = project_px(view_projection, right)?;
    let distance = ((lx - rx) * aspect).hypot(ly - ry);
    (distance >= MIN_EYE_DISTANCE_PX).then_some(distance)
}

/// Build the screen layout of every controller in \`group\`.
pub fn layout_controllers(
    bind: &RigBind,
    pose: &PoseState,
    view_projection: Mat4,
    aspect: f32,
    group: ControllerGroup,
    values: &ControllerValues,
) -> Vec<ControllerLayout> {
    let aspect = aspect.max(0.05);
    let joints = compute_joint_matrices(bind, pose);
    let mut layouts = Vec::with_capacity(27);
    let mut face_scale: Option<f32> = None;
    for def in controllers_in_group(group) {
        match group {
            ControllerGroup::Body => {
                let Some(world) = controller_anchor(bind, &joints, def) else { continue };
                let Some((cx, cy, _)) = project_px(view_projection, world) else { continue };
                let center = [cx, cy];
                let form = match def.kind {
                    ControllerKind::Ellipse => ControllerForm::Ellipse {
                        center, rx: 80.0, ry: 16.0, thickness: 2.3,
                    },
                    ControllerKind::Ring => {
                        let radius = match def.id {
                            "head" => 44.0,
                            "chest" => 24.0,
                            "cog" => 22.0,
                            _ => 20.0,
                        };
                        ControllerForm::Ring { center, rx: radius, ry: radius, thickness: 2.2 }
                    }
                    ControllerKind::Box => {
                        let (half_w, half_h) = match def.id {
                            "hand_l" | "hand_r" => (24.0, 17.0),
                            _ => (19.0, 26.0),
                        };
                        ControllerForm::Box { center, half_w, half_h, thickness: 2.2 }
                    }
                    _ => continue,
                };
                layouts.push(ControllerLayout { id: def.id, def, form });
            }
            ControllerGroup::Face => {
                let scale = match face_scale {
                    Some(scale) => scale,
                    None => {
                        face_scale = face_scale_px(bind, pose, view_projection, aspect);
                        match face_scale {
                            Some(scale) => scale,
                            None => return Vec::new(),
                        }
                    }
                };
                let u = scale;
                let form = match def.id {
                    "jaw" => {
                        let Some(world) = controller_anchor(bind, &joints, def) else { continue };
                        let Some((cx, cy, _)) = project_px(view_projection, world) else { continue };
                        ControllerForm::Arc {
                            center: [cx, cy],
                            radius: 0.95 * u,
                            start_deg: 50.0,
                            end_deg: 130.0,
                            thickness: 0.055 * u,
                        }
                    }
                    "eye_l" | "eye_r" => {
                        let Some(world) = controller_anchor(bind, &joints, def) else { continue };
                        let Some((cx, cy, _)) = project_px(view_projection, world) else { continue };
                        let gaze = if def.id == "eye_l" { values.gaze_l } else { values.gaze_r };
                        let radius = 0.27 * u;
                        ControllerForm::Gaze {
                            center: [cx, cy],
                            radius,
                            dot_offset: [gaze[0] * 0.62 * radius, gaze[1] * 0.62 * radius],
                            thickness: 0.034 * u,
                        }
                    }
                    "lid_upper_l" | "lid_upper_r" => {
                        let Some(world) = controller_anchor(bind, &joints, def) else { continue };
                        let Some((cx, cy, _)) = project_px(view_projection, world) else { continue };
                        ControllerForm::Arc {
                            center: [cx, cy],
                            radius: 0.45 * u,
                            start_deg: 202.0,
                            end_deg: 338.0,
                            thickness: 0.04 * u,
                        }
                    }
                    "brow_l" | "brow_r" => {
                        let Some(world) = controller_anchor(bind, &joints, def) else { continue };
                        let Some((cx, cy, _)) = project_px(view_projection, world) else { continue };
                        ControllerForm::Arc {
                            center: [cx, cy],
                            radius: 0.66 * u,
                            start_deg: 212.0,
                            end_deg: 328.0,
                            thickness: 0.045 * u,
                        }
                    }
                    _ => continue,
                };
                layouts.push(ControllerLayout { id: def.id, def, form });
            }
            ControllerGroup::Hand => {
                let Some(segments) = finger_bones_of(def.bone) else { continue };
                let mut points = [[0.0_f32; 2]; 4];
                let mut visible = true;
                for (index, point) in points.iter_mut().enumerate() {
                    let bone = segments[index.min(2)];
                    let Some(bone_index) = bind.bone_index(bone) else { visible = false; break };
                    let local = if index < 3 {
                        bind.bone_head(bone_index)
                    } else {
                        bind.bone_tail(bone_index)
                    };
                    let world = joints
                        .get(bone_index)
                        .copied()
                        .unwrap_or(Mat4::IDENTITY)
                        .transform_point3(local);
                    match project_px(view_projection, world) {
                        Some((x, y, _)) => *point = [x, y],
                        None => { visible = false; break; }
                    }
                }
                if !visible {
                    continue;
                }
                layouts.push(ControllerLayout {
                    id: def.id,
                    def,
                    form: ControllerForm::Finger { points, thickness: FINGER_THICKNESS },
                });
            }
        }
    }
    layouts
}

fn arc_point(center: [f32; 2], radius: f32, degrees: f32, aspect: f32) -> [f32; 2] {
    let angle = degrees.to_radians();
    [
        center[0] + (radius * angle.cos()) / aspect,
        center[1] + radius * angle.sin(),
    ]
}

/// Distance from \`point\` (reference px) to an arc segment, in screen px.
fn distance_to_arc(center: [f32; 2], radius: f32, start_deg: f32, end_deg: f32, point: [f32; 2], aspect: f32) -> f32 {
    let xr = (point[0] - center[0]) * aspect;
    let yr = point[1] - center[1];
    let mut angle = yr.atan2(xr).to_degrees();
    if angle < 0.0 {
        angle += 360.0;
    }
    let (start, end) = (start_deg.min(end_deg), start_deg.max(end_deg));
    if angle >= start && angle <= end {
        (xr.hypot(yr) - radius).abs()
    } else {
        let p0 = arc_point(center, radius, start, aspect);
        let p1 = arc_point(center, radius, end, aspect);
        let d0 = ((point[0] - p0[0]) * aspect).hypot(point[1] - p0[1]);
        let d1 = ((point[0] - p1[0]) * aspect).hypot(point[1] - p1[1]);
        d0.min(d1)
    }
}

fn point_segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [p[0] - a[0], p[1] - a[1]];
    let len_sq = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len_sq > 1e-6 {
        ((ap[0] * ab[0] + ap[1] * ab[1]) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let closest = [a[0] + ab[0] * t, a[1] + ab[1] * t];
    (p[0] - closest[0]).hypot(p[1] - closest[1])
}

/// Normalised hit score for one form; \`<= 1.0\` means the point is on it
/// (smaller wins when several controllers overlap).
fn hit_score(form: &ControllerForm, point: [f32; 2], aspect: f32) -> f32 {
    let c = form.center();
    let xr = (point[0] - c[0]) * aspect;
    let yr = point[1] - c[1];
    match *form {
        ControllerForm::Ring { rx, ry, thickness, .. }
        | ControllerForm::Ellipse { rx, ry, thickness, .. } => {
            let radius = ry.max(1.0);
            let band = thickness + HIT_PAD_PX;
            let rx = rx.max(1.0);
            // Elliptical distance from the ellipse boundary: scale to a circle.
            let scaled = ((xr / rx).powi(2) + (yr / ry).powi(2)).sqrt();
            let radial = (scaled * radius - radius).abs(); // ≈ px distance to boundary
            if radial <= band {
                radial / band
            } else if scaled * radius < radius {
                // Inside the ring: grab-able disc, weaker than a direct hit.
                1.0 + (radius - scaled * radius) / radius.max(1.0) * 2.0
            } else {
                f32::INFINITY
            }
        }
        ControllerForm::Box { half_w, half_h, thickness, .. } => {
            let pad = thickness + HIT_PAD_PX;
            let dx = (xr.abs() - half_w).max(0.0);
            let dy = (yr.abs() - half_h).max(0.0);
            let outside = dx.hypot(dy);
            if outside <= pad {
                outside / pad
            } else {
                f32::INFINITY
            }
        }
        ControllerForm::Arc { radius, start_deg, end_deg, thickness, .. } => {
            let band = thickness + HIT_PAD_PX;
            let d = distance_to_arc(c, radius, start_deg, end_deg, point, aspect);
            if d <= band { d / band } else { f32::INFINITY }
        }
        ControllerForm::Gaze { radius, thickness, .. } => {
            let band = thickness + HIT_PAD_PX;
            let r = xr.hypot(yr);
            if r <= radius + band { r / (radius + band) } else { f32::INFINITY }
        }
        ControllerForm::Finger { points, thickness } => {
            let band = thickness + HIT_PAD_PX;
            let p = [point[0] * aspect, point[1]];
            let mut best = f32::INFINITY;
            for index in 1..4 {
                let a = [points[index - 1][0] * aspect, points[index - 1][1]];
                let b = [points[index][0] * aspect, points[index][1]];
                best = best.min(point_segment_distance(p, a, b));
            }
            if best <= band { best / band } else { f32::INFINITY }
        }
    }
}

/// Topmost controller under a reference-pixel point, if any.
pub fn hit_test_controllers(layouts: &[ControllerLayout], point: [f32; 2], aspect: f32) -> Option<&'static str> {
    let aspect = aspect.max(0.05);
    let mut best: Option<(&'static str, f32)> = None;
    for layout in layouts {
        let score = hit_score(&layout.form, point, aspect);
        if !score.is_finite() || score > 3.0 {
            continue;
        }
        if best.map_or(true, |(_, current)| score < current) {
            best = Some((layout.id, score));
        }
    }
    best.map(|(id, _)| id)
}

/// Gizmo part under a reference-pixel point for the selected controller.
pub fn hit_test_gizmo(
    layouts: &[ControllerLayout],
    selected: &str,
    point: [f32; 2],
    aspect: f32,
) -> Option<GizmoHit> {
    let layout = layouts.iter().find(|layout| layout.id == selected)?;
    let def = layout.def;
    let c = layout.form.center();
    let xr = (point[0] - c[0]) * aspect.max(0.05);
    let yr = point[1] - c[1];
    let r = xr.hypot(yr);
    if def.can_rotate && (r - GIZMO_RING_RADIUS).abs() <= GIZMO_HIT_PAD {
        return Some(GizmoHit::Rotate);
    }
    if def.can_move {
        if def.group == ControllerGroup::Body
            && yr.abs() <= GIZMO_HIT_PAD
            && xr >= GIZMO_ARROW_INNER - GIZMO_HIT_PAD
            && xr <= GIZMO_ARROW_OUTER + GIZMO_HIT_PAD
        {
            return Some(GizmoHit::MoveRight);
        }
        if xr.abs() <= GIZMO_HIT_PAD
            && yr <= -(GIZMO_ARROW_INNER - GIZMO_HIT_PAD)
            && yr >= -(GIZMO_ARROW_OUTER + GIZMO_HIT_PAD)
        {
            return Some(GizmoHit::MoveUp);
        }
    }
    None
}

fn clamp01(value: f32) -> f32 {
    value.clamp(0.0, 1.0)
}

fn clamp_sym(value: f32) -> f32 {
    value.clamp(-1.0, 1.0)
}

/// Write the face controller values into \`PoseState\` (the existing 7 face
/// bones: jaw, eye_l/r, lid_upper_l/r, brow_l/r). Signs follow the verified
/// \`--face-pose\` / P2-3 probe mapping: jaw opens with −20° on local X plus the
/// condylar slide; lids close around the eye hinge (local Y, mirrored sign);
/// brows sit on local X with the mirrored sign for the right side.
pub fn apply_face_controllers(bind: &RigBind, pose: &mut PoseState, values: &ControllerValues) {
    if let Some(index) = bind.bone_index("jaw") {
        pose.angles[index] = [-20.0 * values.jaw, 0.0, 0.0];
        pose.translations[index] = Vec3::new(0.0, -0.05, -0.01) * values.jaw;
    }
    if let Some(index) = bind.bone_index("lid_upper_l") {
        pose.angles[index] = [0.0, 52.0 * clamp01(values.blink_l), 0.0];
    }
    if let Some(index) = bind.bone_index("lid_upper_r") {
        pose.angles[index] = [0.0, -52.0 * clamp01(values.blink_r), 0.0];
    }
    if let Some(index) = bind.bone_index("brow_l") {
        pose.angles[index] = [25.0 * clamp_sym(values.brow_l), 0.0, 0.0];
    }
    if let Some(index) = bind.bone_index("brow_r") {
        pose.angles[index] = [-25.0 * clamp_sym(values.brow_r), 0.0, 0.0];
    }
    for (name, gaze) in [("eye_l", values.gaze_l), ("eye_r", values.gaze_r)] {
        if let Some(index) = bind.bone_index(name) {
            pose.angles[index] = [0.0; 3];
            let yaw = clamp_sym(gaze[0]) * 30.0_f32.to_radians();
            let pitch_scale: f32 = if gaze[1] >= 0.0 { 25.0 } else { 20.0 };
            let pitch = clamp_sym(gaze[1]) * pitch_scale.to_radians();
            let delta = Mat3::from_rotation_z(yaw) * Mat3::from_rotation_x(pitch);
            pose.apply_world_delta(bind, index, delta);
        }
    }
}

/// Write the finger controller values into PoseState (the 30 finger bones).
/// Reuses the P2-7 probe mapping: local +X hinge, positive angle = curl
/// (FIST_DEGREES at curl 1.0); the thumb adds the probe-verified opposition
/// (local Z swing with the skeleton-measured sign plus local X abduction) and
/// a modest flex that folds the tip inward.
pub fn apply_finger_controllers(bind: &RigBind, pose: &mut PoseState, values: &ControllerValues) {
    for side in 0..2 {
        for finger in 0..5 {
            let segments = FINGER_BONES[side][finger];
            let curl = clamp01(values.finger_curl[side][finger]);
            if finger == 0 {
                let opposition = clamp01(values.thumb_opposition[side]);
                let swing_sign = opposition_sign(bind, side == 0);
                let thumb_angles = [
                    [
                        OPPOSITION_ABDUCT * CURL_SIGN * opposition + 15.0 * CURL_SIGN * curl,
                        0.0,
                        OPPOSITION_SWING * swing_sign * opposition,
                    ],
                    [
                        OPPOSITION_FLEX[0] * CURL_SIGN * opposition + 30.0 * CURL_SIGN * curl,
                        0.0,
                        0.0,
                    ],
                    [
                        OPPOSITION_FLEX[1] * CURL_SIGN * opposition + 35.0 * CURL_SIGN * curl,
                        0.0,
                        0.0,
                    ],
                ];
                for (segment, angles) in segments.iter().zip(thumb_angles) {
                    if let Some(index) = bind.bone_index(segment) {
                        pose.angles[index] = angles;
                    }
                }
            } else {
                for (segment, degree) in segments.iter().zip(FIST_DEGREES) {
                    if let Some(index) = bind.bone_index(segment) {
                        pose.angles[index] = [degree * CURL_SIGN * curl, 0.0, 0.0];
                    }
                }
            }
        }
    }
}

/// Two-bone analytic IK in SHA space. \`pose\` must start from the state whose
/// elbow/knee bend plane should be preserved (the modal snapshot). Rotates the
/// root and mid bones so the end bone's head reaches \`target\` (clamped to the
/// chain reach). \`default_pole\` picks the bend direction when the current
/// chain is straight (arms bend back +Y, knees bend forward −Y).
pub fn solve_two_bone_ik(
    bind: &RigBind,
    pose: &mut PoseState,
    chain: [&str; 3],
    target: Vec3,
    default_pole: Vec3,
) {
    let (Some(root), Some(mid), Some(end)) = (
        bind.bone_index(chain[0]),
        bind.bone_index(chain[1]),
        bind.bone_index(chain[2]),
    ) else { return };
    let l1 = (bind.bone_head(mid) - bind.bone_head(root)).length();
    let l2 = (bind.bone_head(end) - bind.bone_head(mid)).length();
    if l1 <= 1e-5 || l2 <= 1e-5 {
        return;
    }
    let joints = compute_joint_matrices(bind, pose);
    let s = joints[root].transform_point3(bind.bone_head(root));
    let e = joints[mid].transform_point3(bind.bone_head(mid));
    let to_target = target - s;
    let distance = to_target.length();
    if distance <= 1e-5 {
        return;
    }
    let n = to_target / distance;
    let min_reach = ((l1 - l2).abs() + 0.01 * (l1 + l2)).min(l1 + l2 - 0.02 * (l1 + l2));
    let d = distance.clamp(min_reach.max(1e-3), (l1 + l2 - 0.005 * (l1 + l2)).max(min_reach + 1e-3));
    let reach = s + n * d;
    let mut pole = e - s;
    pole -= n * pole.dot(n);
    if pole.length() < 1e-4 || !pole.is_finite() {
        pole = default_pole - n * default_pole.dot(n);
        if pole.length() < 1e-4 {
            pole = Vec3::Z - n * n.z;
        }
    }
    let u = pole.normalize_or_zero();
    let cos_alpha = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
    let sin_alpha = (1.0 - cos_alpha * cos_alpha).max(0.0).sqrt();
    let elbow_target = s + n * (l1 * cos_alpha) + u * (l1 * sin_alpha);

    let from = (e - s).normalize_or_zero();
    let to = (elbow_target - s).normalize_or_zero();
    if from.length() > 0.5 && to.length() > 0.5 {
        let q1 = Quat::from_rotation_arc(from, to);
        pose.apply_world_delta(bind, root, Mat3::from_quat(q1));
    }
    let joints = compute_joint_matrices(bind, pose);
    let e2 = joints[mid].transform_point3(bind.bone_head(mid));
    let t2 = joints[end].transform_point3(bind.bone_head(end));
    let from2 = (t2 - e2).normalize_or_zero();
    let to2 = (reach - e2).normalize_or_zero();
    if from2.length() > 0.5 && to2.length() > 0.5 {
        let q2 = Quat::from_rotation_arc(from2, to2);
        pose.apply_world_delta(bind, mid, Mat3::from_quat(q2));
    }
}

/// Current world position (SHA) of an IK chain's end joint (wrist / ankle).
pub fn ik_end_position(bind: &RigBind, pose: &PoseState, chain: [&str; 3]) -> Option<Vec3> {
    let end = bind.bone_index(chain[2])?;
    let joints = compute_joint_matrices(bind, pose);
    Some(joints[end].transform_point3(bind.bone_head(end)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::{DraftSkeleton, RigStatus, SkeletonBone};

    fn bone(name: &str, parent: Option<&str>, head: Vec3) -> SkeletonBone {
        SkeletonBone {
            name: name.to_string(),
            parent: parent.map(str::to_string),
            head,
            tail: head + Vec3::new(0.0, 0.0, 0.15),
            deform: true,
            axes: Mat3::IDENTITY,
        }
    }

    fn bind_of(bones: Vec<SkeletonBone>) -> RigBind {
        RigBind::build(&DraftSkeleton {
            status: RigStatus::Draft,
            bones,
            character_height: 1.7,
        })
    }

    fn layout(id: &'static str, form: ControllerForm) -> ControllerLayout {
        ControllerLayout { id, def: controller_by_id(id).expect("controller"), form }
    }

    #[test]
    fn controller_table_is_unique_and_split() {
        let mut ids: Vec<&str> = CONTROLLERS.iter().map(|def| def.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 27);
        assert_eq!(controllers_in_group(ControllerGroup::Body).count(), 10);
        assert_eq!(controllers_in_group(ControllerGroup::Face).count(), 7);
        assert_eq!(controllers_in_group(ControllerGroup::Hand).count(), 10);
        assert_eq!(finger_slot(controller_by_id("index_l").expect("index_l")), Some((0, 1)));
        assert_eq!(finger_slot(controller_by_id("thumb_r").expect("thumb_r")), Some((1, 0)));
        assert_eq!(finger_slot(controller_by_id("head").expect("head")), None);
        for def in &CONTROLLERS {
            assert!(crate::config::BoneName::parse(def.bone).is_some(), "{} drives an unknown bone", def.id);
            assert_eq!(controller_by_id(def.id).map(|other| other.id), Some(def.id));
        }
    }

    #[test]
    fn hit_test_ring_boundary_beats_interior_and_misses_outside() {
        let layouts = vec![layout(
            "cog",
            ControllerForm::Ring { center: [640.0, 640.0], rx: 22.0, ry: 22.0, thickness: 2.2 },
        )];
        assert_eq!(hit_test_controllers(&layouts, [662.0, 640.0], 1.0), Some("cog"));
        assert_eq!(hit_test_controllers(&layouts, [640.0, 640.0], 1.0), Some("cog"));
        assert_eq!(hit_test_controllers(&layouts, [700.0, 640.0], 1.0), None);
        // A round ring on screen has an x radius of 22/aspect reference pixels.
        assert_eq!(hit_test_controllers(&layouts, [651.0, 640.0], 2.0), Some("cog"));
        assert_eq!(hit_test_controllers(&layouts, [662.0, 640.0], 2.0), None);
    }

    #[test]
    fn gizmo_hit_test_ring_and_arrows() {
        let layouts = vec![layout(
            "root",
            ControllerForm::Ellipse { center: [600.0, 600.0], rx: 80.0, ry: 16.0, thickness: 2.3 },
        )];
        assert_eq!(hit_test_gizmo(&layouts, "root", [660.0, 600.0], 1.0), Some(GizmoHit::Rotate));
        assert_eq!(hit_test_gizmo(&layouts, "root", [680.0, 600.0], 1.0), Some(GizmoHit::MoveRight));
        assert_eq!(hit_test_gizmo(&layouts, "root", [600.0, 520.0], 1.0), Some(GizmoHit::MoveUp));
        let layouts = vec![layout(
            "chest",
            ControllerForm::Ring { center: [300.0, 300.0], rx: 24.0, ry: 24.0, thickness: 2.2 },
        )];
        assert_eq!(hit_test_gizmo(&layouts, "chest", [360.0, 300.0], 1.0), Some(GizmoHit::Rotate));
        assert_eq!(hit_test_gizmo(&layouts, "chest", [380.0, 300.0], 1.0), None);
        assert_eq!(hit_test_gizmo(&layouts, "chest", [300.0, 220.0], 1.0), None);
    }

    #[test]
    fn face_controllers_write_probe_verified_signs() {
        let bind = bind_of(vec![
            bone("jaw", None, Vec3::new(0.0, -0.25, 5.82)),
            bone("eye_l", None, Vec3::new(0.16, -0.27, 5.96)),
            bone("eye_r", None, Vec3::new(-0.157, -0.27, 5.96)),
            bone("lid_upper_l", None, Vec3::new(0.16, -0.28, 6.05)),
            bone("lid_upper_r", None, Vec3::new(-0.157, -0.28, 6.05)),
            bone("brow_l", None, Vec3::new(0.16, -0.26, 6.25)),
            bone("brow_r", None, Vec3::new(-0.157, -0.26, 6.25)),
        ]);
        let mut pose = PoseState::rest(bind.bone_count());
        let values = ControllerValues {
            jaw: 1.0,
            blink_l: 1.0,
            blink_r: 1.0,
            brow_l: 1.0,
            brow_r: 1.0,
            gaze_l: [0.0, 0.0],
            gaze_r: [0.0, 0.0],
            ..ControllerValues::default()
        };
        apply_face_controllers(&bind, &mut pose, &values);
        let idx = |name: &str| bind.bone_index(name).expect("bone");
        assert_eq!(pose.axis_degrees(idx("jaw"))[0], -20.0);
        assert_eq!(pose.translation(idx("jaw")), Vec3::new(0.0, -0.05, -0.01));
        assert_eq!(pose.axis_degrees(idx("lid_upper_l"))[1], 52.0);
        assert_eq!(pose.axis_degrees(idx("lid_upper_r"))[1], -52.0);
        assert_eq!(pose.axis_degrees(idx("brow_l"))[0], 25.0);
        assert_eq!(pose.axis_degrees(idx("brow_r"))[0], -25.0);

        // Gaze: +yaw looks toward character-left (+X, screen right from the
        // front view); +pitch looks down (-Z in SHA).
        let values = ControllerValues { gaze_l: [1.0, 0.0], gaze_r: [0.0, 1.0], ..values };
        apply_face_controllers(&bind, &mut pose, &values);
        let forward = |name: &str| bind.world_rotation(idx(name), &pose) * Vec3::new(0.0, -1.0, 0.0);
        let left_eye = forward("eye_l");
        assert!(left_eye.x > 0.4, "yaw should turn forward toward +X: {left_eye:?}");
        let right_eye = forward("eye_r");
        assert!(right_eye.z < -0.3, "downward pitch should tilt forward toward -Z: {right_eye:?}");

        // Zero restores every edited channel.
        apply_face_controllers(&bind, &mut pose, &ControllerValues::default());
        for name in ["jaw", "eye_l", "eye_r", "lid_upper_l", "lid_upper_r", "brow_l", "brow_r"] {
            let angles = pose.axis_degrees(idx(name));
            assert!(angles.iter().all(|value| value.abs() < 1e-4), "{name}: {angles:?}");
        }
        assert_eq!(pose.translation(idx("jaw")), Vec3::ZERO);
    }

    #[test]
    fn two_bone_ik_reaches_target_and_clamps_reach() {
        let bind = bind_of(vec![
            bone("upper_arm_l", None, Vec3::new(0.0, 0.0, 1.0)),
            bone("forearm_l", Some("upper_arm_l"), Vec3::new(0.0, 0.0, 0.6)),
            bone("hand_l", Some("forearm_l"), Vec3::new(0.0, 0.0, 0.2)),
        ]);
        let chain = ["upper_arm_l", "forearm_l", "hand_l"];
        let mut pose = PoseState::rest(bind.bone_count());
        let target = Vec3::new(0.15, 0.0, 0.75);
        solve_two_bone_ik(&bind, &mut pose, chain, target, Vec3::new(0.0, 1.0, 0.0));
        let end = ik_end_position(&bind, &pose, chain).expect("end");
        assert!((end - target).length() < 1e-3, "end {end:?} should reach {target:?}");

        // A straight initial chain bends through default_pole.
        let mut pose = PoseState::rest(bind.bone_count());
        solve_two_bone_ik(&bind, &mut pose, chain, Vec3::new(0.0, 0.0, 0.5), Vec3::new(0.0, 1.0, 0.0));
        let mid = bind.bone_index("forearm_l").expect("mid");
        let joints = compute_joint_matrices(&bind, &pose);
        let elbow = joints[mid].transform_point3(bind.bone_head(mid));
        assert!(elbow.y > 0.05, "elbow should bend toward the +Y pole: {elbow:?}");

        // Out-of-reach targets clamp to the chain length (0.796 of 0.8).
        let mut pose = PoseState::rest(bind.bone_count());
        solve_two_bone_ik(&bind, &mut pose, chain, Vec3::new(0.0, 0.0, 4.0), Vec3::new(0.0, 1.0, 0.0));
        let end = ik_end_position(&bind, &pose, chain).expect("end");
        assert!((end - Vec3::new(0.0, 0.0, 1.796)).length() < 0.02, "clamped end: {end:?}");
    }

    #[test]
    fn layout_projects_body_and_face_sets() {
        let bind = bind_of(vec![
            bone("root", None, Vec3::new(0.0, 0.0, -0.49)),
            bone("pelvis", Some("root"), Vec3::new(0.0, 0.0, 0.1)),
            bone("spine_01", Some("pelvis"), Vec3::new(0.0, 0.0, 0.2)),
            bone("spine_02", Some("spine_01"), Vec3::new(0.0, 0.0, 0.3)),
            bone("chest", Some("spine_02"), Vec3::new(0.0, 0.0, 0.4)),
            bone("head", Some("chest"), Vec3::new(0.0, -0.02, 0.5)),
            bone("upper_arm_l", Some("chest"), Vec3::new(0.15, 0.0, 0.45)),
            bone("forearm_l", Some("upper_arm_l"), Vec3::new(0.25, 0.0, 0.45)),
            bone("hand_l", Some("forearm_l"), Vec3::new(0.4, 0.0, 0.45)),
            bone("upper_arm_r", Some("chest"), Vec3::new(-0.15, 0.0, 0.45)),
            bone("forearm_r", Some("upper_arm_r"), Vec3::new(-0.25, 0.0, 0.45)),
            bone("hand_r", Some("forearm_r"), Vec3::new(-0.4, 0.0, 0.45)),
            bone("thigh_l", Some("pelvis"), Vec3::new(0.08, 0.0, 0.05)),
            bone("shin_l", Some("thigh_l"), Vec3::new(0.08, 0.0, -0.2)),
            bone("foot_l", Some("shin_l"), Vec3::new(0.08, -0.01, -0.45)),
            bone("thigh_r", Some("pelvis"), Vec3::new(-0.08, 0.0, 0.05)),
            bone("shin_r", Some("thigh_r"), Vec3::new(-0.08, 0.0, -0.2)),
            bone("foot_r", Some("shin_r"), Vec3::new(-0.08, -0.01, -0.45)),
            bone("jaw", None, Vec3::new(0.0, -0.05, 0.55)),
            bone("eye_l", None, Vec3::new(0.03, -0.06, 0.6)),
            bone("eye_r", None, Vec3::new(-0.03, -0.06, 0.6)),
            bone("lid_upper_l", None, Vec3::new(0.03, -0.065, 0.62)),
            bone("lid_upper_r", None, Vec3::new(-0.03, -0.065, 0.62)),
            bone("brow_l", None, Vec3::new(0.03, -0.06, 0.66)),
            bone("brow_r", None, Vec3::new(-0.03, -0.06, 0.66)),
        ]);
        let pose = PoseState::rest(bind.bone_count());
        let values = ControllerValues::default();
        let body = layout_controllers(&bind, &pose, Mat4::IDENTITY, 1.0, ControllerGroup::Body, &values);
        assert_eq!(
            body.len(),
            10,
            "body layouts: {:?}",
            body.iter().map(|layout| layout.id).collect::<Vec<_>>()
        );
        let face = layout_controllers(&bind, &pose, Mat4::IDENTITY, 1.0, ControllerGroup::Face, &values);
        assert_eq!(
            face.len(),
            7,
            "face layouts: {:?}",
            face.iter().map(|layout| layout.id).collect::<Vec<_>>()
        );
        for item in &face {
            let radius = match item.form {
                ControllerForm::Gaze { radius, .. } | ControllerForm::Arc { radius, .. } => radius,
                other => panic!("face controller must be an arc or gaze: {other:?}"),
            };
            assert!(radius > 5.0, "{} radius {radius}", item.id);
        }
    }

    fn finger_bone(name: &str, parent: Option<&str>, head: Vec3, tail: Vec3) -> SkeletonBone {
        SkeletonBone {
            name: name.to_string(),
            parent: parent.map(str::to_string),
            head,
            tail,
            deform: true,
            axes: Mat3::IDENTITY,
        }
    }

    #[test]
    fn finger_controllers_write_probe_mapping_and_reset() {
        let bind = bind_of(vec![
            finger_bone("thumb_01_l", None, Vec3::new(0.10, 0.02, 0.20), Vec3::new(0.14, 0.0, 0.17)),
            finger_bone("thumb_02_l", Some("thumb_01_l"), Vec3::new(0.14, 0.0, 0.17), Vec3::new(0.17, -0.03, 0.13)),
            finger_bone("thumb_03_l", Some("thumb_02_l"), Vec3::new(0.17, -0.03, 0.13), Vec3::new(0.20, -0.05, 0.10)),
            finger_bone("index_01_l", None, Vec3::new(0.10, 0.01, 0.20), Vec3::new(0.17, 0.01, 0.20)),
            finger_bone("index_02_l", Some("index_01_l"), Vec3::new(0.17, 0.01, 0.20), Vec3::new(0.21, 0.01, 0.20)),
            finger_bone("index_03_l", Some("index_02_l"), Vec3::new(0.21, 0.01, 0.20), Vec3::new(0.25, 0.01, 0.20)),
            finger_bone("pinky_01_l", None, Vec3::new(0.10, 0.10, 0.20), Vec3::new(0.16, 0.11, 0.20)),
            finger_bone("pinky_02_l", Some("pinky_01_l"), Vec3::new(0.16, 0.11, 0.20), Vec3::new(0.20, 0.11, 0.20)),
            finger_bone("pinky_03_l", Some("pinky_02_l"), Vec3::new(0.20, 0.11, 0.20), Vec3::new(0.23, 0.11, 0.20)),
        ]);
        let mut pose = PoseState::rest(bind.bone_count());
        let idx = |name: &str| bind.bone_index(name).expect("bone");
        let mut values = ControllerValues::default();
        values.finger_curl[0][1] = 1.0;
        apply_finger_controllers(&bind, &mut pose, &values);
        assert_eq!(pose.axis_degrees(idx("index_01_l")), [55.0, 0.0, 0.0]);
        assert_eq!(pose.axis_degrees(idx("index_02_l")), [65.0, 0.0, 0.0]);
        assert_eq!(pose.axis_degrees(idx("index_03_l")), [50.0, 0.0, 0.0]);

        // Thumb opposition at 1 reproduces the probe angles (abduct 40 on X,
        // swing +/-55 on Z; 10 deg flex on the two phalanges).
        let mut values = ControllerValues::default();
        values.thumb_opposition[0] = 1.0;
        apply_finger_controllers(&bind, &mut pose, &values);
        let thumb_01 = pose.axis_degrees(idx("thumb_01_l"));
        assert_eq!(thumb_01[0], 40.0);
        assert_eq!(thumb_01[1], 0.0);
        assert_eq!(thumb_01[2].abs(), 55.0);
        assert_eq!(pose.axis_degrees(idx("thumb_02_l")), [10.0, 0.0, 0.0]);
        assert_eq!(pose.axis_degrees(idx("thumb_03_l")), [10.0, 0.0, 0.0]);

        // Thumb curl and opposition add on the hinge axis.
        let mut values = ControllerValues::default();
        values.finger_curl[0][0] = 1.0;
        values.thumb_opposition[0] = 1.0;
        apply_finger_controllers(&bind, &mut pose, &values);
        assert_eq!(pose.axis_degrees(idx("thumb_01_l"))[0], 55.0);
        assert_eq!(pose.axis_degrees(idx("thumb_02_l")), [40.0, 0.0, 0.0]);
        assert_eq!(pose.axis_degrees(idx("thumb_03_l")), [45.0, 0.0, 0.0]);

        apply_finger_controllers(&bind, &mut pose, &ControllerValues::default());
        for name in ["thumb_01_l", "thumb_02_l", "thumb_03_l", "index_01_l", "index_02_l", "index_03_l"] {
            let angles = pose.axis_degrees(idx(name));
            assert!(angles.iter().all(|value| value.abs() < 1e-4), "{name}: {angles:?}");
        }
    }

    #[test]
    fn hand_layout_hit_test_and_focus() {
        let bind = bind_of(vec![
            finger_bone("hand_l", None, Vec3::new(0.10, 0.05, 0.10), Vec3::new(0.17, 0.04, 0.10)),
            finger_bone("thumb_01_l", Some("hand_l"), Vec3::new(0.12, 0.02, 0.12), Vec3::new(0.16, 0.0, 0.10)),
            finger_bone("thumb_02_l", Some("thumb_01_l"), Vec3::new(0.16, 0.0, 0.10), Vec3::new(0.19, -0.02, 0.07)),
            finger_bone("thumb_03_l", Some("thumb_02_l"), Vec3::new(0.19, -0.02, 0.07), Vec3::new(0.21, -0.03, 0.05)),
            finger_bone("index_01_l", Some("hand_l"), Vec3::new(0.13, 0.02, 0.10), Vec3::new(0.19, 0.02, 0.10)),
            finger_bone("index_02_l", Some("index_01_l"), Vec3::new(0.19, 0.02, 0.10), Vec3::new(0.23, 0.02, 0.10)),
            finger_bone("index_03_l", Some("index_02_l"), Vec3::new(0.23, 0.02, 0.10), Vec3::new(0.27, 0.02, 0.10)),
            finger_bone("head", None, Vec3::new(0.0, 0.0, 0.5), Vec3::new(0.0, 0.0, 0.7)),
        ]);
        let pose = PoseState::rest(bind.bone_count());
        let values = ControllerValues::default();
        let layouts = layout_controllers(&bind, &pose, Mat4::IDENTITY, 1.0, ControllerGroup::Hand, &values);
        let ids: Vec<&str> = layouts.iter().map(|item| item.id).collect();
        assert!(ids.contains(&"index_l"), "hand layouts: {ids:?}");
        let index = layouts.iter().find(|item| item.id == "index_l").expect("index");
        let ControllerForm::Finger { points, .. } = index.form else { panic!("finger form") };
        let mid = [(points[2][0] + points[3][0]) * 0.5, (points[2][1] + points[3][1]) * 0.5];
        assert_eq!(hit_test_controllers(&layouts, mid, 1.0), Some("index_l"));
        assert_eq!(hit_test_controllers(&layouts, [mid[0], mid[1] + 80.0], 1.0), None);
        let length = finger_length_px(&bind, &pose, Mat4::IDENTITY, 1.0, "index_01_l").expect("length");
        assert!(length > 50.0, "length {length}");
        let (group, _) = focus_controller_group(&bind, &pose, Mat4::IDENTITY, 1.0, 1.0);
        assert_eq!(group, ControllerGroup::Body);
        let (group, side) = focus_controller_group(&bind, &pose, Mat4::IDENTITY, 1.0, 3.0);
        assert_eq!(group, ControllerGroup::Hand);
        assert_eq!(side, Some(ControllerSide::Left));
    }
}
