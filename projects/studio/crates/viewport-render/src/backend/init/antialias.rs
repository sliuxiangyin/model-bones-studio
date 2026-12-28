use super::*;

pub(super) struct Resources {
    pub(super) post_shader: wgpu::ShaderModule,
    pub(super) fxaa_pipeline: wgpu::RenderPipeline,
    pub(super) surface_fxaa_rgba_pipeline: wgpu::RenderPipeline,
    pub(super) surface_fxaa_bgra_pipeline: wgpu::RenderPipeline,
    pub(super) fxaa_group: wgpu::BindGroup,
}

pub(super) fn create(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    scene: &wgpu::Texture,
    depth: &wgpu::Texture,
    camera_buffer: &wgpu::Buffer,
) -> Resources {
    // --- GPU post chain ---------------------------------------------------
    let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("character-post-shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../../post.wgsl").into()),
    });
    let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("character-post-linear-sampler"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    });

    // FXAA: scene texture -> final output texture.
    let fxaa_params = FxaaParams {
        data: [1.0 / width as f32, 1.0 / height as f32, 0.0, 0.0],
    };
    let fxaa_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("character-fxaa-params"),
        size: std::mem::size_of::<FxaaParams>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&fxaa_buffer, 0, bytemuck::bytes_of(&fxaa_params));
    let fxaa_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("character-fxaa-layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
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
    let scene_view = scene.create_view(&wgpu::TextureViewDescriptor::default());
    let fxaa_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("character-fxaa-group"),
        layout: &fxaa_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&scene_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&linear_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: fxaa_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(
                    &depth.create_view(&Default::default()),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: camera_buffer.as_entire_binding(),
            },
        ],
    });
    let fxaa_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("character-fxaa-pipeline-layout"),
        bind_group_layouts: &[Some(&fxaa_layout)],
        immediate_size: 0,
    });
    let fxaa_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("character-fxaa-pipeline"),
        layout: Some(&fxaa_pipeline_layout),
        vertex: wgpu::VertexState {
            module: &post_shader,
            entry_point: Some("vs_fullscreen"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &post_shader,
            entry_point: Some("fs_fxaa"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    // Stage-C swapchain variants use the non-swizzled FXAA entry point and
    // target the surface's own format, so no CPU byte order assumption is
    // involved in direct presentation.
    let surface_fxaa_rgba_pipeline =
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("character-fxaa-surface-rgba"),
            layout: Some(&fxaa_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_fullscreen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_fxaa_surface"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
    let surface_fxaa_bgra_pipeline =
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("character-fxaa-surface-bgra"),
            layout: Some(&fxaa_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_fullscreen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_fxaa_surface"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
    Resources {
        post_shader,
        fxaa_pipeline,
        surface_fxaa_rgba_pipeline,
        surface_fxaa_bgra_pipeline,
        fxaa_group,
    }
}
