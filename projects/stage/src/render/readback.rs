//! 颜色目标读回：按 256 字节行对齐申请缓冲、拷贝、映射并剥离填充。
//!
//! 清屏验证与场景绘制共用同一套读回逻辑；行对齐与尺寸上限的纯计算
//! 仍留在 `offscreen`，本模块只负责 GPU 缓冲与映射。

use std::sync::mpsc;

use anyhow::{Context, Result};

use super::device::GpuContext;
use super::offscreen::{check_readback_size, padded_bytes_per_row, strip_row_padding};

/// 一次读回用到的缓冲，尺寸在创建时固定。
pub struct Readback {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    padded: u32,
}

impl Readback {
    /// 申请读回缓冲。超限时在申请显存前返回错误。
    pub fn create(context: &GpuContext, width: u32, height: u32) -> Result<Self> {
        let padded = padded_bytes_per_row(width)?;
        let size = check_readback_size(
            width,
            height,
            padded,
            context.device.limits().max_buffer_size,
        )?;
        let buffer = context.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("stage-readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Ok(Self {
            buffer,
            width,
            height,
            padded,
        })
    }

    /// 含对齐填充的每行字节数。
    pub fn padded_bytes_per_row(&self) -> u32 {
        self.padded
    }

    /// 把整张颜色目标拷贝进读回缓冲。
    pub fn encode_copy(&self, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) {
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
    }

    /// 命令提交后调用：等待映射完成，返回紧密排列的 RGBA8。
    pub fn read(&self, context: &GpuContext) -> Result<Vec<u8>> {
        let slice = self.buffer.slice(..);
        let (sender, receiver) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        context
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .context("等待 GPU 读回失败")?;
        receiver
            .recv()
            .context("没有收到 GPU 读回回调")?
            .context("GPU 读回缓冲映射失败")?;
        let padded = {
            let mapped = slice
                .get_mapped_range()
                .context("无法访问映射后的读回缓冲")?;
            mapped.to_vec()
        };
        self.buffer.unmap();
        strip_row_padding(&padded, self.width, self.height, self.padded)
    }
}
