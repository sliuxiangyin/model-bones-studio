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

mod similarity;
pub use similarity::{fit_frontal, fit_frontal_robust, fit_similarity_3d};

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
mod tests;
