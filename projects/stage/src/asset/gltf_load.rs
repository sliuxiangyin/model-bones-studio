//! glTF 2.0 读取入口：文档、缓冲、场景、节点层级、网格、材质与基础色图像。
//!
//! 失败一律返回带资产路径与元素定位的错误；读取过程不改动任何已加载对象，
//! 只有整份资产数据构建成功后才交给调用方。

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, ensure};
use glam::{Mat4, Vec3};

use crate::scene::{Aabb, Transform};

use super::data::{AlphaMode, AssetData, AssetStats, ImageData, MaterialData, MeshData, NodeData};
use super::gltf_read::{PrimitiveOutcome, read_image, read_primitive};

/// P1 已实现的扩展。glTF 核心特性之外没有实现任何扩展，
/// 因此出现在 `extensionsRequired` 里的扩展一律拒绝加载。
const IMPLEMENTED_EXTENSIONS: &[&str] = &[];

/// 收集 glTF 文档声明的外部输入文件（外部缓冲与外部贴图）的解析路径。
///
/// 文档无法打开时返回空列表，由调用方的正常加载流程报告具体错误。
pub fn declared_external_inputs(path: &Path) -> Vec<PathBuf> {
    let Ok(gltf) = gltf::Gltf::open(path) else {
        return Vec::new();
    };
    let base = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    collect_external_inputs(&gltf.document, base)
}

fn collect_external_inputs(document: &gltf::Document, base: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for buffer in document.buffers() {
        if let gltf::buffer::Source::Uri(uri) = buffer.source()
            && let Some(path) = resolve_uri(uri, base)
        {
            paths.push(path);
        }
    }
    for image in document.images() {
        if let gltf::image::Source::Uri { uri, .. } = image.source()
            && let Some(path) = resolve_uri(uri, base)
        {
            paths.push(path);
        }
    }
    paths
}

/// 按 `gltf 1.4.1` 的 `Scheme::parse` / `Scheme::read` 解析外部 URI。
///
/// - `data:` 为内嵌数据，不是外部文件；
/// - `file://` 与 `file:` 去掉前缀后直接作为路径读取，不拼资产目录，也不做百分号解码；
/// - 其他带 `:` 的 scheme 加载器不支持，不应当作普通相对路径本地输入；
/// - 不含 `:` 的 URI 做百分号解码后拼到资产目录。
fn resolve_uri(uri: &str, base: &Path) -> Option<PathBuf> {
    if uri.is_empty() {
        return None;
    }
    if uri.contains(':') {
        if uri.starts_with("data:") {
            return None;
        }
        let rest = uri
            .strip_prefix("file://")
            .or_else(|| uri.strip_prefix("file:"))?;
        if rest.is_empty() {
            return None;
        }
        return Some(PathBuf::from(rest));
    }
    let decoded = percent_decode(uri);
    let path = Path::new(&decoded);
    Some(if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    })
}

fn percent_decode(uri: &str) -> String {
    let bytes = uri.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
        {
            out.push(high * 16 + low);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// 读取一个静态 glTF 或 GLB 资产。
pub fn load_asset(path: &Path) -> Result<AssetData> {
    let display = path.display().to_string();
    let gltf::Gltf { document, blob } = gltf::Gltf::open(path).with_context(|| {
        format!("读取资产 {display} 的 glTF 文档失败：文件不存在、格式非法或结构校验未通过")
    })?;
    let base = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let buffers = gltf::import_buffers(&document, Some(base), blob).with_context(|| {
        format!("资产 {display} 的缓冲数据读取失败：外部 .bin 缺失、长度不符或内容损坏")
    })?;
    let mut loader = Loader {
        display,
        document: &document,
        buffers: &buffers,
        base,
        unsupported: Vec::new(),
        skipped: Vec::new(),
    };
    loader.run(path)
}

/// 一次读取过程的上下文：文档、缓冲与累积的说明列表。
struct Loader<'a> {
    display: String,
    document: &'a gltf::Document,
    buffers: &'a [gltf::buffer::Data],
    base: &'a Path,
    unsupported: Vec<String>,
    skipped: Vec<String>,
}

impl<'a> Loader<'a> {
    fn run(&mut self, path: &Path) -> Result<AssetData> {
        self.check_extensions()?;
        let (scene, scene_index, used_default_scene) = self.select_scene()?;
        let (nodes, roots) = self.read_nodes(&scene)?;
        let meshes = self.read_meshes(&nodes)?;
        let (materials, images) = self.read_materials()?;
        let bounds = compute_bounds(&nodes, &meshes);
        let stats = compute_stats(&nodes, &meshes, &materials, &images);
        ensure!(
            stats.primitives > 0,
            "资产 {} 的场景 #{scene_index} 不含可绘制的三角形图元（空模型）",
            self.display
        );
        let external_inputs = collect_external_inputs(self.document, self.base);
        Ok(AssetData {
            source: path.to_path_buf(),
            scene_index,
            used_default_scene,
            roots,
            nodes,
            meshes,
            materials,
            images,
            bounds,
            external_inputs,
            unsupported: std::mem::take(&mut self.unsupported),
            skipped: std::mem::take(&mut self.skipped),
            stats,
        })
    }

    fn note_unsupported(&mut self, message: String) {
        if !self.unsupported.contains(&message) {
            self.unsupported.push(message);
        }
    }

    fn note_skipped(&mut self, message: String) {
        if !self.skipped.contains(&message) {
            self.skipped.push(message);
        }
    }

    /// 必需扩展未实现时拒绝加载；用到但非必需的扩展与动画、蒙皮只做记录。
    fn check_extensions(&mut self) -> Result<()> {
        for name in self.document.extensions_required() {
            ensure!(
                IMPLEMENTED_EXTENSIONS.contains(&name),
                "资产 {} 要求扩展 {name}，P1 未实现，拒绝加载",
                self.display
            );
        }
        for name in self.document.extensions_used() {
            if !IMPLEMENTED_EXTENSIONS.contains(&name) {
                self.note_unsupported(format!("扩展 {name} 未实现，相关效果被忽略"));
            }
        }
        if self.document.animations().next().is_some() {
            self.note_unsupported("动画未实现，资产按静态姿态绘制".into());
        }
        if self.document.skins().next().is_some() {
            self.note_unsupported("蒙皮未实现，网格按绑定姿态绘制".into());
        }
        Ok(())
    }

    /// 优先遍历默认场景；文档没有声明默认场景时回退到第一个场景。
    fn select_scene(&self) -> Result<(gltf::Scene<'a>, usize, bool)> {
        if let Some(scene) = self.document.default_scene() {
            let index = scene.index();
            return Ok((scene, index, true));
        }
        let Some(scene) = self.document.scenes().next() else {
            return Err(anyhow!("资产 {} 没有任何场景可遍历", self.display));
        };
        let index = scene.index();
        Ok((scene, index, false))
    }

    /// 深度优先展开场景节点，保留本地变换与父子关系。
    fn read_nodes(&mut self, scene: &gltf::Scene<'a>) -> Result<(Vec<NodeData>, Vec<usize>)> {
        let mut nodes: Vec<NodeData> = Vec::new();
        let mut roots: Vec<usize> = Vec::new();
        let mut visited: BTreeSet<usize> = BTreeSet::new();
        let mut stack: Vec<(gltf::Node<'a>, Option<usize>, Mat4)> = Vec::new();
        let mut scene_roots: Vec<gltf::Node<'a>> = scene.nodes().collect();
        scene_roots.reverse();
        stack.extend(
            scene_roots
                .into_iter()
                .map(|node| (node, None, Mat4::IDENTITY)),
        );

        while let Some((node, parent, parent_world)) = stack.pop() {
            ensure!(
                visited.insert(node.index()),
                "资产 {} 的节点 #{} 被重复引用（层级存在环或同一节点挂在多个父节点下）",
                self.display,
                node.index()
            );
            let transform = node_transform(&node, &self.display)?;
            let world = parent_world * transform.matrix();
            let index = nodes.len();
            nodes.push(NodeData {
                name: node.name().map(str::to_string),
                parent,
                transform,
                mesh: node.mesh().map(|mesh| mesh.index()),
                world,
            });
            if parent.is_none() {
                roots.push(index);
            }
            let mut children: Vec<gltf::Node<'a>> = node.children().collect();
            children.reverse();
            stack.extend(
                children
                    .into_iter()
                    .map(|child| (child, Some(index), world)),
            );
        }
        Ok((nodes, roots))
    }

    /// 读取场景节点引用到的网格；未被引用的网格保留空位并记录。
    fn read_meshes(&mut self, nodes: &[NodeData]) -> Result<Vec<MeshData>> {
        let referenced: BTreeSet<usize> = nodes.iter().filter_map(|node| node.mesh).collect();
        let mut meshes = Vec::new();
        for mesh in self.document.meshes() {
            if !referenced.contains(&mesh.index()) {
                self.note_skipped(format!("网格 #{} 未被场景节点引用，未解码", mesh.index()));
                meshes.push(MeshData {
                    name: mesh.name().map(str::to_string),
                    primitives: Vec::new(),
                });
                continue;
            }
            let mut primitives = Vec::new();
            for primitive in mesh.primitives() {
                self.note_primitive_features(&primitive);
                match read_primitive(&primitive, mesh.index(), self.buffers, &self.display)? {
                    PrimitiveOutcome::Triangles(data) => primitives.push(data),
                    PrimitiveOutcome::Unsupported(message) => self.note_unsupported(message),
                }
            }
            meshes.push(MeshData {
                name: mesh.name().map(str::to_string),
                primitives,
            });
        }
        Ok(meshes)
    }

    /// 记录图元上存在但 P1 不参与绘制的属性与形变目标。
    fn note_primitive_features(&mut self, primitive: &gltf::Primitive<'_>) {
        if primitive.morph_targets().next().is_some() {
            self.note_unsupported("形变目标未实现，按基础网格绘制".into());
        }
        for (semantic, _) in primitive.attributes() {
            let note = match semantic {
                gltf::Semantic::Colors(_) => Some("顶点色"),
                gltf::Semantic::Joints(_) | gltf::Semantic::Weights(_) => Some("蒙皮权重"),
                gltf::Semantic::TexCoords(set) if set > 0 => Some("第二套及以后的 UV"),
                _ => None,
            };
            if let Some(note) = note {
                self.note_unsupported(format!("{note} 未参与着色"));
            }
        }
    }

    /// 读取材质，并解码它引用的全部图像：基础色、金属粗糙度、法线、遮蔽与自发光。
    fn read_materials(&mut self) -> Result<(Vec<MaterialData>, Vec<ImageData>)> {
        let mut materials = Vec::new();
        let mut needed: BTreeSet<usize> = BTreeSet::new();
        for material in self.document.materials() {
            let pbr = material.pbr_metallic_roughness();
            let sources = MaterialSources {
                base_color: pbr
                    .base_color_texture()
                    .map(|info| info.texture().source().index()),
                metallic_roughness: pbr
                    .metallic_roughness_texture()
                    .map(|info| info.texture().source().index()),
                normal: material
                    .normal_texture()
                    .map(|info| info.texture().source().index()),
                occlusion: material
                    .occlusion_texture()
                    .map(|info| info.texture().source().index()),
                emissive: material
                    .emissive_texture()
                    .map(|info| info.texture().source().index()),
            };
            if let Some(info) = pbr.base_color_texture() {
                self.note_tex_coord("基础色", info.tex_coord());
            }
            if let Some(info) = pbr.metallic_roughness_texture() {
                self.note_tex_coord("金属粗糙度", info.tex_coord());
            }
            if let Some(info) = material.normal_texture() {
                self.note_tex_coord("法线", info.tex_coord());
            }
            if let Some(info) = material.occlusion_texture() {
                self.note_tex_coord("遮蔽", info.tex_coord());
            }
            if let Some(info) = material.emissive_texture() {
                self.note_tex_coord("自发光", info.tex_coord());
            }
            needed.extend(sources.iter());
            let alpha_mode = match material.alpha_mode() {
                gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
                gltf::material::AlphaMode::Mask => AlphaMode::Mask,
                gltf::material::AlphaMode::Blend => AlphaMode::Blend,
            };
            materials.push(MaterialData {
                name: material.name().map(str::to_string),
                base_color_factor: pbr.base_color_factor(),
                base_color_texture: sources.base_color,
                metallic_factor: pbr.metallic_factor(),
                roughness_factor: pbr.roughness_factor(),
                metallic_roughness_texture: sources.metallic_roughness,
                normal_texture: sources.normal,
                normal_scale: material.normal_texture().map_or(1.0, |info| info.scale()),
                occlusion_texture: sources.occlusion,
                occlusion_strength: material
                    .occlusion_texture()
                    .map_or(1.0, |info| info.strength()),
                emissive_factor: material.emissive_factor(),
                emissive_texture: sources.emissive,
                alpha_mode,
                alpha_cutoff: material.alpha_cutoff().unwrap_or(0.5),
                double_sided: material.double_sided(),
            });
        }

        let mut images = Vec::new();
        let mut remap: BTreeMap<usize, usize> = BTreeMap::new();
        for index in needed {
            let image = self
                .document
                .images()
                .nth(index)
                .ok_or_else(|| anyhow!("资产 {} 引用了不存在的图像 #{index}", self.display))?;
            let data = read_image(&image, self.buffers, self.base, &self.display)?;
            remap.insert(index, images.len());
            images.push(data);
        }
        for material in materials.iter_mut() {
            for slot in [
                &mut material.base_color_texture,
                &mut material.metallic_roughness_texture,
                &mut material.normal_texture,
                &mut material.occlusion_texture,
                &mut material.emissive_texture,
            ] {
                *slot = (*slot).and_then(|index| remap.get(&index).copied());
            }
        }
        for image in self.document.images() {
            if !remap.contains_key(&image.index()) {
                self.note_skipped(format!(
                    "图像 #{} 没有被任何材质贴图引用，未解码",
                    image.index()
                ));
            }
        }
        Ok((materials, images))
    }

    /// 记录贴图使用的 UV 集：只支持 TEXCOORD_0，其余只做说明。
    fn note_tex_coord(&mut self, name: &str, tex_coord: u32) {
        if tex_coord != 0 {
            self.note_unsupported(format!(
                "{name}贴图使用 TEXCOORD_{tex_coord}，只支持 TEXCOORD_0，按第 0 套 UV 采样"
            ));
        }
    }
}

/// 材质引用的文档图像下标，读取后统一重映射到已解码图像列表。
#[derive(Debug, Default)]
struct MaterialSources {
    base_color: Option<usize>,
    metallic_roughness: Option<usize>,
    normal: Option<usize>,
    occlusion: Option<usize>,
    emissive: Option<usize>,
}

impl MaterialSources {
    fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        [
            self.base_color,
            self.metallic_roughness,
            self.normal,
            self.occlusion,
            self.emissive,
        ]
        .into_iter()
        .flatten()
    }
}

/// 节点本地变换：保留 glTF 的 TRS，矩阵形式先分解再校验。
fn node_transform(node: &gltf::Node<'_>, display: &str) -> Result<Transform> {
    let (translation, rotation, scale) = node.transform().decomposed();
    Transform::from_arrays(translation, rotation, scale)
        .with_context(|| format!("资产 {display} 的节点 #{} 变换非法", node.index()))
}

/// 资产根空间包围盒：按实际顶点位置经节点世界矩阵变换后求并。
fn compute_bounds(nodes: &[NodeData], meshes: &[MeshData]) -> Aabb {
    let mut bounds = Aabb::empty();
    for node in nodes {
        let Some(mesh) = node.mesh.and_then(|index| meshes.get(index)) else {
            continue;
        };
        for primitive in &mesh.primitives {
            for position in &primitive.positions {
                let point = node.world * Vec3::from_array(*position).extend(1.0);
                bounds.include_point(point.truncate());
            }
        }
    }
    bounds
}

/// 统计口径：网格与图元只计场景节点引用到的部分，图像只计已解码的基础色贴图。
fn compute_stats(
    nodes: &[NodeData],
    meshes: &[MeshData],
    materials: &[MaterialData],
    images: &[ImageData],
) -> AssetStats {
    let referenced: BTreeSet<usize> = nodes.iter().filter_map(|node| node.mesh).collect();
    let mut stats = AssetStats {
        nodes: nodes.len(),
        meshes: referenced.len(),
        materials: materials.len(),
        images: images.len(),
        texture_bytes: images.iter().map(|image| image.rgba.len() as u64).sum(),
        ..AssetStats::default()
    };
    for index in referenced {
        let Some(mesh) = meshes.get(index) else {
            continue;
        };
        for primitive in &mesh.primitives {
            stats.primitives += 1;
            stats.vertices += primitive.vertex_count() as u64;
            stats.indices += primitive
                .indices
                .as_ref()
                .map_or(0, |values| values.len() as u64);
            stats.triangles += primitive.triangle_count() as u64;
        }
    }
    stats
}

#[cfg(test)]
mod tests {
    use super::super::PrimitiveData;
    use super::*;

    #[test]
    fn bounds_follow_node_world_matrices() {
        let nodes = vec![NodeData {
            name: None,
            parent: None,
            transform: Transform::from_translation(Vec3::new(10.0, 0.0, 0.0)),
            mesh: Some(0),
            world: Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0)),
        }];
        let meshes = vec![MeshData {
            name: None,
            primitives: vec![PrimitiveData {
                material: None,
                positions: vec![[0.0, 0.0, 0.0], [1.0, 2.0, 3.0]],
                normals: None,
                tangents: None,
                uvs: None,
                indices: None,
            }],
        }];
        let bounds = compute_bounds(&nodes, &meshes);
        assert_eq!(bounds.min, Vec3::new(10.0, 0.0, 0.0));
        assert_eq!(bounds.max, Vec3::new(11.0, 2.0, 3.0));
    }

    #[test]
    fn uri_resolution_matches_gltf_loader_schemes() {
        let base = Path::new("assets").join("dir");
        assert_eq!(
            resolve_uri("tex%20a.png", &base),
            Some(base.join("tex a.png"))
        );
        assert_eq!(
            resolve_uri("textures/a.png", &base),
            Some(base.join("textures/a.png"))
        );
        assert_eq!(
            resolve_uri("file:data.bin", &base),
            Some(PathBuf::from("data.bin"))
        );
        assert_eq!(
            resolve_uri("file:///abs/data.bin", &base),
            Some(PathBuf::from("/abs/data.bin"))
        );
        assert_eq!(
            resolve_uri("file:tex%20a.png", &base),
            Some(PathBuf::from("tex%20a.png")),
            "file: 分支不做百分号解码"
        );
        assert_eq!(
            resolve_uri("data:application/octet-stream;base64,AAAA", &base),
            None
        );
        assert_eq!(resolve_uri("https://example.com/a.png", &base), None);
        assert_eq!(resolve_uri("", &base), None);
    }

    #[test]
    fn stats_only_count_referenced_meshes() {
        let nodes = vec![NodeData {
            name: None,
            parent: None,
            transform: Transform::IDENTITY,
            mesh: Some(0),
            world: Mat4::IDENTITY,
        }];
        let meshes = vec![
            MeshData {
                name: None,
                primitives: vec![PrimitiveData {
                    material: None,
                    positions: vec![[0.0; 3]; 3],
                    normals: None,
                    tangents: None,
                    uvs: None,
                    indices: Some(vec![0, 1, 2]),
                }],
            },
            MeshData {
                name: None,
                primitives: vec![PrimitiveData {
                    material: None,
                    positions: vec![[0.0; 3]; 6],
                    normals: None,
                    tangents: None,
                    uvs: None,
                    indices: None,
                }],
            },
        ];
        let stats = compute_stats(&nodes, &meshes, &[], &[]);
        assert_eq!(stats.meshes, 1);
        assert_eq!(stats.primitives, 1);
        assert_eq!(stats.vertices, 3);
        assert_eq!(stats.indices, 3);
        assert_eq!(stats.triangles, 1);
    }
}
