use super::*;
#[derive(Default)]
pub(super) struct Controls {
    pub selected: bool,
    pub locked: bool,
    pub seed: Option<usize>,
    pub preview_at: Option<std::time::Instant>,
    pub attached: bool,
    pub on_body: bool,
    pub animation: Animation,
    pub overlay_only: bool,
    pub pending: Option<usize>,
    pub display: Option<Ring>,
    pub cursor: [f32; 2],
    pub edit: Option<Edit>,
}
pub(super) struct Edit {
    original: Ring,
    restore: Ring,
    restore_body: bool,
    restore_seed: Option<usize>,
    origin: [f32; 2],
    base: f32,
    pub rotate: bool,
    pub text: Option<String>,
}
fn valid_angle(text: &str) -> bool {
    text.parse::<f32>()
        .is_ok_and(|a| (-90. ..=90.).contains(&a))
}
fn angle(r: &Ring) -> f32 {
    let [x, _, z] = r.normal;
    let a = (-x).atan2(-z).to_degrees();
    if a > 90.0001 {
        a - 180.
    } else if a < -90.0001 {
        a + 180.
    } else {
        a
    }
}
fn tilt(r: &mut Ring, a: f32) {
    let delta = (a.clamp(-90., 90.) - angle(r)).to_radians();
    r.normal = (Quat::from_rotation_y(delta) * Vec3::from_array(r.normal))
        .normalize()
        .to_array();
}
fn outline(w: &Workspace, r: &Ring) -> impl Iterator<Item = Vec3> {
    let (u, v, _) = r.axes();
    let a = u * r.radii[0];
    let b = v * r.radii[1];
    let center = Vec3::from_array(r.center);
    let samples = (r.radii[0].max(r.radii[1]) * w.zoom / w.span * SIZE as f32 * 6.)
        .clamp(128., 16000.) as usize;
    (0..samples).map(move |i| {
        let (x, y) = (i as f32 * std::f32::consts::TAU / samples as f32).sin_cos();
        w.project(center + x * a + y * b)
    })
}
#[derive(Default)]
pub(super) struct Animation {
    snap: Option<(std::time::Instant, Ring)>,
    removed: Option<(std::time::Instant, Ring)>,
    pub(super) ghost: Option<Ring>,
    pub(super) opacity: f32,
    tick: Option<std::time::Instant>,
}
impl Workspace {
    pub(super) fn render_rings(&mut self, pixels: &mut [u8]) {
        let now = std::time::Instant::now();
        let mut a = std::mem::take(&mut self.controls.animation);
        let dt = a
            .tick
            .replace(now)
            .map_or(0.016, |last| (now - last).as_secs_f32().min(0.04));
        let mut draw = self.ring.clone();
        if let Some(r) = draw.as_mut() {
            if let Some((start, from)) = &a.snap {
                let t = ((now - *start).as_secs_f32() / 0.15).min(1.);
                let ease = t * (2. - t);
                r.center = Vec3::from_array(from.center)
                    .lerp(Vec3::from_array(r.center), ease)
                    .to_array();
                let n = Vec3::from_array(r.normal);
                let start = Vec3::from_array(from.normal);
                let start = if start.dot(n) < 0. { -start } else { start };
                r.normal = start.lerp(n, ease).normalize_or_zero().to_array();
                for (radius, old) in r.radii.iter_mut().zip(from.radii) {
                    *radius = old + (*radius - old) * ease;
                }
                if t >= 1. {
                    a.snap = None;
                } else {
                    self.controls.overlay_only = true;
                }
            } else if !self.gesture.dragging
                && let Some(last) = &self.controls.display
            {
                if self.motion.base
                    && !self.controls.locked
                    && self.controls.edit.as_ref().is_some_and(|e| !e.rotate)
                {
                    let n = Vec3::from_array(r.normal);
                    let mut prev = Vec3::from_array(last.normal);
                    if n.dot(prev) < 0. {
                        prev = -prev;
                    }
                    if n.dot(prev) < 0.9999 {
                        r.normal = prev.lerp(n, 0.55).normalize_or_zero().to_array();
                        self.controls.overlay_only = true;
                    }
                }
                for (radius, old) in r.radii.iter_mut().zip(last.radii) {
                    if (*radius - old).abs() * self.zoom * SIZE as f32 > self.span * 0.5 {
                        *radius = old + (*radius - old) * 0.55;
                        self.controls.overlay_only = true;
                    }
                }
            }
        } else if let Some((start, from)) = &a.removed {
            let k = 1. - (now - *start).as_secs_f32() / 0.1;
            if k > 0. {
                let mut r = from.clone();
                r.radii = r.radii.map(|v| v * k);
                draw = Some(r);
                self.controls.overlay_only = true;
            } else {
                a.removed = None;
            }
        }
        let x = self.e.record.symmetry;
        let show = self.mirror
            && self.controls.on_body
            && self.ring.as_ref().is_some_and(|r| r.lateral(x));
        if show {
            a.ghost = draw.as_ref().map(|r| r.mirror(x));
        }
        a.opacity = (a.opacity + if show { dt / 0.12 } else { -dt / 0.12 }).clamp(0., 1.);
        if !pixels.is_empty()
            && a.opacity > 0.
            && let Some(ghost) = &a.ghost
        {
            self.draw_ring(ghost, pixels, Some(a.opacity));
        }
        self.controls.overlay_only |= a.opacity > 0. && a.opacity < 1.;
        if !pixels.is_empty()
            && let Some(r) = &draw
        {
            self.draw_ring(r, pixels, None);
        }
        self.controls.display = draw;
        self.controls.animation = a;
    }
    pub(super) fn motion_layer(&self, edge: f32) -> impl IntoElement + use<> {
        // Viewport data colors match the raster fence and its mirrored ghost.
        let a = &self.controls.animation;
        let paths = [a.ghost.as_ref(), self.controls.display.as_ref()].map(|ring| {
            ring.map(|r| {
                let (u, v, _) = r.axes();
                let c = Vec3::from_array(r.center);
                let project = |p| {
                    let q = self.project(p);
                    point(px((1. + q.x) * edge * 0.5), px((1. - q.y) * edge * 0.5))
                };
                let center = project(c);
                let x = project(c + u * r.radii[0]) - center;
                let y = project(c + v * r.radii[1]) - center;
                (center, x, y)
            })
        });
        let selected = self.controls.selected;
        let opacity = a.opacity;
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                for (index, width, color) in [
                    (0, 5., rgba(0x55d2fa00 | (opacity * 165.) as u32)),
                    (1, 13., rgba(0xffe1285a)),
                    (
                        1,
                        7.,
                        if selected {
                            rgba(0xffe128ff)
                        } else {
                            rgba(0x55d2faff)
                        },
                    ),
                ] {
                    let Some((center, x, y)) = paths[index] else {
                        continue;
                    };
                    if (!selected && width == 13.) || (index == 0 && opacity <= 0.) {
                        continue;
                    }
                    let mut path = PathBuilder::stroke(px(width * edge / SIZE as f32));
                    for i in 0..=96 {
                        let (s, c) = (i as f32 * std::f32::consts::TAU / 96.).sin_cos();
                        let p =
                            bounds.origin + center + point(x.x * c + y.x * s, x.y * c + y.y * s);
                        if i == 0 {
                            path.move_to(p)
                        } else {
                            path.line_to(p)
                        }
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
    fn draw_ring(&self, r: &Ring, pixels: &mut [u8], ghost: Option<f32>) {
        // BGRA viewport annotation, independent of the cutting disk.
        let selected = self.controls.selected;
        let ink = if selected {
            [40, 225, 255, 255]
        } else {
            [250, 210, 85, 255]
        };
        // Selected rings get a wide translucent halo and a bright solid core.
        let passes: &[(i32, [u8; 4])] = if let Some(alpha) = ghost {
            &[(2, [250, 210, 85, (alpha * 165.) as u8])]
        } else if selected {
            &[(6, [40, 225, 255, 90]), (3, ink)]
        } else {
            &[(3, ink)]
        };
        for (radius, color) in passes {
            let mut ink = *color;
            for channel in &mut ink[..3] {
                *channel = ((*channel as u16 * color[3] as u16) / 255) as u8;
            }
            for p in outline(self, r) {
                let Some(k) = self.pixel(p) else { continue };
                for dy in -radius..=*radius {
                    for dx in -radius..=*radius {
                        let (x, y) = ((k % N) as i32 + dx, (k / N) as i32 + dy);
                        if dx * dx + dy * dy <= radius * radius
                            && (0..N as i32).contains(&x)
                            && (0..N as i32).contains(&y)
                        {
                            let i = (y as usize * N + x as usize) * 4;
                            pixels[i..i + 4].copy_from_slice(&ink);
                        }
                    }
                }
            }
        }
    }
    pub(super) fn select_outline(&mut self, xy: [f32; 2]) -> bool {
        let Some(r) = &self.ring else { return false };
        let hit = |r: &Ring| {
            outline(self, r)
                .any(|p| p.truncate().distance(glam::Vec2::from_array(xy)) < 18. / SIZE as f32)
        };
        if !hit(self.controls.display.as_ref().unwrap_or(r)) {
            return false;
        }
        self.controls.selected = true;
        self.e.note = "已选中圆环 · G + 左拖移动 · R + 左拖倾斜".into();
        self.dirty = true;
        true
    }
    pub(super) fn preview_section(&mut self, i: usize) {
        let Some(r) = self.ring.as_ref() else { return };
        let mut next = None;
        if !self.controls.locked && self.controls.seed == Some(i) {
            if self
                .controls
                .preview_at
                .is_some_and(|t| t.elapsed().as_millis() < 65)
            {
                self.controls.pending = Some(i);
            } else {
                self.controls.preview_at = Some(std::time::Instant::now());
                next = self.e.oriented_ring(r, i, self.span, &self.visible, false);
                if next.is_none() && (r.center[0] - self.e.record.symmetry).abs() < self.span * 0.09
                {
                    let horizontal = Ring {
                        normal: [0., 0., -1.],
                        ..r.clone()
                    };
                    next = self
                        .e
                        .preview_ring(&horizontal, i, self.span, &self.visible)
                        .filter(|f| !f.lateral(self.e.record.symmetry));
                }
            }
        }
        if let Some(f) = next.or_else(|| self.e.preview_ring(r, i, self.span, &self.visible)) {
            self.ring = Some(f);
        }
    }
    pub(super) fn fit(&mut self) {
        let Some(r) = &self.ring else { return };
        self.controls.pending = None;
        self.controls.attached = false;
        self.dirty = true;
        if !self.controls.on_body {
            self.e.note = "悬空圆环不限制笔刷 · G + 左拖移至身体，松手贴合".into();
            return;
        }
        let auto = self
            .controls
            .seed
            .filter(|_| !self.controls.locked)
            .and_then(|i| {
                self.e
                    .oriented_ring(r, i, self.span, &self.visible, true)
                    .or_else(|| {
                        let p = self.e.points[i];
                        if (p.x - self.e.record.symmetry).abs() > self.span * 0.09 {
                            return None;
                        }
                        let horizontal = Ring {
                            center: p.to_array(),
                            normal: [0., 0., -1.],
                            ..r.clone()
                        };
                        self.e
                            .fitted_ring(&horizontal, &self.visible, self.span)
                            .filter(|f| !f.lateral(self.e.record.symmetry))
                    })
            });
        let detected = auto.is_some();
        let fit = auto
            .or_else(|| self.e.fitted_ring(r, &self.visible, self.span))
            .or_else(|| {
                // A centered waist can be nearer to an inner shell. Retry on the
                // same plane near its front edge, accepting only a concentric fit.
                if r.lateral(self.e.record.symmetry) {
                    return None;
                }
                let (_, v, _) = r.axes();
                let c = Vec3::from_array(r.center);
                let probe = Ring {
                    center: (c + v * r.radii[1] * 0.9).to_array(),
                    ..r.clone()
                };
                self.e
                    .fitted_ring(&probe, &self.visible, self.span)
                    .filter(|fit| {
                        Vec3::from_array(fit.center).distance(c) < 0.35 * r.radii[0].min(r.radii[1])
                    })
            });
        if let Some(next) = fit {
            self.controls.attached = true;
            self.controls.animation.snap = Some((
                std::time::Instant::now(),
                self.controls.display.clone().unwrap_or_else(|| r.clone()),
            ));
            self.ring = Some(next);
            self.e.note = if detected {
                "围栏已贴合 · 已按局部方向对齐 · R 手动锁定"
            } else if self.controls.locked {
                "围栏已贴合 · 保留手动角度"
            } else {
                "围栏已贴合 · 方向不确定，沿用当前角度"
            }
            .into();
        } else {
            self.e.note = "当前角度未找到有效身体截面，已保留圆环。请调整角度或位置".into()
        }
        self.dirty = true;
    }
    pub(super) fn begin_edit(&mut self, rotate: bool, numeric: bool) {
        if !self.controls.selected || self.last.is_some() {
            return;
        }
        let Some(r) = self.ring.clone() else { return };
        if let Some(edit) = &self.controls.edit
            && (!rotate || edit.rotate)
        {
            return;
        }
        let restore_body = self
            .controls
            .edit
            .as_ref()
            .map_or(self.controls.on_body, |e| e.restore_body);
        let restore_seed = self
            .controls
            .edit
            .as_ref()
            .map_or(self.controls.seed, |e| e.restore_seed);
        let restore = self
            .controls
            .edit
            .take()
            .map(|e| e.restore)
            .unwrap_or_else(|| r.clone());
        self.controls.animation.snap = None;
        self.controls.pending = None;
        self.controls.preview_at = None;
        self.controls.edit = Some(Edit {
            restore,
            restore_body,
            restore_seed,
            base: angle(&r),
            original: r,
            origin: self.controls.cursor,
            rotate,
            text: numeric.then(String::new),
        });
        self.e.note = if numeric {
            "输入 −90 到 90° · 回车确认 · Esc 取消"
        } else if rotate {
            "R + 左拖倾斜 · 滚轮微调 · 松开左键确认 · Esc 取消"
        } else {
            "G + 左拖移动 · 松开左键确认 · 右键或 Esc 取消"
        }
        .into();
    }
    pub(super) fn blur_angle(&mut self) {
        let invalid = self
            .controls
            .edit
            .as_ref()
            .and_then(|e| e.text.as_deref())
            .is_some_and(|s| !valid_angle(s));
        self.end_edit(invalid);
    }
    pub(super) fn end_edit(&mut self, cancel: bool) {
        if self.controls.edit.is_some() && !cancel {
            self.flush_motion();
        }
        if self.motion.base {
            let report = self.motion.stats();
            self.trace_input(&report);
        }
        self.motion.reset();
        self.controls.pending = None;
        let Some(edit) = self.controls.edit.take() else {
            return;
        };
        if cancel {
            self.controls.pending = None;
            self.controls.display = None;
            self.controls.on_body = edit.restore_body;
            self.controls.seed = edit.restore_seed;
            self.controls.animation = Default::default();
            self.ring = Some(edit.restore);
            self.e.note = "已恢复圆环".into()
        } else if edit.text.as_ref().is_some_and(|s| !valid_angle(s)) {
            self.controls.edit = Some(edit);
            self.e.note = "请输入 −90 到 90 之间的角度".into();
        } else {
            self.controls.locked |= edit.rotate;
            self.fit()
        }
        self.dirty = true;
    }
    pub(super) fn follow(&mut self, xy: [f32; 2]) {
        let Some(edit) = &self.controls.edit else {
            return;
        };
        if edit.text.is_some() {
            return;
        }
        let dx = xy[0] - edit.origin[0];
        let dy = xy[1] - edit.origin[1];
        let mut r = edit.original.clone();
        self.controls.overlay_only = true;
        if edit.rotate {
            self.controls.pending = None;
            tilt(&mut r, edit.base + dy * 120.)
        } else {
            let center = Vec3::from_array(r.center) + self.rotation_for_drag(dx, dy);
            let pick = self.project(center).truncate().to_array();
            if let Some(i) = self.hit(pick).filter(|&i| self.e.selected(i)) {
                let p = self.e.points[i];
                if self.controls.seed.is_some_and(|old| {
                    self.e.owner[old] != self.e.owner[i]
                        || self.e.points[old].distance(p) > self.span * 0.035
                }) {
                    self.motion.invalidate();
                }
                self.controls.on_body = true;
                self.controls.seed = Some(i);
                self.controls.pending = Some(i);
                r.center = self.motion.center(p);
                if let Some(old) = &self.ring {
                    r.normal = old.normal;
                    r.radii = old.radii;
                }
            } else {
                self.controls.on_body = false;
                self.controls.seed = None;
                self.controls.pending = None;
                self.motion.invalidate();
                r.center = center.to_array();
            }
        }
        self.ring = Some(r);
        self.dirty = true;
    }
    pub(super) fn wheel_angle(&mut self, delta: f32) {
        if let Some(edit) = &mut self.controls.edit
            && edit.rotate
            && edit.text.is_none()
            && let Some(r) = &mut self.ring
        {
            edit.base = (angle(r) + delta.signum()).clamp(-90., 90.);
            tilt(r, edit.base);
            edit.origin = self.controls.cursor;
            self.dirty = true;
        }
    }
    pub(super) fn ring_key(&mut self, key: &str) {
        match key {
            "s" | "g" | "r" if self.last.is_none() && self.controls.edit.is_none() => {
                self.gesture.held = key == "s";
                self.gesture.transform = (key != "s" && self.ring.is_some()).then_some(key == "r");
            }
            "x" if self.ring.is_some() && self.last.is_none() && self.controls.edit.is_none() => {
                let removed = self.ring.take().map(|r| (std::time::Instant::now(), r));
                self.controls = Default::default();
                self.controls.animation.removed = removed;
                self.dirty = true;
                self.e.note = "已移除围栏，保留涂抹结果".into();
            }
            "g" | "r" | "s" => return,
            "enter" | "return" => self.end_edit(false),
            "escape" => self.finish(true),
            _ => {
                let Some(edit) = &mut self.controls.edit else {
                    return;
                };
                if !edit.rotate {
                    return;
                }
                if !matches!(key, "backspace" | "-" | "minus" | "." | "period")
                    && !(key.len() == 1 && key.as_bytes()[0].is_ascii_digit())
                {
                    return;
                }
                let text = edit.text.get_or_insert_default();
                match key {
                    "backspace" => {
                        text.pop();
                    }
                    "-" | "minus" if text.is_empty() => text.push('-'),
                    "." | "period" if !text.contains('.') => text.push('.'),
                    s if s.len() == 1 && s.as_bytes()[0].is_ascii_digit() && text.len() < 8 => {
                        text.push_str(s)
                    }
                    _ => return,
                }
                if let Ok(a) = text.parse::<f32>()
                    && a.abs() <= 90.
                    && let Some(r) = &mut self.ring
                {
                    *r = edit.original.clone();
                    tilt(r, a);
                    self.dirty = true;
                }
            }
        }
    }
    pub(super) fn angle_control(&self, cx: &Cx) -> AnyElement {
        let Some(r) = self.ring.as_ref().filter(|_| self.controls.selected) else {
            return div().into_any_element();
        };
        let edit = self.controls.edit.as_ref();
        let text = edit
            .and_then(|e| e.text.clone())
            .map(|s| format!("{s}▏"))
            .unwrap_or_else(|| format!("{:+.1}", angle(r)));
        row()
            .child(button(
                cx,
                "自动方向",
                !self.controls.locked && !edit.is_some_and(|e| e.rotate),
                |w| {
                    w.controls.locked = !w.controls.locked;
                    if !w.controls.locked {
                        w.fit()
                    } else {
                        w.e.note = "方向已锁定 · G 移动保留角度".into()
                    }
                },
            ))
            .child(button(
                cx,
                format!("倾斜  {text}°"),
                edit.is_some(),
                |w| w.begin_edit(true, true),
            ))
            .child(button(cx, "自动贴合", false, |w| w.fit()))
            .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::{Ring, angle, tilt};
    #[test]
    #[ignore = "requires character assets and GPU"]
    fn auto_arm() {
        use glam::{Quat, Vec3};
        for name in ["nren-12_preview.glb", "role-1_export.glb"] {
            let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../workspace/characters")
                .join(name);
            let mut w = super::Workspace::open(&path, true).unwrap().unwrap();
            let width = |i: usize| {
                let p = &w.e.parts[i];
                let pts = &w.e.points[p.vertex_start..p.vertex_start + p.vertex_count];
                let (lo, hi) = pts.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), &v| {
                    (lo.min(v), hi.max(v))
                });
                (hi.x - lo.x) * (hi.z - lo.z)
            };
            let body = (0..w.e.parts.len())
                .max_by(|&a, &b| width(a).total_cmp(&width(b)))
                .unwrap();
            w.visible.fill(false);
            w.visible[body] = true;
            w.e.record.body.clone_from(&w.visible);
            eprintln!("testing {name} body {:?}", w.visible);
            w.select_body();
            w.e.record.labels.fill(0);
            w.e.suggest();
            let orig = w.e.points.clone();
            for id in [4, 5, 7, 8] {
                let mut ids: Vec<_> = (0..orig.len())
                    .filter(|&i| w.e.selected(i) && w.e.record.labels[i] == id)
                    .collect();
                ids.sort_by(|&a, &b| orig[a].x.total_cmp(&orig[b].x));
                let i = ids[ids.len() / 2];
                let center = |offset: f32| {
                    let mut pts: Vec<_> = orig
                        .iter()
                        .enumerate()
                        .filter(|(j, p)| {
                            w.e.selected(*j)
                                && ((p.x - orig[i].x) / w.span - offset).abs() < 0.012
                                && (p.z - orig[i].z).abs() < 0.10 * w.span
                        })
                        .map(|(_, p)| *p)
                        .collect();
                    pts.sort_by(|a, b| a.z.total_cmp(&b.z));
                    let count = pts.len();
                    assert!(count >= 4);
                    let z = (pts[count / 10].z + pts[count - 1 - count / 10].z) * 0.5;
                    pts.sort_by(|a, b| a.y.total_cmp(&b.y));
                    let y = (pts[count / 10].y + pts[count - 1 - count / 10].y) * 0.5;
                    Vec3::new(pts.iter().map(|p| p.x).sum::<f32>() / count as f32, y, z)
                };
                let reference = (center(0.04) - center(-0.04)).normalize();
                eprintln!("reference {reference:?} count {}", ids.len());
                let delta = if reference.z.abs() > 0.25 { -25. } else { 38. };
                for degrees in [0f32, delta] {
                    let rot = Quat::from_rotation_y(
                        degrees.to_radians() * (orig[i].x - w.e.record.symmetry).signum(),
                    );
                    // Rotate just this arm around its proximal end, keeping the torso upright.
                    let side = (orig[i].x - w.e.record.symmetry).signum();
                    let upper = if id < 7 { 4 } else { 7 };
                    let shoulder = (0..orig.len())
                        .filter(|&j| w.e.selected(j) && w.e.record.labels[j] == upper)
                        .min_by(|&a, &b| (orig[a].x * side).total_cmp(&(orig[b].x * side)))
                        .unwrap();
                    let pivot = orig[shoulder];
                    for (j, (p, base)) in w.e.points.iter_mut().zip(&orig).enumerate() {
                        let arm = (upper..=upper + 2).contains(&w.e.record.labels[j]);
                        *p = if arm {
                            pivot + rot * (*base - pivot)
                        } else {
                            *base
                        };
                    }
                    w.controls = Default::default();
                    w.init_ring(w.e.points[i]);
                    w.controls.on_body = true;
                    w.controls.seed = Some(i);
                    w.fit();
                    let normal = Vec3::from_array(w.ring.as_ref().unwrap().normal);
                    eprintln!("arm {id} tilt {degrees} normal {normal:?} {}", w.e.note);
                    assert!(w.controls.attached && normal.dot(rot * reference).abs() > 0.95);
                    if degrees == 0. && id == 4 {
                        w.controls.animation = Default::default();
                        w.controls.overlay_only = false;
                        w.redraw().unwrap();
                        w.controls.overlay_only = true;
                        let mut pixels = w.overlay_base().unwrap();
                        w.render_rings(&mut pixels);
                        for pixel in pixels.chunks_exact_mut(4) {
                            pixel.swap(0, 2);
                        }
                        image::save_buffer(
                            model_core::project::workdir()
                                .unwrap()
                                .join(format!("arm-{name}.png")),
                            &pixels,
                            super::SIZE,
                            super::SIZE,
                            image::ColorType::Rgba8,
                        )
                        .unwrap();
                    }
                    w.begin_edit(true, true);
                    w.ring_key("6");
                    w.ring_key("5");
                    w.end_edit(false);
                    assert!(w.controls.locked);
                    let locked = w.ring.as_ref().unwrap().normal;
                    w.fit();
                    assert_eq!(locked, w.ring.as_ref().unwrap().normal);
                }
            }
        }
    }
    #[test]
    fn signed_tilt() {
        let mut r = Ring {
            normal: [0., 0., -1.],
            center: [0.; 3],
            label: 3,
            radii: [1.; 2],
        };
        for label in 1..=15 {
            r.label = label;
            assert_eq!(angle(&r), 0.);
        }
        for a in [-30., 0., 45., 89.] {
            tilt(&mut r, a);
            assert!((angle(&r) - a).abs() < 0.001)
        }
    }
}
