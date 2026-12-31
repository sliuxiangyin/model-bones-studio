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

pub static CONTROLLERS: [ControllerDef; 30] = [
    ControllerDef { id: "root", label: "root", group: ControllerGroup::Body, kind: ControllerKind::Ellipse, side: ControllerSide::Center, bone: "root.x", anchor_bone: "root.x", anchor_t: 0.0, can_rotate: true, can_move: true, can_scale: true, ik_chain: None },
    ControllerDef { id: "cog", label: "骨盆 · COG", group: ControllerGroup::Body, kind: ControllerKind::Ring, side: ControllerSide::Center, bone: "root.x", anchor_bone: "root.x", anchor_t: 1.0, can_rotate: true, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "spine_01", label: "腰 · spine_01", group: ControllerGroup::Body, kind: ControllerKind::Ring, side: ControllerSide::Center, bone: "spine_01.x", anchor_bone: "spine_01.x", anchor_t: 0.0, can_rotate: true, can_move: false, can_scale: false, ik_chain: None },
    ControllerDef { id: "spine_02", label: "背 · spine_02", group: ControllerGroup::Body, kind: ControllerKind::Ring, side: ControllerSide::Center, bone: "spine_02.x", anchor_bone: "spine_02.x", anchor_t: 0.0, can_rotate: true, can_move: false, can_scale: false, ik_chain: None },
    ControllerDef { id: "chest", label: "胸 · chest", group: ControllerGroup::Body, kind: ControllerKind::Ring, side: ControllerSide::Center, bone: "spine_03.x", anchor_bone: "spine_03.x", anchor_t: 0.0, can_rotate: true, can_move: false, can_scale: false, ik_chain: None },
    ControllerDef { id: "neck", label: "颈 · neck", group: ControllerGroup::Body, kind: ControllerKind::Ring, side: ControllerSide::Center, bone: "neck.x", anchor_bone: "neck.x", anchor_t: 0.35, can_rotate: true, can_move: false, can_scale: false, ik_chain: None },
    ControllerDef { id: "shoulder_l", label: "肩 · 左", group: ControllerGroup::Body, kind: ControllerKind::Ring, side: ControllerSide::Left, bone: "shoulder.l", anchor_bone: "shoulder.l", anchor_t: 0.75, can_rotate: true, can_move: false, can_scale: false, ik_chain: None },
    ControllerDef { id: "shoulder_r", label: "肩 · 右", group: ControllerGroup::Body, kind: ControllerKind::Ring, side: ControllerSide::Right, bone: "shoulder.r", anchor_bone: "shoulder.r", anchor_t: 0.75, can_rotate: true, can_move: false, can_scale: false, ik_chain: None },
    ControllerDef { id: "head", label: "头 · head", group: ControllerGroup::Body, kind: ControllerKind::Ring, side: ControllerSide::Center, bone: "head.x", anchor_bone: "head.x", anchor_t: 0.45, can_rotate: true, can_move: false, can_scale: false, ik_chain: None },
    ControllerDef { id: "hand_l", label: "手 IK · 左", group: ControllerGroup::Body, kind: ControllerKind::Box, side: ControllerSide::Left, bone: "hand.l", anchor_bone: "hand.l", anchor_t: 0.0, can_rotate: true, can_move: true, can_scale: false, ik_chain: Some(["c_arm_twist_offset.l", "forearm_stretch.l", "hand.l"]) },
    ControllerDef { id: "hand_r", label: "手 IK · 右", group: ControllerGroup::Body, kind: ControllerKind::Box, side: ControllerSide::Right, bone: "hand.r", anchor_bone: "hand.r", anchor_t: 0.0, can_rotate: true, can_move: true, can_scale: false, ik_chain: Some(["c_arm_twist_offset.r", "forearm_stretch.r", "hand.r"]) },
    ControllerDef { id: "foot_l", label: "脚 IK · 左", group: ControllerGroup::Body, kind: ControllerKind::Box, side: ControllerSide::Left, bone: "foot.l", anchor_bone: "foot.l", anchor_t: 0.5, can_rotate: true, can_move: true, can_scale: false, ik_chain: Some(["thigh_twist.l", "leg_stretch.l", "foot.l"]) },
    ControllerDef { id: "foot_r", label: "脚 IK · 右", group: ControllerGroup::Body, kind: ControllerKind::Box, side: ControllerSide::Right, bone: "foot.r", anchor_bone: "foot.r", anchor_t: 0.5, can_rotate: true, can_move: true, can_scale: false, ik_chain: Some(["thigh_twist.r", "leg_stretch.r", "foot.r"]) },
    ControllerDef { id: "jaw", label: "下颌 · jaw", group: ControllerGroup::Face, kind: ControllerKind::Arc, side: ControllerSide::Center, bone: "jaw", anchor_bone: "jaw", anchor_t: 1.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "eye_l", label: "眼 · L", group: ControllerGroup::Face, kind: ControllerKind::Gaze, side: ControllerSide::Left, bone: "eye_l", anchor_bone: "eye_l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "eye_r", label: "眼 · R", group: ControllerGroup::Face, kind: ControllerKind::Gaze, side: ControllerSide::Right, bone: "eye_r", anchor_bone: "eye_r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "lid_upper_l", label: "上睑 · L", group: ControllerGroup::Face, kind: ControllerKind::Arc, side: ControllerSide::Left, bone: "lid_upper_l", anchor_bone: "eye_l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "lid_upper_r", label: "上睑 · R", group: ControllerGroup::Face, kind: ControllerKind::Arc, side: ControllerSide::Right, bone: "lid_upper_r", anchor_bone: "eye_r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "brow_l", label: "眉 · L", group: ControllerGroup::Face, kind: ControllerKind::Arc, side: ControllerSide::Left, bone: "brow_l", anchor_bone: "eye_l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "brow_r", label: "眉 · R", group: ControllerGroup::Face, kind: ControllerKind::Arc, side: ControllerSide::Right, bone: "brow_r", anchor_bone: "eye_r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "thumb_l", label: "拇指 · 左", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Left, bone: "thumb1.l", anchor_bone: "thumb1.l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "index_l", label: "食指 · 左", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Left, bone: "index1.l", anchor_bone: "index1.l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "middle_l", label: "中指 · 左", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Left, bone: "middle1.l", anchor_bone: "middle1.l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "ring_l", label: "无名指 · 左", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Left, bone: "ring1.l", anchor_bone: "ring1.l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "pinky_l", label: "小指 · 左", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Left, bone: "pinky1.l", anchor_bone: "pinky1.l", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "thumb_r", label: "拇指 · 右", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Right, bone: "thumb1.r", anchor_bone: "thumb1.r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "index_r", label: "食指 · 右", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Right, bone: "index1.r", anchor_bone: "index1.r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "middle_r", label: "中指 · 右", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Right, bone: "middle1.r", anchor_bone: "middle1.r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "ring_r", label: "无名指 · 右", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Right, bone: "ring1.r", anchor_bone: "ring1.r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
    ControllerDef { id: "pinky_r", label: "小指 · 右", group: ControllerGroup::Hand, kind: ControllerKind::Finger, side: ControllerSide::Right, bone: "pinky1.r", anchor_bone: "pinky1.r", anchor_t: 0.0, can_rotate: false, can_move: true, can_scale: false, ik_chain: None },
];

/// Finger bone chains per hand: [side][finger], side 0 = left, 1 = right,
/// finger 0 = thumb, 1..4 = index..pinky.
pub static FINGER_BONES: [[[&str; 3]; 5]; 2] = [
    [
        ["thumb1.l", "c_thumb2.l", "c_thumb3.l"],
        ["index1.l", "c_index2.l", "c_index3.l"],
        ["middle1.l", "c_middle2.l", "c_middle3.l"],
        ["ring1.l", "c_ring2.l", "c_ring3.l"],
        ["pinky1.l", "c_pinky2.l", "c_pinky3.l"],
    ],
    [
        ["thumb1.r", "c_thumb2.r", "c_thumb3.r"],
        ["index1.r", "c_index2.r", "c_index3.r"],
        ["middle1.r", "c_middle2.r", "c_middle3.r"],
        ["ring1.r", "c_ring2.r", "c_ring3.r"],
        ["pinky1.r", "c_pinky2.r", "c_pinky3.r"],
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

impl PoseState {
    /// IK handles follow the control even when the solved limb cannot reach it.
    pub fn control_anchor(&self, bind: &RigBind, joints: &[Mat4], def: &ControllerDef) -> Option<Vec3> {
        if def.id == "root" {
            let root = bind.bone_index("root.x")?;
            let (_, displacement) = self.trajectory(bind, root);
            return Some(self.translation(root) - displacement);
        }
        if let Some(chain) = def.ik_chain {
            let end = bind.bone_index(chain[2])?;
            return self.ik_control_position(bind, joints, end);
        }
        controller_anchor(bind, joints, def)
    }

    fn ik_control_position(&self, bind: &RigBind, joints: &[Mat4], end: usize) -> Option<Vec3> {
        Some(joints.get(end)?.transform_point3(bind.bone_head(end))
            + bind.world_rotation(end, self) * self.ik_offset(end).0)
    }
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
    let face_dist = anchor_px("head.x", 0.42).map(px_distance).unwrap_or(f32::INFINITY);
    let hand_l = anchor_px("hand.l", 0.55).map(px_distance);
    let hand_r = anchor_px("hand.r", 0.55).map(px_distance);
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
                let Some(world) = pose.control_anchor(bind, &joints, def) else { continue };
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

mod hit;
pub use hit::{hit_test_controllers, hit_test_gizmo};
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
            // Studio's curl slider supplies independent FK angles. ARP's
            // additional grasp/bend channels stay neutral until explicitly set.
            let degrees = if finger == 0 { [15.0, 30.0, 35.0] } else { FIST_DEGREES };
            let flex = degrees.map(|angle| angle * CURL_SIGN * curl);
            let mut xyz = flex.map(|x| [x, 0.0, 0.0]);
            if finger == 0 {
                let opposition = clamp01(values.thumb_opposition[side]);
                let extra = [OPPOSITION_ABDUCT, OPPOSITION_FLEX[0], OPPOSITION_FLEX[1]];
                for (angles, degrees) in xyz.iter_mut().zip(extra) {
                    angles[0] += degrees * CURL_SIGN * opposition;
                }
                xyz[0][2] = OPPOSITION_SWING * opposition_sign(bind, side == 0) * opposition;
            }
            if pose.solve_arp_finger_xyz(bind, (side, finger), xyz, 0.0, 0.0, 1.0) {
                continue;
            }
            // Preserve partial chains without propagating invalid slider values.
            for (segment, angles) in segments.iter().zip(xyz) {
                if let Some(index) = bind.bone_index(segment)
                    && angles.iter().all(|a| a.is_finite())
                {
                    pose.angles[index] = angles;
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
    if let Some((scale, local)) = pose.unscaled_ik_target(bind, target) {
        pose.set_arp_root_scale(bind, 1.0);
        solve_two_bone_ik(bind, pose, chain, local, default_pole);
        pose.set_arp_root_scale(bind, scale);
        return;
    }
    if matches!(chain[2], "foot.l" | "foot.r") {
        let side = usize::from(chain[2] == "foot.r");
        let cursor = pose.foot_cursor[side];
        if (cursor != Vec3::ZERO || pose.toe_euler[side] != Vec3::ZERO)
            && pose.solve_cursor_target(bind, chain, target, cursor) {
            return;
        }
    }
    solve_with_foot_parent(bind, pose, chain, target, default_pole, None);
}

fn solve_with_foot_parent(
    bind: &RigBind, pose: &mut PoseState, chain: [&str; 3], target: Vec3,
    default_pole: Vec3, foot_parent: Option<glam::Mat4>,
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
    let arm = chain[0].starts_with("c_arm_twist_offset.");
    let leg = chain[0].starts_with("thigh_twist.");
    let arp = arm || leg;
    let d = if arp {
        distance.clamp((l1 - l2).abs(), l1 + l2)
    } else {
        distance.clamp(min_reach.max(1e-3), (l1 + l2 - 0.005 * (l1 + l2)).max(min_reach + 1e-3))
    };
    let reach = s + n * d;
    let end_rotation = bind.world_rotation(end, pose);
    // ARP _align_arm_limbs / _align_leg_limbs: default auto roll, two segments,
    // ik_pole_distance = 1. Child Of_local references root master or foot IK.
    let mut pole = if arp {
        let a = bind.bone_head(root);
        let b = bind.bone_head(mid);
        let c = bind.bone_head(end);
        let axis = (c - a).normalize_or_zero();
        let offset = b - (a + c) * 0.5;
        let bend = (offset - axis * offset.dot(axis)).normalize_or_zero();
        let matched = pose.matched_pole(chain[2]);
        let pole_rest = matched.unwrap_or(b + bend * l1);
        if bend == Vec3::ZERO && matched.is_none() {
            default_pole
        } else if leg {
            let rest_axis = Mat3::from_mat4(joints[end]).transpose() * end_rotation;
            // c_leg_pole is parented to c_foot_ik, upstream of the roll cursor.
            foot_parent.map_or_else(
                || target + end_rotation * pose.ik_offset(end).1 * rest_axis.transpose() * (pole_rest - c),
                |parent| parent.transform_point3(pole_rest),
            ) - s
        } else {
            bind.bone_index("root.x").map_or(pole_rest, |i| joints[i].transform_point3(pole_rest)) - s
        }
    } else {
        e - s
    };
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

    if arp {
        let upper = bind.bone_head(mid) - bind.bone_head(root);
        let lower = bind.bone_head(end) - bind.bone_head(mid);
        let (_, length, auto) = pose.stretch_controls.iter().copied().find(|v| v.0 == end).unwrap_or((end, 1.0, 0.0));
        let segments = [root, bind.parent_index[mid].unwrap_or(root), mid, bind.parent_index[end].unwrap_or(mid)];
        for i in segments { pose.limb_lengths[i] = 1.0; }
        if let Some([(x, y), (tx, ty)]) = arp_ik::solve_plane(upper, lower, distance / length) {
            // Only the default right leg's second IK has a pole target.
            let realign = leg && chain[0].ends_with(".r");
            let ([(x, y), (tx, ty)], factors) = arp_ik::stretch_plane(
                [l1, l2], distance / length, (x, y), (tx, ty), realign, auto,
            );
            let u = arp_ik::bend_direction(upper, lower, bind.bone_axes(root).x_axis, n, u);
            let joint = s + (n * x + u * y) * length;
            let tip = s + (n * tx + u * ty) * length;
            if arp_ik::apply_segments(
                bind, pose, [root, mid, end], [s, joint, tip], arm, u.cross(n), target - tip, None,
            ) {
                for (i, segment) in segments.into_iter().enumerate() {
                    pose.limb_lengths[segment] = factors[i / 2] * length;
                }
                // Store the control relative to the evaluated joint, including
                // twist and stretch, so the next drag starts at the same target.
                let actual = compute_joint_matrices(bind, pose)[end].transform_point3(bind.bone_head(end));
                let axes = bind.world_rotation(end, pose);
                let rotation = pose.ik_offset(end).1;
                pose.set_ik_offset(end, axes.transpose() * (target - actual), rotation);
                return;
            }
        }
    }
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
    // Translating an IK control keeps its wrist/ankle orientation.
    if arp {
        let delta = end_rotation * bind.world_rotation(end, pose).transpose();
        pose.apply_world_delta(bind, end, delta);
    }
}

/// Current world position (SHA) of the IK control, including unreachable offsets.
pub fn ik_end_position(bind: &RigBind, pose: &PoseState, chain: [&str; 3]) -> Option<Vec3> {
    let end = bind.bone_index(chain[2])?;
    let joints = compute_joint_matrices(bind, pose);
    pose.ik_control_position(bind, &joints, end)
}

mod arp_ik;
pub use arp_ik::ArpLimbBlend;
mod limb_mode;
pub(super) use limb_mode::LimbMode;
mod arp_finger;
mod arp_foot;
pub use arp_foot::{ArpFootPivot, ArpFootRoll};

#[cfg(test)]
mod tests;
