//! ARP/Blender 骨骼朝向与 roll 数学的逐行移植。
//!
//! 来源：
//! - Blender 5.2.3 `armature.cc`：`vec_roll_to_mat3_normalized`、`vec_roll_to_mat3`
//! - Blender 5.2.3 `armature_edit.cc`：`ED_armature_ebone_roll_to_vector`
//! - ARP 3.78.46 `src/lib/maths_geo.py`：`signed_angle`、`project_point_onto_plane`
//!
//! 矩阵按 Blender C 下标约定存储：`m[col][row]`，列即骨骼的 X/Y/Z 轴。

use glam::Vec3;
use std::f32::consts::FRAC_PI_2;

/// Blender 3x3 矩阵（`m[col][row]`）。
pub type BoneMat3 = [[f32; 3]; 3];

/// C `FLT_EPSILON`。
const FLT_EPSILON: f32 = 1.192_092_9e-7;

/// Blender `mul_m3_m3m3`：`out = a * b`。
pub fn mul_m3_m3m3(a: &BoneMat3, b: &BoneMat3) -> BoneMat3 {
    let mut out = [[0.0f32; 3]; 3];
    for col in 0..3 {
        for row in 0..3 {
            out[col][row] = (0..3).map(|k| a[k][row] * b[col][k]).sum();
        }
    }
    out
}

/// 取矩阵第 `col` 列（X=0，Y=1，Z=2）。
pub fn mat3_col(m: &BoneMat3, col: usize) -> Vec3 {
    Vec3::new(m[col][0], m[col][1], m[col][2])
}

/// Blender `normalize_v3`：返回单位向量与原长度；零向量保持为零。
pub fn normalized(v: Vec3) -> (Vec3, f32) {
    let len = v.length();
    if len > 0.0 {
        // Match Blender's shared reciprocal. Component division rounds
        // differently near parallel axes, amplified by acos in roll alignment.
        (v * len.recip(), len)
    } else {
        (Vec3::ZERO, 0.0)
    }
}

#[test]
fn normalized_uses_shared_reciprocal_for_roll() {
    // Blender 5.2.3 arm_ref.r input; dividing per component changes X and Z.
    let right = Vec3::new(0.6262758, -0.04027185, -0.49154997);
    assert_eq!(normalized(right).0, Vec3::new(0.78563344, -0.050519135, -0.61662626));
    assert_eq!(normalized(Vec3::ZERO), (Vec3::ZERO, 0.0));
}

/// Python mathutils vector operations keep float components but accumulate in double.
pub(super) fn aligned_x_roll(direction: Vec3, roll: f32, target: Vec3) -> f32 {
    let matrix = |angle| vec_roll_to_mat3(direction, angle);
    let cross = target.cross(mat3_col(&matrix(roll), 1));
    // mathutils.Vector.normalize: len_squared_vn squares doubles in reverse
    // component order. normalize_vn_vn rounds the length before taking 1 / len.
    let v = cross.as_dvec3();
    let squared = v.z * v.z + v.y * v.y + v.x * v.x;
    if squared <= 1e-35 {
        return roll;
    }
    let axis = cross * (squared.sqrt() as f32).recip();
    let score = |angle| {
        (mat3_col(&matrix(angle), 2) * axis)
            .as_dvec3()
            .element_sum()
    };
    // Python evaluates each increment in double, then writes an EditBone float.
    #[cfg(test)]
    if std::env::var_os("ARP_TRACE_ROLL").is_some() {
        eprintln!("ALIGN {direction:?} {roll} {target:?} {}", score(roll));
    }
    let angle = score(roll).clamp(-1.0, 1.0).acos();
    let positive = (f64::from(roll) + angle) as f32;
    let negative = (f64::from(positive) - 2.0 * angle) as f32;
    if score(positive) > score(negative) {
        (f64::from(negative) + 2.0 * angle) as f32
    } else {
        negative
    }
}

#[test]
fn repeated_x_alignment_matches_blender_edit_bone() {
    // Blender 5.2.3 LTS, ARP_TRACE_ROLL: Smart followed by _align_arm_limbs.
    let head = Vec3::new(0.12190537, 0.030562283, 1.3980237);
    let tail = Vec3::new(0.27954063, 0.037346233, 1.3183);
    let x = Vec3::new(-0.1172904, -0.20304719, 0.9721187);
    let first = aligned_x_roll(tail - head, 0.34444323, x);
    let second = aligned_x_roll(tail - head, first, x);
    assert_eq!([first, second], [-0.8826834, -0.8830825]);
}

/// `angle_v3v3`：两向量夹角；任一为零向量时返回 0。
pub fn angle_between(a: Vec3, b: Vec3) -> f32 {
    let denom = a.length() * b.length();
    if denom == 0.0 {
        return 0.0;
    }
    (a.dot(b) / denom).clamp(-1.0, 1.0).acos()
}

/// `vec_roll_to_mat3_normalized`：单位骨骼方向 + roll → 3x3 矩阵（列为 X/Y/Z 轴）。
pub fn vec_roll_to_mat3_normalized(nor: Vec3, roll: f32) -> BoneMat3 {
    const SAFE_THRESHOLD: f32 = 6.1e-3;
    const CRITICAL_THRESHOLD: f32 = 2.5e-4;
    const THRESHOLD_SQUARED: f32 = CRITICAL_THRESHOLD * CRITICAL_THRESHOLD;

    let (x, y, z) = (nor.x, nor.y, nor.z);
    let mut theta = 1.0 + y;
    let theta_alt = x * x + z * z;
    let mut b = [[0.0f32; 3]; 3];
    if theta > SAFE_THRESHOLD || theta_alt > THRESHOLD_SQUARED {
        b[0][1] = -x;
        b[1][0] = x;
        b[1][1] = y;
        b[1][2] = z;
        b[2][1] = -z;
        if theta <= SAFE_THRESHOLD {
            theta = theta_alt * 0.5 + theta_alt * theta_alt * 0.125;
        }
        b[0][0] = 1.0 - x * x / theta;
        b[2][2] = 1.0 - z * z / theta;
        b[2][0] = -x * z / theta;
        b[0][2] = -x * z / theta;
    } else {
        b = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        b[0][0] = -1.0;
        b[1][1] = -1.0;
    }
    let r = if nor.length_squared() > 0.0 {
        // Blender axis_angle_normalized_to_mat3_ex multiplies the axis
        // components before applying (1 - cos), including off-diagonal terms.
        let (s, c) = roll.sin_cos();
        let k = 1.0 - c;
        let t = nor * s;
        let (xy, xz, yz) = (x * y * k, x * z * k, y * z * k);
        [
            [x * x * k + c, xy + t.z, xz - t.y],
            [xy - t.z, y * y * k + c, yz + t.x],
            [xz + t.y, yz - t.x, z * z * k + c],
        ]
    } else {
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
    };
    mul_m3_m3m3(&r, &b)
}

/// `vec_roll_to_mat3`：方向向量先归一化。
pub fn vec_roll_to_mat3(vec: Vec3, roll: f32) -> BoneMat3 {
    let (nor, _) = normalized(vec);
    vec_roll_to_mat3_normalized(nor, roll)
}

/// mathutils `Vector.orthogonal()` 的等价实现。
fn orthogonal(v: Vec3) -> Vec3 {
    if v.x.abs() > v.z.abs() {
        Vec3::new(-v.y, v.x, 0.0)
    } else {
        Vec3::new(0.0, -v.z, v.y)
    }
}

/// ARP `signed_angle`（`lib/maths_geo.py`）。
pub fn signed_angle(u: Vec3, v: Vec3, normal: Vec3) -> f32 {
    let (normal, _) = normalized(normal);
    let (u, _) = normalized(u);
    let (v, _) = normalized(v);
    let a = angle_between(u, v);
    let cross = u.cross(v);
    if cross.length() < 1e-6 {
        if u.dot(v) > 0.0 {
            0.0
        } else if orthogonal(u).dot(normal) < 0.0 {
            -a
        } else {
            a
        }
    } else if angle_between(cross, normal) < 1.0 {
        -a
    } else {
        a
    }
}

/// ARP `project_point_onto_plane`。
pub fn project_point_onto_plane(q: Vec3, p: Vec3, n: Vec3) -> Vec3 {
    let (n, _) = normalized(n);
    q - (q - p).dot(n) * n
}

/// `ED_armature_ebone_roll_to_vector`：沿 `align_axis` 对齐骨骼 Z 轴得到的 roll。
pub fn ebone_roll_to_vector(head: Vec3, tail: Vec3, align_axis: Vec3, axis_only: bool) -> f32 {
    let (nor, nor_len) = normalized(tail - head);
    if nor_len <= FLT_EPSILON || align_axis.dot(nor).abs() >= 1.0 - FLT_EPSILON {
        return 0.0;
    }
    let mat = vec_roll_to_mat3_normalized(nor, 0.0);
    let z_axis = mat3_col(&mat, 2);
    let mut align_proj = nor.cross(align_axis.cross(nor));
    if axis_only && angle_between(align_proj, z_axis) > FRAC_PI_2 {
        align_proj = -align_proj;
    }
    // Blender angle_normalized_v3v3 uses the shorter chord near 0 and pi.
    let (a, _) = normalized(align_proj);
    let (b, _) = normalized(z_axis);
    let roll = if a.dot(b) >= 0.0 {
        2.0 * (0.5 * (a - b).length()).asin()
    } else {
        std::f32::consts::PI - 2.0 * (0.5 * (a + b).length()).asin()
    };
    if z_axis.cross(align_proj).dot(nor) < 0.0 {
        -roll
    } else {
        roll
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_bone_matches_blender_convention() {
        let m = vec_roll_to_mat3(Vec3::Z, 0.0);
        assert!((mat3_col(&m, 0) - Vec3::X).length() < 1e-6);
        assert!((mat3_col(&m, 1) - Vec3::Z).length() < 1e-6);
        assert!((mat3_col(&m, 2) - Vec3::NEG_Y).length() < 1e-6);
    }

    #[test]
    fn negative_y_singular_case_uses_z_symmetry() {
        let m = vec_roll_to_mat3(Vec3::NEG_Y, 0.0);
        assert!((mat3_col(&m, 0) - Vec3::NEG_X).length() < 1e-6);
        assert!((mat3_col(&m, 1) - Vec3::NEG_Y).length() < 1e-6);
        assert!((mat3_col(&m, 2) - Vec3::Z).length() < 1e-6);
    }

    #[test]
    fn roll_rotates_about_bone_axis() {
        let m = vec_roll_to_mat3_normalized(Vec3::Z, 0.5);
        let rotated = m[1];
        assert!(rotated[2] > 0.99);
        assert!((mat3_col(&m, 1) - Vec3::Z).length() < 1e-6);
        let m0 = vec_roll_to_mat3_normalized(Vec3::Z, 0.0);
        assert!((mat3_col(&m, 0) - Vec3::new(0.5f32.cos(), 0.5f32.sin(), 0.0)).length() < 1e-5);
        assert!((mat3_col(&m0, 0) - Vec3::X).length() < 1e-6);
    }

    #[test]
    fn roll_to_vector_aligns_z_to_requested_axis() {
        let head = Vec3::ZERO;
        let tail = Vec3::new(0.3, -0.2, 0.9);
        let roll = ebone_roll_to_vector(head, tail, Vec3::new(0.0, -1.0, 0.0), false);
        let m = vec_roll_to_mat3(tail - head, roll);
        let z = mat3_col(&m, 2);
        let dir = (tail - head).normalize();
        let projected = (Vec3::new(0.0, -1.0, 0.0) - dir * Vec3::new(0.0, -1.0, 0.0).dot(dir))
            .normalize();
        assert!((z - projected).length() < 1e-5);
        assert_eq!(ebone_roll_to_vector(head, head, Vec3::Y, false), 0.0);
    }

    #[test]
    fn signed_angle_sign_follows_normal() {
        // ARP 约定：叉积与法向同向时取负角（`if cross.angle(normal) < 1: a = -a`）。
        let a = signed_angle(Vec3::X, Vec3::Y, Vec3::Z);
        assert!((a + FRAC_PI_2).abs() < 1e-6);
        let b = signed_angle(Vec3::X, Vec3::Y, Vec3::NEG_Z);
        assert!((b - FRAC_PI_2).abs() < 1e-6);
    }

    #[test]
    fn projection_drops_normal_component() {
        let q = Vec3::new(1.0, 2.0, 3.0);
        let p = Vec3::new(0.0, 0.0, 3.0);
        let out = project_point_onto_plane(q, p, Vec3::Z);
        assert!((out - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-6);
        let out = project_point_onto_plane(Vec3::new(5.0, 0.0, 0.0), Vec3::ZERO, Vec3::X);
        assert!(out.length() < 1e-6);
    }
}
