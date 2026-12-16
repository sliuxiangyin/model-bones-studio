//! S3 后半：把 FaceIt 90 根 DEF 骨（已由 `rig_fit` 摆到模型头部）的权重算出来。
//!
//! 权重只服务**离线烘焙**（S4：52 个姿势逐个求值 → 形态键 delta），不参与运行时
//! 蒙皮——运行时仍是 SHA 60 根骨的 `loader/weights.rs` 那套。两套权重互不覆盖。
//!
//! # 与通用求解器的关系（§3.2 结论落地）
//!
//! 通用求解器（`rig/skinning.rs::NearestSegmentSolver`）与骨名、骨数解耦，算法
//! 原样复用：反平方距离 + 邻接平滑 + top-4 截断。但**正则项必须换量纲**：它用
//! `epsilon = epsilon_frac × character_height`，而 FaceIt 骨网是头部尺度，
//! 沿用全身高度会让 90 根骨拿到几乎均分的权重。这里改成**骨网内生尺度**——
//! 各骨中点到最近其它骨中点距离的中位数的一半，不依赖 `character_height`。
//!
//! # 三条规则
//!
//! 1. **面部外壳闸门**（对应 FaceIt 的「地标凸包外权重清零、归入 `DEF-face`」）：
//!    离最近面部骨超过 `outer` 的顶点全部归 `DEF-face`（它在整个姿势表里从不动，
//!    烘出来位移恒为 0）；`inner..outer` 之间渐变。没有这道闸门，后脑勺和脖子会
//!    被最近的面部骨拽着走。
//! 2. **口裂分区**（对应 `apply_face_weight_rules`）：原规则硬编码
//!    `BoneName::Head` / `BoneName::Jaw`，这里改成**骨名族**驱动——
//!    下颌族 = `DEF-jaw*` / `DEF-chin*` / `DEF-lip.B*` / `DEF-teeth.B` / `DEF-tongue*`，
//!    其余面部骨为上颌族，`DEF-face` 是根、永不参与门控。唇缘几何判定
//!    （`MouthSheet`）与骨名无关，直接复用。
//! 3. **眉周**：FaceIt 有 16 根 `DEF-brow.*`（8 对），SHA 那套「单根眉骨线段衰减
//!    带」不适用，**不实现**。16 根短骨 + 内生 epsilon 下通用求解器本身就能把权重
//!    限制在眉周；这一条靠 [`format_report`] 里的泄漏统计复核，而不是靠拍脑袋的带。
//!
//! # 坐标系
//!
//! `rig_fit` 的产物已经在 SHA 空间（它拟合的目标就是 sidecar 里的 SHA 地标），
//! 所以这里**不需要**再做 FaceIt→SHA 转换。需要转换的是 S4 的姿态表
//! （`faceit_def_pose.json` 的 delta 在 FaceIt 骨架空间）。

use std::collections::HashMap;

use glam::Vec3;
use serde::Serialize;

use crate::face_shell::{MouthSheet, smoothstep};
use crate::skinning::Influence;

use super::rig_fit::PlacedRig;

/// 每个顶点最多保留的影响数（与运行时蒙皮一致，烘焙不需要更多）。
const KEEP: usize = 4;
/// 邻接平滑轮数 / 强度（与 `NearestSegmentSolver` 默认一致）。
const SMOOTHING_PASSES: usize = 2;
const SMOOTHING_LAMBDA: f32 = 0.35;
/// 面部外壳闸门：到最近面部骨的距离在 `len×INNER` 以内完全信任求解器，
/// 超过 `len×OUTER` 全部归 `DEF-face`。`len` = 骨段长度中位数。
const HULL_INNER: f32 = 2.0;
const HULL_OUTER: f32 = 4.0;
/// 规则交还给求解器的过渡带宽度（沿 y，靠近下颌角），与 `loader` 的 `FRONT_FADE` 同值。
const FRONT_FADE: f32 = 0.06;

/// FaceIt 根骨：整个 52 形姿势表里从不动（已核对 `faceit_def_pose.json`）。
pub const ROOT_BONE: &str = "DEF-face";

/// 口腔 / 眼球**部件骨**：只驱动它们自己的部件网格，头壳上权重必须为 0。
///
/// FaceIt 的绑定流程里，眼球 / 牙齿 / 舌头是按语义顶点组**直接覆盖**到指定骨的
/// （§3.1 第 5 步），主体网格上这些骨的权重是 0。本项目的头壳是一个整块网格，
/// 通用求解器按最近骨段分配，会把腭侧内壁、口腔底、舌下那一片头壳皮肤判给
/// `DEF-teeth.*` / `DEF-tongue.*` / `DEF_eye.*`——实测 2690 个顶点带这些骨的权重、
/// 1080 个被它们主导，烘出来就是「牙齿带着牙龈外皮一起动」。
///
/// 注意 `DEF-lid.*` **不在**此列：眼睑皮肤就在头壳上，眨眼形主力正是这 16 根骨。
pub fn is_part_bone(name: &str) -> bool {
    name.starts_with("DEF-teeth") || name.starts_with("DEF-tongue") || name.starts_with("DEF_eye")
}

/// 骨名族：决定口裂分区怎么门控。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    /// `DEF-face`：根骨，永不门控。
    Root,
    /// 下颌族：缝线以下的下唇、口腔底、下巴。
    Lower,
    /// 其余面部骨：上唇、腭、鼻、颊、眼周、额。
    Upper,
}

fn family_of(name: &str) -> Family {
    if name == ROOT_BONE {
        return Family::Root;
    }
    let lower = name.starts_with("DEF-jaw")
        || name.starts_with("DEF-chin")
        || name.starts_with("DEF-lip.B")
        || name == "DEF-teeth.B"
        || name.starts_with("DEF-tongue");
    if lower { Family::Lower } else { Family::Upper }
}

/// 90 根 DEF 骨在头壳上的权重。
#[derive(Clone, Debug, Serialize)]
pub struct FaceItWeights {
    pub solver: String,
    /// palette 下标 → 骨名（只含变形骨，且未标记 `removed`）。
    pub palette: Vec<String>,
    /// 每个顶点最多 4 个影响，按权重降序。
    pub per_vertex: Vec<[Influence; 4]>,
    /// 实际用的正则项（模型空间单位）。
    pub epsilon: f32,
    /// 闸门半径（inner, outer）。
    pub hull: (f32, f32),
    pub notes: Vec<String>,
}

impl FaceItWeights {
    pub fn bone_index(&self, name: &str) -> Option<usize> {
        self.palette.iter().position(|entry| entry == name)
    }
}

/// 求解所需的输入。
pub struct WeightInputs<'a> {
    /// `rig_fit::place` 的产物（SHA 空间）。
    pub rig: &'a PlacedRig,
    /// 头壳顶点（SHA 空间）与三角面。
    pub positions: &'a [Vec3],
    pub triangles: &'a [[u32; 3]],
    /// 口裂分区；`None` 时跳过规则 2。
    pub mouth_sheet: Option<&'a MouthSheet>,
    /// `positions` 下标 → 传给 `MouthSheet::label` 的焊接下标。
    /// 直接在焊接网格上求解时传 `None`（下标即焊接下标）。
    pub label_index: Option<&'a [u32]>,
    /// 面部前方阈值（y）：规则只作用在 `y < front_limit` 的区域。
    pub front_limit: f32,
}

/// 骨网内生尺度：各骨中点到**最近其它骨中点**距离的中位数的一半。
///
/// 不用 `character_height`：FaceIt 骨网是头部尺度，全身高度会让反平方项被压平。
pub fn intrinsic_epsilon(segments: &[(Vec3, Vec3)]) -> f32 {
    let mids: Vec<Vec3> = segments.iter().map(|(head, tail)| (*head + *tail) * 0.5).collect();
    let mut nearest: Vec<f32> = Vec::with_capacity(mids.len());
    for (index, point) in mids.iter().enumerate() {
        let mut best = f32::INFINITY;
        for (other, candidate) in mids.iter().enumerate() {
            if other == index {
                continue;
            }
            best = best.min(point.distance(*candidate));
        }
        if best.is_finite() {
            nearest.push(best);
        }
    }
    if nearest.is_empty() {
        return 1e-4;
    }
    nearest.sort_by(|a, b| a.total_cmp(b));
    (nearest[nearest.len() / 2] * 0.5).max(1e-5)
}

fn point_segment_distance(point: Vec3, head: Vec3, tail: Vec3) -> f32 {
    let segment = tail - head;
    let length_squared = segment.length_squared();
    if length_squared <= 1e-12 {
        return point.distance(head);
    }
    let t = ((point - head).dot(segment) / length_squared).clamp(0.0, 1.0);
    (head + segment * t).distance(point)
}

fn build_adjacency(triangles: &[[u32; 3]], vertex_count: usize) -> Vec<Vec<u32>> {
    let mut adjacency = vec![Vec::new(); vertex_count];
    for [a, b, c] in triangles {
        for (u, v) in [(*a, *b), (*b, *c), (*c, *a)] {
            let (u, v) = (u as usize, v as usize);
            if u >= vertex_count || v >= vertex_count {
                continue;
            }
            if !adjacency[u].contains(&(v as u32)) {
                adjacency[u].push(v as u32);
            }
            if !adjacency[v].contains(&(u as u32)) {
                adjacency[v].push(u as u32);
            }
        }
    }
    adjacency
}

/// 合并同骨影响、降序、截断到 4 个并归一化。
fn pack(merged: Vec<(usize, f32)>) -> [Influence; 4] {
    let mut combined: Vec<(usize, f32)> = Vec::with_capacity(merged.len());
    for (bone, weight) in merged {
        if !(weight > 0.0) || !weight.is_finite() {
            continue;
        }
        match combined.iter_mut().find(|entry| entry.0 == bone) {
            Some(entry) => entry.1 += weight,
            None => combined.push((bone, weight)),
        }
    }
    let mut out = [Influence { bone: 0, weight: 0.0 }; 4];
    if combined.is_empty() {
        return out;
    }
    combined.sort_by(|a, b| b.1.total_cmp(&a.1));
    combined.truncate(KEEP);
    let sum: f32 = combined.iter().map(|entry| entry.1).sum();
    if !(sum > 0.0) {
        return out;
    }
    for (slot, (bone, weight)) in combined.iter().enumerate() {
        out[slot] = Influence { bone: *bone as u16, weight: *weight / sum };
    }
    out
}

/// 求解 90 根 DEF 骨在头壳上的权重。
pub fn solve(inputs: &WeightInputs<'_>) -> Result<FaceItWeights, String> {
    let bones: Vec<_> = inputs.rig.deform_bones();
    if bones.is_empty() {
        return Err("摆骨结果里没有可用的变形骨".to_string());
    }
    let palette: Vec<String> = bones.iter().map(|bone| bone.name.clone()).collect();
    let segments: Vec<(Vec3, Vec3)> = bones
        .iter()
        .map(|bone| (Vec3::from_array(bone.head), Vec3::from_array(bone.tail)))
        .collect();
    let families: Vec<Family> = palette.iter().map(|name| family_of(name)).collect();
    let part_bones: Vec<bool> = palette.iter().map(|name| is_part_bone(name)).collect();
    let root_index = palette
        .iter()
        .position(|name| name == ROOT_BONE)
        .ok_or_else(|| format!("骨网里没有根骨 {ROOT_BONE}"))?;
    // 闸门只看真正驱动头壳的骨：部件骨（牙齿 / 舌头 / 眼球）在头壳上没有任何权重，
    // 拿它们当「面部骨」会把口腔内壁判成「在脸上」。
    let face_indices: Vec<usize> = (0..palette.len())
        .filter(|index| *index != root_index && !part_bones[*index])
        .collect();
    if face_indices.is_empty() {
        return Err("骨网里没有驱动头壳的面部骨".to_string());
    }

    let n = inputs.positions.len();
    if n == 0 {
        return Err("头壳没有顶点".to_string());
    }
    if inputs.triangles.is_empty() {
        return Err("头壳没有三角面".to_string());
    }

    let epsilon = intrinsic_epsilon(&segments);
    let mut lengths: Vec<f32> = segments.iter().map(|(head, tail)| head.distance(*tail)).collect();
    lengths.sort_by(|a, b| a.total_cmp(b));
    let median_length = lengths[lengths.len() / 2];
    let hull = (median_length * HULL_INNER, median_length * HULL_OUTER);

    let mut notes: Vec<String> = Vec::new();

    // ---- 1. 通用求解：反平方距离 + 邻接平滑 --------------------------------
    // 部件骨（牙齿 / 舌头 / 眼球）不参与头壳求解：它们只驱动自己的部件网格。
    let n_bones = palette.len();
    let mut dense = vec![0.0_f32; n * n_bones];
    for (vertex_index, point) in inputs.positions.iter().enumerate() {
        let row = &mut dense[vertex_index * n_bones..(vertex_index + 1) * n_bones];
        for (bone_index, (head, tail)) in segments.iter().enumerate() {
            if part_bones[bone_index] {
                continue;
            }
            let distance = point_segment_distance(*point, *head, *tail);
            row[bone_index] = 1.0 / (distance + epsilon).powi(2);
        }
        let sum: f32 = row.iter().sum();
        if sum > 0.0 && sum.is_finite() {
            for value in row.iter_mut() {
                *value /= sum;
            }
        }
    }
    let adjacency = build_adjacency(inputs.triangles, n);
    let mut next = dense.clone();
    let mut accumulator = vec![0.0_f32; n_bones];
    for _ in 0..SMOOTHING_PASSES {
        for vertex_index in 0..n {
            let neighbors = &adjacency[vertex_index];
            if neighbors.is_empty() {
                continue;
            }
            accumulator.fill(0.0);
            for &neighbor in neighbors {
                let row = &dense[neighbor as usize * n_bones..(neighbor as usize + 1) * n_bones];
                for (slot, value) in row.iter().enumerate() {
                    accumulator[slot] += value;
                }
            }
            let scale = SMOOTHING_LAMBDA / neighbors.len() as f32;
            let row = &mut next[vertex_index * n_bones..(vertex_index + 1) * n_bones];
            for (slot, value) in row.iter_mut().enumerate() {
                *value = (1.0 - SMOOTHING_LAMBDA) * *value + accumulator[slot] * scale;
            }
        }
        std::mem::swap(&mut dense, &mut next);
    }

    // ---- 2. 规则 + 打包 ----------------------------------------------------
    let mut per_vertex = Vec::with_capacity(n);
    let mut hull_static = 0_usize;
    let mut mouth_gated = 0_usize;
    let mut mouth_fallback = 0_usize;
    let mut degenerate = 0_usize;
    for vertex_index in 0..n {
        let point = inputs.positions[vertex_index];
        let solver_row: Vec<f32> = dense[vertex_index * n_bones..(vertex_index + 1) * n_bones].to_vec();

        // 规则 2：口裂分区。上颌片压下颌族、下颌片压上颌族，缝两端之外软过渡。
        let mut gated = solver_row.clone();
        if let Some(sheet) = inputs.mouth_sheet {
            if point.y < inputs.front_limit {
                let welded = inputs
                    .label_index
                    .and_then(|map| map.get(vertex_index).copied())
                    .unwrap_or(vertex_index as u32);
                let label = sheet.label(welded);
                let rule = sheet.jaw_weight(point, label);
                let fade = smoothstep(
                    inputs.front_limit - FRONT_FADE,
                    inputs.front_limit,
                    point.y,
                );
                let lower_scale = fade + (1.0 - fade) * rule;
                let upper_scale = fade + (1.0 - fade) * (1.0 - rule);
                for (bone_index, value) in gated.iter_mut().enumerate() {
                    *value *= match families[bone_index] {
                        Family::Root => 1.0,
                        Family::Lower => lower_scale,
                        Family::Upper => upper_scale,
                    };
                }
                if (rule - 0.5).abs() > 0.01 {
                    mouth_gated += 1;
                }
                // 门控把这一侧全压成 0（例如下巴顶点原本只被上颌族骨吸引）：
                // 退回「只用该侧骨」重算，而不是让它冻在原地。
                let sum: f32 = gated.iter().sum();
                if !(sum > 1e-6) {
                    let wanted = if rule >= 0.5 { Family::Lower } else { Family::Upper };
                    let mut rebuilt: Vec<f32> = vec![0.0; n_bones];
                    for (bone_index, (head, tail)) in segments.iter().enumerate() {
                        if families[bone_index] != wanted || part_bones[bone_index] {
                            continue;
                        }
                        let distance = point_segment_distance(point, *head, *tail);
                        rebuilt[bone_index] = 1.0 / (distance + epsilon).powi(2);
                    }
                    let rebuilt_sum: f32 = rebuilt.iter().sum();
                    if rebuilt_sum > 0.0 {
                        for value in rebuilt.iter_mut() {
                            *value /= rebuilt_sum;
                        }
                        gated = rebuilt;
                        mouth_fallback += 1;
                    }
                }
            }
        }

        // 规则 1：面部外壳闸门。离最近面部骨越远，越往 `DEF-face` 收。
        let mut nearest = f32::INFINITY;
        for &bone_index in &face_indices {
            let (head, tail) = segments[bone_index];
            nearest = nearest.min(point_segment_distance(point, head, tail));
        }
        let hull_weight = smoothstep(hull.0, hull.1, nearest);
        let mut merged: Vec<(usize, f32)> = Vec::with_capacity(n_bones);
        for (bone_index, value) in gated.iter().enumerate() {
            if bone_index == root_index {
                continue;
            }
            merged.push((bone_index, *value * (1.0 - hull_weight)));
        }
        merged.push((root_index, hull_weight));
        if hull_weight >= 1.0 {
            hull_static += 1;
        }

        let packed = pack(merged);
        if packed[0].weight <= 0.0 {
            degenerate += 1;
            per_vertex.push([Influence { bone: root_index as u16, weight: 1.0 }; 4]);
        } else {
            per_vertex.push(packed);
        }
    }

    if degenerate > 0 {
        notes.push(format!("{degenerate} 个顶点权重退化，已整体归 {ROOT_BONE}"));
    }
    if mouth_fallback > 0 {
        notes.push(format!(
            "{mouth_fallback} 个顶点被口裂门控清空，已按该侧骨族重算"
        ));
    }
    notes.push(format!(
        "口裂门控生效 {mouth_gated} 个顶点；外壳闸门整体归 {ROOT_BONE} {hull_static} 个顶点"
    ));

    Ok(FaceItWeights {
        solver: "faceit-def inverse-square (intrinsic epsilon) + hull gate + mouth-seam families"
            .to_string(),
        palette,
        per_vertex,
        epsilon,
        hull,
        notes,
    })
}

/// 眉周泄漏复核用：离眉骨超过 `radius` 的顶点里，有多少还带着眉骨权重。
fn brow_leak(weights: &FaceItWeights, positions: &[Vec3], segments: &[(Vec3, Vec3)], radius: f32) -> (usize, usize) {
    let brow: Vec<usize> = weights
        .palette
        .iter()
        .enumerate()
        .filter(|(_, name)| name.starts_with("DEF-brow"))
        .map(|(index, _)| index)
        .collect();
    let (mut far, mut leaking) = (0_usize, 0_usize);
    for (vertex_index, point) in positions.iter().enumerate() {
        let near = brow
            .iter()
            .map(|index| point_segment_distance(*point, segments[*index].0, segments[*index].1))
            .fold(f32::INFINITY, f32::min);
        if near <= radius {
            continue;
        }
        far += 1;
        let carries = weights.per_vertex[vertex_index]
            .iter()
            .any(|influence| influence.weight > 1e-3 && brow.contains(&(influence.bone as usize)));
        if carries {
            leaking += 1;
        }
    }
    (far, leaking)
}

/// 权重报表（控制台 + 产物复核用）。
pub fn format_report(weights: &FaceItWeights, positions: &[Vec3], rig: &PlacedRig) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "=== FaceIt DEF 骨权重 — {} 顶点 / {} 骨 ===\n",
        weights.per_vertex.len(),
        weights.palette.len()
    ));
    out.push_str(&format!("solver: {}\n", weights.solver));
    out.push_str(&format!(
        "epsilon={:.5}（骨网内生尺度）  hull gate: inner={:.4} outer={:.4}\n",
        weights.epsilon, weights.hull.0, weights.hull.1
    ));

    // 结构检查。
    let mut bad_sum = 0_usize;
    let mut bad_order = 0_usize;
    let mut over_keep = 0_usize;
    for influences in &weights.per_vertex {
        let live: Vec<&Influence> = influences.iter().filter(|i| i.weight > 1e-6).collect();
        if live.len() > KEEP {
            over_keep += 1;
        }
        let sum: f32 = influences.iter().map(|i| i.weight).sum();
        if (sum - 1.0).abs() > 1e-4 {
            bad_sum += 1;
        }
        if influences.windows(2).any(|pair| pair[0].weight < pair[1].weight) {
            bad_order += 1;
        }
    }
    out.push_str(&format!(
        "[{}] 归一化（和=1）— {bad_sum} 个顶点越界\n",
        if bad_sum == 0 { "pass" } else { "FAIL" }
    ));
    out.push_str(&format!(
        "[{}] 降序 & ≤{KEEP} 个影响 — 乱序 {bad_order} / 超限 {over_keep}\n",
        if bad_order == 0 && over_keep == 0 { "pass" } else { "FAIL" }
    ));

    // 主导骨分布。
    let mut dominant: HashMap<usize, usize> = HashMap::new();
    for influences in &weights.per_vertex {
        if influences[0].weight > 1e-6 {
            *dominant.entry(influences[0].bone as usize).or_default() += 1;
        }
    }
    let mut ranked: Vec<(String, usize)> = dominant
        .into_iter()
        .map(|(index, count)| (weights.palette[index].clone(), count))
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let root_index = weights.bone_index(ROOT_BONE).unwrap_or(0);
    let root_dominant = ranked
        .iter()
        .find(|(name, _)| name == ROOT_BONE)
        .map(|(_, count)| *count)
        .unwrap_or(0);
    out.push_str(&format!(
        "{ROOT_BONE} 主导 {} 顶点（{:.1}%），其余 {} 根骨有主导顶点\n",
        root_dominant,
        root_dominant as f32 * 100.0 / weights.per_vertex.len().max(1) as f32,
        ranked.len().saturating_sub(usize::from(root_dominant > 0))
    ));
    out.push_str("主导骨分布（前 12）:\n");
    for (name, count) in ranked.iter().take(12) {
        out.push_str(&format!(
            "    {:<22} {:>6} ({:.1}%)\n",
            name,
            count,
            *count as f32 * 100.0 / weights.per_vertex.len().max(1) as f32
        ));
    }

    // `DEF-face` 主导顶点的空间分布：闸门是「按距离收」，但收得对不对要看它收的是
    // 不是后脑勺 / 脖子 / 耳后这些本来就该静态的区域。
    let root_points: Vec<Vec3> = weights
        .per_vertex
        .iter()
        .enumerate()
        .filter(|(_, influences)| influences[0].bone as usize == root_index && influences[0].weight > 1e-6)
        .map(|(index, _)| positions[index])
        .collect();
    if !root_points.is_empty() {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for point in &root_points {
            min = min.min(*point);
            max = max.max(*point);
        }
        let mut ys: Vec<f32> = root_points.iter().map(|point| point.y).collect();
        ys.sort_by(|a, b| a.total_cmp(b));
        let median_y = ys[ys.len() / 2];
        out.push_str(&format!(
            "{ROOT_BONE} 主导顶点分布：bbox x[{:.3},{:.3}] y[{:.3},{:.3}] z[{:.3},{:.3}]，深度中位 y={:.3}\n",
            min.x, max.x, min.y, max.y, min.z, max.z, median_y
        ));
    }

    // 闸门对照：面部骨网包围盒（外扩 inner）**之内**的顶点本该跟着面部骨动，
    // **之外**的本该静态。两边各自的 root 主导比例能看出闸门有没有误伤脸。
    let report_segments: Vec<(Vec3, Vec3)> = rig
        .deform_bones()
        .iter()
        .map(|bone| (Vec3::from_array(bone.head), Vec3::from_array(bone.tail)))
        .collect();
    let report_face: Vec<usize> = (0..weights.palette.len())
        .filter(|index| *index != root_index && !is_part_bone(&weights.palette[*index]))
        .collect();
    if !report_segments.is_empty() && !report_face.is_empty() {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for &bone_index in &report_face {
            let (head, tail) = report_segments[bone_index];
            min = min.min(head).min(tail);
            max = max.max(head).max(tail);
        }
        let pad = weights.hull.0;
        let (min, max) = (min - Vec3::splat(pad), max + Vec3::splat(pad));
        let (mut inside, mut inside_root) = (0_usize, 0_usize);
        let (mut outside, mut outside_root) = (0_usize, 0_usize);
        for (index, point) in positions.iter().enumerate() {
            let in_box = point.cmpge(min).all() && point.cmple(max).all();
            let is_root = weights.per_vertex[index][0].bone as usize == root_index
                && weights.per_vertex[index][0].weight > 0.5;
            if in_box {
                inside += 1;
                if is_root {
                    inside_root += 1;
                }
            } else {
                outside += 1;
                if is_root {
                    outside_root += 1;
                }
            }
        }
        out.push_str(&format!(
            "闸门对照：面部骨包围盒内 {inside} 顶点，root 主导 {inside_root}（{:.1}%）；盒外 {outside} 顶点，root 主导 {outside_root}（{:.1}%）\n",
            inside_root as f32 * 100.0 / inside.max(1) as f32,
            outside_root as f32 * 100.0 / outside.max(1) as f32,
        ));
    }

    // 眉周泄漏复核（规则 3 不实现带，靠统计说话）。
    let segments: Vec<(Vec3, Vec3)> = rig
        .deform_bones()
        .iter()
        .map(|bone| (Vec3::from_array(bone.head), Vec3::from_array(bone.tail)))
        .collect();
    if !segments.is_empty() {
        let (far, leaking) = brow_leak(weights, positions, &segments, weights.hull.0);
        out.push_str(&format!(
            "眉骨泄漏复核：离眉骨 >{:.3} 的 {far} 个顶点里，{leaking} 个仍带眉骨权重\n",
            weights.hull.0
        ));
    }

    for note in &weights.notes {
        out.push_str(&format!("note: {note}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::rig_fit::{PlacedBone, PlacedRig, Similarity};

    fn bone(name: &str, head: [f32; 3], tail: [f32; 3]) -> PlacedBone {
        PlacedBone {
            name: name.to_string(),
            parent: None,
            deform: true,
            head,
            tail,
            head_source: "test".to_string(),
            tail_source: "test".to_string(),
            removed: false,
        }
    }

    fn rig(bones: Vec<PlacedBone>) -> PlacedRig {
        PlacedRig {
            bones,
            similarity: Similarity {
                scale: 1.0,
                in_plane_rotation_deg: 0.0,
                translation: [0.0; 3],
                rms: 0.0,
                pairs: 0,
            },
            warnings: Vec::new(),
            rejected_landmarks: Vec::new(),
            fit_residuals: Vec::new(),
        }
    }

    /// 一张平面网格（x/z 平面，y = 0），用来当头壳。
    fn grid(nx: usize, nz: usize, step: f32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut positions = Vec::new();
        for iz in 0..nz {
            for ix in 0..nx {
                positions.push(Vec3::new(ix as f32 * step, 0.0, iz as f32 * step));
            }
        }
        let mut triangles = Vec::new();
        for iz in 0..nz - 1 {
            for ix in 0..nx - 1 {
                let a = (iz * nx + ix) as u32;
                let b = a + 1;
                let c = a + nx as u32;
                let d = c + 1;
                triangles.push([a, b, d]);
                triangles.push([a, d, c]);
            }
        }
        (positions, triangles)
    }

    #[test]
    fn family_split_matches_faceit_naming() {
        assert_eq!(family_of(ROOT_BONE), Family::Root);
        for name in ["DEF-jaw", "DEF-jaw.L.001", "DEF-chin.001", "DEF-lip.B.L", "DEF-teeth.B", "DEF-tongue.002"] {
            assert_eq!(family_of(name), Family::Lower, "{name}");
        }
        for name in ["DEF-lip.T.L", "DEF-nose.001", "DEF-brow.T.L", "DEF-lid.B.L", "DEF_eye.L", "DEF-teeth.T", "DEF_forhead_01.L", "DEF-cheek.B.L"] {
            assert_eq!(family_of(name), Family::Upper, "{name}");
        }
    }

    #[test]
    fn intrinsic_epsilon_follows_bone_spacing_not_height() {
        // 两根相距 0.2 的骨：内生 epsilon 应是 0.1 量级，与任何全身高度无关。
        let segments = vec![
            (Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 0.1)),
            (Vec3::new(0.2, 0.0, 0.0), Vec3::new(0.2, 0.0, 0.1)),
        ];
        let epsilon = intrinsic_epsilon(&segments);
        assert!((epsilon - 0.1).abs() < 1e-4, "epsilon {epsilon}");
        // 把骨网整体放大 10 倍，epsilon 必须跟着放大 10 倍。
        let scaled: Vec<(Vec3, Vec3)> =
            segments.iter().map(|(h, t)| (*h * 10.0, *t * 10.0)).collect();
        let scaled_epsilon = intrinsic_epsilon(&scaled);
        assert!((scaled_epsilon / epsilon - 10.0).abs() < 1e-3, "{scaled_epsilon} vs {epsilon}");
    }

    #[test]
    fn weights_are_normalized_sorted_and_bounded() {
        let (positions, triangles) = grid(8, 8, 0.05);
        let rig = rig(vec![
            bone(ROOT_BONE, [0.1, -0.3, 0.1], [0.1, -0.3, 0.3]),
            bone("DEF-nose", [0.15, 0.0, 0.15], [0.15, 0.0, 0.2]),
            bone("DEF-brow.T.L", [0.3, 0.0, 0.3], [0.3, 0.0, 0.35]),
            bone("DEF-jaw", [0.1, 0.0, 0.0], [0.1, 0.0, 0.05]),
        ]);
        let inputs = WeightInputs {
            rig: &rig,
            positions: &positions,
            triangles: &triangles,
            mouth_sheet: None,
            label_index: None,
            front_limit: 0.0,
        };
        let weights = solve(&inputs).unwrap();
        assert_eq!(weights.per_vertex.len(), positions.len());
        for influences in &weights.per_vertex {
            let sum: f32 = influences.iter().map(|i| i.weight).sum();
            assert!((sum - 1.0).abs() < 1e-4, "sum {sum}");
            assert!(influences.windows(2).all(|pair| pair[0].weight >= pair[1].weight));
            assert!(influences.iter().all(|i| i.weight >= 0.0 && i.weight.is_finite()));
        }
    }

    /// 离所有面部骨都很远的顶点必须整体归 `DEF-face`（它在姿势表里从不动）。
    #[test]
    fn far_vertices_collapse_to_root() {
        let (mut positions, triangles) = grid(6, 6, 0.05);
        // 骨网挤在原点附近，再放一个远点。
        positions.push(Vec3::new(5.0, 5.0, 5.0));
        let mut triangles = triangles;
        triangles.push([0, 1, 2]);
        let rig = rig(vec![
            bone(ROOT_BONE, [0.1, -0.3, 0.1], [0.1, -0.3, 0.3]),
            bone("DEF-nose", [0.1, 0.0, 0.1], [0.1, 0.0, 0.15]),
        ]);
        let inputs = WeightInputs {
            rig: &rig,
            positions: &positions,
            triangles: &triangles,
            mouth_sheet: None,
            label_index: None,
            front_limit: 0.0,
        };
        let weights = solve(&inputs).unwrap();
        let root = weights.bone_index(ROOT_BONE).unwrap() as u16;
        let far = weights.per_vertex.last().unwrap();
        assert_eq!(far[0].bone, root);
        assert!((far[0].weight - 1.0).abs() < 1e-6, "far vertex {:?}", far[0]);
        // 近处的顶点不该被闸门整体吞掉。
        let near = &weights.per_vertex[0];
        assert!(near[0].bone != root || near[0].weight < 0.99, "near vertex {:?}", near[0]);
    }

    /// 骨段长度中位数决定闸门半径：骨网越小，闸门越紧。
    #[test]
    fn hull_radius_scales_with_bone_length() {
        let (positions, triangles) = grid(5, 5, 0.02);
        let make = |scale: f32| {
            rig(vec![
                bone(ROOT_BONE, [0.0, -0.3 * scale, 0.0], [0.0, -0.3 * scale, 0.1 * scale]),
                bone("DEF-nose", [0.0, 0.0, 0.0], [0.0, 0.0, 0.1 * scale]),
            ])
        };
        let small = make(1.0);
        let large = make(4.0);
        let inputs_small = WeightInputs {
            rig: &small,
            positions: &positions,
            triangles: &triangles,
            mouth_sheet: None,
            label_index: None,
            front_limit: 0.0,
        };
        let inputs_large = WeightInputs {
            rig: &large,
            positions: &positions,
            triangles: &triangles,
            mouth_sheet: None,
            label_index: None,
            front_limit: 0.0,
        };
        let w_small = solve(&inputs_small).unwrap();
        let w_large = solve(&inputs_large).unwrap();
        assert!(w_large.hull.0 > w_small.hull.0, "{:?} vs {:?}", w_large.hull, w_small.hull);
    }

    /// 缺根骨必须报错，而不是悄悄把顶点冻住。
    #[test]
    fn missing_root_bone_is_an_error() {
        let (positions, triangles) = grid(4, 4, 0.05);
        let rig = rig(vec![bone("DEF-nose", [0.0, 0.0, 0.0], [0.0, 0.0, 0.1])]);
        let inputs = WeightInputs {
            rig: &rig,
            positions: &positions,
            triangles: &triangles,
            mouth_sheet: None,
            label_index: None,
            front_limit: 0.0,
        };
        assert!(solve(&inputs).is_err());
    }

    /// 部件骨（牙齿 / 舌头 / 眼球）在头壳上权重必须恒为 0。
    ///
    /// 回归依据：首版没有这条规则，实测 2690 个头壳顶点带这些骨的权重、1080 个被
    /// 它们主导——腭侧内壁和口腔底会跟着牙齿一起动。
    #[test]
    fn part_bones_never_drive_the_shell() {
        for name in ["DEF-teeth.T", "DEF-teeth.B", "DEF-tongue", "DEF-tongue.002", "DEF_eye.L", "DEF_eye.R"] {
            assert!(is_part_bone(name), "{name} 应是部件骨");
        }
        // 眼睑骨必须在头壳上生效（眨眼形主力），不能被误判成部件骨。
        for name in ["DEF-lid.T.L", "DEF-lid.B.R.003"] {
            assert!(!is_part_bone(name), "{name} 不该是部件骨");
        }

        let (positions, triangles) = grid(6, 6, 0.05);
        // 牙齿骨就摆在网格正中间，离每个顶点都比面部骨近。
        let rig = rig(vec![
            bone(ROOT_BONE, [0.1, -0.3, 0.1], [0.1, -0.3, 0.3]),
            bone("DEF-teeth.T", [0.1, 0.0, 0.1], [0.15, 0.0, 0.15]),
            bone("DEF-tongue", [0.1, 0.0, 0.1], [0.12, 0.0, 0.12]),
            bone("DEF-nose", [0.3, 0.0, 0.3], [0.3, 0.0, 0.35]),
        ]);
        let inputs = WeightInputs {
            rig: &rig,
            positions: &positions,
            triangles: &triangles,
            mouth_sheet: None,
            label_index: None,
            front_limit: 0.0,
        };
        let weights = solve(&inputs).unwrap();
        let part_indices: Vec<u16> = weights
            .palette
            .iter()
            .enumerate()
            .filter(|(_, name)| is_part_bone(name))
            .map(|(index, _)| index as u16)
            .collect();
        assert_eq!(part_indices.len(), 2);
        for influences in &weights.per_vertex {
            for influence in influences.iter().filter(|i| i.weight > 0.0) {
                assert!(
                    !part_indices.contains(&influence.bone),
                    "头壳顶点不该带部件骨 {} 的权重",
                    weights.palette[influence.bone as usize]
                );
            }
        }
    }
}
