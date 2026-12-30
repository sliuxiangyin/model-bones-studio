//! Dense base-colour layers, independent of the order of unused embedded maps.
use super::{NO_TEXTURE_LAYER, Vertex};
use anyhow::{Context, Result, anyhow};
use image::{ImageFormat, ImageReader};
use std::io::Cursor;

pub(super) fn compact(vertices: &mut [Vertex]) -> Vec<u32> {
    let mut images = Vec::new();
    let mut slots = std::collections::HashMap::new();
    for v in vertices {
        let source = v.tex_layer;
        if source != NO_TEXTURE_LAYER {
            v.tex_layer = *slots.entry(source).or_insert_with(|| {
                images.push(source);
                (images.len() - 1) as u32
            });
        }
    }
    images
}

fn source<'a>(image: gltf::Image<'_>, blob: &'a [u8]) -> Result<(&'a [u8], ImageFormat)> {
    let (bytes, mime_type) = match image.source() {
        gltf::image::Source::View { view, mime_type } => {
            let start = view.offset();
            let end = start
                .checked_add(view.length())
                .context("image size overflow")?;
            anyhow::ensure!(end <= blob.len(), "image buffer view is out of bounds");
            (&blob[start..end], mime_type)
        }
        gltf::image::Source::Uri { uri, .. } => {
            return Err(anyhow!(
                "embedded GLB image uses unsupported external URI {uri}"
            ));
        }
    };
    let format = match mime_type {
        "image/png" => image::ImageFormat::Png,
        "image/jpeg" => image::ImageFormat::Jpeg,
        other => return Err(anyhow!("unsupported image MIME type {other}")),
    };

    Ok((bytes, format))
}

fn decode((bytes, format): (&[u8], ImageFormat), size: u32) -> Result<Vec<u8>> {
    let decoded = image::load_from_memory_with_format(bytes, format)?;
    let resized = if (decoded.width(), decoded.height()) == (size, size) {
        decoded
    } else {
        decoded.resize_exact(size, size, image::imageops::FilterType::Triangle)
    };
    Ok(resized.into_rgba8().into_raw())
}

fn decode_cached(
    cache: Option<&std::path::Path>,
    id: u32,
    bytes: &[u8],
    format: ImageFormat,
    size: u32,
) -> Result<Vec<u8>> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    // Fixed slots across revisions. At most 16 x 2K, 32 x 1K and 64 x 512 per project.
    let slots = match size {
        2048 => 16,
        1024 => 32,
        512 => 64,
        _ => 0,
    };
    let Some(dir) = cache.filter(|_| id < slots) else {
        return decode((bytes, format), size);
    };
    let path = dir.join(format!("rgba-{size}-{id}.bin"));
    let len = (size * size * 4) as usize;
    let mut signature = Sha256::new();
    signature.update(b"triangle-rgba8-v1");
    signature.update(format.to_mime_type().as_bytes());
    signature.update(size.to_le_bytes());
    signature.update(bytes);
    let profile = std::env::var_os("MBS_LOAD_PROFILE").is_some();
    if let Ok(mut file) = std::fs::File::open(&path)
        && file.metadata().is_ok_and(|m| m.len() == (len + 32) as u64)
    {
        let mut pixels = vec![0; len];
        let mut tag = [0; 32];
        if file.read_exact(&mut pixels).is_ok()
            && file.read_exact(&mut tag).is_ok()
            && signature.clone().chain_update(&pixels).finalize()[..] == tag
        {
            if profile {
                println!("[load] texture hit {id} {size}px");
            }
            return Ok(pixels);
        }
    }
    let mut pixels = decode((bytes, format), size)?;
    let tag = signature.chain_update(&pixels).finalize();
    pixels.reserve_exact(tag.len());
    pixels.extend_from_slice(&tag);
    if let Err(error) = crate::project::write_atomic(&path, &pixels)
        && profile
    {
        eprintln!("[load] texture cache skipped: {error:#}");
    }
    pixels.truncate(len);
    Ok(pixels)
}

pub fn base_color_layers(
    file: &gltf::Gltf,
    ids: &[u32],
    limit: u32,
) -> Result<(u32, Vec<Vec<u8>>)> {
    base_color_layers_until(file, ids, limit, || false)
}

/// Check cancellation between bounded batches; a decoder already in flight may finish.
pub fn base_color_layers_until(
    file: &gltf::Gltf,
    ids: &[u32],
    limit: u32,
    cancelled: impl Fn() -> bool,
) -> Result<(u32, Vec<Vec<u8>>)> {
    cached_layers(file, ids, limit, None, cancelled)
}

/// Cache only within the explicitly supplied project, never the current UI selection.
pub fn cached_layers(
    file: &gltf::Gltf,
    ids: &[u32],
    limit: u32,
    cache: Option<&std::path::Path>,
    cancelled: impl Fn() -> bool,
) -> Result<(u32, Vec<Vec<u8>>)> {
    if ids.is_empty() {
        return Ok((1, vec![vec![255; 4]]));
    }
    let blob = file.blob.as_deref().context("missing binary chunk")?;
    let mut sources = Vec::new();
    let mut size = 1;
    for &id in ids {
        let image = file
            .document
            .images()
            .nth(id as usize)
            .context("missing base color image")?;
        let (bytes, format) = source(image, blob)?;
        let (w, h) = ImageReader::with_format(Cursor::new(bytes), format).into_dimensions()?;
        let edge = w.max(h).min(limit);
        size = size.max(edge.next_power_of_two().min(limit));
        sources.push((bytes, format, w.max(h)));
    }
    let mut layers = Vec::with_capacity(ids.len());
    // Bound peak memory: never decode two 8K maps together.
    while layers.len() < ids.len() {
        anyhow::ensure!(!cancelled(), "texture load cancelled");
        let i = layers.len();
        let one = |j: usize| {
            let (bytes, format, _) = sources[j];
            decode_cached(cache, ids[j], bytes, format, size)
                .with_context(|| format!("base color image {}", ids[j]))
        };
        if sources[i].2 <= 4096 && i + 1 < ids.len() && sources[i + 1].2 <= 4096 {
            let (first, second) = std::thread::scope(|scope| {
                let job = scope.spawn(|| one(i));
                let second = one(i + 1);
                (
                    job.join()
                        .unwrap_or_else(|_| Err(anyhow!("image decoder panicked"))),
                    second,
                )
            });
            layers.push(first?);
            layers.push(second?);
        } else {
            layers.push(one(i)?);
        }
    }
    Ok((size, layers))
}

/// Compatibility helper for callers that explicitly request all images in document order.
pub fn load_textures(document: &gltf::Document, blob: &[u8]) -> Result<Vec<Vec<u8>>> {
    document
        .images()
        .map(|img| decode(source(img, blob)?, crate::runtime::texture_size()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_preserves_pixels_and_recovers_from_invalid_entries() -> Result<()> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../workspace/tests")
            .join(format!("texture-unit-{}", std::process::id()));
        let path = dir.join("rgba-512-0.bin");
        let png = |value| -> Result<Vec<u8>> {
            let mut output = Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(3, 2, image::Rgba([value, 77, 33, 128]))
                .write_to(&mut output, ImageFormat::Png)?;
            Ok(output.into_inner())
        };
        let src = png(11)?;
        let expected = decode((&src, ImageFormat::Png), 512)?;
        let load = |bytes: &[u8]| decode_cached(Some(&dir), 0, bytes, ImageFormat::Png, 512);
        assert_eq!(load(&src)?, expected);
        let valid = std::fs::read(&path)?;
        assert_eq!(load(&src)?, expected);
        let mut corrupt = valid.clone();
        corrupt[10] ^= 1;
        std::fs::write(&path, corrupt)?;
        assert_eq!(load(&src)?, expected);
        assert_eq!(std::fs::read(&path)?, valid);
        std::fs::write(&path, b"short")?;
        assert_eq!(load(&src)?, expected);
        let changed = png(79)?;
        assert_eq!(load(&changed)?, decode((&changed, ImageFormat::Png), 512)?);
        assert_ne!(std::fs::read(&path)?, valid);
        assert_eq!(
            decode_cached(Some(&path), 0, &src, ImageFormat::Png, 512)?,
            expected
        );
        std::fs::remove_file(path)?;
        std::fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn sparse_and_shared_images_are_dense() {
        let mut vs = [7, NO_TEXTURE_LAYER, 2, 7].map(|tex_layer| Vertex {
            tex_layer,
            ..bytemuck::Zeroable::zeroed()
        });
        assert_eq!(compact(&mut vs), [7, 2]);
        assert_eq!(vs.map(|v| v.tex_layer), [0, NO_TEXTURE_LAYER, 1, 0]);
    }
}
