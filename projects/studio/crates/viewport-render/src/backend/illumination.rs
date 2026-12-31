//! Per-model material-preview job. A swap drops the receiver, never reusing its results.
use super::{GpuRenderer, ShadingMode};
use std::sync::mpsc;

pub(super) struct DeferredLight {
    texture: wgpu::Texture,
    samples: Option<Vec<Vec<u8>>>,
    size: u32,
    pending: Option<mpsc::Receiver<(u32, Vec<u8>)>>,
}

// Keep exactly the same texels as the 4x4 samples per cell used below, not a full 4K copy.
fn compact(pixels: &[u8], size: u32) -> Vec<u8> {
    let step = (size as usize / 1024).max(1);
    if step == 1 {
        return pixels.to_vec();
    }
    let mut out = Vec::with_capacity(1024 * 1024 * 4);
    for row in pixels.chunks_exact(size as usize * 4).step_by(step) {
        for px in row.chunks_exact(4 * step) {
            out.extend_from_slice(&px[..4]);
        }
    }
    out
}

impl DeferredLight {
    pub(super) fn new(
        texture: wgpu::Texture,
        queue: &wgpu::Queue,
        layers: Vec<Vec<u8>>,
        size: u32,
    ) -> Self {
        // Retain the old estimator only for explicit comparison runs.
        if std::env::var_os("MBS_LEGACY_UNBAKE").as_deref() != Some(std::ffi::OsStr::new("1")) {
            return Self {
                texture,
                samples: None,
                size,
                pending: None,
            };
        }
        let neutral = vec![255; ILLUMINATION_GRID * ILLUMINATION_GRID * 4];
        let mut samples = Vec::new();
        for (i, layer) in layers.into_iter().enumerate() {
            write(queue, &texture, i as u32, &neutral);
            samples.push(if size <= 1024 {
                layer
            } else {
                compact(&layer, size)
            });
        }
        Self {
            texture,
            samples: Some(samples),
            size: size.min(1024),
            pending: None,
        }
    }
    fn start(&mut self) {
        let Some(layers) = self.samples.take() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let size = self.size;
        std::thread::spawn(move || {
            for (i, pixels) in layers.into_iter().enumerate() {
                let map = build_illumination_map(&pixels, size);
                if tx.send((i as u32, map)).is_err() {
                    break;
                }
            }
        });
    }
}

fn write(queue: &wgpu::Queue, texture: &wgpu::Texture, layer: u32, map: &[u8]) {
    let side = ILLUMINATION_GRID as u32;
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        },
        map,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(side * 4),
            rows_per_image: Some(side),
        },
        wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
    );
}

impl GpuRenderer {
    /// Offline captures wait for the same deferred illumination maps as the UI.
    pub fn finish_preview_light(&mut self) {
        self.light.start();
        if let Some(rx) = self.light.pending.take() {
            for (id, map) in rx {
                write(&self.queue, &self.light.texture, id, &map);
            }
        }
    }

    pub(crate) fn poll_light(&mut self, shading: ShadingMode) -> bool {
        if shading != ShadingMode::MaterialPreview {
            return false;
        }
        self.light.start();
        let Some(rx) = &self.light.pending else {
            return false;
        };
        match rx.try_recv() {
            Ok((id, map)) => {
                write(&self.queue, &self.light.texture, id, &map);
                true
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.light.pending = None;
                false
            }
            Err(mpsc::TryRecvError::Empty) => false,
        }
    }
}

/// Side of the illumination grid, in texels of the uploaded base-colour map.
///
/// The grid is coarse on purpose: it only carries the low frequency part of
/// the baked light, and 256 keeps the row stride at the 256-byte alignment a
/// texture upload wants.
pub(super) const ILLUMINATION_GRID: usize = 256;

/// Divide the baked light back out of a base-colour layer.
///
/// Exported base-colour maps are often *baked*: the exporter multiplied AO,
/// cavity and its own light into the image, so the map is far darker (and
/// tinted) than the material it stands for -- the nren-12 body map averages
/// 39/255 -- and every lighting preset ends up looking the same. Blender
/// hides the problem by not using the map at all.
///
/// The local illumination is estimated from a blurred copy of the map itself
/// and stored per cell as `local / reference`. The shader divides the
/// sampled colour by it, which cancels the baked light and its colour cast
/// and leaves the flat, readable albedo Blender's Material Preview shows. A
/// map that was not baked stays at 1.0 everywhere and is left untouched.
fn build_illumination_map(pixels: &[u8], size: u32) -> Vec<u8> {
    let grid = ILLUMINATION_GRID;
    let side = size as usize;
    let mut out = vec![255u8; grid * grid * 4];
    if side < grid || size % grid as u32 != 0 || pixels.len() < side * side * 4 {
        return out;
    }
    let cell = side / grid;

    // Cell averages of the map, in display space: the map is authored in
    // sRGB, so this is the colour a viewer sees. Only the low frequency of
    // the baked light matters here, so each cell is sampled on a 4x4 grid
    // instead of every texel -- a full pass over a TEXTURE_SIZE map is far too
    // slow in a debug build.
    let mut light = vec![[0f32; 3]; grid * grid];
    let step = (cell / 4).max(1);
    for gy in 0..grid {
        for gx in 0..grid {
            let mut sum = [0f32; 3];
            let mut count = 0f32;
            for y in (gy * cell..(gy + 1) * cell).step_by(step) {
                for x in (gx * cell..(gx + 1) * cell).step_by(step) {
                    let index = (y * side + x) * 4;
                    sum[0] += pixels[index] as f32 / 255.0;
                    sum[1] += pixels[index + 1] as f32 / 255.0;
                    sum[2] += pixels[index + 2] as f32 / 255.0;
                    count += 1.0;
                }
            }
            let count = count.max(1.0);
            light[gy * grid + gx] = [sum[0] / count, sum[1] / count, sum[2] / count];
        }
    }
    blur_grid(&mut light, grid, 3);

    // Statistics over a subsample: how much darker the map is than its own
    // bright parts tells a baked map from a plain one, and the median ratio
    // tells the material's own brightness.
    let mut luminances = Vec::with_capacity(1024 * 1024);
    let mut ratios = Vec::with_capacity(1024 * 1024);
    for gy in 0..grid {
        for gx in 0..grid {
            let local = sample_light(&light, grid, gx as f32, gy as f32);
            let mut y = gy * cell;
            while y < (gy + 1) * cell {
                let mut x = gx * cell;
                while x < (gx + 1) * cell {
                    let index = (y * side + x) * 4;
                    let texel = [
                        pixels[index] as f32 / 255.0,
                        pixels[index + 1] as f32 / 255.0,
                        pixels[index + 2] as f32 / 255.0,
                    ];
                    luminances.push(luminance(texel));
                    // Per channel: the baked light is coloured (a warm key
                    // light makes the red channel brighter than the blue one),
                    // so each channel needs its own reference.
                    ratios.push([
                        texel[0] / local[0].max(0.02),
                        texel[1] / local[1].max(0.02),
                        texel[2] / local[2].max(0.02),
                    ]);
                    x += step;
                }
                y += step;
            }
        }
    }

    let median = percentile(&mut luminances, 0.5);
    let bright = percentile(&mut luminances, 0.95);
    // The material's own colour: the median per-channel ratio of the map to
    // its local light.
    let mut reference = [0f32; 3];
    for channel in 0..3 {
        let mut values: Vec<f32> = ratios.iter().map(|ratio| ratio[channel]).collect();

        reference[channel] = percentile(&mut values, 0.5).clamp(0.02, 1.0);
    }
    // A uniformly dark map is a real dark material (eyes, hair), not a baked
    // one: leave it alone.
    let baked = if median < 0.03 {
        0.0
    } else {
        ((bright / median.max(0.02) - 1.4) / 1.6).clamp(0.0, 1.0)
    };
    if baked <= 0.0 {
        return out;
    }
    for gy in 0..grid {
        for gx in 0..grid {
            let local = sample_light(&light, grid, gx as f32, gy as f32);
            let base = (gy * grid + gx) * 4;
            for channel in 0..3 {
                let ratio = local[channel] / reference[channel];
                let value = (1.0 + baked * (ratio - 1.0)).clamp(0.0, 1.0);
                out[base + channel] = (value * 255.0).round() as u8;
            }
        }
    }
    out
}

/// Display-space luminance of an RGB triple.
fn luminance(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// Separable box blur over a square grid of RGB triples, in place.
fn blur_grid(grid: &mut [[f32; 3]], side: usize, radius: usize) {
    let mut temp = vec![[0f32; 3]; grid.len()];
    for _ in 0..2 {
        for y in 0..side {
            for x in 0..side {
                let lo = x.saturating_sub(radius);
                let hi = (x + radius + 1).min(side);
                let mut sum = [0f32; 3];
                for i in lo..hi {
                    let value = grid[y * side + i];
                    sum[0] += value[0];
                    sum[1] += value[1];
                    sum[2] += value[2];
                }
                let count = (hi - lo) as f32;
                temp[y * side + x] = [sum[0] / count, sum[1] / count, sum[2] / count];
            }
        }
        for y in 0..side {
            for x in 0..side {
                let lo = y.saturating_sub(radius);
                let hi = (y + radius + 1).min(side);
                let mut sum = [0f32; 3];
                for i in lo..hi {
                    let value = temp[i * side + x];
                    sum[0] += value[0];
                    sum[1] += value[1];
                    sum[2] += value[2];
                }
                let count = (hi - lo) as f32;
                grid[y * side + x] = [sum[0] / count, sum[1] / count, sum[2] / count];
            }
        }
    }
}

/// Bilinear sample of the coarse light field, in grid coordinates.
fn sample_light(light: &[[f32; 3]], side: usize, gx: f32, gy: f32) -> [f32; 3] {
    let x0 = gx.floor().clamp(0.0, (side - 1) as f32) as usize;
    let y0 = gy.floor().clamp(0.0, (side - 1) as f32) as usize;
    let x1 = (x0 + 1).min(side - 1);
    let y1 = (y0 + 1).min(side - 1);
    let fx = (gx - gx.floor()).clamp(0.0, 1.0);
    let fy = (gy - gy.floor()).clamp(0.0, 1.0);
    let mut out = [0f32; 3];
    for channel in 0..3 {
        let top = light[y0 * side + x0][channel] * (1.0 - fx) + light[y0 * side + x1][channel] * fx;
        let bottom =
            light[y1 * side + x0][channel] * (1.0 - fx) + light[y1 * side + x1][channel] * fx;
        out[channel] = top * (1.0 - fy) + bottom * fy;
    }
    out
}

/// Exact order statistic without sorting all samples.
fn percentile(sorted: &mut [f32], fraction: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    let index = ((sorted.len() - 1) as f32 * fraction).round() as usize;
    *sorted.select_nth_unstable_by(index, f32::total_cmp).1
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_matches_sorted_percentiles() {
        let mut values = [3., 1., 1., 5., 2., 4.];
        assert_eq!(percentile(&mut values, 0.5), 3.);
        assert_eq!(percentile(&mut values, 0.95), 5.);
    }
    #[test]
    fn compact_samples_preserve_rgb_and_coordinates() {
        let mut pixels = vec![0; 2048 * 2048 * 4];
        pixels[(2048 * 6 + 4) * 4..(2048 * 6 + 4) * 4 + 4].copy_from_slice(&[1, 2, 3, 255]);
        let small = compact(&pixels, 2048);
        assert_eq!(small.len(), 1024 * 1024 * 4);
        assert_eq!(
            &small[(1024 * 3 + 2) * 4..(1024 * 3 + 2) * 4 + 4],
            &[1, 2, 3, 255]
        );
    }
}
