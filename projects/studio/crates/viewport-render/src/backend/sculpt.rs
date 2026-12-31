use super::*;
use glam::Vec2;
use model_core::face::sculpt::{Edit, Project, Settings, eyelid::kind};
fn scene(v: Vec3) -> Vec3 {
    Vec3::new(v.x, v.z, -v.y)
}
fn sha(v: Vec3) -> Vec3 {
    Vec3::new(v.x, -v.z, v.y)
}
use model_core::face::sculpt::eyelid::{Lashes, Rim, Solution};
#[path = "blink.rs"]
mod blink;
pub use blink::{Blink, BlinkSnapshot};
pub struct StudioSculpt {
    pub(crate) jaw_preview: Option<model_core::face::morph::jaw_preview::Preview>,
    lashes: Vec<Lashes>,
    rims: Vec<Rim>,
    pub blink: Option<Blink>,
    project: Project,
    base: usize,
    map: Vec<u32>,
    rest: Vec<Vertex>,
    /// 口腔部件（上下牙、舌头）在共享顶点缓冲里的落点。
    mouth: Vec<model_core::loader::MouthPart>,
    shell_indices: Vec<u32>,
    total: usize,
    front: bool,
    center: Vec3,
    radius: f32,
    pub edit: Option<Edit>,
    pub note: String,
    dirty: bool,
    rebuild: bool,
}
impl StudioSculpt {
    // Sculpt uploads whole vertices. Preserve a newly recalculated binding
    // when editing resumes after a body annotation change.
    pub(super) fn refresh_binding(&mut self, vertices: &[Vertex]) {
        let refresh = |start: usize, rest: &mut [Vertex]| {
            for (v, source) in rest.iter_mut().zip(&vertices[start..]) {
                v.joints = source.joints;
                v.weights = source.weights;
            }
        };
        refresh(self.base, &mut self.rest);
        for part in &mut self.lashes {
            refresh(part.start, &mut part.rest);
        }
    }

    /// Live sculpt uploads whole vertices, including the shell and lashes' texture layers.
    /// Use the renderer's compact layer order, then drop the GLB without decoding images again.
    pub fn load_render_mesh(model: &Path) -> Result<LoadedCharacter> {
        crate::loader::load_glb_with_images(model).map(|(mesh, _, _)| mesh)
    }

    pub fn load(l: &LoadedCharacter, path: &Path) -> Result<Option<Self>> {
        let mut editor = Self::load_for_rebuild(l, path)?;
        if let Some(current) = &mut editor {
            current.load_jaw(path);
        }
        Ok(editor)
    }

    /// During baking the old jaw belongs to the previous landmarks. Install the new one at commit.
    pub fn load_for_rebuild(l: &LoadedCharacter, path: &Path) -> Result<Option<Self>> {
        let Some((base, map)) = crate::loader::head_shell_morph_map(l) else {
            return Ok(None);
        };
        let shell = crate::loader::welded_head_shell(l).unwrap().mesh;
        let rims = l
            .lid_bands
            .iter()
            .filter_map(|band| {
                let part = l.parts.iter().find(|part| {
                    l.classifications.iter().any(|c| {
                        c.node == part.node
                            && c.primitive == part.primitive
                            && c.kind == model_core::face::PartKind::Eyeball
                    }) && {
                        let (lo, hi) = bounds(
                            l.vertices[part.vertex_start..part.vertex_start + part.vertex_count]
                                .iter()
                                .map(|v| sha(v.position.into())),
                        );
                        ((lo + hi) * 0.5).distance(band.eye_center) < (hi - lo).length() * 0.05
                    }
                })?;
                let eye = l.indices[part.index_start..part.index_start + part.index_count]
                    .chunks_exact(3)
                    .map(|t| {
                        [t[0], t[1], t[2]].map(|i| sha(l.vertices[i as usize].position.into()))
                    })
                    .collect();
                Rim::find(&shell, &band.arc, eye)
            })
            .collect();
        let project = if path.try_exists()? {
            Project::open(path, shell.positions, shell.triangles)?
        } else {
            Project::blank(path, shell.positions, shell.triangles)?
        };
        let mouth = model_core::loader::mouth_parts(l);
        let jaw_preview = None;
        let rest = l.vertices[base..base + map.len()].to_vec();
        let part = l
            .parts
            .iter()
            .find(|part| part.vertex_start == base && part.vertex_count == rest.len())
            .ok_or_else(|| anyhow::anyhow!("缺少头壳索引"))?;
        let shell_indices =
            l.indices[part.index_start..part.index_start + part.index_count].to_vec();
        // SHA defines -Y as forward. Require two separated eye pivots on the front of the actual shell.
        let (lo, hi) = bounds(project.positions.iter().copied());
        let mid = (lo + hi) * 0.5;
        let front = match l.eye_pivots.as_slice() {
            [a, b] => {
                let d = a.center - b.center;
                a.bone != b.bone
                    && a.center.x * b.center.x < 0.
                    && a.offset.max(b.offset) < d.x.abs() * 0.5
                    && d.x.abs() > (hi.x - lo.x) * 0.12
                    && d.x.abs() > 3. * (d.y.abs() + d.z.abs())
                    && [a.center, b.center]
                        .iter()
                        .all(|v| v.cmpge(lo).all() && v.cmple(hi).all() && v.y < mid.y)
            }
            _ => false,
        };
        Ok(Some(Self {
            jaw_preview,
            lashes: Lashes::bind(l, &project),
            rims,
            blink: None,
            project,
            base,
            map,
            rest,
            mouth,
            shell_indices,
            total: l.vertices.len(),
            front,
            center: l.center,
            radius: l.radius,
            edit: None,
            note: String::new(),
            dirty: false,
            rebuild: false,
        }))
    }
    fn rim_for(&self, i: usize) -> Option<&Rim> {
        let (stem, sign) = kind(&self.project.merged.shapes.get(i)?.name)?;
        let mut rims = self
            .rims
            .iter()
            .filter(|r| self.project.positions[r.anchors[0]].x * sign > 0.);
        let r = rims.next()?;
        (rims.next().is_none() && (stem != "cheekSquint" || r.affected(&self.project, i)))
            .then_some(r)
    }
    pub fn eligible(&self, i: usize) -> bool {
        self.rim_for(i).is_some()
    }
    pub fn same_revision(&self, b: &Self) -> bool {
        self.project.same_revision(&b.project)
    }
    pub fn legacy(&self) -> bool {
        self.project.legacy
    }
    pub fn compatible(&self, next: &Self) -> bool {
        self.map == next.map
            && self.base == next.base
            && self.total == next.total
            && self.project.positions == next.project.positions
            && (self.project.merged.shapes.is_empty()
                || self.project.merged.shapes.iter().map(|s| &s.name).eq(next
                    .project
                    .merged
                    .shapes
                    .iter()
                    .map(|s| &s.name)))
    }
    pub fn generate(
        &mut self,
        previous: Option<&Self>,
        mut status: impl FnMut(String),
    ) -> Result<String> {
        let mut changes = vec![];
        let mut skipped = vec![];
        if let Some(old) = previous {
            anyhow::ensure!(old.compatible(self), "模型或键顺序已改变");
            self.project.manual = old.project.manual.clone();
        }
        for (i, shape) in self.project.merged.shapes.iter().enumerate() {
            let Some((stem, _)) = kind(&shape.name) else {
                continue;
            };
            let Some(mut rim) = self.rim_for(i).cloned() else {
                if stem != "cheekSquint" || self.project.manual.contains_key(&shape.name) {
                    skipped.push(shape.name.clone());
                }
                continue;
            };
            status(format!("校准 {}", shape.name));
            let cfg = self.project.manual.get(&shape.name);
            if let Some(c) = cfg {
                rim.anchors = c.anchors;
            }
            let result = rim.calibrate(
                &self.project,
                i,
                cfg.map_or_else(|| Rim::ratio(stem), |c| c.ratio),
                cfg.map_or(&[0.; 9][..], |c| &c.bend),
            );
            match result {
                Ok(sol) if sol.valid() => {
                    status(format!(
                        "{}：{:?}，穿入 {}",
                        shape.name, sol.gaps, sol.penetration
                    ));
                    changes.push((i, sol));
                }
                other => {
                    anyhow::ensure!(cfg.is_none(), "无法重用 {} 的手动参数", shape.name);
                    let why = match other {
                        Ok(s) => format!("穿入 {}", s.penetration),
                        Err(e) => e.to_string(),
                    };
                    skipped.push(format!("{}({why})", shape.name));
                }
            }
        }
        for (i, sol) in &changes {
            self.project.calibrated.push(*i);
            self.project.blink_stages.insert(*i, sol.stages.clone());
        }
        self.project.save_batch(
            &changes
                .iter()
                .map(|(i, s)| (*i, s.delta.as_slice()))
                .collect::<Vec<_>>(),
        )?;
        self.runtime()?;
        Ok(format!(
            "已生成 {} 键，校准 {} 键{}",
            self.project.merged.shapes.len(),
            changes.len(),
            if skipped.is_empty() {
                String::new()
            } else {
                format!("；未校准，保留原始：{}", skipped.join("、"))
            }
        ))
    }
    pub fn activate(&mut self, path: &Path) {
        self.project.relocate(path);
        // The staged morph file lives outside the model tree. Resolve its preview again.
        self.load_jaw(path);
        self.dirty = true;
        self.rebuild = true;
    }

    fn load_jaw(&mut self, path: &Path) {
        self.jaw_preview = model_core::face::morph::jaw_preview::Preview::load(
            path,
            &self.project.positions,
            &self.map,
            &self.mouth,
        );
    }
    /// Swap only the evaluated poses. Leave all manual sculpt edits intact.
    pub fn install_jaw(&mut self, preview: model_core::face::morph::jaw_preview::Preview) {
        self.dirty = true;
        self.rebuild = true;
        self.jaw_preview = Some(preview);
    }
    pub fn activate_with_jaw(
        &mut self,
        path: &Path,
        preview: model_core::face::morph::jaw_preview::Preview,
    ) {
        self.project.relocate(path);
        self.install_jaw(preview);
    }
    pub fn owner(&self) -> u32 {
        self.rest[0].part_id
    }
    // Interpolate sampled colours, never UVs, across a split. Select the
    // reference from a nearby exterior triangle in the same head primitive.
    fn lid_mask(&self, slot: usize) -> Option<Vec<[f32; 3]>> {
        let name = &self.project.merged.shapes[slot].name;
        // Without an independent lash part, a painted lash line can be intentional.
        if self.lashes.is_empty() || !matches!(name.as_str(), "eyeBlinkLeft" | "eyeBlinkRight") {
            return None;
        }
        let rim = self.rim_for(slot)?;
        let points = &self.project.positions;
        let [inner, outer, upper, lower] = rim.anchors.map(|i| points[i]);
        let width = inner.distance(outer);
        let mut mask = vec![[0.; 3]; points.len()];
        if !width.is_finite() || width <= f32::EPSILON {
            return None;
        }
        let mut refs = Vec::new();
        for tri in self.shell_indices.chunks_exact(3) {
            let vs = [tri[0], tri[1], tri[2]].map(|i| self.rest[i as usize - self.base]);
            let center = vs.iter().map(|v| sha(v.position.into())).sum::<Vec3>() / 3.;
            if center.distance((inner + outer) * 0.5) > width * 0.80 {
                continue;
            }
            let uv = vs.map(|v| Vec2::from(v.uv));
            let area = (uv[1] - uv[0]).perp_dot(uv[2] - uv[0]).abs();
            let dist = rim
                .ids
                .iter()
                .map(|&j| points[j].distance_squared(center))
                .fold(f32::INFINITY, f32::min)
                .sqrt();
            if area > 1e-12 && dist > width * 0.115 && dist < width * 0.32 {
                refs.push((center, (uv[0] + uv[1] + uv[2]) / 3.));
            }
        }
        if refs.is_empty() {
            return None;
        }
        for i in rim.ids.iter().copied().chain(
            self.project.merged.shapes[slot]
                .deltas
                .iter()
                .map(|d| d.vertex as usize),
        ) {
            let q = points[i];
            if q.distance((inner + outer) * 0.5) > width * 0.85 {
                continue;
            }
            let dist = rim
                .ids
                .iter()
                .map(|&j| points[j].distance_squared(q))
                .fold(f32::INFINITY, f32::min)
                .sqrt();
            let amount = 1. - model_core::face_shell::smoothstep(width * 0.12, width * 0.28, dist);
            if amount <= 0. {
                continue;
            }
            let target = q + Vec3::Z
                * if q.z > (upper.z + lower.z) * 0.5 {
                    width * 0.09
                } else {
                    -width * 0.09
                };
            let score = |p: Vec3| p.distance_squared(target) + (p.y - q.y) * width * 0.10;
            if let Some(&(source, uv)) =
                refs.iter().min_by(|a, b| score(a.0).total_cmp(&score(b.0)))
            {
                if source.distance(q) < width * 0.32 && q.x * inner.x > 0. {
                    mask[i] = [amount, uv.x, uv.y];
                }
            }
        }
        Some(mask)
    }
    pub fn runtime(&self) -> Result<MorphRuntime> {
        let mut rt = MorphRuntime::build(&self.project.merged, &self.map, self.base, self.total)?;
        Lashes::extend(&mut rt, &self.project, &self.lashes);
        model_core::face::sculpt::eyelid::contact::extend(
            &mut rt,
            &self.project,
            &self.map,
            self.base,
        );
        rt.add_blink_normals(&self.rest, &self.shell_indices, self.base);
        // Extra viewport-only samples use the same sparse weight lookup.
        let masks: Vec<_> = (0..rt.names.len())
            .filter_map(|i| self.lid_mask(i).map(|m| (i, m)))
            .collect();
        if !masks.is_empty() {
            let old = std::mem::take(&mut rt.entries);
            rt.entries.reserve(old.len());
            let mut prev = 0;
            for (v, end) in rt.offsets.iter_mut().skip(1).enumerate() {
                let next = *end as usize;
                let start = rt.entries.len();
                rt.entries.extend_from_slice(&old[prev..next]);
                if let Some(&i) = v.checked_sub(self.base).and_then(|k| self.map.get(k)) {
                    for (slot, mask) in &masks {
                        let [weight, u, v] = mask[i as usize];
                        if weight > 0. {
                            rt.entries.push([
                                weight,
                                u,
                                v,
                                (2 * model_core::face::morph::MORPH_NORMAL_OFFSET + slot) as f32,
                            ]);
                        }
                    }
                }
                let count = rt.entries.len() - start;
                if count > 0 && prev == next {
                    rt.touched_vertices += 1;
                }
                rt.max_entries_per_vertex = rt.max_entries_per_vertex.max(count as u32);
                *end = rt.entries.len() as u32;
                prev = next;
            }
        }
        if let Some(preview) = &self.jaw_preview {
            preview.append(&mut rt, self.base, &self.map, &self.mouth);
        }
        Ok(rt)
    }
    pub fn start(&mut self, i: usize, c: &mut CameraState, aspect: f32) {
        let e = self.project.edit(i);
        self.dirty = true;
        self.note.clear();
        {
            if self.front {
                c.yaw = 0.;
                c.pitch = 0.;
            } else {
                self.note = "按影响区域取景，保留原朝向".into();
            }
            let empty = e.delta.iter().all(|v| *v == Vec3::ZERO);
            let (lo, hi) = bounds(
                self.project
                    .positions
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| self.front || e.delta[*i] != Vec3::ZERO || empty)
                    .map(|(i, v)| scene(*v + e.delta[i])),
            );
            let dir = Vec3::new(
                c.yaw.sin() * c.pitch.cos(),
                c.pitch.sin(),
                c.yaw.cos() * c.pitch.cos(),
            );
            let right = if dir.dot(Vec3::Y).abs() > crate::config::WORLD_UP_SWITCH_DOT {
                Vec3::Z
            } else {
                Vec3::Y
            }
            .cross(dir)
            .normalize();
            let up = dir.cross(right);
            let offset = (lo + hi) * 0.5 - self.center;
            let extent = (hi - lo) * 0.5;
            let fit = extent
                .dot(up.abs())
                .max(extent.dot(right.abs()) / aspect.max(0.1))
                .max(self.radius * 0.044);
            let distance =
                (offset.dot(dir) + extent.dot(dir.abs()) + fit * 2.85).max(self.radius * 0.08);
            c.zoom = self.radius * 3.2 / distance;
            c.pan_x = offset.dot(right) / (distance * 0.8284271);
            c.pan_y = offset.dot(up) / (distance * 0.8284271);
        }
        self.edit = Some(e);
    }
    pub fn pointer(
        &mut self,
        xy: [f32; 2],
        wh: [f32; 2],
        camera: CameraState,
        press: Option<(bool, bool)>,
        _release: bool,
        _hidden: &HashSet<String>,
    ) {
        let pt = Vec2::from(xy);
        let screen = Vec2::from(wh);
        if self.blink.is_some() {
            if press.is_some() {
                self.mark_blink(pt, screen, camera);
            }
            return;
        }
    }
    pub fn action(&mut self, action: &str) -> bool {
        if self.edit.is_none() {
            return false;
        }
        self.blink_action(action)
    }
}
fn bounds(points: impl Iterator<Item = Vec3>) -> (Vec3, Vec3) {
    points.fold((Vec3::MAX, Vec3::MIN), |(a, b), v| (a.min(v), b.max(v)))
}
impl GpuRenderer {
    /// Headless editor hosts use the same shared state and frame synchronization as Studio.
    pub fn sculpt_handle(&self) -> Option<std::sync::Arc<std::sync::Mutex<StudioSculpt>>> {
        self.sculpt.clone()
    }
    pub fn sync_sculpt(&mut self) -> bool {
        let Some(shared) = self.sculpt.clone() else {
            return false;
        };
        let mut s = shared.lock().unwrap();
        let range_changed = s
            .jaw_preview
            .as_ref()
            .and_then(|p| p.2.as_ref())
            .is_some_and(|pivot| pivot.take_range_change());
        if range_changed {
            s.rebuild = true;
            s.dirty = true;
        }
        let changed = s.dirty;
        if self.sculpt_active != s.edit.is_some() {
            self.cached_camera = None;
        }
        self.sculpt_active = s.edit.is_some();
        if !std::mem::take(&mut s.dirty) {
            return changed;
        }
        self.blink_marks = s
            .blink_marks()
            .into_iter()
            .map(|(a, b, k)| (scene(a), scene(b), k))
            .collect();
        // A drag only replaces the shell slice. The persistent CSR changes once per save.
        let mut vertices = s.rest.clone();
        let blink_edit = s.edit.as_ref().is_some_and(|e| {
            kind(&s.project.merged.shapes[e.index].name).is_some_and(|(stem, _)| stem == "eyeBlink")
        });
        if let Some(e) = &s.edit {
            let turns = blink_edit.then(|| {
                model_core::face::morph::surface_rotations(
                    &s.project.positions,
                    &s.project.faces,
                    &e.delta,
                )
            });
            let amount = s.blink.as_ref().map_or(1., |b| b.preview as f32 / 100.);
            let both = s.blink.as_ref().is_some_and(|b| b.both);
            let sign = s
                .rim_for(e.index)
                .map_or(0., |r| s.project.positions[r.anchors[0]].x.signum());
            for (v, &i) in vertices.iter_mut().zip(&s.map) {
                let i = i as usize;
                if let Some(rot) = &turns {
                    v.normal = scene(rot[i] * sha(v.normal.into())).to_array();
                    if (both || sign * s.project.positions[i].x > 0.) && v.color[3] == 1. {
                        v.color[3] = -2. - amount;
                    }
                }
                v.position = (Vec3::from(v.position) + scene(e.delta[i])).to_array();
            }
        }
        self.queue.write_buffer(
            &self.vertex_buffer,
            (s.base * std::mem::size_of::<Vertex>()) as u64,
            bytemuck::cast_slice(&vertices),
        );
        for part in &s.lashes {
            let mut points = part.rest.clone();
            if s.blink.as_ref().is_some_and(|b| !b.lashes_visible) {
                // Temporarily clip this part in the calibration pass only.
                for v in &mut points {
                    v.color[3] = -4.;
                }
            } else if let Some(e) = &s.edit {
                for (k, v) in points.iter_mut().enumerate() {
                    v.position = (Vec3::from(v.position)
                        + scene(part.shift(k, &e.delta, &s.project.positions, blink_edit)))
                    .to_array();
                }
            }
            self.queue.write_buffer(
                &self.vertex_buffer,
                (part.start * std::mem::size_of::<Vertex>()) as u64,
                bytemuck::cast_slice(&points),
            );
        }
        if std::mem::take(&mut s.rebuild) {
            let runtime = s.runtime().expect("validated topology");
            let bytes = bytemuck::cast_slice(&runtime.entries);
            self.queue.write_buffer(
                &self._morph_offsets_buffer,
                0,
                bytemuck::cast_slice(&runtime.offsets),
            );
            if bytes.len() as u64 > self._morph_entries_buffer.size() {
                self._morph_entries_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("expanded sculpt entries"),
                    size: bytes.len() as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.morph_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("expanded sculpt group"),
                    layout: &self.morph_layout,
                    entries: &[
                        &self._morph_offsets_buffer,
                        &self._morph_entries_buffer,
                        &self.morph_weights_buffer,
                        &self.weight_heat_buffer,
                    ]
                    .map(|b| b.as_entire_binding())
                    .into_iter()
                    .enumerate()
                    .map(|(i, resource)| wgpu::BindGroupEntry {
                        binding: i as u32,
                        resource,
                    })
                    .collect::<Vec<_>>(),
                });
            }
            if !bytes.is_empty() {
                self.queue
                    .write_buffer(&self._morph_entries_buffer, 0, bytes);
            }
            if self.morph_runtime.as_ref().map(|r| &r.names) != Some(&runtime.names) {
                self.morph_state = MorphState::with_shape_count(runtime.names.len());
            }
            self.morph_runtime = Some(runtime);
        }
        changed
    }
}
