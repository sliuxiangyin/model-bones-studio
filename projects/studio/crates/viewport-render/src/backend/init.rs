//! Renderer construction: device, pipelines, buffers and textures.

use super::*;

impl GpuRenderer {
    /// Same renderer at an arbitrary framebuffer size.
    ///
    /// The interactive viewport follows `WIDTH`/`HEIGHT` (1280²), but the
    /// offscreen face snapshot needs a face-sized image; the projection follows
    /// the framebuffer so the picture is never stretched.
    pub async fn new_with_size(model_path: &Path, width: u32, height: u32) -> Result<Self> {
        Self::build(model_path, width, height, false, None).await
    }

    pub async fn new_progressive(model_path: &Path, width: u32, height: u32) -> Result<Self> {
        Self::build(model_path, width, height, true, None).await
    }

    pub(crate) async fn build(
        model_path: &Path,
        width: u32,
        height: u32,
        defer: bool,
        draft: Option<model_core::loader::partition::Record>,
    ) -> Result<Self> {
        Self::build_snapshot(model_path, width, height, defer, draft, None).await
    }

    /// Capture geometry and GPU buffers must use the same effective partition.
    pub async fn for_capture(model_path: &Path, size: u32) -> Result<(Self, model_core::loader::LoadedCharacter)> {
        let mut character = None;
        let renderer = Self::build_snapshot(model_path, size, size, false, None, Some(&mut character)).await?;
        Ok((renderer, character.context("缺少取景模型快照")?))
    }

    async fn build_snapshot(
        model_path: &Path,
        width: u32,
        height: u32,
        defer: bool,
        draft: Option<model_core::loader::partition::Record>,
        capture: Option<&mut Option<model_core::loader::LoadedCharacter>>,
    ) -> Result<Self> {
        anyhow::ensure!(
            width > 0 && height > 0,
            "render target size must be positive"
        );
        // Texture readback requires the row stride to be 256-byte aligned.
        anyhow::ensure!(
            (width * 4) % 256 == 0,
            "render target width must be a multiple of 64 pixels for texture readback"
        );
        let mut load_tick = crate::backend::LoadTick::start();
        let (loaded, file, images) = match draft {
            Some(record) => model_core::loader::load_partition_candidate(model_path, record)?,
            None => crate::loader::load_glb_with_images(model_path)?,
        };
        // P2-5 S5: load the baked ARKit BlendShape sidecar if this model has
        // one. Resolved before `loaded` is destructured because the morph map
        // needs the full character.
        load_tick.mark("mesh+rig");
        if let Some(slot) = capture {
            *slot = Some(loaded.clone());
        }
        let snapshot = defer.then(|| loaded.clone());
        let (sculpt, morph_runtime) = progressive::prepare(&loaded, model_path, defer)?;
        let (face_snap, preview_geometry) = expression_mesh::capture(&loaded);
        let morph_state = MorphState::with_shape_count(
            morph_runtime
                .as_ref()
                .map_or(0, |runtime| runtime.names.len()),
        );
        let face_locators = std::sync::Arc::new(model_core::loader::mouth::build_faceit_locators(&loaded));
        let LoadedCharacter {
            face_options: _,
            vertices,
            indices,
            components,
            landmarks,
            skeleton,
            body_mesh,
            weights,
            center,
            radius,
            parts,
            classifications,
            part_signature,
            facial_bones: _,
            eye_pivots: _,
            lid_bands: _,
            head_shell: _,
            mouth_sheet: _,
            hands: _,
            hand_note: _,
            hand_rebuilt: _,
            regions: _,
            display_regions,
            coarse_regions: _,
        } = loaded;
        // Root must be joint 0: non-skinned vertices are bound to it by index.
        anyhow::ensure!(
            skeleton
                .bones
                .first()
                .is_some_and(|bone| bone.name == BoneName::Root.as_str()),
            "skeleton does not start with the root bone"
        );
        let rig_bind = RigBind::build(&skeleton);
        let bone_index_by_name: std::collections::HashMap<&str, usize> = skeleton
            .bones
            .iter()
            .enumerate()
            .map(|(index, bone)| (bone.name.as_str(), index))
            .collect();
        let _ = &bone_index_by_name;
        load_tick.mark("sculpt+snap");
        let instance = wgpu::Instance::default();
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: None,
                ..Default::default()
            })
            .await
            .context("no compatible WGPU adapter was found")?;
        let info = adapter.get_info();
        // The base-colour array is 4096 wide by preference, but
        // downlevel_defaults() caps max_texture_dimension_2d at 2048:
        // building the array at the preferred size then fails validation and
        // panics at startup. So the size is fitted to what the adapter can
        // actually do, and the device is asked for the matching limit.
        let adapter_limits = adapter.limits();
        let texture_size =
            model_core::runtime::fit_texture_size(adapter_limits.max_texture_dimension_2d);
        let mut limits = wgpu::Limits::downlevel_defaults();
        limits.max_texture_dimension_1d = adapter_limits.max_texture_dimension_1d;
        limits.max_texture_dimension_2d = adapter_limits.max_texture_dimension_2d;
        limits.max_texture_dimension_3d = adapter_limits.max_texture_dimension_3d;
        limits.max_texture_array_layers = adapter_limits.max_texture_array_layers;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("character-preview-device"),
                required_features: wgpu::Features::empty(),
                required_limits: limits,
                ..Default::default()
            })
            .await
            .context("failed to create WGPU device")?;
        println!(
            "viewport: adapter {} - texture limit {} - base-colour array {}",
            info.name, adapter_limits.max_texture_dimension_2d, texture_size
        );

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

        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-preview-camera"),
            size: std::mem::size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("character-preview-camera-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                // The GPU overlay projection reads the same camera uniform, and
                // the fragment stage reads `shading_mode` from it.
                visibility: wgpu::ShaderStages::VERTEX
                    | wgpu::ShaderStages::FRAGMENT
                    | wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let camera_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("character-preview-camera-group"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });
        let joints_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("character-preview-joints-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                // The GPU overlay projection reads the same joint palette.
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let joints_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-preview-joints"),
            size: std::mem::size_of::<JointsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let joints_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("character-preview-joints-group"),
            layout: &joints_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: joints_buffer.as_entire_binding(),
            }],
        });
        // The base-colour texture array and the group that samples it are
        // model-dependent: the layer count follows the file, so a runtime
        // model swap rebuilds them on the same device.
        let mip_chain = resources::MipChain::new(&device);
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("character-preview-texture-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                // Baked-light estimate per layer: the studio modes divide
                // the exporter's baked shadowing back out of the colour.
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                super::material::layout(3),
                super::material::layout(4),
                super::material::layout(5),
                super::material::layout(6),
            ],
        });
        load_tick.mark("device+setup");
        let ((texture_array, texture_group, light), streaming) = progressive::TextureJob::new(
            &device,
            &queue,
            &texture_layout,
            &mip_chain,
        )
        .initial((file, images), &vertices, &parts, snapshot, model_path)?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("character-preview-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../character.wgsl").into()),
        });

        // --- P2-5 S5 morph targets -------------------------------------------
        // Static CSR table over the whole vertex buffer. Without a sidecar the
        // table is one empty range per vertex, so the shader's morph loop runs
        // zero times and the binding stays mandatory (no optional bind group).
        let vertex_total = vertices.len();
        let morph_weights_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-morph-weights"),
            size: std::mem::size_of::<MorphWeightsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let body_slots = crate::service::inspection::body_slots(&parts, &vertices);
        let region_bits = skin_view::region_bits(&display_regions);
        let weight_heat_buffer =
            skin_view::heat_buffer(&device, &parts, vertices.len(), &region_bits);
        let morph_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("character-morph-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // Weight-heat overlay shares this group to stay within the
                // downlevel_defaults() max_bind_groups of 4. The vertex stage
                // computes the per-vertex heat weight; the fragment stage
                // reads `mode` when compositing the tint.
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        // The BlendShape CSR tables are model-dependent; a runtime model swap
        // rebuilds them with the same helper.
        let (morph_offsets_buffer, morph_entries_buffer, morph_group) =
            resources::create_morph_resources(
                &device,
                &queue,
                &morph_layout,
                morph_runtime.as_ref(),
                vertex_total,
                &morph_weights_buffer,
                &weight_heat_buffer,
            )?;

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("character-preview-pipeline-layout"),
            bind_group_layouts: &[
                Some(&camera_layout),
                Some(&joints_layout),
                Some(&texture_layout),
                Some(&morph_layout),
            ],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("character-preview-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x2, 4 => Uint32, 5 => Uint32x4, 6 => Float32x4, 7 => Uint32, 8 => Float32],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                    // Component-id mask; integers must not be blended.
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::R32Uint,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                ],
            }),
            multiview_mask: None,
            cache: None,
        });

        // P3 interactive variants. Colour uses 4 samples and resolves into the
        // same `scene` the headless path writes directly. The R32Uint part id
        // is painted in a second, single-sample pass: integer attachments
        // cannot share a multisampled resolve, and picking needs exact ids.
        let msaa_desc = wgpu::RenderPipelineDescriptor {
            label: Some("character-preview-pipeline-msaa4"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x2, 4 => Uint32, 5 => Uint32x4, 6 => Float32x4, 7 => Uint32, 8 => Float32],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: 4,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_msaa_color"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        };
        let pipeline_msaa = device.create_render_pipeline(&msaa_desc);
        let skin = skin_view::SkinView::new(
            &device,
            &camera_layout,
            &texture_layout,
            &morph_layout,
            msaa_desc,
        );
        let pipeline_part = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("character-preview-pipeline-part-mask"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x2, 4 => Uint32, 5 => Uint32x4, 6 => Float32x4, 7 => Uint32, 8 => Float32],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_msaa_part"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::R32Uint,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        // --- GPU post chain ---------------------------------------------------
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("character-post-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../post.wgsl").into()),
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
                    binding: 3, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None,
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
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&depth.create_view(&Default::default())) },
                wgpu::BindGroupEntry { binding: 4, resource: camera_buffer.as_entire_binding() },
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
        let outline_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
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

        // GPU skeleton/landmark overlay: instanced quads with depth sampling.
        // Headless snapshots render their own aspect; the interactive renderer
        // starts square and is retuned by `set_viewport_aspect` on window resize.
        let overlay_params = OverlayParams {
            viewport: [
                width as f32,
                height as f32,
                width as f32 / height as f32,
                0.0,
            ],
        };
        let overlay_params_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-overlay-params"),
            size: std::mem::size_of::<OverlayParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(
            &overlay_params_buffer,
            0,
            bytemuck::bytes_of(&overlay_params),
        );
        let overlay_params_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("character-overlay-params-layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
        let overlay_params_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("character-overlay-params-group"),
            layout: &overlay_params_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: overlay_params_buffer.as_entire_binding(),
            }],
        });
        let overlay_depth_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("character-overlay-depth-layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                }],
            });
        let overlay_depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        let overlay_depth_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("character-overlay-depth-group"),
            layout: &overlay_depth_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&overlay_depth_view),
            }],
        });
        // --- GPU overlay projection ------------------------------------------
        // Bake the immutable half of every overlay instance once: SHA-space
        // endpoints, colours (normal/selected/occluded) and radius. Pose and
        // camera arrive through their existing uniforms, so the compute pass
        // replaces the old per-frame CPU projection and instance upload.
        let radius_scale = width as f32 / WIDTH as f32;
        let line_radius = 3.0 * radius_scale;
        anyhow::ensure!(
            skeleton.bones.len() <= JOINT_COUNT,
            "skeleton has {} bones but the joint palette holds {JOINT_COUNT}",
            skeleton.bones.len()
        );
        let overlay_sources = resources::bone_overlay_sources(&skeleton, line_radius);
        // Body/face annotation markers are no longer baked here: the editable
        // annotation layer (backend/annotations.rs) owns them so edits can be
        // re-uploaded without rebuilding the static skeleton overlay.
        anyhow::ensure!(
            overlay_sources.len() <= MAX_OVERLAY_INSTANCES as usize,
            "overlay needs {} instances but the cap is {MAX_OVERLAY_INSTANCES}",
            overlay_sources.len()
        );
        let overlay_instance_count = overlay_sources.len() as u32;
        let overlay_source_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-overlay-sources"),
            size: (overlay_sources.len() * std::mem::size_of::<OverlaySource>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(
            &overlay_source_buffer,
            0,
            bytemuck::cast_slice(&overlay_sources),
        );

        // Written by the compute pass, read as an instance vertex buffer by
        // the overlay pass. COPY_SRC exists only for the GPU regression test.
        let overlay_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-overlay-instances"),
            size: std::mem::size_of::<OverlayInstance>() as u64 * MAX_OVERLAY_INSTANCES,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let overlay_compute_params = OverlayComputeParams {
            selected: u32::MAX,
            count: overlay_instance_count,
            pad: [0; 2],
            viewport: [width as f32, height as f32, radius_scale, 0.0],
        };
        let overlay_compute_params_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-overlay-compute-params"),
            size: std::mem::size_of::<OverlayComputeParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(
            &overlay_compute_params_buffer,
            0,
            bytemuck::bytes_of(&overlay_compute_params),
        );
        // Screen-space view gizmo: CPU writes 12 NDC quads whenever the camera
        // changes; the overlay pass draws them after the bone/landmark overlay.
        let gizmo_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-view-gizmo-instances"),
            size: std::mem::size_of::<OverlayInstance>() as u64
                * crate::gizmo::GIZMO_INSTANCE_COUNT.max(512) as u64,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        // Pose-mode controller overlay: CPU-assembled segments/dots rebuilt only
        // when pose, camera, aspect or overlay state changes.
        let controller_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-controller-overlay-instances"),
            size: std::mem::size_of::<OverlayInstance>() as u64
                * controllers::CONTROLLER_INSTANCE_CAPACITY as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Editable body/face annotation overlay: CPU-assembled instances rebuilt
        // when the annotation working copy, camera or aspect changes.
        let annotation_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-annotation-overlay-instances"),
            size: std::mem::size_of::<OverlayInstance>() as u64
                * annotations::ANNOTATION_INSTANCE_CAPACITY as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let overlay_source_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("character-overlay-source-layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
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
        let overlay_compute_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("character-overlay-source-group"),
            layout: &overlay_source_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: overlay_source_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: overlay_buffer.as_entire_binding(),
                },
            ],
        });
        let overlay_compute_params_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("character-overlay-compute-params-layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
        let overlay_compute_params_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("character-overlay-compute-params-group"),
            layout: &overlay_compute_params_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: overlay_compute_params_buffer.as_entire_binding(),
            }],
        });
        let overlay_compute_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("character-overlay-compute-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../overlay_compute.wgsl").into()),
        });
        let overlay_compute_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("character-overlay-compute-pipeline-layout"),
                bind_group_layouts: &[
                    Some(&camera_layout),
                    Some(&joints_layout),
                    Some(&overlay_source_layout),
                    Some(&overlay_compute_params_layout),
                ],
                immediate_size: 0,
            });
        let overlay_compute_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("character-overlay-compute-pipeline"),
                layout: Some(&overlay_compute_pipeline_layout),
                module: &overlay_compute_shader,
                entry_point: Some("cs_project_overlay"),
                compilation_options: Default::default(),
                cache: None,
            });
        let overlay_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("character-overlay-pipeline-layout"),
                // post.wgsl declares these at groups 2 and 3; groups 0/1 belong
                // to FXAA and outline in the same shader module.
                bind_group_layouts: &[
                    None,
                    None,
                    Some(&overlay_params_layout),
                    Some(&overlay_depth_layout),
                ],
                immediate_size: 0,
            });
        let overlay_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("character-overlay-pipeline"),
            layout: Some(&overlay_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_overlay"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<OverlayInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_overlay"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: Some(alpha_blend), write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });

        // --- GPU point pick ---------------------------------------------------
        // Samples `part_texture` at a few pixels inside a compute pass, so
        // hover/click map back 16 bytes instead of the whole ~6.5 MB mask.
        let pick_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("character-pick-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../pick.wgsl").into()),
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
                    resource: wgpu::BindingResource::TextureView(&part_view),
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

        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-preview-vertices"),
            size: (vertices.len() * std::mem::size_of::<Vertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&vertex_buffer, 0, bytemuck::cast_slice(&vertices));
        let index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-preview-indices"),
            size: (indices.len() * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX
                | wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&index_buffer, 0, bytemuck::cast_slice(&indices));

        let row_bytes = width * 4;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-preview-readback"),
            size: u64::from(row_bytes) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let depth_readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-preview-depth-readback"),
            size: u64::from(row_bytes) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        load_tick.mark("textures+pipelines");
        Ok(Self {
            device,
            queue,
            camera_buffer,
            camera_group,
            vertex_buffer,
            index_buffer,
            index_count: indices.len() as u32,
            pipeline,
            pipeline_msaa,
            pipeline_part,
            output,
            scene,
            depth,
            scene_msaa,
            depth_msaa,
            part_texture,
            readback,
            depth_readback,
            row_bytes,
            pick_pipeline,
            pick_group,
            pick_params_buffer,
            pick_result_buffer,
            pick_readback,
            center,
            radius,
            face_snap,
            landmarks,
            skeleton,
            body_mesh,
            weights,
            body_slots,
            rig_bind,
            joints_buffer,
            joints_group,
            _texture_array: texture_array,
            light,
            texture_group,
            texture_layout,
            mip_chain,
            streaming,
            morph_runtime,
            morph_state,
            morph_layout,
            sculpt,
            sculpt_active: false,
            _morph_offsets_buffer: morph_offsets_buffer,
            _morph_entries_buffer: morph_entries_buffer,
            morph_weights_buffer,
            morph_group,
            cached_morph: None,
            weight_heat_buffer,
            skin,
            region_bits,
            region_masks: [0; 2],
            cached_weight_heat: None,
            fxaa_pipeline,
            surface_fxaa_rgba_pipeline,
            surface_fxaa_bgra_pipeline,
            active_surface_format: None,
            fxaa_group,
            overlay_text: super::text::env_overlay_text(),
            text_layer: None,
            view_gizmo: crate::gizmo::ViewGizmoState::default(),
            gizmo_layer: None,
            surface_pixel_size: (width, height),
            outline_pipeline,
            outline_group,
            outline_buffer,
            overlay_pipeline,
            overlay_params_buffer,
            overlay_params_group,
            overlay_depth_group,
            overlay_buffer,
            gizmo_buffer,
            blink_marks: vec![],
            controller_buffer,
            controller_count: 0,
            partition_lines:None,
            brush_cursor: None,
            pose_overlay: PoseOverlayState::default(),
            cached_controller_overlay: None,
            annotation_buffer,
            annotation_count: 0,
            face_locators,
            preview_geometry,
            expression_gpu: None,
            annotation_overlay: AnnotationOverlayState::default(),
            cached_annotation: None,
            _overlay_source_buffer: overlay_source_buffer,
            overlay_source_layout,
            overlay_compute_pipeline,
            overlay_compute_group,
            overlay_compute_params_buffer,
            overlay_compute_params_group,
            overlay_instance_count,
            cached_pose: None,
            cached_camera: None,
            cached_shading: None,
            cached_selected_bone: None,
            cached_selected_part: None,
            hidden_bone_mask: [0; 2],
            cached_hidden_bones: None,
            adapter_name: format!("{} ({:?})", info.name, info.backend),
            instance,
            adapter,
            all_indices: indices,
            parts,
            components,
            classifications,
            part_signature,
            model_path: model_path.to_path_buf(),
            width,
            height,
            aspect: width as f32 / height as f32,
        })
    }
}
