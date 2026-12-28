use super::*;

impl Workspace {
    pub(super) fn select_body(&mut self) {
        self.cache = Default::default();
        self.controls = Default::default();
        let (a, b) = self.e.bounds();
        self.e.record.symmetry = (a.x + b.x) * 0.5;
        self.ring = None;
        self.e.note = "选择区域后开启笔刷，按住 S 左键拖动可设围栏".into();
    }
    pub(super) fn pull_ring(&mut self, xy: [f32; 2]) {
        let Some((anchor, hit)) = self.gesture.start else {
            return;
        };
        if self.gesture.resizing {
            if !self.gesture.dragging {
                self.gesture.previous = self.ring.clone();
                self.gesture.previous_state = (
                    self.controls.selected,
                    self.controls.attached,
                    self.controls.on_body,
                );
                self.gesture.dragging = true;
                self.controls.animation = Default::default();
            }
            if let Some(old) = &self.gesture.previous {
                // Scale from pointer displacement, independent of ring position or projection.
                let [dx, dy] = [xy[0] - anchor[0], xy[1] - anchor[1]];
                let axis = *self
                    .gesture
                    .resize_axis
                    .get_or_insert(usize::from(dy.abs() > dx.abs()));
                let scale = ([dx, dy][axis] * 5.).exp2().clamp(0.05, 20.);
                if let Some(r) = &mut self.ring {
                    r.radii = old.radii.map(|v| v * scale);
                }
                self.controls.overlay_only = true;
                self.dirty = true;
            }
            return;
        }
        let radius = if self.gpu.is_none() {
            let z = self
                .project(hit.map_or(self.center, |i| self.e.points[i]))
                .z;
            self.main
                .unproject(anchor, z)
                .distance(self.main.unproject(xy, z))
                .max(self.span * 0.0001)
        } else {
            (xy[0] - anchor[0])
                .hypot(xy[1] - anchor[1])
                .max(2. / SIZE as f32)
                * self.span
                / (1.8 * self.zoom)
        };
        if !self.gesture.dragging {
            self.gesture.previous = self.ring.take();
            self.gesture.previous_state = (
                self.controls.selected,
                self.controls.attached,
                self.controls.on_body,
            );
            self.controls = Default::default();
            self.gesture.dragging = true;
            let center = hit.map(|i| self.e.points[i]).unwrap_or_else(|| {
                if self.gpu.is_none() {
                    return self.main.unproject(anchor, self.project(self.center).z);
                }
                self.center
                    + self.rotation_for_drag(anchor[0] - self.pan[0], anchor[1] - self.pan[1])
            });
            self.init_ring(center);
            self.controls.on_body = hit.is_some();
            self.controls.seed = hit;
            self.controls.display = self.ring.clone().map(|mut r| {
                r.radii = [0.; 2];
                r
            });
            self.e.note = if hit.is_some() {
                "松开左键贴合身体 · Esc 取消"
            } else {
                "松开左键保留悬空环 · Esc 取消"
            }
            .into();
        }
        if let Some(r) = &mut self.ring {
            r.radii = [radius; 2];
        }
        self.controls.cursor = xy;
        self.controls.overlay_only = true;
        self.dirty = true;
    }
    #[cfg(test)]
    pub(super) fn place(&mut self, i: usize) {
        self.init_ring(self.e.points[i]);
        self.controls.on_body = true;
        self.controls.pending = Some(i);
    }
    pub(super) fn init_ring(&mut self, p: Vec3) {
        // New fences always start on the model XY plane, independent of selection and view.
        let r = self.span * 0.085;
        self.controls.overlay_only = true;
        self.ring = Some(Ring {
            center: p.to_array(),
            normal: [0., 0., -1.],
            radii: [r, r],
            label: self.label,
        });
        self.controls.selected = true;
    }
    pub(super) fn begin_stroke(&mut self, xy: [f32; 2]) {
        if !self.current_view() {
            return;
        }
        if self.hidden_regions & BodyRegion::ROWS[self.label as usize - 1].0.bit() != 0 {
            self.e.note = "请先显示目标区域再涂抹".into();
            return;
        }
        let Some(i) = self.brush_seed(xy) else {
            return;
        };
        self.controls.selected = false;
        self.gesture.last_left = None;
        self.masks(i);
        // Clip individual vertices so a stroke may start on either side.
        self.stroke = Some(self.e.record.clone());
        self.paint(xy);
        self.dirty = true;
    }
    pub(super) fn zoom_at(&mut self, next: f32, cursor: [f32; 2]) {
        self.pan = zoom_pan(self.pan, cursor, next / self.zoom);
        self.zoom = next;
        self.dirty = true;
    }
    pub(super) fn down(&mut self, xy: [f32; 2], ctrl: bool, shift: bool) {
        self.controls.cursor = xy;
        if self.flash.take().is_some() {
            self.controls.overlay_only = true;
        }
        if self.controls.edit.is_some() {
            if self.last.is_some() {
                return;
            }
            self.pending_click = false;
            self.blur_angle();
        }
        if !shift
            && self.ring.is_some()
            && let Some(rotate) = self.gesture.transform
        {
            self.controls.selected = true;
            self.begin_edit(rotate, false);
            self.last = Some(xy);
            self.pending_click = true;
            return;
        }
        self.last = Some(xy);
        self.pan_origin = shift.then_some(self.pan);
        self.pending_click = !shift;
        if shift {
            return;
        }
        if self.gesture.held {
            self.gesture.resizing = self.ring.is_some();
            self.gesture.resize_axis = None;
            let hit = if self.gesture.resizing {
                self.controls.selected = true;
                self.controls.pending = None;
                self.e.note = "缩放主环 · 横拖向右放大，竖拖向上放大，反向缩小".into();
                None
            } else {
                self.hit(xy).filter(|&i| self.e.selected(i))
            };
            self.gesture.start = Some((xy, hit));
        } else if !self.brushing && self.select_outline(xy) {
            self.pending_click = false;
            self.last = None;
        } else if self.brushing && !ctrl {
            self.pending_click = false;
            self.begin_stroke(xy);
            if self.stroke.is_none() {
                self.last = None;
            }
        } else if ctrl {
            self.pending_click = false;
        }
    }
    pub(super) fn click_surface(&mut self, xy: [f32; 2]) {
        if self.select_outline(xy) {
            return;
        }
        self.controls.selected = false;
        if let Some(i) = self.hit(xy) {
            {
                let id = self.e.record.labels[i];
                if self.e.selected(i) && id > 0 {
                    self.reveal(id)
                } else {
                    self.highlight = false;

                    self.active = Some(self.e.owner[i]);
                    self.e.note = self.e.parts[self.e.owner[i]].node.clone();
                }
            }
        }
        self.dirty = true;
    }
    pub(super) fn pan_to(&mut self, xy: [f32; 2]) {
        if let Some(last) = self.last.replace(xy) {
            self.pan = std::array::from_fn(|i| (self.pan[i] + (xy[i] - last[i])).clamp(-12., 12.));
        }
    }
    pub(super) fn finish(&mut self, cancel: bool) {
        self.last = None;
        if let Some(origin) = self.pan_origin.take() {
            if cancel {
                self.pan = origin;
            }
            self.dirty |= self.pan != origin;
            return;
        }
        let click = std::mem::take(&mut self.pending_click);
        if self.controls.edit.is_some() {
            self.end_edit(cancel || click);
            return;
        }
        if self.gesture.start.take().is_some() {
            if self.gesture.dragging {
                if cancel {
                    self.controls.pending = None;
                    self.controls.display = None;
                    self.ring = self.gesture.previous.take();
                    (
                        self.controls.selected,
                        self.controls.attached,
                        self.controls.on_body,
                    ) = self.gesture.previous_state;
                    self.controls.animation = Default::default();
                    self.e.note = "已取消围栏调整".into();
                } else if self.gesture.resizing {
                    self.e.note = "已保留圆环尺寸 · 自动贴合可重新匹配身体".into();
                } else {
                    self.fit();
                }
            }
            self.gesture.previous = None;
            self.gesture.dragging = false;
            self.gesture.resizing = false;
        }
        if let Some(old) = self.stroke.take() {
            if cancel {
                self.cache.invalidate();
                self.e.record = old;
            } else if self.e.record.labels != old.labels {
                self.history(old);
                self.e.note = "已涂抹当前区域".into();
            } else {
                self.e.note = if self.ring.is_some() {
                    "未改变分区 · 可涂侧未命中新顶点"
                } else {
                    "未改变分区 · 笔刷内没有新的可见身体顶点"
                }
                .into();
                return;
            }
        } else if cancel {
            self.controls.selected = false;
        }
        self.dirty = true;
    }
}
