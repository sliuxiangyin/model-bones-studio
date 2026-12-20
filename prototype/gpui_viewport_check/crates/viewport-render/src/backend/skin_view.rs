//! Triangle inspection uses the visible index triples as instances, so adjacent
//! triangles can have independent colours without duplicating mesh vertices.
use super::*;

pub(super) struct SkinView {
    pub(super) mode: u32,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    group: Option<wgpu::BindGroup>,
}

// The first two words change with selection and mode. The rest is immutable
// across pose, visibility and sculpt changes, even for multiple body nodes.
pub(super) fn heat_words(parts: &[MeshPart], count: usize) -> Vec<u32> {
    let mut words = vec![0u32; 2 + count.div_ceil(32).max(1)];
    for part in parts.iter().filter(|part| part.is_body) {
        for i in part.vertex_start..part.vertex_start + part.vertex_count {
            words[2 + i / 32] |= 1 << (i % 32);
        }
    }
    words
}

pub(super) fn heat_buffer(device: &wgpu::Device, parts: &[MeshPart], count: usize) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    let words = heat_words(parts, count);
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("character-weight-heat"),
        contents: bytemuck::cast_slice(&words),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    })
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
        pass.set_bind_group(3, &self.morph_group, &[]);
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
