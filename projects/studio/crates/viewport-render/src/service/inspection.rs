//! Skin diagnostics. CPU intersection runs only on a requested, GPU-visible body part.
use super::{CameraState, GpuRenderer, Mutex, PoseState, SharedRigHandle};
use glam::{Mat4, Vec3};
use model_core::{
    loader::{MeshPart, Vertex},
    pose,
};
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u32)]
pub enum SkinView {
    #[default]
    Selection = 0,
    Weight = 1,
    Dominant = 2,
    Stretch = 3,
    Off = 4,
}

#[derive(Default)]
pub(super) struct Inspection {
    mode: AtomicU32,
    result: Mutex<Option<(u64, Option<VertexSample>)>>,
}

#[derive(Clone, Debug)]
pub struct VertexSample {
    pub vertex: usize,
    pub triangle: usize,
    pub part: String,
    pub stretch: Option<f32>,
    pub influences: Vec<(String, f32)>,
}

#[derive(Default, Clone, Debug)]
pub struct BoneStats {
    pub affected: usize,
    pub dominant: usize,
    pub peak: f32,
    pub sum: f64,
}

/// 一个顶点的最终影响槽：whole-skeleton 关节下标 + 对应权重（和为 1）。
///
/// 权重涂抹只改这 32 字节，顶点的位置/法线/UV/贴图保持原样。
pub type Slots = ([u32; 4], [f32; 4]);

/// Use the actual uploaded slots, including eyelid bands added after palette solving.
pub(crate) fn body_slots(parts: &[MeshPart], vertices: &[Vertex]) -> Vec<Slots> {
    parts
        .iter()
        .filter(|p| p.is_body)
        .flat_map(|p| &vertices[p.vertex_start..p.vertex_start + p.vertex_count])
        .map(|v| (v.joints, v.weights))
        .collect()
}

fn merged((ids, weights): Slots) -> impl Iterator<Item = (usize, f32)> {
    (0..4).filter_map(move |i| {
        if ids[..i].contains(&ids[i]) {
            return None;
        }
        let value = (i..4)
            .filter(|&j| ids[j] == ids[i])
            .map(|j| weights[j])
            .sum::<f32>();
        (value > 0.).then_some((ids[i] as usize, value))
    })
}

fn influences(row: Slots, full: Option<&[(usize, f32)]>) -> impl Iterator<Item = (usize, f32)> + '_ {
    full.into_iter().flatten().copied().chain(merged(row).filter(move |_| full.is_none()))
}

pub(super) fn statistics(rows: &[Slots], count: usize, skin: Option<&crate::backend::full_skin::PreviewSkin>) -> Vec<BoneStats> {
    let mut stats = vec![BoneStats::default(); count];
    for (body, &row) in rows.iter().enumerate() {
        let mut top = None;
        for (i, w) in influences(row, skin.and_then(|s| s.row(body, row))).filter(|(_, w)| *w > 1e-6) {
            if let Some(stat) = stats.get_mut(i) {
                stat.affected += 1;
                stat.sum += w as f64;
                stat.peak = stat.peak.max(w);
                if top.is_none_or(|(_, max)| w > max) {
                    top = Some((i, w));
                }
            }
        }
        if let Some((i, _)) = top {
            stats[i].dominant += 1;
        }
    }
    stats
}

impl SharedRigHandle {
    pub fn skin_view(&self) -> SkinView {
        match self.inspection.mode.load(Ordering::Relaxed) {
            1 => SkinView::Weight,
            2 => SkinView::Dominant,
            3 => SkinView::Stretch,
            4 => SkinView::Off,
            _ => SkinView::Selection,
        }
    }
    pub fn set_skin_view(&self, mode: SkinView) {
        self.inspection.mode.store(mode as u32, Ordering::Relaxed);
    }
    pub(super) fn publish_vertex(&self, seq: u64, sample: Option<VertexSample>) {
        if let Ok(mut result) = self.inspection.result.lock() {
            *result = Some((seq, sample));
        }
    }
    pub fn vertex_sample(&self, seq: u64) -> Option<VertexSample> {
        let result = self.inspection.result.lock().ok()?;
        result.as_ref().filter(|(id, _)| *id == seq)?.1.clone()
    }
    pub fn clear_vertex_sample(&self) {
        if let Ok(mut result) = self.inspection.result.lock() {
            *result = None;
        }
    }
}

impl VertexSample {
    pub fn face_intersection(
        vp: Mat4,
        pixel: (u32, u32),
        size: (u32, u32),
    ) -> impl Fn([Vec3; 3]) -> Option<(f32, usize)> {
        let (o, d) = ray(vp, pixel, size);
        move |points| visible_intersection(o, d, points, [false; 3])
    }
}
fn ray(vp: Mat4, pixel: (u32, u32), size: (u32, u32)) -> (Vec3, Vec3) {
    let inv = vp.inverse();
    let at = |z| {
        let scene = inv.project_point3(Vec3::new(
            (pixel.0 as f32 + 0.5) * 2. / size.0 as f32 - 1.,
            1. - (pixel.1 as f32 + 0.5) * 2. / size.1 as f32,
            z,
        ));
        Vec3::new(scene.x, -scene.z, scene.y)
    };
    let start = at(0.);
    (start, at(1.) - start)
}

#[cfg(test)]
fn intersection(origin: Vec3, dir: Vec3, points: [Vec3; 3]) -> Option<(f32, usize)> {
    visible_intersection(origin, dir, points, [false; 3])
}

fn visible_intersection(
    origin: Vec3,
    dir: Vec3,
    [a, b, c]: [Vec3; 3],
    hidden: [bool; 3],
) -> Option<(f32, usize)> {
    if hidden == [true; 3] {
        return None;
    }
    let (e, f) = (b - a, c - a);
    let h = dir.cross(f);
    let det = e.dot(h);
    if det.abs() <= 1e-7 * e.length() * h.length() {
        return None;
    }
    let offset = origin - a;
    let u = offset.dot(h) / det;
    let q = offset.cross(e);
    let v = dir.dot(q) / det;
    let t = f.dot(q) / det;
    if u < 0. || v < 0. || u + v > 1. || !(0.0..=1.0).contains(&t) {
        return None;
    }
    // Match vs_triangle's perspective-correct dominant-colour boundary and tie order.
    let a_weight = 1. - u - v;
    if hidden != [false; 3] {
        let weights = [a_weight, u, v];
        let covered: f32 = (0..3).filter(|&i| hidden[i]).map(|i| weights[i]).sum();
        if covered >= 0.5 {
            return None;
        }
        let corner = (0..3)
            .rev()
            .filter(|&i| !hidden[i])
            .max_by(|&i, &j| weights[i].total_cmp(&weights[j]))?;
        return Some((t, corner));
    }
    let corner = if v > u.max(a_weight) {
        2
    } else if u > a_weight {
        1
    } else {
        0
    };
    Some((t, corner))
}

fn stretch(rest: [Vec3; 3], posed: [Vec3; 3]) -> Option<f32> {
    if (rest[1] - rest[0])
        .cross(rest[2] - rest[0])
        .length_squared()
        == 0.
    {
        return None;
    }
    Some(
        (0..3)
            .map(|i| {
                let j = (i + 1) % 3;
                posed[i].distance(posed[j]) / rest[i].distance(rest[j])
            })
            .fold(0., f32::max),
    )
}

// Match the shader's pre-skin CSR position channel. Other channels encode
// normal or lid data and are not spatial offsets.
fn position(r: &GpuRenderer, gpu: usize, body: usize, joints: &crate::backend::JointsUniform) -> Vec3 {
    let mut p = r.body_mesh.positions[body];
    if let Some(m) = r.morph_runtime.as_ref()
        && let Some(span) = m.offsets.get(gpu..=gpu + 1)
    {
        for &[x, y, z, id] in &m.entries[span[0] as usize..span[1] as usize] {
            if id < 256.
                && let Some(&w) = r.morph_weights().get(id as usize)
            {
                p += Vec3::new(x, y, z) * w;
            }
        }
    }
    let row = r.body_slots[body];
    joints.position(p, influences(row, r.full_skin.row(body, row)))
}

pub(super) fn sample(
    r: &GpuRenderer,
    pose: &PoseState,
    camera: CameraState,
    aspect: f32,
    pixel: (u32, u32),
    part_id: u32,
) -> Option<VertexSample> {
    if part_id == 0 || r.sculpt_active {
        return None;
    }
    let part_name = &r.components().get(part_id as usize)?.name;
    let vp = crate::camera::compute_view_projection_aspect(camera, r.center, r.radius, aspect);
    let (o, d) = ray(vp, pixel, (r.width, r.height));
    let bind = pose::RigBind::build(&r.skeleton);
    let matrices = pose::compute_joint_matrices(&bind, pose);
    let joints = crate::backend::JointsUniform::for_pose(&bind, &matrices);
    if r.body_slots.len() != r.body_mesh.positions.len() {
        return None;
    }
    let (mut base, mut start) = (0, 0);
    let mut best = None;
    let mut closest = f32::INFINITY;
    for part in r.parts().iter().filter(|p| p.is_body) {
        let end = start + part.index_count / 3;
        if part.node == *part_name {
            let posed: Vec<_> = (0..part.vertex_count)
                .map(|i| position(r, part.vertex_start + i, base + i, &joints))
                .collect();
            for (i, tri) in r.body_mesh.triangles.get(start..end)?.iter().enumerate() {
                let ids = tri.map(|v| v as usize);
                if ids.iter().any(|v| !(base..base + posed.len()).contains(v)) {
                    continue;
                }
                let points = ids.map(|v| posed[v - base]);
                let hidden = ids.map(|v| {
                    r.region_bits
                        .get(v)
                        .is_some_and(|bit| bit & r.region_masks[0] != 0)
                });
                if let Some((t, corner)) = visible_intersection(o, d, points, hidden)
                    && t < closest
                {
                    closest = t;
                    best = Some((
                        ids[corner],
                        start + i,
                        stretch(ids.map(|v| r.body_mesh.positions[v]), points),
                    ));
                }
            }
        }
        base += part.vertex_count;
        start = end;
    }
    let (vertex, triangle, stretch) = best?;
    let mut influences: Vec<_> = influences(r.body_slots[vertex], r.full_skin.row(vertex, r.body_slots[vertex]))
        .map(|(bone, w)| (bind.names[bone].clone(), w))
        .collect();
    influences.sort_by(|a, b| b.1.total_cmp(&a.1));
    Some(VertexSample {
        vertex,
        triangle,
        part: part_name.clone(),
        stretch,
        influences,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skin_statistics_include_secondary_and_merge_duplicate_slots() {
        let stats = statistics(
            &[
                ([2, 1, 2, 0], [0.4, 0.35, 0.25, 0.]),
                ([1, 0, 0, 0], [1., 0., 0., 0.]),
            ],
            3, None,
        );
        assert_eq!(stats[0].affected, 0);
        assert_eq!((stats[1].affected, stats[1].dominant), (2, 1));
        assert_eq!((stats[2].affected, stats[2].dominant), (1, 1));
        assert!((stats[2].peak - 0.65).abs() < 1e-6);
    }

    #[test]
    #[ignore = "requires GPU and both local characters"]
    fn skin_pick_visible_body_on_both_models() -> anyhow::Result<()> {
        for name in ["nren-12_preview.glb", "role-1_export.glb"] {
            let path = std::path::Path::new("../../../../workspace/characters").join(name);
            let mut r = pollster::block_on(GpuRenderer::new_with_size(&path, 384, 384))?;
            let cam = CameraState {
                orthographic: false,
                yaw: 0.,
                pitch: 0.12,
                zoom: 0.8,
                pan_x: 0.,
                pan_y: 0.,
            };
            let mut pose = PoseState::rest(crate::config::RUNTIME_JOINT_CAPACITY);
            let bind = pose::RigBind::build(&r.skeleton);
            pose.set_axis_rotation(bind.bone_index("arm_stretch.l").unwrap(), 2, 85.);
            r.set_skin_view(3);
            // Centre samples can land on clothing. Verify occluders first, then isolate the body.
            let vp = crate::camera::compute_view_projection_aspect(cam, r.center, r.radius, 1.);
            let project = |name: &str| {
                let v = bind.bone_head(bind.bone_index(name).unwrap());
                let (x, y, _) =
                    crate::camera::project_to_screen_size(Vec3::new(v.x, v.z, -v.y), vp, 384, 384)
                        .unwrap();
                (x as u32, y as u32)
            };
            let pixels = [
                project("spine_01.x"),
                project("spine_02.x"),
                project("spine_03.x"),
                (0, 0),
            ];
            let body: std::collections::HashSet<_> = r
                .parts()
                .iter()
                .filter(|p| p.is_body)
                .map(|p| p.node.clone())
                .collect();
            let original = r.render_interactive(cam, &pose, None, None, Some(&pixels), None)?;
            for (pixel, id) in pixels.into_iter().zip(original.pick_ids.unwrap()) {
                if !body.contains(&r.components()[id as usize].name) {
                    assert!(sample(&r, &pose, cam, 1., pixel, id).is_none());
                }
            }
            r.set_visible_parts(&|name, _| body.contains(name));
            let frame = r.render_interactive(cam, &pose, None, None, Some(&pixels), None)?;
            r.set_region_masks(1 << 31, 0);
            let colored = r.render_interactive(cam, &pose, None, None, Some(&pixels), None)?;
            assert_eq!(colored.pick_ids, frame.pick_ids);
            assert!(
                colored.color != frame.color,
                "{name}: missing region colors"
            );
            r.set_region_masks(0, 0);
            let normal = r.render_interactive(cam, &pose, None, None, Some(&pixels), None)?;
            assert!(
                normal.color == frame.color,
                "{name}: material did not restore"
            );
            let ids = frame.pick_ids.unwrap();
            let mut hits = 0;
            for (pixel, id) in pixels.into_iter().zip(ids) {
                let hit = sample(&r, &pose, cam, 1., pixel, id);
                if id == 0 {
                    assert!(hit.is_none());
                    continue;
                }
                if let Some(v) = hit {
                    assert!(r.body_mesh.triangles[v.triangle].contains(&(v.vertex as u32)));
                    assert!((v.influences.iter().map(|v| v.1).sum::<f32>() - 1.).abs() < 1e-4);
                    assert!(v.stretch.is_some_and(f32::is_finite));
                    assert!(
                        v.influences
                            .iter()
                            .all(|(bone, _)| bind.bone_index(bone).is_some())
                    );
                    hits += 1;
                }
            }
            eprintln!("{name} body hits={hits}");
            assert!(hits > 0);
            let all = r.region_bits.iter().fold(0, |mask, bit| mask | bit);
            assert_ne!(all, 0);
            r.set_region_masks(all, 0);
            let masked = r.render_interactive(cam, &pose, None, None, Some(&pixels), None)?;
            assert!(masked.pick_ids.unwrap().iter().all(|&id| id == 0));
            r.set_region_masks(0, all);
            let restored = r.render_interactive(cam, &pose, None, None, Some(&pixels), None)?;
            assert!(restored.pick_ids.unwrap().iter().any(|&id| id != 0));
            r.set_visible_parts(&|_, _| false);
            let hidden = r.render_interactive(cam, &pose, None, None, Some(&pixels), None)?;
            assert!(hidden.pick_ids.unwrap().iter().all(|&id| id == 0));
        }
        Ok(())
    }
    #[test]
    fn skin_pick_uses_dominant_barycentric_corner_and_corresponding_edges() {
        let tri = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let p = Vec3::new(0.8, 0.1, 1.);
        assert_eq!(intersection(p, -2. * Vec3::Z, tri), Some((0.5, 1)));
        assert!(intersection(p, Vec3::Z, tri).is_none());
        assert!(intersection(Vec3::ONE, -Vec3::Z, tri).is_none());
        assert_eq!(stretch(tri, [Vec3::ZERO, 2. * Vec3::X, Vec3::Y]), Some(2.));
        assert_eq!(stretch([Vec3::ZERO; 3], tri), None);
    }
    #[test]
    fn skin_modes_and_pick_sequence_are_shared() {
        let h = SharedRigHandle::new();
        let copy = h.clone();
        h.set_skin_view(SkinView::Stretch);
        assert_eq!(copy.skin_view(), SkinView::Stretch);
        h.publish_vertex(
            2,
            Some(VertexSample {
                vertex: 3,
                triangle: 2,
                part: "body".into(),
                stretch: Some(1.),
                influences: vec![],
            }),
        );
        assert!(copy.vertex_sample(1).is_none());
        assert_eq!(copy.vertex_sample(2).unwrap().vertex, 3);
        h.clear_vertex_sample();
        assert!(copy.vertex_sample(2).is_none());
    }
}
