//! Swap the model behind the running renderer.
//!
//! The GPU device, the pipelines and the native swapchain stay exactly as
//! they are: only the model-dependent resources (mesh buffers, base-colour
//! textures, BlendShape tables, skeleton overlay) are rebuilt. The wgpu child
//! window therefore stays valid, so the viewport keeps drawing while another
//! GLB is loaded.

use super::*;
use std::path::Path;

impl GpuRenderer {
    pub(super) fn replace_overlay_sources(&mut self, sources: &[OverlaySource]) {
        let overlay_source_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-overlay-sources"),
            size: (sources.len() * std::mem::size_of::<OverlaySource>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue
            .write_buffer(&overlay_source_buffer, 0, bytemuck::cast_slice(sources));
        self._overlay_source_buffer = overlay_source_buffer;
        self.overlay_instance_count = sources.len() as u32;
        let overlay_compute_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("character-overlay-source-group"),
            layout: &self.overlay_source_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self._overlay_source_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.overlay_buffer.as_entire_binding(),
                },
            ],
        });
        self.overlay_compute_group = overlay_compute_group;
    }

    /// Load `model_path` into the running renderer.
    ///
    /// Everything the new file brings (mesh, textures, rig, morph targets) is
    /// rebuilt on the current device; everything the file does not bring
    /// (device, pipelines, swapchain, framebuffer size) is kept.
    pub fn reload_model(&mut self, model_path: &Path) -> Result<String> {
        let mut tick = LoadTick::start();
        let model = crate::loader::load_glb_with_images(model_path)?;
        tick.mark("mesh+rig");
        self.install_model(model_path, model, false)
    }

    pub fn reload_progressive(&mut self, model_path: &Path) -> Result<String> {
        let model = crate::loader::load_glb_with_images(model_path)?;
        self.install_model(model_path, model, true)
    }

    pub(crate) fn install_model(
        &mut self,
        model_path: &Path,
        model: progressive::Model,
        defer: bool,
    ) -> Result<String> {
        self.install_candidate(model_path, model, defer, None)
    }

    pub(crate) fn install_candidate(
        &mut self,
        model_path: &Path,
        model: progressive::Model,
        defer: bool,
        draft: Option<&model_core::loader::partition::Record>,
    ) -> Result<String> {
        let mut load_tick = crate::backend::LoadTick::start();
        let (loaded, file, images) = model;
        // Morph sidecar next to the GLB, same naming rule as the first load.
        let snapshot = defer.then(|| loaded.clone());
        let (sculpt, morph_runtime) = progressive::prepare(&loaded, model_path, defer)?;
        let face_snap = crate::loader::welded_head_shell(&loaded).map(|shell| {
            Arc::new(crate::service::FaceSnapMesh {
                positions: shell
                    .mesh
                    .positions
                    .iter()
                    .map(|p| Vec3::new(p.x, p.z, -p.y))
                    .collect(),
                triangles: shell.mesh.triangles.clone(),
            })
        });
        let region_bits = skin_view::region_bits(&loaded.display_regions);
        let LoadedCharacter {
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
            ..
        } = loaded;

        // Skeleton overlay: the bone count follows the model, so the source
        // table and the group that reads it are rebuilt too.
        let line_radius = 3.0 * self.width as f32 / WIDTH as f32;
        let sources = resources::bone_overlay_sources(&skeleton, line_radius);
        anyhow::ensure!(
            sources.len() <= MAX_OVERLAY_INSTANCES as usize,
            "overlay needs {} instances but the cap is {MAX_OVERLAY_INSTANCES}",
            sources.len()
        );
        // --- GPU resources, rebuilt on the same device ---------------------
        load_tick.mark("sculpt+snap");
        let ((texture_array, texture_group, light), streaming) = progressive::TextureJob::new(
            &self.device,
            &self.queue,
            &self.texture_layout,
            &self.mip_chain,
        )
        .initial((file, images), &vertices, snapshot, model_path)?;
        let weight_heat_buffer =
            skin_view::heat_buffer(&self.device, &parts, vertices.len(), &region_bits);
        let (morph_offsets_buffer, morph_entries_buffer, morph_group) =
            resources::create_morph_resources(
                &self.device,
                &self.queue,
                &self.morph_layout,
                morph_runtime.as_ref(),
                vertices.len(),
                &self.morph_weights_buffer,
                &weight_heat_buffer,
            )?;
        // Commit only after all fallible resource preparation succeeded.
        if let Some(record) = draft {
            if self.model_path != model_path {
                // A new file may have failed automatic binding. Never mix the old model's weights into its backup.
                record.publish(model_path, &[], &[], &[])?;
            } else {
                let names: Vec<_> = self
                    .skeleton
                    .bones
                    .iter()
                    .map(|b| b.name.to_string())
                    .collect();
                let ranges: Vec<_> = self
                    .parts()
                    .iter()
                    .filter(|p| p.is_body)
                    .map(|p| (p.vertex_start, p.vertex_count))
                    .collect();
                record.publish(model_path, &self.body_slots, &names, &ranges)?;
            }
        }
        self.streaming = streaming;
        self._texture_array = texture_array;
        self.light = light;
        self.texture_group = texture_group;

        let vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-preview-vertices"),
            size: (vertices.len() * std::mem::size_of::<Vertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue
            .write_buffer(&vertex_buffer, 0, bytemuck::cast_slice(&vertices));
        self.vertex_buffer = vertex_buffer;

        let index_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character-preview-indices"),
            size: (indices.len() * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX
                | wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue
            .write_buffer(&index_buffer, 0, bytemuck::cast_slice(&indices));
        self.index_buffer = index_buffer;
        self.index_count = indices.len() as u32;
        self.all_indices = indices;

        self._morph_offsets_buffer = morph_offsets_buffer;
        self._morph_entries_buffer = morph_entries_buffer;
        self.morph_group = morph_group;

        self.replace_overlay_sources(&sources);

        // --- CPU-side model state -----------------------------------------
        self.center = center;
        self.radius = radius;
        self.face_snap = face_snap;
        self.landmarks = landmarks;
        self.skeleton = skeleton;
        self.body_mesh = body_mesh;
        self.weights = weights;
        self.rig_bind = RigBind::build(&self.skeleton);
        self.body_slots = crate::service::inspection::body_slots(&parts, &vertices);
        self.region_bits = region_bits;
        self.region_masks = [0; 2];
        self.weight_heat_buffer = weight_heat_buffer;
        self.skin.reload();
        self.parts = parts;
        self.components = components;
        self.classifications = classifications;
        self.part_signature = part_signature;
        self.model_path = model_path.to_path_buf();
        self.sculpt = sculpt;
        self.sculpt_active = false;
        self.blink_marks.clear();
        self.morph_runtime = morph_runtime;
        self.morph_state = MorphState::with_shape_count(
            self.morph_runtime
                .as_ref()
                .map_or(0, |runtime| runtime.names.len()),
        );

        // Every cache describes the old model: drop them so the next frame
        // rewrites joints, overlay rows, annotations and morph weights.
        self.cached_pose = None;
        self.cached_camera = None;
        self.cached_selected_bone = None;
        self.cached_selected_part = None;
        self.cached_hidden_bones = None;
        self.cached_annotation = None;
        self.cached_morph = None;
        self.cached_weight_heat = None;
        self.cached_controller_overlay = None;
        self.hidden_bone_mask = [0; 2];

        let name = model_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(format!("已加载 {name}（{} 骨）", self.skeleton.bones.len()))
    }
}
