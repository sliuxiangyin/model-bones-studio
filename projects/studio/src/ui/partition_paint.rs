//! Immutable geometry queries and a depth-tested color preview for a stationary camera.
use super::*;
use glam::{IVec3, Vec2};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct PaintCache {
    world: HashMap<IVec3, Vec<usize>>,
    faces: Vec<Vec<usize>>,
    tiles: Vec<Vec<usize>>,
    projected: Vec<Vec3>,
    visibility: Vec<Option<bool>>,
    #[cfg(test)]
    legacy: bool,
    pixels: Vec<u8>,
    changed: Vec<usize>,
    candidates: Vec<usize>,
    counts: Option<[usize; 16]>,
    view: Option<([f32; 5], Vec<bool>)>,
    mask_key: Option<MaskKey>,
}
#[derive(PartialEq)]
struct MaskKey {
    ring: Option<([f32; 3], [f32; 3], bool, bool)>,
    label: u8,
    mirror: bool,
    symmetry: f32,
    body: Vec<bool>,
    visible: Vec<bool>,
    labels: Vec<u8>,
}
// Model +X is anatomical left, matching the partition suggestion pass.
fn side_label(label: u8, x: f32, old: u8, last: Option<bool>) -> u8 {
    let other = mirror_label(label);
    if x == 0. && paired(old, label, true) {
        return old;
    }
    let left = if x == 0. {
        last.unwrap_or(label < other)
    } else {
        x > 0.
    };
    if left {
        label.min(other)
    } else {
        label.max(other)
    }
}
#[cfg(test)]
mod tests {
    use super::side_label;
    #[test]
    fn mirror_across_midline() {
        for l in [4, 5, 6, 10, 11, 12] {
            for active in [l, l + 3] {
                assert_eq!(side_label(active, 1., 0, None), l);
                assert_eq!(side_label(active, -1., 0, None), l + 3);
                assert_eq!(side_label(active, 0., l, Some(false)), l);
                assert_eq!(side_label(active, 0., 0, Some(false)), l + 3);
                assert_eq!(side_label(active, 0., 0, None), active);
            }
        }
        for id in 1..=3 {
            assert_eq!(side_label(id, -1., 0, None), id);
        }
    }
}
const GRID: i32 = 32;
fn tile(p: Vec2) -> glam::IVec2 {
    ((p + 1.) * (GRID as f32 * 0.5))
        .floor()
        .as_ivec2()
        .clamp(glam::IVec2::ZERO, glam::IVec2::splat(GRID - 1))
}
impl PaintCache {
    fn nearby(&self, p: Vec3, r: f32, span: f32, mut visit: impl FnMut(usize)) {
        let cell = span / 32.;
        let lo = ((p - r) / cell).floor().as_ivec3();
        let hi = ((p + r) / cell).floor().as_ivec3();
        if (hi - lo).max_element() > 15 {
            for ids in self.world.values() {
                for &i in ids {
                    visit(i)
                }
            }
            return;
        }
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    if let Some(ids) = self.world.get(&IVec3::new(x, y, z)) {
                        for &i in ids {
                            visit(i)
                        }
                    }
                }
            }
        }
    }
    pub(super) fn nearest(
        &self,
        p: Vec3,
        span: f32,
        e: &Editor,
        visible: &[bool],
    ) -> Option<usize> {
        let mut best = None;
        for radius in [0.01, 0.05] {
            self.nearby(p, span * radius, span, |i| {
                if !visible[e.owner[i]] {
                    return;
                }
                let key = (e.points[i].distance_squared(p).to_bits(), i);
                if best.is_none_or(|old| key < old) {
                    best = Some(key)
                }
            });
            if let Some((_, i)) = best
                && e.points[i].distance(p) < span * radius
            {
                return Some(i);
            }
        }
        None
    }
    pub(super) fn ready(&self) -> bool {
        !self.world.is_empty()
    }
    pub(super) fn counts(&self) -> Option<[usize; 16]> {
        self.counts
    }
    pub(super) fn invalidate(&mut self) {
        self.counts = None;
        self.mask_key = None;
    }
}
impl Workspace {
    pub(super) fn overlay_base(&self) -> Option<Vec<u8>> {
        (self.current_view() && self.stroke.is_none() && self.controls.overlay_only)
            .then(|| self.cache.pixels.clone())
    }
    pub(super) fn current_view(&self) -> bool {
        if self.gpu.is_none() && !self.main.ready {
            return false;
        }
        self.cache
            .view
            .as_ref()
            .is_some_and(|(k, v)| *k == self.camera_key() && v == &self.visible)
    }
    pub(super) fn resize_grid(&mut self, side: u32) {
        if self.gpu.as_ref().unwrap().side == side {
            return;
        }
        self.gpu.as_mut().unwrap().resize(side);
        self.depth.resize((side * side) as usize, 0.);
        self.cache.view = None;
        self.controls.overlay_only = false;
        self.dirty = true;
    }
    fn camera_key(&self) -> [f32; 5] {
        [self.yaw, self.pitch, self.zoom, self.pan[0], self.pan[1]]
    }
    pub(super) fn rebuild_projection(&mut self) {
        self.cache.view = None;
        let vertices = self
            .e
            .points
            .iter()
            .map(|&p| {
                let q = self.project(p);
                [q.x, q.y, q.z, 0., 0., 0.]
            })
            .collect::<Vec<_>>();
        self.cache_frame(&vertices, &[]);
    }
    pub(super) fn cache_frame(&mut self, vertices: &[[f32; 6]], pixels: &[u8]) {
        let camera = self.camera_key();
        let cache = &mut self.cache;
        cache.counts = None;
        cache.changed.clear();
        // Keep a clean model image for moving the overlay without a GPU round trip.
        cache.pixels.clear();
        cache.pixels.extend_from_slice(pixels);
        if cache.world.is_empty() {
            for (i, &p) in self.e.points.iter().enumerate() {
                cache
                    .world
                    .entry((p / (self.span / 32.)).floor().as_ivec3())
                    .or_default()
                    .push(i);
            }
            cache.faces.resize_with(vertices.len(), Vec::new);
            for (j, t) in self.e.indices.chunks_exact(3).enumerate() {
                for &i in t {
                    cache.faces[i as usize].push(j)
                }
            }
        }
        if !cache
            .view
            .as_ref()
            .is_some_and(|(k, v)| *k == camera && v == &self.visible)
        {
            cache.view = Some((camera, self.visible.clone()));
            cache.visibility.clear();
            cache.visibility.resize(vertices.len(), None);
            cache.projected.clear();
            cache.tiles.resize_with((GRID * GRID) as usize, Vec::new);
            for ids in &mut cache.tiles {
                ids.clear()
            }
            for (i, v) in vertices.iter().enumerate() {
                let p = Vec3::new(v[0], v[1], v[2]);
                cache.projected.push(p);
                if self.visible[self.e.owner[i]] && p.x >= -1. && p.x < 1. && p.y > -1. && p.y <= 1.
                {
                    let t = tile(p.truncate());
                    cache.tiles[(t.y * GRID + t.x) as usize].push(i);
                }
            }
        }
        self.cache.counts = Some(self.counts());
    }
    pub(super) fn masks(&mut self, i: usize) {
        let label = self.label;
        let record = &self.e.record;
        // For empty or evenly split targets the start side breaks the tie.
        let active = self.ring.as_ref().filter(|_| self.controls.attached);
        let ring = active.map(|r| {
            let lateral = self.mirror && r.lateral(record.symmetry);
            (
                r.center,
                r.normal,
                lateral,
                (r.fence_point(self.e.points[i], record.symmetry, lateral)
                    - Vec3::from_array(r.center))
                .dot(Vec3::from_array(r.normal))
                    >= 0.,
            )
        });
        let x = record.symmetry;
        if self.cache.mask_key.as_ref().is_some_and(|k| {
            k.ring == ring
                && k.label == label
                && k.mirror == self.mirror
                && k.symmetry == x
                && k.body == record.body
                && k.visible == self.visible
                && k.labels == record.labels
        }) {
            return;
        }
        self.gesture.mask = self
            .e
            .brush_mask(label, active, &self.visible, i, self.mirror);
        self.cache.mask_key = Some(MaskKey {
            ring,
            label,
            mirror: self.mirror,
            symmetry: x,
            body: record.body.clone(),
            visible: self.visible.clone(),
            labels: record.labels.clone(),
        });
    }
    // When a vertex projects onto background, look for a visible incident face within
    // one pixel. Never accept a neighbouring depth from an unrelated surface.
    fn surface_vertex(&self, i: usize) -> bool {
        let q = self.cache.projected[i];
        let Some(k) = self.pixel(q) else { return false };
        if self.depth[k] > 0.
            && (self.depth[k] - q.z).abs() < if self.gpu.is_none() { 0.0000006 } else { 0.003 }
        {
            return true;
        }
        let [n, h] = self.grid_size();
        let x = k as i32 % n;
        let y = k as i32 / n;
        for &face in &self.cache.faces[i] {
            let t = &self.e.indices[face * 3..face * 3 + 3];
            let [a, b, c] = [t[0], t[1], t[2]].map(|v| self.cache.projected[v as usize]);
            let ab = (b - a).truncate();
            let ac = (c - a).truncate();
            let det = ab.perp_dot(ac);
            if det.abs() < 1e-12 {
                continue;
            }
            for py in (y - 1).max(0)..=(y + 1).min(h - 1) {
                for px in (x - 1).max(0)..=(x + 1).min(n - 1) {
                    let z = self.depth[(py * n + px) as usize];
                    if z <= 0. {
                        continue;
                    }
                    let d = Vec2::new(
                        (2 * px + 1) as f32 / n as f32 - 1.,
                        1. - (2 * py + 1) as f32 / h as f32,
                    ) - a.truncate();
                    let u = d.perp_dot(ac) / det;
                    let v = ab.perp_dot(d) / det;
                    if u >= 0.
                        && v >= 0.
                        && u + v <= 1.
                        && (z - (a.z + (b.z - a.z) * u + (c.z - a.z) * v)).abs()
                            < if self.gpu.is_none() {
                                0.0000006
                            } else {
                                0.00002
                            }
                    {
                        return true;
                    }
                }
            }
        }
        false
    }
    #[cfg(test)]
    pub(super) fn legacy_visibility(&mut self, legacy: bool) {
        self.cache.legacy = legacy;
        for (i, &p) in self.cache.projected.iter().enumerate() {
            self.cache.visibility[i] = legacy.then(|| {
                self.pixel(p)
                    .is_some_and(|k| (self.depth[k] - p.z).abs() < 0.003)
            });
        }
    }
    pub(super) fn brush_seed(&self, xy: [f32; 2]) -> Option<usize> {
        if let Some(i) = self.hit(xy).filter(|&i| self.e.selected(i)) {
            return Some(i);
        }
        #[cfg(test)]
        if self.cache.legacy {
            return None;
        }
        let center = Vec2::from_array(xy);
        let scale = self.screen_scale();
        let radius = self.brush * 2. / scale.y;
        let lo = tile(center - radius * scale.y / scale);
        let hi = tile(center + radius * scale.y / scale);
        let mut nearest = None;
        let mut best = radius * radius;
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                for &i in &self.cache.tiles[(y * GRID + x) as usize] {
                    let d = ((self.cache.projected[i].truncate() - center) * scale / scale.y)
                        .length_squared();
                    if d < best
                        && self.e.selected(i)
                        && !self.region_hidden(i)
                        && self.visible[self.e.owner[i]]
                        && self.surface_vertex(i)
                    {
                        nearest = Some(i);
                        best = d;
                    }
                }
            }
        }
        nearest
    }
    pub(super) fn paint(&mut self, xy: [f32; 2]) {
        let scale = self.screen_scale();
        let radius = self.brush * 2. / scale.y;
        let target = Vec2::from_array(xy);
        let mut ids = std::mem::take(&mut self.cache.candidates);
        ids.clear();
        let lo = tile(target - radius * scale.y / scale);
        let hi = tile(target + radius * scale.y / scale);
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                ids.extend_from_slice(&self.cache.tiles[(y * GRID + x) as usize]);
            }
        }
        let direct = ids.len();
        let mut world_radius = radius * self.span / (1.8 * self.zoom);
        let mirror = if self.mirror {
            self.brush_seed(xy).map(|i| {
                let mut p = self.e.points[i];
                if self.gpu.is_none() {
                    let z = self.cache.projected[i].z;
                    world_radius = self
                        .main
                        .unproject([0., radius], z)
                        .distance(self.main.unproject([0., 0.], z));
                }
                if p.x != self.e.record.symmetry {
                    self.gesture.last_left = Some(p.x > self.e.record.symmetry);
                }
                // A brush overlapping the silhouette must not slide its mirrored centre onto the mesh.
                if self
                    .pixel(Vec3::new(xy[0], xy[1], 0.))
                    .is_none_or(|k| self.depth[k] <= 0.)
                {
                    let delta = target - self.cache.projected[i].truncate();
                    if self.gpu.is_none() {
                        p = self.main.unproject(xy, self.cache.projected[i].z);
                    } else {
                        p += self.rotation_for_drag(delta.x, delta.y);
                    }
                }
                p.x = 2. * self.e.record.symmetry - p.x;
                self.cache
                    .nearby(p, world_radius, self.span, |j| ids.push(j));
                p
            })
        } else {
            None
        };
        for (j, &i) in ids.iter().enumerate() {
            if !self.e.selected(i) || !self.visible[self.e.owner[i]] || self.region_hidden(i) {
                continue;
            }
            let q = self.cache.projected[i];
            let primary = self.gesture.mask[i]
                && ((q.truncate() - target) * scale / scale.y).length() < radius
                && self.cache.visibility[i].unwrap_or_else(|| {
                    let visible = self.surface_vertex(i);
                    self.cache.visibility[i] = Some(visible);
                    visible
                });
            if !primary
                && !(j >= direct
                    && self.gesture.mask[i]
                    && mirror.is_some_and(|m| m.distance(self.e.points[i]) < world_radius))
            {
                continue;
            }
            let old = self.e.record.labels[i];
            let id = if self.mirror {
                side_label(
                    self.label,
                    self.e.points[i].x - self.e.record.symmetry,
                    old,
                    self.gesture.last_left,
                )
            } else {
                self.label
            };
            if self.hidden_regions & BodyRegion::ROWS[id as usize - 1].0.bit() != 0 || old == id {
                continue;
            }
            self.e.record.labels[i] = id;
            if let Some(counts) = &mut self.cache.counts {
                counts[old as usize] -= 1;
                counts[id as usize] += 1;
            }
            if self.gpu.is_some() {
                self.cache.changed.extend_from_slice(&self.cache.faces[i]);
            }
            self.dirty = true;
        }
        self.cache.candidates = ids;
    }
    // Flash only the displayed copy. Brush patches always start from the original palette.
    pub(super) fn flash_pixels(&self, pixels: &mut [u8]) {
        for (part, mesh) in self.e.parts.iter().enumerate() {
            if !self.visible[part] || !self.e.record.body[part] {
                continue;
            }
            for tri in self.e.indices[mesh.index_start..mesh.index_start + mesh.index_count]
                .chunks_exact(3)
            {
                let ids = [tri[0], tri[1], tri[2]].map(|i| i as usize);
                let labels = ids.map(|i| self.e.record.labels[i]);
                if !labels.iter().any(|&id| paired(id, self.label, self.mirror)) {
                    continue;
                }
                patch(
                    self.gpu.as_ref().unwrap().side,
                    pixels,
                    &self.depth,
                    ids.map(|i| self.cache.projected[i]),
                    labels.map(|id| {
                        Vec3::from_array(region_color(id, self.label, true, self.mirror))
                    }),
                );
            }
        }
    }
    pub(super) fn preview(&mut self) -> Option<Vec<u8>> {
        if self.stroke.is_none()
            || !self
                .cache
                .view
                .as_ref()
                .is_some_and(|(k, v)| *k == self.camera_key() && v == &self.visible)
        {
            return None;
        }
        let cache = &mut self.cache;
        cache.changed.sort_unstable();
        cache.changed.dedup();
        for j in cache.changed.drain(..) {
            let tri = &self.e.indices[j * 3..j * 3 + 3];
            let ids = [tri[0], tri[1], tri[2]].map(|i| i as usize);
            let colors = ids.map(|i| Vec3::from_array(color(self.e.record.labels[i])));
            patch(
                self.gpu.as_ref().unwrap().side,
                &mut cache.pixels,
                &self.depth,
                ids.map(|i| cache.projected[i]),
                colors,
            );
        }
        Some(cache.pixels.clone())
    }
}
fn patch(side: u32, pixels: &mut [u8], depth: &[f32], p: [Vec3; 3], colors: [Vec3; 3]) {
    let [a, b, c] = p.map(|q| Vec2::new(1. + q.x, 1. - q.y) * (side as f32 * 0.5));
    let ab = b - a;
    let ac = c - a;
    let det = ab.perp_dot(ac);
    if det.abs() < 1e-7 {
        return;
    }
    let lo = a.min(b).min(c).max(Vec2::ZERO).as_uvec2();
    let hi = a
        .max(b)
        .max(c)
        .ceil()
        .min(Vec2::splat(side as f32))
        .as_uvec2();
    let normal = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
    let light = 0.54 + 0.46 * normal.dot(Vec3::new(-0.25, 0.35, 1.).normalize()).abs();
    for y in lo.y..hi.y {
        for x in lo.x..hi.x {
            let d = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - a;
            let u = d.perp_dot(ac) / det;
            let v = ab.perp_dot(d) / det;
            let w = 1. - u - v;
            if w < 0. || u < 0. || v < 0. {
                continue;
            }
            let k = (y * side + x) as usize;
            if depth[k] <= 0. || (depth[k] - (p[0].z * w + p[1].z * u + p[2].z * v)).abs() > 0.00002
            {
                continue;
            }
            // Match the WGSL vote. Equal labels pool their barycentric coverage.
            let [a, b, c] = colors;
            let rgb = if a == b {
                if v > 0.5 { c } else { a }
            } else if a == c {
                if u > 0.5 { b } else { a }
            } else if b == c {
                if w >= 0.5 { a } else { b }
            } else if w >= u && w >= v {
                a
            } else if u >= v {
                b
            } else {
                c
            };
            // Preserve the supersampled silhouette during local updates.
            let alpha = pixels[k * 4 + 3];
            let [r, g, b] = (rgb * (light * alpha as f32)).round().to_array();
            pixels[k * 4..k * 4 + 4].copy_from_slice(&[b as u8, g as u8, r as u8, alpha]);
        }
    }
}
