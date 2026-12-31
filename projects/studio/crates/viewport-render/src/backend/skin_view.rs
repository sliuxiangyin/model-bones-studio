//! Triangle inspection uses the visible index triples as instances, so adjacent
//! triangles can have independent colours without duplicating mesh vertices.
use super::*;

pub(super) struct SkinView {
    pub(super) mode: u32,
    validator: bool,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    group: Option<wgpu::BindGroup>,
}

pub(super) fn region_bits(map: &crate::loader::BodyRegionMap) -> Vec<u32> {
    map.labels.iter().map(|r| r.bit()).collect()
}

// Header: heat selection, mode, hidden mask, flash mask. GPU vertices use scene
// order, while the labels follow only the concatenated body primitives.
pub(super) fn heat_words(parts: &[MeshPart], count: usize, bits: &[u32]) -> Vec<u32> {
    let mut words = vec![0u32; 4 + count.max(1)];
    let mut labels = bits.iter().copied();
    for part in parts.iter().filter(|part| part.is_body) {
        for i in part.vertex_start..part.vertex_start + part.vertex_count {
            words[4 + i] = 1 | (labels.next().unwrap_or(0) << 1);
        }
    }
    words
}

pub(super) fn heat_buffer(
    device: &wgpu::Device,
    parts: &[MeshPart],
    count: usize,
    bits: &[u32],
) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    let words = heat_words(parts, count, bits);
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("character-weight-heat"),
        contents: bytemuck::cast_slice(&words),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    })
}

impl GpuRenderer {
    /// Dedicated offscreen renderer only. Restore fine labels even on a failed shot.
    pub fn with_body_crop<T>(
        &mut self,
        parts: &[MeshPart],
        count: usize,
        keep: &[bool],
        shot: impl FnOnce(&mut Self) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        anyhow::ensure!(
            keep.len() == self.region_bits.len()
                && count.max(1) as u64 * 4 + 16 == self.weight_heat_buffer.size(),
            "取景网格与渲染器不匹配"
        );
        let bits: Vec<_> = keep.iter().map(|&yes| u32::from(!yes)).collect();
        let mut words = heat_words(parts, count, &bits);
        words[2] = 1;
        self.queue.write_buffer(
            &self.weight_heat_buffer,
            8,
            bytemuck::cast_slice(&words[2..]),
        );
        let result = shot(self);
        let mut original = heat_words(parts, count, &self.region_bits);
        original[2..4].copy_from_slice(&self.region_masks);
        self.queue.write_buffer(
            &self.weight_heat_buffer,
            8,
            bytemuck::cast_slice(&original[2..]),
        );
        result
    }

    pub(crate) fn set_region_masks(&mut self, hidden: u32, flash: u32) {
        self.region_masks = [hidden, flash];
        self.queue.write_buffer(
            &self.weight_heat_buffer,
            8,
            bytemuck::cast_slice(&self.region_masks),
        );
    }
}

impl SkinView {
    pub(super) fn new(
        device: &wgpu::Device,
        camera: &wgpu::BindGroupLayout,
        textures: &wgpu::BindGroupLayout,
        morph: &wgpu::BindGroupLayout,
        desc: wgpu::RenderPipelineDescriptor<'_>,
    ) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("skin-triangle-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                full_skin::entry(),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("skin-triangle-pipeline-layout"),
            bind_group_layouts: &[Some(camera), Some(&layout), Some(textures), Some(morph)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("skin-triangle-msaa"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                entry_point: Some("vs_triangle"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 12,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Uint32x3],
                })],
                ..desc.vertex
            },
            ..desc
        });
        Self {
            mode: 0,
            validator: false,
            layout,
            pipeline,
            group: None,
        }
    }

    pub(super) fn reload(&mut self) {
        self.group = None;
    }
}

impl GpuRenderer {
    /// 0 selection tint, 1 selected weight, 2 dominant joint, 3 stretch, 4 off.
    pub(crate) fn validator_overlay(&mut self, active: bool) {
        self.skin.validator = active;
    }

    pub fn set_skin_view(&mut self, mode: u32) {
        self.skin.mode = if matches!(mode, 2 | 3) && !self.supports_triangle_view() {
            4
        } else {
            mode.min(4)
        };
    }

    pub(crate) fn supports_triangle_view(&self) -> bool {
        self.vertex_buffer.size() <= u64::from(self.device.limits().max_storage_buffer_binding_size)
    }

    pub(super) fn upload_skin_view(&mut self, selected: Option<usize>, mode: u32) {
        let selected = selected
            .filter(|&i| {
                self.skeleton.bones.get(i).is_some_and(|b| {
                    b.deform || matches!(b.name.as_str(), "lid_upper_l" | "lid_upper_r")
                })
            })
            .map_or(u32::MAX, |i| i as u32);
        let mode = if mode <= 1 && selected == u32::MAX {
            4
        } else {
            mode
        };
        // Mode 5 reuses triangle drawing but highlights all four validator metrics on clothing too.
        let mode = if self.skin.validator && mode == 3 {
            5
        } else {
            mode
        };
        if self.cached_weight_heat != Some((selected, mode)) {
            let uniform = WeightHeatUniform { selected, mode };
            self.queue
                .write_buffer(&self.weight_heat_buffer, 0, bytemuck::bytes_of(&uniform));
            self.cached_weight_heat = Some((selected, mode));
        }
    }

    pub(super) fn draw_skin_view(&mut self, pass: &mut wgpu::RenderPass<'_>) -> Result<()> {
        let triangles = matches!(self.skin.mode, 2 | 3);
        let (pipeline, joints) = if triangles {
            anyhow::ensure!(
                self.vertex_buffer.size()
                    <= u64::from(self.device.limits().max_storage_buffer_binding_size),
                "skin inspection vertex buffer exceeds GPU storage binding limit"
            );
            let group = self.skin.group.get_or_insert_with(|| {
                self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("skin-triangle-joints"),
                    layout: &self.skin.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.joints_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: self.vertex_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: self.full_skin.buffer.as_entire_binding(),
                        },
                    ],
                })
            });
            (&self.skin.pipeline, &*group)
        } else {
            (&self.pipeline_msaa, &self.joints_group)
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.camera_group, &[]);
        pass.set_bind_group(1, joints, &[]);
        pass.set_bind_group(2, &self.texture_group, &[]);
        pass.set_bind_group(3, self.interactive_morph_group(), &[]);
        if triangles {
            pass.set_vertex_buffer(0, self.index_buffer.slice(..));
            pass.draw(0..3, 0..self.index_count / 3);
        } else {
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
        }
        Ok(())
    }
}
