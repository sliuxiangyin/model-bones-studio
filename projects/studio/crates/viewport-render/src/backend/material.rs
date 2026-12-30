//! Linear normal XY / roughness / metallic maps. The base-colour array stays sRGB.
use model_core::loader::{MeshPart, cached_layers};
use std::collections::HashMap;
use std::path::Path;
use wgpu::{TextureFormat as Format, TextureViewDimension as Dim};

pub(super) fn layout(binding: u32) -> wgpu::BindGroupLayoutEntry {
    let vertex = binding == 3;
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: if vertex {
            wgpu::ShaderStages::VERTEX
        } else {
            wgpu::ShaderStages::FRAGMENT
        },
        ty: wgpu::BindingType::Texture {
            sample_type: if vertex {
                wgpu::TextureSampleType::Uint
            } else {
                wgpu::TextureSampleType::Float { filterable: true }
            },
            view_dimension: match binding {
                3 => Dim::D2,
                6 => Dim::D3,
                _ => Dim::D2Array,
            },
            multisampled: false,
        },
        count: None,
    }
}
fn texture(
    device: &wgpu::Device,
    format: Format,
    w: u32,
    h: u32,
    layers: u32,
    volume: bool,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("preview material"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: if volume {
            wgpu::TextureDimension::D3
        } else {
            wgpu::TextureDimension::D2
        },
        format,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}
fn write(q: &wgpu::Queue, t: &wgpu::Texture, z: u32, bytes: &[u8]) {
    let mut size = t.size();
    let pitch = size.width
        * if t.format() == Format::Rgba16Float {
            8
        } else {
            4
        };
    size.depth_or_array_layers = bytes.len() as u32 / (pitch * size.height);
    q.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: t,
            mip_level: 0,
            origin: wgpu::Origin3d { x: 0, y: 0, z },
            aspect: wgpu::TextureAspect::All,
        },
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(pitch),
            rows_per_image: Some(size.height),
        },
        size,
    );
}
fn map(file: &gltf::Gltf, id: Option<u32>, size: u32, cache: Option<&Path>) -> Option<Vec<u8>> {
    let id = id?;
    match cached_layers(file, &[id], size, cache, || false) {
        Ok((edge, mut layers)) => {
            let bytes = layers.pop()?;
            if edge == size {
                return Some(bytes);
            }
            let src = image::RgbaImage::from_raw(edge, edge, bytes)?;
            Some(
                image::imageops::resize(&src, size, size, image::imageops::FilterType::Triangle)
                    .into_raw(),
            )
        }
        Err(e) => {
            eprintln!("Preview map {id} skipped: {e}");
            None
        }
    }
}
// Low 16 bits identify a pair of texture sources. Factors remain per primitive,
// even for materials sharing all their textures or having no base colour texture.
fn key(layer: u32, rough: f32, metal: f32) -> u32 {
    let byte = |x: f32| (x.clamp(0., 1.) * 255.).round() as u32;
    layer | (byte(rough) << 16) | (byte(metal) << 24)
}
pub(super) fn views(
    device: &wgpu::Device,
    q: &wgpu::Queue,
    source: Option<(&gltf::Gltf, &[MeshPart], Option<&Path>)>,
    cancel: &dyn Fn() -> bool,
) -> anyhow::Result<[wgpu::TextureView; 4]> {
    let parts = source.map_or(&[][..], |s| s.1);
    let count = parts
        .iter()
        .map(|p| p.vertex_start + p.vertex_count)
        .max()
        .unwrap_or(1);
    let rows = count.max(1).div_ceil(2048);
    anyhow::ensure!(
        rows <= device.limits().max_texture_dimension_2d as usize,
        "preview vertex map too large"
    );
    let mut indices = vec![key(0, 0.65, 0.); rows * 2048];
    let mut slots = HashMap::new();
    if let Some((file, _, _cache)) = source {
        let nodes: Vec<_> = file.nodes().collect();
        for part in parts {
            let Some(prim) = nodes
                .get(part.source_node)
                .and_then(|n| n.mesh())
                .and_then(|m| m.primitives().nth(part.primitive))
            else {
                continue;
            };
            let mat = prim.material();
            let p = mat.pbr_metallic_roughness();
            let normal = mat.normal_texture().filter(|m| m.tex_coord() == 0);
            let mr = p
                .metallic_roughness_texture()
                .filter(|m| m.tex_coord() == 0);
            let scale = normal.as_ref().map_or(1., |n| n.scale());
            let pair = (
                normal.map(|n| n.texture().source().index() as u32),
                mr.map(|n| n.texture().source().index() as u32),
                scale.to_bits(),
            );
            let next = slots.len() as u32 + 1;
            let layer = if pair.0.is_none() && pair.1.is_none() {
                0
            } else {
                *slots.entry(pair).or_insert(next)
            };
            indices[part.vertex_start..part.vertex_start + part.vertex_count].fill(key(
                layer,
                p.roughness_factor(),
                p.metallic_factor(),
            ));
        }
    }
    let ids = texture(device, Format::R32Uint, 2048, rows as u32, 1, false);
    write(q, &ids, 0, bytemuck::cast_slice(&indices));
    let layers = slots.len() as u32 + 1;
    anyhow::ensure!(
        layers <= device.limits().max_texture_array_layers,
        "too many preview material maps"
    );
    let size = match layers {
        1 => 1,
        2..=16 => 1024,
        17..=64 => 512,
        _ => 256,
    };
    let maps = texture(device, Format::Rgba8Unorm, size, size, layers, false);
    let mut packed = [128u8, 128, 255, 255].repeat((size * size) as usize);
    write(q, &maps, 0, &packed);
    if let Some((file, _, _cache)) = source {
        for ((n, m, s), layer) in slots {
            anyhow::ensure!(!cancel(), "material load cancelled");
            let normal = map(file, n, size, _cache);
            let mr = map(file, m, size, _cache);
            let scale = f32::from_bits(s);
            for (i, pixel) in packed.chunks_exact_mut(4).enumerate() {
                let mut xy = [128, 128];
                if let Some(data) = &normal {
                    let x = data[4 * i] as f32 / 127.5 - 1.;
                    let y = data[4 * i + 1] as f32 / 127.5 - 1.;
                    let z = data[4 * i + 2] as f32 / 127.5 - 1.;
                    let f = scale / ((x * x + y * y) * scale * scale + z * z).sqrt().max(1e-6);
                    xy = [x, y].map(|v| ((v * f + 1.) * 127.5).round() as u8);
                }
                let [rough, metal] = mr
                    .as_ref()
                    .map_or([255, 255], |a| [a[4 * i + 1], a[4 * i + 2]]);
                pixel.copy_from_slice(&[xy[0], xy[1], rough, metal]);
            }
            write(q, &maps, layer, &packed);
        }
    }
    let env = texture(device, Format::Rgba16Float, 128, 64, 7, false);
    write(q, &env, 0, include_bytes!("../../assets/forest.rgba16f"));
    let agx = texture(device, Format::Rgba8Unorm, 33, 33, 33, true);
    write(q, &agx, 0, include_bytes!("../../assets/agx.rgba8"));
    Ok([
        ids.create_view(&Default::default()),
        maps.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(Dim::D2Array),
            ..Default::default()
        }),
        env.create_view(&Default::default()),
        agx.create_view(&Default::default()),
    ])
}
#[test]
fn material_channel_order() {
    assert_eq!(key(5, 0.5, 1.), 0xff800005);
    assert_eq!(key(0, 1., 0.), 0x00ff0000);
}
