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

/// Fraction of region vertices whose dominant bone must be in the expected
/// set for the region check to pass. Region checks are pipeline-correctness
/// verification (weights drive the right chains), not a deformation-quality
/// threshold.
const REGION_PASS_FRACTION: f32 = 0.9;

use crate::pose::{RegionKind, ProbeRegion, RigBind};
struct RegionSpec {
    check_label: &'static str,
    expected: Vec<&'static str>,
    kind: RegionKind,
}

/// 本侧 15 根指骨的名字（`_l` 或 `_r`）。手臂区域必须把它们算进期望集：
/// 手部选区内指骨可以主导自己的指节。
fn finger_names(left: bool) -> Vec<&'static str> {
    let suffix = if left { "_l" } else { "_r" };
    crate::skeleton::finger_bone_segments()
        .into_iter()
        .filter(|(name, _, _)| name.ends_with(suffix))
        .map(|(name, _, _)| name)
        .collect()
}

/// Body regions with the bone chains that are allowed to dominate them.
/// Share the bind-relative region definition with the pose probes.
fn region_specs() -> Vec<RegionSpec> {
    let mut left_arm = vec![
        BoneName::UpperArmL.as_str(),
        BoneName::ForearmL.as_str(),
        BoneName::HandL.as_str(),
        BoneName::ClavicleL.as_str(),
        BoneName::Chest.as_str(),
    ];
    left_arm.extend(finger_names(true));
    let mut right_arm = vec![
        BoneName::UpperArmR.as_str(),
        BoneName::ForearmR.as_str(),
        BoneName::HandR.as_str(),
        BoneName::ClavicleR.as_str(),
        BoneName::Chest.as_str(),
    ];
    right_arm.extend(finger_names(false));
    vec![
        RegionSpec {
            check_label: "region dominance: head",
            expected: vec![
                BoneName::Head.as_str(),
                BoneName::Jaw.as_str(),
                BoneName::Neck.as_str(),
            ],
            kind: RegionKind::Head,
        },
        RegionSpec {
            check_label: "region dominance: torso",
            expected: vec![
                BoneName::Spine01.as_str(),
                BoneName::Spine02.as_str(),
                BoneName::Chest.as_str(),
                BoneName::Pelvis.as_str(),
                BoneName::Neck.as_str(),
                BoneName::ClavicleL.as_str(),
                BoneName::ClavicleR.as_str(),
                BoneName::ThighL.as_str(),
                BoneName::ThighR.as_str(),
            ],
            kind: RegionKind::Torso,
        },
        RegionSpec {
            check_label: "region dominance: left arm",
            expected: left_arm,
            kind: RegionKind::Arm { left:true },
        },
        RegionSpec {
            check_label: "region dominance: right arm",
            expected: right_arm,
            kind: RegionKind::Arm { left:false },
        },
        RegionSpec {
            check_label: "region dominance: left leg",
            expected: vec![
                BoneName::ThighL.as_str(),
                BoneName::ShinL.as_str(),
                BoneName::FootL.as_str(),
                BoneName::Pelvis.as_str(),
            ],
            kind: RegionKind::Leg { left:true },
        },
        RegionSpec {
            check_label: "region dominance: right leg",
            expected: vec![
                BoneName::ThighR.as_str(),
                BoneName::ShinR.as_str(),
                BoneName::FootR.as_str(),
                BoneName::Pelvis.as_str(),
            ],
            kind: RegionKind::Leg { left:false },
        },
    ]
}

/// Structure checks required by the P1-2 slice: valid palette, coverage,
/// normalization, influence limits, finite values, plus region dominance as
/// the "weights actually drive the mesh" pipeline check.
pub fn check_weights(weights: &SkinWeights, mesh: &BodyMesh, skeleton: &DraftSkeleton) -> StructureReport {
    let mut checks = Vec::new();

    // 1. Palette is exactly the deform bone set of the skeleton.
    let mut expected: Vec<&str> =
        skeleton.bones.iter().filter(|bone| bone.deform).map(|bone| bone.name.as_str()).collect();
    expected.sort_unstable();
    let mut actual: Vec<&str> = weights.palette.iter().map(String::as_str).collect();
    actual.sort_unstable();
    let control_leak = actual
        .iter()
        .any(|name| BoneName::parse(name).is_some_and(BoneName::is_control));
    checks.push(StructureCheck {
        label: "palette is the deform bone set",
        passed: expected == actual && !control_leak,
        detail: format!("{} palette bones, {} deform bones in skeleton", actual.len(), expected.len()),
        errors: if expected == actual && !control_leak {
            Vec::new()
        } else {
            let mut errors = vec![format!(
                "expected [{}], found [{}]",
                expected.join(","),
                actual.join(",")
            )];
            if control_leak {
                errors.push("control bones (root/eye) leaked into the weight palette".to_string());
            }
            errors
        },
    });

    // 2./3./4./5. Per-vertex validity: coverage, normalization, influence
    //    count, ordering, references, finite non-negative values.
    let mut coverage_errors = Vec::new();
    let mut normalization_errors = Vec::new();
    let mut reference_errors = Vec::new();
    let mut value_errors = Vec::new();
    let mut influence_overflow = 0_usize;
    let palette_len = weights.palette.len();
    if weights.per_vertex.len() != mesh.positions.len() {
        coverage_errors.push(format!(
            "weight rows {} != mesh vertices {}",
            weights.per_vertex.len(),
            mesh.positions.len()
        ));
    }
    for (vertex_index, influences) in weights.per_vertex.iter().enumerate() {
        let live: Vec<&Influence> = influences.iter().filter(|influence| influence.weight > 1e-6).collect();
        if live.is_empty() {
            coverage_errors.push(format!("vertex {vertex_index} has no influence"));
        }
        if live.len() > 4 {
            influence_overflow += 1;
        }
        let sum: f32 = influences.iter().map(|influence| influence.weight).sum();
        if (sum - 1.0).abs() > 1e-4 {
            normalization_errors.push(format!("vertex {vertex_index} weight sum {sum:.6}"));
        }
        for pair in influences.windows(2) {
            if pair[0].weight < pair[1].weight {
                reference_errors.push(format!("vertex {vertex_index} influences not sorted descending"));
                break;
            }
        }
        let mut seen = std::collections::HashSet::new();
        for influence in &live {
            if influence.bone as usize >= palette_len {
                reference_errors.push(format!(
                    "vertex {vertex_index} references bone index {} >= palette {palette_len}",
                    influence.bone
                ));
                break;
            }
            if !seen.insert(influence.bone) {
                reference_errors.push(format!("vertex {vertex_index} has duplicate bone {}", influence.bone));
                break;
            }
        }
        for influence in influences {
            if !influence.weight.is_finite() || influence.weight < 0.0 {
                value_errors.push(format!(
                    "vertex {vertex_index} bone {} weight {}",
                    influence.bone, influence.weight
                ));
            }
        }
        if coverage_errors.len() > 8 || normalization_errors.len() > 8 {
            break;
        }
    }
    checks.push(StructureCheck {
        label: "every vertex weighted (no unassigned)",
        passed: coverage_errors.is_empty(),
        detail: format!("{} vertices", weights.per_vertex.len()),
        errors: coverage_errors,
    });
    checks.push(StructureCheck {
        label: "weights normalized (sum = 1)",
        passed: normalization_errors.is_empty(),
        detail: "tolerance 1e-4".to_string(),
        errors: normalization_errors,
    });
    checks.push(StructureCheck {
        label: "at most 4 influences per vertex",
        passed: influence_overflow == 0,
        detail: format!("{influence_overflow} vertices exceed 4 live influences"),
        errors: Vec::new(),
    });
    checks.push(StructureCheck {
        label: "bone references valid & sorted",
        passed: reference_errors.is_empty(),
        detail: "indices < palette length, unique, descending".to_string(),
        errors: reference_errors,
    });
    checks.push(StructureCheck {
        label: "weights finite & non-negative",
        passed: value_errors.is_empty(),
        detail: "no NaN/inf/negative values".to_string(),
        errors: value_errors,
    });

    // 6. No orphan palette bones: every palette bone must be referenced by at
    //    least one vertex, otherwise it is dead weight in the bind.
    let (_, _, weighted) = influence_statistics(weights);
    let used: std::collections::HashSet<&str> = weighted
        .keys()
        .filter_map(|index| weights.palette.get(*index).map(String::as_str))
        .collect();
    let orphans: Vec<&str> = expected.iter().copied().filter(|name| !used.contains(name)).collect();
    checks.push(StructureCheck {
        label: "no orphan palette bones",
        passed: orphans.is_empty(),
        detail: format!("{}/{} palette bones referenced", used.len(), expected.len()),
        errors: orphans.iter().map(|name| format!("bone {name} influences no vertex")).collect(),
    });

    if weights.per_vertex.len() != mesh.positions.len() || mesh.triangles.iter().flatten().any(|&i| i as usize >= mesh.positions.len()) {
        checks.push(StructureCheck {label:"region samples",passed:false,detail:"unavailable: incompatible mesh and weight rows".into(),errors:vec![]});
        return StructureReport{checks};
    }
    // 7. Region dominance: weights drive the right chains.
    let bind=RigBind::build(skeleton);
    for region in region_specs() {
        let selection=ProbeRegion::new(region.kind,&bind);
        let expected_set: std::collections::HashSet<&str> = region.expected.iter().copied().collect();
        let indices: Vec<usize> = mesh
            .positions
            .iter()
            .enumerate()
            .filter(|(_, point)| selection.contains(**point))
            .map(|(index, _)| index)
            .collect();
        if indices.is_empty() {
            checks.push(StructureCheck {
                label: region.check_label,
                passed: false,
                detail: "unavailable: region matched no vertices".to_string(),
                errors: vec!["region predicate matched nothing — check region bounds".to_string()],
            });
            continue;
        }
        let mut dominant_in_set = 0_usize;
        let mut secondary_in_set = 0_usize;
        let mut leaks: HashMap<&str, usize> = HashMap::new();
        for &index in &indices {
            let row = &weights.per_vertex[index];
            let dominant = row.first().filter(|influence| influence.weight > 1e-6);
            let dominant_name = dominant.and_then(|influence| weights.palette.get(influence.bone as usize)).map(String::as_str);
            if dominant_name.is_some_and(|name| expected_set.contains(name)) {
                dominant_in_set += 1;
            } else if row.iter().any(|influence| influence.weight > 1e-6
                && weights.palette.get(influence.bone as usize).is_some_and(|name| expected_set.contains(name.as_str()))) {
                secondary_in_set += 1;
            } else if let Some(name) = dominant_name {
                *leaks.entry(name).or_default() += 1;
            }
        }
        let fraction = dominant_in_set as f32 / indices.len() as f32;
        let mut leak_ranked: Vec<(String, usize)> =
            leaks.into_iter().map(|(name, count)| (name.to_string(), count)).collect();
        leak_ranked.sort_by(|a, b| b.1.cmp(&a.1));
        let leak_text = if leak_ranked.is_empty() {
            "none".to_string()
        } else {
            leak_ranked
                .iter()
                .take(3)
                .map(|(name, count)| format!("{name} {:.1}%", *count as f32 * 100.0 / indices.len() as f32))
                .collect::<Vec<_>>()
                .join(", ")
        };
        checks.push(StructureCheck {
            label: region.check_label,
            passed: fraction >= REGION_PASS_FRACTION,
            detail: format!(
                "{} verts; dominant {}/{} ({:.1}%), secondary-only {}, zero/foreign {}; leaks: {}",
                indices.len(), dominant_in_set, indices.len(), fraction * 100.0,
                secondary_in_set, indices.len().saturating_sub(dominant_in_set + secondary_in_set), leak_text
            ),
            errors: Vec::new(),
        });
    }

    let deform: Vec<_> = skeleton.bones.iter().filter(|b| b.deform).collect();
    if let Some(bands) = LegBands::new(&deform) {
        let names: Vec<_> = weights.palette.iter().map(|n| BoneName::parse(n)).collect();
        for (side, label) in ["left leg isolation", "right leg isolation"].into_iter().enumerate() {
            let mut leak = 0.0_f32;
            let mut thigh = 1.0_f32;
            let mut follow = 1.0_f32;
            let mut samples = 0;
            for (p, row) in mesh.positions.iter().zip(&weights.per_vertex) {
                let dx = (p.x - bands.center) * if side == 0 { 1.0 } else { -1.0 };
                if dx <= 0.065 * bands.length { continue; }
                let sum = |bones: &[BoneName]| row.iter().filter(|i| {
                    names.get(i.bone as usize).is_some_and(|n| n.is_some_and(|b| bones.contains(&b)))
                }).map(|i| i.weight).sum::<f32>();
                leak = leak.max(sum(&LEGS[1 - side]));
                let down = (bands.hip - p.z) / bands.length;
                if down >= 0.30 {
                    follow = follow.min(sum(&LEGS[side]));
                }
                if (0.35..=0.90).contains(&down) {
                    samples += 1;
                    thigh = thigh.min(sum(&LEGS[side][..1]));
                }
            }
            checks.push(StructureCheck {
                label,
                passed: samples > 0 && leak <= 1e-6 && thigh >= 0.90 && follow >= 0.9999,
                detail: format!("opposite max {leak:.7}, mid-thigh min {thigh:.5} ({samples} verts), chain min {follow:.5}"),
                errors: Vec::new(),
            });
        }
    }

    // 8. P2-6: skin next to each brow segment must carry that brow's weight.
    //    Otherwise brow_down moves the eyebrow strips like stickers.
    let brow_indices: std::collections::HashSet<u16> = weights
        .palette
        .iter()
        .enumerate()
        .filter(|(_, name)| matches!(name.as_str(), "brow_l" | "brow_r"))
        .map(|(index, _)| index as u16)
        .collect();
    let brow_segments: Vec<(Vec3, Vec3)> = skeleton
        .bones
        .iter()
        .filter(|bone| matches!(bone.name.as_str(), "brow_l" | "brow_r"))
        .map(|bone| (bone.head, bone.tail))
        .collect();
    let mut near_brow = 0_usize;
    let mut following = 0_usize;
    for (index, point) in mesh.positions.iter().enumerate() {
        let near = brow_segments.iter().any(|(head, tail)| {
            let axis = *tail - *head;
            let length_sq = axis.length_squared();
            if length_sq < 1e-10 {
                return false;
            }
            let t = ((*point - *head).dot(axis) / length_sq).clamp(0.0, 1.0);
            point.distance(*head + axis * t) <= 0.06 * skeleton.character_height / 7.0
        });
        if !near {
            continue;
        }
        near_brow += 1;
        if weights.per_vertex[index]
            .iter()
            .any(|influence| influence.weight > 1e-4 && brow_indices.contains(&influence.bone))
        {
            following += 1;
        }
    }
    let brow_fraction = if near_brow == 0 {
        0.0
    } else {
        following as f32 / near_brow as f32
    };
    checks.push(StructureCheck {
        label: "brow skin follows brow bones",
        passed: near_brow >= 20 && brow_fraction >= 0.6,
        detail: if brow_segments.is_empty() {"unavailable: no brow bones".into()}
            else if near_brow==0 {"unavailable: no vertices in brow region".into()}
            else {format!("{following}/{near_brow} head-shell verts near brow carry a brow weight")},
        errors: if near_brow >= 20 && brow_fraction >= 0.6 {
            Vec::new()
        } else {
            vec!["brow weight band is missing or too narrow".to_string()]
        },
    });

    // 9. P2-7 hand weight hygiene: fingers must not smear into each other
    //    (cross-finger weight is only allowed on the narrow seam fabric between
    //    touching fingers), and the hand↔finger transition must not be a hard
    //    0/1 cut. Both limits scale with the geometry, not with this asset.
    for left in [true, false] {
        let suffix = if left { "_l" } else { "_r" };
        let hand_name = if left { BoneName::HandL.as_str() } else { BoneName::HandR.as_str() };
        let Some(hand_index) = weights.palette.iter().position(|name| name == hand_name) else {
            continue;
        };
        let mut finger_order: Vec<String> = Vec::new();
        let mut finger_segments: HashMap<String, [Option<u16>; 3]> = HashMap::new();
        for (name, _, _) in crate::skeleton::finger_bone_segments() {
            let Some(stem) = name.strip_suffix(suffix) else { continue };
            let Some((finger, segment)) = stem.rsplit_once('_') else { continue };
            let segment = match segment {
                "01" => 0_usize,
                "02" => 1,
                "03" => 2,
                _ => continue,
            };
            let Some(palette_index) = weights.palette.iter().position(|entry| entry == name) else {
                continue;
            };
            let entry = finger_segments.entry(finger.to_string()).or_insert_with(|| {
                finger_order.push(finger.to_string());
                [None; 3]
            });
            entry[segment] = Some(palette_index as u16);
        }
        let mut bone_owner: HashMap<u16, (usize, usize)> = HashMap::new();
        let mut side_bones: std::collections::HashSet<u16> = std::collections::HashSet::new();
        side_bones.insert(hand_index as u16);
        for (chain, finger) in finger_order.iter().enumerate() {
            let Some(slots) = finger_segments.get(finger) else { continue };
            for (segment, slot) in slots.iter().enumerate() {
                if let Some(bone) = slot {
                    bone_owner.insert(*bone, (chain, segment));
                    side_bones.insert(*bone);
                }
            }
        }
        if bone_owner.is_empty() {
            continue;
        }
        let mask: Vec<bool> = weights
            .per_vertex
            .iter()
            .map(|slot| slot[0].weight > 1e-6 && side_bones.contains(&slot[0].bone))
            .collect();
        let hand_weight = |vertex: usize| -> f32 {
            weights.per_vertex[vertex]
                .iter()
                .filter(|influence| influence.weight > 0.0 && influence.bone == hand_index as u16)
                .map(|influence| influence.weight)
                .sum()
        };
        let mut finger_dominant = 0_usize;
        let mut cross_sum = 0.0_f64;
        let mut over_005 = 0_usize;
        let mut over_020 = 0_usize;
        let mut cross_max = 0.0_f32;
        let mut max_chains = 0_usize;
        for vertex in 0..weights.per_vertex.len() {
            if !mask[vertex] {
                continue;
            }
            let slot = weights.per_vertex[vertex];
            let Some(&(own_chain, _)) = bone_owner.get(&slot[0].bone) else { continue };
            finger_dominant += 1;
            let mut cross = 0.0_f32;
            let mut chains: Vec<usize> = Vec::new();
            for influence in slot.iter() {
                if influence.weight <= 1e-6 {
                    continue;
                }
                let Some(&(chain, _)) = bone_owner.get(&influence.bone) else { continue };
                if !chains.contains(&chain) {
                    chains.push(chain);
                }
                if chain != own_chain {
                    cross += influence.weight;
                }
            }
            cross_sum += cross as f64;
            over_005 += usize::from(cross > 0.05);
            over_020 += usize::from(cross > 0.20);
            cross_max = cross_max.max(cross);
            max_chains = max_chains.max(chains.len());
        }
        let mean_cross = if finger_dominant > 0 {
            (cross_sum / finger_dominant as f64) as f32
        } else {
            0.0
        };
        let share_005 = if finger_dominant > 0 {
            over_005 as f32 / finger_dominant as f32
        } else {
            0.0
        };
        let share_020 = if finger_dominant > 0 {
            over_020 as f32 / finger_dominant as f32
        } else {
            0.0
        };
        let cross_ok = finger_dominant >= 20
            && mean_cross <= 0.05
            && share_005 <= 0.20
            && share_020 <= 0.12
            && max_chains <= 3;
        checks.push(StructureCheck {
            label: if left {
                "hand cross-finger weights left"
            } else {
                "hand cross-finger weights right"
            },
            passed: cross_ok,
            detail: if finger_dominant==0 {"unavailable: no dominant finger samples".into()}else{format!(
                "{finger_dominant} finger verts; mean cross {mean_cross:.4} (≤0.05), >0.05 {:.1}% (≤20%), >0.20 {:.1}% (≤12%), max {cross_max:.3}, chains/vertex {max_chains} (≤3)",
                share_005 * 100.0,
                share_020 * 100.0
            )},
            errors: Vec::new(),
        });
        let mut region_triangles = 0_usize;
        let mut seam_triangles = 0_usize;
        for triangle in &mesh.triangles {
            let vertices = [triangle[0] as usize, triangle[1] as usize, triangle[2] as usize];
            if !vertices.iter().all(|&vertex| mask[vertex]) {
                continue;
            }
            region_triangles += 1;
            let has_pure_hand = vertices.iter().any(|&vertex| hand_weight(vertex) >= 0.99);
            let has_half_finger = vertices.iter().any(|&vertex| {
                1.0 - hand_weight(vertex) >= 0.5
                    && bone_owner.contains_key(&weights.per_vertex[vertex][0].bone)
            });
            if has_pure_hand && has_half_finger {
                seam_triangles += 1;
            }
        }
        let seam_ok = region_triangles > 0 && seam_triangles * 200 <= region_triangles;
        checks.push(StructureCheck {
            label: if left { "hand-finger seam left" } else { "hand-finger seam right" },
            passed: seam_ok,
            detail: if region_triangles==0 {"unavailable: no hand triangles".into()}else{format!(
                "{seam_triangles}/{region_triangles} hand-region triangles jump pure hand (≥0.99) → finger (≥0.5); need ≤0.5%"
            )},
            errors: Vec::new(),
        });
    }

    // 10. P1-2 修正：下颌影响域。下颌骨段（髁突 → 下巴）穿过颅骨内部，通用
    //     求解器会把后脑勺、耳后、颈后、上胸口一起判给下颌——实测头壳 59% 的
    //     顶点被下颌主导。闸门按三条几何边界收权，这里用同一组边界复核。
    if let Some(region) = weights.jaw_region {
        if let Some(jaw_index) = weights.palette.iter().position(|name| name == BoneName::Jaw.as_str()) {
            let weight_of = |vertex: usize| -> f32 {
                weights.per_vertex[vertex]
                    .iter()
                    .filter(|influence| influence.bone as usize == jaw_index)
                    .map(|influence| influence.weight)
                    .sum()
            };
            let mut carriers = 0_usize;
            let mut behind = 0_usize;
            let mut below = 0_usize;
            let mut above = 0_usize;
            let mut dominant_above = 0_usize;
            for (vertex, point) in mesh.positions.iter().enumerate() {
                let weight = weight_of(vertex);
                if weight <= 1e-6 {
                    continue;
                }
                carriers += 1;
                // 髁突平面之后是颅骨 / 耳 / 颈后。
                if point.y > region.condyle.y + region.band {
                    behind += 1;
                }
                // 下巴骨点以下是颈 / 喉 / 胸口。
                if point.z < region.chin.z - region.band {
                    below += 1;
                }
                // 口裂缝线以上是上颌（脸颊 / 额头 / 后脑勺）。缝线只实测到嘴角，
                // 横向外推会往上飘约一个过渡带，所以上界留两个过渡带的余量。
                if let Some(mouth_line) = region.mouth_line_z {
                    if weight > 0.1 && point.z > mouth_line + 2.0 * region.band {
                        above += 1;
                    }
                    if weights.per_vertex[vertex][0].bone as usize == jaw_index
                        && point.z > mouth_line + region.band
                    {
                        dominant_above += 1;
                    }
                }
            }
            checks.push(StructureCheck {
                label: "jaw stays inside the mandible region",
                passed: carriers > 0 && behind == 0 && below == 0 && above == 0 && dominant_above == 0,
                detail: if carriers == 0 {"unavailable: no jaw carriers".into()} else {format!(
                    "{carriers} weighted verts; behind condyle {behind}, below chin {below}, above mouth line {above}, jaw-dominant above mouth line {dominant_above}"
                )},
                errors: Vec::new(),
            });

            // 下巴必须跟下颌：下巴骨点附近的皮肤要带满下颌权重，否则张嘴时下巴不动。
            let radius = region.condyle.distance(region.chin) * 0.25;
            let mut chin_verts = 0_usize;
            let mut chin_following = 0_usize;
            let mut chin_min = 1.0_f32;
            for (vertex, point) in mesh.positions.iter().enumerate() {
                if point.distance(region.chin) > radius {
                    continue;
                }
                chin_verts += 1;
                let weight = weight_of(vertex);
                chin_min = chin_min.min(weight);
                if weight >= 0.8 {
                    chin_following += 1;
                }
            }
            checks.push(StructureCheck {
                label: "chin follows the jaw",
                passed: chin_verts > 0 && chin_following * 100 >= chin_verts * 90,
                detail: if chin_verts==0 {"unavailable: no chin samples".into()}else{format!(
                    "{chin_following}/{chin_verts} verts within {radius:.3} of the chin carry jaw ≥ 0.8 (min {chin_min:.3})"
                )},
                errors: Vec::new(),
            });
        }
    }

    StructureReport { checks }
}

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
