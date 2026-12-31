//! 3.6 运行时视口骨架：ARP 变形骨 + 非身体部件引用的旧 SHA 骨闭包。
//!
//! 视口、姿态控制器与权重刷都读 `LoadedCharacter::skeleton`：
//! - ARP 变形骨在前（按父先子后拓扑排序，`root.x` 恒为根、下标 0；axes 用
//!   导出契约的 Blender 朝向矩阵，不加 GLB 的 Y-up 基变换）；
//! - 非身体部件（面部/眼/牙/舌/发/衣等）仍由旧 SHA 骨刚性绑定，按旧下标升序
//!   追加在 ARP 骨之后，`deform = false`（权重刷只允许刷 ARP 变形骨），旧
//!   `head` 的父级改挂 ARP `head.x`（停止收集其旧躯干祖先）；
//! - GPU 顶点槽与 `SkinWeights` 调色板同步重映射到合并骨架，`--check` /
//!   `--check-binding` 与视口共用同一份运行时骨架。

use super::body_export::BodyExport;
use super::body_source::{BodyPreparation, bind_body};
use crate::config::RUNTIME_JOINT_CAPACITY;
use crate::face::PartKind;
use crate::face_bones::glb_point_to_sha;
use crate::loader::LoadedCharacter;
use crate::rig::pose::{PoseState, RigBind, compute_joint_matrices, cpu_skin, palette_to_bone_indices};
use crate::rig::skeleton::{DraftSkeleton, SkeletonBone};
use crate::rig::skinning::{Influence, SkinWeights};
use crate::report::{ArtifactReportSink, ReportSink};
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec3};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

mod full_rows;

/// 运行时骨架摘要（检查器/日志/文档复现用）。
#[derive(Clone, Debug)]
pub struct RuntimeSummary {
    pub foot_rolls: [Option<crate::pose::ArpFootRoll>; 2],
    pub preparation: BodyPreparation,
    pub arp_bones: usize,
    pub legacy_bones: usize,
    pub legacy_names: Vec<String>,
    pub body_vertices: usize,
    pub bone_count: usize,
    /// ARP 变形骨在合并骨架中的拓扑下标（按新顺序排列的骨名）。
    pub bone_names: Vec<String>,
    pub head_bone: usize,
    /// The plan that produced the current weights, including any restored plan.
    pub applied_plan: Option<super::attachments::Plan>,
    pub attachment_error: Option<String>,
}

/// 运行时检查结果（`--check` / `--check-binding` 共用）。
pub struct RuntimeCheckOutcome {
    pub summary: RuntimeSummary,
    pub pending_passed: bool,
    pub weights_passed: bool,
    pub head_pose_passed: bool,
    pub report: String,
    pub passed: bool,
}

/// 合并骨架的 ARP 骨拓扑排序：返回「新下标 → 导出下标」与原下标 → 新下标。
///
/// `DeformRig::from_edit` 保持骨架创建顺序（`foot.l` 可能在 `leg_stretch.l` 之前），
/// 而 `compute_joint_matrices` 与 GPU 姿态上传都假设父先于子，所以运行时必须重排。
fn topo_order(export: &BodyExport) -> Result<(Vec<usize>, Vec<usize>)> {
    let n = export.bones.len();
    let mut order = Vec::with_capacity(n);
    let mut remap = vec![usize::MAX; n];
    let mut placed = vec![false; n];
    while order.len() < n {
        let mut progressed = false;
        for (old, bone) in export.bones.iter().enumerate() {
            if placed[old] {
                continue;
            }
            let ready = match bone.parent {
                None => true,
                Some(parent) => placed[parent],
            };
            if !ready {
                continue;
            }
            let new = order.len();
            remap[old] = new;
            order.push(old);
            placed[old] = true;
            progressed = true;
            break;
        }
        ensure!(progressed, "ARP 变形骨父级存在回环，无法拓扑排序");
    }
    ensure!(
        export.bones[order[0]].parent.is_none(),
        "ARP 根骨必须无父级"
    );
    Ok((order, remap))
}

/// 把 ARP 变形骨架 + 旧骨闭包挂到已加载角色上，替换骨架、GPU 顶点槽与权重。
pub fn attach_runtime_rig(input: &Path, character: &mut LoadedCharacter) -> Result<RuntimeSummary> {
    attach_with_plan(input, character, None)
}

/// 允许视口先在独立副本验证草稿，失败时不读回旧方案冒充成功。
pub fn attach_with_plan(
    input: &Path,
    character: &mut LoadedCharacter,
    plan: Option<&super::attachments::Plan>,
) -> Result<RuntimeSummary> {
    attach(input, character, plan, false)
}

/// 手动重算绕过求解缓存，仍按已确认的挂件方案和分区生成绑定。
pub fn recalculate(input: &Path, character: &mut LoadedCharacter) -> Result<RuntimeSummary> {
    attach(input, character, None, true)
}

fn attach(
    input: &Path,
    character: &mut LoadedCharacter,
    plan: Option<&super::attachments::Plan>,
    force: bool,
) -> Result<RuntimeSummary> {
    let bound = match plan {
        Some(plan) => super::body_source::bind_selected(input, character, Some(plan), false)?,
        None if force => super::attachments::resolve(input, character, true)?,
        None => bind_body(input, character)?,
    };
    let export = bound.export;
    let preparation = bound.preparation;
    ensure!(!export.bones.is_empty(), "ARP 变形骨为空，无法建立运行时骨架");
    let arp_count = export.bones.len();
    ensure!(bound.rest_axes.len() == arp_count && preparation.bones.iter()
        .eq(export.bones.iter().map(|bone| &bone.name)), "ARP 静止轴与绑定骨顺序不一致");
    let old_skeleton = character.skeleton.as_ref().clone();

    // ARP 变形骨拓扑重排，保证 `parent < index`。
    let (order, remap) = topo_order(&export)?;
    let arp_root = order
        .iter()
        .position(|&old| export.bones[old].name == "root.x")
        .or_else(|| order.iter().position(|&old| export.bones[old].parent.is_none()))
        .context("ARP 骨架没有根骨")?;
    ensure!(arp_root == 0, "ARP 根骨必须是拓扑序第一根（root.x）");
    let arp_names: Vec<String> = order
        .iter()
        .map(|&old| export.bones[old].name.clone())
        .collect();
    for (i, name) in arp_names.iter().enumerate() {
        ensure!(!arp_names[..i].contains(name), "ARP 骨名重复：{name}");
    }
    let arp_head = arp_names.iter().position(|name| name == "head.x");

    // 非身体部件引用的旧骨闭包（与 export::skin 同口径，旧 head 处停止向上）。
    let old_names: Vec<String> = old_skeleton.bones.iter().map(|b| b.name.clone()).collect();
    let old_index: HashMap<&str, usize> = old_names
        .iter()
        .enumerate()
        .map(|(index, name)| (name.as_str(), index))
        .collect();
    let old_parents: Vec<Option<usize>> = old_skeleton
        .bones
        .iter()
        .map(|bone| bone.parent.as_deref().and_then(|name| old_index.get(name).copied()))
        .collect();
    let old_head = old_names.iter().position(|name| name == "head");
    let mut used = BTreeSet::new();
    let mut stack = Vec::new();
    for part in character.parts.iter().filter(|p| !p.is_body && p.index_count > 0) {
        let end = part.vertex_start + part.vertex_count;
        ensure!(end <= character.vertices.len(), "部件 {} 顶点范围越界", part.node);
        for vertex in &character.vertices[part.vertex_start..end] {
            for (slot, &joint) in vertex.joints.iter().enumerate() {
                if vertex.weights[slot] == 0.0 {
                    continue;
                }
                let old = joint as usize;
                ensure!(old < old_names.len(), "部件 {} 引用越界关节 {old}", part.node);
                if used.insert(old) {
                    stack.push(old);
                }
            }
        }
    }
    while let Some(old) = stack.pop() {
        if Some(old) == old_head {
            continue;
        }
        if let Some(parent) = old_parents[old] {
            if used.insert(parent) {
                stack.push(parent);
            }
        }
    }
    let legacy_count = used.len();
    let total = arp_count + legacy_count;
    ensure!(
        total <= RUNTIME_JOINT_CAPACITY,
        "运行时骨架共 {total} 根骨，超过容量 {RUNTIME_JOINT_CAPACITY}"
    );

    // 旧骨下标 → 合并骨架下标。
    let mut behind: Vec<Option<usize>> = vec![None; old_names.len()];
    let mut legacy_names = Vec::with_capacity(legacy_count);
    for (position, &old) in used.iter().enumerate() {
        behind[old] = Some(arp_count + position);
        legacy_names.push(old_names[old].clone());
    }

    // ARP 骨（拓扑序）。
    let mut merged: Vec<SkeletonBone> = Vec::with_capacity(total);
    for &old in &order {
        let bone = &export.bones[old];
        let parent = bone.parent.map(|p| {
            export.bones[p].name.clone()
        });
        merged.push(SkeletonBone {
            name: bone.name.clone(),
            parent,
            head: bone.head,
            tail: bone.tail,
            deform: true,
            axes: bound.rest_axes[old],
        });
    }
    // 旧骨闭包（旧下标升序天然父先于子；旧 head 挂 ARP head.x）。
    for &old in &used {
        let bone = &old_skeleton.bones[old];
        ensure!(
            !arp_names.contains(&bone.name),
            "ARP 与旧骨架骨名冲突：{}",
            bone.name
        );
        let parent = if Some(old) == old_head {
            let index = arp_head.context("ARP 骨架缺少 head.x，无法挂接头部")?;
            Some(arp_names[index].clone())
        } else {
            old_parents[old]
                .filter(|parent| behind[*parent].is_some())
                .map(|parent| old_names[parent].clone())
        };
        merged.push(SkeletonBone {
            name: bone.name.clone(),
            parent,
            head: bone.head,
            tail: bone.tail,
            // 旧骨只作非身体部件的刚性关节，权重刷只允许 ARP 变形骨。
            deform: false,
            axes: bone.axes,
        });
    }
    // 校验父先于子。
    let merged_index: HashMap<&str, usize> = merged
        .iter()
        .enumerate()
        .map(|(index, bone)| (bone.name.as_str(), index))
        .collect();
    for (index, bone) in merged.iter().enumerate() {
        if let Some(parent) = bone.parent.as_deref() {
            let parent_index = *merged_index
                .get(parent)
                .with_context(|| format!("运行时骨骼 {} 的父级 {parent} 不存在", bone.name))?;
            ensure!(
                parent_index < index,
                "运行时骨骼顺序非拓扑：{} 的父级 {parent} 在后方",
                bone.name
            );
        }
    }

    // 重映射主体 GPU 顶点槽（body 顶点顺序与 export.joints 对齐）。
    let mut body_ranges = Vec::new();
    let mut body_base = 0usize;
    let mut body_vertices = 0usize;
    for part in character.parts.iter().filter(|part| part.is_body) {
        let end = part.vertex_start + part.vertex_count;
        ensure!(end <= character.vertices.len(), "主体部件 {} 顶点范围越界", part.node);
        ensure!(
            body_base + part.vertex_count <= export.joints.len(),
            "主体顶点数超过 ARP 蒙皮行数（{} + {} > {}）",
            body_base,
            part.vertex_count,
            export.joints.len()
        );
        for offset in 0..part.vertex_count {
            let row = body_base + offset;
            let vertex = &mut character.vertices[part.vertex_start + offset];
            for slot in 0..4 {
                let old_bone = export.joints[row][slot] as usize;
                ensure!(old_bone < arp_count, "ARP 蒙皮关节越界 {old_bone}");
                vertex.joints[slot] = remap[old_bone] as u32;
                vertex.weights[slot] = export.weights[row][slot];
            }
        }
        body_ranges.push((u32::try_from(part.vertex_start)?, part.vertex_count, body_base));
        body_base += part.vertex_count;
        body_vertices += part.vertex_count;
    }
    ensure!(
        body_base == export.joints.len(),
        "主体顶点数 {body_base} 与 ARP 蒙皮行数 {} 不符",
        export.joints.len()
    );

    // Only the loader's all-root placeholder may be replaced by an explicit
    // source head binding. Existing facial chains and confirmed plans win.
    let root_only = |v: &crate::loader::Vertex| v.joints[0] == 0 && v.weights == [1., 0., 0., 0.];
    let head_sources = if arp_head.is_some() && character.parts.iter().any(|p| {
        !p.is_body && character.vertices.get(p.vertex_start).is_some_and(root_only)
    }) {
        gltf::Gltf::open(input).map(|file| crate::loader::rigid_head_sources(&file, &character.parts))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    // 重映射非身体部件顶点槽（零权重槽填根骨，避免越界索引）。
    for part in character.parts.iter().filter(|part| !part.is_body) {
        let end = part.vertex_start + part.vertex_count;
        ensure!(end <= character.vertices.len(), "部件 {} 顶点范围越界", part.node);
        let vertices = &mut character.vertices[part.vertex_start..end];
        if let Some(head) = arp_head.filter(|_| head_sources.contains(&part.vertex_start)) {
            if vertices.iter().all(root_only) {
                for vertex in vertices {
                    vertex.joints = [head as u32, 0, 0, 0];
                }
                continue;
            }
        }
        for vertex in vertices {
            for slot in 0..4 {
                if vertex.weights[slot] == 0.0 {
                    vertex.joints[slot] = 0;
                    continue;
                }
                let old = vertex.joints[slot] as usize;
                let new = behind.get(old).copied().flatten();
                let new = match new {
                    Some(new) => new,
                    None => {
                        ensure!(
                            part.index_count == 0,
                            "部件 {} 引用未纳入旧骨闭包的关节下标 {old}",
                            part.node
                        );
                        0
                    }
                };
                vertex.joints[slot] = new as u32;
            }
        }
    }

    // 生成运行时 SkinWeights：palette = 拓扑序 ARP 变形骨，per_vertex 与主体对齐。
    for (start, ids, weights) in bound.accessories {
        for (v, (j, w)) in character.vertices[start..].iter_mut().zip(ids.into_iter().zip(weights)) {
            v.joints = j.map(|i| remap[i as usize] as u32);
            v.weights = w;
        }
    }
    let palette: Vec<String> = arp_names.clone();
    let per_vertex: Vec<[Influence; 4]> = export
        .joints
        .iter()
        .zip(&export.weights)
        .map(|(joints, weights)| {
            std::array::from_fn(|slot| {
                let weight = weights[slot];
                if weight > 0.0 {
                    let old_bone = joints[slot] as usize;
                    Influence {
                        bone: remap[old_bone] as u16,
                        weight,
                    }
                } else {
                    Influence { bone: 0, weight: 0.0 }
                }
            })
        })
        .collect();
    let weights = Arc::new(SkinWeights {
        solver: "ARP PSEUDO_VOXELS".into(),
        palette,
        per_vertex,
        jaw_region: None,
    });

    let head_bone = arp_head.context("ARP 骨架缺少 head.x")?;
    let bone_names = merged.iter().map(|bone| bone.name.clone()).collect();
    character.skeleton = Arc::new(DraftSkeleton {
        status: old_skeleton.status.clone(),
        bones: merged,
        character_height: old_skeleton.character_height,
    });
    character.full_skin = bound.full_skin;
    for row in character.full_skin.values_mut() {
        for (joint, _) in row { *joint = remap[*joint]; }
    }
    character.weights = weights;
    crate::loader::painted::apply(
        input,
        &character.body_mesh,
        &character.skeleton,
        &body_ranges,
        &mut character.vertices,
        &mut character.weights,
        Some(&mut character.full_skin),
    )?;

    Ok(RuntimeSummary {
        foot_rolls: bound.foot_rolls,
        preparation,
        arp_bones: arp_count,
        legacy_bones: legacy_count,
        legacy_names,
        body_vertices,
        bone_count: total,
        bone_names,
        head_bone,
        applied_plan: bound.applied_plan,
        attachment_error: bound.attachment_error,
    })
}

fn skin_vertex(rest: Vec3, joints: &[u32; 4], weights: &[f32; 4], matrices: &[Mat4]) -> Vec3 {
    let mut accumulated = Vec3::ZERO;
    for slot in 0..4 {
        let weight = weights[slot];
        if weight == 0.0 {
            continue;
        }
        let matrix = matrices
            .get(joints[slot] as usize)
            .copied()
            .unwrap_or(Mat4::IDENTITY);
        accumulated += matrix.transform_point3(rest) * weight;
    }
    accumulated
}

/// 头子树（`head.x` 含自身与全部后代 legacy 骨）。
fn head_subtree(bind: &RigBind, head: usize) -> Vec<bool> {
    let n = bind.bone_count();
    let mut inside = vec![false; n];
    inside[head] = true;
    for index in 0..n {
        let mut parent = bind.parent_index.get(index).copied().flatten();
        while let Some(current) = parent {
            if current == head {
                inside[index] = true;
                break;
            }
            parent = bind.parent_index.get(current).copied().flatten();
        }
    }
    inside
}

#[derive(Default)]
struct PartitionStat {
    vertices: usize,
    non_head_vertices: usize,
    displacement_sum: f32,
    max_displacement: f32,
    max_head_error: f32,
}

impl PartitionStat {
    fn add(&mut self, displacement: f32, head_only: bool, error: f32) {
        self.vertices += 1;
        if !head_only {
            self.non_head_vertices += 1;
        }
        self.displacement_sum += displacement;
        self.max_displacement = self.max_displacement.max(displacement);
        self.max_head_error = self.max_head_error.max(error);
    }

    fn mean_displacement(&self) -> f32 {
        if self.vertices == 0 {
            0.0
        } else {
            self.displacement_sum / self.vertices as f32
        }
    }
}

fn format_partition_row(
    label: &str,
    stat: &PartitionStat,
    required: bool,
    min_mean: f32,
    tolerance: f32,
) -> (String, bool) {
    if stat.vertices == 0 {
        let passed = !required;
        return (
            format!(
                "{label:<18} {:>6}  —         —         —         {}\n",
                stat.vertices,
                if required { "FAIL（无顶点）" } else { "skip（无此部件）" }
            ),
            passed,
        );
    }
    let moved = stat.mean_displacement() >= min_mean;
    let followed_once = stat.non_head_vertices == 0 && stat.max_head_error < tolerance;
    let passed = moved && followed_once;
    (
        format!(
            "{label:<18} {:>6}  {:>9.5} {:>9.5} {:>9.6}  {}",
            stat.vertices,
            stat.mean_displacement(),
            stat.max_displacement,
            stat.max_head_error,
            if passed { "pass" } else { "FAIL" }
        ) + "\n",
        passed,
    )
}

/// 世界/运行时检查入口（`--check` / `--check-binding`）：加载 GLB → 挂 ARP 运行时骨架 →
/// 校验权重槽与 head.x 姿态跟随，返回报告与判定。
pub fn run_runtime_check(model_path: &Path) -> Result<RuntimeCheckOutcome> {
    let mut loaded = crate::loader::load_glb(model_path)?;
    run_runtime_check_loaded(model_path, &mut loaded)
}

/// 对已加载角色执行运行时检查（`--check-binding` 复用同一次加载）。
pub fn run_runtime_check_loaded(
    model_path: &Path,
    loaded: &mut LoadedCharacter,
) -> Result<RuntimeCheckOutcome> {
    let loaded = &mut *loaded;
    let summary = attach_runtime_rig(model_path, loaded)?;
    let bind = RigBind::build(&loaded.skeleton);
    let bone_count = bind.bone_count();
    let mut report = String::new();
    report.push_str("=== 运行时骨架 · ARP 变形骨 + 旧骨闭包 ===\n");
    report.push_str(&format!("模型：{}\n", model_path.display()));
    report.push_str(&format!(
        "ARP 变形骨 {} 根 · 兼容旧骨 {} 根（{}） · 合计 {} / 容量 {}\n",
        summary.arp_bones,
        summary.legacy_bones,
        if summary.legacy_names.is_empty() {
            "无".to_string()
        } else {
            summary.legacy_names.join("、")
        },
        summary.bone_count,
        RUNTIME_JOINT_CAPACITY
    ));
    report.push_str(&format!(
        "主体顶点 {} 个 · head.x 下标 {}\n",
        summary.body_vertices, summary.head_bone
    ));
    report.push_str(&summary.preparation.report());
    let pending = crate::face::check_pending(&loaded.classifications);
    report.push_str(&crate::face::format_pending(&pending, &loaded.classifications));
    report.push_str(&attachment_report(&summary, &loaded.classifications));
    let pending_passed = pending.passed();

    // 权重槽校验（运行时 SkinWeights + GPU 顶点槽）。
    let weights = loaded.weights.as_ref();
    let mesh = loaded.body_mesh.as_ref();
    let mut failures: Vec<String> = Vec::new();
    let mut rows = 0usize;
    let mut sum_delta = 0.0f32;
    let mut non_finite = 0usize;
    let mut negative = 0usize;
    let mut zero_sum = 0usize;
    let mut out_of_range = 0usize;
    let mut max_influences = 0usize;
    if weights.per_vertex.len() != mesh.positions.len() {
        failures.push(format!(
            "权重行数 {} 与主体顶点数 {} 不符",
            weights.per_vertex.len(),
            mesh.positions.len()
        ));
    }
    for row in &weights.per_vertex {
        rows += 1;
        let mut sum = 0.0f32;
        let mut used = 0usize;
        for influence in row {
            if !influence.weight.is_finite() {
                non_finite += 1;
                continue;
            }
            if influence.weight < 0.0 {
                negative += 1;
            }
            if (influence.bone as usize) >= weights.palette.len()
                || (influence.bone as usize) >= bone_count
            {
                out_of_range += 1;
            }
            if influence.weight > 0.0 {
                used += 1;
                sum += influence.weight;
            }
        }
        max_influences = max_influences.max(used);
        if sum <= 0.0 {
            zero_sum += 1;
        }
        sum_delta = sum_delta.max((sum - 1.0).abs());
    }
    let mut vertex_non_finite = 0usize;
    let mut vertex_negative = 0usize;
    let mut vertex_out_of_range = 0usize;
    let mut vertex_zero_sum = 0usize;
    let mut vertex_sum_delta = 0.0f32;
    for vertex in &loaded.vertices {
        let mut sum = 0.0f32;
        for slot in 0..4 {
            let weight = vertex.weights[slot];
            if !weight.is_finite() {
                vertex_non_finite += 1;
                continue;
            }
            if weight < 0.0 {
                vertex_negative += 1;
            }
            if (vertex.joints[slot] as usize) >= bone_count {
                vertex_out_of_range += 1;
            }
            if weight > 0.0 {
                sum += weight;
            }
        }
        if sum <= 0.0 {
            vertex_zero_sum += 1;
        }
        vertex_sum_delta = vertex_sum_delta.max((sum - 1.0).abs());
    }
    if non_finite + vertex_non_finite > 0 {
        failures.push(format!("非有限权重 {} + {}", non_finite, vertex_non_finite));
    }
    if negative + vertex_negative > 0 {
        failures.push(format!("负权重 {} + {}", negative, vertex_negative));
    }
    if out_of_range + vertex_out_of_range > 0 {
        failures.push(format!(
            "越界关节下标 {} + {}",
            out_of_range, vertex_out_of_range
        ));
    }
    if zero_sum + vertex_zero_sum > 0 {
        failures.push(format!("零和权重行 {} + {}", zero_sum, vertex_zero_sum));
    }
    let tolerance = 1e-4;
    if sum_delta >= tolerance || vertex_sum_delta >= 1e-3 {
        failures.push(format!(
            "权重和偏离 1：主体 {sum_delta:.8} · 顶点槽 {vertex_sum_delta:.8}"
        ));
    }
    let extended = full_rows::check(loaded, summary.arp_bones);
    if let Err(error) = &extended {
        failures.push(format!("扩展权重校验失败：{error:#}"));
    }
    let weights_passed = failures.is_empty();
    report.push_str("=== 运行时权重槽校验 ===\n");
    if let Ok(stats) = extended {
        report.push_str(&format!(
            "扩展权重行：主体 {} · 挂件 {} · 保序行 {} · 最多 {} 影响 · 和偏差 {:.8}\n",
            stats.body, stats.attachments, stats.ordered, stats.max_count, stats.max_delta
        ));
    }
    report.push_str(&format!(
        "主体权重行 {rows} · 最多 {max_influences} 影响 · 和偏差 {sum_delta:.8}\n\
         顶点槽 {} 个 · 关节越界 {vertex_out_of_range} · 零和 {vertex_zero_sum} · 和偏差 {vertex_sum_delta:.8}\n",
        loaded.vertices.len()
    ));
    if weights_passed {
        report.push_str("权重槽校验：pass\n");
    } else {
        report.push_str(&format!("权重槽校验：FAIL\n  {}\n", failures.join("\n  ")));
    }

    // head.x 姿态验证（CPU LBS，SHA 空间）。
    const HEAD_DEGREES: f32 = 40.0;
    const TOLERANCE: f32 = 1e-5;
    let head = bind.bone_index("head.x").context("运行时骨架缺少 head.x")?;
    let inside = head_subtree(&bind, head);
    let rest = PoseState::rest(bone_count);
    let neutral_j = compute_joint_matrices(&bind, &rest);
    let mut pose = rest.clone();
    pose.set_axis_rotation(head, 0, HEAD_DEGREES);
    let posed_j = compute_joint_matrices(&bind, &pose);
    let head_joint = posed_j[head];
    let height = loaded.skeleton.character_height.max(1e-3);
    let min_mean = 1e-3 * height;

    let mut categories: HashMap<PartKind, PartitionStat> = HashMap::new();
    let mut eyes = PartitionStat::default();
    let mut teeth_upper = PartitionStat::default();
    let mut teeth_lower = PartitionStat::default();
    let mut tongue = PartitionStat::default();
    let mut other_head = PartitionStat::default();
    let mut all_head = PartitionStat::default();
    for (part, class) in loaded.parts.iter().zip(&loaded.classifications) {
        if part.is_body || part.index_count == 0 {
            continue;
        }
        let end = part.vertex_start + part.vertex_count;
        for vertex in &loaded.vertices[part.vertex_start..end] {
            let rest_sha = glb_point_to_sha(Vec3::from_array(vertex.position));
            let neutral = skin_vertex(rest_sha, &vertex.joints, &vertex.weights, &neutral_j);
            let posed = skin_vertex(rest_sha, &vertex.joints, &vertex.weights, &posed_j);
            let displacement = posed.distance(neutral);
            let mut head_only = true;
            for slot in 0..4 {
                if vertex.weights[slot] == 0.0 {
                    continue;
                }
                let joint = vertex.joints[slot] as usize;
                if joint >= inside.len() || !inside[joint] {
                    head_only = false;
                    break;
                }
            }
            let expected = head_joint.transform_point3(neutral);
            let error = if head_only {
                posed.distance(expected)
            } else {
                0.0
            };
            let stat = categories.entry(class.kind).or_default();
            stat.add(displacement, head_only, error);
            if head_only {
                all_head.add(displacement, true, error);
                match class.kind {
                    PartKind::Eyeball
                    | PartKind::EyeLeft
                    | PartKind::EyeRight
                    | PartKind::EyeOtherLeft
                    | PartKind::EyeOtherRight => eyes.add(displacement, true, error),
                    PartKind::TeethUpper => teeth_upper.add(displacement, true, error),
                    PartKind::TeethLower => teeth_lower.add(displacement, true, error),
                    PartKind::Tongue => tongue.add(displacement, true, error),
                    _ => other_head.add(displacement, true, error),
                }
            }
        }
    }
    // 主体：head.x 子树权重顶点随 head.x 单次旋转；子树之外的颈/躯干/四肢不动。
    let palette = palette_to_bone_indices(&bind, weights);
    let neutral_body = cpu_skin(mesh, weights, &neutral_j, &palette);
    let posed_body = cpu_skin(mesh, weights, &posed_j, &palette);
    let mut head_body = PartitionStat::default();
    let mut still_body = PartitionStat::default();
    for (index, row) in weights.per_vertex.iter().enumerate() {
        let mut head_only = false;
        let mut outside = false;
        let mut any = false;
        for influence in row {
            if influence.weight <= 1e-6 {
                continue;
            }
            any = true;
            let bone = palette.get(influence.bone as usize).copied().unwrap_or(0);
            if bone < inside.len() && inside[bone] {
                head_only = true;
            } else {
                outside = true;
            }
        }
        if !any {
            outside = true;
        }
        let displacement = posed_body[index].distance(neutral_body[index]);
        if head_only && !outside {
            let expected = head_joint.transform_point3(neutral_body[index]);
            let error = posed_body[index].distance(expected);
            head_body.add(displacement, true, error);
        } else if outside && !head_only {
            still_body.add(displacement, false, 0.0);
        }
    }

    let mut head_pose_passed = true;
    report.push_str(&format!(
        "=== 运行时 · head.x 姿态跟随（CPU LBS，SHA 空间，绕局部 X {HEAD_DEGREES:.1}°） ===\n"
    ));
    report.push_str("分区                 顶点数  平均位移   最大位移  相对单次 head.x 误差  结果\n");
    for (label, stat, required) in [
        ("眼睛", &eyes, false),
        ("上牙", &teeth_upper, false),
        ("下牙", &teeth_lower, false),
        ("舌头", &tongue, false),
        ("面部其余头部件", &other_head, false),
    ] {
        let (line, passed) = format_partition_row(label, stat, required, min_mean, TOLERANCE);
        report.push_str(&line);
        head_pose_passed &= passed;
    }
    {
        let (line, passed) = format_partition_row(
            "非身体头部件合计",
            &all_head,
            true,
            min_mean,
            TOLERANCE,
        );
        report.push_str(&line);
        head_pose_passed &= passed;
    }
    {
        let head_ok = head_body.vertices > 0
            && head_body.mean_displacement() >= min_mean
            && head_body.max_head_error < TOLERANCE;
        report.push_str(&format!(
            "{:<18} {:>6}  {:>9.5} {:>9.5} {:>9.6}  {}\n",
            "主体头权重顶点",
            head_body.vertices,
            head_body.mean_displacement(),
            head_body.max_displacement,
            head_body.max_head_error,
            if head_ok { "pass" } else { "FAIL" }
        ));
        head_pose_passed &= head_ok;
    }
    {
        let still_ok = still_body.vertices > 0 && still_body.max_displacement < TOLERANCE;
        report.push_str(&format!(
            "{:<18} {:>6}  {:>9.5} {:>9.5}  (期望 < {TOLERANCE:.0e})        {}\n",
            "颈部/躯干/四肢",
            still_body.vertices,
            still_body.mean_displacement(),
            still_body.max_displacement,
            if still_ok { "pass" } else { "FAIL" }
        ));
        head_pose_passed &= still_ok;
    }
    report.push_str(&format!(
        "头部跟随结论：head.x 子树内单次跟随，子树外静止。\n"
    ));

    let passed = pending_passed && weights_passed && head_pose_passed && summary.attachment_error.is_none();
    report.push_str(&format!(
        "=== 总结：pending {} · 权重槽 {} · head.x 姿态 {} · 挂件方案 {} ===\n",
        if pending_passed { "pass" } else { "FAIL" },
        if weights_passed { "pass" } else { "FAIL" },
        if head_pose_passed { "pass" } else { "FAIL" },
        if summary.attachment_error.is_some() { "FAIL" } else if summary.applied_plan.is_some() { "pass" } else { "skip" }
    ));

    Ok(RuntimeCheckOutcome {
        summary,
        pending_passed,
        weights_passed,
        head_pose_passed,
        report,
        passed,
    })
}

fn attachment_report(summary: &RuntimeSummary, parts: &[crate::face::PartClassification]) -> String {
    use super::attachments::{Mode, key};
    let mut report = String::from("=== ARP 实际挂件绑定 ===\n");
    if let Some(error) = &summary.attachment_error {
        report.push_str(&format!("  [FAIL] {error}\n"));
    }
    let Some(plan) = &summary.applied_plan else {
        report.push_str("  未应用挂件方案\n");
        return report;
    };
    let mut pending = 0;
    for part in parts {
        let Some(mode) = plan.selected.get(&key(part)) else { continue };
        let binding = match mode {
            Mode::Auto => format!("Auto SHARP {}", plan.voxel_resolution),
            Mode::Surface => "Surface".into(),
            Mode::Rigid(bone) => format!("Rigid {bone}"),
        };
        let status = if part.confirmed { "分类已确认" } else {
            pending += 1;
            "分类待确认"
        };
        report.push_str(&format!("  {}#{} · {binding} · {status}\n", part.node, part.primitive));
    }
    report.push_str(&format!("  已绑定 {} 个挂件部件，其中 {pending} 个分类待确认\n", plan.selected.len()));
    report
}

/// 运行时检查 + 写报告产物（供 CLI 共用）。
pub fn emit_runtime_check(outcome: &RuntimeCheckOutcome, filename: &str) {
    let sink = ArtifactReportSink::new();
    match sink.write(&outcome.report, filename) {
        Ok(path) => println!("report artifact: {}", path.display()),
        Err(error) => eprintln!("failed to write {filename}: {error}"),
    }
}
