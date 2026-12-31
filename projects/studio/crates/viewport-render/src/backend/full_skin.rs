//! Variable-length ARP rows. The original vertex layout remains the editable/export view.
use super::*;
use model_core::loader::FullSkin;
use wgpu::util::DeviceExt;

type Slots = ([u32; 4], [f32; 4]);

pub(crate) struct PreviewSkin {
    pub(super) buffer: wgpu::Buffer,
    pub(super) baseline: Vec<Slots>,
    pub(super) rows: FullSkin,
    pub(super) diagnostic: Vec<([f32; 3], Slots)>,
    originals: std::collections::BTreeMap<usize, (Slots, u32)>,
}

pub(super) fn entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 2,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl PreviewSkin {
    pub(super) fn new(
        device: &wgpu::Device,
        parts: &[MeshPart],
        vertices: &[Vertex],
        rows: FullSkin,
    ) -> Result<Self> {
        // One pointer per GPU vertex, then [count, joint, weight bits, ...]. Zero selects vertex slots.
        let mut words = vec![0u32; vertices.len().max(1)];
        let mut originals = std::collections::BTreeMap::new();
        let mut base = 0;
        for part in parts.iter().filter(|p| p.is_body) {
            for (&body, row) in rows.range(base..base + part.vertex_count) {
                let gpu = part.vertex_start + (body - base);
                let v = &vertices[gpu];
                let offset = u32::try_from(words.len())?;
                originals.insert(body, ((v.joints, v.weights), offset));
                words[gpu] = offset;
                words.push(row.len() as u32);
                for &(joint, weight) in row {
                    words.extend([joint as u32, weight.to_bits()]);
                }
            }
            base += part.vertex_count;
        }
        // Auto attachments are keyed by body count + absolute GPU index.
        for (&key, row) in rows.range(base..) {
            let gpu = key - base;
            anyhow::ensure!(gpu < vertices.len() && words[gpu] == 0, "挂件权重顶点无效");
            words[gpu] = u32::try_from(words.len())?;
            words.push(row.len() as u32);
            for &(joint, weight) in row {
                words.extend([joint as u32, weight.to_bits()]);
            }
        }
        anyhow::ensure!(
            originals.len() == rows.range(..base).count(),
            "ARP 完整权重与身体顶点不匹配"
        );
        anyhow::ensure!(
            words.len() * 4 <= device.limits().max_storage_buffer_binding_size as usize,
            "ARP 完整权重超过 GPU 缓冲区容量"
        );
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ARP full skin"),
            contents: bytemuck::cast_slice(&words),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        Ok(Self {
            baseline: crate::service::inspection::body_slots(parts, vertices),
            diagnostic: vertices
                .iter()
                .map(|v| (v.position, (v.joints, v.weights)))
                .collect(),
            buffer,
            rows,
            originals,
        })
    }

    pub(super) fn group(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        joints: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("character-preview-joints-group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: joints.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.buffer.as_entire_binding(),
                },
            ],
        })
    }

    pub(crate) fn row(&self, body: usize, slots: Slots) -> Option<&[(usize, f32)]> {
        let (original, _) = self.originals.get(&body)?;
        (slots == *original).then(|| self.rows[&body].as_slice())
    }

    // Brush edits temporarily override just the touched row. Undo restores the full row.
    pub(super) fn sync(&self, queue: &wgpu::Queue, body: usize, gpu: usize, slots: Slots) {
        if let Some(&(original, offset)) = self.originals.get(&body) {
            let value = if slots == original { offset } else { 0 };
            queue.write_buffer(&self.buffer, gpu as u64 * 4, bytemuck::bytes_of(&value));
        }
    }
}

#[test]
#[ignore = "requires isolated Petite workspace and GPU"]
fn petite_arm_gpu() -> Result<()> {
    arm_comparison(false)
}

#[test]
#[ignore = "requires isolated ARP workspace and GPU"]
fn volume_arm_gpu() -> Result<()> {
    arm_comparison(true)
}

#[cfg(test)]
fn arm_comparison(volume: bool) -> Result<()> {
    use glam::Vec3;
    use model_core::pose::{PoseState, controller_by_id, solve_two_bone_ik};
    let path = model_core::runtime::test_model_path()?;
    let mut r = pollster::block_on(GpuRenderer::new_with_size(&path, 1280, 1280))?;
    if volume {
        assert!(!r.full_skin.originals.is_empty());
    } else {
        assert_eq!(r.full_skin.originals.len(), 5669);
        assert!(r.full_skin.rows.len() > r.full_skin.originals.len());
    }
    r.set_hidden_bones(&r.rig_bind.names.iter().cloned().collect());
    r.set_skin_view(4);
    let camera = CameraState {
        orthographic: true,
        yaw: 0.,
        pitch: 0.,
        zoom: 1.,
        pan_x: 0.,
        pan_y: 0.,
    };
    let mut pose = PoseState::rest(r.rig_bind.bone_count());
    for (id, axis) in [("hand_l", Vec3::X), ("hand_r", -Vec3::X)] {
        let chain = controller_by_id(id).unwrap().ik_chain.unwrap();
        let bind = &r.rig_bind;
        let [a, b, c] = chain.map(|name| bind.bone_head(bind.bone_index(name).unwrap()));
        solve_two_bone_ik(
            bind,
            &mut pose,
            chain,
            a + axis * (a.distance(b) + b.distance(c)),
            Vec3::Y,
        );
    }
    let draw = |r: &mut GpuRenderer| -> Result<Vec<u8>> {
        Ok(r.render_interactive(camera, &pose, None, None, None, None)?
            .color)
    };
    let full = draw(&mut r)?;
    let labels = if volume {
        let mats = model_core::pose::compute_joint_matrices(&r.rig_bind, &pose);
        let linear = JointsUniform::palette(&mats, false);
        r.queue
            .write_buffer(&r.joints_buffer, 0, bytemuck::bytes_of(&linear));
        ["dqs.png", "lbs.png"]
    } else {
        let count = r.vertex_buffer.size() as usize / std::mem::size_of::<Vertex>();
        r.queue
            .write_buffer(&r.full_skin.buffer, 0, &vec![0u8; count * 4]);
        ["full.png", "four.png"]
    };
    let four = draw(&mut r)?;
    let changed = full
        .chunks_exact(4)
        .zip(four.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    eprintln!("{labels:?}: {changed} changed pixels");
    assert!(changed > 0);
    if let Some(dir) = std::env::var_os("ARP_POSE_AUDIT_DIR") {
        for (name, mut pixels) in labels.into_iter().zip([full, four]) {
            for px in pixels.chunks_exact_mut(4) {
                px.swap(0, 2);
                px[3] = 255;
            }
            image::save_buffer(
                std::path::Path::new(&dir).join(name),
                &pixels,
                1280,
                1280,
                image::ColorType::Rgba8,
            )?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires isolated Petite workspace and GPU"]
fn petite_pose_sweep() -> Result<()> {
    use glam::{Mat3, Vec3};
    use model_core::pose::{
        PoseState, compute_joint_matrices, controller_by_id, solve_two_bone_ik,
    };
    let path = model_core::runtime::test_model_path()?;
    let out = std::path::PathBuf::from(std::env::var("ARP_POSE_AUDIT_DIR")?);
    let mut r = pollster::block_on(GpuRenderer::new_with_size(&path, 1280, 1280))?;
    assert_eq!(r.full_skin.originals.len(), 5669);
    r.set_hidden_bones(&r.rig_bind.names.iter().cloned().collect());
    r.set_skin_view(4);
    for (name, x, forward, up, drop) in [
        ("rest", 0., 0., 0., 0.),
        ("lateral", 1., 0., 0., 0.),
        ("diagonal", 0.707, 0., 0.707, 0.),
        ("overhead", 0.12, 0., 0.992, 0.),
        ("forward", 0., 1., 0., 0.),
        ("elbow", 0.18, 0.48, -0.31, 0.),
        ("squat", 0., 0.97, 0., 0.32),
    ] {
        let bind = &r.rig_bind;
        let mut pose = PoseState::rest(bind.bone_count());
        let chain = |id| controller_by_id(id).unwrap().ik_chain.unwrap();
        let heads = |id| chain(id).map(|n| bind.bone_head(bind.bone_index(n).unwrap()));
        let [hip, knee, ankle] = heads("foot_l");
        let shift = Vec3::new(0., drop * 0.4, -drop) * (hip.distance(knee) + knee.distance(ankle));
        if drop > 0. {
            pose.apply_arp_cog(bind, shift, Mat3::IDENTITY);
        }
        if name != "rest" {
            for (id, sign) in [("hand_l", 1.), ("hand_r", -1.)] {
                let [a, b, c] = heads(id);
                let target =
                    a + shift + Vec3::new(sign * x, -forward, up) * (a.distance(b) + b.distance(c));
                solve_two_bone_ik(bind, &mut pose, chain(id), target, Vec3::Y);
                std::fs::write(
                    out.join(format!("{name}_{id}.txt")),
                    format!("{} {} {}", target.x, target.y, target.z),
                )?;
            }
        }
        let mats = compute_joint_matrices(bind, &pose);
        assert!(mats.iter().all(|m| m.is_finite()));
        let mut dump = format!("shift {} {} {}\n", shift.x, shift.y, shift.z);
        for (bone, mat) in bind.names.iter().zip(&mats) {
            dump.push_str(&format!("{} {:?}\n", bone, mat.to_cols_array()));
        }
        std::fs::write(out.join(format!("{name}_skin.txt")), dump)?;
        for id in ["hand_l", "hand_r", "foot_l", "foot_r"] {
            let [a, b, c] = chain(id).map(|n| {
                let i = bind.bone_index(n).unwrap();
                mats[i].transform_point3(bind.bone_head(i))
            });
            if id.starts_with("hand") && name != "rest" && drop == 0. {
                let m = Mat3::from_mat4(mats[bind.bone_index(chain(id)[2]).unwrap()]);
                let delta = (m - Mat3::IDENTITY)
                    .to_cols_array()
                    .into_iter()
                    .map(f32::abs)
                    .fold(0., f32::max);
                eprintln!("wrist {name} {id} delta={delta}");
                std::fs::write(
                    out.join(format!("{name}_{id}_result.txt")),
                    format!("{} {} {}", c.x, c.y, c.z),
                )?;
            }
            eprintln!(
                "{name} {id}: bend={:.2} tip_delta_mm={:?}",
                (b - a).angle_between(c - b).to_degrees(),
                (c - heads(id)[2]) * 1000.
            );
        }
        for (view, deg) in [
            ("front", 0f32),
            ("oblique", 45.),
            ("side", 90.),
            ("back", 180.),
            ("other", -90.),
        ] {
            let high = name == "overhead" || name == "diagonal";
            let camera = CameraState {
                orthographic: true,
                yaw: deg.to_radians(),
                pitch: 0.,
                zoom: if high { 0.83 } else { 1. },
                pan_x: 0.,
                pan_y: if high { 0.07 } else { 0. },
            };
            let mut pixels = r
                .render_interactive(camera, &pose, None, None, None, None)?
                .color;
            for p in pixels.chunks_exact_mut(4) {
                p.swap(0, 2);
                p[3] = 255;
            }
            image::save_buffer(
                out.join(format!("{name}_{view}.png")),
                &pixels,
                1280,
                1280,
                image::ColorType::Rgba8,
            )?;
        }
    }
    Ok(())
}

impl GpuRenderer {
    pub(super) fn install_skin(&mut self, skin: PreviewSkin) {
        self.joints_group = skin.group(&self.device, &self.joints_layout, &self.joints_buffer);
        self.full_skin = skin;
        self.skin.reload();
    }
}
