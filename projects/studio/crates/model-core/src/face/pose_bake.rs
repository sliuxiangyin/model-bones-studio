//! S4 烘焙前置：把 FaceIt 的 DEF 骨姿态表逐骨重锚定到摆骨后的新骨架。
//!
//! ## 为什么需要重锚定
//!
//! `faceit_def_pose.json` 里的每条 delta 是 `D = M_pose · M_rest⁻¹`
//! （骨架空间，见 `tools/dump_faceit_def_pose.py`），求在 **FaceIt 参考骨架空间**。
//! 它的旋转中心是参考骨 head，位移是参考尺度的绝对量。
//!
//! S3 摆骨把每根骨的 head 钉到了本模型的地标上，参考 head 乘全局相似变换
//! `S` 到不了那里（拟合残差 rms≈0.09）。所以 delta 必须逐骨搬运：
//! 旋转中心搬到**新 head**，线性部分（轴向、缩放）按全局相似搬，位移按全局 scale 放大。
//!
//! ## 数学：逐骨相似搬运
//!
//! 对每根变形骨，取把参考 head 送到新 head 的那个相似变换
//!
//! ```text
//! T_i(p) = A·p + (h_new − A·h_ref)，   A = s·R_y(θ)   （= Similarity::linear()）
//! ```
//!
//! delta 作为「参考空间里的仿射形变」整体搬过去：
//!
//! ```text
//! D_new = T_i · D_ref · T_i⁻¹
//! ```
//!
//! 展开即 `D_new = [R·A₃·Rᵀ | s·R·t + b − R·A₃·Rᵀ·b]`（`A₃` 为 D 的线性部分、
//! `t` 为其平移、`R` 为面内旋转、`b = h_new − s·R·h_ref`）。它自动满足**黄金标准**：
//!
//! ```text
//! D_new·h_new − h_new  ==  s·R·(D_ref·h_ref − h_ref)      （数值上精确，实测 2.8e-15）
//! ```
//!
//! 即「新骨 head 上的位移 = 参考骨 head 上的位移过全局相似」。这正是烘焙需要的语义：
//! 顶点位移场按全局相似搬运，同时每根骨的支点落在新模型自己的地标上。
//!
//! ## 曾经走错的两条路（别再回头）
//!
//! 1. **重建骨标架**（`R_new = R_ref` 绕 Y 轴转到摆骨后的骨方向，再 `R_new·L·R_new⁻¹`）。
//!    S3 是逐骨吸附的，实测摆骨后骨方向相对参考（已过相似变换）中位偏 20.6°、
//!    p90 58.1°、最大 161.8°（`DEF-nose.001`），长度比 0.17–2.75。按这个方向重建
//!    标架，等于把「绕参考骨轴的旋转」变成「绕一根方向完全不同的轴旋转」。
//!    且旧实现还把参考空间的旋转部分和新空间的 head 拼在一个矩阵里（混空间）。
//!    该路线产生过 410 倍位移放大和 20+ 的最大顶点位移，已废弃。
//! 2. **全局相似共轭**（`S·D·S⁻¹`，不带逐骨支点修正）。支点落在 `S(h_ref)` 而不是
//!    新地标上，摆骨这一步就白做了。
//!
//! 当前方案是 2 的逐骨修正版：线性部分与全局相似完全一致，只把支点换成新 head。

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context as _, Result};
use glam::{Mat3, Mat4, Vec3};
use serde::{Deserialize, Serialize};

use crate::face::rig_fit::{PlacedRig, Similarity};

/// 姿态表里一根骨的 delta（骨架空间）。
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct BoneDelta {
    /// 平移列（骨架空间，FaceIt 原尺）。
    #[serde(default)]
    pub loc: [f32; 3],
    /// 3×3 线性部分，**已含缩放**（列向量长度就是各轴 scale）。
    #[serde(default)]
    pub rot3: [[f32; 3]; 3],
    /// 冗余字段：rot3 的各列长度。`rot3` 已含它，这里只做校验/报表。
    #[serde(default)]
    pub scale: [f32; 3],
}

impl BoneDelta {
    /// 静止 delta（单位阵 + 零平移）。
    pub fn identity() -> Self {
        Self {
            loc: [0.0; 3],
            rot3: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            scale: [1.0; 3],
        }
    }

    /// 从 `D = M_pose · M_rest⁻¹` 重建齐次 4×4 矩阵。
    ///
    /// 列主序约定与 `faceit_rig.json` 的 `matrix_local` 一致：
    /// `m[col][row]`。glam 的 `Mat4::from_cols_array` 按列取，
    /// 所以这里直接把 `rot3` 的列和 loc 拼成列主序数组。
    pub fn to_mat4(&self) -> Mat4 {
        let c = &self.rot3;
        // 列 0 = (c00,c10,c20,0)，列 1 = (c01,c11,c21,0)，
        // 列 2 = (c02,c12,c22,0)，列 3 = (loc,1)。
        Mat4::from_cols_array(&[
            c[0][0],
            c[1][0],
            c[2][0],
            0.0,
            c[0][1],
            c[1][1],
            c[2][1],
            0.0,
            c[0][2],
            c[1][2],
            c[2][2],
            0.0,
            self.loc[0],
            self.loc[1],
            self.loc[2],
            1.0,
        ])
    }

    /// 是否为静止（各分量都近似单位/零）。
    pub fn is_identity(&self) -> bool {
        let id = Self::identity();
        self.loc.iter().all(|v| v.abs() < 1e-6)
            && self
                .rot3
                .iter()
                .flatten()
                .zip(id.rot3.iter().flatten())
                .all(|(a, b)| (a - b).abs() < 1e-6)
    }
}

/// 一个表情的 90 骨 delta。
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ExpressionPose {
    pub name: String,
    #[serde(default)]
    pub frame: u32,
    /// 形名 → 是否 procedural（眨眼等不在 Action 里的形）。
    #[serde(default)]
    pub procedural: Option<serde_json::Value>,
    /// 烘焙时先减去这个表情的 delta。
    ///
    /// FaceIt 的 `mouthClose` 是「张口 + 嘴唇闭合」，下颌分量与 `jawOpen` 完全相同
    /// （`DEF-jaw` / `DEF-chin` 的 delta 一字不差）。本项目拍板开口交给 SHA 的
    /// `jaw` 骨、不导出 `jawOpen` 形，所以 `mouthClose` 必须在烘焙时减去 `jawOpen`
    /// 分量，否则运行时 `jaw` 骨 + `mouthClose` 会双倍张口。
    #[serde(default)]
    pub subtract: Option<String>,
    pub bones: HashMap<String, BoneDelta>,
}

/// 完整姿态表。
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PoseTable {
    pub expressions: Vec<ExpressionPose>,
    #[serde(default)]
    pub deform_bones: Vec<String>,
}

impl PoseTable {
    /// Return one named expression while preserving a useful error at the boundary.
    pub fn expression(&self, name: &str) -> Result<&ExpressionPose> {
        self.expressions
            .iter()
            .find(|pose| pose.name == name)
            .with_context(|| format!("姿态表缺少表达式 {name}"))
    }

    /// Extract the reference jaw-open angle from FaceIt's DEF-jaw delta.
    /// The returned angle is in radians and is independent of model scale.
    pub fn jaw_open_angle(&self) -> Result<f32> {
        let delta = self
            .expression("jawOpen")?
            .bones
            .get("DEF-jaw")
            .with_context(|| "jawOpen 缺少 DEF-jaw".to_string())?;
        let angle = delta.rot3[2][1].atan2(delta.rot3[1][1]);
        anyhow::ensure!(angle.is_finite() && angle > 0., "DEF-jaw 旋转角无效");
        Ok(angle)
    }

    /// 从 `assets/faceit/faceit_def_pose.json`（或重锚定产物）读取。
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("读取姿态表失败：{}", path.display()))?;
        serde_json::from_str(&text).with_context(|| format!("解析姿态表失败：{}", path.display()))
    }
}

/// 重锚定上下文：每根变形骨的 `h_ref` / `h_new` 与全局线性部分 `A = s·R_y(θ)`。
pub struct ReanchorContext {
    /// 骨名 → （参考 head，新 head）。
    heads: HashMap<String, (Vec3, Vec3)>,
    /// 全局线性部分（缩放 + 面内旋转），摆骨 / 权重 / 重锚定共用。
    linear: Mat3,
    scale: f32,
}

impl ReanchorContext {
    /// 从参考骨网 dump（`faceit_rig.json`）、摆骨结果、相似变换构造。
    ///
    /// `reference` 的每根变形骨要有 `name` / `matrix_local`（行主序 4×4，
    /// 平移列就是骨架空间 head）。
    pub fn new(
        reference: &serde_json::Value,
        placed: &PlacedRig,
        similarity: &Similarity,
    ) -> Result<Self> {
        let bones = reference
            .get("bones")
            .and_then(|v| v.as_array())
            .context("reference rig 缺少 bones 数组")?;
        let mut ref_heads = HashMap::new();
        for value in bones {
            let Some(name) = value.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(deform) = value.get("deform").and_then(|v| v.as_bool()) else {
                continue;
            };
            if !deform {
                continue;
            }
            let m = value
                .get("matrix_local")
                .and_then(|v| serde_json::from_value::<[[f32; 4]; 4]>(v.clone()).ok())
                .with_context(|| format!("骨 {name} 的 matrix_local 格式错误"))?;
            // 行主序 [row][col]：平移列 = (m[0][3], m[1][3], m[2][3])。
            ref_heads.insert(name.to_string(), Vec3::new(m[0][3], m[1][3], m[2][3]));
        }

        let mut heads = HashMap::new();
        for bone in placed.deform_bones() {
            let Some(h_ref) = ref_heads.get(bone.name.as_str()) else {
                continue;
            };
            heads.insert(bone.name.clone(), (*h_ref, Vec3::from_array(bone.head)));
        }
        Ok(Self {
            heads,
            linear: similarity.linear(),
            scale: similarity.scale,
        })
    }

    /// 骨 `name` 的搬运变换 `T_i`（参考空间 → 新空间，支点对齐到新 head）。
    pub fn transport(&self, name: &str) -> Result<Mat4> {
        let (h_ref, h_new) = self
            .heads
            .get(name)
            .with_context(|| format!("重锚定上下文缺少变形骨 {name}"))?;
        Ok(transport(self.linear, *h_ref, *h_new))
    }

    /// 把一根骨的参考 delta 重锚定到新骨架：`D_new = T_i · D_ref · T_i⁻¹`。
    pub fn reanchor(&self, name: &str, delta: &BoneDelta) -> Result<Mat4> {
        let t = self.transport(name)?;
        Ok(t * delta.to_mat4() * t.inverse())
    }

    /// 一次性重锚定整张表。返回新的 `PoseTable`，结构不变。
    ///
    /// 模型没有的部件不参与重锚定：没有舌头的模型就没有舌头变形骨，这种
    /// delta 直接从表里去掉——对应的表情在缺该部件的模型上本来也没有可驱动
    /// 的顶点。缺骨就让整表失败的话，一个没舌头的模型连表情都烘不出来。
    pub fn reanchor_table(&self, table: &PoseTable) -> Result<PoseTable> {
        let mut out = table.clone();
        let mut kept = Vec::with_capacity(out.expressions.len());
        for mut expr in out.expressions.drain(..) {
            expr.bones.retain(|name, _| self.heads.contains_key(name));
            for (name, delta) in expr.bones.iter_mut() {
                let m = self.reanchor(name, delta)?;
                *delta = mat4_to_delta(m);
            }
            if !expr.bones.is_empty() {
                kept.push(expr);
            }
        }
        out.expressions = kept;
        Ok(out)
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// 上下文覆盖的骨名（已同时出现在参考骨网与摆骨结果里的变形骨）。
    pub fn bone_names(&self) -> Vec<&str> {
        self.heads.keys().map(|s| s.as_str()).collect()
    }
}

/// 把参考 head 送到新 head 的相似变换 `T(p) = A·p + (h_new − A·h_ref)`。
pub fn transport(linear: Mat3, h_ref: Vec3, h_new: Vec3) -> Mat4 {
    let translation = h_new - linear * h_ref;
    Mat4::from_cols(
        linear.x_axis.extend(0.0),
        linear.y_axis.extend(0.0),
        linear.z_axis.extend(0.0),
        translation.extend(1.0),
    )
}

/// 把 4×4 矩阵拆回 `BoneDelta`（列主序 → 行主序 rot3）。
pub fn mat4_to_delta(m: Mat4) -> BoneDelta {
    let c = m.to_cols_array();
    // c[col*4+row]
    let rot3 = [[c[0], c[4], c[8]], [c[1], c[5], c[9]], [c[2], c[6], c[10]]];
    let scale = [
        (rot3[0][0].powi(2) + rot3[1][0].powi(2) + rot3[2][0].powi(2)).sqrt(),
        (rot3[0][1].powi(2) + rot3[1][1].powi(2) + rot3[2][1].powi(2)).sqrt(),
        (rot3[0][2].powi(2) + rot3[1][2].powi(2) + rot3[2][2].powi(2)).sqrt(),
    ];
    BoneDelta {
        loc: [c[12], c[13], c[14]],
        rot3,
        scale,
    }
}

/// 相对静止的形变矩阵：`(D - I)`，用于逐顶点位移 `Δv = (D-I)·v`。
pub fn deformation(m: Mat4) -> Mat4 {
    let mut out = m;
    out.x_axis.x -= 1.0;
    out.y_axis.y -= 1.0;
    out.z_axis.z -= 1.0;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..")
    }

    fn read_asset(rel: &str) -> String {
        let path = repo_root().join(rel);
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("missing {}: {e}", path.display()))
    }

    fn real_context() -> (ReanchorContext, PoseTable, PlacedRig) {
        let table = PoseTable::load(&repo_root().join("assets/faceit/faceit_def_pose.json")).unwrap();
        let reference: serde_json::Value =
            serde_json::from_str(&read_asset("assets/faceit/faceit_rig.json")).unwrap();
        let placed: PlacedRig =
            serde_json::from_str(&read_asset("workspace/characters/nren-12_preview_faceit_rig.json"))
                .unwrap();
        let ctx = ReanchorContext::new(&reference, &placed, &placed.similarity).unwrap();
        (ctx, table, placed)
    }

    /// 黄金标准：重锚定 delta 作用在**新骨 head** 上的位移，必须精确等于
    /// 参考 delta 作用在**参考骨 head** 上的位移过全局相似（s·R）。
    ///
    /// 旧实现（按摆骨后骨方向重建标架）在这条上误差 12.4；现在应为 ~1e-6。
    #[test]
    fn reanchor_head_displacement_matches_transport() {
        let (ctx, table, placed) = real_context();
        let out = ctx.reanchor_table(&table).unwrap();
        let linear = placed.similarity.linear();

        let mut worst = 0.0_f32;
        let mut checked = 0;
        for (src, dst) in table.expressions.iter().zip(out.expressions.iter()) {
            for (name, before) in &src.bones {
                let after = &dst.bones[name];
                let (h_ref, h_new) = ctx.heads[name];
                let disp_ref = {
                    let p = before.to_mat4() * h_ref.extend(1.0);
                    p.truncate() - h_ref
                };
                let disp_new = {
                    let p = after.to_mat4() * h_new.extend(1.0);
                    p.truncate() - h_new
                };
                if disp_ref.length() > 1e-4 {
                    checked += 1;
                    let err = (disp_new - linear * disp_ref).length();
                    worst = worst.max(err);
                }
            }
        }
        assert!(checked > 400, "样本数 {checked}");
        assert!(
            worst < 1e-5,
            "骨 head 位移黄金标准失败：最大误差 {worst:.3e}"
        );
    }

    /// 静止 delta 重锚定后必须仍是静止 delta（否则权重和不为 1 的顶点会凭空位移）。
    ///
    /// 阈值说明：FaceIt dump 出来的「静止」delta 带 1e-6 量级的浮点噪声，
    /// 搬运会乘上全局 scale（3.3）并过一次旋转共轭，所以「后」的阈值放宽到 1e-4。
    #[test]
    fn jaw_open_angle_comes_from_def_jaw() {
        let table = PoseTable {
            expressions: vec![ExpressionPose {
                name: "jawOpen".into(),
                frame: 0,
                procedural: None,
                subtract: None,
                bones: [(
                    "DEF-jaw".into(),
                    BoneDelta {
                        loc: [0.; 3],
                        rot3: [[1., 0., 0.], [0., 0.9, -0.4], [0., 0.4, 0.9]],
                        scale: [1.; 3],
                    },
                )]
                .into_iter()
                .collect(),
            }],
            deform_bones: vec![],
        };
        let angle = table.jaw_open_angle().unwrap();
        assert!((angle - 0.4182243).abs() < 1e-6);
    }

    #[test]
    fn jaw_open_angle_rejects_missing_pose() {
        let table = PoseTable {
            expressions: vec![],
            deform_bones: vec![],
        };
        assert!(table.jaw_open_angle().is_err());
    }

    #[test]
    fn identity_delta_stays_identity() {
        let (ctx, table, _) = real_context();
        let out = ctx.reanchor_table(&table).unwrap();
        let near_identity = |d: &BoneDelta, tol: f32| {
            d.loc.iter().all(|v| v.abs() < tol)
                && d.rot3
                    .iter()
                    .flatten()
                    .zip(BoneDelta::identity().rot3.iter().flatten())
                    .all(|(a, b)| (a - b).abs() < tol)
        };
        let mut checked = 0;
        for (src, dst) in table.expressions.iter().zip(out.expressions.iter()) {
            for (name, before) in &src.bones {
                let after = &dst.bones[name];
                if near_identity(before, 1e-5) {
                    checked += 1;
                    assert!(
                        near_identity(after, 1e-4),
                        "{}/{} 静止 delta 被搬动了：{after:?}",
                        src.name,
                        name
                    );
                }
            }
        }
        assert!(checked > 100, "静止样本 {checked}");
    }

    /// 搬运变换必须是相似变换（各列等长且正交，det>0），且把参考 head 送到新 head。
    #[test]
    fn transport_is_similarity_pinned_to_new_head() {
        let (ctx, _, placed) = real_context();
        let scale = placed.similarity.scale;
        assert!(
            ctx.bone_names().len() >= 90,
            "覆盖骨数 {}",
            ctx.bone_names().len()
        );
        for name in ctx.bone_names() {
            let t = ctx.transport(name).unwrap();
            let (h_ref, h_new) = ctx.heads[name];
            let moved = t * h_ref.extend(1.0);
            assert!(
                (moved.truncate() - h_new).length() < 1e-4,
                "{name}: 参考 head 没搬到新 head"
            );
            let linear = Mat3::from_cols(
                t.x_axis.truncate(),
                t.y_axis.truncate(),
                t.z_axis.truncate(),
            );
            for axis in [linear.x_axis, linear.y_axis, linear.z_axis] {
                assert!(
                    (axis.length() - scale).abs() < 1e-4,
                    "{name}: 列长不是 scale"
                );
            }
            assert!(
                linear.x_axis.dot(linear.y_axis).abs() < 1e-4,
                "{name}: 轴不正交"
            );
            assert!(
                linear.y_axis.dot(linear.z_axis).abs() < 1e-4,
                "{name}: 轴不正交"
            );
            assert!(linear.determinant() > 0.0, "{name}: 出现反射");
        }
    }

    /// 位移按全局 scale 放大、并随面内旋转转向；旋转部分的轴向与参考一致。
    #[test]
    fn translation_scales_and_rotates() {
        let linear = Mat3::from_cols(
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(0.0, 0.0, 2.0),
        );
        let t = transport(linear, Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0));
        let mut d = Mat4::IDENTITY;
        d.w_axis = Vec3::new(0.0, 0.1, 0.0).extend(1.0); // 纯平移
        let out = t * d * t.inverse();
        // 纯平移过相似共轭仍是纯平移，位移 = A·t_ref
        let moved = out.w_axis.truncate();
        assert!(
            (moved - Vec3::new(0.0, 0.2, 0.0)).length() < 1e-5,
            "{moved}"
        );
        let rot = Mat3::from_cols(
            out.x_axis.truncate(),
            out.y_axis.truncate(),
            out.z_axis.truncate(),
        );
        assert!(
            (rot - Mat3::IDENTITY)
                .to_cols_array()
                .iter()
                .map(|v| v.abs())
                .fold(0.0, f32::max)
                < 1e-5
        );
    }

    /// 绕参考骨 head 的旋转必须变成绕新骨 head 的同角度旋转，轴向只随全局相似转。
    #[test]
    fn rotation_pivot_moves_to_new_head() {
        let linear = Mat3::IDENTITY * 3.0;
        let h_ref = Vec3::new(0.1, 0.2, 0.3);
        let h_new = Vec3::new(1.0, 2.0, 3.0);
        let t = transport(linear, h_ref, h_new);
        // 参考 delta：绕 h_ref 的 X 轴转 90°（用共轭构造）
        let r = Mat4::from_translation(h_ref)
            * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2)
            * Mat4::from_translation(-h_ref);
        let out = t * r * t.inverse();
        // 新 delta 应是绕 h_new 的 X 轴转 90°
        let expected = Mat4::from_translation(h_new)
            * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2)
            * Mat4::from_translation(-h_new);
        let err = (out - expected)
            .to_cols_array()
            .iter()
            .map(|v| v.abs())
            .fold(0.0, f32::max);
        assert!(err < 1e-4, "支点没搬到新 head：{err}");
    }

    /// BoneDelta 的往返：矩阵 → delta → 矩阵必须一致（含缩放）。
    #[test]
    fn delta_roundtrip() {
        let mut m = Mat4::from_rotation_z(0.7);
        m.x_axis *= 1.2;
        m.y_axis *= 0.8;
        m.w_axis = Vec3::new(1.0, 2.0, 3.0).extend(1.0);
        let d = mat4_to_delta(m);
        let back = d.to_mat4();
        let err = (m - back)
            .to_cols_array()
            .iter()
            .map(|v| v.abs())
            .fold(0.0_f32, f32::max);
        assert!(err < 1e-5, "delta 往返误差 {err}");
    }
}
