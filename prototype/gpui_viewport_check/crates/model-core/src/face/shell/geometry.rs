//! 头壳的焊接拓扑与口裂几何（P2-1 修正）。
//!
//! GLB 的头壳按 UV/法线拆点：原始索引上有 426 个碎片、10,863 条假边界边。
//! 直接在原始索引上做拓扑分析只会得到一堆碎片环，拿不到真正的眼孔环，也
//! 拿不到唇缘折点。所以这一层先按位置焊接，再在焊接网格上做两件事：
//!
//! * `boundary_loops`：眼孔边界环（上睑骨、睫毛阈值、眼睑权重带都靠它）；
//! * `lip_curves`：按 x 切片找唇缘，给出**口裂线**——缝两侧两条唇缘的实测
//!   曲线。
//!
//! 唇缝是**折进去的沟，不是洞**：上唇缘折进腭侧内壁、下唇缘折进口腔底，唇缘
//! 是零厚度折边，两片唇只在嘴角相连。所以唇缘不能靠「找洞」，只能靠「沿剖面
//! 链走，看走向在哪里翻转」：
//!
//! 1. 每个 x 切片把剖面点按邻接分链；
//! 2. 每条链取自己最靠前（y 最小）的点作锚点——锚点一定在外皮上；
//! 3. 从锚点沿链向两个方向走，各取**第一个走向翻转点**作唇缘候选；
//! 4. 只取锚点最靠前的两条链配对（内部封闭时用同一条链的两个候选，要求链上
//!    路径 ≥ 2×直线距离）。
//!
//! 内壁深处的折点必然排在唇缘之后，进不了候选；口腔内部（内壁、口腔底、喉咙
//! 开口）因此混不进唇缝。
//!
//! 为什么口裂线必须是两条曲线而不是一条高度阈值：实测上唇缘比下唇缘还低
//! 0.001–0.0017（两片唇互相咬合），任何高度阈值都分不开它们。真正能分开
//! 的是「缝线两侧」——缝线穿过两片唇之间的空隙，上唇外皮与腭侧内壁在一侧，
//! 下唇外皮与口腔底在另一侧。

use std::collections::{HashMap, HashSet};

use super::mouth::seam_signed;

use glam::Vec3;

use crate::face_bones::ShellMesh;

/// 焊接容差（SHA 单位）。
pub(super) const WELD_TOLERANCE: f32 = 1e-5;
/// 唇缘搜索窗口相对下牙包围盒的余量（本资产实测标定）。
pub(super) const WINDOW_Y_FRONT: f32 = 0.068;
/// 嘴角处唇缘会后退到下牙前方之后，窗口必须留出这一段，否则嘴角外侧检不出折点。
pub(super) const WINDOW_Y_BACK: f32 = 0.045;
pub(super) const WINDOW_Z_BELOW: f32 = 0.041;
pub(super) const WINDOW_Z_ABOVE: f32 = 0.004;
/// 切片步长；抖动用来避开恰好落在切片上的顶点（否则三角形退化）。
pub(super) const SLICE_STEP: f32 = 0.004;
pub(super) const SLICE_JITTER: f32 = 1.3e-6;
/// 剖面链上相邻两点的容差：小于它视为重复点（平台），不参与走向判断。
pub(super) const CHAIN_TOLERANCE: f32 = 1e-6;
/// 落在缝线上的顶点（两条唇缘本身）按离哪条唇缘曲线近归属。
pub(super) const SEAM_EPSILON: f32 = 0.002;
/// 缝端点之外径向软过渡的半径（以端点为圆心），按**检出缝宽**的比例定标。
///
/// 原来写死绝对长度（0.03），只对 nren-12 这一张嘴成立：换资产嘴宽一变，
/// 过渡带就失配（宽嘴被撕、窄嘴过渡太宽）。按缝宽取比例后，过渡带跟着
/// 嘴宽走，换脸自动跟着走。
pub(super) const CORNER_RADIUS_RATIO: f32 = 0.2;
/// 软过渡在缝线法向上的半宽，同样按缝宽比例定标。
pub(super) const CORNER_HALF_WIDTH_RATIO: f32 = 0.2;
/// 多数表决修正的轮数。
pub(super) const SMOOTHING_PASSES: usize = 4;

/// smoothstep 渐变。
pub fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let span = edge1 - edge0;
    if span.abs() <= 1e-9 {
        return if value < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((value - edge0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 焊接后的头壳，以及 原始顶点 → 焊接顶点 的映射。
pub struct WeldedShell {
    pub mesh: ShellMesh,
    pub raw_to_welded: Vec<u32>,
}

/// 按位置焊接头壳。退化三角形（焊接后两点重合）直接丢掉。
pub fn weld(positions: &[Vec3], triangles: &[[u32; 3]]) -> WeldedShell {
    let inverse = 1.0 / WELD_TOLERANCE;
    let mut lookup: HashMap<(i64, i64, i64), u32> = HashMap::with_capacity(positions.len());
    let mut welded: Vec<Vec3> = Vec::with_capacity(positions.len());
    let mut raw_to_welded: Vec<u32> = Vec::with_capacity(positions.len());
    for point in positions {
        let key = (
            (point.x * inverse).round() as i64,
            (point.y * inverse).round() as i64,
            (point.z * inverse).round() as i64,
        );
        let index = *lookup.entry(key).or_insert_with(|| {
            welded.push(*point);
            (welded.len() - 1) as u32
        });
        raw_to_welded.push(index);
    }
    let mut welded_triangles = Vec::with_capacity(triangles.len());
    for [a, b, c] in triangles {
        let (ia, ib, ic) = (
            raw_to_welded[*a as usize],
            raw_to_welded[*b as usize],
            raw_to_welded[*c as usize],
        );
        if ia != ib && ib != ic && ia != ic {
            welded_triangles.push([ia, ib, ic]);
        }
    }
    WeldedShell {
        mesh: ShellMesh { positions: welded, triangles: welded_triangles },
        raw_to_welded,
    }
}

/// 头壳的边界环（只出现一次的边）。返回每条环的顶点索引。
///
/// 必须在**焊接后**的网格上调用：原始索引上的边界边全是拆点造成的假边。
pub fn boundary_loops(shell: &ShellMesh) -> Vec<Vec<u32>> {
    let mut edge_counts: HashMap<(u32, u32), usize> = HashMap::new();
    for triangle in &shell.triangles {
        for (u, v) in [
            (triangle[0], triangle[1]),
            (triangle[1], triangle[2]),
            (triangle[2], triangle[0]),
        ] {
            let (a, b) = if u < v { (u, v) } else { (v, u) };
            *edge_counts.entry((a, b)).or_insert(0) += 1;
        }
    }
    let mut adjacency: HashMap<u32, Vec<u32>> = HashMap::new();
    for ((a, b), occurrences) in edge_counts {
        if occurrences == 1 {
            adjacency.entry(a).or_default().push(b);
            adjacency.entry(b).or_default().push(a);
        }
    }
    let mut visited: HashSet<u32> = HashSet::new();
    let mut loops = Vec::new();
    let mut starts: Vec<u32> = adjacency.keys().copied().collect();
    starts.sort_unstable();
    for start in starts {
        if visited.contains(&start) {
            continue;
        }
        let mut ring = Vec::new();
        let mut previous = start;
        let mut current = start;
        loop {
            ring.push(current);
            visited.insert(current);
            let neighbors = &adjacency[&current];
            let next = neighbors
                .iter()
                .find(|&&candidate| candidate != previous && !visited.contains(&candidate))
                .copied();
            match next {
                Some(next) => {
                    previous = current;
                    current = next;
                    if current == start {
                        break;
                    }
                }
                None => break,
            }
        }
        if ring.len() >= 6 {
            loops.push(ring);
        }
    }
    loops
}

/// 唇缘搜索窗口（矢状面内的 y/z 范围），由下牙包围盒定标。
#[derive(Clone, Copy, Debug)]
pub struct LipWindow {
    pub y_min: f32,
    pub y_max: f32,
    pub z_min: f32,
    pub z_max: f32,
}

impl LipWindow {
    /// 下牙包围盒 → 唇缘窗口。上下牙在此咬合，唇缘就在咬合面下方一点、
    /// 牙齿前方一段距离内。
    pub fn from_lower_teeth(min: Vec3, max: Vec3) -> Self {
        Self {
            y_min: min.y - WINDOW_Y_FRONT,
            y_max: min.y + WINDOW_Y_BACK,
            z_min: max.z - WINDOW_Z_BELOW,
            z_max: max.z + WINDOW_Z_ABOVE,
        }
    }
}

/// 一个切片上的唇缝检测诊断。
#[derive(Clone, Copy, Debug)]
pub struct SliceDiagnostic {
    /// 切片位置。
    pub x: f32,
    /// 两条唇缘的间距；这个切片没检出唇缝就是 `None`。
    pub gap: Option<f32>,
    /// 两条唇缘是否来自同一条剖面链（两片唇在这里已经连成一张皮）。
    pub same_chain: bool,
    /// 剖面链的数量。
    pub chains: usize,
    /// 唇窗内是否出现头壳边界边（内壁有开口）。
    pub boundary_in_window: bool,
    /// 从唇缘折点沿同一方向走到**第二个折点**的弧长；走不到就是 `None`。
    pub second_fold_arc: Option<f32>,
    /// 定向时是否交换了两条唇缘（负侧必须恒为下颌侧）。
    pub swapped: bool,
}

/// 唇缘曲线：每个 x 切片上，缝两侧两条唇缘的 (y, z)。
///
/// 两条唇缘**不分上下**：实测上唇缘的 z 反而低于下唇缘，用 z 大小判上下会错。
/// 分区只需要「缝线两侧 + 顶点属于哪张皮」，所以这里只保证**定向**：以
/// `edge_a` 为原点、`edge_a` → `edge_b` 为方向的有符号距离，负侧恒为下颌侧。
#[derive(Clone, Debug, Default)]
pub struct LipCurves {
    pub(super) xs: Vec<f32>,
    pub(super) edge_a: Vec<(f32, f32)>,
    pub(super) edge_b: Vec<(f32, f32)>,
    /// 两条唇缘各自的网格边（焊接顶点对）：内壁归属泛洪的种子。
    pub(super) seed_head: Vec<(u32, u32)>,
    pub(super) seed_jaw: Vec<(u32, u32)>,
    pub(super) diagnostics: Vec<SliceDiagnostic>,
}

impl LipCurves {
    /// 检出唇缝的 x 范围，也就是缝的两端（左右不对称）；嘴角外侧没有唇缝。
    pub fn x_range(&self) -> Option<(f32, f32)> {
        match (self.xs.first(), self.xs.last()) {
            (Some(first), Some(last)) => Some((*first, *last)),
            _ => None,
        }
    }

    pub fn sample_count(&self) -> usize {
        self.xs.len()
    }

    pub(super) fn sample(&self, x: f32) -> ((f32, f32), (f32, f32)) {
        let count = self.xs.len();
        if count == 1 {
            return (self.edge_a[0], self.edge_b[0]);
        }
        let clamped = x.clamp(self.xs[0], self.xs[count - 1]);
        let mut index = 0;
        while index + 2 < count && self.xs[index + 1] < clamped {
            index += 1;
        }
        let (x0, x1) = (self.xs[index], self.xs[index + 1]);
        let t = ((clamped - x0) / (x1 - x0).max(1e-9)).clamp(0.0, 1.0);
        let lerp = |a: (f32, f32), b: (f32, f32)| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        (
            lerp(self.edge_a[index], self.edge_a[index + 1]),
            lerp(self.edge_b[index], self.edge_b[index + 1]),
        )
    }

    /// 该点属于下颌片（下唇外皮 + 口腔底 + 下巴）的比例。
    ///
    /// 判据是**缝线两侧**：缝线穿过两条唇缘之间的空隙，缝线一侧是上唇外皮与
    /// 腭侧内壁（→ head），另一侧是下唇外皮与口腔底（→ jaw）。
    /// 缝线法向的有符号距离：负 = 下颌侧，正 = 上颌侧。
    pub(super) fn signed_distance(&self, point: Vec3) -> f32 {
        let ((a_y, a_z), (b_y, b_z)) = self.sample(point.x);
        seam_signed((a_y, a_z), (b_y, b_z), (point.y, point.z))
    }

    /// 缝线两侧的硬标签：1 = 下颌片，0 = 上颌片。
    pub(super) fn hard_label(&self, point: Vec3) -> u8 {
        let signed = self.signed_distance(point);
        if signed.abs() < SEAM_EPSILON {
            // 两条唇缘本身恰好落在缝线上，有符号距离为 0，判不出片归属。
            // 它们离各自的唇缘曲线要近得多（两片唇在 y 上差约 0.01）。
            let ((a_y, a_z), (b_y, b_z)) = self.sample(point.x);
            let to_a = (point.y - a_y).powi(2) + (point.z - a_z).powi(2);
            let to_b = (point.y - b_y).powi(2) + (point.z - b_z).powi(2);
            return if to_b < to_a { 1 } else { 0 };
        }
        if signed < 0.0 { 1 } else { 0 }
    }

    /// 唇缝检测的诊断报告（`--lip-gap` 打印）。
    pub fn report(&self) -> String {
        let mut out = String::from("LIP GAP (anchor-walk rule)\n");
        out.push_str("x        gap      same_chain  chains  boundary  2nd_fold_arc  swapped\n");
        for entry in &self.diagnostics {
            let gap = entry
                .gap
                .map_or_else(|| "-".to_string(), |value| format!("{value:.4}"));
            let arc = entry
                .second_fold_arc
                .map_or_else(|| "-".to_string(), |value| format!("{value:.4}"));
            out.push_str(&format!(
                "{:+.3}   {:<8} {:<11} {:<7} {:<9} {:<13} {}\n",
                entry.x,
                gap,
                if entry.same_chain { "yes" } else { "no" },
                entry.chains,
                if entry.boundary_in_window { "yes" } else { "no" },
                arc,
                if entry.swapped { "yes" } else { "no" },
            ));
        }
        match self.x_range() {
            Some((low, high)) => out.push_str(&format!(
                "detected x range: [{low:+.4}, {high:+.4}] slices={}\n",
                self.xs.len()
            )),
            None => out.push_str("detected x range: none\n"),
        }
        let detected = self.diagnostics.iter().filter(|entry| entry.gap.is_some());
        out.push_str(&format!(
            "same-chain slices: {}\n",
            self.diagnostics
                .iter()
                .filter(|entry| entry.gap.is_some() && entry.same_chain)
                .count()
        ));
        out.push_str(&format!(
            "slices with a boundary edge in the window: {}\n",
            self.diagnostics.iter().filter(|entry| entry.boundary_in_window).count()
        ));
        out.push_str(&format!(
            "swapped slices: {}\n",
            self.diagnostics
                .iter()
                .filter(|entry| entry.gap.is_some() && entry.swapped)
                .count()
        ));
        let separations: Vec<f32> = detected.filter_map(|entry| entry.gap).collect();
        if let (Some(low), Some(high)) = (
            separations.iter().copied().min_by(f32::total_cmp),
            separations.iter().copied().max_by(f32::total_cmp),
        ) {
            out.push_str(&format!("gap separation: min {low:.4} max {high:.4}\n"));
        }
        out
    }
}

