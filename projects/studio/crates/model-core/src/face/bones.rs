//! 面部骨骼的几何推导（P2-2 · SHA 骨架 1.1）。
//!
//! 新增的四根骨 `lid_upper_l/r`（上睑）与 `brow_l/r`（眉）必须落在真实
//! 几何上，不能靠名字猜：
//! * 上睑骨取自**头壳眼孔的边界环**——头壳在眼位是破的，边界环就是孔缘；
//!   环上竖直方向的上半段即上睑缘，两端是内眦 / 外眦。
//! * 眉骨取自**眉部件自身的包围盒**：内端到外端。
//!
//! 三个坑，都是实测踩出来的：
//! 1. 边界环必须在**焊接后**的头壳上找。原始索引按 UV/法线拆点，会产出
//!    上万条假边界边和几百个碎片环（见 `face_shell::weld`）。
//! 2. "上"必须按**孔环自身**的竖直中位数切分，不能按"相对眼球球心的上方"
//!    ——头部孔缘开口中心低于眼球球心，按球心判会把下睑误判成上睑。
//! 3. 上睑骨是**铰链骨**：骨头尾必须落在**过眼球球心的横轴**上。取内外眦的
//!    实际位置当枢轴（比球心靠前约 0.09）时，眼睑会绕一条偏前的轴摆动，
//!    眨到一半就穿进眼球。

use glam::Vec3;

use crate::config::BoneName;
use crate::face_shell::{boundary_loops, smoothstep};

/// 上睑权重带的衰减半径：上睑弧为 1.0，向外按距离衰减到 0。
const LID_FALLOFF: f32 = 0.07;
/// 内外眦处的衰减半径：眦是铰链轴上的点，必须留在头上。
const CANTHUS_TAPER: f32 = 0.035;
/// 权重带的作用范围：以睑缘多边形（上睑弧 + 眦间连线）为中心，
/// `LID_GATE_START` 以内满权重，`LID_GATE_END` 以外平滑降到 0。
///
/// 原来这里是 `|x|,|y| > 0.20 → 0` 的方盒硬筛。实测（D1 审计）方盒筛掉的
/// 2143 个顶点里带着 0.10 的峰值权重——下睑带只看"在眦线下方多深"，不管
/// 离眼多远，于是鼻侧、脸侧、后脑同高度的皮肤都分到了上睑骨的权重，眨眼
/// 会把这些地方一起拉走；方盒边界又把它一刀切成 0。改成按"到睑缘的距离"
/// 衰减，既不漏到远处，也不产生硬边。
const LID_GATE_START: f32 = 0.075;
const LID_GATE_END: f32 = 0.12;
/// 下睑带的峰值权重：下睑皮肤跟随上睑骨（铰链骨）的比例。
///
/// 眼睑开合绕**同一根**过眼球球心的横轴：上睑（轴上方）下转闭合，下睑
/// （轴下方）绕同一根轴自然上抬。所以下睑要的是**正**权重——跟着铰链骨转，
/// 反向运动是旋转本身给的，不是负权重给的。0.10 对应普通眨眼下睑上抬
/// 约 0.4–0.7mm（上睑下移的 1/10 量级），符合"普通眨眼下睑几乎不动"。
const LOWER_PEAK: f32 = 0.10;
/// 下睑带从睑缘向下的衰减深度（SHA 单位）。
const LOWER_FALLOFF: f32 = 0.045;

/// 眼球骨枢轴校正记录段。
///
/// 这里只陈述"估算点离几何中心多远、最终落在哪"。**真正的枢轴断言**是转一下
/// 眼球骨看眼珠是否原地转（`face::checks` 里的 pivot probe）——把骨头写到位
/// 本身不证明旋转正确，只能靠转动量位移证明。
pub fn format_eye_pivots(pivots: &[EyePivot]) -> String {
    let mut out = String::from("=== C3 eye bone pivots (landmark estimate → eyeball centre) ===\n");
    if pivots.is_empty() {
        out.push_str("  no confirmed eyeball part: eye bones keep their landmark estimate\n");
        return out;
    }
    for pivot in pivots {
        out.push_str(&format!(
            "  {:<8} estimate({:+.4},{:+.4},{:+.4}) → centre({:+.4},{:+.4},{:+.4})  moved {:.4}\n",
            pivot.bone.as_str(),
            pivot.before.x,
            pivot.before.y,
            pivot.before.z,
            pivot.center.x,
            pivot.center.y,
            pivot.center.z,
            pivot.offset
        ));
    }
    out
}

/// 一根由几何推导出来的面部骨骼。
#[derive(Clone, Debug)]
pub struct FacialBoneSpec {
    pub name: BoneName,
    /// 骨头位置（SHA 空间）。
    pub head: Vec3,
    /// 骨尾位置（SHA 空间）。
    pub tail: Vec3,
    /// 推导依据，写进报告便于复核。
    pub note: String,
}

/// 眼球骨枢轴校正记录（C3）。
///
/// `eye_l/r` 的骨头原先是 landmark 估出来的点（`center_x ± width*0.036`、
/// 高度比 0.917），不是眼球部件的几何中心。绕估算点转，眼珠会像在眼窝里
/// 打滑一样平移。校正后骨头落在眼球包围盒中心，与上睑权重带用的是同一个
/// 球心。这条记录留作报告与断言，`offset` 是校正幅度。
#[derive(Clone, Copy, Debug)]
pub struct EyePivot {
    pub bone: BoneName,
    /// 校正前的骨头（landmark 估算点）。
    pub before: Vec3,
    /// 眼球部件包围盒中心，也是校正后的骨头。
    pub center: Vec3,
    /// `|before - center|`：估算点离真实球心有多远。
    pub offset: f32,
}

/// 头壳网格（SHA 空间）。边界环从它的索引里找。
#[derive(Clone, Debug)]
pub struct ShellMesh {
    /// 顶点位置，SHA 空间。
    pub positions: Vec<Vec3>,
    /// 三角面索引，指向 `positions`。
    pub triangles: Vec<[u32; 3]>,
}

/// 一个部件的 SHA 空间包围盒。
#[derive(Clone, Copy, Debug)]
pub struct ShaBounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl ShaBounds {
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
    /// X 方向半宽。
    pub fn half_width(&self) -> f32 {
        (self.max.x - self.min.x) * 0.5
    }
}

/// GLB 场景空间包围盒 → SHA 空间包围盒。
///
/// GLB 是 Y-up，SHA 是 Z-up，转换是 `(x, -z, y)`。包围盒转换时上下界要
/// 跟着换向，不能直接逐分量照抄。
pub fn glb_bounds_to_sha(min: Vec3, max: Vec3) -> ShaBounds {
    ShaBounds {
        min: Vec3::new(min.x, -max.z, min.y),
        max: Vec3::new(max.x, -min.z, max.y),
    }
}

/// GLB 场景空间顶点 → SHA 空间顶点。
pub fn glb_point_to_sha(point: Vec3) -> Vec3 {
    Vec3::new(point.x, -point.z, point.y)
}

/// 一只眼的上睑权重带。
///
/// 睑皮不是独立网格——它就在头壳里（孔缘 0.03 内约 1000 个头壳顶点）。
/// 所以眨眼靠的是**权重带**：上睑弧 1.0，向外衰减到 0，内外眦处必须衰减
/// 到 0（眦在铰链轴上，动了就会把眼裂撕开）。
#[derive(Clone, Debug)]
pub struct LidBand {
    pub bone: BoneName,
    /// 眼球球心：铰链轴过它。
    pub eye_center: Vec3,
    /// 孔环自身 z 的中位数：上睑 / 下睑的分界，也是睫毛归属阈值。
    pub median_z: f32,
    /// 上睑弧（孔环上半段的连续折线）。
    pub arc: Vec<Vec3>,
    pub inner: Vec3,
    pub outer: Vec3,
}

impl LidBand {
    /// 该点跟随上睑骨的比例。
    pub fn weight(&self, point: Vec3) -> f32 {
        // 下睑皮肤不动：低于眦线的点一律 0。
        if point.z < self.inner.z.min(self.outer.z) - 1e-4 {
            return 0.0;
        }
        self.falloff(point) * self.socket_gate(point)
    }

    fn falloff(&self, point: Vec3) -> f32 {
        let to_arc = polyline_distance(&self.arc, point);
        let to_canthus = point.distance(self.inner).min(point.distance(self.outer));
        (1.0 - smoothstep(0.0, LID_FALLOFF, to_arc)) * smoothstep(0.0, CANTHUS_TAPER, to_canthus)
    }

    /// 到睑缘多边形（上睑弧 + 两眦连线）的距离。
    fn rim_distance(&self, point: Vec3) -> f32 {
        polyline_distance(&self.arc, point)
            .min(polyline_distance(&[self.inner, self.outer], point))
    }

    /// 眼窝窗：离睑缘越远越不像眼睑，按距离平滑衰减到 0。
    fn socket_gate(&self, point: Vec3) -> f32 {
        1.0 - smoothstep(LID_GATE_START, LID_GATE_END, self.rim_distance(point))
    }

    /// 下睑带：下睑皮肤给上睑骨的**正**权重。
    ///
    /// 眼睑开合是绕铰链轴（过眼球球心的横轴）旋转：上睑在轴上方、下睑在轴
    /// 下方，绕同一根轴转时上睑下、下睑上，反向运动是旋转自带的。所以下睑
    /// 只要给铰链骨正权重就会跟着上抬，不需要负权重（负权重反而会把它压回
    /// 去）。峰值在下睑缘，向下按 LOWER_FALLOFF 衰减，内外眦 taper 到 0。
    pub fn lower_weight(&self, point: Vec3) -> f32 {
        let canthus_z = self.inner.z.min(self.outer.z);
        // 只作用于眦线以下的下睑皮肤；上睑归上睑带管。
        if point.z >= canthus_z - 1e-4 {
            return 0.0;
        }
        let depth = canthus_z - point.z; // > 0，下睑深处
        // 睑缘峰值，向下按 LOWER_FALLOFF 衰减到 0。
        let peak = 1.0 - smoothstep(0.0, LOWER_FALLOFF, depth);
        if peak <= 1e-4 {
            return 0.0;
        }
        // 内外眦处衰减到 0：眦在铰链轴上，动了会把眼裂撕开。
        let to_canthus = point.distance(self.inner).min(point.distance(self.outer));
        LOWER_PEAK * peak * smoothstep(0.0, CANTHUS_TAPER, to_canthus) * self.socket_gate(point)
    }
}

/// 方盒窗的审计结果。
///
/// 上睑 / 下睑权重都是"睑缘峰值 + 向外 smoothstep 到 0"，边界本来就连续；
/// 方盒窗（`|x|,|y| > LID_REACH → 0`）是粗筛，如果它切在权重还大的地方，
/// 眼角外就会出现一圈突然掉到 0 的硬边（D1）。这个审计把"切掉且还带权"
/// 的点数出来：0 说明窗是死的，没有断缝；非 0 才需要改窗的形状。
/// 睑带的作用范围审计（D1）。
///
/// 两头都要看：
/// * **覆盖**——睑皮上确实分到了权重（否则眼皮不动、睫毛单独飞走）；
/// * **泄漏**——权重没有落到离眼窝很远的皮肤上（下睑带曾漏到鼻侧 / 脸侧 /
///   后脑同高度的皮肤，眨眼会把这些地方一起拉走）。
#[derive(Clone, Copy, Debug)]
pub struct LidClipAudit {
    pub band: BoneName,
    /// 参与审计的头壳顶点数。
    pub shell: usize,
    /// 权重 > 0.02 的上睑顶点数，及其离睑缘的最远距离。
    pub upper_verts: usize,
    pub upper_far: f32,
    pub lower_verts: usize,
    pub lower_far: f32,
}

impl LidClipAudit {
    /// 上睑皮肤必须有足够覆盖：少于 20 个顶点说明睑带没落到网格上。
    pub fn covered(&self) -> bool {
        self.upper_verts >= 20
    }

    /// 泄漏：权重落在 `LID_GATE_END` 之外（窗是平滑的，理论上为 0）。
    pub fn leaks(&self) -> bool {
        let limit = LID_GATE_END + 1e-3;
        self.upper_far > limit || self.lower_far > limit
    }

    pub fn ok(&self) -> bool {
        self.covered() && !self.leaks()
    }
}

/// 审计睑带权重的覆盖与泄漏。
pub fn audit_lid_band(band: &LidBand, shell_points: &[Vec3]) -> LidClipAudit {
    let mut audit = LidClipAudit {
        band: band.bone,
        shell: shell_points.len(),
        upper_verts: 0,
        upper_far: 0.0,
        lower_verts: 0,
        lower_far: 0.0,
    };
    for &point in shell_points {
        let rim = band.rim_distance(point);
        if band.weight(point) > 0.02 {
            audit.upper_verts += 1;
            audit.upper_far = audit.upper_far.max(rim);
        }
        if band.lower_weight(point) > 0.02 {
            audit.lower_verts += 1;
            audit.lower_far = audit.lower_far.max(rim);
        }
    }
    audit
}

/// 审计报告文本（D1）。
pub fn format_lid_clip_audits(audits: &[LidClipAudit]) -> String {
    let mut out = String::from("\n=== P2-2 D1 lid band reach audit ===\n");
    if audits.is_empty() {
        out.push_str("  no lid bands derived; nothing to audit\n");
        return out;
    }
    for audit in audits {
        out.push_str(&format!(
            "  {:<12} shell {:>6} verts | upper {} verts, rim dist ≤ {:.4} | lower {} verts, rim dist ≤ {:.4} | {}\n",
            audit.band.as_str(),
            audit.shell,
            audit.upper_verts,
            audit.upper_far,
            audit.lower_verts,
            audit.lower_far,
            if audit.leaks() {
                "LEAK: weight reach lands far from the eye socket"
            } else if !audit.covered() {
                "THIN: lid skin gets almost no weight"
            } else {
                "ok: covered, confined to the socket"
            }
        ));
    }
    out
}

fn polyline_distance(polyline: &[Vec3], point: Vec3) -> f32 {    let mut best = f32::INFINITY;
    for pair in polyline.windows(2) {
        let segment = pair[1] - pair[0];
        let length_squared = segment.length_squared();
        let t = if length_squared <= 1e-12 {
            0.0
        } else {
            ((point - pair[0]).dot(segment) / length_squared).clamp(0.0, 1.0)
        };
        best = best.min((pair[0] + segment * t).distance(point));
    }
    best
}

/// 推导四根面部骨骼，以及上睑权重带。
///
/// * `shell`：头壳网格（SHA 空间，**必须已焊接**）；`None` 表示资产没有可用的头壳。
/// * `eyes`：眼球部件的 SHA 包围盒。
/// * `brows`：眉部件的 SHA 包围盒。
///
/// 返回的骨骼数可能少于 4：找不到任何几何依据时不会硬凑一根错的眼睑骨，
/// 因为错的眼睑骨比没有更糟。
pub fn derive_facial_bones(
    shell: Option<&ShellMesh>,
    eyes: &[ShaBounds],
    brows: &[ShaBounds],
    brow_meshes: &[Vec<Vec3>],
) -> (Vec<FacialBoneSpec>, Vec<LidBand>) {
    let mut specs = Vec::new();
    let mut bands = Vec::new();
    let rings = shell.map(boundary_loops).unwrap_or_default();

    // --- 上睑骨：眼孔边界环，退化时用眼球上缘 ------------------------------
    for eye in eyes {
        let center = eye.center();
        let left = center.x > 0.0;
        let name = if left { BoneName::LidUpperL } else { BoneName::LidUpperR };
        let ring = shell.and_then(|shell| pick_eye_ring(&rings, shell, &center, eye));
        let arc = match (shell, ring) {
            (Some(shell), Some(ring)) => upper_arc(shell, &ring),
            _ => None,
        };
        let Some((arc_points, median_z, inner, outer)) = arc else {
            // 退路：眼球包围盒的上缘。带动睫毛可以，带动眼睑皮肤不行。
            let half = eye.half_width();
            let (inner_x, outer_x) = if left {
                (center.x - half, center.x + half)
            } else {
                (center.x + half, center.x - half)
            };
            specs.push(FacialBoneSpec {
                name,
                head: Vec3::new(inner_x, center.y, eye.max.z),
                tail: Vec3::new(outer_x, center.y, eye.max.z),
                note: "退化：眼球包围盒上缘（无眼孔边界环），只带动睫毛".to_string(),
            });
            continue;
        };
        // 铰链轴：过眼球球心的横轴。头尾取内外眦的 x，但 y/z 落在球心上。
        specs.push(FacialBoneSpec {
            name,
            head: Vec3::new(inner.x, center.y, center.z),
            tail: Vec3::new(outer.x, center.y, center.z),
            note: format!(
                "眼孔边界环上段 {} 点，枢轴=过眼球球心的横轴（内外眦 x，球心 y/z）",
                arc_points.len()
            ),
        });
        bands.push(LidBand {
            bone: name,
            eye_center: center,
            median_z,
            arc: arc_points,
            inner,
            outer,
        });
    }

    // --- 眉骨：眉部件顶点拟合眉弓弧线 -------------------------------------
    // 眉弓不是一条水平直线：眉头低、眉尾高，前后（y）也有弯曲。用包围盒中心
    // 平面当轴，皱眉时整条眉绕一条平直的轴转，眉尾会跟皮肤脱节。
    for (brow, points) in brows.iter().zip(brow_meshes.iter()) {
        let (name, head, tail, note) = derive_brow_bone(brow, points);
        specs.push(FacialBoneSpec { name, head, tail, note });
    }
    (specs, bands)
}

/// 一根眉骨：优先拟合眉部件顶点的真实弧线，顶点不足时退回包围盒平直线。
fn derive_brow_bone(bounds: &ShaBounds, points: &[Vec3]) -> (BoneName, Vec3, Vec3, String) {
    let center = bounds.center();
    let left = center.x > 0.0;
    let name = if left { BoneName::BrowL } else { BoneName::BrowR };

    match fit_brow_arc_ends(points) {
        Some((inner, outer)) => (
            name,
            inner,
            outer,
            format!(
                "眉部件顶点拟合眉弓：眉头({:+.3},{:+.3},{:+.3}) 眉尾({:+.3},{:+.3},{:+.3})",
                inner.x, inner.y, inner.z, outer.x, outer.y, outer.z
            ),
        ),
        None => {
            let half = bounds.half_width();
            let (inner_x, outer_x) = if left {
                (center.x - half, center.x + half)
            } else {
                (center.x + half, center.x - half)
            };
            (
                name,
                Vec3::new(inner_x, center.y, center.z),
                Vec3::new(outer_x, center.y, center.z),
                "眉部件包围盒（顶点不足，退化为平直线）".to_string(),
            )
        }
    }
}

/// 眉部件顶点 → 眉弓两端：眉头（近中线端）与眉尾（远离中线端）。
///
/// 沿 |x| 从近中线到远离中线分桶取质心，得到眉部件真实走向上的两端点，
/// 让 y/z 跟着真实眉形起伏，而不是锁死在包围盒中心平面上。
fn fit_brow_arc_ends(points: &[Vec3]) -> Option<(Vec3, Vec3)> {
    if points.len() < 4 {
        return None;
    }
    let min_abs = points.iter().map(|p| p.x.abs()).fold(f32::INFINITY, f32::min);
    let max_abs = points
        .iter()
        .map(|p| p.x.abs())
        .fold(f32::NEG_INFINITY, f32::max);
    if max_abs - min_abs < 1e-6 {
        return None;
    }
    const BINS: usize = 12;
    let mut buckets: [Vec<Vec3>; BINS] = std::array::from_fn(|_| Vec::new());
    for point in points {
        let t = ((point.x.abs() - min_abs) / (max_abs - min_abs)).clamp(0.0, 1.0);
        let index = ((t * (BINS as f32 - 1.0)).round() as usize).min(BINS - 1);
        buckets[index].push(*point);
    }
    let centers: Vec<Vec3> = buckets
        .iter()
        .filter(|bucket| !bucket.is_empty())
        .map(|bucket| bucket.iter().sum::<Vec3>() / bucket.len() as f32)
        .collect();
    if centers.len() < 2 {
        return None;
    }
    Some((centers[0], centers[centers.len() - 1]))
}

/// 选出对应某只眼的孔缘环。
fn pick_eye_ring(
    rings: &[Vec<u32>],
    shell: &ShellMesh,
    eye_center: &Vec3,
    eye: &ShaBounds,
) -> Option<Vec<u32>> {
    let mut best: Option<(f32, Vec<u32>)> = None;
    for ring in rings {
        let points: Vec<Vec3> = ring
            .iter()
            .filter_map(|&index| shell.positions.get(index as usize).copied())
            .collect();
        if points.len() < 6 {
            continue;
        }
        let centroid = points.iter().sum::<Vec3>() / points.len() as f32;
        let distance = (centroid - *eye_center).length();
        let min_x = points.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
        let max_x = points.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max);
        let overlap = min_x.max(eye.min.x) < max_x.min(eye.max.x);
        if !overlap {
            continue;
        }
        let better = best
            .as_ref()
            .is_none_or(|(best_distance, _)| distance < *best_distance);
        if better {
            best = Some((distance, ring.clone()));
        }
    }
    best.map(|(_, ring)| ring)
}

/// 取边界环中竖直方向上半段的连续折线，以及它的两个端点（内眦 / 外眦）。
///
/// "上半段"按环自身 z 的中位数切分，不依赖眼球球心——实测孔缘开口中心
/// 低于球心，用球心判会把下睑当上睑。
fn upper_arc(shell: &ShellMesh, ring: &[u32]) -> Option<(Vec<Vec3>, f32, Vec3, Vec3)> {
    let points: Vec<Vec3> = ring
        .iter()
        .filter_map(|&index| shell.positions.get(index as usize).copied())
        .collect();
    if points.len() < 4 {
        return None;
    }
    let mut z_values: Vec<f32> = points.iter().map(|point| point.z).collect();
    z_values.sort_by(f32::total_cmp);
    let median = z_values[z_values.len() / 2];
    // 环是循环的：找最长的一段连续 "上半" 点。
    let count = points.len();
    let is_upper = |index: usize| points[index % count].z >= median;
    let mut best: (usize, usize) = (0, 0);
    for start in 0..count {
        if !is_upper(start) || is_upper(start + count - 1) {
            continue;
        }
        let mut length = 0;
        while length < count && is_upper(start + length) {
            length += 1;
        }
        if length > best.1 {
            best = (start, length);
        }
    }
    if best.1 < 2 {
        return None;
    }
    let arc: Vec<Vec3> = (0..best.1).map(|offset| points[(best.0 + offset) % count]).collect();
    let inner = arc
        .iter()
        .min_by(|a, b| a.x.abs().total_cmp(&b.x.abs()))
        .copied()?;
    let outer = arc
        .iter()
        .max_by(|a, b| a.x.abs().total_cmp(&b.x.abs()))
        .copied()?;
    Some((arc, median, inner, outer))
}
