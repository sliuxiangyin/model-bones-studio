//! 阶段 3.5 GLB 导出契约：ARP 变形骨 rest + HEAT_MAP 蒙皮权重。
//!
//! 输入是全链路 `EditRig` 与 SHA 空间身体网格（`body_mesh.positions`），输出：
//! - `bones`：`DeformRig::from_edit` 的 ARP 变形骨（在 `prepare_heat_bind` 之前取，
//!   排除只供骨热使用的临时骨 `c_thigh_b` / `foot_heel_h`），rest 的 head/tail 按
//!   armature 对象缩放 `rig_scale` 转到世界空间（roll 不变，方向不变）。
//! - 逐顶点 top4 关节与归一化权重：HEAT_MAP 绑定 + `bind_improve_weights` 身体段后
//!   按权重降序（并列按骨序）取前 4 项并归一化；无权重顶点回退 `root.x`=1。
//! - `missing`：导出必需骨缺失列表（`export_checked` 用）。

use super::bind_heat::{bind_mesh_heat, improve_bound_weights, prepare_heat_bind, BindHeatOptions};
use super::deform_rig::DeformRig;
use super::edit_rig::EditRig;
use super::math::vec_roll_to_mat3;
use super::twist_weights::TwistInputs;
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use std::collections::HashMap;

/// GLB skin 名。
pub const SKIN_NAME: &str = "ARP Skeleton";
/// 每顶点最多写入的权重数（glTF `JOINTS_0`/`WEIGHTS_0` 单组）。
pub const MAX_INFLUENCES: usize = 4;

/// 导出必需骨：默认参数与夹具参数下都应存在的身体核心链。
const REQUIRED: [&str; 12] = [
    "root.x",
    "spine_01.x",
    "neck.x",
    "head.x",
    "shoulder.l",
    "shoulder.r",
    "hand.l",
    "hand.r",
    "foot.l",
    "foot.r",
    "toes_01.l",
    "toes_01.r",
];

/// 导出骨架的一根变形骨（rest 已是 SHA 世界空间，head/tail 已乘 `rig_scale`）。
#[derive(Clone, Debug)]
pub struct BodyBone {
    pub name: String,
    pub parent: Option<usize>,
    pub head: Vec3,
    pub tail: Vec3,
    pub roll: f32,
}

impl BodyBone {
    /// Blender EditBone 朝向矩阵（列为 X/Y/Z 轴）。
    pub fn matrix(&self) -> [[f32; 3]; 3] {
        vec_roll_to_mat3(self.tail - self.head, self.roll)
    }
}

/// GLB 身体蒙皮契约：ARP 骨 + 逐身体顶点 top4 关节/权重。
#[derive(Clone, Debug)]
pub struct BodyExport {
    pub bones: Vec<BodyBone>,
    /// 与 `body_mesh.positions` 一一对应；索引即 `bones` 下标。
    pub joints: Vec<[u16; MAX_INFLUENCES]>,
    /// 与 `joints` 平行，非零项和归一化为 1。
    pub weights: Vec<[f32; MAX_INFLUENCES]>,
    pub missing: Vec<String>,
}

impl BodyExport {
    pub fn missing_required(&self) -> Vec<String> {
        missing_required(self.bones.iter().map(|b| b.name.as_str()))
    }
}

/// 导出必需核心骨缺失列表（界面/预览与导出共用同一口径）。
pub fn missing_required<'a>(present: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let present: std::collections::HashSet<&str> = present.into_iter().collect();
    REQUIRED
        .iter()
        .filter(|name| !present.contains(**name))
        .map(|name| (*name).to_string())
        .collect()
}

/// 绑定选项：默认对齐 `bind_heat_fixture` 的 `heat_improve`（3.5 首期最小闭环，
/// Split Parts 等 `_bind_to_rig` 其余流程留待 3.1/3.3）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyExportOptions {
    pub split_parts: bool,
    pub improve_weights: bool,
    pub improve_hips: bool,
    pub improve_heels: bool,
    pub smooth_twists: bool,
}

impl Default for BodyExportOptions {
    fn default() -> Self {
        Self {
            split_parts: true,
            improve_weights: true,
            improve_hips: true,
            improve_heels: true,
            smooth_twists: true,
        }
    }
}

/// 用全链路骨架与 SHA 空间身体网格生成 GLB 导出契约。
///
/// 注意 `prepare_heat_bind` 会修改 `rig`（启用 `c_thigh_b`、新建 `foot_heel_h`），
/// 因此变形骨清单必须在调用前从 `DeformRig::from_edit` 取出。
pub fn bind_body_export(
    rig: &mut EditRig,
    rig_scale: f32,
    vertices: &[Vec3],
    triangles: &[[u32; 3]],
    options: BodyExportOptions,
) -> Result<BodyExport> {
    let deform = DeformRig::from_edit(rig);
    ensure!(!deform.is_empty(), "ARP 变形骨为空，无法导出");
    let prepared = prepare_heat_bind(
        rig,
        rig_scale,
        BindHeatOptions {
            improve_hips: options.improve_hips,
            improve_heels: options.improve_heels,
        },
    );
    let mut mesh = bind_mesh_heat(vertices, triangles, &prepared, options.split_parts)?;
    if options.improve_weights {
        let twist_inputs = TwistInputs::from_rig(rig);
        improve_bound_weights(
            &mut mesh,
            &prepared.bones,
            &twist_inputs,
            &prepared,
            options.smooth_twists,
        )?;
    }
    ensure!(
        mesh.vertices.len() == vertices.len() && mesh.memberships.len() == vertices.len(),
        "蒙皮顶点数与身体网格不符"
    );
    let bones: Vec<BodyBone> = deform
        .bones()
        .iter()
        .map(|b| BodyBone {
            name: b.name.clone(),
            parent: b.parent,
            head: b.head * rig_scale,
            tail: b.tail * rig_scale,
            roll: b.roll,
        })
        .collect();
    let mut group_bone: Vec<usize> = Vec::with_capacity(mesh.groups.len());
    for (i, group) in mesh.groups.iter().enumerate() {
        let bone = deform
            .index_of(group)
            .with_context(|| format!("蒙皮组 {group} 不在变形骨中"))?;
        debug_assert_eq!(bones[bone].name, mesh.groups[i]);
        group_bone.push(bone);
    }
    let root = deform
        .index_of("root.x")
        .or_else(|| bones.iter().position(|b| b.parent.is_none()))
        .context("ARP 变形骨缺少根骨")?;
    let (joints, weights) = top4_rows(&mesh.memberships, &group_bone, root)?;
    let mut export = BodyExport {
        bones,
        joints,
        weights,
        missing: Vec::new(),
    };
    export.missing = export.missing_required();
    Ok(export)
}

/// 每顶点取权重最高的 4 个骨骼并归一化；无有效权重回退根骨。
pub(super) fn top4_rows(
    memberships: &[Vec<(usize, f32)>],
    group_bone: &[usize],
    root: usize,
) -> Result<(Vec<[u16; MAX_INFLUENCES]>, Vec<[f32; MAX_INFLUENCES]>)> {
    let mut joints = Vec::with_capacity(memberships.len());
    let mut weights = Vec::with_capacity(memberships.len());
    for (vert, row) in memberships.iter().enumerate() {
        let mut items: Vec<(usize, f32)> = row
            .iter()
            .filter(|&&(_, weight)| weight > 0.0 && weight.is_finite())
            .map(|&(group, weight)| (group_bone[group], weight))
            .collect();
        items.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        items.truncate(MAX_INFLUENCES);
        let sum: f32 = items.iter().map(|item| item.1).sum();
        let mut joint_row = [u16::try_from(root)?; MAX_INFLUENCES];
        let mut weight_row = [0.0f32; MAX_INFLUENCES];
        if sum > 0.0 {
            for (slot, &(bone, weight)) in items.iter().enumerate() {
                joint_row[slot] = u16::try_from(bone).context("关节下标超出 u16")?;
                weight_row[slot] = weight / sum;
            }
        } else {
            weight_row[0] = 1.0;
        }
        ensure!(
            weight_row.iter().all(|w| w.is_finite()),
            "顶点 {vert} 权重无效"
        );
        joints.push(joint_row);
        weights.push(weight_row);
    }
    Ok((joints, weights))
}

/// 便利：按骨名查下标（导出/测试定位用）。
pub fn bone_index(export: &BodyExport, name: &str) -> Option<usize> {
    let map: HashMap<&str, usize> = export
        .bones
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.as_str(), i))
        .collect();
    map.get(name).copied()
}
