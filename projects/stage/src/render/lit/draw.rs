//! 光照路径的绘制列表：按快照展开实例、取出材质，并决定管线状态与提交顺序。
//!
//! 提交顺序分两段：先是不透明与镂空材质（按实例顺序），再是混合透明材质
//! （按实例世界包围盒中心到相机的距离由远到近）。排序粒度是对象，不是三角形，
//! 相交的对象可能错序，这条限制写进交付报告。

use anyhow::{Result, anyhow};
use glam::Mat4;

use crate::{
    asset::{AlphaMode, MaterialData},
    camera::Camera,
    scene::SceneSnapshot,
};

use super::super::{device::GpuContext, resources::SceneResources};
use super::pipelines::LitPipelines;

/// 一个绘制项：模型矩阵、材质、绑定组与缓冲。
pub(super) struct LitDraw<'a> {
    pub model: Mat4,
    pub normal_matrix: Mat4,
    /// 模型矩阵行列式的符号：镜像时为 -1。
    pub determinant_sign: f32,
    pub material: MaterialData,
    pub has_tangents: bool,
    pub blend: bool,
    pub mask: bool,
    /// 背面剔除：双面材质不剔除。
    pub cull_back: bool,
    /// 绕序翻转：镜像变换时正面为顺时针。
    pub flip: bool,
    pub material_group: &'a wgpu::BindGroup,
    pub vertex_buffer: &'a wgpu::Buffer,
    pub index_buffer: Option<&'a wgpu::Buffer>,
    pub vertex_count: u32,
    pub index_count: u32,
    pub triangles: u64,
    /// 混合排序用的距离：实例包围盒中心到相机。
    pub sort_distance: f32,
}

/// 一次光照绘制的全部绘制项与提交顺序。
pub(super) struct LitDraws<'a> {
    pub all: Vec<LitDraw<'a>>,
    /// 提交顺序：先不透明与镂空，再混合。
    pub order: Vec<usize>,
    pub mask: usize,
    pub blend: usize,
}

impl LitDraws<'_> {
    /// 不透明与镂空绘制项的数量，即混合段在 order 里的起点。
    pub fn solid(&self) -> usize {
        self.order.len() - self.blend
    }

    /// 不透明绘制项的数量。
    pub fn opaque(&self) -> usize {
        self.all.len() - self.mask - self.blend
    }
}

/// 按快照展开绘制列表。资产未上传时返回带实例与资产 ID 的错误。
pub(super) fn collect_lit_draws<'a>(
    context: &GpuContext,
    lit: &'a LitPipelines,
    resources: &'a SceneResources,
    snapshot: &SceneSnapshot,
    camera: &Camera,
    reverse_order: bool,
) -> Result<LitDraws<'a>> {
    let mut all = Vec::new();
    let ordered: Box<dyn Iterator<Item = _>> = if reverse_order {
        Box::new(snapshot.instances.iter().rev())
    } else {
        Box::new(snapshot.instances.iter())
    };
    for instance in ordered {
        if !instance.visible {
            continue;
        }
        // 分组节点不引用资产，只提供层级与变换，不参与绘制。
        let Some(asset) = &instance.asset else {
            continue;
        };
        let loaded = resources.get(asset).ok_or_else(|| {
            anyhow!(
                "实例 {} 引用的资产 {} 尚未上传到 GPU",
                instance.id.as_str(),
                asset.as_str()
            )
        })?;
        let sort_distance = camera.position.distance(instance.world_bounds.center());
        for item in loaded.data.draw_items() {
            let primitive = &loaded.gpu().meshes[item.mesh][item.primitive];
            let material = loaded.data.material_of(item.mesh, item.primitive);
            let material_group =
                resources.lit_material_group(context, lit, asset, primitive.material)?;
            let model = instance.world * item.world;
            let determinant = model.determinant();
            let normal_matrix = if determinant.abs() > 1e-12 {
                model.inverse().transpose()
            } else {
                Mat4::IDENTITY
            };
            all.push(LitDraw {
                model,
                normal_matrix,
                determinant_sign: if determinant < 0.0 { -1.0 } else { 1.0 },
                blend: material.alpha_mode == AlphaMode::Blend,
                mask: material.alpha_mode == AlphaMode::Mask,
                cull_back: !material.double_sided,
                flip: determinant < 0.0,
                has_tangents: primitive.has_tangents,
                material,
                material_group,
                vertex_buffer: &primitive.vertex_buffer,
                index_buffer: primitive.index_buffer.as_ref(),
                vertex_count: primitive.vertex_count,
                index_count: primitive.index_count,
                triangles: primitive.triangle_count,
                sort_distance,
            });
        }
    }

    let mut order: Vec<usize> = (0..all.len()).filter(|index| !all[*index].blend).collect();
    let mut blend_order: Vec<usize> = (0..all.len()).filter(|index| all[*index].blend).collect();
    blend_order.sort_by(|left, right| {
        all[*right]
            .sort_distance
            .total_cmp(&all[*left].sort_distance)
    });
    let mask = all.iter().filter(|draw| draw.mask).count();
    let blend = blend_order.len();
    order.extend(blend_order);
    Ok(LitDraws {
        all,
        order,
        mask,
        blend,
    })
}
