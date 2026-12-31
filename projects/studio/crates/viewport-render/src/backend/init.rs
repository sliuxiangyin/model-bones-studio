//! Renderer construction: device, pipelines, buffers and textures.

use super::*;

mod antialias;

type ContextHandles = (wgpu::Instance, wgpu::Adapter, wgpu::Device, wgpu::Queue);

// Only device creation is serialized. Cameras, render targets and mutable buffers
// remain private to each viewport. A lost device is replaced on the next open.
fn shared_device() -> Result<ContextHandles> {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };
    static GPU: Mutex<Option<(ContextHandles, Arc<AtomicBool>)>> = Mutex::new(None);
    let mut slot = GPU.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((handles, lost)) = slot.as_ref() {
        if !lost.load(Ordering::Acquire) {
            if std::env::var_os("MBS_LOAD_PROFILE").is_some() {
                println!("[load] GPU device reused");
            }
            return Ok(handles.clone());
        }
    }
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .context("no compatible WGPU adapter was found")?;
    let caps = adapter.limits();
    let limits = wgpu::Limits {
        max_storage_buffers_per_shader_stage: 5,
        max_texture_dimension_1d: caps.max_texture_dimension_1d,
        max_texture_dimension_2d: caps.max_texture_dimension_2d,
        max_texture_dimension_3d: caps.max_texture_dimension_3d,
        max_texture_array_layers: caps.max_texture_array_layers,
        ..wgpu::Limits::downlevel_defaults()
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("character-preview-device"),
        required_limits: limits,
        ..Default::default()
    }))
    .context("failed to create WGPU device")?;
    let lost = Arc::new(AtomicBool::new(false));
    let flag = lost.clone();
    device.set_device_lost_callback(move |_, _| flag.store(true, Ordering::Release));
    let handles = (instance, adapter, device, queue);
    *slot = Some((handles.clone(), lost));
    Ok(handles)
}

#[test]
#[ignore = "requires a GPU"]
fn capture_and_viewport_share_device() {
    let a = shared_device().unwrap();
    let b = shared_device().unwrap();
    assert_eq!(a.2, b.2);
    assert_eq!(a.3, b.3);
}
mod outline;
mod picking;
mod targets;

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
        Self::build_snapshot(model_path, width, height, defer, draft, None, false).await
    }

    /// Capture geometry and GPU buffers must use the same effective partition.
    pub async fn for_capture(
        model_path: &Path,
        size: u32,
    ) -> Result<(Self, model_core::loader::LoadedCharacter)> {
        let mut character = None;
        let renderer = Self::build_snapshot(
            model_path,
            size,
            size,
            false,
            None,
            Some(&mut character),
            false,
        )
        .await?;
        Ok((renderer, character.context("缺少取景模型快照")?))
    }

    /// Rest-pose detection must also work before the first ARP fit succeeds.
    pub async fn for_body_detection(
        path: &Path,
        width: u32,
        height: u32,
    ) -> Result<(Self, model_core::loader::LoadedCharacter)> {
        let mut character = None;
        let renderer =
            Self::build_snapshot(path, width, height, false, None, Some(&mut character), true)
                .await?;
        Ok((renderer, character.context("缺少身体取景模型快照")?))
    }

    async fn build_snapshot(
        model_path: &Path,
        width: u32,
        height: u32,
        defer: bool,
        draft: Option<model_core::loader::partition::Record>,
        capture: Option<&mut Option<model_core::loader::LoadedCharacter>>,
        detection_only: bool,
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
        let (mut loaded, file, images) = match draft {
            Some(record) => model_core::loader::load_partition_candidate(model_path, record)?,
            None => crate::loader::load_glb_with_images(model_path)?,
        };
        // P2-5 S5: load the baked ARKit BlendShape sidecar if this model has
        // one. Resolved before `loaded` is destructured because the morph map
        // needs the full character.
        load_tick.mark("mesh+rig");
        if let Some(slot) = capture {
            // 取景/手部检测快照保留加载后的旧 SHA 骨架（面部捕捉只按旧骨名查询）。
            *slot = Some(loaded.clone());
        }
        // 3.6：视口运行时骨架切 ARP 变形骨 + 非身体部件旧骨闭包。
        let foot_rolls = if detection_only {
            [None; 2]
        } else {
            model_core::arp::runtime::attach_runtime_rig(model_path, &mut loaded)
                .context("ARP 运行时骨架挂接失败")?.foot_rolls
        };
        let snapshot = defer.then(|| loaded.clone());
        let (sculpt, morph_runtime) = progressive::prepare(&loaded, model_path, defer)?;
        let (face_snap, preview_geometry) = expression_mesh::capture(&loaded);
        let morph_state = MorphState::with_shape_count(
            morph_runtime
                .as_ref()
                .map_or(0, |runtime| runtime.names.len()),
        );
        let face_locators =
            std::sync::Arc::new(model_core::loader::mouth::build_faceit_locators(&loaded));
        let LoadedCharacter {
            face_options: _,
            full_skin,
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
            hands,
            hand_note: _,
            hand_rebuilt: _,
            regions: _,
            display_regions,
            coarse_regions: _,
        } = loaded;
        // Root must be joint 0: non-skinned vertices are bound to it by index.
        anyhow::ensure!(
            skeleton.bones.first().is_some_and(|bone| {
                (detection_only || bone.name == "root.x") && bone.parent.is_none()
            }),
            "skeleton does not start with the ARP root bone"
        );
        let mut rig_bind = RigBind::build(&skeleton);
        rig_bind.foot_rolls = foot_rolls;
        let bone_index_by_name: std::collections::HashMap<&str, usize> = skeleton
            .bones
            .iter()
            .enumerate()
            .map(|(index, bone)| (bone.name.as_str(), index))
            .collect();
        let _ = &bone_index_by_name;
        load_tick.mark("sculpt+snap");
        let (instance, adapter, device, queue) = shared_device()?;
        let info = adapter.get_info();
        let adapter_limits = adapter.limits();
        let texture_size =
            model_core::runtime::fit_texture_size(adapter_limits.max_texture_dimension_2d);
        println!(
            "viewport: adapter {} - texture limit {} - base-colour cap {}px ({} layers)",
            info.name,
            adapter_limits.max_texture_dimension_2d,
            resources::texture_cap(texture_size, images.len(), defer),
            images.len()
        );

        let targets::Resources {
            output,
            scene,
            depth,
            scene_msaa,
            depth_msaa,
            part_texture,
        } = targets::create(&device, width, height);

        let camera_buffer = resources::checked_buffer(
            &device,
            &wgpu::BufferDescriptor {
                label: Some("character-preview-camera"),
                size: std::mem::size_of::<CameraUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        )?;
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
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    // The GPU overlay projection reads the same joint palette.
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                full_skin::entry(),
            ],
        });
        let joints_buffer = resources::checked_buffer(
            &device,
            &wgpu::BufferDescriptor {
                label: Some("character-preview-joints"),
                size: std::mem::size_of::<JointsUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        )?;
        let full_skin = full_skin::PreviewSkin::new(&device, &parts, &vertices, full_skin)?;
        let joints_group = full_skin.group(&device, &joints_layout, &joints_buffer);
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
        let morph_weights_buffer = resources::checked_buffer(
            &device,
            &wgpu::BufferDescriptor {
                label: Some("character-morph-weights"),
                size: std::mem::size_of::<MorphWeightsUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        )?;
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

        let antialias::Resources {
            post_shader,
            fxaa_pipeline,
            surface_fxaa_rgba_pipeline,
            surface_fxaa_bgra_pipeline,
            fxaa_group,
        } = antialias::create(
            &device,
            &queue,
            width,
            height,
            &scene,
            &depth,
            &camera_buffer,
        );

        let outline::Resources {
            outline_buffer,
            outline_group,
            part_view,
            alpha_blend,
            outline_pipeline,
        } = outline::create(&device, &queue, width, height, &part_texture, &post_shader);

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
        let overlay_params_buffer = resources::checked_buffer(
            &device,
            &wgpu::BufferDescriptor {
                label: Some("character-overlay-params"),
                size: std::mem::size_of::<OverlayParams>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        )?;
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
        // --- Octahedral bone overlay -----------------------------------------
        // Bake one static row per bone: SHA-space head/tail apices and ring
        // corners plus colours. Pose, camera, selection and hidden-bone flags
        // arrive through the shared uniforms, so the vertex shader maps every
        // row to 8 flat-shaded triangles without per-frame CPU projection.
        anyhow::ensure!(
            skeleton.bones.len() <= RUNTIME_JOINT_CAPACITY,
            "skeleton has {} bones but the joint palette holds {RUNTIME_JOINT_CAPACITY}",
            skeleton.bones.len()
        );
        let bone_octa_sources = resources::bone_octa_sources(&skeleton);
        let bone_octa_count = bone_octa_sources.len() as u32;
        let bone_octa_buffer = resources::checked_buffer(
            &device,
            &wgpu::BufferDescriptor {
                label: Some("character-bone-octa-sources"),
                size: (bone_octa_sources.len().max(1) * std::mem::size_of::<BoneOctaSource>())
                    as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        )?;
        if !bone_octa_sources.is_empty() {
            queue.write_buffer(
                &bone_octa_buffer,
                0,
                bytemuck::cast_slice(&bone_octa_sources),
            );
        }
        let bone_overlay_params = BoneOverlayParams {
            selected: u32::MAX,
            hide_lo: 0,
            hide_hi: 0,
            pad: 0,
        };
        let bone_overlay_params_buffer = resources::checked_buffer(
            &device,
            &wgpu::BufferDescriptor {
                label: Some("character-bone-overlay-params"),
                size: std::mem::size_of::<BoneOverlayParams>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        )?;
        queue.write_buffer(
            &bone_overlay_params_buffer,
            0,
            bytemuck::bytes_of(&bone_overlay_params),
        );
        // Screen-space view gizmo: CPU writes 12 NDC quads whenever the camera
        // changes; the overlay pass draws them after the bone/landmark overlay.
        let gizmo_buffer = resources::checked_buffer(
            &device,
            &wgpu::BufferDescriptor {
                label: Some("character-view-gizmo-instances"),
                size: std::mem::size_of::<OverlayInstance>() as u64
                    * crate::gizmo::GIZMO_INSTANCE_COUNT.max(512) as u64,
                usage: wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            },
        )?;
        // Pose-mode controller overlay: CPU-assembled segments/dots rebuilt only
        // when pose, camera, aspect or overlay state changes.
        let controller_buffer = resources::checked_buffer(
            &device,
            &wgpu::BufferDescriptor {
                label: Some("character-controller-overlay-instances"),
                size: std::mem::size_of::<OverlayInstance>() as u64
                    * controllers::CONTROLLER_INSTANCE_CAPACITY as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        )?;
        // Editable body/face annotation overlay: CPU-assembled instances rebuilt
        // when the annotation working copy, camera or aspect changes.
        let annotation_buffer = resources::checked_buffer(
            &device,
            &wgpu::BufferDescriptor {
                label: Some("character-annotation-overlay-instances"),
                size: std::mem::size_of::<OverlayInstance>() as u64
                    * annotations::ANNOTATION_INSTANCE_CAPACITY as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        )?;
        let bone_overlay_params_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("character-bone-overlay-params-layout"),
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
        let bone_overlay_params_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("character-bone-overlay-params-group"),
            layout: &bone_overlay_params_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: bone_overlay_params_buffer.as_entire_binding(),
            }],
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
                targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: Some(alpha_blend.clone()), write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let bone_octa_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("character-bone-octa-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../bone_octa.wgsl").into()),
        });
        let bone_octa_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("character-bone-octa-pipeline-layout"),
                bind_group_layouts: &[
                    Some(&camera_layout),
                    Some(&joints_layout),
                    Some(&bone_overlay_params_layout),
                    Some(&overlay_depth_layout),
                ],
                immediate_size: 0,
            });
        let bone_octa_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("character-bone-octa-pipeline"),
            layout: Some(&bone_octa_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &bone_octa_shader,
                entry_point: Some("vs_bone_octa"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<BoneOctaSource>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4,
                        4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4,
                        8 => Float32x4, 9 => Float32x4, 10 => Float32x4
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &bone_octa_shader,
                entry_point: Some("fs_bone_octa"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(alpha_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let picking::Resources {
            pick_pipeline,
            pick_group,
            pick_params_buffer,
            pick_result_buffer,
            pick_readback,
        } = picking::create(&device, &part_view);

        let vertex_buffer = resources::checked_buffer(
            &device,
            &wgpu::BufferDescriptor {
                label: Some("character-preview-vertices"),
                size: (vertices.len() * std::mem::size_of::<Vertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        )?;
        queue.write_buffer(&vertex_buffer, 0, bytemuck::cast_slice(&vertices));
        let index_buffer = resources::checked_buffer(
            &device,
            &wgpu::BufferDescriptor {
                label: Some("character-preview-indices"),
                size: (indices.len() * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::INDEX
                    | wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        )?;
        queue.write_buffer(&index_buffer, 0, bytemuck::cast_slice(&indices));

        let row_bytes = width * 4;
        let readback = resources::checked_buffer(
            &device,
            &wgpu::BufferDescriptor {
                label: Some("character-preview-readback"),
                size: u64::from(row_bytes) * u64::from(height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            },
        )?;
        let depth_readback = resources::checked_buffer(
            &device,
            &wgpu::BufferDescriptor {
                label: Some("character-preview-depth-readback"),
                size: u64::from(row_bytes) * u64::from(height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            },
        )?;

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
            hands,
            skeleton,
            body_mesh,
            weights,
            body_slots,
            rig_bind,
            joints_buffer,
            joints_layout,
            full_skin,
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
            bone_octa_pipeline,
            bone_octa_buffer,
            bone_octa_count,
            bone_overlay_params_buffer,
            bone_overlay_params_group,
            gizmo_buffer,
            blink_marks: vec![],
            controller_buffer,
            controller_count: 0,
            partition_lines: None,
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
