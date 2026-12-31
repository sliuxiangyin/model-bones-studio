//! 图像照明预计算：漫反射辐照度图与按粗糙度预滤波的镜面图。
//!
//! 两张图都在 CPU 上按固定采样序列计算，结果确定、可复跑：
//!
//! - 漫反射：把环境图按余弦核卷积，存的是 `辐照度 / π`，着色时直接乘基础色；
//! - 镜面：按 GGX 重要性采样预滤波成 mip 链，第 i 级对应粗糙度 `i / (级数-1)`。
//!
//! 环境旋转在着色器里对采样方向做，不改这两张图，因此同一张 HDRI 可以
//! 同时给背景和照明使用各自的旋转角。

use anyhow::{Result, ensure};

use super::hdr::HdrImage;

/// 镜面预滤波的 mip 级数：第 0 级是原图降采样，第 1..4 级对应粗糙度 0.25..1。
pub const SPECULAR_LEVELS: u32 = 5;

/// 漫反射辐照度图的尺寸。
pub const IRRADIANCE_WIDTH: u32 = 32;
/// 漫反射辐照度图的尺寸。
pub const IRRADIANCE_HEIGHT: u32 = 16;

/// 预滤波每一级使用的采样数（固定 Hammersley 序列，确定性结果）。
const PREFILTER_SAMPLES: u32 = 48;

/// 一组预计算结果：漫反射图与镜面 mip 链。
#[derive(Debug, Clone, PartialEq)]
pub struct IblMaps {
    pub irradiance: HdrImage,
    /// 第 0 级是最大的那一级，尺寸逐级减半。
    pub specular: Vec<HdrImage>,
}

/// 由环境图生成漫反射与镜面预滤波图。
pub fn build_ibl(source: &HdrImage) -> Result<IblMaps> {
    source.validate()?;
    ensure!(
        source.width >= 16 && source.height >= 8,
        "环境图 {}x{} 太小，至少需要 16x8",
        source.width,
        source.height
    );
    let diffuse_source = source.resample(64, 32)?;
    let irradiance = convolve_irradiance(&diffuse_source, IRRADIANCE_WIDTH, IRRADIANCE_HEIGHT);
    let specular = prefilter_chain(source)?;
    Ok(IblMaps {
        irradiance,
        specular,
    })
}

/// 镜面 mip 链的尺寸：第 0 级 256x128，逐级减半到 16x8。
fn specular_level_sizes() -> Vec<(u32, u32)> {
    (0..SPECULAR_LEVELS)
        .map(|level| (256 >> level, 128 >> level))
        .collect()
}

fn prefilter_chain(source: &HdrImage) -> Result<Vec<HdrImage>> {
    // 采样源统一降到 128x64，粗糙度越高越模糊，源分辨率足够。
    let sampling = source.resample(128, 64)?;
    let mut levels = Vec::with_capacity(SPECULAR_LEVELS as usize);
    for (level, (width, height)) in specular_level_sizes().into_iter().enumerate() {
        let roughness = level as f32 / (SPECULAR_LEVELS - 1) as f32;
        let image = if level == 0 {
            // 第 0 级：粗糙度 0，直接重采样，不做重要性采样。
            source.resample(width, height)?
        } else {
            prefilter_level(&sampling, width, height, roughness)
        };
        image.validate()?;
        levels.push(image);
    }
    Ok(levels)
}

/// 对一个粗糙度级别做 GGX 预滤波。
fn prefilter_level(source: &HdrImage, width: u32, height: u32, roughness: f32) -> HdrImage {
    let alpha = (roughness * roughness).max(1e-4);
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for y in 0..height {
        for x in 0..width {
            let u = (x as f32 + 0.5) / width as f32;
            let v = (y as f32 + 0.5) / height as f32;
            let normal = HdrImage::direction(u, v);
            let mut sum = [0.0f32; 3];
            let mut weight = 0.0f32;
            for index in 0..PREFILTER_SAMPLES {
                let (xi_x, xi_y) = hammersley(index, PREFILTER_SAMPLES);
                let half = importance_sample_ggx(xi_x, xi_y, normal, alpha);
                let dot_nh = dot(normal, half).max(0.0);
                if dot_nh <= 0.0 {
                    continue;
                }
                let light = [
                    2.0 * dot_nh * half[0] - normal[0],
                    2.0 * dot_nh * half[1] - normal[1],
                    2.0 * dot_nh * half[2] - normal[2],
                ];
                let n_dot_l = dot(normal, light);
                if n_dot_l <= 0.0 {
                    continue;
                }
                let (lu, lv) = HdrImage::uv(light);
                let radiance = source.sample(lu, lv);
                sum[0] += radiance[0] * n_dot_l;
                sum[1] += radiance[1] * n_dot_l;
                sum[2] += radiance[2] * n_dot_l;
                weight += n_dot_l;
            }
            if weight > 0.0 {
                rgb.extend_from_slice(&[sum[0] / weight, sum[1] / weight, sum[2] / weight]);
            } else {
                rgb.extend_from_slice(&[0.0, 0.0, 0.0]);
            }
        }
    }
    HdrImage { width, height, rgb }
}

/// 余弦卷积：输出 `辐照度 / π`，可以直接乘漫反射基础色。
fn convolve_irradiance(source: &HdrImage, width: u32, height: u32) -> HdrImage {
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    let source_width = source.width as f32;
    let source_height = source.height as f32;
    let solid_angle = std::f32::consts::PI / source_height * std::f32::consts::TAU / source_width;
    for y in 0..height {
        for x in 0..width {
            let u = (x as f32 + 0.5) / width as f32;
            let v = (y as f32 + 0.5) / height as f32;
            let normal = HdrImage::direction(u, v);
            let mut sum = [0.0f32; 3];
            for source_y in 0..source.height {
                let theta = (source_y as f32 + 0.5) / source_height * std::f32::consts::PI;
                let sin_theta = theta.sin();
                let sv = (source_y as f32 + 0.5) / source_height;
                for source_x in 0..source.width {
                    let su = (source_x as f32 + 0.5) / source_width;
                    let direction = HdrImage::direction(su, sv);
                    let cosine = dot(normal, direction);
                    if cosine <= 0.0 {
                        continue;
                    }
                    let base = (source_y as usize * source.width as usize + source_x as usize) * 3;
                    let weight = cosine * sin_theta * solid_angle;
                    sum[0] += source.rgb[base] * weight;
                    sum[1] += source.rgb[base + 1] * weight;
                    sum[2] += source.rgb[base + 2] * weight;
                }
            }
            rgb.extend_from_slice(&[
                sum[0] / std::f32::consts::PI,
                sum[1] / std::f32::consts::PI,
                sum[2] / std::f32::consts::PI,
            ]);
        }
    }
    HdrImage { width, height, rgb }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = dot(v, v).sqrt().max(1e-8);
    [v[0] / length, v[1] / length, v[2] / length]
}

/// Hammersley 低差异序列的第 `index` 个点。
fn hammersley(index: u32, count: u32) -> (f32, f32) {
    let mut bits = index;
    bits = (bits << 16) | (bits >> 16);
    bits = ((bits & 0x5555_5555) << 1) | ((bits & 0xAAAA_AAAA) >> 1);
    bits = ((bits & 0x3333_3333) << 2) | ((bits & 0xCCCC_CCCC) >> 2);
    bits = ((bits & 0x0F0F_0F0F) << 4) | ((bits & 0xF0F0_F0F0) >> 4);
    bits = ((bits & 0x00FF_00FF) << 8) | ((bits & 0xFF00_FF00) >> 8);
    let radical = bits as f32 * 2.328_306_4e-10;
    (index as f32 / count as f32, radical)
}

/// GGX 重要性采样：返回半程向量 H。
fn importance_sample_ggx(xi_x: f32, xi_y: f32, normal: [f32; 3], alpha: f32) -> [f32; 3] {
    let phi = std::f32::consts::TAU * xi_x;
    let cos_theta = ((1.0 - xi_y) / (1.0 + (alpha * alpha - 1.0) * xi_y)).sqrt();
    let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();
    let local = [sin_theta * phi.cos(), sin_theta * phi.sin(), cos_theta];
    // 把局部空间的 +Z 对准法线。
    let up = if normal[1].abs() < 0.999 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let tangent = normalize(cross(up, normal));
    let bitangent = cross(normal, tangent);
    normalize([
        tangent[0] * local[0] + bitangent[0] * local[1] + normal[0] * local[2],
        tangent[1] * local[0] + bitangent[1] * local[1] + normal[1] * local[2],
        tangent[2] * local[0] + bitangent[2] * local[1] + normal[2] * local[2],
    ])
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 上半亮、下半暗的环境图，粗糙度越高越接近两者的平均。
    fn sky_source() -> HdrImage {
        let width = 64u32;
        let height = 32u32;
        let mut rgb = Vec::new();
        for y in 0..height {
            for _ in 0..width {
                let value = if y < height / 2 { 2.0 } else { 0.0 };
                rgb.extend_from_slice(&[value, value, value]);
            }
        }
        HdrImage { width, height, rgb }
    }

    #[test]
    fn irradiance_is_brighter_towards_the_light() {
        let maps = build_ibl(&sky_source()).unwrap();
        let up = maps.irradiance.sample(0.5, 0.05);
        let down = maps.irradiance.sample(0.5, 0.95);
        assert!(up[0] > down[0] * 4.0, "上方 {up:?} 应远亮于下方 {down:?}");
        // 半球余弦卷积后，上方辐照度/π 应在 1 附近（半边 2.0 的环境）。
        assert!(up[0] > 0.5 && up[0] <= 2.0, "上方辐照度 {up:?}");
    }

    #[test]
    fn specular_levels_shrink_and_smooth_out() {
        let maps = build_ibl(&sky_source()).unwrap();
        assert_eq!(maps.specular.len(), SPECULAR_LEVELS as usize);
        for pair in maps.specular.windows(2) {
            assert!(pair[0].width > pair[1].width);
            assert!(pair[0].height > pair[1].height);
        }
        // 粗糙度 1 的级别在明暗交界处应明显比第 0 级平滑。
        let sharp = maps.specular[0].sample(0.5, 0.49);
        let blurry = maps.specular[4].sample(0.5, 0.49);
        let sharp_gap = (sharp[0] - 1.0).abs();
        let blurry_gap = (blurry[0] - 1.0).abs();
        assert!(blurry_gap < sharp_gap, "粗糙级别 {blurry:?} 应更接近均值");
    }

    #[test]
    fn rejects_tiny_sources() {
        let tiny = HdrImage {
            width: 8,
            height: 4,
            rgb: vec![0.0; 8 * 4 * 3],
        };
        assert!(build_ibl(&tiny).is_err());
    }

    #[test]
    fn hammersley_points_are_distinct_and_in_range() {
        let mut seen = Vec::new();
        for index in 0..16 {
            let (a, b) = hammersley(index, 16);
            assert!((0.0..1.0).contains(&a) && (0.0..1.0).contains(&b));
            seen.push((a, b));
        }
        let mut sorted = seen.clone();
        sorted.sort_by(|left, right| left.partial_cmp(right).unwrap());
        sorted.dedup();
        assert_eq!(sorted.len(), seen.len());
    }
}
