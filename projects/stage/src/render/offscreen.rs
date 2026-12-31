//! 离屏目标与清屏验证。
//!
//! 行对齐、尺寸上限与填充剥离的纯计算留在本模块，GPU 侧的读回缓冲
//! 与映射由 `readback` 提供，返回的始终是紧密排列的 RGBA8 像素。

use anyhow::{Context, Result, ensure};

use super::device::GpuContext;
use super::readback::Readback;

/// P0 固定清屏色：非黑且三个通道互不相同，通道错位或行错位都会被像素校验发现。
pub const CLEAR_COLOR: [f64; 4] = [0.2, 0.4, 0.8, 1.0];

/// 离屏颜色目标格式。P0 用非 sRGB 的 Rgba8Unorm，清屏值按 unorm 原值写入，
/// 颜色空间处理留到材质灯光阶段。
pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// `copy_texture_to_buffer` 要求的每行字节对齐。
pub const ROW_ALIGNMENT: u32 = 256;

/// Rgba8 每像素字节数。
const BYTES_PER_PIXEL: u32 = 4;

/// 一次读回的结果：紧密排列的 RGBA8 像素。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// 读回缓冲实际使用的每行字节数（含对齐填充）。
    pub padded_bytes_per_row: u32,
}

/// 尺寸校验：零尺寸与超出设备上限都拒绝，不创建任何资源。
pub fn validate_size(width: u32, height: u32, max_dimension: u32) -> Result<()> {
    ensure!(
        width > 0 && height > 0,
        "尺寸必须大于 0，收到 {width}x{height}"
    );
    ensure!(
        width <= max_dimension && height <= max_dimension,
        "尺寸 {width}x{height} 超出设备单张纹理上限 {max_dimension}"
    );
    Ok(())
}

/// 按 256 字节对齐后的每行字节数。
pub fn padded_bytes_per_row(width: u32) -> Result<u32> {
    let row = u64::from(width) * u64::from(BYTES_PER_PIXEL);
    let aligned = row.div_ceil(u64::from(ROW_ALIGNMENT)) * u64::from(ROW_ALIGNMENT);
    u32::try_from(aligned).context("宽度换算后的行字节数超出 u32")
}

/// 回读缓冲应有字节数与设备上限校验。
///
/// 必须在申请纹理与缓冲显存之前调用：超限返回带上下文的错误，不申请显存。
pub fn check_readback_size(
    width: u32,
    height: u32,
    padded_bytes_per_row: u32,
    max_buffer_size: u64,
) -> Result<u64> {
    let required = u64::from(padded_bytes_per_row)
        .checked_mul(u64::from(height))
        .context("回读缓冲应有长度溢出")?;
    ensure!(
        required <= max_buffer_size,
        "{width}x{height} 的回读缓冲需要 {required} 字节（每行 {padded_bytes_per_row} 字节对齐后），超出设备缓冲上限 {max_buffer_size} 字节"
    );
    Ok(required)
}

/// 把带对齐填充的读回缓冲按行剥离成紧密 RGBA8。
pub fn strip_row_padding(
    padded: &[u8],
    width: u32,
    height: u32,
    padded_bytes_per_row: u32,
) -> Result<Vec<u8>> {
    let row = usize::try_from(width).context("宽度超出 usize")? * BYTES_PER_PIXEL as usize;
    let padded_row = usize::try_from(padded_bytes_per_row).context("行字节数超出 usize")?;
    let rows = usize::try_from(height).context("高度超出 usize")?;
    ensure!(
        row <= padded_row,
        "每行有效字节 {row} 超过对齐后的 {padded_row}"
    );
    let required = padded_row
        .checked_mul(rows)
        .context("读回缓冲应有长度溢出")?;
    ensure!(
        padded.len() >= required,
        "读回缓冲长度 {} 小于 {padded_row}×{rows}",
        padded.len()
    );

    let mut tight = Vec::with_capacity(row * rows);
    for index in 0..rows {
        let start = index * padded_row;
        tight.extend_from_slice(&padded[start..start + row]);
    }
    Ok(tight)
}

/// 建离屏目标、清屏、读回并剥离行填充。
pub fn render_clear(
    context: &GpuContext,
    width: u32,
    height: u32,
    color: [f64; 4],
) -> Result<Frame> {
    validate_size(width, height, context.max_texture_dimension_2d)?;
    let target = OffscreenTarget::create(context, width, height)?;
    let commands = encode_clear(context, &target, color);
    context.queue.submit([commands]);
    let rgba = target.readback.read(context)?;
    Ok(Frame {
        width,
        height,
        rgba,
        padded_bytes_per_row: target.readback.padded_bytes_per_row(),
    })
}

/// 一次离屏验证用到的 GPU 资源。
struct OffscreenTarget {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback: Readback,
}

impl OffscreenTarget {
    fn create(context: &GpuContext, width: u32, height: u32) -> Result<Self> {
        // 先校验回读缓冲上限，再申请纹理与缓冲显存。
        let readback = Readback::create(context, width, height)?;
        let texture = context.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("stage-offscreen-color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Ok(Self {
            texture,
            view,
            readback,
        })
    }
}

/// 录制清屏与纹理到缓冲的拷贝。
fn encode_clear(
    context: &GpuContext,
    target: &OffscreenTarget,
    color: [f64; 4],
) -> wgpu::CommandBuffer {
    let mut encoder = context
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("stage-clear"),
        });
    {
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("stage-clear-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: color[0],
                        g: color[1],
                        b: color[2],
                        a: color[3],
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
    }
    target.readback.encode_copy(&mut encoder, &target.texture);
    encoder.finish()
}

/// 把固定画幅内框帧居中贴到视口画布，四周填 letterbox 背景色。
pub fn compose_frame_in_rect(
    inner: &Frame,
    viewport_width: u32,
    viewport_height: u32,
    rect: crate::camera::PixelRect,
    background: [u8; 4],
) -> Result<Frame> {
    ensure!(
        viewport_width > 0 && viewport_height > 0,
        "视口尺寸必须大于 0，收到 {viewport_width}x{viewport_height}"
    );
    ensure!(
        rect.width == inner.width && rect.height == inner.height,
        "内框尺寸 {}x{} 与渲染帧 {}x{} 不一致",
        rect.width,
        rect.height,
        inner.width,
        inner.height
    );
    ensure!(
        rect.x
            .checked_add(rect.width)
            .is_some_and(|right| right <= viewport_width)
            && rect
                .y
                .checked_add(rect.height)
                .is_some_and(|bottom| bottom <= viewport_height),
        "内框 ({},{} {}x{}) 超出视口 {}x{}",
        rect.x,
        rect.y,
        rect.width,
        rect.height,
        viewport_width,
        viewport_height
    );
    let expected = usize::try_from(inner.width)?
        .checked_mul(usize::try_from(inner.height)?)
        .and_then(|pixels| pixels.checked_mul(4))
        .context("帧字节数溢出")?;
    ensure!(
        inner.rgba.len() == expected,
        "内框帧字节数 {} 与 {}x{} 不一致",
        inner.rgba.len(),
        inner.width,
        inner.height
    );
    let total = usize::try_from(viewport_width)?
        .checked_mul(usize::try_from(viewport_height)?)
        .and_then(|pixels| pixels.checked_mul(4))
        .context("视口帧字节数溢出")?;
    let mut rgba = vec![0u8; total];
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.copy_from_slice(&background);
    }
    let src_stride = usize::try_from(inner.width)? * 4;
    let dst_stride = usize::try_from(viewport_width)? * 4;
    for row in 0..inner.height as usize {
        let src = row * src_stride;
        let dst = (rect.y as usize + row) * dst_stride + rect.x as usize * 4;
        rgba[dst..dst + src_stride].copy_from_slice(&inner.rgba[src..src + src_stride]);
    }
    Ok(Frame {
        width: viewport_width,
        height: viewport_height,
        rgba,
        padded_bytes_per_row: padded_bytes_per_row(viewport_width)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_frame_centers_inner_and_fills_letterbox() {
        let inner = Frame {
            width: 2,
            height: 1,
            rgba: vec![1, 2, 3, 4, 5, 6, 7, 8],
            padded_bytes_per_row: 256,
        };
        let rect = crate::camera::PixelRect {
            x: 1,
            y: 1,
            width: 2,
            height: 1,
        };
        let frame = compose_frame_in_rect(&inner, 4, 3, rect, [9, 9, 9, 255]).unwrap();
        assert_eq!((frame.width, frame.height), (4, 3));
        assert_eq!(
            &frame.rgba[(4 + 1) * 4..(4 + 3) * 4],
            &[1, 2, 3, 4, 5, 6, 7, 8]
        );
        assert_eq!(&frame.rgba[0..4], &[9, 9, 9, 255]);
        assert_eq!(&frame.rgba[(2 * 4) * 4..(2 * 4) * 4 + 4], &[9, 9, 9, 255]);
    }

    #[test]
    fn pads_rows_to_256_bytes() {
        assert_eq!(padded_bytes_per_row(1).unwrap(), 256);
        assert_eq!(padded_bytes_per_row(64).unwrap(), 256);
        assert_eq!(padded_bytes_per_row(65).unwrap(), 512);
        assert_eq!(padded_bytes_per_row(321).unwrap(), 1536);
    }

    #[test]
    fn strips_padding_and_keeps_pixel_order() {
        // 两行各 2 像素，填充区填 0xFF，剥离后必须只剩有效像素。
        let padded = [
            1, 2, 3, 4, 5, 6, 7, 8, 0xFF, 0xFF, 0xFF, 0xFF, //
            9, 10, 11, 12, 13, 14, 15, 16, 0xFF, 0xFF, 0xFF, 0xFF,
        ];
        let tight = strip_row_padding(&padded, 2, 2, 12).unwrap();
        assert_eq!(
            tight,
            vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]
        );
    }

    #[test]
    fn strip_rejects_short_or_inconsistent_buffers() {
        let padded = vec![0u8; 12];
        assert!(strip_row_padding(&padded, 2, 3, 12).is_err());
        assert!(strip_row_padding(&padded, 2, 2, 8).is_err());
        assert!(strip_row_padding(&padded, 4, 2, 12).is_err());
    }

    #[test]
    fn validate_size_rejects_zero_and_oversize() {
        assert!(validate_size(1, 1, 4096).is_ok());
        assert!(validate_size(0, 1, 4096).is_err());
        assert!(validate_size(1, 0, 4096).is_err());
        assert!(validate_size(4097, 1, 4096).is_err());
        assert!(validate_size(1, 4097, 4096).is_err());
    }

    #[test]
    fn clear_color_is_asymmetric_and_not_black() {
        let [r, g, b, a] = CLEAR_COLOR;
        assert!(r > 0.0 && g > 0.0 && b > 0.0 && a > 0.0);
        assert!(r != g && g != b && r != b);
    }

    #[test]
    fn readback_size_accepts_exact_limit() {
        // 模拟小上限：恰好等于时通过，纯计算不申请任何显存。
        let padded = padded_bytes_per_row(3).unwrap();
        assert_eq!(padded, 256);
        assert_eq!(check_readback_size(3, 3, padded, 768).unwrap(), 768);
    }

    #[test]
    fn readback_size_rejects_over_limit() {
        let padded = padded_bytes_per_row(3).unwrap();
        let error = check_readback_size(3, 3, padded, 767).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("超出设备缓冲上限"));
        assert!(message.contains("767"));
        assert!(message.contains("768"));
    }

    #[test]
    fn readback_size_uses_padded_rows_not_tight_rows() {
        // 3x3 紧密字节为 36，对齐后每行 256，缓冲应为 768。
        let padded = padded_bytes_per_row(3).unwrap();
        assert!(check_readback_size(3, 3, padded, 36).is_err());
        assert!(check_readback_size(3, 3, padded, 767).is_err());
        assert!(check_readback_size(3, 3, padded, 768).is_ok());
    }

    #[test]
    fn readback_size_rejects_oversize_before_allocation() {
        // 模拟设备上限 1 MiB：16384x16384 需要 1 GiB，必须在申请显存前拒绝。
        let padded = padded_bytes_per_row(16384).unwrap();
        assert!(check_readback_size(16384, 16384, padded, 1024 * 1024).is_err());
    }
}
