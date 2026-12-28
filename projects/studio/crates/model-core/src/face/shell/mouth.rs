//! Mouth-sheet partitioning and lip-curve walking.

use std::collections::{HashMap, HashSet, VecDeque};

use glam::Vec3;

#[path = "lip_guide.rs"]
mod lip_guide;

use crate::face_bones::ShellMesh;

use super::geometry::{smoothstep, LipCurves, LipWindow, SliceDiagnostic, CHAIN_TOLERANCE, CORNER_HALF_WIDTH_RATIO, CORNER_RADIUS_RATIO, SLICE_JITTER, SLICE_STEP, SMOOTHING_PASSES};

/// 口裂分区：每个焊接顶点属于哪一片，以及缝端点之外的软过渡。
#[derive(Clone)]
pub struct MouthSheet {
    curves: LipCurves,
    guided: bool,
    /// 每个焊接顶点的硬标签：0 = 上颌片，1 = 下颌片。
    labels: Vec<u8>,
    /// 缝的两端（x）：两端之内硬切换，两端之外以端点为圆心做径向软过渡。
    gap_left: f32,
    gap_right: f32,
    /// 两端在网格上的位置（两条唇缘的中点），径向软过渡的圆心。
    corner_left: Vec3,
    corner_right: Vec3,
    /// 角点过渡带半径与缝线法向半宽：按检出缝宽定标，换资产自动跟着嘴宽走。
    corner_radius: f32,
    corner_half_width: f32,
    /// 内壁归属诊断（缝两端切开后从两条唇缘泛洪）。
    ownership: OwnershipDiagnostics,
}

impl MouthSheet {
    /// 在焊接后的头壳上建立口裂分区。拿不到唇缘曲线时返回 `None`。
    ///
    /// `jaw_reference` 是下颌侧的参考点（下牙包围盒中心）：每个切片用它给两条
    /// 唇缘定向，保证有符号距离的负侧恒为下颌侧。`front_limit` 是面部前方阈值
    /// （y，权重规则只作用在 y < front_limit 的区域），诊断按它区分规则区内外。
    ///
    /// 标签来源分两段：
    /// * 缝的两端之内——沿两端切开网格后，从两条唇缘做两源最短边距竞争，得到
    ///   「哪张皮」（上颌片 = 上唇外皮 + 腭侧内壁；下颌片 = 下唇外皮 + 口腔底）。
    ///   内壁走多远、弯多少都跟着它折出来的那条唇缘走，不再看它落在缝线哪一侧。
    /// * 缝的两端之外、平局顶点以及两端之内走不到的顶点——退回缝线的几何判据
    ///   （两端之外本来就是径向软过渡，硬标签只作过渡起点）。
    pub fn build(
        shell: &ShellMesh,
        window: &LipWindow,
        x_min: f32,
        x_max: f32,
        jaw_reference: Vec3,
        front_limit: f32,
    ) -> Option<Self> {
        Self::build_guided(shell, window, x_min, x_max, jaw_reference, front_limit, None)
    }

    pub(crate) fn build_guided(
        shell: &ShellMesh,
        window: &LipWindow,
        x_min: f32,
        x_max: f32,
        jaw_reference: Vec3,
        front_limit: f32,
        points: Option<&[Option<Vec3>]>,
    ) -> Option<Self> {
        let mut curves = lip_curves(shell, window, x_min, x_max, jaw_reference);
        let guided = points.is_some_and(|p| lip_guide::constrain(&mut curves, p));
        if curves.sample_count() < 2 {
            return None;
        }
        let (gap_left, gap_right) = curves.x_range()?;
        // 角点过渡带按检出缝宽定标：写死绝对长度只对一张脸成立。
        let gap_width = (gap_right - gap_left).max(1e-4);
        let corner_radius = CORNER_RADIUS_RATIO * gap_width;
        let corner_half_width = CORNER_HALF_WIDTH_RATIO * gap_width;
        let corner = |index: usize| {
            let (a, b) = (curves.edge_a[index], curves.edge_b[index]);
            Vec3::new(curves.xs[index], (a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5)
        };
        let corner_left = corner(0);
        let corner_right = corner(curves.xs.len() - 1);
        let adjacency = mesh_adjacency(shell);
        // 几何判据：缝线两侧。缝两端之外、以及泛洪没走到的顶点用它。
        let geometric: Vec<u8> = shell
            .positions
            .iter()
            .map(|point| curves.hard_label(*point))
            .collect();
        let mut labels = geometric.clone();
        // 内壁归属：沿缝两端切开网格，从两条唇缘做两源最短边距竞争。
        // 两张皮在口腔深处（咽侧）仍然连通，谁先走到不能决定归属（先进来的
        // 洪会淹掉另一片）；改为比较每个顶点到两条唇缘的边距，更近的一侧
        // 拥有它。平局与两端之内都走不到的顶点退回几何判据。
        let dist_head =
            flood_distances(shell, &adjacency, gap_left, gap_right, &curves.seed_head);
        let dist_jaw = flood_distances(shell, &adjacency, gap_left, gap_right, &curves.seed_jaw);
        let mut reached = vec![false; shell.positions.len()];
        let mut race = vec![2_u8; shell.positions.len()];
        for index in 0..shell.positions.len() {
            let point = shell.positions[index];
            if !(point.x > gap_left && point.x < gap_right) {
                continue;
            }
            let (head, jaw) = (dist_head[index], dist_jaw[index]);
            if head < jaw {
                race[index] = 0;
                labels[index] = 0;
                reached[index] = true;
            } else if jaw < head {
                race[index] = 1;
                labels[index] = 1;
                reached[index] = true;
            }
        }
        // 平局/不可达顶点保留几何标签，再做多数表决修孤立点。
        smooth_labels(shell, &adjacency, &mut labels, gap_left, gap_right, &reached);
        let lip_rear_y = curves
            .edge_a
            .iter()
            .zip(curves.edge_b.iter())
            .map(|(a, b)| a.0.max(b.0))
            .fold(f32::NEG_INFINITY, f32::max);
        let mut ownership = OwnershipDiagnostics {
            inside: shell
                .positions
                .iter()
                .filter(|point| point.x > gap_left && point.x < gap_right)
                .count(),
            seeds_head: seed_count(shell, &curves.seed_head, gap_left, gap_right),
            seeds_jaw: seed_count(shell, &curves.seed_jaw, gap_left, gap_right),
            lip_rear_y,
            front_limit,
            ..OwnershipDiagnostics::default()
        };
        for index in 0..shell.positions.len() {
            let point = shell.positions[index];
            if point.x > gap_left && point.x < gap_right {
                match race[index] {
                    0 => ownership.reached_head += 1,
                    1 => ownership.reached_jaw += 1,
                    _ => {
                        if dist_head[index] == u32::MAX && dist_jaw[index] == u32::MAX {
                            ownership.unreached += 1;
                        } else {
                            ownership.ties += 1;
                            extend_range(&mut ownership.tie_x, point.x);
                            extend_range(&mut ownership.tie_y, point.y);
                            extend_range(&mut ownership.tie_z, point.z);
                        }
                    }
                }
            }
            if !reached[index] || labels[index] == geometric[index] {
                continue;
            }
            // 权重规则只作用在 y < front_limit；规则区外标签不参与权重，单独计数。
            if point.y >= front_limit {
                ownership.mismatches_outside_rule += 1;
                continue;
            }
            match (geometric[index], labels[index]) {
                (1, 0) => ownership.geom_jaw_to_head += 1,
                (0, 1) => ownership.geom_head_to_jaw += 1,
                _ => {}
            }
            extend_range(&mut ownership.mismatch_y, point.y);
            extend_range(&mut ownership.mismatch_x, point.x);
            if point.y > lip_rear_y + 0.01 {
                ownership.mismatches_behind_lips += 1;
            }
        }
        // 两端边界上标签翻转的边：两端之内连通性标签、两端之外几何标签。
        for (index, links) in adjacency.iter().enumerate() {
            for &next in links {
                if index as u32 >= next {
                    continue;
                }
                let (u, v) = (index, next as usize);
                let u_inside = shell.positions[u].x > gap_left && shell.positions[u].x < gap_right;
                let v_inside = shell.positions[v].x > gap_left && shell.positions[v].x < gap_right;
                if u_inside != v_inside && labels[u] != labels[v] && (reached[u] || reached[v]) {
                    ownership.boundary_jumps += 1;
                    if shell.positions[u].y < front_limit && shell.positions[v].y < front_limit {
                        ownership.boundary_jumps_rule += 1;
                    }
                }
            }
        }
        Some(Self {
            curves,
            guided,
            labels,
            gap_left,
            gap_right,
            corner_left,
            corner_right,
            corner_radius,
            corner_half_width,
            ownership,
        })
    }

    /// 焊接顶点的硬标签。
    pub fn label(&self, welded: u32) -> u8 {
        self.labels.get(welded as usize).copied().unwrap_or(0)
    }

    /// 唇缝检测与内壁归属的诊断报告。
    pub fn report(&self) -> String {
        let mut out = self.curves.report();
        out.push_str(&format!("FaceIt lip constraints: {}\n", self.guided));
        let d = &self.ownership;
        out.push_str(&format!(
            "corner transition: radius {:.4} half-width {:.4} (gap width {:.4}, ratio {CORNER_RADIUS_RATIO})\n",
            self.corner_radius,
            self.corner_half_width,
            self.gap_right - self.gap_left
        ));
        out.push_str("INNER WALL OWNERSHIP (cut at gap ends, two-source race from lip edges)\n");
        out.push_str(&format!(
            "inside gap: {} verts (x in [{:+.4}, {:+.4}]), seeds head {} jaw {}\n",
            d.inside, self.gap_left, self.gap_right, d.seeds_head, d.seeds_jaw
        ));
        out.push_str(&format!(
            "race: head {}, jaw {}, tie {}, unreached {} (tie/unreached fallback to geometric)\n",
            d.reached_head, d.reached_jaw, d.ties, d.unreached
        ));
        out.push_str(&format!(
            "vs geometric (rule y < {:+.4}): jaw -> head {}, head -> jaw {}; behind lips (y > {:+.4}): {}\n",
            d.front_limit,
            d.geom_jaw_to_head,
            d.geom_head_to_jaw,
            d.lip_rear_y + 0.01,
            d.mismatches_behind_lips
        ));
        if let Some((low, high)) = d.mismatch_y {
            out.push_str(&format!("mismatch y range: [{low:+.4}, {high:+.4}]\n"));
        }
        if let Some((low, high)) = d.mismatch_x {
            out.push_str(&format!("mismatch x range: [{low:+.4}, {high:+.4}]\n"));
        }
        out.push_str(&format!(
            "vs geometric (outside rule y >= {:+.4}): {} labels (unused by weight rule)\n",
            d.front_limit, d.mismatches_outside_rule
        ));
        out.push_str(&format!(
            "boundary label jumps across gap ends: {}, of which in rule region: {}\n",
            d.boundary_jumps, d.boundary_jumps_rule
        ));
        if let (Some((x0, x1)), Some((y0, y1)), Some((z0, z1))) = (d.tie_x, d.tie_y, d.tie_z) {
            out.push_str(&format!("tie bounds: x [{x0:+.4}, {x1:+.4}] y [{y0:+.4}, {y1:+.4}] z [{z0:+.4}, {z1:+.4}]\n"));
        }
        out
    }

    /// 缝的两端（x）与端点位置，报告里用来核对临时嘴角边界。
    pub fn gap_ends(&self) -> (Vec3, Vec3) {
        (self.corner_left, self.corner_right)
    }

    /// 该点跟随下颌的比例。
    ///
    /// 缝的两端之内用硬标签（连通性归属）。角点处两片唇已经缝成一张皮，硬切
    /// 会在嘴角撕出折痕——离端点越近越往 0.5 收，让角点成为一段弧而不是
    /// 一个折角。两端之外以**端点为圆心**做径向软过渡：离端点越远越接近软
    /// 过渡（按缝线有符号距离的渐变），端点处权重连续。
    pub fn jaw_weight(&self, point: Vec3, label: u8) -> f32 {
        let hard = label as f32;
        let distance = if point.x < self.gap_left {
            point.distance(self.corner_left)
        } else if point.x > self.gap_right {
            point.distance(self.corner_right)
        } else {
            // 缝内：硬标签是「哪张皮」的判据，但角点附近两片唇已经缝成一张皮。
            // 角点当铰链：离端点越近越往颅骨侧（0）收——上唇末端不被下颌带下来，
            // 下唇外端也不被拖走，嘴角的唇缘才不会被拉成竖条。
            let blend = 1.0
                - smoothstep(0.0, self.corner_radius, point.distance(self.corner_left).min(point.distance(self.corner_right)));
            return hard * (1.0 - blend);
        };
        let blend = 1.0 - smoothstep(0.0, self.corner_radius, distance);
        if blend <= 0.0 {
            return hard;
        }
        let soft = 1.0 - smoothstep(
            -self.corner_half_width,
            self.corner_half_width,
            self.curves.signed_distance(point),
        );
        hard * (1.0 - blend) + soft * blend
    }

    /// 该点落在口裂缝线**下颌侧**的连续比例（只用缝线有符号距离）。
    ///
    /// 与 [`Self::jaw_weight`] 的分工：`jaw_weight` 在缝的两端之内用**硬标签**
    /// （0 / 1），那是给口裂分区用的（分的是「哪张皮」）；本方法给的是连续值，
    /// 给下颌影响域闸门用——闸门要在脸颊上留平滑过渡，硬标签会切出一条硬边。
    pub fn jaw_side(&self, point: Vec3) -> f32 {
        let seam = 1.0
            - smoothstep(
                -self.corner_half_width,
                self.corner_half_width,
                self.curves.signed_distance(point),
            );
        // 缝的两端之外缝线本身已经没有了，判据照抄缝线的延长线会在角点切出
        // 一个折角（下颌势力被剪掉一块）。这里让端点附近按距离淡出，闸门
        // 边界在角点处变成圆弧。
        if point.x >= self.gap_left && point.x <= self.gap_right {
            return seam;
        }
        let endpoint = if point.x < self.gap_left {
            self.corner_left
        } else {
            self.corner_right
        };
        seam * smoothstep(0.0, self.corner_radius, point.distance(endpoint))
    }
}

/// 内壁归属诊断：沿缝两端切开后从两条唇缘做两源距离竞争的结果。
#[derive(Clone, Debug, Default)]
pub struct OwnershipDiagnostics {
    /// 缝两端之内的焊接顶点数（竞争只在其中进行）。
    pub inside: usize,
    /// 两条唇缘给出的种子顶点数（去重、只算两端之内的）。
    pub seeds_head: usize,
    pub seeds_jaw: usize,
    /// 两源距离竞争的归属：上颌片 / 下颌片。
    pub reached_head: usize,
    pub reached_jaw: usize,
    /// 到两条唇缘边距相等的顶点数（退回几何判据）。
    pub ties: usize,
    /// 两端之内两条唇缘都走不到的顶点数（退回几何判据）。
    pub unreached: usize,
    /// 权重规则区（y < front_limit）内与几何判据不一致、被连通性覆盖的顶点数：
    /// 几何判下颌 → 连通性判上颌。
    pub geom_jaw_to_head: usize,
    /// 几何判上颌 → 连通性判下颌。
    pub geom_head_to_jaw: usize,
    /// 规则区内不一致顶点落在唇后（y 超过唇缘最靠后处 0.01）的数量。
    pub mismatches_behind_lips: usize,
    /// 规则区外（y >= front_limit）与几何判据不一致的顶点数（标签不被权重规则读取）。
    pub mismatches_outside_rule: usize,
    /// 唇缘最靠后的 y（唇区与深内壁的分界）。
    pub lip_rear_y: f32,
    /// 权重规则的面部前方阈值 y（loader 按它跳过口腔后方）。
    pub front_limit: f32,
    /// 规则区内不一致顶点的 y / x 范围。
    pub mismatch_y: Option<(f32, f32)>,
    pub mismatch_x: Option<(f32, f32)>,
    /// 缝两端边界上标签翻转的边数（连通性标签 vs 两端外的几何标签；全量 / 权重规则区内）。
    pub boundary_jumps: usize,
    pub boundary_jumps_rule: usize,
    /// 平局顶点的 x / y / z 范围。
    pub tie_x: Option<(f32, f32)>,
    pub tie_y: Option<(f32, f32)>,
    pub tie_z: Option<(f32, f32)>,
}

/// 网格邻接表（每个顶点的相邻顶点，去重）。
fn mesh_adjacency(shell: &ShellMesh) -> Vec<Vec<u32>> {
    let mut adjacency: Vec<Vec<u32>> = vec![Vec::new(); shell.positions.len()];
    for [a, b, c] in &shell.triangles {
        for (u, v) in [(*a, *b), (*b, *c), (*c, *a)] {
            if !adjacency[u as usize].contains(&v) {
                adjacency[u as usize].push(v);
            }
            if !adjacency[v as usize].contains(&u) {
                adjacency[v as usize].push(u);
            }
        }
    }
    adjacency
}

/// 种子集合里落在缝两端之内的去重顶点数。
fn seed_count(shell: &ShellMesh, seeds: &[(u32, u32)], x_low: f32, x_high: f32) -> usize {
    let mut unique: HashSet<u32> = HashSet::new();
    for &(a, b) in seeds {
        for vertex in [a, b] {
            let x = shell.positions[vertex as usize].x;
            if x > x_low && x < x_high {
                unique.insert(vertex);
            }
        }
    }
    unique.len()
}

/// 从一组种子出发、只在缝两端之内按邻接做 BFS，返回每个顶点到种子的最短边距。
/// `u32::MAX` 表示两端之内不可达；两端之外的顶点不参与。
fn flood_distances(
    shell: &ShellMesh,
    adjacency: &[Vec<u32>],
    x_low: f32,
    x_high: f32,
    seeds: &[(u32, u32)],
) -> Vec<u32> {
    let inside = |vertex: u32| {
        let x = shell.positions[vertex as usize].x;
        x > x_low && x < x_high
    };
    let mut dist = vec![u32::MAX; shell.positions.len()];
    let mut queue: VecDeque<u32> = VecDeque::new();
    for &(a, b) in seeds {
        for vertex in [a, b] {
            if inside(vertex) && dist[vertex as usize] == u32::MAX {
                dist[vertex as usize] = 0;
                queue.push_back(vertex);
            }
        }
    }
    while let Some(vertex) = queue.pop_front() {
        let next_dist = dist[vertex as usize] + 1;
        for &next in &adjacency[vertex as usize] {
            if inside(next) && dist[next as usize] == u32::MAX {
                dist[next as usize] = next_dist;
                queue.push_back(next);
            }
        }
    }
    dist
}

/// 把一个值并入可选的 (min, max) 范围。
fn extend_range(range: &mut Option<(f32, f32)>, value: f32) {
    *range = Some(match *range {
        Some((low, high)) => (low.min(value), high.max(value)),
        None => (value, value),
    });
}

/// 多数表决修正（只对泛洪没走到的顶点）。
///
/// 缝线两侧的几何判据在唇缘附近会错判孤立顶点（一个三角形里两个顶点判对、
/// 一个判错，撕开就是几十倍拉伸）。连通性泛洪覆盖的顶点不再参与表决（拓扑
/// 判出来的是整片，不能被邻接投票改坏）；只给退回几何判据的零散顶点用。
fn smooth_labels(
    shell: &ShellMesh,
    adjacency: &[Vec<u32>],
    labels: &mut [u8],
    x_low: f32,
    x_high: f32,
    skip: &[bool],
) {
    for _ in 0..SMOOTHING_PASSES {
        let snapshot = labels.to_vec();
        let mut changed = 0_usize;
        for (index, links) in adjacency.iter().enumerate() {
            let x = shell.positions[index].x;
            if links.is_empty() || skip[index] || !(x > x_low && x < x_high) {
                continue;
            }
            let votes: usize = links.iter().map(|&n| snapshot[n as usize] as usize).sum();
            let majority = if votes * 2 > links.len() {
                1
            } else if votes * 2 < links.len() {
                0
            } else {
                snapshot[index]
            };
            if majority != snapshot[index] {
                labels[index] = majority;
                changed += 1;
            }
        }
        if changed == 0 {
            break;
        }
    }
}

/// 一个切片上的剖面点与邻接关系。
struct SliceGraph {
    points: Vec<(f32, f32)>,
    neighbors: Vec<Vec<u32>>,
    /// 该点是否落在头壳的边界边上（内壁开口的诊断）。
    on_boundary: Vec<bool>,
    /// 生成该点的网格边（焊接顶点对）：唇缘泛洪的种子出处。
    source_edge: Vec<(u32, u32)>,
}

/// 头壳的边界边（只被一个三角形用到的边）。
fn boundary_edges(shell: &ShellMesh) -> HashSet<(u32, u32)> {
    let mut counts: HashMap<(u32, u32), usize> = HashMap::new();
    for triangle in &shell.triangles {
        for (u, v) in [
            (triangle[0], triangle[1]),
            (triangle[1], triangle[2]),
            (triangle[2], triangle[0]),
        ] {
            let key = if u < v { (u, v) } else { (v, u) };
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .filter(|(_, count)| *count == 1)
        .map(|(edge, _)| edge)
        .collect()
}

/// 求 x = `plane` 处的剖面图（只取与唇缘窗口相关的三角形）。
fn slice_graph(
    triangles: &[[u32; 3]],
    positions: &[Vec3],
    plane: f32,
    boundary: &HashSet<(u32, u32)>,
) -> SliceGraph {
    let mut lookup: HashMap<(i64, i64), u32> = HashMap::new();
    let mut points: Vec<(f32, f32)> = Vec::new();
    let mut neighbors: Vec<Vec<u32>> = Vec::new();
    let mut on_boundary: Vec<bool> = Vec::new();
    let mut source_edge: Vec<(u32, u32)> = Vec::new();
    let mut segment: Vec<u32> = Vec::with_capacity(2);
    for triangle in triangles {
        let p = [
            positions[triangle[0] as usize],
            positions[triangle[1] as usize],
            positions[triangle[2] as usize],
        ];
        let d = [p[0].x - plane, p[1].x - plane, p[2].x - plane];
        segment.clear();
        for i in 0..3 {
            let j = (i + 1) % 3;
            if (d[i] < 0.0) == (d[j] < 0.0) {
                continue;
            }
            let t = d[i] / (d[i] - d[j]);
            let q = p[i] + (p[j] - p[i]) * t;
            let key = ((q.y * 1e6).round() as i64, (q.z * 1e6).round() as i64);
            let (a, b) = if triangle[i] < triangle[j] {
                (triangle[i], triangle[j])
            } else {
                (triangle[j], triangle[i])
            };
            let edge_is_boundary = boundary.contains(&(a, b));
            let index = *lookup.entry(key).or_insert_with(|| {
                points.push((q.y, q.z));
                neighbors.push(Vec::new());
                on_boundary.push(false);
                source_edge.push((a, b));
                (points.len() - 1) as u32
            });
            on_boundary[index as usize] |= edge_is_boundary;
            segment.push(index);
        }
        if segment.len() == 2 && segment[0] != segment[1] {
            let (a, b) = (segment[0], segment[1]);
            if !neighbors[a as usize].contains(&b) {
                neighbors[a as usize].push(b);
            }
            if !neighbors[b as usize].contains(&a) {
                neighbors[b as usize].push(a);
            }
        }
    }
    SliceGraph { points, neighbors, on_boundary, source_edge }
}

/// 剖面图按邻接拆成链；每条链给出一条**去重后**的点序列。
///
/// 链上常有重复点（零长度台阶），这里只保留第一个；后面的走向判断靠带容差
/// 的符号翻转，平台不会造成漏检。
fn build_chains(graph: &SliceGraph) -> Vec<Vec<u32>> {
    let mut seen = vec![false; graph.points.len()];
    let mut chains = Vec::new();
    for start in 0..graph.points.len() {
        if seen[start] {
            continue;
        }
        let mut component: Vec<u32> = Vec::new();
        let mut stack = vec![start as u32];
        seen[start] = true;
        while let Some(current) = stack.pop() {
            component.push(current);
            for &next in &graph.neighbors[current as usize] {
                if !seen[next as usize] {
                    seen[next as usize] = true;
                    stack.push(next);
                }
            }
        }
        let members: HashSet<u32> = component.iter().copied().collect();
        let end = component
            .iter()
            .copied()
            .find(|&index| {
                graph.neighbors[index as usize]
                    .iter()
                    .filter(|next| members.contains(next))
                    .count()
                    == 1
            })
            .unwrap_or(component[0]);
        let mut order = vec![end];
        let mut visited: HashSet<u32> = HashSet::new();
        visited.insert(end);
        let mut current = end;
        loop {
            let next = graph.neighbors[current as usize]
                .iter()
                .copied()
                .find(|next| !visited.contains(next) && members.contains(next));
            match next {
                Some(next) => {
                    current = next;
                    order.push(next);
                    visited.insert(next);
                }
                None => break,
            }
        }
        let mut dedup = vec![order[0]];
        for &index in &order[1..] {
            let point = graph.points[index as usize];
            let previous = graph.points[*dedup.last().unwrap_or(&order[0]) as usize];
            if (point.0 - previous.0).abs() > CHAIN_TOLERANCE
                || (point.1 - previous.1).abs() > CHAIN_TOLERANCE
            {
                dedup.push(index);
            }
        }
        chains.push(dedup);
    }
    chains
}

/// 点是否落在唇缘窗口内。
fn in_window(window: &LipWindow, point: (f32, f32)) -> bool {
    window.y_min < point.0 && point.0 < window.y_max && window.z_min < point.1 && point.1 < window.z_max
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// 缝线（`a` → `b`）到点的有符号距离；负侧 = 下颌侧。
pub(super) fn seam_signed(a: (f32, f32), b: (f32, f32), point: (f32, f32)) -> f32 {
    let dy = b.0 - a.0;
    let dz = b.1 - a.1;
    let length = (dy * dy + dz * dz).sqrt().max(1e-6);
    (dy * (point.1 - a.1) - dz * (point.0 - a.0)) / length
}

/// 从 `start` 沿 `step` 方向走，返回**第一个走向翻转点**（链内下标 + 剖面点）。
///
/// 走向按 z 的符号判断，变化量小于 `CHAIN_TOLERANCE` 的平台段跳过；点走出
/// 唇缘窗口就放弃——内壁深处的折点因此进不了候选。
fn turning_point(
    order: &[u32],
    points: &[(f32, f32)],
    window: &LipWindow,
    start: usize,
    step: isize,
) -> Option<(usize, u32)> {
    let mut previous = 0_i32;
    let mut index = start as isize;
    let last = order.len() as isize - 1;
    while index + step >= 0 && index + step <= last {
        let here = points[order[index as usize] as usize];
        let next = points[order[(index + step) as usize] as usize];
        if !in_window(window, here) {
            return None;
        }
        let dz = next.1 - here.1;
        if dz.abs() > CHAIN_TOLERANCE {
            let sign = if dz > 0.0 { 1 } else { -1 };
            if previous != 0 && sign != previous {
                return Some((index as usize, order[index as usize]));
            }
            previous = sign;
        }
        index += step;
    }
    None
}

/// 从折点 `start` 沿同一方向走到**第二个折点**的弧长；走不到就是 `None`。
fn next_turn_arc(
    order: &[u32],
    points: &[(f32, f32)],
    window: &LipWindow,
    start: usize,
    step: isize,
) -> Option<f32> {
    let mut previous = 0_i32;
    let mut index = start as isize;
    let last = order.len() as isize - 1;
    let mut arc = 0.0_f32;
    while index + step >= 0 && index + step <= last {
        let here = points[order[index as usize] as usize];
        let next = points[order[(index + step) as usize] as usize];
        arc += distance(here, next);
        if !in_window(window, here) {
            return None;
        }
        let dz = next.1 - here.1;
        if dz.abs() > CHAIN_TOLERANCE {
            let sign = if dz > 0.0 { 1 } else { -1 };
            if previous != 0 && sign != previous {
                return Some(arc);
            }
            previous = sign;
        }
        index += step;
    }
    None
}

/// 两条弧长里取较小的那条；两条都没有就是 `None`。
fn min_arc(left: Option<f32>, right: Option<f32>) -> Option<f32> {
    match (left, right) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// 唇缘候选：链内下标 + 剖面点下标 + 沿同一方向走到第二个折点的弧长。
type Fold = (usize, u32, Option<f32>);

/// 一个切片上检出的唇缝。
struct SliceGap {
    /// 定向后的参考边（有符号距离以它为原点）。
    edge: (f32, f32),
    /// 另一条唇缘。
    other: (f32, f32),
    /// 两条唇缘各自的网格边：上颌片种子（edge_a）/ 下颌片种子（edge_b）。
    seed_head: (u32, u32),
    seed_jaw: (u32, u32),
    separation: f32,
    same_chain: bool,
    second_fold_arc: Option<f32>,
    swapped: bool,
}

/// 一个切片上的扫描结果：检出的唇缝（如果有）加上诊断。
struct SliceScan {
    gap: Option<SliceGap>,
    chains: usize,
    boundary_in_window: bool,
}

/// 在一个切片上找唇缝。
///
/// 规则：分链 → 每条链取自己最靠前的点作锚点 → 从锚点双向走取第一个走向
/// 翻转点 → 只取锚点最靠前的两条链配对（内部封闭时用同一条链的两个候选，
/// 要求链上路径 ≥ 2×直线距离）。配对结果再用 `jaw_reference` 定向。
fn scan_slice(graph: &SliceGraph, window: &LipWindow, jaw_reference: Vec3) -> SliceScan {
    let chains = build_chains(graph);
    let boundary_in_window = chains.iter().any(|order| {
        order.iter().any(|&index| {
            graph.on_boundary[index as usize] && in_window(window, graph.points[index as usize])
        })
    });
    // (锚点 y, 链序号, 两个方向的第一个翻转点)。
    let mut infos: Vec<(f32, usize, Vec<Fold>)> = Vec::new();
    for (chain_index, order) in chains.iter().enumerate() {
        let anchor = order
            .iter()
            .enumerate()
            .filter(|entry| in_window(window, graph.points[*entry.1 as usize]))
            .min_by(|left, right| {
                let a = graph.points[*left.1 as usize].0;
                let b = graph.points[*right.1 as usize].0;
                a.total_cmp(&b)
            })
            .map(|(position, _)| position);
        let Some(anchor) = anchor else { continue };
        let mut folds = Vec::new();
        for step in [1_isize, -1] {
            if let Some((index, point)) = turning_point(order, &graph.points, window, anchor, step) {
                let arc = next_turn_arc(order, &graph.points, window, index, step);
                folds.push((index, point, arc));
            }
        }
        if !folds.is_empty() {
            infos.push((graph.points[order[anchor] as usize].0, chain_index, folds));
        }
    }
    infos.sort_by(|left, right| left.0.total_cmp(&right.0));

    // 配对结果：(链 a, 链 b, 第一条候选, 第二条候选, 第二个折点弧长)。
    let picked: Option<(usize, usize, Fold, Fold, Option<f32>)> = match infos.len() {
        0 => None,
        1 => {
            let (_, chain_index, folds) = &infos[0];
            if folds.len() < 2 {
                None
            } else {
                let (first, second) = (folds[0], folds[1]);
                let (low, high) = if first.0 < second.0 {
                    (first.0, second.0)
                } else {
                    (second.0, first.0)
                };
                let order = &chains[*chain_index];
                let mut path = 0.0_f32;
                for step in low..high {
                    path += distance(
                        graph.points[order[step] as usize],
                        graph.points[order[step + 1] as usize],
                    );
                }
                let separation = distance(
                    graph.points[first.1 as usize],
                    graph.points[second.1 as usize],
                );
                if path >= 2.0 * separation {
                    Some((*chain_index, *chain_index, first, second, min_arc(first.2, second.2)))
                } else {
                    None
                }
            }
        }
        _ => {
            let (_, first_chain, first_folds) = &infos[0];
            let (_, second_chain, second_folds) = &infos[1];
            let mut best: Option<(f32, Fold, Fold, Option<f32>)> = None;
            for &left in first_folds {
                for &right in second_folds {
                    let separation = distance(
                        graph.points[left.1 as usize],
                        graph.points[right.1 as usize],
                    );
                    if best.is_none_or(|current| separation < current.0) {
                        best = Some((separation, left, right, min_arc(left.2, right.2)));
                    }
                }
            }
            best.map(|(_, left, right, arc)| (*first_chain, *second_chain, left, right, arc))
        }
    };

    let gap = picked.map(|(first_chain, second_chain, first, second, arc)| {
        let first_point = graph.points[first.1 as usize];
        let second_point = graph.points[second.1 as usize];
        let reference = (jaw_reference.y, jaw_reference.z);
        let swapped = seam_signed(first_point, second_point, reference) > 0.0;
        let (edge, other) = if swapped {
            (second_point, first_point)
        } else {
            (first_point, second_point)
        };
        let (seed_head, seed_jaw) = if swapped {
            (graph.source_edge[second.1 as usize], graph.source_edge[first.1 as usize])
        } else {
            (graph.source_edge[first.1 as usize], graph.source_edge[second.1 as usize])
        };
        SliceGap {
            edge,
            other,
            seed_head,
            seed_jaw,
            separation: distance(first_point, second_point),
            same_chain: first_chain == second_chain,
            second_fold_arc: arc,
            swapped,
        }
    });
    SliceScan { gap, chains: chains.len(), boundary_in_window }
}

/// 沿 x 切片求唇缘曲线。`x_min`/`x_max` 给出搜索范围（取下牙的宽度）。
pub fn lip_curves(
    shell: &ShellMesh,
    window: &LipWindow,
    x_min: f32,
    x_max: f32,
    jaw_reference: Vec3,
) -> LipCurves {
    let mut curves = LipCurves::default();
    if !(x_max > x_min) {
        return curves;
    }
    // 只保留与唇缘窗口相关的三角形，剖面图不必扫整张脸。
    let margin = 0.03;
    let candidates: Vec<[u32; 3]> = shell
        .triangles
        .iter()
        .copied()
        .filter(|triangle| {
            triangle.iter().any(|&index| {
                let point = shell.positions[index as usize];
                point.x >= x_min - margin
                    && point.x <= x_max + margin
                    && point.y >= window.y_min - margin
                    && point.y <= window.y_max + margin
                    && point.z >= window.z_min - margin
                    && point.z <= window.z_max + margin
            })
        })
        .collect();
    if candidates.is_empty() {
        return curves;
    }
    let boundary = boundary_edges(shell);
    let mut plane = x_min;
    while plane <= x_max {
        let graph = slice_graph(&candidates, &shell.positions, plane + SLICE_JITTER, &boundary);
        let scan = scan_slice(&graph, window, jaw_reference);
        curves.diagnostics.push(SliceDiagnostic {
            x: plane,
            gap: scan.gap.as_ref().map(|gap| gap.separation),
            same_chain: scan.gap.as_ref().is_some_and(|gap| gap.same_chain),
            chains: scan.chains,
            boundary_in_window: scan.boundary_in_window,
            second_fold_arc: scan.gap.as_ref().and_then(|gap| gap.second_fold_arc),
            swapped: scan.gap.as_ref().is_some_and(|gap| gap.swapped),
        });
        if let Some(gap) = scan.gap {
            curves.xs.push(plane);
            curves.edge_a.push(gap.edge);
            curves.edge_b.push(gap.other);
            curves.seed_head.push(gap.seed_head);
            curves.seed_jaw.push(gap.seed_jaw);
        }
        plane += SLICE_STEP;
    }
    curves
}
