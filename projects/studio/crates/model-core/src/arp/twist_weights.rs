//! ARP 身体绑定权重后处理（auto_rig.py 3.78.46）：
//! `get_transfer_twists_dict`(13606)、`copy_twist_weights`(13801)、`smooth_twist_weights`(13716)、
//! `create_twist_vgroups`(16337)、`remove_previous_twist_groups`(16330)。
//! 首期仅覆盖 `secondary=NONE`（TWIST_BASED 属控制器层）；顶点组操作复用 `arp::weight_mesh`。

use super::weight_mesh::{bone_side, copy_vgroup, transfer_weight_verts, CopyMethod, VGroupMesh};
use glam::Vec3;
use std::fmt;

pub use super::weight_mesh::{bone_base_name, WeightMode};

/// 扭曲骨 → 拉伸骨 的有序映射（原版 dict 的插入顺序）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TransferTwists {
    pub pairs: Vec<(String, String)>,
}

impl TransferTwists {
    pub fn from_pairs(pairs: impl IntoIterator<Item = (String, String)>) -> Self {
        Self { pairs: pairs.into_iter().collect() }
    }

    pub fn is_twist_or_stretch(&self, name: &str) -> bool {
        self.pairs.iter().any(|(tw, st)| tw == name || st == name)
    }

    pub fn contains_twist(&self, name: &str) -> bool {
        self.pairs.iter().any(|(tw, _)| tw == name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwistSide {
    pub side: String,
    pub amount: usize,
    pub previous_amount: Option<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct TwistInputs {
    pub arm: Vec<TwistSide>,
    pub leg: Vec<TwistSide>,
    pub use_previous: bool,
    pub twist_based: bool,
}

fn twist_amount(rig: &super::edit_rig::EditRig, side: &str, base: &str, numbered: &str) -> usize {
    let mut amount = if rig.index_of(&format!("{base}{side}")).is_some() { 1 } else { 0 };
    let mut idx = 2usize;
    while rig.index_of(&format!("{numbered}_{idx}{side}")).is_some() {
        amount = idx;
        idx += 1;
    }
    amount
}

impl TwistInputs {
    /// 从已生成的变形骨架推导 `get_transfer_twists_dict` 的输入（首期 NONE；
    /// 段数取 `c_arm_twist_offset.l/r`/`arm_twist_N` 与 `thigh_twist.l/r`/`thigh_twist_N`）。
    pub fn from_rig(rig: &super::edit_rig::EditRig) -> Self {
        let mut arm = Vec::new();
        let mut leg = Vec::new();
        for side in [".l", ".r"] {
            arm.push(TwistSide {
                side: side.to_owned(),
                amount: twist_amount(rig, side, "c_arm_twist_offset", "arm_twist"),
                previous_amount: None,
            });
            leg.push(TwistSide {
                side: side.to_owned(),
                amount: twist_amount(rig, side, "thigh_twist", "thigh_twist"),
                previous_amount: None,
            });
        }
        Self { arm, leg, use_previous: false, twist_based: false }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TransferResult {
    pub twists: TransferTwists,
    pub previous: TransferTwists,
    pub arm_amounts: Vec<(String, usize)>,
    pub leg_amounts: Vec<(String, usize)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TwistWeightsError {
    UnsupportedSecondaryType,
    MissingTwistAmount(String),
    MissingBone(String),
}

impl fmt::Display for TwistWeightsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedSecondaryType => f.write_str("TWIST_BASED secondary 属控制器层未移植"),
            Self::MissingTwistAmount(side) => write!(f, "缺少 twist_bones_amount: {side}"),
            Self::MissingBone(name) => write!(f, "缺少骨骼段: {name}"),
        }
    }
}

impl std::error::Error for TwistWeightsError {}

fn arm_names(side: &str, idx: usize) -> (String, String, String, String) {
    let (arm_twist, forearm_twist) = if idx == 1 {
        (format!("c_arm_twist_offset{side}"), format!("forearm_twist{side}"))
    } else {
        (format!("arm_twist_{idx}{side}"), format!("forearm_twist_{idx}{side}"))
    };
    (arm_twist, format!("arm_stretch{side}"), forearm_twist, format!("forearm_stretch{side}"))
}

fn leg_names(side: &str, idx: usize) -> (String, String, String, String) {
    let suffix = if idx == 1 { String::new() } else { format!("_{idx}") };
    (
        format!("thigh_twist{suffix}{side}"),
        format!("thigh_stretch{side}"),
        format!("leg_twist{suffix}{side}"),
        format!("leg_stretch{side}"),
    )
}

fn push_twists(out: &mut TransferTwists, names: (String, String, String, String)) {
    out.pairs.push((names.0, names.1));
    out.pairs.push((names.2, names.3));
}

/// `get_transfer_twists_dict`：按臂/腿两侧返回扭曲→拉伸映射与扭旋段数；
/// `use_previous` 时额外输出旧段数映射（任一侧缺少 prev 属性则整体关闭）。
pub fn get_transfer_twists_dict(input: &TwistInputs) -> Result<TransferResult, TwistWeightsError> {
    if input.twist_based {
        return Err(TwistWeightsError::UnsupportedSecondaryType);
    }
    let mut result = TransferResult::default();
    let mut use_previous = input.use_previous;
    for arm in &input.arm {
        result.arm_amounts.push((arm.side.clone(), arm.amount));
        for idx in 1..=arm.amount {
            push_twists(&mut result.twists, arm_names(&arm.side, idx));
        }
        if arm.previous_amount.is_none() && use_previous {
            use_previous = false;
        }
        if use_previous {
            let prev = arm.previous_amount.unwrap_or(0);
            for idx in 1..=prev {
                push_twists(&mut result.previous, arm_names(&arm.side, idx));
            }
        }
    }
    for leg in &input.leg {
        result.leg_amounts.push((leg.side.clone(), leg.amount));
        for idx in 1..=leg.amount {
            push_twists(&mut result.twists, leg_names(&leg.side, idx));
        }
        if leg.previous_amount.is_none() && use_previous {
            use_previous = false;
        }
        if use_previous {
            let prev = leg.previous_amount.unwrap_or(0);
            for idx in 1..=prev {
                push_twists(&mut result.previous, leg_names(&leg.side, idx));
            }
        }
    }
    Ok(result)
}

pub fn create_twist_vgroups(mesh: &mut VGroupMesh, twists: &TransferTwists) {
    for (twist, stretch) in &twists.pairs {
        for name in [twist.as_str(), stretch.as_str()] {
            if mesh.group_index(name).is_none() {
                mesh.new_group(name);
            }
        }
    }
}

pub fn remove_previous_twist_groups(
    mesh: &mut VGroupMesh,
    previous: &TransferTwists,
    twists: &TransferTwists,
) {
    let to_delete: Vec<String> = mesh
        .groups
        .iter()
        .filter(|name| previous.contains_twist(name) && !twists.contains_twist(name))
        .cloned()
        .collect();
    for name in to_delete {
        mesh.remove_group(&name);
    }
}

/// `copy_twist_weights`：先把扭旋权重并入拉伸组，再把拉伸组权重复制回扭旋组。
pub fn copy_twist_weights(mesh: &mut VGroupMesh, twists: &TransferTwists, method: CopyMethod) {
    let mut copy_weights: Vec<(String, Vec<String>)> = Vec::new();
    for (twist, stretch) in &twists.pairs {
        if let Some((_, list)) = copy_weights.iter_mut().find(|(key, _)| key == stretch) {
            list.push(twist.clone());
        } else {
            copy_weights.push((stretch.clone(), vec![twist.clone()]));
        }
    }
    let transfer: Vec<(String, Vec<String>)> = twists
        .pairs
        .iter()
        .map(|(tw, st)| (tw.clone(), vec![st.clone()]))
        .collect();
    transfer_weight_verts(mesh, &transfer, true);
    copy_vgroup(mesh, &copy_weights, true, method);
}

#[derive(Clone, Copy)]
struct Segment {
    head: Vec3,
    tail: Vec3,
}

impl Segment {
    fn tail_next(self) -> Vec3 {
        self.tail + (self.tail - self.head)
    }
    fn head_prev(self) -> Vec3 {
        self.head + (self.head - self.tail)
    }
}

fn project_point_onto_line(a: Vec3, b: Vec3, p: Vec3) -> Vec3 {
    let ap = p - a;
    let ab = b - a;
    a + ab * (ap.dot(ab) / ab.dot(ab))
}

fn distance_backward_extended(seg: Segment, point: Vec3) -> f32 {
    let prev = seg.head_prev();
    let pos = project_point_onto_line(prev, seg.tail, point);
    (pos - seg.tail).length() / (prev - seg.tail).length()
}

fn distance_middle(seg: Segment, point: Vec3) -> f32 {
    let prev = seg.head_prev();
    let pos = project_point_onto_line(prev, seg.tail, point);
    (pos - seg.head).length() / (seg.head - seg.tail).length()
}

fn distance_two_unit(seg: Segment, point: Vec3) -> f32 {
    let head_prev = seg.head_prev();
    let tail_next = seg.tail_next();
    let pos = project_point_onto_line(head_prev, tail_next, point);
    let dist_head_to_next = (seg.head - tail_next).length();
    let dist_pos_to_next = (pos - tail_next).length();
    if dist_pos_to_next <= dist_head_to_next {
        (pos - seg.head).length() / (tail_next - seg.head).length()
    } else {
        (pos - seg.head).length() / (head_prev - seg.head).length()
    }
}

fn distance_forward(seg: Segment, point: Vec3) -> f32 {
    let tail_next = seg.tail_next();
    let pos = project_point_onto_line(seg.head, tail_next, point);
    (pos - seg.head).length() / (seg.head - tail_next).length()
}

fn distance_forward_bone(seg: Segment, point: Vec3) -> f32 {
    let pos = project_point_onto_line(seg.head, seg.tail, point);
    (pos - seg.head).length() / (seg.tail - seg.head).length()
}

fn has_pair(name: &str, side: &str, first: &str, second: &str) -> bool {
    name.contains(&format!("{first}{side}")) || name.contains(&format!("{second}{side}"))
}

fn forearm_or_leg_distance(name: &str, side: &str, amount: usize, seg: Segment, point: Vec3) -> f32 {
    if has_pair(name, side, "forearm_twist", "leg_twist") {
        return distance_backward_extended(seg, point);
    }
    if name.contains("forearm_twist_") || name.contains("leg_twist_") {
        if name.contains(&format!("_2{side}")) {
            return distance_two_unit(seg, point);
        }
        return distance_middle(seg, point);
    }
    if has_pair(name, side, "forearm_stretch", "leg_stretch") {
        return if amount > 1 {
            distance_forward_bone(seg, point)
        } else {
            distance_forward(seg, point)
        };
    }
    0.0
}

fn arm_or_thigh_distance(name: &str, side: &str, amount: usize, seg: Segment, point: Vec3) -> f32 {
    if has_pair(name, side, "arm_stretch", "thigh_stretch") {
        return distance_backward_extended(seg, point);
    }
    let base_twist = name.contains(&format!("arm_twist{side}"))
        || name.contains(&format!("arm_twist_offset{side}"))
        || name.contains(&format!("thigh_twist{side}"));
    if base_twist {
        return if amount > 1 {
            distance_forward_bone(seg, point)
        } else {
            distance_forward(seg, point)
        };
    }
    if name.contains("arm_twist_") || name.contains("thigh_twist_") {
        if name.contains(&format!("_{amount}{side}")) {
            return distance_two_unit(seg, point);
        }
        return distance_middle(seg, point);
    }
    0.0
}

fn twist_distance(name: &str, side: &str, amount: usize, seg: Segment, point: Vec3) -> f32 {
    if name.contains("forearm") || name.contains("leg") {
        forearm_or_leg_distance(name, side, amount, seg, point)
    } else if name.contains("arm") || name.contains("thigh") {
        arm_or_thigh_distance(name, side, amount, seg, point)
    } else {
        0.0
    }
}

fn lookup_amount(list: &[(String, usize)], side: &str) -> Result<usize, TwistWeightsError> {
    list.iter()
        .find(|(s, _)| s == side)
        .map(|&(_, amount)| amount)
        .ok_or_else(|| TwistWeightsError::MissingTwistAmount(side.to_owned()))
}

fn find_segment<'a>(
    segments: &'a [(String, Vec3, Vec3)],
    name: &str,
) -> Result<Segment, TwistWeightsError> {
    segments
        .iter()
        .find(|(n, _, _)| n == name)
        .map(|(_, head, tail)| Segment { head: *head, tail: *tail })
        .ok_or_else(|| TwistWeightsError::MissingBone(name.to_owned()))
}

/// `smooth_twist_weights`：对每个顶点的每个扭旋/拉伸组成员，按沿骨轴的投影距离
/// 把权重乘以 `1 - min(distance, 1)`（原版各分支的骨段延伸与分母怪癖逐条复刻）。
/// 输入骨段与顶点均在同一世界/对象空间（调用方负责 matrix_world 变换）。
pub fn smooth_twist_weights(
    mesh: &mut VGroupMesh,
    segments: &[(String, Vec3, Vec3)],
    twists: &TransferTwists,
    arm_amounts: &[(String, usize)],
    leg_amounts: &[(String, usize)],
) -> Result<(), TwistWeightsError> {
    for vert in 0..mesh.vertices.len() {
        let point = mesh.vertices[vert];
        if mesh.memberships[vert].is_empty() {
            continue;
        }
        for entry in 0..mesh.memberships[vert].len() {
            let (group, weight) = mesh.memberships[vert][entry];
            if group >= mesh.groups.len() {
                continue;
            }
            let name = mesh.groups[group].clone();
            if !twists.is_twist_or_stretch(&name) {
                continue;
            }
            let seg = find_segment(segments, &name)?;
            let side = bone_side(&name);
            let amount = if name.contains("arm") {
                lookup_amount(arm_amounts, side)?
            } else if name.contains("thigh") || name.contains("leg") {
                lookup_amount(leg_amounts, side)?
            } else {
                return Err(TwistWeightsError::MissingTwistAmount(side.to_owned()));
            };
            let mut distance = twist_distance(&name, side, amount, seg, point);
            if distance > 1.0 {
                distance = 1.0;
            }
            mesh.memberships[vert][entry].1 = weight * (1.0 - distance);
        }
    }
    Ok(())
}
