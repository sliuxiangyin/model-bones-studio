//! Radiance RGBE（`.hdr`）读取：把 8 位指数编码的环境图解码成线性浮点辐射度。
//!
//! 只支持最常见的 `-Y <高> +X <宽>` 排列（第一行是图像顶部，对应 +Y 方向）与
//! 32 位 RLE 扫描线；平坦（非 RLE）扫描线也接受。其他排列或 `FORMAT` 一律返回
//! 带定位的错误，不猜测、不静默改写。解码结果按文件顺序保存：第 0 行是顶部。

use anyhow::{Context, Result, bail, ensure};

/// 一张线性辐射度图：每像素 3 个 f32，行 0 是顶部（仰角 +90°）。
#[derive(Debug, Clone, PartialEq)]
pub struct HdrImage {
    pub width: u32,
    pub height: u32,
    /// 按行优先排列的 RGB，线性辐射度。
    pub rgb: Vec<f32>,
}

impl HdrImage {
    /// 校验尺寸与像素数量。
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.width > 0 && self.height > 0,
            "HDR 尺寸必须大于 0，收到 {}x{}",
            self.width,
            self.height
        );
        let expected = self.width as usize * self.height as usize * 3;
        ensure!(
            self.rgb.len() == expected,
            "HDR 像素数量 {} 与 {}x{} 期望的 {expected} 不一致",
            self.rgb.len(),
            self.width,
            self.height
        );
        Ok(())
    }

    /// 等距柱状图上 (u, v) 对应的方向：u=0.5 指向 +X，u=0.75 指向 +Z，v=0 指向 +Y。
    pub fn direction(u: f32, v: f32) -> [f32; 3] {
        let phi = (u - 0.5) * std::f32::consts::TAU;
        let theta = v.clamp(0.0, 1.0) * std::f32::consts::PI;
        let sin = theta.sin();
        [sin * phi.cos(), theta.cos(), sin * phi.sin()]
    }

    /// 方向对应的 (u, v)，与 `direction` 互逆。
    pub fn uv(direction: [f32; 3]) -> (f32, f32) {
        let [x, y, z] = direction;
        let u = z.atan2(x) / std::f32::consts::TAU + 0.5;
        let length = (x * x + y * y + z * z).sqrt().max(1e-6);
        let v = (y / length).clamp(-1.0, 1.0).acos() / std::f32::consts::PI;
        (u.rem_euclid(1.0), v)
    }

    /// 双线性采样：u 环绕、v 夹紧。
    pub fn sample(&self, u: f32, v: f32) -> [f32; 3] {
        let width = self.width as f32;
        let height = self.height as f32;
        let x = u.rem_euclid(1.0) * width - 0.5;
        let y = (v.clamp(0.0, 1.0) * height - 0.5).clamp(0.0, height - 1.0);
        let x0 = x.floor();
        let y0 = y.floor();
        let fx = x - x0;
        let fy = y - y0;
        let ix0 = (x0 as i64).rem_euclid(self.width as i64) as usize;
        let ix1 = ((x0 as i64 + 1).rem_euclid(self.width as i64)) as usize;
        let iy0 = (y0.max(0.0) as usize).min(self.height as usize - 1);
        let iy1 = ((y0.max(0.0) as usize) + 1).min(self.height as usize - 1);
        let fetch = |ix: usize, iy: usize| -> [f32; 3] {
            let base = (iy * self.width as usize + ix) * 3;
            [self.rgb[base], self.rgb[base + 1], self.rgb[base + 2]]
        };
        let a = fetch(ix0, iy0);
        let b = fetch(ix1, iy0);
        let c = fetch(ix0, iy1);
        let d = fetch(ix1, iy1);
        let mut out = [0.0f32; 3];
        for channel in 0..3 {
            let top = a[channel] * (1.0 - fx) + b[channel] * fx;
            let bottom = c[channel] * (1.0 - fx) + d[channel] * fx;
            out[channel] = top * (1.0 - fy) + bottom * fy;
        }
        out
    }

    /// 重采样到任意目标尺寸：每个输出像素在其覆盖范围内取固定的均匀采样点求平均，
    /// 放大时退化为双线性插值。用于把不同尺寸的环境图统一到预滤波所需尺寸。
    pub fn resample(&self, width: u32, height: u32) -> Result<HdrImage> {
        ensure!(
            width > 0 && height > 0,
            "重采样目标尺寸必须大于 0，收到 {width}x{height}"
        );
        let steps_x = (self.width as f32 / width as f32).ceil().clamp(1.0, 4.0) as u32;
        let steps_y = (self.height as f32 / height as f32).ceil().clamp(1.0, 4.0) as u32;
        let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
        for out_y in 0..height {
            for out_x in 0..width {
                let mut sum = [0.0f32; 3];
                for step_y in 0..steps_y {
                    for step_x in 0..steps_x {
                        let u =
                            (out_x as f32 + (step_x as f32 + 0.5) / steps_x as f32) / width as f32;
                        let v =
                            (out_y as f32 + (step_y as f32 + 0.5) / steps_y as f32) / height as f32;
                        let value = self.sample(u, v);
                        sum[0] += value[0];
                        sum[1] += value[1];
                        sum[2] += value[2];
                    }
                }
                let count = (steps_x * steps_y) as f32;
                rgb.extend_from_slice(&[sum[0] / count, sum[1] / count, sum[2] / count]);
            }
        }
        let image = HdrImage { width, height, rgb };
        image.validate()?;
        Ok(image)
    }

    /// 按盒式滤波降采样到目标尺寸（目标必须是原尺寸的整数分之一）。
    pub fn downsample(&self, width: u32, height: u32) -> Result<HdrImage> {
        ensure!(
            width > 0 && height > 0 && self.width % width == 0 && self.height % height == 0,
            "降采样目标 {}x{} 必须整除原尺寸 {}x{}",
            width,
            height,
            self.width,
            self.height
        );
        let step_x = (self.width / width) as usize;
        let step_y = (self.height / height) as usize;
        let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
        for out_y in 0..height as usize {
            for out_x in 0..width as usize {
                let mut sum = [0.0f32; 3];
                for in_y in out_y * step_y..(out_y + 1) * step_y {
                    for in_x in out_x * step_x..(out_x + 1) * step_x {
                        let base = (in_y * self.width as usize + in_x) * 3;
                        sum[0] += self.rgb[base];
                        sum[1] += self.rgb[base + 1];
                        sum[2] += self.rgb[base + 2];
                    }
                }
                let count = (step_x * step_y) as f32;
                rgb.extend_from_slice(&[sum[0] / count, sum[1] / count, sum[2] / count]);
            }
        }
        Ok(HdrImage { width, height, rgb })
    }
}

/// 解码一个 Radiance HDR 文件的字节。
pub fn decode_hdr(bytes: &[u8]) -> Result<HdrImage> {
    let (header_end, width, height) = parse_header(bytes)?;
    let mut cursor = Cursor {
        bytes: &bytes[header_end..],
        offset: 0,
    };
    let mut rgb = Vec::with_capacity(width * height * 3);
    let mut scanline = vec![0u8; width * 4];
    for row in 0..height {
        read_scanline(&mut cursor, width, &mut scanline)
            .with_context(|| format!("HDR 第 {} 行扫描线读取失败", row + 1))?;
        for pixel in scanline.chunks_exact(4) {
            let value = rgbe_to_float(pixel);
            rgb.extend_from_slice(&value);
        }
    }
    let image = HdrImage {
        width: width as u32,
        height: height as u32,
        rgb,
    };
    image.validate()?;
    Ok(image)
}

/// 从磁盘读取并解码一个 HDR 文件。
pub fn load_hdr(path: &std::path::Path) -> Result<HdrImage> {
    let bytes =
        std::fs::read(path).with_context(|| format!("读取环境贴图 {} 失败", path.display()))?;
    decode_hdr(&bytes).with_context(|| format!("解码环境贴图 {} 失败", path.display()))
}

/// 解析文件头，返回（像素数据起点、宽、高）。
fn parse_header(bytes: &[u8]) -> Result<(usize, usize, usize)> {
    let mut offset = 0usize;
    let mut format: Option<String> = None;
    let mut size: Option<(usize, usize)> = None;
    loop {
        let line_end = find_line_end(bytes, offset)
            .ok_or_else(|| anyhow::anyhow!("HDR 文件头不完整：缺少分辨率行"))?;
        let line = std::str::from_utf8(&bytes[offset..line_end])
            .context("HDR 文件头不是 UTF-8 文本")?
            .trim_end_matches('\r');
        offset = line_end + 1;
        if line.is_empty() {
            if size.is_some() {
                break;
            }
            continue;
        }
        if line.starts_with("#?") {
            continue;
        }
        if let Some(value) = line.strip_prefix("FORMAT=") {
            format = Some(value.trim().to_string());
            continue;
        }
        if let Some(rest) = line.strip_prefix("-Y ") {
            let mut parts = rest.split_whitespace();
            let height: usize = parts
                .next()
                .and_then(|value| value.parse().ok())
                .ok_or_else(|| anyhow::anyhow!("HDR 分辨率行的高度非法：{line}"))?;
            let remainder = parts.collect::<Vec<_>>().join(" ");
            let width_part = remainder
                .trim()
                .strip_prefix("+X")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| anyhow::anyhow!("HDR 只支持 -Y <高> +X <宽> 排列，收到：{line}"))?;
            let width: usize = width_part
                .parse()
                .map_err(|_| anyhow::anyhow!("HDR 分辨率行的宽度非法：{line}"))?;
            ensure!(width > 0 && height > 0, "HDR 尺寸必须大于 0：{line}");
            size = Some((width, height));
            // 分辨率行之后紧跟像素数据，不再有文件头行。
            break;
        }
        if line.starts_with('+') || line.starts_with('-') {
            bail!("HDR 只支持 -Y <高> +X <宽> 排列，收到：{line}");
        }
    }
    let format = format.ok_or_else(|| anyhow::anyhow!("HDR 文件头缺少 FORMAT 行"))?;
    ensure!(
        format == "32-bit_rle_rgbe",
        "HDR 只支持 FORMAT=32-bit_rle_rgbe，收到：{format}"
    );
    let (width, height) = size.ok_or_else(|| anyhow::anyhow!("HDR 文件头缺少分辨率行"))?;
    Ok((offset, width, height))
}

fn find_line_end(bytes: &[u8], from: usize) -> Option<usize> {
    bytes
        .get(from..)?
        .iter()
        .position(|byte| *byte == b'\n')
        .map(|index| from + index)
}

struct Cursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl Cursor<'_> {
    fn take(&mut self, count: usize) -> Result<&[u8]> {
        let end = self
            .offset
            .checked_add(count)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| anyhow::anyhow!("HDR 像素数据提前结束"))?;
        let slice = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(slice)
    }
}

/// 读一条扫描线到 `out`（每像素 4 字节 R,G,B,E）。
fn read_scanline(cursor: &mut Cursor<'_>, width: usize, out: &mut [u8]) -> Result<()> {
    ensure!(
        out.len() == width * 4,
        "扫描线缓冲长度 {} 与宽度 {width} 不匹配",
        out.len()
    );
    if width < 8 || width > 0x7fff {
        let flat = cursor.take(width * 4)?;
        out.copy_from_slice(flat);
        return Ok(());
    }
    let head = cursor.take(4)?;
    if head[0] != 2 || head[1] != 2 || (head[2] & 0x80) != 0 {
        // 平坦扫描线：刚才读到的 4 字节就是第一个像素。
        out[..4].copy_from_slice(head);
        let rest = cursor.take((width - 1) * 4)?;
        out[4..].copy_from_slice(rest);
        return Ok(());
    }
    let declared = ((head[2] as usize) << 8) | head[3] as usize;
    ensure!(
        declared == width,
        "HDR 扫描线声明宽度 {declared} 与分辨率 {width} 不一致"
    );
    for channel in 0..4 {
        let mut index = 0usize;
        while index < width {
            let count = cursor.take(1)?[0] as usize;
            if count > 128 {
                let run = count - 128;
                ensure!(
                    index + run <= width,
                    "HDR 扫描线 RLE 游程越界：{index}+{run} > {width}"
                );
                let value = cursor.take(1)?[0];
                // 同一通道的字节按 4 字节步进写，不能当成连续区间。
                for step in 0..run {
                    out[(index + step) * 4 + channel] = value;
                }
                index += run;
            } else {
                ensure!(count > 0, "HDR 扫描线 RLE 出现零长度块");
                ensure!(
                    index + count <= width,
                    "HDR 扫描线 RLE 字面量越界：{index}+{count} > {width}"
                );
                let values = cursor.take(count)?;
                for (step, value) in values.iter().enumerate() {
                    out[(index + step) * 4 + channel] = *value;
                }
                index += count;
            }
        }
    }
    Ok(())
}

/// RGBE 四个字节转线性 RGB。
fn rgbe_to_float(pixel: &[u8]) -> [f32; 3] {
    let exponent = pixel[3];
    if exponent == 0 {
        return [0.0, 0.0, 0.0];
    }
    let scale = 2.0f32.powi(exponent as i32 - 136);
    [
        (pixel[0] as f32 + 0.5) * scale,
        (pixel[1] as f32 + 0.5) * scale,
        (pixel[2] as f32 + 0.5) * scale,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 写一条非 RLE 的平坦扫描线。
    fn flat_scanline(width: usize, pixel: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        for _ in 0..width {
            out.extend_from_slice(&pixel);
        }
        out
    }

    /// 写一条新式 RLE 扫描线：行头加四个通道各自已编码的字节。
    fn rle_scanline(width: usize, channels: [&[u8]; 4]) -> Vec<u8> {
        let mut out = vec![2, 2, ((width >> 8) & 0xff) as u8, (width & 0xff) as u8];
        for channel in channels {
            out.extend_from_slice(channel);
        }
        out
    }

    fn header(width: usize, height: usize) -> Vec<u8> {
        format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {height} +X {width}\n").into_bytes()
    }

    #[test]
    fn decodes_flat_scanlines() {
        let mut bytes = header(2, 1);
        bytes.extend_from_slice(&flat_scanline(2, [128, 128, 128, 128]));
        let image = decode_hdr(&bytes).unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        let expected = (128.0f32 + 0.5) * 2.0f32.powi(128 - 136);
        assert!((image.rgb[0] - expected).abs() < 1e-6);
    }

    #[test]
    fn decodes_rle_scanlines_with_runs_at_the_row_end() {
        // R：4 个相同值后接 4 个字面量；G：整行字面量；B、E：整行游程，正好顶到行尾。
        let width = 8;
        let mut bytes = header(width, 1);
        bytes.extend_from_slice(&rle_scanline(
            width,
            [
                &[132, 200, 4, 1, 2, 3, 4],
                &[8, 10, 20, 30, 40, 50, 60, 70, 80],
                &[136, 90],
                &[136, 128],
            ],
        ));
        let image = decode_hdr(&bytes).unwrap();
        assert_eq!((image.width, image.height), (width as u32, 1));
        let scale = 2.0f32.powi(128 - 136);
        for index in 0..width {
            let red = if index < 4 { 200.0 } else { (index - 3) as f32 };
            let green = 10.0 + 10.0 * index as f32;
            let expected = [
                (red + 0.5) * scale,
                (green + 0.5) * scale,
                (90.0 + 0.5) * scale,
            ];
            for axis in 0..3 {
                let actual = image.rgb[index * 3 + axis];
                assert!(
                    (actual - expected[axis]).abs() < 1e-6,
                    "像素 {index} 第 {axis} 通道 {actual} 应为 {}",
                    expected[axis]
                );
            }
        }
    }

    #[test]
    fn rejects_rle_runs_beyond_the_row() {
        let width = 8;
        let mut bytes = header(width, 1);
        // R 通道声明 9 个相同值，超出行宽；必须报错而不是越界写。
        bytes.extend_from_slice(&rle_scanline(
            width,
            [
                &[137, 200][..],
                &[136, 0][..],
                &[136, 0][..],
                &[136, 128][..],
            ],
        ));
        let error = decode_hdr(&bytes).unwrap_err();
        assert!(format!("{error:#}").contains("越界"), "{error:#}");
    }

    #[test]
    fn zero_exponent_is_black() {
        let mut bytes = header(1, 1);
        bytes.extend_from_slice(&[10, 20, 30, 0]);
        let image = decode_hdr(&bytes).unwrap();
        assert_eq!(image.rgb, vec![0.0, 0.0, 0.0]);
    }

    #[test]
    fn rejects_other_orientations_and_formats() {
        let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n+Y 1 +X 1\n".to_vec();
        bytes.extend_from_slice(&[1, 2, 3, 4]);
        let error = decode_hdr(&bytes).unwrap_err();
        assert!(format!("{error:#}").contains("只支持"));

        let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_xyze\n\n-Y 1 +X 1\n".to_vec();
        bytes.extend_from_slice(&[1, 2, 3, 4]);
        let error = decode_hdr(&bytes).unwrap_err();
        assert!(format!("{error:#}").contains("FORMAT"));
    }

    #[test]
    fn truncated_pixel_data_is_an_error() {
        let mut bytes = header(4, 2);
        bytes.extend_from_slice(&flat_scanline(4, [1, 2, 3, 4]));
        assert!(decode_hdr(&bytes).is_err());
    }

    #[test]
    fn direction_and_uv_round_trip() {
        let cases: [[f32; 3]; 4] = [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [-0.3, 0.5, 0.8],
        ];
        for direction in cases {
            let length = (direction[0] * direction[0]
                + direction[1] * direction[1]
                + direction[2] * direction[2])
                .sqrt();
            let normalized = [
                direction[0] / length,
                direction[1] / length,
                direction[2] / length,
            ];
            let (u, v) = HdrImage::uv(normalized);
            let back = HdrImage::direction(u, v);
            for axis in 0..3 {
                assert!(
                    (back[axis] - normalized[axis]).abs() < 1e-4,
                    "{normalized:?} -> {back:?}"
                );
            }
        }
        assert_eq!(HdrImage::direction(0.5, 0.0), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn sampling_wraps_in_u_and_clamps_in_v() {
        let image = HdrImage {
            width: 2,
            height: 1,
            rgb: vec![1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
        };
        let left = image.sample(0.25, 0.5);
        let right = image.sample(0.75, 0.5);
        assert!(left[0] > 0.9 && left[2] < 0.1);
        assert!(right[2] > 0.9 && right[0] < 0.1);
        let wrapped = image.sample(1.25, 0.5);
        assert!((wrapped[0] - left[0]).abs() < 1e-5);
        assert_eq!(image.sample(0.5, 5.0)[1], image.sample(0.5, 1.0)[1]);
    }

    #[test]
    fn downsample_averages_blocks() {
        let image = HdrImage {
            width: 2,
            height: 2,
            rgb: vec![
                1.0, 1.0, 1.0, 3.0, 3.0, 3.0, //
                5.0, 5.0, 5.0, 7.0, 7.0, 7.0,
            ],
        };
        let small = image.downsample(1, 1).unwrap();
        assert_eq!(small.rgb, vec![4.0, 4.0, 4.0]);
        assert!(image.downsample(3, 1).is_err());
    }
}
