//! Offscreen raw frame path used by headless snapshots.

use super::*;

impl GpuRenderer {
    /// Render one frame without any CPU overlay.
    ///
    /// `framing` overrides the camera target and radius so a caller can frame
    /// something other than the whole character; the face snapshot frames the
    /// head. The returned depth buffer belongs to the same projection, so a
    /// screen pixel can be turned back into a 3D point.
    pub fn render_raw(
        &mut self,
        camera: CameraState,
        pose: &PoseState,
        framing: Option<(Vec3, f32)>,
    ) -> Result<RawFrame> {
        let (center, radius) = framing.unwrap_or((self.center, self.radius));
        let view = compute_view(camera, center, radius);
        let view_projection = compute_view_projection_aspect(
            camera,
            center,
            radius,
            self.width as f32 / self.height as f32,
        );
        // Headless snapshots always render in the standard preset so artifacts
        // stay byte-identical regardless of the GUI's persisted light choice.
        let uniform = CameraUniform {
            view_projection: view_projection.to_cols_array_2d(),
            shading_mode: [ShadingMode::Standard.as_u32() as f32, 0.0, 0.0, 0.0],
            view: view.to_cols_array_2d(),
        };
        self.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&uniform));

        // Evaluate the 26 joint matrices for the current pose and upload the
        // palette; at rest this is exactly identity for every bone.
        let joints = model_core::pose::compute_joint_matrices(&self.rig_bind, pose);
        self.cached_pose = None;
        let joints_uniform = JointsUniform::for_pose(&self.rig_bind, &joints);
        self.queue
            .write_buffer(&self.joints_buffer, 0, bytemuck::bytes_of(&joints_uniform));
        self.upload_morph_weights();
        // This path owns the camera/joint buffers for this frame; drop the
        // interactive caches so the next `render_interactive` re-uploads
        // instead of trusting a snapshot that no longer matches the buffers.
        self.cached_pose = None;
        self.cached_camera = None;
        self.cached_selected_bone = None;
        self.cached_selected_part = None;
        self.cached_morph = None;
        self.upload_skin_view(None, 4);

        let color_view = self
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
                label: Some("character-frame-encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("character-mesh-pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &color_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.075,
                                g: 0.085,
                                b: 0.105,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    // Clear to component id 0 (background); uint targets ignore alpha.
                    Some(wgpu::RenderPassColorAttachment {
                        view: &part_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.0,
                                g: 0.0,
                                b: 0.0,
                                a: 0.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                ],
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
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.camera_group, &[]);
            pass.set_bind_group(1, &self.joints_group, &[]);
            pass.set_bind_group(2, &self.texture_group, &[]);
            pass.set_bind_group(3, &self.morph_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
        }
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
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.depth,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::DepthOnly,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.depth_readback,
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
        self.queue.submit([encoder.finish()]);

        // Map colour and depth together, then wait once for the submission.
        let slice = self.readback.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        let depth_slice = self.depth_readback.slice(..);
        let (depth_tx, depth_rx) = mpsc::channel();
        depth_slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = depth_tx.send(result);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .context("GPU polling failed during model readback")?;
        rx.recv()
            .context("GPU readback callback was not delivered")?
            .context("GPU readback mapping failed")?;
        let mapped = slice
            .get_mapped_range()
            .context("failed to access mapped GPU buffer")?;
        let rgba = mapped.to_vec();
        drop(mapped);
        self.readback.unmap();
        depth_rx
            .recv()
            .context("depth readback callback was not delivered")?
            .context("depth readback mapping failed")?;
        let mapped_depth = depth_slice
            .get_mapped_range()
            .context("failed to access mapped depth buffer")?;
        let depth_values = mapped_depth
            .chunks_exact(4)
            .map(|bytes| f32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            .collect::<Vec<_>>();
        drop(mapped_depth);
        self.depth_readback.unmap();
        Ok(RawFrame {
            color: rgba,
            depth: depth_values,
            view_projection,
        })
    }
}
