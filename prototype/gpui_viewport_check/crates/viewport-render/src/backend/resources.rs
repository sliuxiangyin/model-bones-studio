//! Shared GPU resource builders.
//!
//! The initial load (init.rs) and a runtime model swap (reload.rs) need the
//! same model-dependent resources: the base-colour texture array, the
//! BlendShape CSR tables and the skeleton overlay source rows. Both paths
//! call these helpers, so a file opened at runtime gets exactly the same
//! treatment as the model the app started with.

use super::*;
use std::path::Path;

/// u8 RGBA -> normalised f32 RGBA.
fn rgba4(color: [u8; 4]) -> [f32; 4] {
    [
        color[0] as f32 / 255.0,
        color[1] as f32 / 255.0,
        color[2] as f32 / 255.0,
        color[3] as f32 / 255.0,
    ]
}

/// Bake the static skeleton overlay rows: one segment plus one dot per bone.
///
/// The rows are the immutable half of the GPU overlay: SHA-space endpoints,
/// colours and radius. Pose and camera arrive through their own uniforms,
/// so a new model only needs a new table here.
pub(super) fn bone_overlay_sources(
    skeleton: &DraftSkeleton,
    line_radius: f32,
) -> Vec<OverlaySource> {
    let mut out = Vec::with_capacity(skeleton.bones.len() * 2);
    for (index, bone) in skeleton.bones.iter().enumerate() {
        let (color, dim) = crate::overlay::bone_overlay_colors(bone, false);
        let (selected_color, selected_dim) = crate::overlay::bone_overlay_colors(bone, true);
        let head = [bone.head.x, bone.head.y, bone.head.z, 0.0];
        let tail = [bone.tail.x, bone.tail.y, bone.tail.z, 0.0];
        out.push(OverlaySource {
            p0: head,
            p1: tail,
            color: rgba4(color),
            dim: rgba4(dim),
            selected_color: rgba4(selected_color),
            selected_dim: rgba4(selected_dim),
            meta: [index as f32, 0.0, line_radius, 1.0],
        });
        out.push(OverlaySource {
            p0: head,
            p1: head,
            color: rgba4(color),
            dim: rgba4(dim),
            selected_color: rgba4(selected_color),
            selected_dim: rgba4(selected_dim),
            meta: [index as f32, 1.0, line_radius * 1.4, 1.0],
        });
    }
    out
}

/// The GPU-side mip chain generator.
///
/// The base-colour array is uploaded at full resolution, so the smaller
/// levels are rendered on the GPU. Keeping the pipeline here lets a swapped
/// model get its own chain instead of reusing the previous model's.
pub(super) struct MipChain {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
}

impl MipChain {
    /// Build the blit pipeline that downsamples one mip level.
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("character-mip-blit-layout"),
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
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("character-mip-blit-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("character-mip-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../mip.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("character-mip-blit-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_fullscreen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_blit"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("character-mip-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        Self {
            layout,
            pipeline,
            sampler,
        }
    }

    /// Downsample `texture` into its full mip chain.
    pub(super) fn generate(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        layers: u32,
        mip_levels: u32,
    ) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("character-mip-encoder"),
        });
        for layer in 0..layers {
            for mip in 1..mip_levels {
                let source_view = texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("character-mip-source"),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_mip_level: mip - 1,
                    mip_level_count: Some(1),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                });
                let target_view = texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("character-mip-target"),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_mip_level: mip,
                    mip_level_count: Some(1),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                });
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("character-mip-group"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&source_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                });
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("character-mip-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        queue.submit([encoder.finish()]);
    }
}

/// Decode the GLB's embedded base-colour images into a mipped texture array
/// and the bind group that samples it.
///
/// Each image is resized down to TEXTURE_SIZE so the 8192px source maps never
/// sit in GPU memory. The layer count follows the file, which is why a
/// swapped model needs a new array instead of a re-upload.
pub(super) fn create_texture_resources(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    model_path: &Path,
    vertices: &[Vertex],
    mip_chain: &MipChain,
) -> Result<(wgpu::Texture, wgpu::BindGroup)> {
    let texture_gltf = gltf::Gltf::open(model_path)
        .with_context(|| format!("failed to open GLB for textures {}", model_path.display()))?;
    let texture_blob = texture_gltf
        .blob
        .as_deref()
        .ok_or_else(|| anyhow!("GLB is missing its binary chunk for textures"))?;
    let texture_pixels = load_textures(&texture_gltf.document, texture_blob)?;
    let texture_layers = texture_pixels.len() as u32;
    // Every vertex's tex_layer came from a baseColorTexture image index in
    // load_glb; make sure the decoded array actually covers that range.
    for vertex in vertices {
        anyhow::ensure!(
            vertex.tex_layer == NO_TEXTURE_LAYER || vertex.tex_layer < texture_layers,
            "vertex references texture image {} outside the {texture_layers} decoded layers",
            vertex.tex_layer
        );
    }
    let mip_levels = mip_level_count(TEXTURE_SIZE);
    let texture_array = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("character-preview-base-color-array"),
        size: wgpu::Extent3d {
            width: TEXTURE_SIZE,
            height: TEXTURE_SIZE,
            depth_or_array_layers: texture_layers,
        },
        mip_level_count: mip_levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for (layer, pixels) in texture_pixels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture_array,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: layer as u32,
                },
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(TEXTURE_SIZE * 4),
                rows_per_image: Some(TEXTURE_SIZE),
            },
            wgpu::Extent3d {
                width: TEXTURE_SIZE,
                height: TEXTURE_SIZE,
                depth_or_array_layers: 1,
            },
        );
    }
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("character-preview-base-color-sampler"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    });
    let texture_view = texture_array.create_view(&wgpu::TextureViewDescriptor {
        label: Some("character-preview-texture-array-view"),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    // Sampling a mipped texture removes the shimmering the old single-level
    // array caused, so the chain is generated for every model.
    mip_chain.generate(device, queue, &texture_array, texture_layers, mip_levels);
    let texture_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("character-preview-texture-group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&texture_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    });
    Ok((texture_array, texture_group))
}

/// Build the BlendShape CSR tables plus the bind group that reads them.
///
/// Without a morph sidecar the table is one empty range per vertex, so the
/// shader's morph loop runs zero times and the binding stays mandatory (no
/// optional bind group).
pub(super) fn create_morph_resources(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    morph_runtime: Option<&MorphRuntime>,
    vertex_total: usize,
    weights_buffer: &wgpu::Buffer,
    weight_heat_buffer: &wgpu::Buffer,
) -> Result<(wgpu::Buffer, wgpu::Buffer, wgpu::BindGroup)> {
    let morph_offsets: Vec<u32> = morph_runtime
        .as_ref()
        .map(|runtime| runtime.offsets.clone())
        .unwrap_or_else(|| vec![0; vertex_total + 1]);
    let morph_entries: Vec<[f32; 4]> = morph_runtime
        .as_ref()
        .map(|runtime| runtime.entries.clone())
        .unwrap_or_default();
    let morph_offsets_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("character-morph-offsets"),
        size: (morph_offsets.len() * std::mem::size_of::<u32>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(
        &morph_offsets_buffer,
        0,
        bytemuck::cast_slice(&morph_offsets),
    );
    // A zero-length storage binding is invalid, so keep at least one entry.
    let morph_entries_padded: Vec<[f32; 4]> = if morph_entries.is_empty() {
        vec![[0.0; 4]]
    } else {
        morph_entries
    };
    let morph_entries_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("character-morph-entries"),
        size: (morph_entries_padded.len() * std::mem::size_of::<[f32; 4]>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(
        &morph_entries_buffer,
        0,
        bytemuck::cast_slice(&morph_entries_padded),
    );
    let morph_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("character-morph-group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: morph_offsets_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: morph_entries_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: weights_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: weight_heat_buffer.as_entire_binding(),
            },
        ],
    });
    Ok((morph_offsets_buffer, morph_entries_buffer, morph_group))
}
