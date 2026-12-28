use super::*;

impl StudioPrototype {
    /// Ask the render thread for the component under a window-space point.
    ///
    /// The component-id mask stays on the GPU: only the pixel under the
    /// cursor is sampled, and the answer arrives with the next frame. A point
    /// outside the viewport image resolves immediately, so empty space never
    /// selects anything.
    pub(crate) fn request_pick(&mut self, position: Point<Pixels>) {
        let Some((x, y)) = self.image_pixel(position) else {
            self.pending_pick = None;
            self.set_selected_part(None);
            return;
        };
        let Ok(mut request) = self.pick_request.lock() else {
            return;
        };
        let sequence = request.ask((x as u32, y as u32));
        drop(request);
        self.pending_pick = Some(PendingPick {
            sequence,
            inspect: false,
        });
    }

    /// Apply a pick answer, if it belongs to the request still outstanding.
    ///
    /// The id comes from the same frame the request was rendered with, so a
    /// click always selects what was on screen when it landed. Answers to
    /// superseded requests are dropped rather than applied late.
    pub(crate) fn resolve_pick(&mut self, answer: crate::render::PickAnswer) {
        let Some(pending) = self
            .pending_pick
            .take_if(|pending| pending.sequence == answer.sequence)
        else {
            return;
        };
        if pending.inspect {
            self.vertex_query = Some(answer.sequence);
            return;
        }
        let picked = answer.part_ids.first().copied().filter(|id| *id != 0);
        self.set_selected_part(picked);
    }

    /// Map a window-space click onto the square framebuffer's pixels.
    ///
    /// The panel stretches the framebuffer independently in x/y, so each axis
    /// needs its own scale instead of the old uniform `contain` scale.
    pub(crate) fn image_pixel(&self, click: Point<Pixels>) -> Option<(f32, f32)> {
        let (x0, y0, panel_w, panel_h) = self.image_rect?;
        let x = (click.x.as_f32() - x0) / panel_w.max(1.0) * WIDTH as f32;
        let y = (click.y.as_f32() - y0) / panel_h.max(1.0) * HEIGHT as f32;
        if x < 0.0 || y < 0.0 || x >= WIDTH as f32 || y >= HEIGHT as f32 {
            return None;
        }
        Some((x, y))
    }

    /// Pick the posed bone nearest to the click in screen space.
    pub(crate) fn pick_bone(&self, click: Point<Pixels>) -> Option<usize> {
        let (x0, y0, panel_w, panel_h) = self.image_rect?;
        // Reject clicks outside the panel first, then compare in panel pixels
        // so the hit radius stays circular after the x/y stretch.
        let _ = self.image_pixel(click)?;
        let click_x = click.x.as_f32();
        let click_y = click.y.as_f32();
        let pick_radius = BONE_PICK_RADIUS_PX;
        let rig = self.shared_rig.get()?;
        let camera = *self.camera.lock().ok()?;
        let pose = self.pose.lock().ok()?.clone();
        let joints = compute_joint_matrices(&rig.bind, &pose);
        let aspect = self
            .viewport_aspect
            .lock()
            .map(|guard| *guard)
            .unwrap_or(1.0);
        let view_projection =
            compute_view_projection_aspect(camera, rig.center, rig.radius, aspect);
        let mut best: Option<(usize, f32)> = None;
        for (index, bone) in rig.skeleton.bones.iter().enumerate() {
            let joint = joints.get(index).copied().unwrap_or(Mat4::IDENTITY);
            let posed_head = joint.transform_point3(bone.head);
            let posed_tail = joint.transform_point3(bone.tail);
            // SHA (X,Y,Z) -> GLB scene (X,Y-up,Z-forward).
            let head_scene = Vec3::new(posed_head.x, posed_head.z, -posed_head.y);
            let tail_scene = Vec3::new(posed_tail.x, posed_tail.z, -posed_tail.y);
            let Some((hx, hy, _)) =
                project_to_screen_size(head_scene, view_projection, WIDTH, HEIGHT)
            else {
                continue;
            };
            let Some((tx, ty, _)) =
                project_to_screen_size(tail_scene, view_projection, WIDTH, HEIGHT)
            else {
                continue;
            };
            let hx_panel = x0 + hx as f32 / WIDTH as f32 * panel_w;
            let hy_panel = y0 + hy as f32 / HEIGHT as f32 * panel_h;
            let tx_panel = x0 + tx as f32 / WIDTH as f32 * panel_w;
            let ty_panel = y0 + ty as f32 / HEIGHT as f32 * panel_h;
            let distance =
                point_segment_distance_2d(click_x, click_y, hx_panel, hy_panel, tx_panel, ty_panel);
            if distance < pick_radius
                && best
                    .map(|(_, best_distance)| distance < best_distance)
                    .unwrap_or(true)
            {
                best = Some((index, distance));
            }
        }
        best.map(|(index, _)| index)
    }
}
