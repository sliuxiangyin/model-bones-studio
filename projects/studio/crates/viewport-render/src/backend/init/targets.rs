pub(super) struct Resources {
    pub(super) output: wgpu::Texture,
    pub(super) scene: wgpu::Texture,
    pub(super) depth: wgpu::Texture,
    pub(super) scene_msaa: wgpu::Texture,
    pub(super) depth_msaa: wgpu::Texture,
    pub(super) part_texture: wgpu::Texture,
}

pub(super) fn create(device: &wgpu::Device, width: u32, height: u32) -> Resources {
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("character-preview-color-final"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    // Mesh, overlay and outline render here; FXAA samples it into `output`.
    let scene = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("character-preview-color-scene"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("character-preview-depth"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    // P3: the interactive mesh pass renders into these 4x attachments and
    // resolves colour into `scene`. `depth` stays single-sample for the
    // part-id pass and for overlay occlusion; headless snapshots keep the
    // original single-sample `pipeline` and never touch these textures.
    let scene_msaa = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("character-preview-color-scene-msaa4"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 4,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let depth_msaa = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("character-preview-depth-msaa4"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 4,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    // Component-id mask: cleared to 0 (background) and written by fs_main.
    let part_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("character-preview-part-ids"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Uint,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    Resources {
        output,
        scene,
        depth,
        scene_msaa,
        depth_msaa,
        part_texture,
    }
}
