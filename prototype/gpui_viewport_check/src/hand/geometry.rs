//! 手部几何：手掌平面的法线、手部区域切分、取景机位换算。
//!
//! 手掌是一块薄板，厚度方向是手部点云里方差最小的主轴。知道这块板的法线，
//! 就能把相机摆到正对掌面的位置——手指在画面里摊开，MediaPipe 的 21 个点
//! 才不会挤在几个像素里；否则远节骨段（DIP/TIP）回投影出来会被压扁成
//! 几毫米，手指骨头拿不到顶点权重。
//!
//! 法线取自网格自身的几何，不取人体检测的深度回投影：正面看手是「侧棱」，
//! 深度方向几乎没有信息，法线会被噪声带偏。

use glam::Vec3;

/// 3x3 对称阵的 Jacobi 特征分解。
///
/// 返回按特征值**升序**排列的 `(特征值, 特征向量)`。
fn symmetric_eigen(matrix: [[f32; 3]; 3]) -> ([f32; 3], [Vec3; 3]) {
    let mut a = matrix;
    let mut vectors = [[0.0_f32; 3]; 3];
    for (index, row) in vectors.iter_mut().enumerate() {
        row[index] = 1.0;
    }
    for _ in 0..32 {
        // 找绝对值最大的非对角元，做一次平面旋转把它消掉。
        let mut p = 0;
        let mut q = 1;
        let mut largest = a[0][1].abs();
        for i in 0..3 {
            for j in (i + 1)..3 {
                if a[i][j].abs() > largest {
                    largest = a[i][j].abs();
                    p = i;
                    q = j;
                }
            }
        }
        if largest < 1e-12 {
            break;
        }
        let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
        let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
        let c = 1.0 / (t * t + 1.0).sqrt();
        let s = t * c;
        let app = a[p][p];
        let aqq = a[q][q];
        let apq = a[p][q];
        for k in 0..3 {
            if k == p || k == q {
                continue;
            }
            let akp = a[k][p];
            let akq = a[k][q];
            a[k][p] = c * akp - s * akq;
            a[p][k] = a[k][p];
            a[k][q] = s * akp + c * akq;
            a[q][k] = a[k][q];
        }
        a[p][p] = app - t * apq;
        a[q][q] = aqq + t * apq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        for k in 0..3 {
            let vkp = vectors[k][p];
            let vkq = vectors[k][q];
            vectors[k][p] = c * vkp - s * vkq;
            vectors[k][q] = s * vkp + c * vkq;
        }
    }
    let mut order = [0_usize, 1, 2];
    order.sort_by(|left, right| a[*left][*left].total_cmp(&a[*right][*right]));
    let values = [
        a[order[0]][order[0]],
        a[order[1]][order[1]],
        a[order[2]][order[2]],
    ];
    let axes = [
        Vec3::new(vectors[0][order[0]], vectors[1][order[0]], vectors[2][order[0]]),
        Vec3::new(vectors[0][order[1]], vectors[1][order[1]], vectors[2][order[1]]),
        Vec3::new(vectors[0][order[2]], vectors[1][order[2]], vectors[2][order[2]]),
    ];
    (values, axes)
}

/// 点云的三条主轴与各自的展幅：`(轴, 展幅)`，按展幅从大到小排。
pub fn principal_axes(points: &[Vec3]) -> Option<[(Vec3, f32); 3]> {
    if points.len() < 16 {
        return None;
    }
    let count = points.len() as f32;
    let mut mean = Vec3::ZERO;
    for point in points {
        mean += *point;
    }
    mean /= count;
    let mut covariance = [[0.0_f32; 3]; 3];
    for point in points {
        let delta = *point - mean;
        for i in 0..3 {
            for j in 0..3 {
                covariance[i][j] += delta[i] * delta[j];
            }
        }
    }
    let (_values, axes) = symmetric_eigen(covariance);
    let mut out = [(Vec3::X, 0.0_f32); 3];
    for (slot, axis) in axes.into_iter().enumerate() {
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        for point in points {
            let value = (*point - mean).dot(axis);
            low = low.min(value);
            high = high.max(value);
        }
        out[slot] = (axis, high - low);
    }
    // 展幅大的排前面。
    out.sort_by(|left, right| right.1.total_cmp(&left.1));
    Some(out)
}

/// 四指在 21 点里的下标链：食指、中指、无名指、小指。
const FINGER_CHAINS: [[usize; 4]; 4] = [[5, 6, 7, 8], [9, 10, 11, 12], [13, 14, 15, 16], [17, 18, 19, 20]];

/// 指链两侧多少距离算「贴着网格」。
const COVERAGE_RADIUS: f32 = 0.015;

/// 点到折线的距离与沿折线的弧长。
fn polyline_coords(chain: &[Vec3], point: Vec3) -> (f32, f32) {
    let mut best = (f32::INFINITY, 0.0_f32);
    let mut start = 0.0_f32;
    for window in chain.windows(2) {
        let (head, tail) = (window[0], window[1]);
        let segment = tail - head;
        let length = segment.length();
        if length > 1e-9 {
            let raw = (point - head).dot(segment / length);
            let clamped = raw.clamp(0.0, length);
            let distance = point.distance(head + segment / length * clamped);
            if distance < best.0 {
                best = (distance, start + clamped);
            }
        }
        start += length;
    }
    best
}

/// 指链到网格的平均距离（米）：越小说明链越压在网格的手指上。
///
/// 指骨只能拿到它附近顶点的权重：链离网格越远，指骨越可能一根顶点都
/// 拿不到（"有骨头但手指不动"）。
pub fn chain_fit(points: &[Vec3], region: &[Vec3]) -> f32 {
    if points.is_empty() || region.is_empty() {
        return f32::INFINITY;
    }
    let mut total = 0.0_f32;
    for point in points {
        let mut nearest = f32::INFINITY;
        for vertex in region {
            let distance = point.distance(*vertex);
            if distance < nearest {
                nearest = distance;
            }
        }
        total += nearest;
    }
    total / points.len() as f32
}

/// 指链在网格上的贴合度：手指链被网格顶点覆盖的长度比例（0..1）。
///
/// 链悬空在网格之外时覆盖度接近 0——那种链建出来的指骨拿不到任何顶点
/// 权重，手指看着有骨头却不会动。这个指标用来挑机位。
pub fn chain_coverage(points: &[Vec3], region: &[Vec3]) -> f32 {
    if points.len() < 21 || region.is_empty() {
        return 0.0;
    }
    let mut total = 0.0_f32;
    for chain in FINGER_CHAINS {
        let polyline: Vec<Vec3> = chain.iter().map(|index| points[*index]).collect();
        let length: f32 = polyline
            .windows(2)
            .map(|window| window[1].distance(window[0]))
            .sum();
        if length < 1e-6 {
            continue;
        }
        // 网格顶点在链上的覆盖区间：垂距 d 的顶点覆盖弧长 ±√(r²−d²)。
        let mut intervals: Vec<(f32, f32)> = Vec::new();
        for vertex in region {
            let (distance, arc) = polyline_coords(&polyline, *vertex);
            if distance <= COVERAGE_RADIUS {
                let half = (COVERAGE_RADIUS * COVERAGE_RADIUS - distance * distance).sqrt();
                intervals.push((arc - half, arc + half));
            }
        }
        intervals.sort_by(|left, right| left.0.total_cmp(&right.0));
        let mut covered = 0.0_f32;
        let mut cursor = 0.0_f32;
        for (start, end) in intervals {
            let start = start.max(cursor);
            let end = end.min(length);
            if end > start {
                covered += end - start;
                cursor = end;
            }
        }
        total += (covered / length).min(1.0);
    }
    total / FINGER_CHAINS.len() as f32
}

/// 手掌区域的顶点：手腕附近的一个球。
///
/// 手掌是一块扁板：沿掌长最长、沿掌宽次之、沿掌厚最短。取手腕附近的球
/// 能只留下手掌，前臂和手指都不在里头（手指并拢时会污染主轴方向）。
pub fn palm_region(positions: &[Vec3], wrist: Vec3, radius: f32) -> Vec<Vec3> {
    positions
        .iter()
        .copied()
        .filter(|point| point.distance(wrist) <= radius)
        .collect()
}

/// 切出一只手的顶点：手腕外侧、且在手腕附近。
pub fn hand_region(positions: &[Vec3], wrist: Vec3, left: bool) -> Vec<Vec3> {
    positions
        .iter()
        .copied()
        .filter(|point| {
            let beyond = if left {
                point.x >= wrist.x - 0.03
            } else {
                point.x <= wrist.x + 0.03
            };
            beyond && point.distance(wrist) <= 0.6
        })
        .collect()
}

/// 把「相机该从哪一侧看」换算成视口的 `(yaw, pitch)`（度）。
///
/// 视口的相机方向是 `(sin(yaw)cos(pitch), sin(pitch), cos(yaw)cos(pitch))`，
/// 方向向量指向相机相对目标点的偏移。
pub fn camera_angles(direction: Vec3) -> (f32, f32) {
    let direction = direction.normalize_or_zero();
    let pitch = direction.y.clamp(-1.0, 1.0).asin().to_degrees();
    let yaw = direction.x.atan2(direction.z).to_degrees();
    (yaw, pitch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eigen_of_a_diagonal_matrix_keeps_the_axes() {
        let (values, axes) =
            symmetric_eigen([[4.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 9.0]]);
        assert!((values[0] - 1.0).abs() < 1e-5);
        assert!((values[1] - 4.0).abs() < 1e-5);
        assert!((values[2] - 9.0).abs() < 1e-5);
        assert!((axes[0].y.abs() - 1.0).abs() < 1e-4);
        assert!((axes[1].x.abs() - 1.0).abs() < 1e-4);
        assert!((axes[2].z.abs() - 1.0).abs() < 1e-4);
    }

    #[test]
    fn eigen_of_a_symmetric_matrix_splits_the_axes() {
        // [[2, 1], [1, 2]] 的特征值是 3 与 1，z 方向单独是 5。
        let (values, _axes) =
            symmetric_eigen([[2.0, 1.0, 0.0], [1.0, 2.0, 0.0], [0.0, 0.0, 5.0]]);
        assert!((values[0] - 1.0).abs() < 1e-4, "value {values:?}");
        assert!((values[1] - 3.0).abs() < 1e-4, "value {values:?}");
        assert!((values[2] - 5.0).abs() < 1e-4, "value {values:?}");
    }

    #[test]
    fn principal_axes_of_a_flat_plate_finds_the_thickness_axis() {
        // 一块 20cm x 10cm 的薄板，厚度 2cm，板面接近 xz 平面。
        let mut points = Vec::new();
        for i in 0..6 {
            for j in 0..4 {
                points.push(Vec3::new(
                    i as f32 * 0.04,
                    j as f32 * 0.005,
                    (i + j) as f32 * 0.02,
                ));
            }
        }
        let axes = principal_axes(&points).expect("plate has axes");
        // 展幅最大的那条轴是板面内最长的方向，最小的那条是厚度方向。
        assert!(axes[0].1 > axes[1].1 && axes[1].1 > axes[2].1);
        assert!(axes[0].1 > 0.15, "long axis extent {}", axes[0].1);
        assert!(axes[2].1 < 0.06, "thickness extent {}", axes[2].1);
    }

    #[test]
    fn camera_angles_round_trip_to_the_viewport_convention() {
        for direction in [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.6, 0.3, -0.5),
        ] {
            let (yaw, pitch) = camera_angles(direction);
            let yaw = yaw.to_radians();
            let pitch = pitch.to_radians();
            let rebuilt = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
            assert!(
                rebuilt.distance(direction.normalize()) < 1e-4,
                "{direction:?} -> ({yaw}, {pitch}) -> {rebuilt:?}"
            );
        }
    }
}
