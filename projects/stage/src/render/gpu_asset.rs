//! 资产上传：把 CPU 资产数据变成顶点缓冲、索引缓冲与纹理。
//!
//! 上传按资产进行一次，同一资产的多个实例共享同一批 GPU 资源。
//! 顶点布局是位置、法线、切线、UV 共 48 字节：P1 的无光照着色器只读位置与 UV，
//! 光照着色器另外读法线与切线；资产缺法线时按三角形面积加权现算。

use anyhow::{Context, Result, ensure};
use glam::Vec3;

use crate::asset::{AssetData, ImageData, PrimitiveData};

use super::device::GpuContext;

/// 每个顶点的字节数：位置 3、法线 3、切线 4、UV 2 个 f32。
pub const VERTEX_STRIDE: usize = 48;

/// 上传后的一个图元。
pub struct GpuPrimitive {
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: Option<wgpu::Buffer>,
    pub vertex_count: u32,
    pub index_count: u32,
    pub triangle_count: u64,
    pub material: Option<usize>,
    /// 顶点缓冲里是否带逐顶点切线；没有时着色器改用屏幕导数求切线空间。
    pub has_tangents: bool,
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
        has_tangents: primitive
            .tangents
            .as_ref()
            .is_some_and(|list| list.len() == primitive.positions.len()),
    })
}

/// 顶点字节：位置、法线、切线、UV；缺 UV 时填零，缺切线时填 (0,0,0,1)。
fn vertex_bytes(primitive: &PrimitiveData) -> Vec<u8> {
    let normals = resolve_normals(primitive);
    let mut bytes = Vec::with_capacity(primitive.positions.len() * VERTEX_STRIDE);
    for (index, position) in primitive.positions.iter().enumerate() {
        let tangent = primitive
            .tangents
            .as_ref()
            .and_then(|list| list.get(index).copied())
            .unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let uv = primitive
            .uvs
            .as_ref()
            .and_then(|list| list.get(index).copied())
            .unwrap_or([0.0, 0.0]);
        for value in position
            .iter()
            .chain(normals[index].iter())
            .chain(tangent.iter())
            .chain(uv.iter())
        {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

/// 逐顶点法线：资产带法线时归一化后使用，否则按三角形面积加权现算。
fn resolve_normals(primitive: &PrimitiveData) -> Vec<[f32; 3]> {
    let count = primitive.positions.len();
    if let Some(normals) = primitive
        .normals
        .as_ref()
        .filter(|list| list.len() == count)
    {
        return normals
            .iter()
            .map(|normal| normalized_or(*normal))
            .collect();
    }
    let mut accumulated = vec![Vec3::ZERO; count];
    for [a, b, c] in triangles(primitive) {
        if a >= count || b >= count || c >= count {
            continue;
        }
        let position = |index: usize| Vec3::from_array(primitive.positions[index]);
        let face = (position(b) - position(a)).cross(position(c) - position(a));
        for index in [a, b, c] {
            accumulated[index] += face;
        }
    }
    accumulated
        .into_iter()
        .map(|normal| normalized_or(normal.to_array()))
        .collect()
}

/// 图元的三角形顶点下标：有索引按索引，否则按顶点顺序每三个一组。
fn triangles(primitive: &PrimitiveData) -> Vec<[usize; 3]> {
    match primitive.indices.as_ref().filter(|list| !list.is_empty()) {
        Some(indices) => indices
            .chunks_exact(3)
            .map(|chunk| [chunk[0] as usize, chunk[1] as usize, chunk[2] as usize])
            .collect(),
        None => (0..primitive.positions.len() / 3)
            .map(|triangle| [triangle * 3, triangle * 3 + 1, triangle * 3 + 2])
            .collect(),
    }
}

/// 归一化；零向量或非有限值退回到 +Y，避免着色器里出现 NaN。
fn normalized_or(normal: [f32; 3]) -> [f32; 3] {
    let vector = Vec3::from_array(normal);
    if vector.is_finite() && vector.length_squared() > 1e-20 {
        vector.normalize().to_array()
    } else {
        [0.0, 1.0, 0.0]
    }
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

    fn floats(bytes: &[u8]) -> Vec<f32> {
        bytes
            .chunks_exact(4)
            .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
            .collect()
    }

    #[test]
    fn vertex_bytes_pack_position_normal_tangent_then_uv() {
        let primitive = PrimitiveData {
            material: None,
            positions: vec![[1.0, 2.0, 3.0]],
            normals: Some(vec![[0.0, 0.0, 2.0]]),
            tangents: Some(vec![[1.0, 0.0, 0.0, -1.0]]),
            uvs: Some(vec![[0.25, 0.5]]),
            indices: None,
        };
        let bytes = vertex_bytes(&primitive);
        assert_eq!(bytes.len(), VERTEX_STRIDE);
        assert_eq!(
            floats(&bytes),
            vec![1.0, 2.0, 3.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, -1.0, 0.25, 0.5]
        );
    }

    #[test]
    fn missing_uv_and_tangent_become_defaults() {
        let primitive = PrimitiveData {
            material: None,
            positions: vec![[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]],
            normals: Some(vec![[0.0, 1.0, 0.0], [0.0, 1.0, 0.0]]),
            tangents: None,
            uvs: None,
            indices: None,
        };
        let bytes = vertex_bytes(&primitive);
        assert_eq!(bytes.len(), VERTEX_STRIDE * 2);
        let values = floats(&bytes);
        assert_eq!(&values[6..10], &[0.0, 0.0, 0.0, 1.0]);
        assert_eq!(&values[10..12], &[0.0, 0.0]);
    }

    #[test]
    fn normals_are_computed_from_triangles_when_absent() {
        // XY 平面上的逆时针三角形，法线应为 +Z。
        let primitive = PrimitiveData {
            material: None,
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: None,
            tangents: None,
            uvs: None,
            indices: None,
        };
        let values = floats(&vertex_bytes(&primitive));
        for vertex in 0..3 {
            let start = vertex * 12;
            assert_eq!(&values[start + 3..start + 6], &[0.0, 0.0, 1.0]);
        }
    }

    #[test]
    fn indexed_triangles_share_accumulated_normals() {
        // 两个三角形拼成的方片：共享顶点的法线按面积相加后归一化。
        let primitive = PrimitiveData {
            material: None,
            positions: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
            ],
            normals: None,
            tangents: None,
            uvs: None,
            indices: Some(vec![0, 1, 2, 0, 2, 3]),
        };
        let values = floats(&vertex_bytes(&primitive));
        for vertex in 0..4 {
            let start = vertex * 12;
            assert_eq!(&values[start + 3..start + 6], &[0.0, 0.0, 1.0]);
        }
    }

    #[test]
    fn zero_length_normals_fall_back_to_up() {
        let primitive = PrimitiveData {
            material: None,
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: Some(vec![[0.0, 0.0, 0.0]; 3]),
            tangents: None,
            uvs: None,
            indices: None,
        };
        let values = floats(&vertex_bytes(&primitive));
        assert_eq!(&values[3..6], &[0.0, 1.0, 0.0]);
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
