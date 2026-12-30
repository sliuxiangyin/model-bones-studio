//! 资产 CPU 数据：节点层级、网格图元、材质与已解码的基础色图像。
//!
//! 这里只描述数据，不含 GPU 句柄；渲染层按需上传。节点保留 glTF 的本地变换与层级，
//! 世界矩阵在资产根空间内求值，实例变换由场景层施加在资产根之外。

use std::path::PathBuf;

use glam::Mat4;

use crate::scene::{Aabb, Transform};

/// 材质透明度模式。P1 只画不透明，Mask 与 Blend 会被记录为未实现。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlphaMode {
    Opaque,
    Mask,
    Blend,
}

/// 一个三角形图元的 CPU 数据。
#[derive(Debug, Clone, PartialEq)]
pub struct PrimitiveData {
    /// glTF 材质下标；图元没有材质时为 None，渲染时用默认材质。
    pub material: Option<usize>,
    pub positions: Vec<[f32; 3]>,
    pub normals: Option<Vec<[f32; 3]>>,
    /// TEXCOORD_0；图元没有 UV 时为 None。
    pub uvs: Option<Vec<[f32; 2]>>,
    /// 索引；None 表示非索引图元，按顶点顺序绘制。
    pub indices: Option<Vec<u32>>,
}

impl PrimitiveData {
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    pub fn is_indexed(&self) -> bool {
        self.indices.is_some()
    }

    /// 实际绘制的顶点次数：索引图元取索引数，非索引图元取顶点数。
    pub fn draw_count(&self) -> usize {
        self.indices.as_ref().map_or(self.positions.len(), Vec::len)
    }

    pub fn triangle_count(&self) -> usize {
        self.draw_count() / 3
    }
}

/// 一个网格：若干图元，各自带材质引用。
#[derive(Debug, Clone, PartialEq)]
pub struct MeshData {
    pub name: Option<String>,
    pub primitives: Vec<PrimitiveData>,
}

/// 材质：P1 只使用基础色因子与基础色贴图。
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialData {
    pub name: Option<String>,
    pub base_color_factor: [f32; 4],
    /// 已解码图像列表的下标；None 表示材质没有基础色贴图。
    pub base_color_texture: Option<usize>,
    pub alpha_mode: AlphaMode,
    pub double_sided: bool,
}

/// 已解码成 RGBA8 的图像。
#[derive(Debug, Clone, PartialEq)]
pub struct ImageData {
    pub name: Option<String>,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 资产内的一个节点。
#[derive(Debug, Clone, PartialEq)]
pub struct NodeData {
    pub name: Option<String>,
    /// 父节点在本资产节点列表中的下标。
    pub parent: Option<usize>,
    /// glTF 节点的本地变换，保留原始 TRS 或矩阵分解结果。
    pub transform: Transform,
    /// 引用的网格下标。
    pub mesh: Option<usize>,
    /// 资产根空间内的世界矩阵。
    pub world: Mat4,
}

/// 一个可绘制项：节点、网格与图元下标，以及节点在资产根空间的世界矩阵。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawItem {
    pub node: usize,
    pub mesh: usize,
    pub primitive: usize,
    pub world: Mat4,
}

/// 资产规模统计，口径与渲染层资源统计对应。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AssetStats {
    pub nodes: usize,
    pub meshes: usize,
    pub primitives: usize,
    pub materials: usize,
    pub images: usize,
    pub vertices: u64,
    pub indices: u64,
    pub triangles: u64,
    pub texture_bytes: u64,
}

/// 一个静态资产的完整 CPU 数据。
#[derive(Debug, Clone, PartialEq)]
pub struct AssetData {
    /// 规范化后的来源路径。
    pub source: PathBuf,
    /// 实际遍历的场景下标。
    pub scene_index: usize,
    /// 是否使用了文档声明的默认场景；false 表示回退到第一个场景。
    pub used_default_scene: bool,
    /// 场景根节点在本资产节点列表中的下标。
    pub roots: Vec<usize>,
    pub nodes: Vec<NodeData>,
    pub meshes: Vec<MeshData>,
    pub materials: Vec<MaterialData>,
    pub images: Vec<ImageData>,
    /// 资产根空间的包围盒，按实际几何求得。
    pub bounds: Aabb,
    /// 本次读取声明的外部输入文件：外部缓冲与外部贴图，按资产目录解析后的路径。
    pub external_inputs: Vec<PathBuf>,
    /// 资产里存在但 P1 未实现的特性。
    pub unsupported: Vec<String>,
    /// 资产里存在但本次没有解码或绘制的内容。
    pub skipped: Vec<String>,
    pub stats: AssetStats,
}

impl AssetData {
    /// 按节点顺序展开可绘制项，供渲染层遍历。
    pub fn draw_items(&self) -> Vec<DrawItem> {
        let mut items = Vec::new();
        for (node_index, node) in self.nodes.iter().enumerate() {
            let Some(mesh_index) = node.mesh else {
                continue;
            };
            let Some(mesh) = self.meshes.get(mesh_index) else {
                continue;
            };
            for primitive_index in 0..mesh.primitives.len() {
                items.push(DrawItem {
                    node: node_index,
                    mesh: mesh_index,
                    primitive: primitive_index,
                    world: node.world,
                });
            }
        }
        items
    }

    /// 网格下标对应的图元数量。
    pub fn primitive_count(&self, mesh: usize) -> usize {
        self.meshes
            .get(mesh)
            .map_or(0, |mesh| mesh.primitives.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triangle(indices: Option<Vec<u32>>) -> PrimitiveData {
        PrimitiveData {
            material: None,
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: None,
            uvs: None,
            indices,
        }
    }

    fn asset() -> AssetData {
        AssetData {
            source: PathBuf::from("fixture.glb"),
            scene_index: 0,
            used_default_scene: true,
            roots: vec![0],
            nodes: vec![
                NodeData {
                    name: Some("root".into()),
                    parent: None,
                    transform: Transform::IDENTITY,
                    mesh: None,
                    world: Mat4::IDENTITY,
                },
                NodeData {
                    name: Some("child".into()),
                    parent: Some(0),
                    transform: Transform::IDENTITY,
                    mesh: Some(0),
                    world: Mat4::IDENTITY,
                },
            ],
            meshes: vec![MeshData {
                name: None,
                primitives: vec![triangle(Some(vec![0, 1, 2])), triangle(None)],
            }],
            materials: Vec::new(),
            images: Vec::new(),
            bounds: Aabb::empty(),
            external_inputs: Vec::new(),
            unsupported: Vec::new(),
            skipped: Vec::new(),
            stats: AssetStats::default(),
        }
    }

    #[test]
    fn draw_items_follow_node_order() {
        let items = asset().draw_items();
        assert_eq!(items.len(), 2);
        assert_eq!(
            (items[0].node, items[0].mesh, items[0].primitive),
            (1, 0, 0)
        );
        assert_eq!(
            (items[1].node, items[1].mesh, items[1].primitive),
            (1, 0, 1)
        );
    }

    #[test]
    fn indexed_and_non_indexed_primitives_report_draw_counts() {
        let indexed = triangle(Some(vec![0, 1, 2]));
        assert!(indexed.is_indexed());
        assert_eq!(indexed.draw_count(), 3);
        assert_eq!(indexed.triangle_count(), 1);

        let plain = triangle(None);
        assert!(!plain.is_indexed());
        assert_eq!(plain.draw_count(), 3);
        assert_eq!(plain.triangle_count(), 1);
    }

    #[test]
    fn nodes_without_mesh_do_not_produce_draw_items() {
        let mut data = asset();
        data.nodes[1].mesh = None;
        assert!(data.draw_items().is_empty());
        assert_eq!(data.primitive_count(0), 2);
        assert_eq!(data.primitive_count(9), 0);
    }
}
