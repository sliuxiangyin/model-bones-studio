//! S3：把 FaceIt 骨网按 72 个语义地标摆到模型头部。
//!
//! 复刻 FaceIt `rigging/rig_operators.py` 的 `FACEIT_OT_GenerateFaceitRig.execute`：
//!
//! 1. FaceIt 的地标网格是**平面遮罩**（`facial_landmarks_asymmetric` 全部顶点 y=0），
//!    用户在前视图里摆好位置，再由 `faceit.project_landmarks` 用 Shrinkwrap 沿 +Y
//!    投影到面部表面。本项目的 sidecar（`faceit.rs`）已经是表面 3D 点，等于跳过了投影。
//! 2. 骨架先整体缩放并摆到地标处（FaceIt 用「地标包围盒平均尺寸 / 骨网包围盒平均尺寸」
//!    的粗比例）。这里改为用 **Umeyama/Horn 相似变换最小二乘**（无反射），以 80 根
//!    有显式地标落点的 DEF 骨头部为对应点，比例与朝向一次拟合出来。
//! 3. 再按 `faceit_bone_placement.json`（源 `rig_data.py::bone_dict_asymmetric`）
//!    逐条吸附：`all` 整根骨平移到该点、`head` 骨起点钉到该点、`tail` 骨终点钉到该点。
//!    **顺序敏感**——后一条会覆盖前一条，且 `all` 的平移量取决于骨当时的 head。
//! 4. 编辑骨联动语义（Blender edit bone）：父骨 tail 改动会带动**相连**子骨的 head；
//!    相连子骨 head 改动会改父骨 tail；平移父骨会带走相连子骨。骨网里只有 1 对相连骨
//!    （`DEF_forhead_01.L` → `DEF_forhead_02.L`），但语义按原样实现，不做特判。
//!
//! 14 个定位器（index ≥ 100）的目标点按 FaceIt 源码逐条复刻：
//! 眼球枢轴 101/111、下颌枢轴 102、面部根 109、鼻 103–105、上下牙 106/107、舌 108 与 112–115。
//! 牙齿/舌头找不到时 FaceIt 会**删掉**对应骨，这里标记 `removed` 并在报表里写明。
//!
//! 本模块只产出「放在我们模型空间里的 199 根骨」，不涉及权重与烘焙（S3 后半 / S4）。

use std::collections::{HashMap, HashSet};

use anyhow::{Context as _, Result};
use glam::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};

// ---- 内嵌资产（随仓库版本化，不走运行时路径） --------------------------------

const RIG_JSON: &str = include_str!("../../../../../../assets/faceit/faceit_rig.json");
const PLACEMENT_JSON: &str =
    include_str!("../../../../../../assets/faceit/faceit_bone_placement.json");
const LANDMARKS_JSON: &str =
    include_str!("../../../../../../assets/faceit/faceit_landmarks_dump.json");

/// FaceIt 语义地标数（`facial_landmarks_asymmetric` 顶点数）。
pub const LANDMARK_COUNT: usize = 72;

#[path = "landmark_layout.rs"]
mod landmark_layout;
pub use landmark_layout::{LandmarkLayout, SYMMETRIC_COUNT};

// ---- 资产结构 ----------------------------------------------------------------

#[derive(Deserialize)]
struct RigFile {
    bones: Vec<RigBoneFile>,
}

#[derive(Deserialize)]
struct RigBoneFile {
    name: String,
    parent: Option<String>,
    deform: bool,
    use_connect: bool,
    head: [f32; 3],
    tail: [f32; 3],
}

#[derive(Deserialize)]
struct PlacementFile {
    entries: Vec<PlacementEntry>,
}

#[derive(Deserialize)]
struct PlacementEntry {
    index: u32,
    #[allow(dead_code)]
    kind: String,
    #[serde(default)]
    head: Vec<String>,
    #[serde(default)]
    tail: Vec<String>,
    #[serde(default)]
    all: Vec<String>,
}

#[derive(Deserialize)]
struct LandmarksDump {
    meshes: Vec<LandmarksMesh>,
}

#[derive(Deserialize)]
struct LandmarksMesh {
    object: String,
    verts: Vec<[f32; 3]>,
}

/// 解析后的 FaceIt 静态资产。
pub struct FaceItAssets {
    bones: Vec<RigBoneFile>,
    entries: Vec<PlacementEntry>,
    /// 参考地标遮罩顶点（FaceIt 骨架空间，y 恒为 0）。
    layout: LandmarkLayout,
}

impl FaceItAssets {
    pub fn load() -> Result<Self> {
        let rig: RigFile = serde_json::from_str(RIG_JSON).context("faceit_rig.json 解析失败")?;
        let placement: PlacementFile =
            serde_json::from_str(PLACEMENT_JSON).context("faceit_bone_placement.json 解析失败")?;
        let dump: LandmarksDump =
            serde_json::from_str(LANDMARKS_JSON).context("faceit_landmarks_dump.json 解析失败")?;
        Ok(Self {
            bones: rig.bones,
            entries: placement.entries,
            layout: LandmarkLayout::from_dump(&dump)?,
        })
    }

    pub fn bone_count(&self) -> usize {
        self.bones.len()
    }

    pub fn deform_bone_names(&self) -> Vec<&str> {
        self.bones
            .iter()
            .filter(|bone| bone.deform)
            .map(|bone| bone.name.as_str())
            .collect()
    }

    pub fn reference_landmarks(&self) -> &[Vec3] {
        self.layout.asymmetric()
    }

    pub fn landmark_layout(&self) -> &LandmarkLayout {
        &self.layout
    }
}

// ---- 定位器输入 --------------------------------------------------------------

/// FaceIt 用顶点组 / 空物体给的定位器目标；本项目用部件几何给。
#[derive(Default)]
pub struct LocatorInputs {
    /// Model-space UI reset values, independent of saved overrides. Left/right eyes, upper/lower teeth.
    pub automatic_centers: [Option<Vec3>; 4],
    /// Optional FaceIt empties. The jaw override affects 102 only, never 109.
    pub jaw_pivot: Option<Vec3>,
    pub upper_locator: Option<Vec3>,
    pub lower_locator: Option<Vec3>,
    /// 101 左眼枢轴（SHA 空间）。
    pub eye_pivot_l: Option<Vec3>,
    /// 111 右眼枢轴。
    pub eye_pivot_r: Option<Vec3>,
    /// 106 上牙顶点（SHA 空间）。
    pub upper_teeth: Option<Vec<Vec3>>,
    /// 107 下牙顶点。
    pub lower_teeth: Option<Vec<Vec3>>,
    /// 108 舌头顶点。
    pub tongue: Option<Vec<Vec3>>,
}

// ---- 输出 --------------------------------------------------------------------

/// 参考骨架空间 → 模型空间的相似变换。
///
/// **只在正面平面（x 左右、z 上下）里做缩放 + 面内旋转**，深度（y）单独给一个
/// 中位偏移。理由：FaceIt 的地标遮罩本身就是正面布局，深度完全由地标（投到表面
/// 的 3D 点）决定；而且参考骨网的深度跨度约是本项目地标的两倍（0.133×3.27≈0.43
/// 对 0.225），做完整 3D 相似拟合会被这个比例失配带出一个 ~17° 的假旋转。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Similarity {
    pub scale: f32,
    /// 绕深度轴（y）的面内旋转，角度制。
    pub in_plane_rotation_deg: f32,
    pub translation: [f32; 3],
    /// 拟合残差 RMS（模型空间单位）。
    pub rms: f32,
    /// 参与拟合的对应点对数。
    pub pairs: usize,
}

impl Similarity {
    /// 线性部分 `s·R_y(θ)`（3×3，列主序）。
    ///
    /// 摆骨、权重、重锚定都必须用**同一个**线性部分，否则三步的空间对不上。
    pub fn linear(&self) -> Mat3 {
        let theta = self.in_plane_rotation_deg.to_radians();
        let (sin, cos) = theta.sin_cos();
        Mat3::from_cols(
            Vec3::new(cos, 0.0, sin),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-sin, 0.0, cos),
        ) * self.scale
    }

    pub fn apply(&self, point: Vec3) -> Vec3 {
        self.linear() * point + Vec3::from_array(self.translation)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlacedBone {
    pub name: String,
    pub parent: Option<String>,
    pub deform: bool,
    pub head: [f32; 3],
    pub tail: [f32; 3],
    /// head / tail 最终落点的来源说明（地标索引 / 定位器 / 平移继承）。
    pub head_source: String,
    pub tail_source: String,
    /// 牙齿、舌头缺失时 FaceIt 会删骨；这里标记出来。
    pub removed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlacedRig {
    pub bones: Vec<PlacedBone>,
    pub similarity: Similarity,
    pub warnings: Vec<String>,
    /// 被可用性闸门拒掉的地标（索引, 原因）；相关骨退回了参考位置。
    pub rejected_landmarks: Vec<(usize, String)>,
    /// 拟合后各对应点的残差（骨名, 距离），用于人工复核。
    pub fit_residuals: Vec<(String, f32)>,
}

impl PlacedRig {
    pub fn bone(&self, name: &str) -> Option<&PlacedBone> {
        self.bones.iter().find(|bone| bone.name == name)
    }

    /// 参与蒙皮/烘焙的变形骨（未删除）。
    pub fn deform_bones(&self) -> Vec<&PlacedBone> {
        self.bones
            .iter()
            .filter(|bone| bone.deform && !bone.removed)
            .collect()
    }
}

// ---- 相似变换拟合 ------------------------------------------------------------

/// 正面平面拟合：`dst ≈ s·R_y(θ)·src + t`（x/z 平面内缩放 + 旋转，深度给中位偏移）。
///
/// 返回（scale, θ 度, 平移, rms）。用复数最小二乘：`k = Σ conj(a)·b / Σ|a|²`，
/// 其中 a、b 是去掉质心后的 (x, z)。
pub fn fit_frontal(pairs: &[(Vec3, Vec3)]) -> Option<(f32, f32, Vec3, f32)> {
    if pairs.len() < 3 {
        return None;
    }
    let n = pairs.len() as f32;
    let mean = |which: bool| -> Vec3 {
        pairs
            .iter()
            .map(|(src, dst)| if which { *src } else { *dst })
            .sum::<Vec3>()
            / n
    };
    let mu_s = mean(true);
    let mu_d = mean(false);

    let mut num = (0.0_f64, 0.0_f64);
    let mut den = 0.0_f64;
    for (src, dst) in pairs {
        let a = ((src.x - mu_s.x) as f64, (src.z - mu_s.z) as f64);
        let b = ((dst.x - mu_d.x) as f64, (dst.z - mu_d.z) as f64);
        // conj(a)·b
        num.0 += a.0 * b.0 + a.1 * b.1;
        num.1 += a.0 * b.1 - a.1 * b.0;
        den += a.0 * a.0 + a.1 * a.1;
    }
    if den <= 1e-12 {
        return None;
    }
    let k = (num.0 / den, num.1 / den);
    let scale = (k.0 * k.0 + k.1 * k.1).sqrt() as f32;
    let theta = (k.1.atan2(k.0)) as f32;
    let (sin, cos) = theta.sin_cos();

    // 深度偏移取中位数：参考骨网的深度分布与我们不同，均值会被极值带偏。
    let mut depth_offsets: Vec<f32> = pairs
        .iter()
        .map(|(src, dst)| dst.y - scale * src.y)
        .collect();
    depth_offsets.sort_by(|a, b| a.total_cmp(b));
    let depth_offset = depth_offsets[depth_offsets.len() / 2];

    let translation = Vec3::new(
        mu_d.x - scale * (cos * mu_s.x - sin * mu_s.z),
        depth_offset,
        mu_d.z - scale * (sin * mu_s.x + cos * mu_s.z),
    );
    let mut sum_sq = 0.0_f32;
    for (src, dst) in pairs {
        let predicted = Vec3::new(
            scale * (cos * src.x - sin * src.z) + translation.x,
            scale * src.y + translation.y,
            scale * (sin * src.x + cos * src.z) + translation.z,
        );
        sum_sq += predicted.distance_squared(*dst);
    }
    Some((scale, theta.to_degrees(), translation, (sum_sq / n).sqrt()))
}

/// 稳健正面拟合：迭代剔除残差远大于中位数的对应点。
///
/// 参考骨网与参考地标遮罩本身比例就不一致（遮罩宽高比 0.48、骨网 0.38），所以
/// 残差不可能为零；这里只剔「明显不是同一张脸」的离群点，不追求把残差压到 0。
pub fn fit_frontal_robust(pairs: &[(Vec3, Vec3)]) -> Option<(f32, f32, Vec3, f32)> {
    let mut keep: Vec<usize> = (0..pairs.len()).collect();
    let mut best: Option<(f32, f32, Vec3, f32)> = None;
    for _ in 0..4 {
        let subset: Vec<(Vec3, Vec3)> = keep.iter().map(|&index| pairs[index]).collect();
        let (scale, theta_deg, translation, _) = fit_frontal(&subset)?;
        let theta = theta_deg.to_radians();
        let (sin, cos) = theta.sin_cos();
        let residuals: Vec<f32> = pairs
            .iter()
            .map(|(src, dst)| {
                let predicted = Vec3::new(
                    scale * (cos * src.x - sin * src.z) + translation.x,
                    scale * src.y + translation.y,
                    scale * (sin * src.x + cos * src.z) + translation.z,
                );
                predicted.distance(*dst)
            })
            .collect();
        let mut sorted: Vec<f32> = keep.iter().map(|&index| residuals[index]).collect();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let median = sorted[sorted.len() / 2];
        let cutoff = (median * 3.0).max(1e-6);
        let next: Vec<usize> = keep
            .iter()
            .copied()
            .filter(|&index| residuals[index] <= cutoff)
            .collect();
        let rms = {
            let sum: f32 = keep.iter().map(|&index| residuals[index].powi(2)).sum();
            (sum / keep.len() as f32).sqrt()
        };
        best = Some((scale, theta_deg, translation, rms));
        if next.len() == keep.len() || next.len() < 8 {
            break;
        }
        keep = next;
    }
    best
}

/// 完整 3D 相似拟合（Umeyama + Horn 四元数 + Jacobi 特征分解），`dst ≈ s·R·src + t`。
///
/// **摆骨不用它**——见 [`Similarity`] 的说明：参考骨网的深度比例与本项目地标不一致，
/// 3D 拟合会带出假旋转。保留它是因为「能还原已知变换 / 绝不给反射」这两个性质要
/// 单独测，也方便以后别的资产（比例一致时）直接用。
pub fn fit_similarity_3d(pairs: &[(Vec3, Vec3)]) -> Option<(f32, Quat, Vec3, f32)> {
    if pairs.len() < 3 {
        return None;
    }
    let n = pairs.len() as f32;
    let mean = |which: bool| -> Vec3 {
        pairs
            .iter()
            .map(|(src, dst)| if which { *src } else { *dst })
            .sum::<Vec3>()
            / n
    };
    let mu_s = mean(true);
    let mu_d = mean(false);

    let mut var_s = 0.0_f32;
    let mut var_d = 0.0_f32;
    // 互协方差 M = Σ a·bᵀ
    let mut m = [[0.0_f32; 3]; 3];
    for (src, dst) in pairs {
        let a = *src - mu_s;
        let b = *dst - mu_d;
        var_s += a.length_squared();
        var_d += b.length_squared();
        for r in 0..3 {
            for c in 0..3 {
                m[r][c] += a[r] * b[c];
            }
        }
    }
    if var_s <= 1e-12 {
        return None;
    }
    // 旋转保范，理想拟合下 var_d = s²·var_s。
    let scale = (var_d / var_s).sqrt();

    // Horn 的 4×4 对称矩阵 N，最大特征向量即最优旋转四元数。
    let (sxx, sxy, sxz) = (m[0][0], m[0][1], m[0][2]);
    let (syx, syy, syz) = (m[1][0], m[1][1], m[1][2]);
    let (szx, szy, szz) = (m[2][0], m[2][1], m[2][2]);
    let n_mat = [
        [sxx + syy + szz, syz - szy, szx - sxz, sxy - syx],
        [syz - szy, sxx - syy - szz, sxy + syx, szx + sxz],
        [szx - sxz, sxy + syx, -sxx + syy - szz, syz + szy],
        [sxy - syx, szx + sxz, syz + szy, -sxx - syy + szz],
    ];
    let (values, vectors) = jacobi_eigen_4(n_mat);
    let mut best = 0_usize;
    for (index, value) in values.iter().enumerate() {
        if *value > values[best] {
            best = index;
        }
    }
    let q = Quat::from_xyzw(
        vectors[1][best],
        vectors[2][best],
        vectors[3][best],
        vectors[0][best],
    )
    .normalize();

    let translation = mu_d - q * mu_s * scale;
    let mut sum_sq = 0.0_f32;
    for (src, dst) in pairs {
        let predicted = q * *src * scale + translation;
        sum_sq += predicted.distance_squared(*dst);
    }
    let rms = (sum_sq / n).sqrt();
    Some((scale, q, translation, rms))
}

/// 4×4 实对称矩阵的循环 Jacobi 特征分解，返回（特征值, 列特征向量）。
fn jacobi_eigen_4(mut a: [[f32; 4]; 4]) -> ([f32; 4], [[f32; 4]; 4]) {
    let mut v = [[0.0_f32; 4]; 4];
    for i in 0..4 {
        v[i][i] = 1.0;
    }
    for _ in 0..64 {
        // 找最大非对角元
        let mut p = 0_usize;
        let mut q = 1_usize;
        let mut max = 0.0_f32;
        for i in 0..4 {
            for j in (i + 1)..4 {
                if a[i][j].abs() > max {
                    max = a[i][j].abs();
                    p = i;
                    q = j;
                }
            }
        }
        if max < 1e-12 {
            break;
        }
        let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
        let t = if theta >= 0.0 {
            1.0 / (theta + (1.0 + theta * theta).sqrt())
        } else {
            -1.0 / (-theta + (1.0 + theta * theta).sqrt())
        };
        let c = 1.0 / (1.0 + t * t).sqrt();
        let s = t * c;

        let mut a_new = a;
        for k in 0..4 {
            a_new[k][p] = c * a[k][p] - s * a[k][q];
            a_new[k][q] = s * a[k][p] + c * a[k][q];
        }
        let mut a_next = a_new;
        for k in 0..4 {
            a_next[p][k] = c * a_new[p][k] - s * a_new[q][k];
            a_next[q][k] = s * a_new[p][k] + c * a_new[q][k];
        }
        a = a_next;

        let mut v_new = v;
        for k in 0..4 {
            v_new[k][p] = c * v[k][p] - s * v[k][q];
            v_new[k][q] = s * v[k][p] + c * v[k][q];
        }
        v = v_new;
    }
    ([a[0][0], a[1][1], a[2][2], a[3][3]], v)
}

/// 地标可用性闸门：深度（SHA 的 y）明显落在面部深度包络之外的点视为不可用。
///
/// 依据 `faceit.rs` 的既有结论——MediaPipe 点深度缓冲穿到后脑时 y > 0，报表里
/// 标 `<-- BEHIND head plane`，「应视为该点不可用」。这里不写死 y > 0（那是本
/// 模型的数值），改用点云自身的稳健统计：`median + 4·MAD`。
///
/// 返回（过滤后的地标, 被拒清单）。被拒的地标在摆骨里等同于缺失：相关骨退回到
/// 「参考静止态过相似变换」的位置，并在报表里点名，等人工标注修。
pub fn usable_landmarks(landmarks: &[Option<Vec3>]) -> (Vec<Option<Vec3>>, Vec<(usize, String)>) {
    let mut depths: Vec<f32> = landmarks
        .iter()
        .flatten()
        .map(|point| point.y)
        .filter(|y| y.is_finite())
        .collect();
    if depths.is_empty() {
        return (landmarks.to_vec(), Vec::new());
    }
    depths.sort_by(|a, b| a.total_cmp(b));
    let median = depths[depths.len() / 2];
    let mut deviations: Vec<f32> = depths.iter().map(|y| (y - median).abs()).collect();
    deviations.sort_by(|a, b| a.total_cmp(b));
    let mad = deviations[deviations.len() / 2];
    let limit = median + 4.0 * mad;

    let mut rejected = Vec::new();
    let filtered = landmarks
        .iter()
        .enumerate()
        .map(|(index, point)| match point {
            Some(point) if point.y.is_finite() && point.y <= limit => Some(*point),
            Some(point) if !point.y.is_finite() => {
                rejected.push((index, "深度非有限值".to_string()));
                None
            }
            Some(point) => {
                rejected.push((
                    index,
                    format!("深度 y={:+.4} 超出面部包络（上限 {:+.4}）", point.y, limit),
                ));
                None
            }
            None => None,
        })
        .collect();
    (filtered, rejected)
}

// ---- 摆骨 --------------------------------------------------------------------

/// 按 72 地标 + 定位器把 FaceIt 骨网摆到模型空间。
///
/// `landmarks` 是 `faceit::load` 读出的 sidecar（SHA 空间，缺深度为 `None`）。
/// `mirror_pairs` 是左右镜像对 `(左, 右)`（`faceit::mirror_pairs()`），用于镜像修复。
pub fn place(
    landmarks: &[Option<Vec3>],
    locators: &LocatorInputs,
    mirror_pairs: &[(usize, usize)],
) -> Result<PlacedRig> {
    let assets = FaceItAssets::load()?;
    place_with(&assets, landmarks, locators, mirror_pairs)
}

pub fn place_with(
    assets: &FaceItAssets,
    landmarks: &[Option<Vec3>],
    locators: &LocatorInputs,
    mirror_pairs: &[(usize, usize)],
) -> Result<PlacedRig> {
    place_inner(assets, landmarks, locators, mirror_pairs, true, None)
}

/// Offline parity probe only. Smart Bind consumes the supplied 72 points verbatim.
/// Keep depth rejection enabled for normal editing and binding.
pub fn place_reference_points(points: &[Vec3], locators: &LocatorInputs) -> Result<PlacedRig> {
    anyhow::ensure!(points.iter().all(|p| p.is_finite()), "non-finite landmarks");
    let input: Vec<_> = points.iter().copied().map(Some).collect();
    place_inner(&FaceItAssets::load()?, &input, locators, &[], false, None)
}

#[path = "classic_constraints.rs"]
mod classic_constraints;
#[path = "classic_placement.rs"]
mod classic_placement;
#[path = "classic_rest.rs"]
mod classic_rest;
pub use classic_constraints::ClassicConstraints;
pub use classic_placement::{place_classic_edit, place_classic_rest};

fn place_inner(
    assets: &FaceItAssets,
    landmarks: &[Option<Vec3>],
    locators: &LocatorInputs,
    mirror_pairs: &[(usize, usize)],
    filter_depth: bool,
    classic_scale: Option<(Vec3, Vec3)>,
) -> Result<PlacedRig> {
    if landmarks.len() != LANDMARK_COUNT {
        anyhow::bail!("地标数 {} != {LANDMARK_COUNT}", landmarks.len());
    }
    // 深度离群的地标先过可用性闸门，再做镜像修复。
    let (mut landmarks, rejected_landmarks) = if filter_depth {
        usable_landmarks(landmarks)
    } else {
        (landmarks.to_vec(), Vec::new())
    };
    // 对称面：取「两侧都可用」的镜像对的中线 x 的中位数。
    let mut planes: Vec<f32> = mirror_pairs
        .iter()
        .filter_map(|&(left, right)| match (landmarks[left], landmarks[right]) {
            (Some(l), Some(r)) => Some((l.x + r.x) * 0.5),
            _ => None,
        })
        .collect();
    planes.sort_by(|a, b| a.total_cmp(b));
    let mut mirror_repairs: Vec<(usize, usize, f32)> = Vec::new();
    if !planes.is_empty() {
        let center_x = planes[planes.len() / 2];
        for &(left, right) in mirror_pairs {
            for (index, partner) in [(left, right), (right, left)] {
                if landmarks[index].is_some() || landmarks[partner].is_none() {
                    continue;
                }
                let source = landmarks[partner].unwrap();
                landmarks[index] = Some(Vec3::new(2.0 * center_x - source.x, source.y, source.z));
                mirror_repairs.push((index, partner, center_x));
            }
        }
    }
    let landmarks = landmarks.as_slice();

    // 骨序即层级顺序（父在子前），摆骨按这个顺序遍历才能保证父骨先动。
    let mut index_of: HashMap<&str, usize> = HashMap::new();
    for (index, bone) in assets.bones.iter().enumerate() {
        index_of.insert(bone.name.as_str(), index);
    }
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); assets.bones.len()];
    for (index, bone) in assets.bones.iter().enumerate() {
        if let Some(parent) = bone.parent.as_deref() {
            if let Some(&parent_index) = index_of.get(parent) {
                children[parent_index].push(index);
            }
        }
    }

    // ---- 1. 相似变换拟合 ------------------------------------------------------
    // 每根骨最终 head 的落点 = 最后一条把它列进 head/all 的地标条目（index<100）。
    let mut last_landmark_entry: HashMap<&str, u32> = HashMap::new();
    for entry in &assets.entries {
        if entry.index >= 100 {
            continue;
        }
        for name in entry.head.iter().chain(entry.all.iter()) {
            last_landmark_entry.insert(name.as_str(), entry.index);
        }
    }
    let mut pairs: Vec<(Vec3, Vec3)> = Vec::new();
    let mut pair_names: Vec<String> = Vec::new();
    for bone in assets.bones.iter().filter(|bone| bone.deform) {
        let Some(&landmark_index) = last_landmark_entry.get(bone.name.as_str()) else {
            continue;
        };
        let Some(target) = landmarks[landmark_index as usize] else {
            continue;
        };
        pairs.push((Vec3::from_array(bone.head), target));
        pair_names.push(bone.name.clone());
    }
    let (scale, in_plane_rotation_deg, translation, rms) = if classic_scale.is_some() {
        let scale = 1.0_f32;
        let error = pairs
            .iter()
            .map(|(a, b)| (*a * scale).distance_squared(*b))
            .sum::<f32>();
        (
            scale,
            0.,
            Vec3::ZERO,
            (error / pairs.len().max(1) as f32).sqrt(),
        )
    } else {
        fit_frontal_robust(&pairs)
            .context("正面相似拟合失败：有效对应点不足（sidecar 缺深度点太多？）")?
    };
    let similarity = Similarity {
        scale,
        in_plane_rotation_deg,
        translation: translation.to_array(),
        rms,
        pairs: pairs.len(),
    };
    let transform = |point: Vec3| similarity.apply(point);

    let mut fit_residuals: Vec<(String, f32)> = pairs
        .iter()
        .zip(pair_names.iter())
        .map(|((src, dst), name)| (name.clone(), transform(*src).distance(*dst)))
        .collect();
    fit_residuals.sort_by(|a, b| b.1.total_cmp(&a.1));

    // ---- 2. 初始骨位 = 参考静止态过相似变换 ----------------------------------
    let mut heads: Vec<Vec3> = assets
        .bones
        .iter()
        .map(|bone| transform(Vec3::from_array(bone.head)))
        .collect();
    let mut tails: Vec<Vec3> = assets
        .bones
        .iter()
        .map(|bone| transform(Vec3::from_array(bone.tail)))
        .collect();
    let mut head_source: Vec<String> = vec!["rest+similarity".to_string(); assets.bones.len()];
    let mut tail_source: Vec<String> = vec!["rest+similarity".to_string(); assets.bones.len()];
    let mut removed: Vec<bool> = vec![false; assets.bones.len()];
    let mut warnings: Vec<String> = Vec::new();
    for (index, reason) in &rejected_landmarks {
        warnings.push(format!("地标 {index} 不可用（{reason}）"));
    }
    for (index, partner, center_x) in &mirror_repairs {
        warnings.push(format!(
            "地标 {index} 由对侧实测点 {partner} 关于中线 x={center_x:+.4} 镜像补位"
        ));
    }
    let repaired: HashSet<usize> = mirror_repairs.iter().map(|(index, _, _)| *index).collect();
    for (index, _) in &rejected_landmarks {
        if !repaired.contains(index) {
            warnings.push(format!("地标 {index} 无对侧可用点，相关骨退回参考位置"));
        }
    }

    // 相连子骨的 head 跟着父骨 tail 走。
    let connected_children =
        |parent: usize, children: &Vec<Vec<usize>>, bones: &Vec<RigBoneFile>| {
            children[parent]
                .iter()
                .copied()
                .filter(|&child| bones[child].use_connect)
                .collect::<Vec<_>>()
        };

    // ---- 3. 逐条吸附 ---------------------------------------------------------
    for entry in &assets.entries {
        let index = entry.index;
        let target = match index {
            0..=99 => landmarks[index as usize],
            101 => locators.eye_pivot_l,
            111 => locators.eye_pivot_r,
            102 if locators.jaw_pivot.is_some() => locators.jaw_pivot,
            102 | 109 => median_of(&heads, &index_of, &["jaw.L", "jaw.R"]),
            106 if locators.upper_locator.is_some() => locators.upper_locator,
            107 if locators.lower_locator.is_some() => locators.lower_locator,
            103 => {
                let tip = bone_head(&heads, &index_of, "nose.002");
                let top = bone_head(&heads, &index_of, "nose");
                tip.map(|tip| {
                    let top = top.unwrap_or(tip);
                    let start = if classic_scale.is_some() { top } else { tip };
                    start + (tip - top) * 0.7
                })
            }
            104 => median_of(&heads, &index_of, &["nose.004", "lip.T"]),
            105 => median_of(&heads, &index_of, &["nose.002", "nose.004"]),
            106 => locators
                .upper_teeth
                .as_ref()
                .map(|verts| teeth_target(verts)),
            107 => locators
                .lower_teeth
                .as_ref()
                .map(|verts| teeth_target(verts)),
            // 108 舌头与 112–115 在循环外单独处理（FaceIt 源码里 108 直接 continue）。
            108 | 112..=115 => continue,
            other => {
                warnings.push(format!("未知的定位器条目 index={other}，已跳过"));
                continue;
            }
        };

        let Some(target) = target else {
            match index {
                106 | 107 => {
                    // FaceIt：找不到牙齿就删掉这组骨。
                    for name in entry.all.iter() {
                        if let Some(&bone) = index_of.get(name.as_str()) {
                            removed[bone] = true;
                        }
                    }
                    warnings.push(format!(
                        "定位器 {index}（{}）没有顶点，FaceIt 行为是删除对应骨；已标记 removed",
                        if index == 106 { "上牙" } else { "下牙" }
                    ));
                }
                _ => warnings.push(format!(
                    "{} {index} 目标点缺失，相关骨保持参考位置",
                    if index < 100 { "地标" } else { "定位器" }
                )),
            }
            continue;
        };
        // FaceIt computes these derived locators in edit space, converts to world,
        // then applies the inverse object matrix when assigning each bone.
        let target = match classic_scale {
            Some(_) if index == 102 && locators.jaw_pivot.is_some() => target,
            Some((factor, inverse)) if matches!(index, 102..=105 | 109) => {
                target * factor * inverse
            }
            _ => target,
        };
        let label = if index < 100 {
            format!("landmark:{index}")
        } else {
            format!("locator:{index}")
        };

        // `all`：整根骨平移到该点（方向与长度不变）。
        for name in &entry.all {
            let Some(&bone) = index_of.get(name.as_str()) else {
                warnings.push(format!("摆骨表引用了不存在的骨 {name}"));
                continue;
            };
            if removed[bone] {
                continue;
            }
            let delta = target - heads[bone];
            heads[bone] += delta;
            tails[bone] += delta;
            head_source[bone] = format!("{label} (translate)");
            for child in connected_children(bone, &children, &assets.bones) {
                heads[child] = tails[bone];
                head_source[child] = format!("{label} (connect)");
            }
        }
        // `head`：骨起点钉到该点；相连骨会同时改父骨 tail。
        for name in &entry.head {
            let Some(&bone) = index_of.get(name.as_str()) else {
                warnings.push(format!("摆骨表引用了不存在的骨 {name}"));
                continue;
            };
            if removed[bone] {
                continue;
            }
            heads[bone] = target;
            head_source[bone] = label.clone();
            if assets.bones[bone].use_connect {
                if let Some(parent) = assets.bones[bone]
                    .parent
                    .as_deref()
                    .and_then(|p| index_of.get(p))
                {
                    tails[*parent] = target;
                    tail_source[*parent] = format!("{label} (connect)");
                }
            }
        }
        // `tail`：骨终点钉到该点；相连子骨的 head 跟着走。
        for name in &entry.tail {
            let Some(&bone) = index_of.get(name.as_str()) else {
                warnings.push(format!("摆骨表引用了不存在的骨 {name}"));
                continue;
            };
            if removed[bone] {
                continue;
            }
            tails[bone] = target;
            tail_source[bone] = label.clone();
            for child in connected_children(bone, &children, &assets.bones) {
                heads[child] = target;
                head_source[child] = format!("{label} (connect)");
            }
        }
    }

    // ---- 4. 舌头（108 + 112–115） -------------------------------------------
    let tongue_entry = assets.entries.iter().find(|entry| entry.index == 108);
    match (tongue_entry, locators.tongue.as_ref()) {
        (Some(entry), Some(verts)) if !verts.is_empty() => {
            let tongue_bones: Vec<usize> = entry
                .all
                .iter()
                .filter_map(|name| index_of.get(name.as_str()).copied())
                .collect();
            // 最靠前的点（Blender/SHA 的 y 越小越靠前），x 取 x 极值中点（非对称模式）。
            let front = verts
                .iter()
                .copied()
                .min_by(|a, b| a.y.total_cmp(&b.y))
                .unwrap();
            let x_mid = {
                let max_x = verts
                    .iter()
                    .copied()
                    .max_by(|a, b| a.x.total_cmp(&b.x))
                    .unwrap();
                let min_x = verts
                    .iter()
                    .copied()
                    .min_by(|a, b| a.x.total_cmp(&b.x))
                    .unwrap();
                (max_x.x + min_x.x) * 0.5
            };
            // FaceIt rig_operators.py 274–285 selects extrema before converting to rig space.
            let to_local = classic_scale.map_or(Vec3::ONE, |(_, inverse)| inverse);
            let target = Vec3::new(x_mid, front.y, front.z) * to_local;
            if let Some(&tongue) = index_of.get("tongue") {
                let delta = target - heads[tongue];
                for &bone in &tongue_bones {
                    heads[bone] += delta;
                    tails[bone] += delta;
                    head_source[bone] = "locator:108 (translate)".to_string();
                }
                // 把舌骨链的进深范围缩放到舌头顶点范围（×0.9，源码 new_range *=.9）。
                let bone_max = tongue_bones
                    .iter()
                    .map(|&b| heads[b])
                    .max_by(|a, b| a.y.total_cmp(&b.y));
                let bone_min = tongue_bones
                    .iter()
                    .map(|&b| heads[b])
                    .min_by(|a, b| a.y.total_cmp(&b.y));
                let vert_max = verts
                    .iter()
                    .copied()
                    .max_by(|a, b| a.y.total_cmp(&b.y))
                    .unwrap();
                let vert_min = verts
                    .iter()
                    .copied()
                    .min_by(|a, b| a.y.total_cmp(&b.y))
                    .unwrap();
                let vert_max = vert_max * to_local;
                let vert_min = vert_min * to_local;
                if let (Some(b_max), Some(b_min)) = (bone_max, bone_min) {
                    // rig_operators.py computes with Python floats until each RNA write.
                    let old_range = f64::from(b_max.y) - f64::from(b_min.y);
                    if old_range.abs() > 1e-6 {
                        let new_range = (f64::from(vert_max.y) - f64::from(vert_min.y)) * 0.9;
                        for &bone in &tongue_bones {
                            let old_y = f64::from(heads[bone].y);
                            let new_y = (old_y - f64::from(b_min.y)) * new_range / old_range
                                + f64::from(vert_min.y);
                            let add = new_y - old_y;
                            heads[bone].y = (old_y + add) as f32;
                            tails[bone].y = (f64::from(tails[bone].y) + add) as f32;
                        }
                    } else {
                        warnings.push("舌骨链进深范围退化，跳过范围缩放".to_string());
                    }
                }
            } else {
                warnings.push("骨网里没有 tongue 骨，跳过舌头定位".to_string());
            }
            // 112–115：tail 钉到该条 all[0] 骨的 head。
            for entry in assets
                .entries
                .iter()
                .filter(|entry| (112..=115).contains(&entry.index))
            {
                let Some(first) = entry
                    .all
                    .first()
                    .and_then(|name| index_of.get(name.as_str()))
                else {
                    continue;
                };
                let pos = heads[*first];
                for name in &entry.tail {
                    if let Some(&bone) = index_of.get(name.as_str()) {
                        tails[bone] = pos;
                        tail_source[bone] = format!("locator:{} (tongue chain)", entry.index);
                    }
                }
            }
        }
        (Some(entry), _) => {
            for name in entry.all.iter() {
                if let Some(&bone) = index_of.get(name.as_str()) {
                    removed[bone] = true;
                }
            }
            warnings.push("没有舌头顶点，FaceIt 行为是删除舌骨；已标记 removed".to_string());
        }
        (None, _) => warnings.push("摆骨表缺少 108 舌头条目".to_string()),
    }

    // ---- 5. 循环后的收尾（只影响非变形骨，按源码照做） ------------------------
    // jaw_master.tail = chin.head
    if let (Some(&jaw_master), Some(&chin)) = (index_of.get("jaw_master"), index_of.get("chin")) {
        tails[jaw_master] = heads[chin];
        tail_source[jaw_master] = "post:chin.head".to_string();
    }
    // 102 这组骨的 head.x 对齐到 chin.head.x
    if let Some(entry) = assets.entries.iter().find(|entry| entry.index == 102) {
        if let Some(&chin) = index_of.get("chin") {
            let chin_x = heads[chin].x;
            for name in &entry.all {
                if let Some(&bone) = index_of.get(name.as_str()) {
                    heads[bone].x = chin_x;
                    head_source[bone] = format!("{} (x←chin)", head_source[bone]);
                }
            }
        }
    }

    // ---- 6. 组装 -------------------------------------------------------------
    let bones = assets
        .bones
        .iter()
        .enumerate()
        .map(|(index, bone)| PlacedBone {
            name: bone.name.clone(),
            parent: bone.parent.clone(),
            deform: bone.deform,
            head: heads[index].to_array(),
            tail: tails[index].to_array(),
            head_source: head_source[index].clone(),
            tail_source: tail_source[index].clone(),
            removed: removed[index],
        })
        .collect();

    Ok(PlacedRig {
        bones,
        similarity,
        warnings,
        rejected_landmarks,
        fit_residuals,
    })
}

fn bone_head(heads: &[Vec3], index_of: &HashMap<&str, usize>, name: &str) -> Option<Vec3> {
    index_of.get(name).map(|&index| heads[index])
}

fn median_of(heads: &[Vec3], index_of: &HashMap<&str, usize>, names: &[&str]) -> Option<Vec3> {
    let points: Vec<Vec3> = names
        .iter()
        .filter_map(|name| bone_head(heads, index_of, name))
        .collect();
    if points.is_empty() {
        return None;
    }
    Some(points.iter().sum::<Vec3>() / points.len() as f32)
}

impl LocatorInputs {
    /// FaceIt GEO locators in model space, before transforming into the edit rig.
    pub fn teeth_centers(&self) -> [Option<Vec3>; 2] {
        [&self.upper_teeth, &self.lower_teeth].map(|v| {
            v.as_deref().filter(|p| !p.is_empty()).map(teeth_target)
        })
    }
}

#[test]
fn teeth_bounds_keep_first_depth_extremes() {
    let points = vec![
        Vec3::new(-2., 1., 4.),
        Vec3::new(4., 1., 8.),
        Vec3::new(0., -1., 2.),
        Vec3::new(1., -1., 5.),
    ];
    let input = LocatorInputs {
        upper_teeth: Some(points),
        lower_teeth: Some(vec![]),
        ..Default::default()
    };
    assert_eq!(input.teeth_centers(), [Some(Vec3::new(1., 0., 3.)), None]);
}

/// FaceIt 的牙齿定位：进深（y）极值两点取中点，x 再取 x 极值中点（非对称模式）。
fn teeth_target(verts: &[Vec3]) -> Vec3 {
    // rig_utils.get_bounds_from_locations uses Python max/min (first tie wins).
    let mut hi = verts[0];
    let mut lo = hi;
    let (mut left, mut right) = (hi.x, hi.x);
    for &p in &verts[1..] {
        if p.y > hi.y {
            hi = p;
        }
        if p.y < lo.y {
            lo = p;
        }
        left = left.min(p.x);
        right = right.max(p.x);
    }
    let mut target = (hi.as_dvec3() + lo.as_dvec3()) * 0.5;
    target.x = (f64::from(left) + f64::from(right)) * 0.5;
    target.as_vec3()
}

// ---- 报表 --------------------------------------------------------------------

pub fn format_report(rig: &PlacedRig) -> String {
    let mut out = String::new();
    let s = &rig.similarity;
    let angle = s.in_plane_rotation_deg;
    out.push_str(&format!(
        "FaceIt rig placement: {} bones ({} deform, {} removed)\n",
        rig.bones.len(),
        rig.bones.iter().filter(|bone| bone.deform).count(),
        rig.bones.iter().filter(|bone| bone.removed).count(),
    ));
    out.push_str(&format!(
        "similarity (frontal plane): scale={:.5}  in-plane rotation={:.3}°  translation=({:+.4},{:+.4},{:+.4})  pairs={}  rms={:.5}\n",
        s.scale,
        angle,
        s.translation[0],
        s.translation[1],
        s.translation[2],
        s.pairs,
        s.rms,
    ));
    if !rig.fit_residuals.is_empty() {
        let worst: Vec<String> = rig
            .fit_residuals
            .iter()
            .take(5)
            .map(|(name, distance)| format!("{name} {distance:.4}"))
            .collect();
        out.push_str(&format!("fit worst residuals: {}\n", worst.join(", ")));
    }
    for warning in &rig.warnings {
        out.push_str(&format!("  ! {warning}\n"));
    }
    out.push_str("  deform bones (head source → head, tail source → tail):\n");
    for bone in rig.deform_bones() {
        out.push_str(&format!(
            "  {:<24} {:<22} ({:+.4},{:+.4},{:+.4})  {:<22} ({:+.4},{:+.4},{:+.4})\n",
            bone.name,
            bone.head_source,
            bone.head[0],
            bone.head[1],
            bone.head[2],
            bone.tail_source,
            bone.tail[0],
            bone.tail[1],
            bone.tail[2],
        ));
    }
    out
}

// ---- 测试 --------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// 相似变换必须能从带噪声的数据里还原出已知的 s·R·t。
    #[test]
    fn similarity_fit_recovers_known_transform() {
        let rotation = Quat::from_rotation_y(0.35) * Quat::from_rotation_x(-0.2);
        let scale = 6.75_f32;
        let translation = Vec3::new(0.01, -0.32, 5.91);
        let sources = [
            Vec3::new(0.0, 0.11, 0.04),
            Vec3::new(0.05, -0.01, 0.22),
            Vec3::new(-0.07, 0.02, 0.15),
            Vec3::new(0.09, 0.08, 0.07),
            Vec3::new(-0.02, -0.05, 0.26),
            Vec3::new(0.03, 0.0, 0.1),
        ];
        let pairs: Vec<(Vec3, Vec3)> = sources
            .iter()
            .map(|src| (*src, rotation * *src * scale + translation))
            .collect();
        let (fit_scale, fit_rotation, fit_translation, rms) = fit_similarity_3d(&pairs).unwrap();
        assert!((fit_scale - scale).abs() < 1e-4, "scale {fit_scale}");
        assert!(rms < 1e-5, "rms {rms}");
        assert!(
            (fit_rotation.dot(rotation)).abs() > 0.99999,
            "rotation mismatch"
        );
        assert!(fit_translation.distance(translation) < 1e-4);
    }

    /// 反射（左右镜像）不是合法解：拟合必须给出纯旋转。
    #[test]
    fn similarity_fit_never_reflects() {
        let sources = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 1.0, 1.0),
        ];
        // 目标 = 镜像（x 取反），纯旋转拟合无法精确命中，但 det 必须是 +1。
        let pairs: Vec<(Vec3, Vec3)> = sources
            .iter()
            .map(|s| (*s, Vec3::new(-s.x, s.y, s.z)))
            .collect();
        let (_, rotation, _, _) = fit_similarity_3d(&pairs).unwrap();
        let det = glam::Mat3::from_quat(rotation).determinant();
        assert!((det - 1.0).abs() < 1e-4, "det {det}");
    }

    /// 用「参考遮罩布局 + 凸面深度」造一张像人脸的输入，摆骨后每根 DEF 骨的 head
    /// 必须精确落在它最终的落点上，且 90 根变形骨一根不少。
    ///
    /// 深度用中心最靠前的抛物面模拟人脸（地标深度集中在正面），这样才不会被可用性
    /// 闸门当成离群点拒掉；也正因为如此，这里**不**断言拟合比例——参考遮罩与参考
    /// 骨网本身比例就不一致（见模块文档）。
    #[test]
    fn placement_pins_every_deform_bone_head() {
        let assets = FaceItAssets::load().unwrap();
        let mirror_pairs = crate::face::faceit::mirror_pairs();
        let rotation = Quat::from_rotation_z(0.05);
        let scale = 0.45_f32;
        let translation = Vec3::new(0.006, -0.31, 5.93);
        let transform = |point: Vec3| rotation * point * scale + translation;

        // 遮罩是平面（y=0）的正面轮廓；按到中心的归一化半径给一个凸面深度。
        let center_z = assets
            .reference_landmarks()
            .iter()
            .map(|p| p.z)
            .sum::<f32>()
            / assets.reference_landmarks().len() as f32;
        let landmarks: Vec<Option<Vec3>> = assets
            .reference_landmarks()
            .iter()
            .map(|point| {
                let radius =
                    ((point.x / 0.72).powi(2) + ((point.z - center_z) / 0.8).powi(2)).sqrt();
                let depth = -0.5 * (1.0 - radius * radius).max(0.0);
                Some(transform(Vec3::new(point.x, depth, point.z)))
            })
            .collect();

        let locators = LocatorInputs {
            automatic_centers: [None; 4],
            jaw_pivot: None,
            upper_locator: None,
            lower_locator: None,
            eye_pivot_l: Some(transform(Vec3::new(0.04, -0.21, 0.15))),
            eye_pivot_r: Some(transform(Vec3::new(-0.04, -0.21, 0.15))),
            upper_teeth: Some(vec![
                transform(Vec3::new(0.02, -0.05, 0.08)),
                transform(Vec3::new(-0.02, -0.03, 0.09)),
            ]),
            lower_teeth: Some(vec![
                transform(Vec3::new(0.02, -0.06, 0.05)),
                transform(Vec3::new(-0.02, -0.04, 0.06)),
            ]),
            tongue: Some(vec![
                transform(Vec3::new(0.0, -0.09, 0.05)),
                transform(Vec3::new(0.01, -0.02, 0.04)),
            ]),
        };

        let rig = place_with(&assets, &landmarks, &locators, &mirror_pairs).unwrap();
        assert!(rig.similarity.pairs >= 70, "pairs {}", rig.similarity.pairs);
        assert!(rig.warnings.is_empty(), "warnings: {:?}", rig.warnings);
        assert_eq!(rig.deform_bones().len(), 90, "变形骨应全部保留");

        // 每根 DEF 骨的 head 必须等于它最后一条 head/all 条目的地标（或定位器）目标。
        let mut last_target: HashMap<&str, Option<Vec3>> = HashMap::new();
        for entry in &assets.entries {
            let target = match entry.index {
                0..=99 => landmarks[entry.index as usize],
                101 => locators.eye_pivot_l,
                111 => locators.eye_pivot_r,
                102 | 109 => None, // 依赖 jaw.L/R 的当前 head，单独校验
                103 | 104 | 105 => None,
                106 => locators
                    .upper_teeth
                    .as_ref()
                    .map(|verts| teeth_target(verts)),
                107 => locators
                    .lower_teeth
                    .as_ref()
                    .map(|verts| teeth_target(verts)),
                _ => continue,
            };
            for name in entry.head.iter().chain(entry.all.iter()) {
                last_target.insert(name.as_str(), target);
            }
        }
        let mut offenders = Vec::new();
        for bone in rig.deform_bones() {
            let Some(target) = last_target.get(bone.name.as_str()) else {
                continue;
            };
            let Some(target) = target else { continue };
            let head = Vec3::from_array(bone.head);
            if head.distance(*target) > 1e-5 {
                offenders.push(format!(
                    "{} head {:?} != target {:?}",
                    bone.name, head, target
                ));
            }
        }
        assert!(
            offenders.is_empty(),
            "head 未钉在目标上：\n{}",
            offenders.join("\n")
        );

        // Only 102 follows Jaw Pivot. 109 stays at the midpoint.
        let mut manual = locators;
        let jaw = Vec3::from(rig.bone("jaw_master").unwrap().head) - Vec3::Z * 0.01;
        manual.jaw_pivot = Some(jaw);
        manual.upper_locator = Some(jaw + Vec3::Y * 0.03);
        manual.lower_locator = Some(jaw + Vec3::Y * 0.04);
        let placed = place_with(&assets, &landmarks, &manual, &mirror_pairs).unwrap();
        for (name, target) in [
            ("jaw_master", manual.jaw_pivot),
            ("DEF-teeth.T", manual.upper_locator),
            ("DEF-teeth.B", manual.lower_locator),
        ] {
            assert!(Vec3::from(placed.bone(name).unwrap().head).distance(target.unwrap()) < 1e-6);
        }
        for name in ["DEF-face", "MCH-eyes_parent", "DEF-jaw", "jaw.L", "jaw.R"] {
            assert_eq!(placed.bone(name).unwrap().head, rig.bone(name).unwrap().head);
        }

        // 唯一一对相连骨必须满足 子.head == 父.tail。
        let parent = rig.bone("DEF_forhead_01.L").unwrap();
        let child = rig.bone("DEF_forhead_02.L").unwrap();
        assert!(
            Vec3::from_array(parent.tail).distance(Vec3::from_array(child.head)) < 1e-5,
            "相连骨脱开"
        );
    }

    /// 可用性闸门：深度穿到后脑的点必须被拒，且不影响其余点。
    #[test]
    fn usability_gate_rejects_depth_outliers() {
        let mut landmarks: Vec<Option<Vec3>> = (0..LANDMARK_COUNT)
            .map(|index| {
                Some(Vec3::new(
                    index as f32 * 0.01,
                    -0.34 + (index % 5) as f32 * 0.01,
                    5.9,
                ))
            })
            .collect();
        landmarks[41] = Some(Vec3::new(0.3, 0.11, 5.9)); // 穿到后脑
        landmarks[42] = Some(Vec3::new(-0.3, 0.13, 5.9));
        landmarks[7] = None; // 本来就缺
        let (filtered, rejected) = usable_landmarks(&landmarks);
        let rejected_indices: Vec<usize> = rejected.iter().map(|(index, _)| *index).collect();
        assert_eq!(rejected_indices, vec![41, 42], "rejected: {rejected:?}");
        assert!(filtered[41].is_none() && filtered[42].is_none());
        assert!(filtered[7].is_none());
        assert!(filtered[0].is_some());
    }

    /// 缺牙齿/舌头时必须标记 removed，且不牵连其他骨。
    #[test]
    fn missing_teeth_and_tongue_mark_bones_removed() {
        let assets = FaceItAssets::load().unwrap();
        let mirror_pairs = crate::face::faceit::mirror_pairs();
        let landmarks: Vec<Option<Vec3>> = assets
            .reference_landmarks()
            .iter()
            .map(|point| {
                Some(Vec3::new(
                    point.x * 7.0,
                    point.y * 7.0 - 0.3,
                    point.z * 7.0 + 5.9,
                ))
            })
            .collect();
        let rig = place_with(
            &assets,
            &landmarks,
            &LocatorInputs::default(),
            &mirror_pairs,
        )
        .unwrap();
        let removed: Vec<&str> = rig
            .bones
            .iter()
            .filter(|bone| bone.removed)
            .map(|bone| bone.name.as_str())
            .collect();
        assert!(
            removed.contains(&"DEF-teeth.T"),
            "上牙骨应被标记 removed：{removed:?}"
        );
        assert!(
            removed.contains(&"DEF-teeth.B"),
            "下牙骨应被标记 removed：{removed:?}"
        );
        assert!(
            removed.contains(&"DEF-tongue"),
            "舌骨应被标记 removed：{removed:?}"
        );
        assert!(!rig.warnings.is_empty());
        // 眼球枢轴缺失只警告，不删骨。
        assert!(!removed.contains(&"DEF_eye.L"));
    }
}
