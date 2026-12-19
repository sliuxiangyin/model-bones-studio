//! Interactive draw path and overlay instance assembly.

use super::*;

impl GpuRenderer {
    /// Present a swapchain texture after `render_interactive` submitted its
    /// command buffer. wgpu 31 requires this explicit step; dropping the
    /// texture without presenting would discard the frame.
    pub fn present_surface(&self, texture: wgpu::SurfaceTexture) {
        self.queue.present(texture);
    }

    /// Select the non-swizzled FXAA pipeline matching the swapchain format.
    /// Must be called before `render_interactive(..., Some(view))`.
    pub fn prepare_surface_format(&mut self, format: wgpu::TextureFormat) -> Result<()> {
        match format {
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm => {
                self.active_surface_format = Some(format);
                Ok(())
            }
            other => anyhow::bail!("unsupported viewport surface format: {other:?}"),
        }
    }

    /// Inventory of the primitives in the loaded file.
    pub fn parts(&self) -> &[MeshPart] {
        &self.parts
    }

    /// Baked ARKit BlendShape names, in sidecar order. Empty when the model has
    /// no morph sidecar.
    pub fn morph_names(&self) -> &[String] {
        self.morph_runtime.as_ref().map_or(&[], |runtime| runtime.names.as_slice())
    }

    /// Set one shape's weight (0..=1) by name. Unknown names are ignored and
    /// reported by returning `false`.
    pub fn set_morph_weight(&mut self, name: &str, weight: f32) -> bool {
        let Some(runtime) = self.morph_runtime.as_ref() else { return false };
        match runtime.index_of(name) {
            Some(index) => self.morph_state.set(index, weight),
            None => false,
        }
    }

    /// Reset every shape to 0.
    pub fn clear_morph_weights(&mut self) {
        self.morph_state.clear();
    }

    /// Current per-shape weights, aligned with [`Self::morph_names`].
    pub fn morph_weights(&self) -> &[f32] {
        self.morph_state.weights()
    }

    /// Upload the weight palette when it changed since the last frame.
    pub(crate) fn upload_morph_weights(&mut self) {
        if self.cached_morph.as_ref() == Some(&self.morph_state) {
            return;
        }
        let mut uniform = MorphWeightsUniform { weights: [[0.0; 4]; MORPH_WEIGHT_SLOTS / 4] };
        for (index, weight) in self.morph_state.weights().iter().enumerate() {
            uniform.weights[index / 4][index % 4] = *weight;
        }
        self.queue.write_buffer(&self.morph_weights_buffer, 0, bytemuck::bytes_of(&uniform));
        self.cached_morph = Some(self.morph_state.clone());
    }

    /// Named components indexed by id (index 0 is the empty background slot).
    pub fn components(&self) -> &[Component] {
        &self.components
    }

    /// Restrict the draw to the primitives accepted by `keep`.
    ///
    /// The vertex buffer stays whole; only the index buffer is rebuilt, so
    /// switching part sets costs one small upload instead of re-uploading
    /// vertices and textures.
    pub fn set_visible_parts(&mut self, keep: &dyn Fn(&str, usize) -> bool) {
        let mut visible: Vec<u32> = Vec::new();
        for part in &self.parts {
            if keep(part.node.as_str(), part.primitive) {
                visible.extend_from_slice(
                    &self.all_indices[part.index_start..part.index_start + part.index_count],
                );
            }
        }
        self.index_count = visible.len() as u32;
        self.queue.write_buffer(&self.index_buffer, 0, bytemuck::cast_slice(&visible));
    }

    /// Interactive render: GPU mesh pass -> GPU overlays -> FXAA -> output.
    ///
    /// With `surface_view = None` (GPUI/headless path) FXAA writes into the
    /// offscreen `output` texture and the BGRA bytes are read back for GPUI's
    /// RenderImage. With `Some(view)` (stage-C wgpu child window) FXAA writes
    /// straight into the swapchain texture and the colour readback is skipped
    /// entirely — the returned `color` is empty.
    ///
    /// Component picking never leaves the GPU as a full mask: `pick` carries
    /// up to `MAX_PICK_POINTS` framebuffer pixels, a compute pass samples
    /// `part_texture` at those pixels in the same command buffer as the mesh
    /// pass, and only the 16-byte result is mapped back.
    ///
    /// NOTE (stage C): the readback FXAA swizzles to `.bgr`, but swapchain
    /// frames use `fs_fxaa_surface` (plain RGB) with a pipeline targeted at
    /// the surface format. Call `prepare_surface_format` before rendering
    /// into a swapchain view.
    /// Render with the original lighting preset. Kept for headless tests and
    /// snapshots so they stay byte-identical; the GUI uses the `_with_shading`
    /// variant below.
    pub fn render_interactive(
        &mut self,
        camera: CameraState,
        pose: &PoseState,
        selected_bone: Option<usize>,
        selected_part: Option<u32>,
        pick: Option<&[(u32, u32)]>,
        surface_view: Option<&wgpu::TextureView>,
    ) -> Result<InteractiveFrame> {
        self.render_interactive_with_shading(
            camera,
            ShadingMode::Standard,
            pose,
            selected_bone,
            selected_part,
            pick,
            surface_view,
        )
    }

    /// Render one interactive frame using the given lighting preset.
    pub fn render_interactive_with_shading(
        &mut self,
        camera: CameraState,
        shading: ShadingMode,
        pose: &PoseState,
        selected_bone: Option<usize>,
        selected_part: Option<u32>,
        pick: Option<&[(u32, u32)]>,
        surface_view: Option<&wgpu::TextureView>,
    ) -> Result<InteractiveFrame> {
        let started = Instant::now();
        // P1: nothing below is recomputed or re-uploaded unless the pose,
        // camera or selection actually changed since the previous frame.
        let pose_changed = self.cached_pose.as_ref() != Some(pose)
            || self.cached_morph.as_ref() != Some(&self.morph_state);
        let camera_changed = self.cached_camera != Some(camera);
        let shading_changed = self.cached_shading != Some(shading);
        let selection_changed = self.cached_selected_bone != Some(selected_bone);
        let view_projection = compute_view_projection_aspect(camera, self.center, self.radius, self.aspect);
        // Pose-mode controller overlay: CPU-built instances, only rebuilt when
        // pose/camera/aspect/overlay state changed.
        self.sync_controller_overlay(pose, camera, view_projection);
        self.sync_annotation_overlay(camera, view_projection);
        if camera_changed || shading_changed {
            let uniform = CameraUniform {
                view_projection: view_projection.to_cols_array_2d(),
                shading_mode: [shading.as_u32() as f32, 0.0, 0.0, 0.0],
            };
            self.queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&uniform));
            self.cached_shading = Some(shading);
        }

        if pose_changed {
            let joints = model_core::pose::facial_joints(&self.rig_bind, pose, self.morph_names(), self.morph_weights());
            let mut joints_uniform = JointsUniform { matrices: [[[0.0; 4]; 4]; JOINT_COUNT] };
            for (index, matrix) in joints.iter().take(JOINT_COUNT).enumerate() {
                joints_uniform.matrices[index] = matrix.to_cols_array_2d();
            }
            self.queue.write_buffer(&self.joints_buffer, 0, bytemuck::bytes_of(&joints_uniform));
        }
        self.upload_morph_weights();

        if self.cached_selected_part != Some(selected_part) {
            let outline = OutlineParams {
                data: [selected_part.unwrap_or(0) as f32, 1.0 / self.width as f32, 1.0 / self.height as f32, 0.0],
            };
            self.queue.write_buffer(&self.outline_buffer, 0, bytemuck::bytes_of(&outline));
        }

        // P2: the GPU projection pass (dispatched below) reads the same joint
        // and camera uniforms. Only the selected bone index changes here;
        // endpoints, colours and radii were baked at construction time.
        // `set_hidden_bones` clears `cached_selected_bone`, so a visibility
        // change surfaces as a selection change and re-uploads the compute
        // params (now carrying the new hide mask).
        let overlay_changed = pose_changed || camera_changed || selection_changed;
        if selection_changed {
            let params = OverlayComputeParams {
                selected: selected_bone.map_or(u32::MAX, |index| index as u32),
                count: self.overlay_instance_count,
                pad: self.hidden_bone_mask,
                viewport: [self.width as f32, self.height as f32, self.width as f32 / WIDTH as f32, 0.0],
            };
            self.queue.write_buffer(&self.overlay_compute_params_buffer, 0, bytemuck::bytes_of(&params));

            // Weight heat: enabled only for a selected *deform* bone. Control
            // bones (root/eye/lid) are never in a weight palette; leaving heat
            // off for them keeps non-skinned meshes (all pointing at root) from
            // lighting up as a false full-body gradient.
            let heat: (u32, u32) = selected_bone
                .filter(|&index| self.skeleton.bones.get(index).is_some_and(|bone| bone.deform))
                .map(|index| (index as u32, 1))
                .unwrap_or((u32::MAX, 0));
            if self.cached_weight_heat != Some(heat) {
                let uniform = WeightHeatUniform { selected: heat.0, enabled: heat.1 };
                self.queue.write_buffer(&self.weight_heat_buffer, 0, bytemuck::bytes_of(&uniform));
                self.cached_weight_heat = Some(heat);
            }
        }

        // Pick parameters go in before the encoder is built so the compute
        // pass and the mesh pass that fills `part_texture` share one submit.
        let pick_count = pick.map_or(0, |points| points.len().min(MAX_PICK_POINTS));
        if let Some(points) = pick {
            let mut params = PickParams { points: [[0; 4]; MAX_PICK_POINTS] };
            for (slot, (x, y)) in points.iter().take(MAX_PICK_POINTS).enumerate() {
                params.points[slot] = [*x, *y, 1, 0];
            }
            self.queue.write_buffer(&self.pick_params_buffer, 0, bytemuck::bytes_of(&params));
            // Clear first so a point the shader rejects can never read back a
            // stale id from a previous request.
            self.queue.write_buffer(&self.pick_result_buffer, 0, &[0u8; PICK_RESULT_BYTES as usize]);
        }

        let scene_view = self.scene.create_view(&wgpu::TextureViewDescriptor::default());
        let scene_msaa_view = self.scene_msaa.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_msaa_view = self.depth_msaa.create_view(&wgpu::TextureViewDescriptor::default());
        let output_view = self.output.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_view = self.depth.create_view(&wgpu::TextureViewDescriptor::default());
        let part_view = self.part_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("character-interactive-encoder") });
        // P3: real 4x MSAA for the visible colour. The pass renders into the
        // multisampled attachment and resolves straight into `scene`, which
        // the overlay/outline/FXAA passes continue to read unchanged.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("character-interactive-mesh-msaa4"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &scene_msaa_view,
                    depth_slice: None,
                    resolve_target: Some(&scene_view),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.075, g: 0.085, b: 0.105, a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_msaa_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline_msaa);
            pass.set_bind_group(0, &self.camera_group, &[]);
            pass.set_bind_group(1, &self.joints_group, &[]);
            pass.set_bind_group(2, &self.texture_group, &[]);
            pass.set_bind_group(3, &self.morph_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
        }
        // Integer component ids are written in a separate single-sample pass.
        // Its depth doubles as the overlay occlusion reference, which must be
        // single-sampled for `textureLoad` in `fs_overlay`.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("character-interactive-part-mask"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &part_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline_part);
            pass.set_bind_group(0, &self.camera_group, &[]);
            pass.set_bind_group(1, &self.joints_group, &[]);
            pass.set_bind_group(2, &self.texture_group, &[]);
            pass.set_bind_group(3, &self.morph_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
        }
        // P2: project every baked overlay endpoint on the GPU. The write to
        // `overlay_buffer` is ordered before the overlay pass by the encoder.
        if overlay_changed {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("character-interactive-overlay-projection"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.overlay_compute_pipeline);
            pass.set_bind_group(0, &self.camera_group, &[]);
            pass.set_bind_group(1, &self.joints_group, &[]);
            pass.set_bind_group(2, &self.overlay_compute_group, &[]);
            pass.set_bind_group(3, &self.overlay_compute_params_group, &[]);
            let groups = (self.overlay_instance_count.div_ceil(64)) as u32;
            pass.dispatch_workgroups(groups, 1, 1);
        }
        // Point pick: reads the mask this very frame just wrote, so the answer
        // always belongs to the camera/pose the UI asked about.
        if pick.is_some() {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("character-interactive-pick"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pick_pipeline);
            pass.set_bind_group(0, &self.pick_group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
            drop(pass);
            encoder.copy_buffer_to_buffer(&self.pick_result_buffer, 0, &self.pick_readback, 0, PICK_RESULT_BYTES);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("character-interactive-overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &scene_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.overlay_pipeline);
            pass.set_bind_group(2, &self.overlay_params_group, &[]);
            pass.set_bind_group(3, &self.overlay_depth_group, &[]);
            if !self.sculpt_active {
                if !self.annotation_overlay.visible {
                    pass.set_vertex_buffer(0, self.overlay_buffer.slice(..));
                    pass.draw(0..6, 0..self.overlay_instance_count);
                }
                // Pose-mode controllers sit above the skeleton overlay.
                if self.controller_count > 0 {
                    pass.set_vertex_buffer(0, self.controller_buffer.slice(..));
                    pass.draw(0..6, 0..self.controller_count);
                }
                // Editable body/face annotations sit on top of the skeleton overlay.
                if self.annotation_count > 0 {
                    pass.set_vertex_buffer(0, self.annotation_buffer.slice(..));
                    pass.draw(0..6, 0..self.annotation_count);
                }
            }
            // Sculpt blink marks reuse the old gizmo instance buffer: same
            // overlay shader/pipeline, drawn last so they sit above the bone
            // overlay. The view-axis gizmo itself is drawn by GPUI now.
            if self.sculpt_active && !self.blink_marks.is_empty() {
                // Viewport data: red paired points, teal target seam, gold selection.
                let project=|p|view_projection.project_point3(p).truncate().to_array();
                let marks:Vec<_>=self.blink_marks.iter().take(256).map(|&(a,b,k)|{
                    let color=match k {0=>[1.,1.,1.,0.65],1=>[0.,0.85,0.8,1.],2=>[1.,0.16,0.18,1.],3=>[1.,0.8,0.1,1.],_=>[1.;4]};
                    OverlayInstance{p0:project(a),p1:project(b),color,occluded_color:color,meta:[-1.,[1.5,3.,7.,11.,4.][k],if k>=2{1.}else{0.},0.]}
                }).collect();
                self.queue.write_buffer(&self.gizmo_buffer,0,bytemuck::cast_slice(&marks));
                pass.set_vertex_buffer(0,self.gizmo_buffer.slice(..));
                pass.draw(0..6,0..marks.len() as u32);
            }
        }
        if selected_part.is_some_and(|id| id != 0) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("character-interactive-outline"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &scene_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.outline_pipeline);
            pass.set_bind_group(1, &self.outline_group, &[]);
            pass.draw(0..3, 0..1);
        }
        let fxaa_pipeline = if surface_view.is_some() {
            match self.active_surface_format {
                Some(wgpu::TextureFormat::Rgba8Unorm) => &self.surface_fxaa_rgba_pipeline,
                Some(wgpu::TextureFormat::Bgra8Unorm) => &self.surface_fxaa_bgra_pipeline,
                _ => anyhow::bail!("surface FXAA pipeline was not prepared for this swapchain format"),
            }
        } else {
            &self.fxaa_pipeline
        };
        {
            let fxaa_target = surface_view.unwrap_or(&output_view);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("character-interactive-fxaa"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: fxaa_target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(fxaa_pipeline);
            pass.set_bind_group(0, &self.fxaa_group, &[]);
            pass.draw(0..3, 0..1);
        }
        // Surface present skips the colour readback entirely — the FXAA pass
        // already wrote into the swapchain texture. Only the offscreen path
        // copies `output` back for GPUI's RenderImage.
        let wants_color = surface_view.is_none();
        if wants_color {
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo { texture: &self.output, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyBufferInfo { buffer: &self.readback, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.row_bytes), rows_per_image: Some(self.height) } },
                wgpu::Extent3d { width: self.width, height: self.height, depth_or_array_layers: 1 },
            );
        }
        self.queue.submit([encoder.finish()]);

        // Start every map before waiting: a pick frame must not pay a second
        // blocking poll for the point-pick buffer.
        let color_map = if wants_color {
            let slice = self.readback.slice(..);
            let (tx, rx) = mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |result| { let _ = tx.send(result); });
            Some((slice, rx))
        } else {
            None
        };
        let pick_map = if pick.is_some() {
            let pick_slice = self.pick_readback.slice(..);
            let (pick_tx, pick_rx) = mpsc::channel();
            pick_slice.map_async(wgpu::MapMode::Read, move |result| { let _ = pick_tx.send(result); });
            Some((pick_slice, pick_rx))
        } else {
            None
        };
        if wants_color || pick_map.is_some() {
            self.device.poll(wgpu::PollType::wait_indefinitely()).context("GPU polling failed during readback")?;
        }

        let mut color = Vec::new();
        if let Some((slice, rx)) = color_map {
            rx.recv().context("colour readback callback was not delivered")?.context("colour readback mapping failed")?;
            let mapped = slice.get_mapped_range().context("failed to access mapped colour buffer")?;
            color = mapped.to_vec();
            drop(mapped);
            self.readback.unmap();
        }

        let mut pick_ids = None;
        if let Some((pick_slice, pick_rx)) = pick_map {
            pick_rx.recv().context("pick readback callback was not delivered")?.context("pick readback mapping failed")?;
            let mapped_pick = pick_slice.get_mapped_range().context("failed to access mapped pick buffer")?;
            pick_ids = Some(
                mapped_pick
                    .chunks_exact(4)
                    .take(pick_count)
                    .map(|bytes| u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
                    .collect(),
            );
            drop(mapped_pick);
            self.pick_readback.unmap();
        }

        self.cached_pose = Some(pose.clone());
        self.cached_camera = Some(camera);
        self.cached_selected_bone = Some(selected_bone);
        self.cached_selected_part = Some(selected_part);
        Ok(InteractiveFrame { color, pick_ids, elapsed_ms: started.elapsed().as_secs_f32() * 1000.0 })
    }

}
