//! 图像 landmark → SHA 空间 3D 点。
//!
//! 做法与 `face::annotate` 一致：MediaPipe 给的是图像坐标，真正的深度从渲染
//! 的深度缓冲取，再通过相机矩阵反投影。搜��半径递增（1→2→4→8→16 px），
//! 取**最靠前**的有效表面采样点——轮廓上的 landmark 落在没有几何的像素上，
//! 复用邻点深度会把点推到颅骨里。

use glam::Vec3;

use crate::face_shot::FaceFrame;

use super::detect::LandmarkPoint;

/// 搜索半径（像素），逐级放大直到命中表面。
const SEARCH_RADII: [i64; 5] = [1, 2, 4, 8, 16];

/// 把一个图像 landmark 反投影成 SHA 空间点。
///
/// 返回 `None` 表示这个像素周围没有几何（背景或空洞），该点只能标成缺失。
pub fn backproject_sha(frame: &FaceFrame, landmark: &LandmarkPoint) -> Option<Vec3> {
    backproject_glb(frame, landmark).map(glb_to_sha)
}

/// GLB 场景空间点（Y-up）→ SHA 空间点（Z-up）。
///
/// 与 `face_bones::glb_point_to_sha` 同一套转换：`(x, -z, y)`。
pub fn glb_to_sha(point: Vec3) -> Vec3 {
    Vec3::new(point.x, -point.z, point.y)
}

/// 反投影到渲染场景空间（GLB Y-up）。
pub fn backproject_glb(frame: &FaceFrame, landmark: &LandmarkPoint) -> Option<Vec3> {
    let column = (landmark.x * frame.width as f32).floor() as i64;
    let row = (landmark.y * frame.height as f32).floor() as i64;
    if column < 0 || row < 0 || column >= frame.width as i64 || row >= frame.height as i64 {
        return None;
    }
    // (column, row, depth) of the front-most sample found so far.
    let mut best: Option<(i64, i64, f32)> = None;
    'search: for radius in SEARCH_RADII {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let (x, y) = (column + dx, row + dy);
                if x < 0 || y < 0 || x >= frame.width as i64 || y >= frame.height as i64 {
                    continue;
                }
                let sample = frame.depth[y as usize * frame.width as usize + x as usize];
                if !sample.is_finite() || sample >= 0.99999 {
                    continue;
                }
                if best.is_none_or(|(_, _, front)| sample < front) {
                    best = Some((x, y, sample));
                }
            }
        }
        if best.is_some() {
            break 'search;
        }
    }
    let (column, row, depth) = best?;
    let ndc = Vec3::new(
        (column as f32 + 0.5) / frame.width as f32 * 2.0 - 1.0,
        1.0 - (row as f32 + 0.5) / frame.height as f32 * 2.0,
        depth,
    );
    let ndc = glam::Vec4::new(ndc.x, ndc.y, ndc.z, 1.0);
    let world = frame.view_projection_inverse * ndc;
    let world = world.truncate() / world.w;
    Some(world)
}
