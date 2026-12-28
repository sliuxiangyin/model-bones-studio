use super::*;

pub(super) struct Resources {
    pub(super) pick_pipeline: wgpu::ComputePipeline,
    pub(super) pick_group: wgpu::BindGroup,
    pub(super) pick_params_buffer: wgpu::Buffer,
    pub(super) pick_result_buffer: wgpu::Buffer,
    pub(super) pick_readback: wgpu::Buffer,
}

pub(super) fn create(device: &wgpu::Device, part_view: &wgpu::TextureView) -> Resources {
    // --- GPU point pick ---------------------------------------------------
    // Samples `part_texture` at a few pixels inside a compute pass, so
    // hover/click map back 16 bytes instead of the whole ~6.5 MB mask.
    let pick_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("character-pick-shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../../pick.wgsl").into()),
    });
    let pick_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("character-pick-layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let pick_params_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("character-pick-params"),
        size: std::mem::size_of::<PickParams>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let pick_result_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("character-pick-result"),
        size: PICK_RESULT_BYTES,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_SRC
            | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let pick_readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("character-pick-readback"),
        size: PICK_RESULT_BYTES,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let pick_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("character-pick-group"),
        layout: &pick_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(part_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: pick_params_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: pick_result_buffer.as_entire_binding(),
            },
        ],
    });
    let pick_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("character-pick-pipeline-layout"),
        bind_group_layouts: &[Some(&pick_layout)],
        immediate_size: 0,
    });
    let pick_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("character-pick-pipeline"),
        layout: Some(&pick_pipeline_layout),
        module: &pick_shader,
        entry_point: Some("cs_pick"),
        compilation_options: Default::default(),
        cache: None,
    });
    Resources {
        pick_pipeline,
        pick_group,
        pick_params_buffer,
        pick_result_buffer,
        pick_readback,
    }
}
