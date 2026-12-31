//! 环境纹理：背景、漫反射辐照度与镜面预滤波 mip 链的上传。
//!
//! 全部按 `Rgba16Float` 上传：HDR 辐射度超出 0..1，且该格式在所有后端都可线性过滤。
//! 预计算在 CPU 上完成（见 `environment::ibl`），同一张环境图只上传一次，
//! 由 `SceneResources` 按解码对象缓存。

use anyhow::{Context, Result, ensure};

use crate::environment::{HdrImage, IblMaps, SPECULAR_LEVELS, build_ibl};

use super::super::device::GpuContext;

/// 一次上传后的环境纹理组。
pub struct GpuEnvironment {
    pub background: wgpu::Texture,
    pub irradiance: wgpu::Texture,
    pub specular: wgpu::Texture,
    pub background_view: wgpu::TextureView,
    pub irradiance_view: wgpu::TextureView,
    pub specular_view: wgpu::TextureView,
    /// 本次实际上传的镜面 mip 级数：不超过纹理尺寸允许的上限。
    pub specular_levels: u32,
}

/// 由环境图预计算并上传三张纹理。
pub fn create_environment(context: &GpuContext, image: &HdrImage) -> Result<GpuEnvironment> {
    let maps = build_ibl(image).context("环境图预计算失败")?;
    upload_maps(context, image, &maps)
}

/// 没有环境图时使用的 1×1 黑色占位，着色器按标志位不采样它。
pub fn create_empty_environment(context: &GpuContext) -> Result<GpuEnvironment> {
    let black = HdrImage {
        width: 1,
        height: 1,
        rgb: vec![0.0, 0.0, 0.0],
    };
    let maps = IblMaps {
        irradiance: black.clone(),
        specular: vec![black.clone(); SPECULAR_LEVELS as usize],
    };
    upload_maps(context, &black, &maps)
}

fn upload_maps(context: &GpuContext, image: &HdrImage, maps: &IblMaps) -> Result<GpuEnvironment> {
    ensure!(
        maps.specular.len() == SPECULAR_LEVELS as usize,
        "镜面预滤波级数 {} 与约定的 {SPECULAR_LEVELS} 不一致",
        maps.specular.len()
    );
    let background = create_hdr_texture(context, "stage-env-background", &[image])?;
    let irradiance = create_hdr_texture(context, "stage-env-irradiance", &[&maps.irradiance])?;
    let levels: Vec<&HdrImage> = maps.specular.iter().collect();
    let specular = create_hdr_texture(context, "stage-env-specular", &levels)?;
    let specular_levels = specular.mip_level_count();
    Ok(GpuEnvironment {
        background_view: background.create_view(&wgpu::TextureViewDescriptor::default()),
        irradiance_view: irradiance.create_view(&wgpu::TextureViewDescriptor::default()),
        specular_view: specular.create_view(&wgpu::TextureViewDescriptor::default()),
        background,
        irradiance,
        specular,
        specular_levels,
    })
}

/// 一张纹理按边长允许的最大 mip 级数：1×1 只有 1 级，每翻倍加 1 级。
fn max_mip_levels(width: u32, height: u32) -> u32 {
    1 + width.max(height).max(1).ilog2()
}

/// 建一张 `Rgba16Float` 纹理并按 mip 层级写入；`levels[0]` 是第 0 级。
///
/// 超过纹理尺寸允许的级数时只上传前几级（1×1 的占位环境即如此），
/// 调用方按实际上传级数使用镜面预滤波链。
fn create_hdr_texture(
    context: &GpuContext,
    label: &str,
    levels: &[&HdrImage],
) -> Result<wgpu::Texture> {
    let base = levels
        .first()
        .ok_or_else(|| anyhow::anyhow!("环境纹理 {label} 没有任何层级"))?;
    let count = levels
        .len()
        .min(max_mip_levels(base.width, base.height) as usize);
    for (index, level) in levels.iter().take(count).enumerate() {
        level.validate()?;
        let expected = if index == 0 {
            (base.width, base.height)
        } else {
            let previous = levels[index - 1];
            ((previous.width / 2).max(1), (previous.height / 2).max(1))
        };
        ensure!(
            (level.width, level.height) == expected,
            "环境纹理 {label} 第 {index} 级尺寸 {}x{} 与 mip 链要求的 {}x{} 不一致",
            level.width,
            level.height,
            expected.0,
            expected.1
        );
    }
    let texture = context.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: base.width,
            height: base.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: count as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for (index, level) in levels.iter().take(count).enumerate() {
        let bytes = rgba16_bytes(level);
        context.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: index as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(level.width * 8),
                rows_per_image: Some(level.height),
            },
            wgpu::Extent3d {
                width: level.width,
                height: level.height,
                depth_or_array_layers: 1,
            },
        );
    }
    Ok(texture)
}

/// 把线性 RGB 图转成 `Rgba16Float` 的字节（每像素 8 字节，alpha 固定 1）。
pub fn rgba16_bytes(image: &HdrImage) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(image.rgb.len() / 3 * 8);
    for pixel in image.rgb.chunks_exact(3) {
        for channel in pixel {
            bytes.extend_from_slice(&f32_to_f16(*channel).to_le_bytes());
        }
        bytes.extend_from_slice(&f32_to_f16(1.0).to_le_bytes());
    }
    bytes
}

/// 单精度转半精度（截断舍入，足够用于环境辐射度）。
pub fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32;
    let mantissa = bits & 0x007f_ffff;
    if exponent == 0xff {
        return sign | 0x7c00 | if mantissa != 0 { 0x0200 } else { 0 };
    }
    let half_exponent = exponent - 127 + 15;
    if half_exponent >= 0x1f {
        return sign | 0x7c00;
    }
    if half_exponent <= 0 {
        if half_exponent < -10 {
            return sign;
        }
        let full = mantissa | 0x0080_0000;
        let shift = (14 - half_exponent) as u32;
        return sign | ((full >> shift) as u16);
    }
    sign | ((half_exponent as u16) << 10) | ((mantissa >> 13) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mip_levels_follow_the_texture_size() {
        assert_eq!(max_mip_levels(1, 1), 1);
        assert_eq!(max_mip_levels(16, 8), 5);
        assert_eq!(max_mip_levels(256, 128), 9);
        assert_eq!(max_mip_levels(3, 7), 3);
    }

    #[test]
    fn half_conversion_matches_known_values() {
        assert_eq!(f32_to_f16(0.0), 0x0000);
        assert_eq!(f32_to_f16(1.0), 0x3c00);
        assert_eq!(f32_to_f16(-1.0), 0xbc00);
        assert_eq!(f32_to_f16(2.0), 0x4000);
        assert_eq!(f32_to_f16(0.5), 0x3800);
        assert_eq!(f32_to_f16(65504.0), 0x7bff);
        assert_eq!(f32_to_f16(f32::INFINITY), 0x7c00);
        assert_eq!(f32_to_f16(-f32::INFINITY), 0xfc00);
        assert_eq!(f32_to_f16(1.0e-9), 0x0000);
    }

    #[test]
    fn half_conversion_keeps_magnitude_roughly() {
        for value in [0.1f32, 0.25, 3.5, 20.0, 1000.0] {
            let half = f32_to_f16(value);
            let exponent = ((half >> 10) & 0x1f) as i32;
            let mantissa = (half & 0x3ff) as f32 / 1024.0;
            let decoded = (1.0 + mantissa) * 2.0f32.powi(exponent - 15);
            let relative = (decoded - value).abs() / value;
            assert!(relative < 0.01, "{value} -> {decoded}");
        }
    }

    #[test]
    fn rgba16_bytes_pack_four_half_floats_per_pixel() {
        let image = HdrImage {
            width: 2,
            height: 1,
            rgb: vec![1.0, 0.0, 2.0, 0.5, 0.25, 4.0],
        };
        let bytes = rgba16_bytes(&image);
        assert_eq!(bytes.len(), 16);
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), 0x3c00);
        assert_eq!(u16::from_le_bytes([bytes[6], bytes[7]]), 0x3c00);
        assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 0x3800);
    }
}
