use super::{JointsUniform, RUNTIME_JOINT_CAPACITY};
use bytemuck::Zeroable;
use glam::{Mat3, Mat4, Quat, Vec3, Vec4};
use model_core::pose::{RigBind, controller_by_id};

impl JointsUniform {
    pub(crate) fn for_pose(bind: &RigBind, matrices: &[Mat4]) -> Self {
        let preserve = controller_by_id("root")
            .and_then(|c| bind.bone_index(c.bone))
            .is_some();
        Self::palette(matrices, preserve)
    }

    pub(super) fn palette(matrices: &[Mat4], preserve: bool) -> Self {
        let mut out = Self::zeroed();
        for (i, &m) in matrices.iter().take(RUNTIME_JOINT_CAPACITY).enumerate() {
            out.matrices[i] = m.to_cols_array_2d();
            if preserve {
                let x = m.x_axis.truncate().normalize_or_zero();
                let z = x.cross(m.y_axis.truncate()).normalize_or_zero();
                let q = if z == Vec3::ZERO {
                    Quat::IDENTITY
                } else {
                    Quat::from_mat3(&Mat3::from_cols(x, z.cross(x), z)).normalize()
                };
                out.rotations[i] = q.to_array();
            }
        }
        out
    }

    /// Same point-centred dual quaternion blend as character.wgsl. For each
    /// joint (M p) q = q p + t q, so the dual sum includes the rotated rest
    /// point and twice the dual part. This also retains per-joint stretch.
    pub(crate) fn position(&self, p: Vec3, row: impl Iterator<Item = (usize, f32)>) -> Vec3 {
        let mut real = Vec4::ZERO;
        let mut dual = Vec4::ZERO;
        let mut linear = Vec3::ZERO;
        let mut total = 0.0;
        for (i, w) in row {
            if w <= 0.0 || i >= RUNTIME_JOINT_CAPACITY {
                continue;
            }
            let point = Mat4::from_cols_array_2d(&self.matrices[i]).transform_point3(p);
            let q = Vec4::from_array(self.rotations[i]);
            let signed = if real.dot(q) < 0.0 { -w } else { w };
            let v = q.truncate();
            real += signed * q;
            dual += signed * (point * q.w + point.cross(v)).extend(-point.dot(v));
            linear += w * point;
            total += w;
        }
        let norm = real.length_squared();
        if norm < 1e-12 {
            return if total > 1e-6 { linear / total } else { p };
        }
        let r = real.truncate();
        let d = dual.truncate();
        (real.w * d - dual.w * r + r.cross(d)) / norm
    }
}

#[cfg(test)]
#[path = "volume_gpu.rs"]
mod volume_gpu;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires ARP_VOLUME_DIR from arp_ik_vertex_replay and arp_pose_dependencies.py"]
    fn arp_volume_sequence() -> anyhow::Result<()> {
        replay(false)
    }

    #[test]
    #[ignore = "requires hardware GPU and ARP_VOLUME_DIR"]
    fn arp_volume_gpu_sequence() -> anyhow::Result<()> {
        replay(true)
    }

    fn replay(gpu: bool) -> anyhow::Result<()> {
        use std::fs::read;
        fn word(data: &mut &[u8]) -> u32 {
            let (bytes, rest) = data.split_at(4);
            *data = rest;
            u32::from_le_bytes(bytes.try_into().unwrap())
        }
        fn point(data: &mut &[u8]) -> Vec3 {
            Vec3::from_array(std::array::from_fn(|_| f32::from_bits(word(data))))
        }
        fn palette(data: &mut &[u8], count: usize) -> JointsUniform {
            let matrices: Vec<_> = (0..count)
                .map(|_| {
                    Mat4::from_cols_array(&std::array::from_fn(|_| f32::from_bits(word(data))))
                })
                .collect();
            JointsUniform::palette(&matrices, true)
        }
        let dir = std::path::PathBuf::from(std::env::var("ARP_VOLUME_DIR")?);
        let input = read(dir.join("points.bin"))?;
        let mut data = input.as_slice();
        let (count, bones, frames) = (word(&mut data), word(&mut data) as usize, word(&mut data));
        assert!(count > 0 && bones == 68 && frames == 17);
        let mut samples = Vec::new();
        for _ in 0..count {
            let p = point(&mut data);
            let row: Vec<_> = (0..word(&mut data))
                .map(|_| {
                    let j = word(&mut data) as usize;
                    assert!(j < bones);
                    (j, f32::from_bits(word(&mut data)))
                })
                .collect();
            samples.push((p, row));
        }
        assert!(data.is_empty());
        let studio = read(dir.join("studio.bin"))?;
        let mut motion = studio.as_slice();
        let mut worst = [(0.0_f32, 0, 0); 2];
        let probe = gpu.then(|| volume_gpu::probe(&samples)).transpose()?;
        let mut errors = [[0f32; 3]; 2];
        let mut counts = [0usize; 2];
        let mut moved = 0.0_f32;
        for frame in 0..frames {
            let capture = read(dir.join(format!("frame-{frame}.bin")))?;
            let mut data = capture.as_slice();
            let palettes = [palette(&mut data, bones), palette(&mut motion, bones)];
            let output = if let Some(run) = &probe {
                Some([run(&palettes[0])?, run(&palettes[1])?])
            } else {
                None
            };
            for (index, (p, row)) in samples.iter().enumerate() {
                let kind = usize::from(row.len() > 4);
                counts[kind] += 1;
                let expected = point(&mut data);
                moved = moved.max(expected.distance(*p));
                for (k, joints) in palettes.iter().enumerate() {
                    let cpu = joints.position(*p, row.iter().copied());
                    if let Some(out) = &output {
                        let pos = out[k][index];
                        assert!(pos.is_finite(), "frame {frame} vertex {index}");
                        errors[kind][k] = errors[kind][k].max(pos.distance(expected));
                        errors[kind][2] = errors[kind][2].max(pos.distance(cpu));
                    }
                    let err = cpu.distance(expected);
                    assert!(err.is_finite());
                    if err > worst[k].0 {
                        worst[k] = (err, frame, index);
                    }
                }
            }
            assert!(data.is_empty());
        }
        assert!(motion.is_empty() && moved > 0.01);
        eprintln!(
            "DQ {count} x {frames}, max displacement {moved}, Blender/Studio (m, frame, vertex) {worst:?}"
        );
        if gpu {
            eprintln!(
                "GPU slots/full {counts:?} Blender matrix, Studio matrix, GPU vs CPU (m) {errors:?}"
            );
            assert!(counts.iter().all(|&n| n > 0));
            for [reference, studio, drift] in errors {
                assert!(reference < 1e-5 && studio < 1e-4 && drift < 1e-5);
            }
        }
        assert!(worst[0].0 < 1e-5 && worst[1].0 < 1e-4);
        Ok(())
    }

    #[test]
    fn twist_keeps_radius_and_translated_pivot() {
        let t = Mat4::from_translation(Vec3::new(3., -2., 1.));
        let mats = [t, t * Mat4::from_rotation_z(2.4)];
        let row = [(0, 0.5), (1, 0.5)];
        let expected = t.transform_point3(Quat::from_rotation_z(1.2) * Vec3::X);
        let dq = JointsUniform::palette(&mats, true);
        assert!(dq.position(Vec3::X, row.into_iter()).distance(expected) < 1e-5);
        let lbs = JointsUniform::palette(&mats, false);
        assert!(lbs.position(Vec3::X, row.into_iter()).distance(expected) > 0.5);
    }

    #[test]
    fn antipodes_full_rows_stretch_and_empty() {
        let m = Mat4::from_scale_rotation_translation(
            Vec3::new(1., 2., 1.),
            Quat::from_rotation_x(1.),
            Vec3::Z,
        );
        let mut dq = JointsUniform::palette(&[m; 6], true);
        dq.rotations[1] = dq.rotations[1].map(|x| -x);
        let p = Vec3::Y;
        assert!(
            dq.position(p, (0..6).map(|i| (i, 1. / 6.)))
                .distance(m.transform_point3(p))
                < 1e-5
        );
        assert_eq!(dq.position(p, std::iter::empty()), p);
    }
}
