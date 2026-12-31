//! 三轴手柄的投影、命中与拖动增量换算（纯数学，不碰窗口与 GPU）。

use glam::{Mat4, Quat, Vec3};
use stage::{
    camera::Camera,
    editor::{TransformDelta, TransformKind, TransformSpace},
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// 一根轴手柄在视口局部逻辑像素里的线段与增量轴向量。
#[derive(Debug, Clone, Copy)]
pub struct AxisHandle {
    pub index: usize,
    pub origin: Vec2,
    pub end: Vec2,
    pub visible: bool,
    /// 传给 `TransformDelta` 的轴向量：世界空间用世界单位轴，局部空间按事务约定换算。
    pub delta_axis: Vec3,
}

/// 世界点投影到视口局部逻辑像素；相机背后返回 None。
///
/// 物理视口像素除以 `scale` 得逻辑像素，与 `ViewportLayout` 的换算口径一致。
/// 世界点投影到视口内框（物理像素 `(x, y, w, h)`，输出画幅 letterbox 内）的逻辑像素；
/// 相机背后或内框为空时返回 None。
pub fn project_to_logical_in_rect(
    camera: &Camera,
    point: Vec3,
    rect_px: (f32, f32, f32, f32),
    scale: f32,
) -> Option<Vec2> {
    let (rx, ry, rw, rh) = rect_px;
    if rw <= 0.0 || rh <= 0.0 || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let clip = camera.view_projection() * point.extend(1.0);
    if clip.w <= 1e-5 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    Some(Vec2::new(
        (rx + (ndc.x * 0.5 + 0.5) * rw) / scale,
        (ry + (0.5 - ndc.y * 0.5) * rh) / scale,
    ))
}

/// 计算三轴手柄：世界空间画世界轴，局部空间画对象旋转后的轴；
/// 投影与内框裁剪口径由 `rect_px` 给出（输出画幅 letterbox 内框）。
pub fn axis_handles_in_rect(
    camera: &Camera,
    world: Mat4,
    local_rotation: Quat,
    kind: TransformKind,
    space: TransformSpace,
    rect_px: (f32, f32, f32, f32),
    scale: f32,
    handle_len: f32,
) -> [AxisHandle; 3] {
    let origin_world = world.w_axis.truncate();
    let world_axes = [Vec3::X, Vec3::Y, Vec3::Z];
    let local_axes = [
        world.x_axis.truncate().normalize_or_zero(),
        world.y_axis.truncate().normalize_or_zero(),
        world.z_axis.truncate().normalize_or_zero(),
    ];
    let origin_proj = project_to_logical_in_rect(camera, origin_world, rect_px, scale);
    let mut out = [AxisHandle {
        index: 0,
        origin: Vec2::new(0.0, 0.0),
        end: Vec2::new(0.0, 0.0),
        visible: false,
        delta_axis: Vec3::X,
    }; 3];
    for index in 0..3 {
        let draw_dir = match space {
            TransformSpace::World => world_axes[index],
            TransformSpace::Local => local_axes[index],
        };
        let delta_axis = delta_axis(kind, space, local_rotation, index);
        let end_proj = project_to_logical_in_rect(
            camera,
            origin_world + draw_dir * handle_len,
            rect_px,
            scale,
        );
        let (Some(origin), Some(end)) = (origin_proj, end_proj) else {
            continue;
        };
        out[index] = AxisHandle {
            index,
            origin,
            end,
            visible: draw_dir.length_squared() > 1e-8,
            delta_axis,
        };
    }
    out
}

/// 增量轴向量：平移的局部事务把偏移加到父空间平移上，因此要乘局部旋转；
/// 局部旋转事务的轴写在对象自身坐标系里，直接取单位轴。
fn delta_axis(kind: TransformKind, space: TransformSpace, rotation: Quat, index: usize) -> Vec3 {
    let unit = match index {
        0 => Vec3::X,
        1 => Vec3::Y,
        _ => Vec3::Z,
    };
    match (kind, space) {
        (TransformKind::Translate, TransformSpace::Local) => (rotation * unit).normalize_or_zero(),
        _ => unit,
    }
}

/// 把线段裁剪到视口矩形 `[inset, 宽-inset] × [inset, 高-inset]`（Liang–Barsky）。
///
/// 手柄端点落在视口外时，叠加层不能画到视口之外：这里返回视口内的那一段，
/// 整条线段都在视口外时返回 `None`。`inset` 用来给描边留出半线宽，
/// 绘制时取最大线宽的一半，命中测试取 0。
#[cfg(test)]
pub fn clip_segment(
    origin: Vec2,
    end: Vec2,
    viewport: (f32, f32),
    inset: f32,
) -> Option<(Vec2, Vec2)> {
    clip_segment_to_rect(origin, end, (0.0, 0.0, viewport.0, viewport.1), inset)
}

/// 把线段裁剪到内框 `(x, y, w, h)` 的内缩矩形；整段在外时返回 None。
pub fn clip_segment_to_rect(
    origin: Vec2,
    end: Vec2,
    rect: (f32, f32, f32, f32),
    inset: f32,
) -> Option<(Vec2, Vec2)> {
    let (rx, ry, width, height) = rect;
    if width <= 0.0 || height <= 0.0 || inset < 0.0 || inset * 2.0 >= width || inset * 2.0 >= height
    {
        return None;
    }
    let dx = end.x - origin.x;
    let dy = end.y - origin.y;
    let mut t0 = 0.0f32;
    let mut t1 = 1.0f32;
    // 四条边界：x >= 左+inset、x <= 右-inset、y >= 上+inset、y <= 下-inset。
    let edges = [
        (-dx, origin.x - (rx + inset)),
        (dx, (rx + width - inset) - origin.x),
        (-dy, origin.y - (ry + inset)),
        (dy, (ry + height - inset) - origin.y),
    ];
    for (p, q) in edges {
        if p.abs() < 1e-8 {
            if q < 0.0 {
                return None;
            }
            continue;
        }
        let ratio = q / p;
        if p < 0.0 {
            if ratio > t1 {
                return None;
            }
            t0 = t0.max(ratio);
        } else {
            if ratio < t0 {
                return None;
            }
            t1 = t1.min(ratio);
        }
    }
    Some((
        Vec2::new(origin.x + dx * t0, origin.y + dy * t0),
        Vec2::new(origin.x + dx * t1, origin.y + dy * t1),
    ))
}

/// 点是否落在视口矩形内（边界算在内）。
/// 点是否落在内框矩形内（边界算在内）。
pub fn point_in_rect(point: Vec2, rect: (f32, f32, f32, f32)) -> bool {
    let (rx, ry, rw, rh) = rect;
    point.x >= rx && point.y >= ry && point.x <= rx + rw && point.y <= ry + rh
}

/// 命中最近的轴手柄；阈值以视口局部逻辑像素计。
///
/// 只认视口内、且裁剪后仍然可见的那一段：点在视口外直接不命中，
/// 整条轴都在视口外时也不命中（画不出来的手柄不能拖）。
#[cfg(test)]
pub fn hit_axis_in_viewport(
    handles: &[AxisHandle; 3],
    point: Vec2,
    radius: f32,
    viewport: (f32, f32),
) -> Option<usize> {
    hit_axis_in_rect(handles, point, radius, (0.0, 0.0, viewport.0, viewport.1))
}

/// 命中内框内最近的轴手柄；点在内框外或整条轴都在内框外时不命中。
pub fn hit_axis_in_rect(
    handles: &[AxisHandle; 3],
    point: Vec2,
    radius: f32,
    rect: (f32, f32, f32, f32),
) -> Option<usize> {
    if !point_in_rect(point, rect) {
        return None;
    }
    let mut best: Option<(usize, f32)> = None;
    for handle in handles {
        if !handle.visible {
            continue;
        }
        let Some((start, end)) = clip_segment_to_rect(handle.origin, handle.end, rect, 0.0) else {
            continue;
        };
        let distance = point_segment_distance(point, start, end);
        if distance <= radius && best.is_none_or(|(_, best_distance)| distance < best_distance) {
            best = Some((handle.index, distance));
        }
    }
    best.map(|(index, _)| index)
}

pub fn point_segment_distance(point: Vec2, a: Vec2, b: Vec2) -> f32 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let length_sq = dx * dx + dy * dy;
    if length_sq <= 1e-8 {
        return ((point.x - a.x).powi(2) + (point.y - a.y).powi(2)).sqrt();
    }
    let t = (((point.x - a.x) * dx + (point.y - a.y) * dy) / length_sq).clamp(0.0, 1.0);
    let cx = a.x + dx * t;
    let cy = a.y + dy * t;
    ((point.x - cx).powi(2) + (point.y - cy).powi(2)).sqrt()
}

/// 指针从 `start` 移到 `current` 时相对初值的总增量。
pub fn drag_delta(
    start: (f32, f32),
    current: (f32, f32),
    origin: Vec2,
    end: Vec2,
    delta_axis: Vec3,
    handle_len: f32,
    kind: TransformKind,
    axis_index: usize,
) -> TransformDelta {
    let seg_x = end.x - origin.x;
    let seg_y = end.y - origin.y;
    let seg_len = (seg_x * seg_x + seg_y * seg_y).sqrt().max(1e-3);
    let ux = seg_x / seg_len;
    let uy = seg_y / seg_len;
    let along = (current.0 - start.0) * ux + (current.1 - start.1) * uy;
    let fraction = along / seg_len;
    match kind {
        TransformKind::Translate => TransformDelta::Translate(delta_axis * (fraction * handle_len)),
        TransformKind::Rotate => TransformDelta::Rotate {
            axis: delta_axis,
            degrees: fraction * 90.0,
        },
        TransformKind::Scale => {
            let factor = (1.0 + along * 0.006).clamp(0.05, 100.0);
            let scale = match axis_index {
                0 => Vec3::new(factor, 1.0, 1.0),
                1 => Vec3::new(1.0, factor, 1.0),
                _ => Vec3::new(1.0, 1.0, factor),
            };
            TransformDelta::Scale(scale)
        }
    }
}

/// 手柄世界长度：按相机到对象距离取比例，保证远近都可读、可拖。
pub fn handle_world_len(camera: &Camera, world: Mat4) -> f32 {
    let origin = world.w_axis.truncate();
    let distance = (camera.position - origin).length();
    (distance * 0.16).clamp(0.05, 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translate_drag_scales_with_handle_length() {
        let delta = drag_delta(
            (0.0, 0.0),
            (50.0, 0.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 0.0),
            Vec3::X,
            2.0,
            TransformKind::Translate,
            0,
        );
        let TransformDelta::Translate(offset) = delta else {
            panic!("应为平移增量");
        };
        assert!((offset.x - 1.0).abs() < 1e-5);
    }

    #[test]
    fn scale_drag_only_changes_the_dragged_axis() {
        let delta = drag_delta(
            (0.0, 0.0),
            (0.0, 100.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, 50.0),
            Vec3::Y,
            1.0,
            TransformKind::Scale,
            1,
        );
        let TransformDelta::Scale(scale) = delta else {
            panic!("应为缩放增量");
        };
        assert!((scale.y - 1.6).abs() < 1e-4 && scale.x == 1.0 && scale.z == 1.0);
    }

    #[test]
    fn hit_test_picks_nearest_axis_within_radius() {
        let handles = [
            AxisHandle {
                index: 0,
                origin: Vec2::new(0.0, 0.0),
                end: Vec2::new(100.0, 0.0),
                visible: true,
                delta_axis: Vec3::X,
            },
            AxisHandle {
                index: 1,
                origin: Vec2::new(0.0, 0.0),
                end: Vec2::new(0.0, 100.0),
                visible: true,
                delta_axis: Vec3::Y,
            },
            AxisHandle {
                index: 2,
                origin: Vec2::new(0.0, 0.0),
                end: Vec2::new(0.0, 0.0),
                visible: false,
                delta_axis: Vec3::Z,
            },
        ];
        let viewport = (600.0, 600.0);
        assert_eq!(
            hit_axis_in_viewport(&handles, Vec2::new(50.0, 3.0), 8.0, viewport),
            Some(0)
        );
        assert_eq!(
            hit_axis_in_viewport(&handles, Vec2::new(2.0, 60.0), 8.0, viewport),
            Some(1)
        );
        assert_eq!(
            hit_axis_in_viewport(&handles, Vec2::new(50.0, 50.0), 8.0, viewport),
            None
        );
    }

    /// 端点落在视口外的轴：裁剪后只剩视口内那一段。
    #[test]
    fn clip_segment_trims_axis_at_viewport_edge() {
        let (start, end) = clip_segment(
            Vec2::new(18.8, 398.1),
            Vec2::new(-55.7, 453.4),
            (600.0, 600.0),
            0.0,
        )
        .expect("轴有一段在视口内");
        assert!((start.x - 18.8).abs() < 1e-3 && (start.y - 398.1).abs() < 1e-3);
        assert!(end.x.abs() < 1e-3, "裁剪后端点应贴左缘：{end:?}");
        assert!(
            (end.y - 412.05).abs() < 0.1,
            "左缘交点 y 应为 412.05：{end:?}"
        );
    }

    #[test]
    fn clip_segment_drops_axis_fully_outside() {
        assert!(
            clip_segment(
                Vec2::new(-100.0, -100.0),
                Vec2::new(-50.0, -50.0),
                (600.0, 600.0),
                0.0,
            )
            .is_none()
        );
        // 描边留半线宽后，贴边的那一小段也不再画出去。
        let (_, end) = clip_segment(
            Vec2::new(18.8, 398.1),
            Vec2::new(-55.7, 453.4),
            (600.0, 600.0),
            2.0,
        )
        .expect("轴有一段在视口内");
        assert!(end.x >= 2.0 - 1e-4, "留白后端点不得越过内缩边界：{end:?}");
    }

    /// 画不出来的手柄不能拖：整条轴在视口外时，视口内的点不命中它。
    #[test]
    fn hit_axis_ignores_axis_outside_viewport() {
        let handles = [
            AxisHandle {
                index: 0,
                origin: Vec2::new(-12.0, 300.0),
                end: Vec2::new(-4.0, 300.0),
                visible: true,
                delta_axis: Vec3::X,
            },
            AxisHandle {
                index: 1,
                origin: Vec2::new(18.8, 398.1),
                end: Vec2::new(-55.7, 453.4),
                visible: true,
                delta_axis: Vec3::Y,
            },
            AxisHandle {
                index: 2,
                origin: Vec2::new(0.0, 0.0),
                end: Vec2::new(0.0, 0.0),
                visible: false,
                delta_axis: Vec3::Z,
            },
        ];
        let viewport = (600.0, 600.0);
        // 离视口外的 X 轴只有 6 像素，未裁剪时会误命中。
        assert_eq!(
            hit_axis_in_viewport(&handles, Vec2::new(2.0, 300.0), 8.0, viewport),
            None
        );
        // 裁剪后的蓝轴在左缘内侧仍可拾取。
        assert_eq!(
            hit_axis_in_viewport(&handles, Vec2::new(6.0, 408.0), 8.0, viewport),
            Some(1)
        );
        // 点在视口外不命中任何轴。
        assert_eq!(
            hit_axis_in_viewport(&handles, Vec2::new(-10.0, 415.0), 8.0, viewport),
            None
        );
    }
}
