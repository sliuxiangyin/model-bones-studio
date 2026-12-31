//! 角色资产：从 GLB 读取蒙皮网格、材质贴图、节点层级、动画片段并识别人形骨架。
//!
//! 读取只依赖 glTF 通道本身，不绑定某个固定资产：
//! - 骨架按 rig.rs 识别成标准角色，必要时用 rig_overrides 覆盖；
//! - 片段通过名称选择（Idle 类与 Walk 类），不可用时给出明确错误；
//! - 非米制资产按目标身高统一缩放，行走速度由片段支撑脚速度估计。

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use glam::{Mat4, Quat, Vec3, Vec4};

use super::{
    clip,
    rig::{HumanoidRig, HumanoidRole, RigOverrides},
};

/// 场景中角色的默认目标身高（米）。
pub const DEFAULT_TARGET_HEIGHT_M: f32 = 1.75;
/// 基础色贴图解码后的最大边长（超过时等比缩小，避免 8K 贴图拖慢加载）。
pub const MAX_TEXTURE_SIZE: u32 = 1024;
/// 蒙皮调色板能容纳的最大关节数（与渲染 uniform 数组长度一致）。
pub const MAX_JOINTS: usize = 128;
/// 单个蒙皮顶点的字节数：位置 12 + 法线 12 + UV 8 + 关节 16 + 权重 16。
pub const SKINNED_VERTEX_BYTES: usize = 64;

/// 节点本地变换（TRS）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalTrs {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for LocalTrs {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

impl LocalTrs {
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
}

/// glTF 节点的静止信息：父节点下标与本地 TRS、静止世界矩阵。
#[derive(Debug, Clone, PartialEq)]
pub struct NodeRest {
    pub name: String,
    pub parent: Option<usize>,
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    /// 静止姿态下在资产空间的世界矩阵。
    pub world: Mat4,
}

impl NodeRest {
    pub fn local(&self) -> LocalTrs {
        LocalTrs {
            translation: self.translation,
            rotation: self.rotation,
            scale: self.scale,
        }
    }
}

/// 动画通道属性。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackProperty {
    Translation,
    Rotation,
    Scale,
}

impl TrackProperty {
    /// 每个关键帧的分量数：平移/缩放 3，旋转 4。
    pub fn stride(self) -> usize {
        match self {
            TrackProperty::Translation | TrackProperty::Scale => 3,
            TrackProperty::Rotation => 4,
        }
    }
}

/// 单条动画通道：目标节点、属性、关键帧时间与按分量紧密排列的值。
#[derive(Debug, Clone, PartialEq)]
pub struct ClipTrack {
    pub node: usize,
    pub property: TrackProperty,
    pub times: Vec<f32>,
    /// 长度 = times.len() × stride。
    pub values: Vec<f32>,
    /// STEP 采样：取前一关键帧。
    pub step: bool,
}

/// 一个动画片段。
#[derive(Debug, Clone, PartialEq)]
pub struct AnimationClip {
    pub name: String,
    pub duration: f32,
    pub tracks: Vec<ClipTrack>,
    pub channels_total: usize,
    pub skipped_channels: usize,
    pub cubic_channels: usize,
}

/// 一个蒙皮顶点的 CPU 数据。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinnedVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// 调色板下标（已合并多蒙皮偏移；按 f32 存储以对齐 GPU 顶点属性）。
    pub joints: [f32; 4],
    /// 归一化权重，和为 1。
    pub weights: [f32; 4],
}

impl SkinnedVertex {
    /// 按 56 字节定长格式写入字节缓冲（小端）。
    pub fn write_bytes(&self, out: &mut Vec<u8>) {
        for value in self.position {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for value in self.normal {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for value in self.uv {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for value in self.joints {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for value in self.weights {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
}

/// 一个蒙皮图元。
#[derive(Debug, Clone, PartialEq)]
pub struct SkinnedPrimitive {
    pub material: Option<usize>,
    pub vertices: Vec<SkinnedVertex>,
    pub indices: Vec<u32>,
}

/// 角色材质（基础色 + 金属粗糙度）。
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterMaterial {
    pub name: Option<String>,
    pub base_color_factor: [f32; 4],
    pub base_color_texture: Option<usize>,
    pub metallic_factor: f32,
    pub roughness_factor: f32,
    pub double_sided: bool,
}

/// 已解码的基础色贴图（RGBA8，最长边不超过 MAX_TEXTURE_SIZE）。
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterTexture {
    pub name: Option<String>,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 加载选项：角色替换接口都从这里进入。
#[derive(Debug, Clone, Default)]
pub struct LoadOptions {
    /// 目标身高（米）；None 用 DEFAULT_TARGET_HEIGHT_M。
    pub target_height_m: Option<f32>,
    /// 角色名到骨骼节点名/下标的显式覆盖表。
    pub rig_overrides: RigOverrides,
    /// 待机片段名；None 自动选择。
    pub idle_clip: Option<String>,
    /// 行走片段名；None 自动选择。
    pub walk_clip: Option<String>,
    /// 行走速度覆盖（米/秒，世界单位）；None 从片段估计。
    pub walk_speed_override_mps: Option<f32>,
}

/// 角色资产摘要，用于报告与诊断。
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterSummary {
    pub name: String,
    pub path: String,
    pub bytes: usize,
    pub nodes: usize,
    pub joints: usize,
    pub primitives: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub materials: usize,
    pub textures: usize,
    pub images_in_file: usize,
    pub clips: usize,
    pub idle_clip: Option<String>,
    pub walk_clip: String,
    pub idle_duration: f32,
    pub walk_duration: f32,
    pub rig_roles: Vec<String>,
    pub rig_missing_optional: Vec<String>,
    pub native_height: f32,
    pub model_scale: f32,
    pub height_world: f32,
    pub walk_speed_native: f32,
    pub walk_speed_world: f32,
    pub walk_speed_estimated: bool,
    pub walk_support_fraction: f32,
    pub walk_speed_overridden: bool,
    pub head_anchor_source: String,
    pub head_height_world: f32,
    pub skipped_channels: usize,
    pub cubic_channels: usize,
    pub unskinned_meshes_ignored: usize,
}

impl CharacterSummary {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "path": self.path,
            "bytes": self.bytes,
            "nodes": self.nodes,
            "joints": self.joints,
            "primitives": self.primitives,
            "vertices": self.vertices,
            "triangles": self.triangles,
            "materials": self.materials,
            "textures": self.textures,
            "images_in_file": self.images_in_file,
            "clips": self.clips,
            "idle_clip": self.idle_clip,
            "walk_clip": self.walk_clip,
            "idle_duration_s": self.idle_duration,
            "walk_duration_s": self.walk_duration,
            "rig_roles": self.rig_roles,
            "rig_missing_optional": self.rig_missing_optional,
            "native_height": self.native_height,
            "model_scale": self.model_scale,
            "height_world_m": self.height_world,
            "walk_speed_native": self.walk_speed_native,
            "walk_speed_world_mps": self.walk_speed_world,
            "walk_speed_estimated": self.walk_speed_estimated,
            "walk_support_fraction": self.walk_support_fraction,
            "walk_speed_overridden": self.walk_speed_overridden,
            "head_anchor_source": self.head_anchor_source,
            "head_height_world_m": self.head_height_world,
            "skipped_channels": self.skipped_channels,
            "cubic_channels": self.cubic_channels,
            "unskinned_meshes_ignored": self.unskinned_meshes_ignored,
        })
    }
}

/// 带骨骼角色资产。
pub struct CharacterAsset {
    pub path: PathBuf,
    pub file_bytes: usize,
    pub images_in_file: usize,
    pub nodes: Vec<NodeRest>,
    /// 调色板关节对应的节点下标（按蒙皮顺序合并）。
    pub joint_nodes: Vec<usize>,
    /// 与 joint_nodes 一一对应的逆绑定矩阵。
    pub inverse_bind: Vec<Mat4>,
    pub primitives: Vec<SkinnedPrimitive>,
    pub materials: Vec<CharacterMaterial>,
    pub textures: Vec<CharacterTexture>,
    pub clips: Vec<AnimationClip>,
    pub rig: HumanoidRig,
    pub idle_clip: Option<usize>,
    pub walk_clip: usize,
    pub native_height: f32,
    pub model_scale: f32,
    /// 静止姿态整个网格的最低点（原生单位），用于把脚底对齐世界地面 y=0。
    pub rest_min_y: f32,
    pub walk_speed_native: f32,
    pub walk_speed_world: f32,
    pub walk_speed_estimated: bool,
    pub walk_support_fraction: f32,
    pub walk_speed_overridden: bool,
    pub head_anchor_source: &'static str,
    /// 头顶锚点、脸部中心、头顶中心在头骨节点本地空间中的位置。
    pub head_local_center: Vec3,
    pub head_local_face: Vec3,
    pub head_local_top: Vec3,
    pub head_height_native: f32,
    pub skipped_channels: usize,
    pub cubic_channels: usize,
    pub unskinned_meshes_ignored: usize,
}

impl CharacterAsset {
    /// 仓库内默认测试数字人的路径（相对 crate 根目录，不依赖进程当前目录）。
    pub fn default_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets/characters/mannequin/AnimationLibrary.glb")
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        Self::load_with_options(path.as_ref(), &LoadOptions::default())
    }

    pub fn load_with_options(path: &Path, options: &LoadOptions) -> Result<Self> {
        let file_bytes = fs::metadata(path)
            .with_context(|| format!("读取角色资产信息失败：{}", path.display()))?
            .len() as usize;
        let gltf = gltf::Gltf::open(path)
            .with_context(|| format!("无法打开角色 GLB：{}", path.display()))?;
        let document = gltf.document;
        let base = path.parent();
        let buffers = gltf::import_buffers(&document, base, gltf.blob)
            .with_context(|| format!("读取角色 GLB 缓冲失败：{}", path.display()))?;

        // 节点层级与本地变换。
        let node_count = document.nodes().len();
        let mut parents: Vec<Option<usize>> = vec![None; node_count];
        for node in document.nodes() {
            for child in node.children() {
                parents[child.index()] = Some(node.index());
            }
        }
        let mut nodes: Vec<NodeRest> = Vec::with_capacity(node_count);
        for node in document.nodes() {
            let transform = read_node_transform(&node);
            nodes.push(NodeRest {
                name: node
                    .name()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("node_{}", node.index())),
                parent: parents[node.index()],
                translation: transform.translation,
                rotation: transform.rotation,
                scale: transform.scale,
                world: Mat4::IDENTITY,
            });
        }
        let rest_locals: Vec<LocalTrs> = nodes.iter().map(NodeRest::local).collect();
        let rest_worlds = clip::compute_world(&parents, &rest_locals);
        for (node, world) in nodes.iter_mut().zip(rest_worlds.iter()) {
            node.world = *world;
        }

        // 蒙皮：合并多 skin 的关节到统一的调色板偏移。
        let mut joint_nodes: Vec<usize> = Vec::new();
        let mut inverse_bind: Vec<Mat4> = Vec::new();
        let mut skin_ranges: Vec<(usize, usize)> = Vec::new();
        for skin in document.skins() {
            let reader = skin.reader(|b| buffers.get(b.index()).map(|d| d.0.as_slice()));
            let joints: Vec<usize> = skin.joints().map(|node| node.index()).collect();
            ensure!(
                !joints.is_empty(),
                "角色资产 {} 的蒙皮没有关节",
                path.display()
            );
            let ibm: Vec<Mat4> = match reader.read_inverse_bind_matrices() {
                Some(iter) => iter
                    .map(|columns| {
                        Mat4::from_cols(
                            Vec4::from_array(columns[0]),
                            Vec4::from_array(columns[1]),
                            Vec4::from_array(columns[2]),
                            Vec4::from_array(columns[3]),
                        )
                    })
                    .collect(),
                None => vec![Mat4::IDENTITY; joints.len()],
            };
            ensure!(
                ibm.len() == joints.len(),
                "蒙皮关节数 {} 与逆绑定矩阵数 {} 不一致",
                joints.len(),
                ibm.len()
            );
            let offset = joint_nodes.len();
            ensure!(
                offset + joints.len() <= MAX_JOINTS,
                "角色关节总数超过上限 {MAX_JOINTS}（当前蒙皮引入 {} 个）",
                joints.len()
            );
            joint_nodes.extend(joints.iter().copied());
            inverse_bind.extend(ibm);
            skin_ranges.push((offset, joints.len()));
        }
        ensure!(
            !joint_nodes.is_empty(),
            "角色资产 {} 没有蒙皮骨架（skins 为空），无法驱动骨骼动画",
            path.display()
        );

        // 人形角色映射。
        let rig = HumanoidRig::detect_with_overrides(&nodes, &joint_nodes, &options.rig_overrides)
            .with_context(|| format!("识别角色骨架失败：{}", path.display()))?;

        // 蒙皮网格。
        let mut primitives: Vec<SkinnedPrimitive> = Vec::new();
        let mut unskinned_meshes_ignored = 0usize;
        for node in document.nodes() {
            let Some(mesh) = node.mesh() else {
                continue;
            };
            let Some(skin) = node.skin() else {
                unskinned_meshes_ignored += 1;
                continue;
            };
            let Some(&(offset, joint_count)) = skin_ranges.get(skin.index()) else {
                bail!("节点 {} 引用了不存在的蒙皮 {}", node.index(), skin.index());
            };
            for primitive in mesh.primitives() {
                if primitive.mode() != gltf::mesh::Mode::Triangles {
                    continue;
                }
                let reader = primitive.reader(|b| buffers.get(b.index()).map(|d| d.0.as_slice()));
                let Some(positions) = reader.read_positions() else {
                    continue;
                };
                let positions: Vec<[f32; 3]> = positions.collect();
                if positions.is_empty() {
                    continue;
                }
                let normals: Option<Vec<[f32; 3]>> = reader.read_normals().map(|it| it.collect());
                let uvs: Option<Vec<[f32; 2]>> = reader
                    .read_tex_coords(0)
                    .map(|coords| coords.into_f32().collect());
                let joints: Vec<[u16; 4]> = reader
                    .read_joints(0)
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "角色资产 {} 的网格缺少 JOINTS_0 蒙皮属性",
                            path.display()
                        )
                    })?
                    .into_u16()
                    .collect();
                let weights: Vec<[f32; 4]> = reader
                    .read_weights(0)
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "角色资产 {} 的网格缺少 WEIGHTS_0 蒙皮属性",
                            path.display()
                        )
                    })?
                    .into_f32()
                    .collect();
                ensure!(
                    joints.len() == positions.len() && weights.len() == positions.len(),
                    "网格蒙皮属性数量与顶点数 {} 不一致",
                    positions.len()
                );
                let indices: Vec<u32> = match reader.read_indices() {
                    Some(indices) => indices.into_u32().collect(),
                    None => (0..positions.len() as u32).collect(),
                };
                let normals = match normals {
                    Some(normals) if normals.len() == positions.len() => normals,
                    _ => compute_normals(&positions, &indices),
                };
                let uvs = match uvs {
                    Some(uvs) if uvs.len() == positions.len() => uvs,
                    _ => vec![[0.0, 0.0]; positions.len()],
                };
                let mut vertices = Vec::with_capacity(positions.len());
                for index in 0..positions.len() {
                    let mut weights = sanitize_weights(weights[index]);
                    let joints_raw = joints[index];
                    let mut remapped = [0.0f32; 4];
                    for slot in 0..4 {
                        let local = joints_raw[slot] as usize;
                        ensure!(
                            local < joint_count,
                            "顶点 {index} 的关节下标 {local} 超出蒙皮关节数 {joint_count}"
                        );
                        remapped[slot] = (offset + local) as f32;
                    }
                    if weights.iter().sum::<f32>() <= 1e-8 {
                        weights = [1.0, 0.0, 0.0, 0.0];
                        remapped[1] = remapped[0];
                        remapped[2] = remapped[0];
                        remapped[3] = remapped[0];
                    }
                    vertices.push(SkinnedVertex {
                        position: positions[index],
                        normal: normals[index],
                        uv: uvs[index],
                        joints: remapped,
                        weights,
                    });
                }
                primitives.push(SkinnedPrimitive {
                    material: primitive.material().index(),
                    vertices,
                    indices,
                });
            }
        }
        ensure!(
            !primitives.is_empty(),
            "角色资产 {} 没有可绘制的蒙皮三角形网格",
            path.display()
        );

        // 材质与基础色贴图（仅解码基础色引用到的图像）。
        let mut materials: Vec<CharacterMaterial> = Vec::new();
        let mut textures: Vec<CharacterTexture> = Vec::new();
        let mut decoded_images: HashMap<usize, usize> = HashMap::new();
        for material in document.materials() {
            let pbr = material.pbr_metallic_roughness();
            let mut base_color_texture = None;
            if let Some(info) = pbr.base_color_texture() {
                let image_index = info.texture().source().index();
                if !decoded_images.contains_key(&image_index) {
                    let image = document.images().nth(image_index).ok_or_else(|| {
                        anyhow::anyhow!("材质引用了不存在的贴图图像 {image_index}")
                    })?;
                    let texture = decode_texture(&image, &buffers, base)
                        .with_context(|| format!("解码基础色贴图 {image_index} 失败"))?;
                    decoded_images.insert(image_index, textures.len());
                    textures.push(texture);
                }
                base_color_texture = decoded_images.get(&image_index).copied();
            }
            materials.push(CharacterMaterial {
                name: material.name().map(str::to_string),
                base_color_factor: pbr.base_color_factor(),
                base_color_texture,
                metallic_factor: pbr.metallic_factor(),
                roughness_factor: pbr.roughness_factor(),
                double_sided: material.double_sided(),
            });
        }
        let images_in_file = document.images().len();

        // 动画片段。
        let mut clips: Vec<AnimationClip> = Vec::new();
        let mut skipped_channels = 0usize;
        let mut cubic_channels = 0usize;
        for (clip_index, animation) in document.animations().enumerate() {
            let name = animation
                .name()
                .map(str::to_string)
                .unwrap_or_else(|| format!("clip_{clip_index}"));
            let mut tracks = Vec::new();
            let mut duration = 0.0f32;
            let mut channels_total = 0usize;
            let mut clip_skipped = 0usize;
            let mut clip_cubic = 0usize;
            for channel in animation.channels() {
                channels_total += 1;
                let target = channel.target();
                let node = target.node().index();
                let property = match target.property() {
                    gltf::animation::Property::Translation => TrackProperty::Translation,
                    gltf::animation::Property::Rotation => TrackProperty::Rotation,
                    gltf::animation::Property::Scale => TrackProperty::Scale,
                    gltf::animation::Property::MorphTargetWeights => {
                        clip_skipped += 1;
                        skipped_channels += 1;
                        continue;
                    }
                };
                if node >= nodes.len() {
                    clip_skipped += 1;
                    skipped_channels += 1;
                    continue;
                }
                let reader =
                    channel.reader(|b| buffers.get(b.index()).map(|d| d.0.as_slice()));
                let Some(inputs) = reader.read_inputs() else {
                    clip_skipped += 1;
                    skipped_channels += 1;
                    continue;
                };
                let times: Vec<f32> = inputs.collect();
                let interpolation = channel.sampler().interpolation();
                let step = matches!(interpolation, gltf::animation::Interpolation::Step);
                let cubic = matches!(interpolation, gltf::animation::Interpolation::CubicSpline);
                let raw_values: Vec<f32> = match reader.read_outputs() {
                    Some(gltf::animation::util::ReadOutputs::Translations(values)) => {
                        values.flatten().collect()
                    }
                    Some(gltf::animation::util::ReadOutputs::Rotations(values)) => {
                        values.into_f32().flatten().collect()
                    }
                    Some(gltf::animation::util::ReadOutputs::Scales(values)) => {
                        values.flatten().collect()
                    }
                    _ => {
                        clip_skipped += 1;
                        skipped_channels += 1;
                        continue;
                    }
                };
                if times.is_empty() {
                    clip_skipped += 1;
                    skipped_channels += 1;
                    continue;
                }
                let stride = property.stride();
                let values = if cubic {
                    clip_cubic += 1;
                    cubic_channels += 1;
                    if raw_values.len() != times.len() * 3 * stride {
                        clip_skipped += 1;
                        skipped_channels += 1;
                        continue;
                    }
                    // 三次样条输出含入切线/值/出切线三组，这里取中间的关键值按线性采样。
                    let mut dense = Vec::with_capacity(times.len() * stride);
                    for key in 0..times.len() {
                        let start = (key * 3 + 1) * stride;
                        dense.extend_from_slice(&raw_values[start..start + stride]);
                    }
                    dense
                } else {
                    if raw_values.len() != times.len() * stride {
                        clip_skipped += 1;
                        skipped_channels += 1;
                        continue;
                    }
                    raw_values
                };
                duration = duration.max(times.last().copied().unwrap_or(0.0));
                tracks.push(ClipTrack {
                    node,
                    property,
                    times,
                    values,
                    step,
                });
            }
            clips.push(AnimationClip {
                name,
                duration,
                tracks,
                channels_total,
                skipped_channels: clip_skipped,
                cubic_channels: clip_cubic,
            });
        }

        // 选择待机与行走片段。
        let walk_clip = resolve_clip(
            &clips,
            options.walk_clip.as_deref(),
            &["Walk_Loop", "Walk", "walk_loop", "walk"],
            &["walk"],
            &["back", "backward", "left", "right", "strafe", "jog", "run", "sprint", "formal"],
            "行走",
        )?;
        let idle_clip = resolve_idle_clip(&clips, options.idle_clip.as_deref())?;

        // 静止姿态包围盒与头部锚点（静止姿态蒙皮一次）。
        let rest_palette: Vec<Mat4> = joint_nodes
            .iter()
            .zip(inverse_bind.iter())
            .map(|(&node, inverse_bind)| rest_worlds[node] * *inverse_bind)
            .collect();
        let head_node = rig.node(HumanoidRole::Head);
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        let mut head_min = Vec3::splat(f32::INFINITY);
        let mut head_max = Vec3::splat(f32::NEG_INFINITY);
        let mut head_vertex_count = 0usize;
        for primitive in &primitives {
            for vertex in &primitive.vertices {
                let position = Vec3::from_array(vertex.position);
                let mut skinned = Vec3::ZERO;
                let mut head_weight = 0.0f32;
                for slot in 0..4 {
                    let weight = vertex.weights[slot];
                    if weight <= 0.0 {
                        continue;
                    }
                    let joint = vertex.joints[slot] as usize;
                    let matrix = rest_palette
                        .get(joint)
                        .copied()
                        .unwrap_or(Mat4::IDENTITY);
                    skinned += (matrix * position.extend(1.0)).truncate() * weight;
                    if head_node == Some(joint_nodes[joint]) {
                        head_weight += weight;
                    }
                }
                min = min.min(skinned);
                max = max.max(skinned);
                if head_weight > 0.5 {
                    head_min = head_min.min(skinned);
                    head_max = head_max.max(skinned);
                    head_vertex_count += 1;
                }
            }
        }
        ensure!(
            min.is_finite() && max.is_finite(),
            "角色资产 {} 的静止姿态包围盒无效",
            path.display()
        );
        let native_height = max.y - min.y;
        ensure!(
            native_height > 1e-4,
            "角色资产 {} 的身高无效（{native_height}）",
            path.display()
        );
        let target_height = options.target_height_m.unwrap_or(DEFAULT_TARGET_HEIGHT_M);
        ensure!(
            target_height.is_finite() && (0.2..=4.0).contains(&target_height),
            "目标身高必须在 0.2 到 4 米之间，收到 {target_height}"
        );
        let model_scale = target_height / native_height;

        let head_height_native;
        let (head_center_asset, head_face_asset, head_top_asset, head_anchor_source);
        let mesh_head_valid = head_node.is_some()
            && head_vertex_count >= 5
            && head_max.y - head_min.y > 0.02 * native_height
            && head_max.x - head_min.x > 0.01 * native_height;
        if mesh_head_valid {
            let center = (head_min + head_max) * 0.5;
            let size = head_max - head_min;
            head_height_native = size.y;
            head_center_asset = center;
            head_face_asset = center + Vec3::new(0.0, -0.04 * size.y, 0.30 * size.z);
            head_top_asset = Vec3::new(center.x, head_max.y, center.z);
            head_anchor_source = "mesh_weights";
        } else {
            let node = head_node.ok_or_else(|| {
                anyhow::anyhow!("角色骨架缺少头骨角色，无法确定特写锚点")
            })?;
            let head_world = rest_worlds[node];
            let (_, rotation, _) = head_world.to_scale_rotation_translation();
            let bone = head_world.w_axis.truncate();
            head_height_native = 0.13 * native_height;
            head_center_asset = bone + rotation * Vec3::Y * (0.55 * head_height_native);
            head_face_asset = head_center_asset + rotation * Vec3::Z * (0.04 * native_height);
            head_top_asset = bone + rotation * Vec3::Y * (1.05 * head_height_native);
            head_anchor_source = "head_bone_fallback";
        }
        let head_local_center = head_local_offset(&rest_worlds, &rig, head_center_asset)?;
        let head_local_face = head_local_offset(&rest_worlds, &rig, head_face_asset)?;
        let head_local_top = head_local_offset(&rest_worlds, &rig, head_top_asset)?;

        // 行走速度：从支撑脚在片段中的后移速度估计。
        let foot_nodes = [
            rig.require(HumanoidRole::LeftFoot)?,
            rig.require(HumanoidRole::RightFoot)?,
        ];
        let estimate = clip::estimate_walk_speed(
            &parents,
            &rest_locals,
            native_height,
            &clips[walk_clip],
            foot_nodes,
        );
        let walk_speed_overridden = options.walk_speed_override_mps.is_some();
        let walk_speed_native = match options.walk_speed_override_mps {
            Some(speed) => {
                ensure!(
                    speed.is_finite() && speed > 0.05 && speed < 8.0,
                    "行走速度覆盖必须在 0.05 到 8 米每秒之间，收到 {speed}"
                );
                speed / model_scale
            }
            None => estimate.speed_native,
        };
        let walk_speed_world = walk_speed_native * model_scale;
        let total_samples = estimate.total_samples.max(1);

        Ok(Self {
            path: path.to_path_buf(),
            file_bytes,
            images_in_file,
            nodes,
            joint_nodes,
            inverse_bind,
            primitives,
            materials,
            textures,
            clips,
            rig,
            idle_clip,
            walk_clip,
            native_height,
            model_scale,
            rest_min_y: min.y,
            walk_speed_native,
            walk_speed_world,
            walk_speed_estimated: estimate.estimated,
            walk_support_fraction: estimate.support_samples as f32 / total_samples as f32,
            walk_speed_overridden,
            head_anchor_source,
            head_local_center,
            head_local_face,
            head_local_top,
            head_height_native,
            skipped_channels,
            cubic_channels,
            unskinned_meshes_ignored,
        })
    }

    /// 节点保留的父节点数组。
    pub fn parents(&self) -> Vec<Option<usize>> {
        self.nodes.iter().map(|node| node.parent).collect()
    }

    pub fn rest_locals(&self) -> Vec<LocalTrs> {
        clip::rest_locals(&self.nodes)
    }

    pub fn idle(&self) -> Option<&AnimationClip> {
        self.idle_clip.and_then(|index| self.clips.get(index))
    }

    pub fn walk(&self) -> &AnimationClip {
        &self.clips[self.walk_clip]
    }

    pub fn summary(&self) -> CharacterSummary {
        let vertices: usize = self.primitives.iter().map(|p| p.vertices.len()).sum();
        let triangles: usize = self.primitives.iter().map(|p| p.indices.len() / 3).sum();
        let mut rig_roles: Vec<String> = self
            .rig
            .entries()
            .map(|(role, _)| role.name().to_string())
            .collect();
        rig_roles.sort();
        let rig_missing_optional: Vec<String> = [
            HumanoidRole::Jaw,
            HumanoidRole::LeftShoulder,
            HumanoidRole::RightShoulder,
            HumanoidRole::LeftToe,
            HumanoidRole::RightToe,
        ]
        .into_iter()
        .filter(|role| !self.rig.has(*role))
        .map(|role| role.name().to_string())
        .collect();
        let name = self
            .path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("character")
            .to_string();
        CharacterSummary {
            name,
            path: self.path.display().to_string(),
            bytes: self.file_bytes,
            nodes: self.nodes.len(),
            joints: self.joint_nodes.len(),
            primitives: self.primitives.len(),
            vertices,
            triangles,
            materials: self.materials.len(),
            textures: self.textures.len(),
            images_in_file: self.images_in_file,
            clips: self.clips.len(),
            idle_clip: self.idle().map(|clip| clip.name.clone()),
            walk_clip: self.walk().name.clone(),
            idle_duration: self.idle().map(|clip| clip.duration).unwrap_or(0.0),
            walk_duration: self.walk().duration,
            rig_roles,
            rig_missing_optional,
            native_height: self.native_height,
            model_scale: self.model_scale,
            height_world: self.native_height * self.model_scale,
            walk_speed_native: self.walk_speed_native,
            walk_speed_world: self.walk_speed_world,
            walk_speed_estimated: self.walk_speed_estimated,
            walk_support_fraction: self.walk_support_fraction,
            walk_speed_overridden: self.walk_speed_overridden,
            head_anchor_source: self.head_anchor_source.to_string(),
            head_height_world: self.head_height_native * self.model_scale,
            skipped_channels: self.skipped_channels,
            cubic_channels: self.cubic_channels,
            unskinned_meshes_ignored: self.unskinned_meshes_ignored,
        }
    }
}

/// 把一个资产空间点变换到头骨节点的本地空间。
fn head_local_offset(rest_worlds: &[Mat4], rig: &HumanoidRig, point: Vec3) -> Result<Vec3> {
    let head = rig.require(HumanoidRole::Head)?;
    let world = rest_worlds.get(head).copied().unwrap_or(Mat4::IDENTITY);
    let local = world.inverse() * point.extend(1.0);
    Ok(local.truncate())
}

fn sanitize_weights(weights: [f32; 4]) -> [f32; 4] {
    let mut out = [0.0f32; 4];
    let mut sum = 0.0f32;
    for (slot, slot_out) in out.iter_mut().enumerate() {
        let value = weights[slot];
        if value.is_finite() && value > 0.0 {
            *slot_out = value;
            sum += value;
        }
    }
    if sum > 1e-8 {
        for slot in &mut out {
            *slot /= sum;
        }
    }
    out
}

fn read_node_transform(node: &gltf::Node<'_>) -> LocalTrs {
    match node.transform() {
        gltf::scene::Transform::Matrix { matrix } => {
            // glTF 矩阵按列存储：matrix[i] 是第 i 列。
            let matrix = Mat4::from_cols(
                Vec4::from_array(matrix[0]),
                Vec4::from_array(matrix[1]),
                Vec4::from_array(matrix[2]),
                Vec4::from_array(matrix[3]),
            );
            let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
            LocalTrs {
                translation,
                rotation: normalize_quat(rotation),
                scale,
            }
        }
        gltf::scene::Transform::Decomposed {
            translation,
            rotation,
            scale,
        } => LocalTrs {
            translation: Vec3::from_array(translation),
            rotation: normalize_quat(Quat::from_array(rotation)),
            scale: Vec3::from_array(scale),
        },
    }
}

fn normalize_quat(rotation: Quat) -> Quat {
    if rotation.length_squared() > 1e-12 {
        rotation.normalize()
    } else {
        Quat::IDENTITY
    }
}

fn compute_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut accum = vec![Vec3::ZERO; positions.len()];
    for triangle in indices.chunks_exact(3) {
        let (a, b, c) = (triangle[0] as usize, triangle[1] as usize, triangle[2] as usize);
        if a >= positions.len() || b >= positions.len() || c >= positions.len() {
            continue;
        }
        let pa = Vec3::from_array(positions[a]);
        let pb = Vec3::from_array(positions[b]);
        let pc = Vec3::from_array(positions[c]);
        let face = (pb - pa).cross(pc - pa);
        accum[a] += face;
        accum[b] += face;
        accum[c] += face;
    }
    accum
        .into_iter()
        .map(|normal| {
            normal
                .try_normalize()
                .unwrap_or(Vec3::Y)
                .to_array()
        })
        .collect()
}

fn decode_texture(
    image: &gltf::Image<'_>,
    buffers: &[gltf::buffer::Data],
    base: Option<&Path>,
) -> Result<CharacterTexture> {
    let bytes = match image.source() {
        gltf::image::Source::View { view, .. } => {
            let buffer = buffers
                .get(view.buffer().index())
                .ok_or_else(|| anyhow::anyhow!("贴图引用的缓冲 {} 不存在", view.buffer().index()))?;
            let start = view.offset();
            let end = start
                .checked_add(view.length())
                .ok_or_else(|| anyhow::anyhow!("贴图视图范围溢出"))?;
            ensure!(
                end <= buffer.0.len(),
                "贴图视图范围 {start}..{end} 超出缓冲长度 {}",
                buffer.0.len()
            );
            buffer.0[start..end].to_vec()
        }
        gltf::image::Source::Uri { uri, .. } => {
            if uri.starts_with("data:") {
                bail!("暂不支持 data URI 内嵌贴图，请导出为 GLB 内嵌缓冲或外部文件");
            }
            let path = match base {
                Some(base) => base.join(uri),
                None => PathBuf::from(uri),
            };
            fs::read(&path)
                .with_context(|| format!("读取外部贴图失败：{}", path.display()))?
        }
    };
    let decoded = image::load_from_memory(&bytes).context("无法解码贴图字节")?;
    let (original_w, original_h) = (decoded.width(), decoded.height());
    let decoded = if original_w > MAX_TEXTURE_SIZE || original_h > MAX_TEXTURE_SIZE {
        decoded.resize(
            MAX_TEXTURE_SIZE,
            MAX_TEXTURE_SIZE,
            image::imageops::FilterType::CatmullRom,
        )
    } else {
        decoded
    };
    let rgba = decoded.to_rgba8();
    let (width, height) = (rgba.width(), rgba.height());
    Ok(CharacterTexture {
        name: image.name().map(str::to_string),
        width,
        height,
        rgba: rgba.into_raw(),
    })
}

fn clip_name_matches(clip: &AnimationClip, needle: &str) -> bool {
    clip.name.eq_ignore_ascii_case(needle)
}

fn clip_name_contains(clip: &AnimationClip, needle: &str) -> bool {
    clip.name.to_ascii_lowercase().contains(&needle.to_ascii_lowercase())
}

/// 按显式名称或候选名选择片段；失败时列出资产内全部片段名。
fn resolve_clip(
    clips: &[AnimationClip],
    requested: Option<&str>,
    preferred: &[&str],
    keywords: &[&str],
    excluded: &[&str],
    role_zh: &str,
) -> Result<usize> {
    let available = || {
        clips
            .iter()
            .map(|clip| clip.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    ensure!(
        !clips.is_empty(),
        "角色资产没有任何动画片段，无法提供{role_zh}动作"
    );
    if let Some(name) = requested.map(str::trim).filter(|name| !name.is_empty()) {
        if let Some(index) = clips.iter().position(|clip| clip.name == name) {
            return Ok(index);
        }
        if let Some(index) = clips.iter().position(|clip| clip_name_matches(clip, name)) {
            return Ok(index);
        }
        if let Some(index) = clips.iter().position(|clip| clip_name_contains(clip, name)) {
            return Ok(index);
        }
        bail!("找不到指定的{role_zh}片段 \"{name}\"，资产包含片段：{}", available());
    }
    for candidate in preferred {
        if let Some(index) = clips.iter().position(|clip| clip_name_matches(clip, candidate)) {
            return Ok(index);
        }
    }
    let excluded_match = |clip: &AnimationClip| {
        let lower = clip.name.to_ascii_lowercase();
        excluded.iter().any(|word| lower.contains(word))
    };
    let mut candidates: Vec<(usize, usize, usize)> = Vec::new();
    for (index, clip) in clips.iter().enumerate() {
        if excluded_match(clip) {
            continue;
        }
        let lower = clip.name.to_ascii_lowercase();
        for (rank, keyword) in keywords.iter().enumerate() {
            if lower.starts_with(keyword) {
                candidates.push((0, rank, index));
                break;
            }
            if lower.contains(keyword) {
                candidates.push((1, rank, index));
                break;
            }
        }
    }
    candidates.sort_by_key(|&(class, rank, index)| (class, rank, clips[index].name.len(), index));
    if let Some(&(_, _, index)) = candidates.first() {
        return Ok(index);
    }
    bail!(
        "无法在资产中找到{role_zh}片段（候选关键字 {:?}），资产包含片段：{}",
        keywords,
        available()
    );
}

/// 待机片段：显式名称优先；否则自动匹配 idle 类；找不到时返回 None（使用静止姿态）。
fn resolve_idle_clip(clips: &[AnimationClip], requested: Option<&str>) -> Result<Option<usize>> {
    if let Some(name) = requested.map(str::trim).filter(|name| !name.is_empty()) {
        let index = resolve_clip(clips, Some(name), &[], &["idle"], &[], "待机")?;
        return Ok(Some(index));
    }
    if clips.is_empty() {
        return Ok(None);
    }
    for candidate in ["Idle_Loop", "Idle", "idle_loop", "idle"] {
        if let Some(index) = clips.iter().position(|clip| clip_name_matches(clip, candidate)) {
            return Ok(Some(index));
        }
    }
    let mut candidates: Vec<(usize, usize, usize)> = clips
        .iter()
        .enumerate()
        .filter_map(|(index, clip)| {
            let lower = clip.name.to_ascii_lowercase();
            if lower.starts_with("idle") {
                Some((0, 0, index))
            } else if lower.contains("idle") || lower.contains("breath") {
                Some((1, 0, index))
            } else {
                None
            }
        })
        .collect();
    candidates.sort_by_key(|&(class, _, index)| (class, clips[index].name.len(), index));
    Ok(candidates.first().map(|&(_, _, index)| index))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertex_serialization_is_64_bytes() {
        let vertex = SkinnedVertex {
            position: [1.0, 2.0, 3.0],
            normal: [0.0, 1.0, 0.0],
            uv: [0.25, 0.75],
            joints: [1.0, 2.0, 3.0, 4.0],
            weights: [0.5, 0.3, 0.2, 0.0],
        };
        let mut bytes = Vec::new();
        vertex.write_bytes(&mut bytes);
        assert_eq!(bytes.len(), SKINNED_VERTEX_BYTES);
        assert_eq!(bytes.len(), 64);
    }

    #[test]
    fn weights_are_sanitized_and_normalized() {
        let weights = sanitize_weights([f32::NAN, 0.5, 1.5, -2.0]);
        assert!((weights.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert!(weights[1] > 0.0 && weights[2] > 0.0);
        assert_eq!(weights[0], 0.0);
        let zero = sanitize_weights([0.0; 4]);
        assert_eq!(zero.iter().sum::<f32>(), 0.0);
    }
}
