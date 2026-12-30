//! 资产上传：把 CPU 资产数据变成顶点缓冲、索引缓冲与基础色纹理。
//!
//! 上传按资产进行一次，同一资产的多个实例共享同一批 GPU 资源。

use anyhow::{Context, Result, ensure};

use crate::asset::{AssetData, ImageData, PrimitiveData};

use super::device::GpuContext;

/// 每个顶点的字节数：位置 3×f32 加 UV 2×f32。
pub const VERTEX_STRIDE: usize = 20;

/// 上传后的一个图元。
pub struct GpuPrimitive {
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: Option<wgpu::Buffer>,
    pub vertex_count: u32,
    pub index_count: u32,
    pub triangle_count: u64,
    pub material: Option<usize>,
}

/// 上传后的一张纹理。
pub struct GpuTexture {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub width: u32,
    pub height: u32,
}

/// 上传后的资产：下标与 `AssetData` 的网格、图元、图像一一对应。
pub struct GpuAsset {
    pub meshes: Vec<Vec<GpuPrimitive>>,
    pub textures: Vec<GpuTexture>,
    pub stats: GpuResourceStats,
}

/// 资产级 GPU 资源统计口径。
///
/// 只统计随资产长期存在的资源：顶点缓冲、索引缓冲与纹理。
/// 每帧的 uniform 缓冲、绑定组、颜色与深度目标属于帧内资源，不计入。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GpuResourceStats {
    /// 逻辑引用：场景里登记的资产 ID 数。
    pub logical_assets: usize,
    /// 物理分配：唯一上传到 GPU 的解码资源数。
    pub physical_assets: usize,
    pub vertex_buffers: usize,
    pub index_buffers: usize,
    pub textures: usize,
    pub vertices: u64,
    pub indices: u64,
    pub texture_bytes: u64,
}

impl GpuResourceStats {
    /// 逐项相加，用于汇总多个资产。
    pub fn accumulate(&mut self, other: &Self) {
        self.logical_assets += other.logical_assets;
        self.physical_assets += other.physical_assets;
        self.vertex_buffers += other.vertex_buffers;
        self.index_buffers += other.index_buffers;
        self.textures += other.textures;
        self.vertices += other.vertices;
        self.indices += other.indices;
        self.texture_bytes += other.texture_bytes;
    }
}

/// 上传一个资产。空图元与空图像按原样保留空位，保证下标对齐。
pub fn upload_asset(context: &GpuContext, asset: &AssetData) -> Result<GpuAsset> {
    let mut stats = GpuResourceStats {
        physical_assets: 1,
        ..GpuResourceStats::default()
    };
    let mut meshes = Vec::with_capacity(asset.meshes.len());
    for mesh in &asset.meshes {
        let mut primitives = Vec::with_capacity(mesh.primitives.len());
        for primitive in &mesh.primitives {
            primitives.push(upload_primitive(context, primitive, &mut stats)?);
        }
        meshes.push(primitives);
    }

    let mut textures = Vec::with_capacity(asset.images.len());
    for image in &asset.images {
        textures.push(create_texture(context, "stage-base-color", image)?);
        stats.textures += 1;
        stats.texture_bytes += image.rgba.len() as u64;
    }
    Ok(GpuAsset {
        meshes,
        textures,
        stats,
    })
}

fn upload_primitive(
    context: &GpuContext,
    primitive: &PrimitiveData,
    stats: &mut GpuResourceStats,
) -> Result<GpuPrimitive> {
    let vertices = vertex_bytes(primitive);
    ensure!(!vertices.is_empty(), "图元没有顶点，无法上传");
    let vertex_buffer = create_buffer(
        context,
        "stage-vertices",
        &vertices,
        wgpu::BufferUsages::VERTEX,
    )?;
    stats.vertex_buffers += 1;
    stats.vertices += primitive.vertex_count() as u64;

    let index_buffer = match primitive.indices.as_ref().filter(|list| !list.is_empty()) {
        Some(indices) => {
            let mut bytes = Vec::with_capacity(indices.len() * 4);
            for index in indices {
                bytes.extend_from_slice(&index.to_le_bytes());
            }
            stats.index_buffers += 1;
            stats.indices += indices.len() as u64;
            Some(create_buffer(
                context,
                "stage-indices",
                &bytes,
                wgpu::BufferUsages::INDEX,
            )?)
        }
        None => None,
    };

    let draw_count = match &index_buffer {
        Some(_) => primitive.indices.as_ref().map_or(0, Vec::len),
        None => primitive.vertex_count(),
    };
    Ok(GpuPrimitive {
        vertex_buffer,
        index_buffer,
        vertex_count: u32::try_from(primitive.vertex_count()).context("顶点数超出 u32")?,
        index_count: u32::try_from(draw_count).context("绘制顶点数超出 u32")?,
        triangle_count: (draw_count / 3) as u64,
        material: primitive.material,
    })
}

/// 顶点字节：位置在前、UV 在后，缺 UV 时填零。
fn vertex_bytes(primitive: &PrimitiveData) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(primitive.positions.len() * VERTEX_STRIDE);
    for (index, position) in primitive.positions.iter().enumerate() {
        let uv = primitive
            .uvs
            .as_ref()
            .and_then(|uvs| uvs.get(index).copied())
            .unwrap_or([0.0, 0.0]);
        for value in position.iter().chain(uv.iter()) {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

pub(super) fn create_buffer(
    context: &GpuContext,
    label: &str,
    bytes: &[u8],
    usage: wgpu::BufferUsages,
) -> Result<wgpu::Buffer> {
    let buffer = context.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.len() as u64,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    context.queue.write_buffer(&buffer, 0, bytes);
    Ok(buffer)
}

/// 创建一张 Rgba8Unorm 纹理并写入像素。
pub fn create_texture(context: &GpuContext, label: &str, image: &ImageData) -> Result<GpuTexture> {
    ensure!(
        image.width > 0 && image.height > 0,
        "纹理尺寸必须大于 0，收到 {}x{}",
        image.width,
        image.height
    );
    let expected = usize::try_from(image.width).context("纹理宽度超出 usize")?
        * usize::try_from(image.height).context("纹理高度超出 usize")?
        * 4;
    ensure!(
        image.rgba.len() == expected,
        "纹理像素长度 {} 与 {}x{} 期望的 {expected} 不一致",
        image.rgba.len(),
        image.width,
        image.height
    );
    let texture = context.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: image.width,
            height: image.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    context.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &image.rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(image.width * 4),
            rows_per_image: Some(image.height),
        },
        wgpu::Extent3d {
            width: image.width,
            height: image.height,
            depth_or_array_layers: 1,
        },
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    Ok(GpuTexture {
        texture,
        view,
        width: image.width,
        height: image.height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertex_bytes_pack_position_then_uv() {
        let primitive = PrimitiveData {
            material: None,
            positions: vec![[1.0, 2.0, 3.0]],
            normals: None,
            uvs: Some(vec![[0.25, 0.5]]),
            indices: None,
        };
        let bytes = vertex_bytes(&primitive);
        assert_eq!(bytes.len(), VERTEX_STRIDE);
        let values: Vec<f32> = bytes
            .chunks_exact(4)
            .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
            .collect();
        assert_eq!(values, vec![1.0, 2.0, 3.0, 0.25, 0.5]);
    }

    #[test]
    fn missing_uv_becomes_zero() {
        let primitive = PrimitiveData {
            material: None,
            positions: vec![[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]],
            normals: None,
            uvs: None,
            indices: None,
        };
        let bytes = vertex_bytes(&primitive);
        assert_eq!(bytes.len(), VERTEX_STRIDE * 2);
        assert!(bytes[12..20].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn stats_accumulate_item_by_item() {
        let mut total = GpuResourceStats::default();
        total.accumulate(&GpuResourceStats {
            logical_assets: 1,
            physical_assets: 1,
            vertex_buffers: 2,
            index_buffers: 1,
            textures: 3,
            vertices: 100,
            indices: 300,
            texture_bytes: 4096,
        });
        total.accumulate(&GpuResourceStats {
            logical_assets: 0,
            physical_assets: 1,
            vertex_buffers: 1,
            index_buffers: 0,
            textures: 0,
            vertices: 10,
            indices: 0,
            texture_bytes: 0,
        });
        assert_eq!(total.logical_assets, 1);
        assert_eq!(total.physical_assets, 2);
        assert_eq!(total.vertex_buffers, 3);
        assert_eq!(total.index_buffers, 1);
        assert_eq!(total.textures, 3);
        assert_eq!(total.vertices, 110);
        assert_eq!(total.indices, 300);
        assert_eq!(total.texture_bytes, 4096);
    }
}
