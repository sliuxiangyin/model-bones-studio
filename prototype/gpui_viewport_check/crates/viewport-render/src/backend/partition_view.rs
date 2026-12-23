//! Draft-only region words and screen-space overlays on the normal interaction pass.
use super::*;
use crate::service::{PartitionDepth, PartitionLine};
impl GpuRenderer {
    pub(crate) fn partition_preview(
        &mut self,
        patch: Option<(usize, Vec<u32>)>,
        lines: Vec<PartitionLine>,
    ) {
        if let Some((start, words)) = patch {
            let offset = 16 + 4 * start as u64;
            if !words.is_empty()
                && offset + 4 * words.len() as u64 <= self.weight_heat_buffer.size()
            {
                self.queue.write_buffer(
                    &self.weight_heat_buffer,
                    offset,
                    bytemuck::cast_slice(&words),
                );
            }
            let cap = self.gizmo_buffer.size() as usize / std::mem::size_of::<OverlayInstance>();
            let instances: Vec<_> = lines
                .into_iter()
                .take(cap)
                .map(|l| OverlayInstance {
                    p0: l.a,
                    p1: l.b,
                    color: l.color,
                    occluded_color: l.color,
                    meta: [-1., l.width, 0., 0.],
                })
                .collect();
            if !instances.is_empty() {
                self.queue
                    .write_buffer(&self.gizmo_buffer, 0, bytemuck::cast_slice(&instances));
            }
            self.partition_lines = Some(instances);
        } else {
            self.partition_lines = None;
            let count = (self.weight_heat_buffer.size() / 4 - 4) as usize;
            let words = skin_view::heat_words(self.parts(), count, &self.region_bits);
            self.queue.write_buffer(
                &self.weight_heat_buffer,
                16,
                bytemuck::cast_slice(&words[4..]),
            );
        }
    }
    // Only requested after the camera or visibility settles. The UI never waits on a GPU map.
    pub(crate) fn partition_depth(
        &self,
        camera: crate::CameraState,
        hidden: std::collections::HashSet<String>,
    ) -> anyhow::Result<PartitionDepth> {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.depth,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::DepthOnly,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.row_bytes),
                    rows_per_image: Some(self.height),
                },
            },
            self.depth.size(),
        );
        self.queue.submit([encoder.finish()]);
        let slice = self.readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let data = slice.get_mapped_range()?;
        let mut values = Vec::with_capacity((self.width * self.height) as usize);
        for row in data.chunks_exact(self.row_bytes as usize) {
            values.extend(
                bytemuck::cast_slice::<u8, f32>(&row[..self.width as usize * 4])
                    .iter()
                    .map(|&d| if d < 1. { d } else { 0. }),
            );
        }
        drop(data);
        self.readback.unmap();
        Ok(PartitionDepth {
            camera,
            aspect: self.aspect,
            hidden,
            size: [self.width, self.height],
            values,
            projection: crate::camera::compute_view_projection_aspect(
                camera,
                self.center,
                self.radius,
                self.aspect,
            ),
        })
    }
}
