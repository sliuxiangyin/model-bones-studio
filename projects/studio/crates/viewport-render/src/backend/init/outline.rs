use super::*;

pub(super) struct Resources {
    pub(super) outline_buffer: wgpu::Buffer,
    pub(super) outline_group: wgpu::BindGroup,
    pub(super) part_view: wgpu::TextureView,
    pub(super) alpha_blend: wgpu::BlendState,
    pub(super) outline_pipeline: wgpu::RenderPipeline,
}

pub(super) fn create(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    part_texture: &wgpu::Texture,
    post_shader: &wgpu::ShaderModule,
) -> Resources {
    // Selected-component outline: part-id mask -> colour scene.
    let outline_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("character-outline-params"),
        size: std::mem::size_of::<OutlineParams>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let outline_params = OutlineParams {
        data: [0.0, 1.0 / width as f32, 1.0 / height as f32, 0.0],
    };
    queue.write_buffer(&outline_buffer, 0, bytemuck::bytes_of(&outline_params));
    let outline_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("character-outline-layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let part_view = part_texture.create_view(&wgpu::TextureViewDescriptor::default());
    let outline_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("character-outline-group"),
        layout: &outline_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&part_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: outline_buffer.as_entire_binding(),
            },
        ],
    });
    let outline_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("character-outline-pipeline-layout"),
        // post.wgsl declares outline resources at group 1; group 0 is
        // reserved for the FXAA bindings in the same module.
        bind_group_layouts: &[None, Some(&outline_layout)],
        immediate_size: 0,
    });
    let alpha_blend = wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::SrcAlpha,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
    };
    let outline_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("character-outline-pipeline"),
        layout: Some(&outline_pipeline_layout),
        vertex: wgpu::VertexState {
            module: post_shader,
            entry_point: Some("vs_fullscreen"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: post_shader,
            entry_point: Some("fs_outline"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: Some(alpha_blend.clone()),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    Resources {
        outline_buffer,
        outline_group,
        part_view,
        alpha_blend,
        outline_pipeline,
    }
}
