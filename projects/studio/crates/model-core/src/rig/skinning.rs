//! P1-2 simplified automatic skin weights (plan option A) plus checks.
//!
//! Scope: the body mesh only — clothes, hair, and facial parts are excluded
//! by construction. The solver is deliberately simple (per-vertex
//! inverse-square falloff from deform bone segments plus neighbor smoothing)
//! and sits behind `WeightSolver` so it can later be replaced by a diffusion
//! solver without touching callers.
//!
//! Joint deformation quality is warning-only and deferred. The checks here
//! verify pipeline correctness: weights are structurally valid, and they
//! actually drive the right bones per body region.

mod hands;
pub(crate) use hands::HandRegion;

pub mod brush;

/// 渲染层最终上传的顶点影响槽（joint ids + weights），与 GPU 顶点缓冲同序。
pub type Slots = ([u32; 4], [f32; 4]);

use std::collections::HashMap;

use glam::Vec3;

use crate::config::BoneName;
use crate::skeleton::{DraftSkeleton, StructureCheck, StructureReport};

/// Body mesh in SHA character space; skinning input and output align on
/// these vertices. Built only from the confirmed body mesh so clothes and
/// hair can never leak into the body weights.
pub struct BodyMesh {
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct Influence {
    /// Index into `SkinWeights::palette` (deform bones only).
    pub bone: u16,
    pub weight: f32,
}

impl Influence {
    const NONE: Influence = Influence { bone: 0, weight: 0.0 };
}

pub struct SkinWeights {
    pub solver: String,
    /// Deform bone names; palette index → bone name. `root`/`eye_l`/`eye_r`
    /// never appear here — they are control bones, not skin influences.
    pub palette: Vec<String>,
    /// Per body-mesh vertex, up to 4 influences sorted by descending weight;
    /// unused slots carry weight 0.
    pub per_vertex: Vec<[Influence; 4]>,
    /// 下颌影响域闸门的边界（`None` = 闸门没生效，例如没有下颌骨）。
    ///
    /// 检查器靠它复核「下颌没有爬到后脑勺 / 上胸口」，不用再把口裂分区传进
    /// `check_weights`——闸门的边界随权重一起走，两边不会各说各话。
    pub jaw_region: Option<JawRegion>,
}

/// 下颌影响域的边界。全部来自骨架与实测口裂缝线，跟着角色一起缩放。
///
/// 通用求解器把每根变形骨当成**一条线段**做最近距离衰减。下颌的骨段是
/// 髁突（耳前）→ 下巴，这一段穿过颅骨内部；而 `head` 骨从颅底向前上方长，
/// 根本不覆盖后脑勺——后脑勺的顶点离下颌线段比离 `head` 线段更近，于是
/// 整个后脑勺、耳后、颈后都被判给 `jaw`（实测头壳 21720 个顶点里 12880 个
/// 被 `jaw` 主导），上胸口另有 447 个顶点带 0.18–0.20 的下颌权重。
///
/// 闸门用三条边界把下颌的势力范围收回来：
/// * **深度后界** = 髁突平面：髁突之后是颅骨、耳、颈后。
/// * **高度下界** = 下巴骨点：下巴以下是颈、喉、胸口。
/// * **高度上界** = 口裂缝线：缝以上是上颌（脸颊、额头、后脑勺）。
#[derive(Clone, Copy, Debug)]
pub struct JawRegion {
    /// 髁突（`jaw` 骨的骨头）。
    pub condyle: Vec3,
    /// 下巴（`jaw` 骨的骨尾）。
    pub chin: Vec3,
    /// 口裂缝线高度（z）。实测不到唇缘时为 `None`，上界闸门整条跳过。
    pub mouth_line_z: Option<f32>,
    /// 三条边界的过渡带宽度。
    pub band: f32,
    /// 闸门实际收过权的顶点数。
    pub gated: usize,
}
pub trait WeightSolver {
    fn name(&self) -> &'static str;
    fn solve(&self, mesh: &BodyMesh, skeleton: &DraftSkeleton) -> Result<SkinWeights, String>;
}

/// P1-2 simplified solver: for every vertex, weight each deform bone segment
/// by inverse-power falloff of the point-segment distance, then smooth the
/// weight field over the mesh adjacency and keep the top 4 influences.
pub struct NearestSegmentSolver {
    /// Distance regularization as a fraction of character height H.
    pub epsilon_frac: f32,
    /// Falloff exponent (2 = inverse-square).
    pub falloff_exponent: f32,
    pub smoothing_passes: u32,
    pub smoothing_lambda: f32,
}

impl Default for NearestSegmentSolver {
    fn default() -> Self {
        Self { epsilon_frac: 0.01, falloff_exponent: 2.0, smoothing_passes: 2, smoothing_lambda: 0.35 }
    }
}

const LEGS: [[BoneName; 4]; 2] = [
    [BoneName::ThighL, BoneName::ShinL, BoneName::FootL, BoneName::ToeL],
    [BoneName::ThighR, BoneName::ShinR, BoneName::FootR, BoneName::ToeR],
];

// SHA rest space: +X left, +Z up. Derive all bands from the bind skeleton.
struct LegBands {
    chains: [[usize; 4]; 2],
    pelvis: usize,
    center: f32,
    hip: f32,
    length: f32,
}

fn ramp(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl LegBands {
    fn new(bones: &[&crate::skeleton::SkeletonBone]) -> Option<Self> {
        let index = |name: BoneName| bones.iter().position(|b| b.name == name.as_str());
        let mut chains = [[0; 4]; 2];
        for (chain, names) in chains.iter_mut().zip(LEGS) {
            for (slot, name) in chain.iter_mut().zip(names) {
                *slot = index(name)?;
            }
        }
        let [left, right] = chains.map(|c| bones[c[0]].head);
        let length = (left.z + right.z - bones[chains[0][1]].head.z - bones[chains[1][1]].head.z) * 0.5;
        if left.x <= right.x || length <= 1e-5 { return None; }
        Some(Self { chains, pelvis: index(BoneName::Pelvis)?, center: (left.x + right.x) * 0.5,
            hip: (left.z + right.z) * 0.5, length })
    }

    fn constrain(&self, p: Vec3, segments: &[(Vec3, Vec3)], row: &mut [f32]) {
        let x = (p.x - self.center) / self.length;
        let down = (self.hip - p.z) / self.length;
        // Fade the generic torso field into pelvis before bending at the hip.
        let torso = 1.0 - ramp(-0.32, -0.10, down);
        for i in self.chains.into_iter().flatten() {
            row[i] = 0.0;
        }
        if torso >= 1.0 { return; }
        let scale = torso / row.iter().sum::<f32>().max(f32::EPSILON);
        for value in row.iter_mut() { *value *= scale; }
        let hip = ramp(-0.10, 0.24, down);
        row[self.pelvis] += (1.0 - torso) * (1.0 - hip);
        if hip == 0.0 { return; }

        // Only the crotch bridges both sides. Below it even inner feet are exclusive.
        let width = 0.06 * (1.0 - ramp(0.10, 0.28, down));
        let left = if width > 0.0 { ramp(-width, width, x) } else { f32::from(x >= 0.0) };
        for ([thigh, shin, foot, toe], share) in self.chains.into_iter().zip([left, 1.0 - left]) {
            if share == 0.0 { continue; }
            let len = self.length;
            let knee = ramp(-0.09, 0.09, (segments[shin].0.z - p.z) / len);
            let ankle = ramp(-0.11, 0.11, (segments[foot].0.z - p.z) / len);
            let (base, tip) = segments[toe];
            let bend = ramp(-0.07, 0.07, (p - base).dot((tip - base).normalize_or_zero()) / len);
            let w = hip * share;
            row[thigh] = w * (1.0 - knee);
            row[shin] = w * knee * (1.0 - ankle);
            row[foot] = w * knee * ankle * (1.0 - bend);
            row[toe] = w * knee * ankle * bend;
        }
    }
}

impl WeightSolver for NearestSegmentSolver {
    fn name(&self) -> &'static str {
        "nearest-segment inverse-square + neighbor smoothing"
    }

    fn solve(&self, mesh: &BodyMesh, skeleton: &DraftSkeleton) -> Result<SkinWeights, String> {
        let deform_bones: Vec<&crate::skeleton::SkeletonBone> =
            skeleton.bones.iter().filter(|bone| bone.deform).collect();
        let n_bones = deform_bones.len();
        if n_bones == 0 {
            return Err("skeleton has no deform bones".to_string());
        }
        let n = mesh.positions.len();
        if n == 0 {
            return Err("body mesh has no vertices".to_string());
        }
        let segments: Vec<(Vec3, Vec3)> =
            deform_bones.iter().map(|bone| (bone.head, bone.tail)).collect();
        let epsilon = (self.epsilon_frac * skeleton.character_height).max(1e-4);
        let keep = 4_usize;

        // Dense weight field: n × n_bones, normalized per vertex so the
        // smoothing passes operate on proper distributions.
        let mut dense = vec![0.0_f32; n * n_bones];
        for (vertex_index, point) in mesh.positions.iter().enumerate() {
            let row = &mut dense[vertex_index * n_bones..(vertex_index + 1) * n_bones];
            for (bone_index, (head, tail)) in segments.iter().enumerate() {
                let distance = point_segment_distance(*point, *head, *tail);
                row[bone_index] = 1.0 / (distance + epsilon).powf(self.falloff_exponent);
            }
            let sum: f32 = row.iter().sum();
            if sum > 0.0 && sum.is_finite() {
                for value in row.iter_mut() {
                    *value /= sum;
                }
            }
        }

        // Neighbor smoothing over the mesh adjacency; vertices without
        // adjacency (loose vertices) keep their direct weights.
        let adjacency = build_adjacency(mesh, n);
        let mut next = dense.clone();
        let mut accumulator = vec![0.0_f32; n_bones];
        for _ in 0..self.smoothing_passes {
            for vertex_index in 0..n {
                let neighbors = &adjacency[vertex_index];
                if neighbors.is_empty() {
                    continue;
                }
                accumulator.fill(0.0);
                for &neighbor in neighbors {
                    let neighbor = neighbor as usize;
                    let row = &dense[neighbor * n_bones..(neighbor + 1) * n_bones];
                    for (slot, value) in row.iter().enumerate() {
                        accumulator[slot] += value;
                    }
                }
                let scale = self.smoothing_lambda / neighbors.len() as f32;
                let row = &mut next[vertex_index * n_bones..(vertex_index + 1) * n_bones];
                for (slot, value) in row.iter_mut().enumerate() {
                    *value = (1.0 - self.smoothing_lambda) * *value + accumulator[slot] * scale;
                }
            }
            std::mem::swap(&mut dense, &mut next);
        }

        // Project after smoothing so edges cannot reintroduce forbidden influences.
        let hands: Vec<_> = [true, false].into_iter()
            .filter_map(|left| HandRegion::new(mesh, skeleton, &adjacency, left))
            .collect();
        let legs = LegBands::new(&deform_bones);
        for (v, row) in dense.chunks_exact_mut(n_bones).enumerate() {
            if hands.iter().any(|hand| hand.constrain(v, row)) {
                continue;
            }
            if let Some(legs) = &legs {
                legs.constrain(mesh.positions[v], &segments, row);
            }
        }
        // Pack: normalize, keep the top `keep` influences, renormalize.
        let mut per_vertex = Vec::with_capacity(n);
        let mut order: Vec<usize> = (0..n_bones).collect();
        for vertex_index in 0..n {
            let row = &mut dense[vertex_index * n_bones..(vertex_index + 1) * n_bones];
            let sum: f32 = row.iter().sum();
            if !(sum > 0.0 && sum.is_finite()) {
                return Err(format!("vertex {vertex_index} has degenerate weights (sum {sum})"));
            }
            for value in row.iter_mut() {
                *value /= sum;
            }
            order.clear();
            order.extend(0..n_bones);
            order.sort_by(|&a, &b| row[b].total_cmp(&row[a]));

            let mut influences = [Influence::NONE; 4];
            let mut kept = 0_usize;
            let mut kept_sum = 0.0_f32;
            for &bone_index in order.iter().take(keep) {
                let weight = row[bone_index];
                if weight <= 1e-9 {
                    break;
                }
                influences[kept] = Influence { bone: bone_index as u16, weight };
                kept_sum += weight;
                kept += 1;
            }
            if kept == 0 {
                return Err(format!("vertex {vertex_index} ended with zero influences"));
            }
            for influence in influences.iter_mut().take(kept) {
                influence.weight /= kept_sum;
            }
            per_vertex.push(influences);
        }

        Ok(SkinWeights {
            solver: self.name().to_string(),
            palette: deform_bones.iter().map(|bone| bone.name.clone()).collect(),
            per_vertex,
            jaw_region: None,
        })
    }
}

pub(crate) fn point_segment_distance(point: Vec3, head: Vec3, tail: Vec3) -> f32 {
    let segment = tail - head;
    let length_squared = segment.length_squared();
    if length_squared <= 1e-12 {
        return point.distance(head);
    }
    let t = ((point - head).dot(segment) / length_squared).clamp(0.0, 1.0);
    (head + segment * t).distance(point)
}

pub(crate) fn build_adjacency(mesh: &BodyMesh, vertex_count: usize) -> Vec<Vec<u32>> {
    let mut adjacency = vec![Vec::new(); vertex_count];
    for [a, b, c] in &mesh.triangles {
        let edges = [(*a, *b), (*b, *c), (*c, *a)];
        for (u, v) in edges {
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

/// Influence-count histogram (index 1..=4) and dominant-bone vertex counts,
/// sorted by descending count. Mirrors the statistics kept for the Blender
/// auto-weight reference so the two can be compared side by side.
pub fn weight_statistics(weights: &SkinWeights) -> (Vec<usize>, Vec<(String, usize)>) {
    let (histogram, dominant, _) = influence_statistics(weights);
    (histogram, ranked_counts(weights, dominant))
}

fn influence_statistics(weights: &SkinWeights) -> (Vec<usize>, HashMap<usize, usize>, HashMap<usize, usize>) {
    let mut histogram = vec![0_usize; 5];
    let mut dominant = HashMap::new();
    let mut weighted = HashMap::new();
    for influences in &weights.per_vertex {
        let count = influences.iter().filter(|influence| influence.weight > 1e-6).count();
        histogram[count.min(4)] += 1;
        for influence in influences.iter().filter(|influence| influence.weight > 1e-6) {
            *weighted.entry(influence.bone as usize).or_default() += 1;
        }
        if let Some(first) = influences.first().filter(|influence| influence.weight > 1e-6) {
            *dominant.entry(first.bone as usize).or_default() += 1;
        }
    }
    (histogram, dominant, weighted)
}

fn ranked_counts(weights: &SkinWeights, counts: HashMap<usize, usize>) -> Vec<(String, usize)> {
    let mut ranked: Vec<(String, usize)> = counts
        .into_iter()
        .filter_map(|(bone_index, count)| weights.palette.get(bone_index).map(|name| (name.clone(), count)))
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    ranked
}

mod validation;
pub use validation::check_weights;
use validation::finger_names;

/// Short inspector-panel summary lines.
pub fn weights_summary(weights: &SkinWeights, report: &StructureReport) -> Vec<String> {
    let (histogram, dominant, weighted) = influence_statistics(weights);
    let ranked = ranked_counts(weights, dominant.clone());
    let zero_impact = weights.palette.iter().enumerate().filter(|(index, _)| !weighted.contains_key(index)).count();
    let secondary_only = weights.palette.iter().enumerate().filter(|(index, _)| weighted.contains_key(index) && !dominant.contains_key(index)).count();
    let mut lines = vec![
        "SKIN · P1-2 simplified auto weights".to_string(),
        format!("solver: {}", weights.solver),
        format!("{} verts · {} bones", weights.per_vertex.len(), weights.palette.len()),
        format!(
            "checks: {}/{} pass",
            report.passed_count(),
            report.checks.len()
        ),
        format!(
            "influences 1/2/3/4: {}/{}/{}/{}",
            histogram[1], histogram[2], histogram[3], histogram[4]
        ),
        format!("bone impact: zero={} · secondary-only={} · dominant={}", zero_impact, secondary_only, dominant.len()),
    ];
    if let Some((top_name, top_count)) = ranked.first() {
        lines.push(format!("dominant: {top_name} {top_count} verts"));
    }
    let missing=report.checks.iter().filter(|c|c.detail.starts_with("unavailable:")).count();
    lines.push(format!("未评估 {missing} 项 · 需复核 {} 项",report.checks.len()-report.passed_count()-missing));
    lines
}

/// Full console/artifact report.
pub fn format_weights_report(weights: &SkinWeights, report: &StructureReport) -> String {
    let (histogram, ranked) = weight_statistics(weights);
    let (_, dominant, weighted) = influence_statistics(weights);
    let zero_impact = weights.palette.iter().enumerate().filter(|(index, _)| !weighted.contains_key(index)).count();
    let secondary_only = weights.palette.iter().enumerate().filter(|(index, _)| weighted.contains_key(index) && !dominant.contains_key(index)).count();
    let mut out = String::new();
    out.push_str(&format!(
        "=== P1-2 skin weights ({}) — {} vertices, {} palette bones ===\n",
        weights.solver,
        weights.per_vertex.len(),
        weights.palette.len()
    ));
    for check in &report.checks {
        out.push_str(&format!(
            "[{}] {} — {}\n",
            if check.passed { "pass" } else if check.detail.starts_with("unavailable:") { "N/A" } else { "FAIL" },
            check.label,
            check.detail
        ));
        for error in &check.errors {
            out.push_str(&format!("        {error}\n"));
        }
    }
    out.push_str(&format!(
        "influence count histogram: 1={}, 2={}, 3={}, 4={}\n",
        histogram[1], histogram[2], histogram[3], histogram[4]
    ));
    out.push_str(&format!("bone impact summary: zero={} · secondary-only={} · dominant={}\n", zero_impact, secondary_only, dominant.len()));
    out.push_str("dominant bone distribution:\n");
    for (name, count) in &ranked {
        out.push_str(&format!(
            "    {:<12} {:>6} ({:.1}%)\n",
            name,
            count,
            *count as f32 * 100.0 / weights.per_vertex.len() as f32
        ));
    }
    out.push_str("=== note: simplified weights; joint deformation quality is a deferred warning, not a pass ===\n");
    out
}

#[cfg(test)]
mod inspection_tests {
    use super::*;
    #[test]
    fn secondary_only_is_not_an_orphan() {
        let weights=SkinWeights {solver:"test".into(),palette:vec!["main".into(),"secondary".into(),"unused".into()],
            per_vertex:vec![[Influence{bone:0,weight:0.7},Influence{bone:1,weight:0.3},Influence::NONE,Influence::NONE]],jaw_region:None};
        let (hist,dominant,weighted)=influence_statistics(&weights);
        assert_eq!(hist[2],1);
        assert_eq!(dominant.get(&1),None);
        assert_eq!(weighted.get(&1),Some(&1));
        assert!(!weighted.contains_key(&2));
    }
}
