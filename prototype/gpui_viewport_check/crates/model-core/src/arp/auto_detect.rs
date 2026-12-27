//! ARP 3.78.46 auto_rig_smart._auto_detect 的 BODY 分支：手动标记 + 身体网格 → *_auto 标记。
//!
//! 逐行对照原版源码（各段注释给出原文件行号）与后台 Blender 5.2.3 夹具
//! assets/arp/auto_detect_fixture.json（tools/arp_auto_detect_fixture.py 生成）。
//! 原版 LEGACY 手指网格探测（重网格/粒子/顶点图）属剔除范围，Studio 的手指 *_auto
//! 标记由 MediaPipe Hand 直接给出（见 pose_markers），这里只透传输入里已有的 *_auto 键。
//! 原版的 AI/手动标记 UI 也由 MediaPipe 自动检测替代（pose_markers）。
//!
//! 与 match_ref 一样，本模块只处理 BODY、arp_smart_sym = False、depth 可配。

use super::body_markers::BodyMarkers;
use super::match_ref::Side;
use crate::correction::mesh::Mesh;
use glam::{Mat3, Vec3};

mod arms;
mod feet;
mod legs;
mod spine;

/// 身体网格（顶点已是世界坐标，即 Studio 的 SHA 空间；对应原版 transform_apply 之后）。
pub struct BodyMesh<'a> {
    pub vertices: &'a [Vec3],
    /// 展平三角形顶点索引（长度是 3 的倍数）。
    pub triangles: &'a [u32],
}

/// scn.arp_smart_depth 等开关。
#[derive(Clone, Debug)]
pub struct AutoDetectInput {
    /// 深度用标记自身（true）还是网格前后表面中心（false）。
    pub smart_depth: bool,
}

#[derive(Clone, Debug)]
pub struct AutoDetectOutput {
    /// 全部 *_auto 标记（身体 + 透传的手指）。
    pub markers: BodyMarkers,
    /// scn.arp_foot_dir_l/r，下标与 Side::index() 一致。
    pub foot_dir: [Vec3; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutoDetectError {
    /// 必需的手动标记不存在（原版此处会取到 None 后抛错）。
    MissingMarker(String),
    /// 原版在对应位置置 error_during_auto_detect 并中断（或直接抛错）。
    Aborted(&'static str),
}

impl std::fmt::Display for AutoDetectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AutoDetectError::MissingMarker(name) => write!(f, "缺少标记 {name}"),
            AutoDetectError::Aborted(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for AutoDetectError {}

pub(super) type Result<T> = std::result::Result<T, AutoDetectError>;

/// 执行 _auto_detect 的 BODY 分支（不含原版 LEGACY 手指网格探测）。
pub fn auto_detect(
    markers: &BodyMarkers,
    body: &BodyMesh<'_>,
    input: &AutoDetectInput,
) -> Result<AutoDetectOutput> {
    let mesh = Mesh::new((body.vertices, body.triangles));
    let neighbors = neighbors_from(body.triangles, body.vertices.len());
    let (min, max) = bounds(body.vertices);
    let mut ctx = Ctx {
        mesh,
        vertices: body.vertices,
        neighbors,
        width: max.x - min.x,
        height: max.z - min.z,
        depth: max.y - min.y,
        markers,
        smart_depth: input.smart_depth,
        out: BodyMarkers::new(),
        foot_dir: [Vec3::ZERO; 2],
    };
    // 输入里已带的手指等 *_auto 标记（MediaPipe Hand 产出）原样透传。
    let carried: Vec<(String, Vec3)> = markers
        .names()
        .filter(|name| name.ends_with("_auto"))
        .filter_map(|name| markers.get(name).map(|point| (name.to_string(), point)))
        .collect();
    for (name, point) in carried {
        ctx.out.insert(name, point);
    }
    let shoulder_last = arms::arms(&mut ctx)?;
    feet::feet(&mut ctx)?;
    legs::legs(&mut ctx)?;
    spine::spine_and_head(&mut ctx, shoulder_last)?;
    Ok(AutoDetectOutput { markers: ctx.out, foot_dir: ctx.foot_dir })
}

/// 协议名：base + side 后缀 + "_auto"（如 ankle_loc.l_auto）。
pub(super) fn auto_name(base: &str, side: Side) -> String {
    format!("{base}{}_auto", side.suffix())
}

pub(super) struct Ctx<'a> {
    pub(super) mesh: Mesh,
    pub(super) vertices: &'a [Vec3],
    /// 三角形边邻接（vert.link_edges）。
    pub(super) neighbors: Vec<Vec<usize>>,
    /// body.dimensions（轴对齐包围盒尺寸）。
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) depth: f32,
    pub(super) markers: &'a BodyMarkers,
    pub(super) smart_depth: bool,
    pub(super) out: BodyMarkers,
    pub(super) foot_dir: [Vec3; 2],
}

impl Ctx<'_> {
    pub(super) fn marker(&self, name: &str) -> Result<Vec3> {
        self.markers
            .get(name)
            .ok_or_else(|| AutoDetectError::MissingMarker(name.to_string()))
    }

    pub(super) fn marker_opt(&self, name: &str) -> Option<Vec3> {
        self.markers.get(name)
    }

    /// BVHTree.ray_cast(origin, dir, distance)：沿 dir 最近命中点与距离。
    pub(super) fn ray_cast(&self, origin: Vec3, dir: Vec3, distance: f32) -> Option<(Vec3, f32)> {
        let length = dir.length();
        if length < 1e-9 || distance <= 0.0 {
            return None;
        }
        let unit = dir / length;
        let mut best: Option<f32> = None;
        self.mesh.line(origin, unit, distance, |s, _dot| {
            if s >= 0.0 && best.is_none_or(|b| s < b) {
                best = Some(s);
            }
        });
        best.map(|s| (origin + unit * s, s))
    }
}

/// tolerance_check(source, target, axis, tolerance, x_check=True, side)（原版 1170 行）。
pub(super) fn tolerance_check(
    source: Vec3,
    target: f32,
    axis: usize,
    tolerance: f32,
    side: Side,
) -> bool {
    let value = source.to_array()[axis];
    if value <= target + tolerance && value >= target - tolerance {
        return in_side(source, side);
    }
    false
}

/// tolerance_check_2(source, target, axis, axis2, tolerance, side)（原版 1181 行）。
pub(super) fn tolerance_check_2(
    source: Vec3,
    target: Vec3,
    axis: usize,
    axis2: usize,
    tolerance: f32,
    side: Side,
) -> bool {
    let a = source.to_array()[axis];
    let b = source.to_array()[axis2];
    let target = target.to_array();
    if a <= target[axis] + tolerance
        && a >= target[axis] - tolerance
        && b <= target[axis2] + tolerance
        && b >= target[axis2] - tolerance
    {
        return in_side(source, side);
    }
    false
}

pub(super) fn in_side(source: Vec3, side: Side) -> bool {
    match side {
        Side::Left => source.x > 0.0,
        Side::Right => source.x < 0.0,
    }
}

/// Blender Vector.angle(other)（弧度，非退化时）。
pub(super) fn angle_between(a: Vec3, b: Vec3) -> f32 {
    let denom = a.length() * b.length();
    if denom < 1e-12 {
        return 0.0;
    }
    (a.dot(b) / denom).clamp(-1.0, 1.0).acos()
}

/// maths_geo.project_point_onto_line。
pub(super) fn project_point_onto_line(a: Vec3, b: Vec3, p: Vec3) -> Vec3 {
    let ab = b - a;
    let len_sq = ab.dot(ab);
    if len_sq == 0.0 {
        return a;
    }
    a + ab * ((p - a).dot(ab) / len_sq)
}

/// maths_geo.rotate_point：绕 axis 过 origin 旋转 point。
pub(super) fn rotate_point(point: Vec3, angle: f32, axis: Vec3, origin: Vec3) -> Vec3 {
    let rot = Mat3::from_axis_angle(axis.normalize(), angle);
    origin + rot * (point - origin)
}

fn bounds(vertices: &[Vec3]) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for v in vertices {
        min = min.min(*v);
        max = max.max(*v);
    }
    (min, max)
}

/// 顶点邻接表（只保留网格边，与 vert.link_edges 一致）。
fn neighbors_from(triangles: &[u32], count: usize) -> Vec<Vec<usize>> {
    let mut neighbors = vec![Vec::new(); count];
    for tri in triangles.chunks_exact(3) {
        let ids = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        for k in 0..3 {
            let (a, b) = (ids[k], ids[(k + 1) % 3]);
            if a < count && b < count {
                if !neighbors[a].contains(&b) {
                    neighbors[a].push(b);
                }
                if !neighbors[b].contains(&a) {
                    neighbors[b].push(a);
                }
            }
        }
    }
    neighbors
}
