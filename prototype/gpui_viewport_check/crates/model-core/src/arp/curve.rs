//! ARP `src/lib/maths_geo.py` 的曲线工具：`generate_nurbs_curve`、`get_curve_length`、`resample_curve`。
//!
//! 逐行对照原版（3.78.46）：NURBS 基函数与节点向量运算用 f64（对应 numpy float64），
//! 输出点转 f32（对应 mathutils.Vector）；长度与重采样距离用 f32 向量长度。
//! 只移植 `_set_skeleton` / `set_spine` 用到的无发现法线路径（generate_normals 不移植）。

use glam::Vec3;
use std::cmp::Ordering;

/// numpy.linspace(a, b, count)（含两端，末值精确为 b）。
fn linspace(a: f64, b: f64, count: usize) -> Vec<f64> {
    match count {
        0 => Vec::new(),
        1 => vec![a],
        _ => {
            let step = (b - a) / (count as f64 - 1.0);
            let mut out: Vec<f64> = (0..count - 1).map(|i| a + i as f64 * step).collect();
            out.push(b);
            out
        }
    }
}

/// `nurbs_basis(i, degree, u, knots)` 的递归 Cox-de Boor 定义。
fn nurbs_basis(i: usize, degree: usize, u: f64, knots: &[f64]) -> f64 {
    if degree == 0 {
        return if knots[i] <= u && u < knots[i + 1] { 1.0 } else { 0.0 };
    }
    let left = if knots[i + degree] == knots[i] {
        0.0
    } else {
        (u - knots[i]) / (knots[i + degree] - knots[i]) * nurbs_basis(i, degree - 1, u, knots)
    };
    let right = if knots[i + degree + 1] == knots[i + 1] {
        0.0
    } else {
        (knots[i + degree + 1] - u) / (knots[i + degree + 1] - knots[i + 1])
            * nurbs_basis(i + 1, degree - 1, u, knots)
    };
    left + right
}

/// `generate_nurbs_curve(points, degree, num_points)`：均匀参数 NURBS，末点强制为最后控制点。
pub fn generate_nurbs_curve(points: &[Vec3], degree: usize, num_points: usize) -> Vec<Vec3> {
    assert!(points.len() >= degree + 1, "控制点数应至少为 degree + 1");
    let n = points.len();
    let num_knots = n + degree + 1;
    let mut knots = vec![0.0_f64; num_knots];
    let inner = linspace(0.0, 1.0, num_knots - 2 * degree);
    for (offset, value) in inner.iter().enumerate() {
        knots[degree + offset] = *value;
    }
    for value in knots.iter_mut().skip(num_knots - degree) {
        *value = 1.0;
    }
    let u_new = linspace(0.0, 1.0, num_points);
    let mut coords = Vec::with_capacity(num_points);
    for (i, &u) in u_new.iter().enumerate() {
        if i == num_points - 1 {
            coords.push(points[n - 1]);
            break;
        }
        let mut sum = [0.0_f64; 3];
        for j in 0..n {
            let basis = nurbs_basis(j, degree, u, &knots);
            sum[0] += points[j].x as f64 * basis;
            sum[1] += points[j].y as f64 * basis;
            sum[2] += points[j].z as f64 * basis;
        }
        coords.push(Vec3::new(sum[0] as f32, sum[1] as f32, sum[2] as f32));
    }
    coords
}

/// `get_curve_length(coords)`：相邻点距离之和。
pub fn get_curve_length(coords: &[Vec3]) -> f32 {
    let mut length = 0.0_f32;
    let mut last: Option<Vec3> = None;
    for &coord in coords {
        if let Some(prev) = last {
            length += (coord - prev).length();
        }
        last = Some(coord);
    }
    length
}

/// `resample_curve(coords, length, amount, symmetrical, offset_first, keep_tip)`（无发线）。
///
/// 按原版逐行：`dist_sum` 到达步长时取值并归零（不扣除超出量）；首点以末点为前驱；
/// 点数恰为 amount-1 时补倒数第二个采样点（原版写法）。
pub fn resample_curve(
    coords: &[Vec3],
    length: f32,
    amount: usize,
    symmetrical: bool,
    offset_first: bool,
    keep_tip: bool,
) -> Vec<Vec3> {
    let mut resampled: Vec<Vec3> = Vec::new();
    let mut dist_sum = 0.0_f32;
    let dist = if keep_tip { length / (amount as f32 - 1.0) } else { length / amount as f32 };
    for (i, &coord) in coords.iter().enumerate() {
        if resampled.is_empty() && symmetrical {
            if coord == coords[0] {
                continue;
            }
            let prev = coords[(i + coords.len() - 1) % coords.len()];
            dist_sum += (coord - prev).length();
            if dist_sum >= dist / 2.0 {
                dist_sum = 0.0;
                resampled.push(coord);
            }
            continue;
        }
        let prev = if i == 0 {
            if offset_first {
                coords[coords.len() - 1]
            } else {
                resampled.push(coord);
                continue;
            }
        } else {
            coords[i - 1]
        };
        dist_sum += (coord - prev).length();
        if dist_sum < dist {
            continue;
        }
        dist_sum = 0.0;
        resampled.push(coord);
    }
    if resampled.len() + 1 == amount && coords.len() >= 2 {
        resampled.push(coords[coords.len() - 2]);
    }
    resampled
}

/// 排序辅助：给夹具测试用，避免未使用 Ordering 警告。
#[allow(dead_code)]
fn _clamp_cmp(a: f32, b: f32) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_points_produce_linear_curve() {
        let points = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 0.0, 3.0)];
        let curve = generate_nurbs_curve(&points, 2, 31);
        assert_eq!(curve.len(), 31);
        assert!((curve[0] - points[0]).length() < 1e-5);
        assert_eq!(curve[30], points[3]);
        for p in &curve {
            assert!((p.x).abs() < 1e-4 && (p.y).abs() < 1e-4);
        }
    }

    #[test]
    fn curve_length_matches_polyline() {
        let coords = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(3.0, 0.0, 0.0), Vec3::new(3.0, 4.0, 0.0)];
        assert!((get_curve_length(&coords) - 7.0).abs() < 1e-5);
    }

    #[test]
    fn resample_returns_start_and_tip_like_original() {
        let coords: Vec<Vec3> = (0..=10).map(|i| Vec3::new(i as f32 * 0.1, 0.0, 0.0)).collect();
        let out = resample_curve(&coords, 1.0, 4, false, true, false);
        assert_eq!(out.len(), 4);
        assert!((out[0] - coords[0]).length() < 1e-6);
        assert!((out[3] - coords[9]).length() < 1e-6);
    }
}
