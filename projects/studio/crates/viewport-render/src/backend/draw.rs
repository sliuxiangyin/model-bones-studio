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
    /// Rest-space points from the same loaded snapshot as the offscreen draw.
    pub fn region_points(
        &self,
        region: crate::loader::BodyRegion,
    ) -> impl Iterator<Item = glam::Vec3> + '_ {
        let bit = region.bit();
        self.body_mesh
            .positions
            .iter()
            .zip(&self.region_bits)
            .filter_map(move |(&point, &label)| (label == bit).then_some(point))
    }

    pub fn rest_landmark(&self, id: &str) -> Option<glam::Vec3> {
        self.landmarks
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.position)
    }

    pub fn parts(&self) -> &[MeshPart] {
        &self.parts
    }

    /// Baked ARKit BlendShape names, in sidecar order. Empty when the model has
    /// no morph sidecar.
    pub fn morph_names(&self) -> &[String] {
        self.morph_runtime.as_ref().map_or(&[], |runtime| {
            let names = runtime.names.as_slice();
            if names.last().map(String::as_str) == Some(model_core::face::morph::jaw_preview::SLOT)
            {
                &names[..model_core::face::morph::jaw_preview::visible(names)]
            } else {
                names
            }
        })
    }

    /// Exercise the same jaw routing as interactive drags for isolated skin snapshots.
    pub fn set_auto_jaw_snapshot(&mut self, amount: f32, slider: bool) -> bool {
        use model_core::face::morph::jaw_preview;
        let Some(pivot) = self
            .sculpt
            .as_ref()
            .and_then(|s| s.lock().ok()?.jaw_preview.as_ref()?.2.clone())
        else {
            return false;
        };
        if std::env::var("MODEL_BONES_JAW_NATIVE").as_deref() == Ok("1") {
            if !pivot.set_native(true) {
                return false;
            }
            self.sync_sculpt();
        }
        if let Ok(value) = std::env::var("MODEL_BONES_JAW_RANGE") {
            let Ok(level) = value.parse::<usize>() else {
                return false;
            };
            if !pivot.set_range(level) {
                return false;
            }
            self.sync_sculpt();
        }
        let Some(rt) = self.morph_runtime.as_ref() else {
            return false;
        };
        if pivot.automatic.is_none()
            || pivot.automatic != Some(pivot.selected())
            || jaw_preview::visible(&rt.names) + 12 != rt.names.len()
        {
            return false;
        }
        let mut weights = vec![0.; jaw_preview::visible(&rt.names)];
        let control = if slider {
            let Some(i) = rt.index_of("jawOpen") else {
                return false;
            };
            weights[i] = amount;
            0.
        } else {
            amount
        };
        let mut angles = [-20. * control, 0., 0.];
        let mut translation = glam::Vec3::new(0., -0.05, -0.01) * control;
        if jaw_preview::route(&mut angles, &mut translation, &rt.names, &mut weights) {
            pivot.apply(&rt.names, &mut weights);
        } else if amount != 0. {
            return false;
        }
        self.clear_morph_weights();
        weights
            .into_iter()
            .enumerate()
            .all(|(i, w)| self.morph_state.set(i, w))
    }

    /// Set one shape's weight (0..=1) by name. Unknown names are ignored and
    /// reported by returning `false`.
    pub fn set_morph_weight(&mut self, name: &str, weight: f32) -> bool {
        let Some(runtime) = self.morph_runtime.as_ref() else {
            return false;
        };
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
        let mut uniform = MorphWeightsUniform {
            weights: [[0.0; 4]; MORPH_WEIGHT_SLOTS / 4],
        };
        for (index, weight) in self.morph_state.weights().iter().enumerate() {
            uniform.weights[index / 4][index % 4] = *weight;
        }
        self.queue
            .write_buffer(&self.morph_weights_buffer, 0, bytemuck::bytes_of(&uniform));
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
        self.queue
            .write_buffer(&self.index_buffer, 0, bytemuck::cast_slice(&visible));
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
        let shading = if self.loading_textures() {
            ShadingMode::Solid
        } else {
            shading
        };
        // P1: nothing below is recomputed or re-uploaded unless the pose,
        // camera or selection actually changed since the previous frame.
        let pose_changed = self.cached_pose.as_ref() != Some(pose)
            || self.cached_morph.as_ref() != Some(&self.morph_state);
        let camera_changed = self.cached_camera != Some(camera);
        let shading_changed = self.cached_shading != Some(shading);
        let selection_changed = self.cached_selected_bone != Some(selected_bone);
        let view = compute_view(camera, self.center, self.radius);
        let view_projection =
            compute_view_projection_aspect(camera, self.center, self.radius, self.aspect);
        // Pose-mode controller overlay: CPU-built instances, only rebuilt when
        // pose/camera/aspect/overlay state changed.
        self.sync_controller_overlay(pose, camera, view_projection);
        self.sync_annotation_overlay(camera, view_projection);
        self.sync_expression_mesh()?;
        if camera_changed || shading_changed {
            let uniform = CameraUniform {
                view_projection: view_projection.to_cols_array_2d(),
                shading_mode: [
                    shading.as_u32() as f32,
                    if camera.orthographic {
                        9.99 * self.radius / (camera.distance(self.radius) * 0.8284271)
                    } else {
                        0.0
                    },
                    if std::env::var_os("MBS_LEGACY_UNBAKE").as_deref()
                        == Some(std::ffi::OsStr::new("1"))
                    {
                        1.0
                    } else {
                        0.0
                    },
                    0.0,
                ],
                view: view.to_cols_array_2d(),
            };
            self.queue
                .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&uniform));
            self.cached_shading = Some(shading);
        }

        if pose_changed {
            // FaceIt eye motion is already baked into the morph deltas.
            let joints = model_core::pose::compute_joint_matrices(&self.rig_bind, pose);
            let joints_uniform = JointsUniform::for_pose(&self.rig_bind, &joints);
            self.queue
                .write_buffer(&self.joints_buffer, 0, bytemuck::bytes_of(&joints_uniform));
        }
        self.upload_morph_weights();

        if self.cached_selected_part != Some(selected_part) {
            let outline = OutlineParams {
                data: [
                    selected_part.unwrap_or(0) as f32,
                    1.0 / self.width as f32,
                    1.0 / self.height as f32,
                    0.0,
                ],
            };
            self.queue
                .write_buffer(&self.outline_buffer, 0, bytemuck::bytes_of(&outline));
        }

        // The octahedral bone pass reads the same joint and camera uniforms.
        // Only the selected bone index and hidden-bone mask live in its params
        // buffer; apices, ring corners and colours were baked at build time.
        // `set_hidden_bones` clears `cached_selected_bone`, so a visibility
        // change surfaces as a selection change and re-uploads these params.
        if selection_changed {
            let params = BoneOverlayParams {
                selected: selected_bone.map_or(u32::MAX, |index| index as u32),
                hide_lo: self.hidden_bone_mask[0],
                hide_hi: self.hidden_bone_mask[1],
                pad: 0,
            };
            self.queue.write_buffer(
                &self.bone_overlay_params_buffer,
                0,
                bytemuck::bytes_of(&params),
            );
        }
        self.upload_skin_view(selected_bone, self.skin.mode);

        // Pick parameters go in before the encoder is built so the compute
        // pass and the mesh pass that fills `part_texture` share one submit.
        let pick_count = pick.map_or(0, |points| points.len().min(MAX_PICK_POINTS));
        if let Some(points) = pick {
            let mut params = PickParams {
                points: [[0; 4]; MAX_PICK_POINTS],
            };
            for (slot, (x, y)) in points.iter().take(MAX_PICK_POINTS).enumerate() {
                params.points[slot] = [*x, *y, 1, 0];
            }
            self.queue
                .write_buffer(&self.pick_params_buffer, 0, bytemuck::bytes_of(&params));
            // Clear first so a point the shader rejects can never read back a
            // stale id from a previous request.
            self.queue.write_buffer(
                &self.pick_result_buffer,
                0,
                &[0u8; PICK_RESULT_BYTES as usize],
            );
        }

        let scene_view = self
            .scene
            .create_view(&wgpu::TextureViewDescriptor::default());
        let scene_msaa_view = self
            .scene_msaa
            .create_view(&wgpu::TextureViewDescriptor::default());
        let depth_msaa_view = self
            .depth_msaa
            .create_view(&wgpu::TextureViewDescriptor::default());
        let output_view = self
            .output
            .create_view(&wgpu::TextureViewDescriptor::default());
        let depth_view = self
            .depth
            .create_view(&wgpu::TextureViewDescriptor::default());
        let part_view = self
            .part_texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("character-interactive-encoder"),
            });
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
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.075,
                            g: 0.085,
                            b: 0.105,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_msaa_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.draw_skin_view(&mut pass)?;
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
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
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
            pass.set_bind_group(3, self.interactive_morph_group(), &[]);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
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
            encoder.copy_buffer_to_buffer(
                &self.pick_result_buffer,
                0,
                &self.pick_readback,
                0,
                PICK_RESULT_BYTES,
            );
        }
        // Octahedral bones: one instanced draw, flat-shaded and depth-dimmed
        // against the same single-sample part-mask depth the 2D overlay samples.
        // Drawn before the 2D overlay so controllers/annotations stay on top,
        // and skipped whenever the skeleton overlay itself is suppressed.
        if self.partition_lines.is_none()
            && !self.sculpt_active
            && !self.annotation_overlay.visible
            && self.bone_octa_count > 0
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("character-interactive-bone-octa"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &scene_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.bone_octa_pipeline);
            pass.set_bind_group(0, &self.camera_group, &[]);
            pass.set_bind_group(1, &self.joints_group, &[]);
            pass.set_bind_group(2, &self.bone_overlay_params_group, &[]);
            pass.set_bind_group(3, &self.overlay_depth_group, &[]);
            pass.set_vertex_buffer(0, self.bone_octa_buffer.slice(..));
            pass.draw(0..24, 0..self.bone_octa_count);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("character-interactive-overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &scene_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.overlay_pipeline);
            pass.set_bind_group(2, &self.overlay_params_group, &[]);
            pass.set_bind_group(3, &self.overlay_depth_group, &[]);
            if let Some(lines) = &self.partition_lines {
                if !lines.is_empty() {
                    pass.set_vertex_buffer(0, self.gizmo_buffer.slice(..));
                    pass.draw(0..6, 0..lines.len() as u32);
                }
            } else if !self.sculpt_active {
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
                // 权重涂抹的笔刷圆圈叠在最上层。它复用 gizmo_buffer：雕刻标记只在
                // sculpt_active 分支绘制，两条通路互斥，不会互相覆盖。
                let brush_count = self.sync_brush_ring();
                if brush_count > 0 {
                    pass.set_vertex_buffer(0, self.gizmo_buffer.slice(..));
                    pass.draw(0..6, 0..brush_count);
                }
            }
            // Sculpt blink marks reuse the old gizmo instance buffer: same
            // overlay shader/pipeline, drawn last so they sit above the bone
            // overlay. The view-axis gizmo itself is drawn by GPUI now.
            if self.sculpt_active && !self.blink_marks.is_empty() {
                // Viewport data: red paired points, teal target seam, gold selection.
                let project = |p| view_projection.project_point3(p).truncate().to_array();
                let marks: Vec<_> = self
                    .blink_marks
                    .iter()
                    .take(256)
                    .map(|&(a, b, k)| {
                        let color = match k {
                            0 => [1., 1., 1., 0.65],
                            1 => [0., 0.85, 0.8, 1.],
                            2 => [1., 0.16, 0.18, 1.],
                            3 => [1., 0.8, 0.1, 1.],
                            _ => [1.; 4],
                        };
                        OverlayInstance {
                            p0: project(a),
                            p1: project(b),
                            color,
                            occluded_color: color,
                            meta: [
                                -1.,
                                [1.5, 3., 7., 11., 4.][k],
                                if k >= 2 { 1. } else { 0. },
                                0.,
                            ],
                        }
                    })
                    .collect();
                self.queue
                    .write_buffer(&self.gizmo_buffer, 0, bytemuck::cast_slice(&marks));
                pass.set_vertex_buffer(0, self.gizmo_buffer.slice(..));
                pass.draw(0..6, 0..marks.len() as u32);
            }
        }
        if selected_part.is_some_and(|id| id != 0) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("character-interactive-outline"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &scene_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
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
                _ => anyhow::bail!(
                    "surface FXAA pipeline was not prepared for this swapchain format"
                ),
            }
        } else {
            &self.fxaa_pipeline
        };
        let fxaa_target = surface_view.unwrap_or(&output_view);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("character-interactive-fxaa"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: fxaa_target,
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
            pass.set_pipeline(fxaa_pipeline);
            pass.set_bind_group(0, &self.fxaa_group, &[]);
            pass.draw(0..3, 0..1);
        }
        // Post-FXAA 2D overlay: text and translucent panel are drawn after
        // FXAA so they are not blurred or haloed by post-processing.
        if let Some(text) = self.overlay_text.clone() {
            let format = if surface_view.is_some() {
                self.active_surface_format.context(
                    "text overlay requires prepare_surface_format before rendering into a surface",
                )?
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            };
            // The offscreen readback stores BGRA bytes in an Rgba8Unorm texture,
            // so text and panel colours swap R/B there.
            self.draw_text_overlay(
                &mut encoder,
                fxaa_target,
                format,
                surface_view.is_none(),
                &text,
            )?;
        }
        // Post-FXAA 2D view gizmo: transparent pass over the scene, no box
        // fill; only the disc, axes, dots and labels write pixels.
        if self.view_gizmo.visible {
            let format = if surface_view.is_some() {
                self.active_surface_format.context(
                    "gizmo overlay requires prepare_surface_format before rendering into a surface",
                )?
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            };
            self.draw_gizmo_overlay(
                &mut encoder,
                fxaa_target,
                format,
                surface_view.is_none(),
                camera,
            )?;
        }
        // Surface present skips the colour readback entirely — the FXAA pass
        // already wrote into the swapchain texture. Only the offscreen path
        // copies `output` back for GPUI's RenderImage.
        let wants_color = surface_view.is_none();
        if wants_color {
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.output,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &self.readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(self.row_bytes),
                        rows_per_image: Some(self.height),
                    },
                },
                wgpu::Extent3d {
                    width: self.width,
                    height: self.height,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.queue.submit([encoder.finish()]);

        // Start every map before waiting: a pick frame must not pay a second
        // blocking poll for the point-pick buffer.
        let color_map = if wants_color {
            let slice = self.readback.slice(..);
            let (tx, rx) = mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
            Some((slice, rx))
        } else {
            None
        };
        let pick_map = if pick.is_some() {
            let pick_slice = self.pick_readback.slice(..);
            let (pick_tx, pick_rx) = mpsc::channel();
            pick_slice.map_async(wgpu::MapMode::Read, move |result| {
                let _ = pick_tx.send(result);
            });
            Some((pick_slice, pick_rx))
        } else {
            None
        };
        if wants_color || pick_map.is_some() {
            self.device
                .poll(wgpu::PollType::wait_indefinitely())
                .context("GPU polling failed during readback")?;
        }

        let mut color = Vec::new();
        if let Some((slice, rx)) = color_map {
            rx.recv()
                .context("colour readback callback was not delivered")?
                .context("colour readback mapping failed")?;
            let mapped = slice
                .get_mapped_range()
                .context("failed to access mapped colour buffer")?;
            color = mapped.to_vec();
            drop(mapped);
            self.readback.unmap();
        }

        let mut pick_ids = None;
        if let Some((pick_slice, pick_rx)) = pick_map {
            pick_rx
                .recv()
                .context("pick readback callback was not delivered")?
                .context("pick readback mapping failed")?;
            let mapped_pick = pick_slice
                .get_mapped_range()
                .context("failed to access mapped pick buffer")?;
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
        Ok(InteractiveFrame {
            color,
            pick_ids,
            elapsed_ms: started.elapsed().as_secs_f32() * 1000.0,
        })
    }

    fn draw_text_overlay(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        swizzle_rb: bool,
        text: &str,
    ) -> Result<()> {
        let (width, height) = (self.width, self.height);
        if self
            .text_layer
            .as_ref()
            .is_none_or(|layer| layer.format() != format)
        {
            self.text_layer = Some(text::OverlayTextLayer::new(
                &self.device,
                format,
                width,
                height,
            )?);
        }
        let layer = self.text_layer.as_mut().expect("text layer created above");
        layer.queue(&self.device, &self.queue, text, swizzle_rb, width, height)?;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("character-post-fxaa-text-overlay"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        layer.draw(&mut pass);
        Ok(())
    }

    fn draw_gizmo_overlay(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        offscreen: bool,
        camera: CameraState,
    ) -> Result<()> {
        // The offscreen readback keeps the square reference space so the UI
        // can stretch the picture to the panel; the native surface path uses
        // the real swapchain pixels so labels stay crisp at every DPI.
        let (view_width, view_height) = if offscreen {
            (
                crate::config::WIDTH as f32 * self.aspect,
                crate::config::HEIGHT as f32,
            )
        } else {
            (
                self.surface_pixel_size.0 as f32,
                self.surface_pixel_size.1 as f32,
            )
        };
        if self
            .gizmo_layer
            .as_ref()
            .is_none_or(|layer| layer.format() != format)
        {
            self.gizmo_layer = Some(gizmo_overlay::GizmoOverlayLayer::new(
                &self.device,
                format,
                view_width,
                view_height,
            )?);
        }
        let state = self.view_gizmo;
        let layer = self
            .gizmo_layer
            .as_mut()
            .expect("gizmo layer created above");
        layer.queue(
            &self.device,
            &self.queue,
            camera.yaw,
            camera.pitch,
            state,
            view_width,
            view_height,
            offscreen,
        )?;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("character-post-fxaa-gizmo-overlay"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        layer.draw(&mut pass);
        Ok(())
    }
}
