//! Blender B-Bone 静止姿态样条端点的逐行移植（阶段 3.2）。
//!
//! 来源：Blender 5.2.3 `armature.cc`（`BKE_pchan_bbone_spline_params_get`/
//! `handles_compute`/`spline_compute`，`rest=true, for_deform=false` 与
//! `equalize_cubic_bezier`）、`curve.cc` `forward_diff_bezier`、
//! `math_geom.cc` `cubic_tangent_factor_circle_v3`、`armature_skinning.cc`
//! `add_verts_to_dgroups`（`arm_mat * bbone[a].mat[3]`，末段 tip 用 `arm_tail`）。
//! 坐标为 armature 局部空间，列向量按 Blender 骨骼空间 X/Y/Z。

use super::edit_rig::EditRig;
use super::math::{mat3_col, normalized, vec_roll_to_mat3, BoneMat3};
use glam::Vec3;
use serde::Deserialize;

const MAX_BBONE_SUBDIV: usize = 32;

/// Blender `Bone.bbone_handle_type_start/end` 枚举。
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum HandleType {
    #[default]
    Auto,
    Absolute,
    Relative,
    Tangent,
}

/// Blender `Bone` 的 B-Bone 属性（`edit_rig` 随模板装载，新建编辑骨骼用 `Default`）。
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct BboneProps {
    pub ease1: f32,
    pub ease2: f32,
    pub curve_in_x: f32,
    pub curve_in_z: f32,
    pub curve_out_x: f32,
    pub curve_out_z: f32,
    pub scale_in: [f32; 3],
    pub scale_out: [f32; 3],
    pub scale_easing: bool,
    pub handle_start: HandleType,
    pub handle_end: HandleType,
    pub custom_start: Option<String>,
    pub custom_end: Option<String>,
}

impl Default for BboneProps {
    fn default() -> Self {
        Self { // Blender EditBone 默认值
            ease1: 1.0,
            ease2: 1.0,
            curve_in_x: 0.0,
            curve_in_z: 0.0,
            curve_out_x: 0.0,
            curve_out_z: 0.0,
            scale_in: [1.0; 3],
            scale_out: [1.0; 3],
            scale_easing: false,
            handle_start: HandleType::Auto,
            handle_end: HandleType::Auto,
            custom_start: None,
            custom_end: None,
        }
    }
}

/// 骨骼到 armature 空间的 3x3 旋转矩阵（列 = X/Y/Z 轴）。
fn bone_rotation(rig: &EditRig, bone: usize) -> BoneMat3 {
    let b = rig.bone(bone);
    vec_roll_to_mat3(b.tail - b.head, b.roll)
}

/// `invert(arm_mat) * point`：把 armature 空间点变换到骨骼局部空间。
fn to_bone_space(rot: &BoneMat3, head: Vec3, point: Vec3) -> Vec3 {
    let d = point - head;
    Vec3::new(
        mat3_col(rot, 0).dot(d),
        mat3_col(rot, 1).dot(d),
        mat3_col(rot, 2).dot(d),
    )
}

/// `BKE_pchan_bbone_handles_get`：REST 模式下 AUTO 用相连父骨/相连子骨，否则自定义手柄骨。
fn handle_bone(rig: &EditRig, idx: usize, is_prev: bool, props: &BboneProps) -> Option<usize> {
    let bone = rig.bone(idx);
    let kind = if is_prev {
        props.handle_start
    } else {
        props.handle_end
    };
    match kind {
        HandleType::Auto if is_prev => bone.connect.then_some(bone.parent).flatten(),
        HandleType::Auto => rig
            .bones()
            .iter()
            .enumerate()
            .filter(|(_, c)| c.parent == Some(idx) && c.connect)
            .map(|(i, _)| i)
            .last(),
        _ => {
            let name = if is_prev {
                props.custom_start.as_deref()
            } else {
                props.custom_end.as_deref()
            };
            name.and_then(|n| rig.index_of(n))
        }
    }
}

/// 参数结构（仅保留影响段端点位置的字段）。
struct RestParams {
    length: f32,
    ease1: f32,
    ease2: f32,
    curve_in_x: f32,
    curve_in_z: f32,
    curve_out_x: f32,
    curve_out_z: f32,
    scale_in_y: f32,
    scale_out_y: f32,
    use_prev: bool,
    prev_h: Vec3,
    prev_bbone: bool,
    use_next: bool,
    next_h: Vec3,
    next_bbone: bool,
}

fn set_prev_handle(
    rig: &EditRig,
    idx: usize,
    props: &BboneProps,
    rot: &BoneMat3,
    p: &mut RestParams,
) {
    let Some(prev) = handle_bone(rig, idx, true, props) else { return };
    let pb = rig.bone(prev);
    let head = rig.bone(idx).head;
    p.use_prev = true;
    match props.handle_start {
        HandleType::Relative => p.prev_h = Vec3::ZERO,
        HandleType::Tangent => {
            let delta = pb.tail - pb.head;
            p.prev_h = to_bone_space(rot, head, head - delta);
        }
        _ => {
            p.prev_bbone = pb.bbone_segments > 1;
            p.prev_h = to_bone_space(rot, head, pb.head);
        }
    }
}

fn set_next_handle(
    rig: &EditRig,
    idx: usize,
    props: &BboneProps,
    rot: &BoneMat3,
    p: &mut RestParams,
) {
    let Some(next) = handle_bone(rig, idx, false, props) else { return };
    let nb = rig.bone(next);
    let bone = rig.bone(idx);
    p.use_next = true;
    match props.handle_end {
        HandleType::Relative => p.next_h = Vec3::new(0.0, p.length, 0.0),
        HandleType::Tangent => {
            let delta = nb.tail - nb.head;
            p.next_h = to_bone_space(rot, bone.head, bone.tail + delta);
        }
        _ => {
            p.next_bbone = nb.bbone_segments > 1;
            p.next_h = to_bone_space(rot, bone.head, nb.tail);
        }
    }
}

fn rest_params(rig: &EditRig, idx: usize, props: &BboneProps) -> RestParams {
    let bone = rig.bone(idx);
    let length = (bone.tail - bone.head).length();
    let mut p = RestParams {
        length,
        ease1: props.ease1,
        ease2: props.ease2,
        curve_in_x: props.curve_in_x,
        curve_in_z: props.curve_in_z,
        curve_out_x: props.curve_out_x,
        curve_out_z: props.curve_out_z,
        scale_in_y: props.scale_in[1],
        scale_out_y: props.scale_out[1],
        use_prev: false,
        prev_h: Vec3::ZERO,
        prev_bbone: false,
        use_next: false,
        next_h: Vec3::ZERO,
        next_bbone: false,
    };
    if props.scale_easing {
        p.ease1 *= props.scale_in[1];
        p.curve_in_x *= props.scale_in[1];
        p.curve_in_z *= props.scale_in[1];
        p.ease2 *= props.scale_out[1];
        p.curve_out_x *= props.scale_out[1];
        p.curve_out_z *= props.scale_out[1];
    }
    let rot = bone_rotation(rig, idx);
    set_prev_handle(rig, idx, props, &rot, &mut p);
    set_next_handle(rig, idx, props, &rot, &mut p);
    p
}

/// `cubic_tangent_factor_circle_v3`：单位切线夹角对应的圆弧手柄因子。
fn cubic_tangent_factor_circle(tan_l: Vec3, tan_r: Vec3) -> f32 {
    const EPS: f32 = 1e-5;
    let tan_dot = tan_l.dot(tan_r);
    if tan_dot > 1.0 - EPS {
        return (1.0 / 3.0) * 0.75;
    }
    if tan_dot < -1.0 + EPS {
        return 0.5;
    }
    let angle = tan_dot.clamp(-1.0, 1.0).acos() / 2.0;
    let angle_sin = angle.sin();
    let angle_cos = angle.cos();
    ((1.0 - angle_cos) / (angle_sin * 2.0)) / angle_sin
}

/// `BKE_pchan_bbone_handles_compute`（`ease=true`、`offsets=true`，rest 下无缩放修正）。
fn compute_handles(p: &RestParams) -> (Vec3, Vec3) {
    let length = p.length;
    let epsilon = 1e-5 * length;
    let mut h1 = if p.use_prev {
        let mut v = p.prev_h;
        if p.prev_bbone {
            v.y -= length;
        }
        let (unit, len) = normalized(v);
        let v = if len < epsilon {
            Vec3::new(0.0, -1.0, 0.0)
        } else {
            unit
        };
        -v
    } else {
        Vec3::Y
    };
    let mut h2 = if p.use_next {
        let mut v = p.next_h;
        if !p.next_bbone {
            v.y -= length;
        }
        let (unit, len) = normalized(v);
        if len < epsilon {
            Vec3::new(0.0, 1.0, 0.0)
        } else {
            unit
        }
    } else {
        Vec3::Y
    };
    let circle_factor = length * (cubic_tangent_factor_circle(h1, h2) / 0.75);
    let hlength1 = p.ease1 * circle_factor;
    let hlength2 = p.ease2 * circle_factor;
    h1 *= hlength1;
    h2 *= -hlength2;
    h1.x += p.curve_in_x;
    h1.z += p.curve_in_z;
    h2.x += p.curve_out_x;
    h2.z += p.curve_out_z;
    (h1, h2)
}

fn interpolate_vec(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    Vec3::new(
        a.x + (b.x - a.x) * t,
        a.y + (b.y - a.y) * t,
        a.z + (b.z - a.z) * t,
    )
}

/// `evaluate_cubic_bezier`：De Casteljau 求曲线点与切线。
fn evaluate_cubic_bezier(control: &[Vec3; 4], t: f32) -> (Vec3, Vec3) {
    let l1_0 = interpolate_vec(control[0], control[1], t);
    let l1_1 = interpolate_vec(control[1], control[2], t);
    let l1_2 = interpolate_vec(control[2], control[3], t);
    let l2_0 = interpolate_vec(l1_0, l1_1, t);
    let l2_1 = interpolate_vec(l1_1, l1_2, t);
    let tangent = l2_1 - l2_0;
    (l2_0 + tangent * t, tangent)
}

/// `BKE_curve_forward_diff_bezier`：按 `it+1` 个等参点生成一维贝塞尔采样。
fn forward_diff_bezier(q0: f32, q1: f32, q2: f32, q3: f32, it: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(it + 1);
    let mut f = it as f32;
    let rt0 = q0;
    let rt1 = 3.0 * (q1 - q0) / f;
    f *= f;
    let rt2 = 3.0 * (q0 - 2.0 * q1 + q2) / f;
    f *= it as f32;
    let rt3 = (q3 - q0 + 3.0 * (q1 - q2)) / f;
    let mut a0 = rt0;
    let mut a1 = rt1 + rt2 + rt3;
    let mut a2 = 2.0 * rt2 + 6.0 * rt3;
    let a3 = 6.0 * rt3;
    for _ in 0..=it {
        out.push(a0);
        a0 += a1;
        a1 += a2;
        a2 += a3;
    }
    out
}

/// `equalize_cubic_bezier`：按弧长均衡生成 `final_segments+1` 个参数点。
fn equalize_cubic_bezier(
    control: &[Vec3; 4],
    segment_scales: &[f32],
    final_segments: usize,
) -> Vec<f32> {
    let temp = MAX_BBONE_SUBDIV;
    let axes = [
        forward_diff_bezier(control[0].x, control[1].x, control[2].x, control[3].x, temp),
        forward_diff_bezier(control[0].y, control[1].y, control[2].y, control[3].y, temp),
        forward_diff_bezier(control[0].z, control[1].z, control[2].z, control[3].z, temp),
    ];
    let mut pdist = [0f32; MAX_BBONE_SUBDIV + 1];
    for i in 0..temp {
        let dx = axes[0][i] - axes[0][i + 1];
        let dy = axes[1][i] - axes[1][i + 1];
        let dz = axes[2][i] - axes[2][i + 1];
        pdist[i + 1] = pdist[i] + (dx * dx + dy * dy + dz * dz).sqrt();
    }
    let mut dist_step = pdist[temp];
    let sum: f32 = segment_scales[..final_segments].iter().sum();
    dist_step /= sum;
    let mut points = vec![0f32; final_segments + 1];
    let mut dist = 0f32;
    let mut nr = 1usize;
    for i in 1..=final_segments {
        dist += segment_scales[i - 1] * dist_step;
        while nr < temp && dist >= pdist[nr] {
            nr += 1;
        }
        let fac = (pdist[nr] - dist) / (pdist[nr] - pdist[nr - 1]);
        points[i] = (nr as f32 - fac) / temp as f32;
    }
    points[final_segments] = 1.0;
    points
}

/// 多段骨 rest 姿态段端点（armature 局部空间，`segments+1` 个；末点为 `arm_tail`）。
///
/// 对应 `BKE_pchan_bbone_spline_setup({pchan,bone}, *arm, true, false, bbone_array)`
/// `for_deform=false` 的 `result_array[a].mat[3]`，以及 `armature_skinning.cc` 的索引规则。
pub fn rest_segment_points(rig: &EditRig, bone_idx: usize, segments: usize) -> Vec<Vec3> {
    let segments = segments.clamp(2, MAX_BBONE_SUBDIV);
    let bone = rig.bone(bone_idx);
    let params = rest_params(rig, bone_idx, &bone.bbone);
    let (h1, h2) = compute_handles(&params);
    let length = params.length;
    let controls = [
        Vec3::ZERO,
        h1,
        Vec3::new(0.0, length, 0.0) + h2,
        Vec3::new(0.0, length, 0.0),
    ];
    let scale_in = params.scale_in_y.max(0.0001);
    let scale_out = params.scale_out_y.max(0.0001);
    let log_in = scale_in.ln();
    let log_out = scale_out.ln();
    let mut segment_scales = Vec::with_capacity(segments);
    for i in 0..segments {
        let fac = i as f32 / (segments - 1) as f32;
        segment_scales.push((log_in + (log_out - log_in) * fac).exp());
    }
    let t_points = equalize_cubic_bezier(&controls, &segment_scales, segments);
    let rot = bone_rotation(rig, bone_idx);
    let axis_x = mat3_col(&rot, 0);
    let axis_y = mat3_col(&rot, 1);
    let axis_z = mat3_col(&rot, 2);
    let mut points = Vec::with_capacity(segments + 1);
    points.push(bone.head);
    for t in t_points.iter().take(segments).skip(1) {
        let (local, _) = evaluate_cubic_bezier(&controls, *t);
        points.push(bone.head + axis_x * local.x + axis_y * local.y + axis_z * local.z);
    }
    points.push(bone.tail);
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equalize_straight_ease_zero_matches_blender_float_path() {
        // Blender equalize_cubic_bezier 对直骨生成的非均匀参数点（见 3 骨 Blender 复算）。
        let control = [Vec3::ZERO, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, 0.0)];
        let scales = [1.0f32; 5];
        let t = equalize_cubic_bezier(&control, &scales, 5);
        let want = [
            0.0f32,
            0.286_992_96,
            0.432_893_87,
            0.567_106_1,
            0.713_007_0,
            1.0,
        ];
        for (i, (a, b)) in t.iter().zip(want).enumerate() {
            assert!((a - b).abs() < 1e-6, "t[{i}] got {a} want {b}");
        }
        let ys: Vec<f32> = t
            .iter()
            .map(|&t| evaluate_cubic_bezier(&control, t).0.y)
            .collect();
        assert!((ys[1] - 0.199_818_55).abs() < 1e-6);
        assert!((ys[4] - 0.800_181_45).abs() < 1e-6);
    }
}
