//! Shared GPU resource builders.
//!
//! The initial load (init.rs) and a runtime model swap (reload.rs) need the
//! same model-dependent resources: the base-colour texture array, the
//! BlendShape CSR tables and the skeleton overlay source rows. Both paths
//! call these helpers, so a file opened at runtime gets exactly the same
//! treatment as the model the app started with.

use super::illumination::{DeferredLight, ILLUMINATION_GRID};
use super::*;

/// u8 RGBA -> normalised f32 RGBA.
fn rgba4(color: [u8; 4]) -> [f32; 4] {
    [
        color[0] as f32 / 255.0,
        color[1] as f32 / 255.0,
        color[2] as f32 / 255.0,
        color[3] as f32 / 255.0,
    ]
}

/// Bake the static octahedral bone rows: head/tail apices and the four ring
/// corners per bone in SHA rest space.
///
/// Ring proportions follow Blender's octahedral bones: the widest point sits
/// 10% of the bone length from the head, with a radius of 10% of the length.
/// The ring uses the bone's local X/Z axes so its roll stays stable in pose,
/// and the joint matrix deform-skins all six points on the GPU. Colours and
/// the joint index are immutable; pose/camera/selection arrive through their
/// own uniforms, so a new model only rebuilds this table.
pub(super) fn bone_octa_sources(skeleton: &DraftSkeleton) -> Vec<BoneOctaSource> {
    const RING_POSITION: f32 = 0.1;
    const RING_RADIUS: f32 = 0.1;
    let mut out = Vec::with_capacity(skeleton.bones.len());
    for (index, bone) in skeleton.bones.iter().enumerate() {
        let (color, dim) = crate::overlay::bone_overlay_colors(bone, false);
        let (selected_color, selected_dim) = crate::overlay::bone_overlay_colors(bone, true);
        let axis = bone.tail - bone.head;
        let length = axis.length();
        let local_y = bone.axes.col(1);
        let y = if length > 1e-6 {
            axis / length
        } else {
            local_y
        };
        let mut x = bone.axes.col(0);
        x -= y * x.dot(y);
        if x.length_squared() < 1e-8 {
            x = y.cross(Vec3::Z);
            if x.length_squared() < 1e-8 {
                x = y.cross(Vec3::X);
            }
        }
        let x = x.normalize_or_zero();
        let z = x.cross(y);
        let center = bone.head + y * (length * RING_POSITION);
        let radius = length * RING_RADIUS;
        let ring = [
            center + x * radius + z * radius,
            center - x * radius + z * radius,
            center - x * radius - z * radius,
            center + x * radius - z * radius,
        ];
        out.push(BoneOctaSource {
            head: [bone.head.x, bone.head.y, bone.head.z, 0.0],
            tail: [bone.tail.x, bone.tail.y, bone.tail.z, 0.0],
            ring: [
                [ring[0].x, ring[0].y, ring[0].z, 0.0],
                [ring[1].x, ring[1].y, ring[1].z, 0.0],
                [ring[2].x, ring[2].y, ring[2].z, 0.0],
                [ring[3].x, ring[3].y, ring[3].z, 0.0],
            ],
            color: rgba4(color),
            dim: rgba4(dim),
            selected_color: rgba4(selected_color),
            selected_dim: rgba4(selected_dim),
            meta: [index as f32, length, 0.0, 0.0],
        });
    }
    out
}

/// The GPU-side mip chain generator.
///
/// The base-colour array is uploaded at full resolution, so the smaller
/// levels are rendered on the GPU. Keeping the pipeline here lets a swapped
/// model get its own chain instead of reusing the previous model's.
#[derive(Clone)]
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

/// Decode only referenced base-colour images, using the mesh loader’s binary chunk.
// Budget the whole RGBA8 array including mipmaps. Offscreen captures can
// coexist with the progressive viewport and need less texture detail.
pub(super) fn texture_cap(limit: u32, layers: usize, progressive: bool) -> u32 {
    let budget = if progressive { 256u64 } else { 96u64 } * 1024 * 1024;
    let mut edge = 1u32 << limit.max(1).min(crate::loader::TEXTURE_SIZE).ilog2();
    if !progressive {
        edge = edge.min(2048);
    }
    while edge > 1 && u64::from(edge).pow(2) * 16 * layers.max(1) as u64 > budget * 3 {
        edge /= 2;
    }
    edge
}

#[test]
fn array_budget_includes_all_layers_and_mips() {
    assert_eq!(texture_cap(32768, 1, true), 4096);
    assert_eq!(texture_cap(32768, 9, true), 2048);
    assert_eq!(texture_cap(32768, 9, false), 1024);
    assert_eq!(texture_cap(1024, 1, true), 1024);
    assert_eq!(texture_cap(32768, 256, true), 256);
}

pub(super) fn checked_buffer(
    device: &wgpu::Device,
    desc: &wgpu::BufferDescriptor<'_>,
) -> Result<wgpu::Buffer> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let buffer = device.create_buffer(desc);
    if pollster::block_on(scope.pop()).is_some() {
        anyhow::bail!(
            "GPU 显存不足，无法创建 {}（{} MiB），请关闭占用显存的应用后重试",
            desc.label.unwrap_or("buffer"),
            desc.size.div_ceil(1024 * 1024)
        );
    }
    Ok(buffer)
}

pub(super) fn create_texture_resources(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    source: (gltf::Gltf, Vec<u32>),
    cache: Option<&std::path::Path>,
    parts: &[model_core::loader::MeshPart],
    vertices: &[Vertex],
    mip_chain: &MipChain,
) -> Result<super::progressive::Textures> {
    let mut load_tick = crate::backend::LoadTick::start();
    let limit = texture_cap(
        device.limits().max_texture_dimension_2d,
        source.1.len(),
        false,
    );
    let (texture_size, texture_pixels) =
        model_core::loader::cached_layers(&source.0, &source.1, limit, cache, || false)?;
    let material =
        super::material::views(device, queue, Some((&source.0, parts, cache)), &|| false)?;
    drop(source);
    load_tick.mark("decode+resize");
    upload_layers(
        device,
        queue,
        layout,
        vertices,
        mip_chain,
        texture_size,
        texture_pixels,
        material,
    )
}

pub(super) fn upload_layers(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    vertices: &[Vertex],
    mip_chain: &MipChain,
    texture_size: u32,
    texture_pixels: Vec<Vec<u8>>,
    material: [wgpu::TextureView; 4],
) -> Result<super::progressive::Textures> {
    let mut load_tick = crate::backend::LoadTick::start();
    let texture_layers = texture_pixels.len() as u32;
    anyhow::ensure!(
        texture_layers <= device.limits().max_texture_array_layers,
        "too many base-color layers: {texture_layers}"
    );
    // All vertex layers use the compact first-reference order.
    for vertex in vertices {
        anyhow::ensure!(
            vertex.tex_layer == NO_TEXTURE_LAYER || vertex.tex_layer < texture_layers,
            "vertex references texture image {} outside the {texture_layers} decoded layers",
            vertex.tex_layer
        );
    }
    if std::env::var_os("MBS_LOAD_PROFILE").is_some() {
        println!("[load] {texture_layers} layers at {texture_size}px");
    }
    let Some(texture_array) =
        super::shared_color::acquire(device, texture_size, &texture_pixels, || {
            upload_color(device, queue, mip_chain, texture_size, &texture_pixels)
        })?
    else {
        anyhow::ensure!(
            texture_size > 256,
            "GPU 显存不足，无法创建 {texture_layers} 层 {texture_size}px 贴图数组"
        );
        let next = texture_size / 2;
        eprintln!("[GPU] 显存不足，基础色贴图降级 {texture_size} → {next}px");
        let smaller = texture_pixels
            .into_iter()
            .map(|pixels| {
                let image = image::RgbaImage::from_raw(texture_size, texture_size, pixels)
                    .context("基础色贴图尺寸无效")?;
                Ok(image::imageops::resize(
                    &image,
                    next,
                    next,
                    image::imageops::FilterType::Triangle,
                )
                .into_raw())
            })
            .collect::<Result<Vec<_>>>()?;
        return upload_layers(
            device, queue, layout, vertices, mip_chain, next, smaller, material,
        );
    };
    load_tick.mark("base colour + mips");
    finish_layers(
        device,
        queue,
        layout,
        texture_size,
        texture_pixels,
        material,
        texture_array,
    )
}

fn upload_color(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mip_chain: &MipChain,
    texture_size: u32,
    texture_pixels: &[Vec<u8>],
) -> Result<Option<wgpu::Texture>> {
    let texture_layers = texture_pixels.len() as u32;
    let mip_levels = mip_level_count(texture_size);
    let allocation = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let texture_array = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("character-preview-base-color-array"),
        size: wgpu::Extent3d {
            width: texture_size,
            height: texture_size,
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
    if pollster::block_on(allocation.pop()).is_some() {
        return Ok(None);
    }
    let mut pending = 0;
    for (layer, pixels) in texture_pixels.iter().enumerate() {
        let upload = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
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
                bytes_per_row: Some(texture_size * 4),
                rows_per_image: Some(texture_size),
            },
            wgpu::Extent3d {
                width: texture_size,
                height: texture_size,
                depth_or_array_layers: 1,
            },
        );
        pending += pixels.len();
        // Retire staging buffers before queuing another large batch.
        if pending >= 32 * 1024 * 1024 {
            queue.submit([]);
            device.poll(wgpu::PollType::wait_indefinitely())?;
            pending = 0;
        }
        anyhow::ensure!(
            pollster::block_on(upload.pop()).is_none(),
            "GPU 显存不足，上传第 {} 层贴图失败",
            layer + 1
        );
    }
    mip_chain.generate(device, queue, &texture_array, texture_layers, mip_levels);
    Ok(Some(texture_array))
}

fn finish_layers(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    texture_size: u32,
    texture_pixels: Vec<Vec<u8>>,
    material: [wgpu::TextureView; 4],
    texture_array: super::shared_color::SharedColor,
) -> Result<super::progressive::Textures> {
    let mut load_tick = crate::backend::LoadTick::start();
    let texture_layers = texture_pixels.len() as u32;
    let illumination = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("character-preview-illumination-array"),
        size: wgpu::Extent3d {
            width: ILLUMINATION_GRID as u32,
            height: ILLUMINATION_GRID as u32,
            depth_or_array_layers: texture_layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let illumination_view = illumination.create_view(&wgpu::TextureViewDescriptor {
        label: Some("character-preview-illumination-array-view"),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("character-preview-base-color-sampler"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        // Skin seen at a grazing angle (cheeks, forehead) loses detail with
        // isotropic mip selection; 16x keeps the mip level along the view
        // direction. All filter modes stay linear, which wgpu requires.
        anisotropy_clamp: 16,
        ..Default::default()
    });
    let texture_view = texture_array
        .texture
        .create_view(&wgpu::TextureViewDescriptor {
            label: Some("character-preview-texture-array-view"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
    // Each renderer binds its own mutable illumination alongside the shared colour.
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
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&illumination_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&material[0]),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&material[1]),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&material[2]),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(&material[3]),
            },
        ],
    });
    load_tick.mark("material bindings");
    let light = DeferredLight::new(illumination, queue, texture_pixels, texture_size);
    load_tick.mark("preview samples");
    Ok((texture_array, texture_group, light))
}

#[cfg(test)]
#[test]
#[ignore = "requires role-1.glb and a 4K-capable adapter"]
fn native_vs_upscaled() -> Result<()> {
    use model_core::config::RUNTIME_JOINT_CAPACITY;
    let path = crate::runtime::resource("workspace/characters/role-1.glb")?;
    let mut gpu = pollster::block_on(GpuRenderer::new_with_size(&path, 256, 256))?;
    let camera = CameraState {
        orthographic: false,
        yaw: 0.,
        pitch: 0.,
        zoom: 1.,
        pan_x: 0.,
        pan_y: 0.,
    };
    let pose = PoseState::rest(RUNTIME_JOINT_CAPACITY);
    let native = gpu.render_raw(camera, &pose, None)?;
    let (loaded, file, ids) = crate::loader::load_glb_with_images(&path)?;
    let mut original = crate::loader::load_textures(&file.document, file.blob.as_ref().unwrap())?;
    let pixels = ids
        .iter()
        .map(|&id| std::mem::take(&mut original[id as usize]))
        .collect();
    let (_, group, _) = upload_layers(
        &gpu.device,
        &gpu.queue,
        &gpu.texture_layout,
        &loaded.vertices,
        &gpu.mip_chain,
        4096,
        pixels,
        super::material::views(
            &gpu.device,
            &gpu.queue,
            Some((&file, &loaded.parts, None)),
            &|| false,
        )?,
    )?;
    gpu.texture_group = group;
    let upscaled = gpu.render_raw(camera, &pose, None)?;
    assert_eq!(native.depth, upscaled.depth);
    let mut sum = 0u64;
    let mut peak = 0;
    let mut count = 0;
    for ((a, b), &depth) in native
        .color
        .chunks_exact(4)
        .zip(upscaled.color.chunks_exact(4))
        .zip(&native.depth)
    {
        if depth >= 1. {
            continue;
        }
        for k in 0..3 {
            let d = a[k].abs_diff(b[k]);
            sum += d as u64;
            peak = peak.max(d);
            count += 1;
        }
    }
    assert!(count > 0);
    let mean = sum as f64 / count as f64;
    println!("foreground RGB MAE={mean:.4} peak={peak}, channels={count}");
    assert!(mean < 2.0);
    Ok(())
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
