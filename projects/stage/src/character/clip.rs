//! 动画片段采样、姿态混合、骨骼世界矩阵与行走速度估计。

use glam::{Mat4, Quat, Vec3};

use super::asset::{AnimationClip, ClipTrack, LocalTrs, NodeRest, TrackProperty};

/// 从节点静止变换得到全部节点的本地 TRS。
pub fn rest_locals(nodes: &[NodeRest]) -> Vec<LocalTrs> {
    nodes.iter().map(NodeRest::local).collect()
}

/// 由本地 TRS 求全部节点的资产空间世界矩阵。
///
/// 节点下标顺序任意（不假设父节点在前）；父节点缺失、越界或成环时按根节点处理。
pub fn compute_world(parents: &[Option<usize>], locals: &[LocalTrs]) -> Vec<Mat4> {
    fn world_of(
        index: usize,
        parents: &[Option<usize>],
        locals: &[LocalTrs],
        cache: &mut [Option<Mat4>],
        depth: usize,
    ) -> Mat4 {
        if let Some(matrix) = cache[index] {
            return matrix;
        }
        let local = locals.get(index).copied().unwrap_or_default().matrix();
        let matrix = match parents.get(index).copied().flatten() {
            Some(parent) if parent < locals.len() && parent != index && depth < 128 => {
                world_of(parent, parents, locals, cache, depth + 1) * local
            }
            _ => local,
        };
        cache[index] = Some(matrix);
        matrix
    }

    let mut cache: Vec<Option<Mat4>> = vec![None; locals.len()];
    for index in 0..locals.len() {
        world_of(index, parents, locals, &mut cache, 0);
    }
    cache
        .into_iter()
        .map(|matrix| matrix.unwrap_or(Mat4::IDENTITY))
        .collect()
}

/// 采样一个动画片段：先复制静止姿态，再用片段里的通道覆盖目标节点。
///
/// 时间按片段时长循环取模；片段时长非正或没有通道时保持静止姿态。
pub fn sample_pose(clip: &AnimationClip, time: f32, rest: &[LocalTrs], out: &mut [LocalTrs]) {
    let count = rest.len().min(out.len());
    out[..count].copy_from_slice(&rest[..count]);
    if clip.duration <= 1e-6 || clip.tracks.is_empty() {
        return;
    }
    let t = time.rem_euclid(clip.duration);
    for track in &clip.tracks {
        if track.node >= out.len() || track.times.is_empty() || track.values.is_empty() {
            continue;
        }
        let values = sample_track(track, t);
        let local = &mut out[track.node];
        match track.property {
            TrackProperty::Translation => {
                local.translation = Vec3::new(values[0], values[1], values[2]);
            }
            TrackProperty::Rotation => {
                let q = Quat::from_xyzw(values[0], values[1], values[2], values[3]);
                local.rotation = if q.length_squared() > 1e-12 {
                    q.normalize()
                } else {
                    Quat::IDENTITY
                };
            }
            TrackProperty::Scale => {
                local.scale = Vec3::new(values[0], values[1], values[2]);
            }
        }
    }
}

/// 采样单条轨道，返回最多 4 个分量（平移/缩放用前 3 个，旋转为四元数 xyzw）。
pub fn sample_track(track: &ClipTrack, time: f32) -> [f32; 4] {
    let stride = track.property.stride();
    let keys = track.times.len();
    let last = keys.saturating_sub(1);
    let read = |key: usize| -> [f32; 4] {
        let start = key.saturating_mul(stride);
        let mut out = [0.0f32; 4];
        if track.property == TrackProperty::Rotation {
            out[3] = 1.0;
        }
        for (offset, slot) in out.iter_mut().enumerate().take(stride) {
            if let Some(value) = track.values.get(start + offset) {
                *slot = *value;
            }
        }
        out
    };
    if keys == 0 || time <= track.times[0] || keys == 1 {
        return read(0);
    }
    if time >= track.times[last] {
        return read(last);
    }
    let hi = track.times.partition_point(|&t| t <= time).clamp(1, last);
    let lo = hi - 1;
    let a = read(lo);
    if track.step {
        return a;
    }
    let span = track.times[hi] - track.times[lo];
    if span <= 1e-9 {
        return a;
    }
    let alpha = ((time - track.times[lo]) / span).clamp(0.0, 1.0);
    let b = read(hi);
    match track.property {
        TrackProperty::Rotation => {
            let qa = Quat::from_xyzw(a[0], a[1], a[2], a[3]);
            let qb = Quat::from_xyzw(b[0], b[1], b[2], b[3]);
            let qa = if qa.length_squared() > 1e-12 {
                qa.normalize()
            } else {
                Quat::IDENTITY
            };
            let qb = if qb.length_squared() > 1e-12 {
                qb.normalize()
            } else {
                Quat::IDENTITY
            };
            let q = slerp_shortest(qa, qb, alpha);
            [q.x, q.y, q.z, q.w]
        }
        TrackProperty::Translation | TrackProperty::Scale => {
            let mut out = [0.0f32; 4];
            for i in 0..stride {
                out[i] = a[i] + (b[i] - a[i]) * alpha;
            }
            out
        }
    }
}

/// 最短路径球面插值；输入四元数先归一化，结果归一化。
pub fn slerp_shortest(a: Quat, b: Quat, t: f32) -> Quat {
    let a = if a.length_squared() > 1e-12 {
        a.normalize()
    } else {
        Quat::IDENTITY
    };
    let mut b = if b.length_squared() > 1e-12 {
        b.normalize()
    } else {
        Quat::IDENTITY
    };
    if a.dot(b) < 0.0 {
        b = -b;
    }
    let q = a.slerp(b, t.clamp(0.0, 1.0));
    if q.length_squared() > 1e-12 {
        q.normalize()
    } else {
        a
    }
}

/// 两份完整姿态按权重混合（权重 0 为 a，1 为 b）。
pub fn blend_poses(a: &[LocalTrs], b: &[LocalTrs], weight: f32, out: &mut [LocalTrs]) {
    let t = weight.clamp(0.0, 1.0);
    for (index, slot) in out.iter_mut().enumerate() {
        let la = a.get(index).copied().unwrap_or_default();
        let lb = b.get(index).copied().unwrap_or_default();
        *slot = LocalTrs {
            translation: la.translation.lerp(lb.translation, t),
            rotation: slerp_shortest(la.rotation, lb.rotation, t),
            scale: la.scale.lerp(lb.scale, t),
        };
    }
}

/// 计算蒙皮调色板：palette[i] = model × 关节世界矩阵 × 逆绑定矩阵。
pub fn joint_palette(
    joint_nodes: &[usize],
    inverse_bind: &[Mat4],
    worlds: &[Mat4],
    model: Mat4,
) -> Vec<Mat4> {
    joint_nodes
        .iter()
        .zip(inverse_bind.iter())
        .map(|(&node, inverse_bind)| {
            let world = worlds.get(node).copied().unwrap_or(Mat4::IDENTITY);
            model * world * *inverse_bind
        })
        .collect()
}

/// 原地循环步态片段的支撑脚速度估计结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WalkSpeedEstimate {
    /// 原生单位每秒（乘以角色缩放后得到米每秒）。
    pub speed_native: f32,
    /// 参与速度平均的支撑相采样数。
    pub support_samples: usize,
    /// 所有脚部采样对数。
    pub total_samples: usize,
    /// 是否有足够支撑相样本；为假时使用按身高的经验值。
    pub estimated: bool,
}

/// 从行走片段的支撑相脚部后移速度估计前进速度（原生单位/秒）。
///
/// 约定角色面向 +Z、片段原地循环：支撑脚贴地并向 -Z 移动，负的 vz 即步速。
/// 不依赖具体资产，按采样得到的脚骨世界坐标直接计算。
pub fn estimate_walk_speed(
    parents: &[Option<usize>],
    rest: &[LocalTrs],
    native_height: f32,
    clip: &AnimationClip,
    foot_nodes: [usize; 2],
) -> WalkSpeedEstimate {
    let samples = 48usize;
    let duration = clip.duration;
    let height = native_height.max(1e-4);
    let fallback = WalkSpeedEstimate {
        speed_native: 0.55 * height,
        support_samples: 0,
        total_samples: 0,
        estimated: false,
    };
    if duration <= 1e-4 {
        return fallback;
    }
    let dt = duration / samples as f32;
    let mut locals = rest.to_vec();
    let mut positions: [Vec<Vec3>; 2] = [
        Vec::with_capacity(samples + 1),
        Vec::with_capacity(samples + 1),
    ];
    for step in 0..=samples {
        let time = step as f32 * dt;
        sample_pose(clip, time, rest, &mut locals);
        let worlds = compute_world(parents, &locals);
        for foot in 0..2 {
            let position = worlds
                .get(foot_nodes[foot])
                .map(|matrix| matrix.w_axis.truncate())
                .unwrap_or(Vec3::ZERO);
            positions[foot].push(position);
        }
    }
    let band = (0.035 * height).max(1e-4);
    let mut sum = 0.0f32;
    let mut support = 0usize;
    let mut total = 0usize;
    for foot in 0..2 {
        let series = &positions[foot];
        let min_y = series
            .iter()
            .map(|position| position.y)
            .fold(f32::INFINITY, f32::min);
        for step in 0..samples {
            let a = series[step];
            let b = series[step + 1];
            let vz = (b.z - a.z) / dt;
            let mid_y = (a.y + b.y) * 0.5;
            total += 1;
            if mid_y <= min_y + band && vz < -0.02 * height {
                sum += -vz;
                support += 1;
            }
        }
    }
    if support < 4 {
        return WalkSpeedEstimate {
            speed_native: fallback.speed_native,
            support_samples: support,
            total_samples: total,
            estimated: false,
        };
    }
    let speed = sum / support as f32;
    let compressed = speed.clamp(0.22 * height, 1.5 * height);
    WalkSpeedEstimate {
        speed_native: compressed,
        support_samples: support,
        total_samples: total,
        estimated: speed.is_finite() && speed > 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::asset::{AnimationClip, ClipTrack};

    #[test]
    fn samples_linear_and_wrapping_clip() {
        let rest = vec![LocalTrs::default(), LocalTrs::default()];
        let clip = AnimationClip {
            name: "test".into(),
            duration: 2.0,
            tracks: vec![
                ClipTrack {
                    node: 0,
                    property: TrackProperty::Translation,
                    times: vec![0.0, 2.0],
                    values: vec![0.0, 0.0, 0.0, 0.0, 2.0, 0.0],
                    step: false,
                },
                ClipTrack {
                    node: 1,
                    property: TrackProperty::Rotation,
                    times: vec![0.0, 1.0],
                    values: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.70710677, 0.0, 0.70710677],
                    step: false,
                },
            ],
            channels_total: 2,
            skipped_channels: 0,
            cubic_channels: 0,
        };
        let mut out = vec![LocalTrs::default(); 2];
        sample_pose(&clip, 1.0, &rest, &mut out);
        assert!((out[0].translation.y - 1.0).abs() < 1e-5);
        assert!((out[1].rotation.y - 0.70710677).abs() < 1e-4);
        // 循环取模：2.5 等价 0.5
        sample_pose(&clip, 2.5, &rest, &mut out);
        assert!((out[0].translation.y - 0.5).abs() < 1e-5);
    }

    #[test]
    fn blends_poses_with_shortest_rotation() {
        let a = vec![LocalTrs {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }];
        let b = vec![LocalTrs {
            translation: Vec3::new(2.0, 0.0, 0.0),
            rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            scale: Vec3::splat(2.0),
        }];
        let mut out = vec![LocalTrs::default()];
        blend_poses(&a, &b, 0.5, &mut out);
        assert!((out[0].translation.x - 1.0).abs() < 1e-6);
        assert!((out[0].scale.x - 1.5).abs() < 1e-6);
        assert!((out[0].rotation.y - (std::f32::consts::FRAC_PI_8).sin()).abs() < 1e-4);
    }
}
