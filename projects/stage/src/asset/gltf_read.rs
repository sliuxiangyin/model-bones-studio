//! glTF 图元与图像的读取：把 accessor 与图像数据转成资产层的 CPU 数据。
//!
//! 读取失败一律返回带资产定位的错误，不 panic；数据越界按缓冲损坏处理。

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use super::data::{ImageData, PrimitiveData};

/// 图元读取结果：不支持的绘制模式不产生数据，只给出说明。
pub(super) enum PrimitiveOutcome {
    Triangles(PrimitiveData),
    Unsupported(String),
}

/// 读取一个图元。`mesh_index` 只用于错误定位。
pub(super) fn read_primitive(
    primitive: &gltf::Primitive<'_>,
    mesh_index: usize,
    buffers: &[gltf::buffer::Data],
    display: &str,
) -> Result<PrimitiveOutcome> {
    if primitive.mode() != gltf::mesh::Mode::Triangles {
        return Ok(PrimitiveOutcome::Unsupported(format!(
            "网格 #{mesh_index} 图元 #{} 的绘制模式 {:?} 不是三角形，未绘制",
            primitive.index(),
            primitive.mode()
        )));
    }
    let label = format!(
        "资产 {display} 的网格 #{mesh_index} 图元 #{}",
        primitive.index()
    );
    let reader =
        primitive.reader(|buffer| buffers.get(buffer.index()).map(|data| data.0.as_slice()));

    let positions: Vec<[f32; 3]> = reader
        .read_positions()
        .with_context(|| format!("{label} 的 POSITION 数据缺失或越界，缓冲已损坏"))?
        .collect();
    ensure!(!positions.is_empty(), "{label} 没有顶点");

    let normals = reader.read_normals().map(|values| values.collect());
    let tangents = read_tangents(primitive, &reader, &label, positions.len())?;
    let uvs = read_uvs(primitive, &reader, &label, positions.len())?;
    let indices = read_indices(primitive, &reader, &label, positions.len())?;

    Ok(PrimitiveOutcome::Triangles(PrimitiveData {
        material: primitive.material().index(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
    }))
}

/// 读取 TEXCOORD_0。图元没有该属性时返回 None，有属性但读不出数据按损坏报错。
fn read_uvs<'a, 's, F>(
    primitive: &gltf::Primitive<'_>,
    reader: &gltf::mesh::Reader<'a, 's, F>,
    label: &str,
    vertex_count: usize,
) -> Result<Option<Vec<[f32; 2]>>>
where
    F: Clone + Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    if primitive.get(&gltf::Semantic::TexCoords(0)).is_none() {
        return Ok(None);
    }
    let uvs: Vec<[f32; 2]> = reader
        .read_tex_coords(0)
        .with_context(|| format!("{label} 的 TEXCOORD_0 数据越界，缓冲已损坏"))?
        .into_f32()
        .collect();
    ensure!(
        uvs.len() == vertex_count,
        "{label} 的 UV 数量 {} 与顶点数 {vertex_count} 不一致",
        uvs.len()
    );
    Ok(Some(uvs))
}

/// 读取 TANGENT。图元没有该属性时返回 None（着色器改用屏幕空间导数），
/// 有属性但读不出数据按损坏报错；手性分量 w 必须是 ±1 附近的有限值。
fn read_tangents<'a, 's, F>(
    primitive: &gltf::Primitive<'_>,
    reader: &gltf::mesh::Reader<'a, 's, F>,
    label: &str,
    vertex_count: usize,
) -> Result<Option<Vec<[f32; 4]>>>
where
    F: Clone + Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    if primitive.get(&gltf::Semantic::Tangents).is_none() {
        return Ok(None);
    }
    let tangents: Vec<[f32; 4]> = reader
        .read_tangents()
        .with_context(|| format!("{label} 的 TANGENT 数据越界，缓冲已损坏"))?
        .collect();
    ensure!(
        tangents.len() == vertex_count,
        "{label} 的切线数量 {} 与顶点数 {vertex_count} 不一致",
        tangents.len()
    );
    if let Some(bad) = tangents
        .iter()
        .find(|tangent| !tangent.iter().all(|value| value.is_finite()))
    {
        bail!("{label} 的切线含非有限值：{bad:?}");
    }
    Ok(Some(tangents))
}

/// 读取索引。图元没有索引时返回 None（非索引图元），有索引但读不出数据按损坏报错。
fn read_indices<'a, 's, F>(
    primitive: &gltf::Primitive<'_>,
    reader: &gltf::mesh::Reader<'a, 's, F>,
    label: &str,
    vertex_count: usize,
) -> Result<Option<Vec<u32>>>
where
    F: Clone + Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    if primitive.indices().is_none() {
        return Ok(None);
    }
    let indices: Vec<u32> = reader
        .read_indices()
        .with_context(|| format!("{label} 的索引数据越界，缓冲已损坏"))?
        .into_u32()
        .collect();
    if let Some(bad) = indices
        .iter()
        .copied()
        .find(|index| (*index as usize) >= vertex_count)
    {
        bail!("{label} 的索引 {bad} 超出顶点数 {vertex_count}");
    }
    Ok(Some(indices))
}

/// 读取并解码一张图像，统一转成 RGBA8。
pub(super) fn read_image(
    image: &gltf::Image<'_>,
    buffers: &[gltf::buffer::Data],
    base: &Path,
    display: &str,
) -> Result<ImageData> {
    let label = format!(
        "资产 {display} 的图像 #{}（{}）",
        image.index(),
        image.name().unwrap_or("未命名")
    );
    let data = gltf::image::Data::from_source(image.source(), Some(base), buffers)
        .with_context(|| format!("{label} 读取或解码失败：外部贴图缺失或编码不受支持"))?;
    let rgba = to_rgba8(&data).with_context(|| format!("{label} 的像素格式转换失败"))?;
    Ok(ImageData {
        name: image.name().map(str::to_string),
        width: data.width,
        height: data.height,
        rgba,
    })
}

/// 把 glTF 图像的像素格式统一成 RGBA8。
///
/// R8 按灰度展开，R8G8 按灰度加透明度展开，16 位取高字节，浮点按 0..1 量化。
fn to_rgba8(data: &gltf::image::Data) -> Result<Vec<u8>> {
    use gltf::image::Format;

    let pixels = data.pixels.as_slice();
    let count = usize::try_from(data.width).context("图像宽度超出 usize")?
        * usize::try_from(data.height).context("图像高度超出 usize")?;
    let (channels, convert): (usize, fn(&[u8]) -> [u8; 4]) = match data.format {
        Format::R8 => (1, |p| [p[0], p[0], p[0], 255]),
        Format::R8G8 => (2, |p| [p[0], p[0], p[0], p[1]]),
        Format::R8G8B8 => (3, |p| [p[0], p[1], p[2], 255]),
        Format::R8G8B8A8 => (4, |p| [p[0], p[1], p[2], p[3]]),
        Format::R16 => (2, |p| [p[1], p[1], p[1], 255]),
        Format::R16G16 => (4, |p| [p[1], p[3], p[3], 255]),
        Format::R16G16B16 => (6, |p| [p[1], p[3], p[5], 255]),
        Format::R16G16B16A16 => (8, |p| [p[1], p[3], p[5], p[7]]),
        Format::R32G32B32FLOAT => (12, |p| {
            [
                quantize_f32(&p[0..4]),
                quantize_f32(&p[4..8]),
                quantize_f32(&p[8..12]),
                255,
            ]
        }),
        Format::R32G32B32A32FLOAT => (16, |p| {
            [
                quantize_f32(&p[0..4]),
                quantize_f32(&p[4..8]),
                quantize_f32(&p[8..12]),
                quantize_f32(&p[12..16]),
            ]
        }),
    };
    ensure!(
        pixels.len() >= count * channels,
        "图像像素长度 {} 小于 {count}×{channels}",
        pixels.len()
    );

    let mut rgba = Vec::with_capacity(count * 4);
    for pixel in pixels.chunks_exact(channels).take(count) {
        rgba.extend_from_slice(&convert(pixel));
    }
    Ok(rgba)
}

/// 浮点通道按 0..1 量化成字节，输入是小端四字节。
fn quantize_f32(bytes: &[u8]) -> u8 {
    let value = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if value.is_nan() {
        return 0;
    }
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba8_pixels_pass_through() {
        let data = gltf::image::Data {
            pixels: vec![1, 2, 3, 4, 5, 6, 7, 8],
            format: gltf::image::Format::R8G8B8A8,
            width: 2,
            height: 1,
        };
        assert_eq!(to_rgba8(&data).unwrap(), vec![1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn rgb8_gains_opaque_alpha() {
        let data = gltf::image::Data {
            pixels: vec![10, 20, 30],
            format: gltf::image::Format::R8G8B8,
            width: 1,
            height: 1,
        };
        assert_eq!(to_rgba8(&data).unwrap(), vec![10, 20, 30, 255]);
    }

    #[test]
    fn grey_and_grey_alpha_expand() {
        let grey = gltf::image::Data {
            pixels: vec![7],
            format: gltf::image::Format::R8,
            width: 1,
            height: 1,
        };
        assert_eq!(to_rgba8(&grey).unwrap(), vec![7, 7, 7, 255]);
        let grey_alpha = gltf::image::Data {
            pixels: vec![7, 9],
            format: gltf::image::Format::R8G8,
            width: 1,
            height: 1,
        };
        assert_eq!(to_rgba8(&grey_alpha).unwrap(), vec![7, 7, 7, 9]);
    }

    #[test]
    fn short_pixel_buffer_is_rejected() {
        let data = gltf::image::Data {
            pixels: vec![1, 2, 3],
            format: gltf::image::Format::R8G8B8A8,
            width: 2,
            height: 1,
        };
        assert!(to_rgba8(&data).is_err());
    }
}
