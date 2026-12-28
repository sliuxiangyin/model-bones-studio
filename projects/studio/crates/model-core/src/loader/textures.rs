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
        let (bytes, format, edge) = sources[i];
        let one = || {
            decode((bytes, format), size).with_context(|| format!("base color image {}", ids[i]))
        };
        if edge <= 4096 && i + 1 < ids.len() && sources[i + 1].2 <= 4096 {
            let (b, f, _) = sources[i + 1];
            let (first, second) = std::thread::scope(|scope| {
                let job = scope.spawn(one);
                let second = decode((b, f), size)
                    .with_context(|| format!("base color image {}", ids[i + 1]));
                (
                    job.join()
                        .unwrap_or_else(|_| Err(anyhow!("image decoder panicked"))),
                    second,
                )
            });
            layers.push(first?);
            layers.push(second?);
        } else {
            layers.push(one()?);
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
    fn sparse_and_shared_images_are_dense() {
        let mut vs = [7, NO_TEXTURE_LAYER, 2, 7].map(|tex_layer| Vertex {
            tex_layer,
            ..bytemuck::Zeroable::zeroed()
        });
        assert_eq!(compact(&mut vs), [7, 2]);
        assert_eq!(vs.map(|v| v.tex_layer), [0, NO_TEXTURE_LAYER, 1, 0]);
    }
}
