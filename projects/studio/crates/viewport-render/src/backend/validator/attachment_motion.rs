//! Native Blender modifier vs Studio's own IK, full weight rows and vertex shader.
use super::super::*;
use crate::backend::volume::probe_skin;
use anyhow::Context;
use model_core::pose::controller_by_id;
use std::{collections::BTreeMap, fs, path::Path};

#[path = "attachment_motion/alternate_ik.rs"]
mod alternate_ik;

fn points(path: &Path, count: usize) -> Result<Vec<Vec3>> {
    let bytes = fs::read(path)?;
    ensure!(bytes.len() == count * 12, "wrong point count {path:?}");
    let mut data = Vec::with_capacity(count);
    for row in bytes.chunks_exact(12) {
        let point = Vec3::from_array(std::array::from_fn(|i| {
            f32::from_le_bytes(row[4 * i..4 * i + 4].try_into().unwrap())
        }));
        ensure!(point.is_finite());
        data.push(point);
    }
    Ok(data)
}

#[test]
#[ignore = "requires generated Studio blend palettes and native Blender samples"]
fn arp_limb_blend_gpu() -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::var("ARP_LIMB_BLEND_GPU")?);
    let native = dir.join("native");
    let studio = std::env::var_os("ARP_LIMB_BLEND_PALETTES")
        .map_or_else(|| dir.join("studio-joints"), std::path::PathBuf::from);
    let names = fs::read_to_string(studio.join("bones.txt"))?;
    let path = model_core::runtime::test_model_path()?;
    let r = pollster::block_on(GpuRenderer::new_with_size(&path, 640, 640))?;
    ensure!(
        names
            .lines()
            .eq(r.rig_bind.names.iter().map(String::as_str))
    );
    let mesh = Mesh::snapshot(&r)?;
    let count = r.body_mesh.positions.len();
    let rest = points(&native.join("rest.bin"), count)?;
    let samples: Vec<_> = r
        .parts
        .iter()
        .filter(|p| p.is_body)
        .flat_map(|p| p.vertex_start..p.vertex_start + p.vertex_count)
        .map(|i| (mesh.v[i].p, mesh.row(i).collect()))
        .collect();
    ensure!(
        samples.len() == count
            && samples
                .iter()
                .zip(&rest)
                .all(|(p, rest)| p.0.distance(*rest) < 1e-6)
    );
    let gpu = probe_skin(&samples)?;
    let mut peak: [(f32, String, usize); 2] = Default::default();
    let mut failed = [0, 0];
    let labels = ["hand_l", "hand_r", "foot_l", "foot_r"]
        .into_iter()
        .flat_map(|id| {
            ["0.0", "0.25", "0.5", "0.75", "1.0", "return"].map(|t| format!("{id}-{t}"))
        });
    for label in labels {
        let raw = fs::read(studio.join(format!("{label}.bin")))?;
        ensure!(raw.len() == r.rig_bind.bone_count() * 64);
        let matrices = raw
            .chunks_exact(64)
            .map(|m| {
                glam::Mat4::from_cols_array(&std::array::from_fn(|i| {
                    f32::from_le_bytes(m[i * 4..i * 4 + 4].try_into().unwrap())
                }))
            })
            .collect::<Vec<_>>();
        let palettes = [
            JointsUniform::palette(&matrices, false),
            JointsUniform::for_pose(&r.rig_bind, &matrices),
        ];
        for (i, mode) in ["lbs", "dq"].into_iter().enumerate() {
            let expected = points(&native.join(format!("{label}-{mode}.bin")), count)?;
            let actual = gpu(&palettes[i])?;
            ensure!(actual.len() == count);
            let mut frame_peak = 0.0_f32;
            for (vertex, (actual, expected)) in actual.into_iter().zip(expected).enumerate() {
                let error = actual.distance(expected);
                ensure!(error.is_finite());
                frame_peak = frame_peak.max(error);
                if error > peak[i].0 {
                    peak[i] = (error, label.clone(), vertex);
                }
            }
            if frame_peak >= 1e-4 {
                failed[i] += 1;
                eprintln!("{label} {mode} peak {frame_peak} m");
            }
        }
    }
    eprintln!("{count} vertices x 24 frames, LBS / DQ peak {peak:?}, failed {failed:?}");
    ensure!(failed == [0, 0]);
    Ok(())
}

fn blocks(dir: &Path, renderer: &GpuRenderer, mesh: &Mesh) -> Result<(Vec<usize>, usize)> {
    let mut parts = BTreeMap::new();
    let mut count = 0;
    for line in fs::read_to_string(dir.join("parts.txt"))?.lines() {
        let (size, name) = line.split_once(' ').unwrap();
        let size = size.parse::<usize>()?;
        ensure!(size > 0 && parts.insert(name.to_owned(), (count, size, 0)).is_none());
        count += size;
    }
    let rest = points(&dir.join("rest.bin"), count)?;
    let mut mapping = vec![usize::MAX; mesh.v.len()];
    let mut body = 0;
    for part in &renderer.parts {
        let name = if part.is_body { "@body" } else { &part.node };
        let Some((offset, len, copies)) = parts.get_mut(name) else {
            continue;
        };
        let start = if part.is_body {
            let start = body;
            body += part.vertex_count;
            ensure!(body <= *len);
            start
        } else {
            ensure!(*len == part.vertex_count);
            0
        };
        *copies += 1;
        for j in 0..part.vertex_count {
            let index = part.vertex_start + j;
            let reference = *offset + start + j;
            ensure!(mesh.v[index].p.distance(rest[reference]) < 1e-6);
            ensure!(mesh.row(index).next().is_some() && mapping[index] == usize::MAX);
            mapping[index] = reference;
        }
    }
    ensure!(body == parts.get("@body").map_or(0, |p| p.1));
    ensure!(count > 0 && parts.values().all(|x| x.2 > 0));
    eprintln!("Auto blocks (start, size, copies) {parts:?}");
    Ok((mapping, count))
}

#[test]
#[ignore = "isolated Auto attachment project and Blender modifier captures"]
fn attachment_native_motion() -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::var("ARP_ATTACHMENT_MOTION")?);
    let path = model_core::runtime::test_model_path()?;
    let r = pollster::block_on(GpuRenderer::new_with_size(&path, 640, 640))?;
    let mesh = Mesh::snapshot(&r)?;
    let (mapping, count) = blocks(&dir, &r, &mesh)?;
    let mut samples = Vec::new();
    let mut indices = Vec::new();
    for (i, j) in mapping.into_iter().enumerate() {
        if j == usize::MAX {
            continue;
        }
        samples.push((mesh.v[i].p, mesh.row(i).collect()));
        indices.push((i, j));
    }
    let gpu = probe_skin(&samples)?;
    let controls = fs::read_to_string(dir.join("controls.txt"))?;
    let twist = std::env::var_os("ARP_TWIST_CHANNELS").is_some();
    let toes = std::env::var_os("ARP_TOE_CHANNELS").is_some();
    let trajectory = std::env::var_os("ARP_TRAJECTORY").is_some();
    let fk = std::env::var_os("ARP_FK_CHANNELS").is_some();
    let blend = std::env::var_os("ARP_FK_BLEND").is_some();
    let blend_foot = std::env::var_os("ARP_BLEND_FOOT").is_some();
    let edit_fk = std::env::var_os("ARP_BLEND_EDIT_FK").is_some();
    let alternate_ik = std::env::var_os("ARP_ALTERNATE_IK").is_some();
    ensure!(!edit_fk || blend_foot);
    ensure!(!blend || fk);
    ensure!(!blend_foot || blend);
    let snap = std::env::var_os("ARP_MATCH_FK").is_some();
    let reverse = std::env::var_os("ARP_MATCH_IK").is_some();
    ensure!(!alternate_ik || !(snap || reverse || fk || trajectory || twist || toes));
    ensure!(!reverse || !(snap || fk || trajectory || twist || toes));
    ensure!(!snap || !(fk || trajectory || twist || toes));
    ensure!(!trajectory || toes || fk);
    ensure!(!fk || (trajectory && !toes && !twist));
    let mut yaw = 0.0;
    ensure!(!(twist && toes));
    let steps = if alternate_ik {
        2
    } else if let Ok(hinges) = std::env::var("ARP_HINGES") {
        ensure!(reverse);
        let count = hinges.split_whitespace().count();
        ensure!(count > 0);
        count
    } else if toes || fk {
        8
    } else if twist {
        11
    } else {
        6
    };
    let ids = ["hand_l", "hand_r", "foot_l", "foot_r"];
    let side = std::env::var("ARP_ALTERNATE_SIDE").unwrap_or_else(|_| "l".into());
    ensure!(!alternate_ik || matches!(side.as_str(), "l" | "r"));
    let [hand, foot, idle_hand, idle_foot] = if side == "r" {
        [ids[1], ids[3], ids[0], ids[2]]
    } else {
        [ids[0], ids[2], ids[1], ids[3]]
    };
    let alternating_ids = [hand, foot, hand, foot];
    let ids = if alternate_ik {
        &alternating_ids[..]
    } else if toes || blend_foot {
        &ids[2..]
    } else {
        &ids[..]
    };
    ensure!(controls.lines().count() == ids.len() * steps);
    if twist || toes || fk || snap || reverse || alternate_ik {
        ensure!(count >= r.body_mesh.positions.len());
        ensure!(
            fs::read_to_string(dir.join("parts.txt"))?
                .lines()
                .next()
                .unwrap()
                .ends_with(" @body")
        );
    }
    let mut pose = PoseState::rest(r.rig_bind.bone_count());
    let mut ik_settings = [(1.0, 0.0); 2];
    let mut ik_targets = [None; 2];
    if alternate_ik {
        pose.reset_arp_controls(&r.rig_bind);
    }
    let bone_check = if alternate_ik && dir.join("bone-matrices.txt").try_exists()? {
        Some(alternate_ik::BoneCheck::load(
            &dir,
            &r.rig_bind,
            controls.lines().count(),
        )?)
    } else {
        if alternate_ik {
            eprintln!("Legacy capture: no original bone matrices; checking targets and vertices");
        }
        None
    };
    let mut peak = [(0_f32, "", 0); 2];
    let mut motion = [0_f32; 2];
    let mut failed = [0_usize; 2];
    for (frame, line) in controls.lines().enumerate() {
        let (label, values) = line.split_once(' ').unwrap();
        let id = ids[frame / steps];
        let step = frame % steps;
        let expected_label = if alternate_ik {
            format!("{}-{id}-{step}", frame / steps)
        } else {
            format!("{id}-{step}")
        };
        ensure!(label == expected_label);
        let values = values
            .split_whitespace()
            .map(str::parse::<f32>)
            .collect::<Result<Vec<_>, _>>()?;
        ensure!(
            values.len()
                == 5 + usize::from(twist)
                    + 5 * usize::from(toes)
                    + 2 * usize::from(trajectory)
                    + 10 * usize::from(fk)
                    + 5 * usize::from(blend_foot)
                    + 4 * usize::from(edit_fk)
                    + 6 * usize::from(snap)
                    + 12 * usize::from(reverse)
                && values.iter().all(|v| v.is_finite())
        );
        let def = controller_by_id(id).unwrap();
        let target = Vec3::from_slice(&values[2..5]);
        if alternate_ik {
            let chain = def.ik_chain.context("IK chain")?;
            let slot = usize::from(id == foot);
            let length = if frame >= 4 && step == 1 { 1.0 } else if slot == 0 { 1.05 } else { 0.98 };
            ensure!(values[..2] == [length, if slot == 0 { 0.75 } else { 0.5 }], "{label} unexpected stretch inputs");
            let requested = (values[0], values[1]);
            if frame >= 4 && step == 0 {
                ensure!(
                    requested == ik_settings[slot],
                    "{label} changed prior settings"
                );
            } else {
                ensure!(pose.edit_arp_ik(&r.rig_bind, id, |ik| {
                    ik.change_arp_stretch(&r.rig_bind, chain, requested.0, requested.1);
                    if frame < 4 && step == 0 {
                        ik.solve_arp_limb(&r.rig_bind, id, target, glam::Mat3::IDENTITY, None)
                    } else {
                        if frame < 4 {
                            ik.reset_arp_ik(&r.rig_bind, chain, false);
                        }
                        true
                    }
                }));
            }
            ik_settings[slot] = requested;
            ik_targets[slot] = Some(target);
            let joints = compute_joint_matrices(&r.rig_bind, &pose);
            for idle in [idle_hand, idle_foot] {
                let def = controller_by_id(idle).context("idle controller")?;
                let end = r.rig_bind.bone_index(def.bone).context("idle endpoint")?;
                ensure!(pose.arp_stretch(end) == Some((1.0, 0.0)), "{label} changed {idle}");
            }
            for (i, other) in [hand, foot].into_iter().enumerate() {
                let other = controller_by_id(other).context("IK controller")?;
                let end = r.rig_bind.bone_index(other.bone).context("IK endpoint")?;
                ensure!(
                    pose.arp_stretch(end) == Some(ik_settings[i]),
                    "{label} changed {other:?}"
                );
                if let Some(expected) = ik_targets[i] {
                    let anchor = pose
                        .control_anchor(&r.rig_bind, &joints, other)
                        .context("IK target")?;
                    ensure!(
                        anchor.distance(expected) < 1e-4,
                        "{label} lost {} target",
                        other.id
                    );
                }
            }
        } else if reverse {
            pose.reset_arp_controls(&r.rig_bind);
            ensure!(pose.switch_arp_fk(&r.rig_bind, id, true));
            let angles = std::array::from_fn(|i| Vec3::from_slice(&values[5 + 3 * i..8 + 3 * i]));
            ensure!(pose.change_arp_fk_angles(&r.rig_bind, id, angles));
            if id.starts_with("foot") {
                ensure!(pose.change_arp_fk_toes(
                    &r.rig_bind,
                    id,
                    Vec3::from_slice(&values[14..17])
                ));
            }
            if std::env::var_os("ARP_TRACE_POLE").is_some() {
                let chain = def.ik_chain.expect("limb chain");
                let fk = compute_joint_matrices(&r.rig_bind, &pose);
                let heads = chain.map(|name| {
                    let i = r.rig_bind.bone_index(name).expect("limb bone");
                    fk[i].transform_point3(r.rig_bind.bone_head(i)).to_array()
                });
                eprintln!("FK_HEADS {label} {heads:?}");
            }
            ensure!(pose.match_arp_ik(&r.rig_bind, id), "{label} match");
            ensure!(!pose.arp_fk_active(id));
        } else if (!twist && !toes && !fk) || step == 0 {
            if blend {
                pose.reset_arp_controls(&r.rig_bind);
            } else {
                pose.reset_all();
            }
            if !twist {
                let end = r.rig_bind.bone_index(def.bone).unwrap();
                ensure!(pose.set_arp_stretch_influence(end, values[0], values[1]));
            }
            let rotation = if snap {
                glam::Mat3::from_rotation_z(values[5])
            } else {
                glam::Mat3::IDENTITY
            };
            ensure!(pose.solve_arp_limb(&r.rig_bind, id, target, rotation, None));
        }
        if snap {
            let expected = [
                [1., 0.],
                [1., 0.],
                [1., 0.],
                [1.12, 0.],
                [0.85, 0.375],
                [0.85, 1.],
            ];
            ensure!(values[..2] == expected[step]);
            if id.starts_with("foot") {
                let cursor = Vec3::new(values[6], 0., values[7]);
                let toe = Vec3::from_slice(&values[8..11]);
                ensure!(pose.change_arp_foot_cursor(&r.rig_bind, id, cursor));
                ensure!(pose.change_arp_toe_rotation(&r.rig_bind, id, toe));
            }
            ensure!(pose.match_arp_fk(&r.rig_bind, id) && pose.arp_fk_active(id));
            let mut back = pose.clone();
            ensure!(back.switch_arp_fk(&r.rig_bind, id, false));
            let joints = compute_joint_matrices(&r.rig_bind, &back);
            let anchor = back.control_anchor(&r.rig_bind, &joints, def).unwrap();
            ensure!(anchor.distance(target) < 1e-4, "{label} lost IK target");
        }
        if trajectory {
            let base = if fk { 5 } else { 10 };
            let root = r.rig_bind.bone_index("root.x").unwrap();
            if step == 0 {
                yaw = 0.0;
            }
            pose.set_arp_root_scale(&r.rig_bind, values[base]);
            let before = pose.clone();
            pose.rotate_arp_root_local(
                &r.rig_bind,
                glam::Mat3::from_rotation_z(values[base + 1] - yaw),
            );
            pose.update_arp_rotation(&r.rig_bind, &before, root);
            yaw = values[base + 1];
        }
        if fk {
            if blend_foot && values[7] == 0.0 {
                ensure!(pose.set_arp_fk_influence(&r.rig_bind, id, 0.0));
            }
            if blend_foot {
                let cursor = Vec3::new(values[17], 0.0, values[18]);
                let toe = Vec3::from_slice(&values[19..22]);
                ensure!(
                    pose.edit_arp_ik(&r.rig_bind, id, |ik| {
                        ik.change_arp_foot_cursor(&r.rig_bind, id, cursor)
                            && ik.change_arp_toe_rotation(&r.rig_bind, id, toe)
                    }),
                    "{label} foot channels"
                );
            }
            let amount = if blend {
                [0.0, 0.25, 0.5, 0.75, 1.0, 0.0, 0.5, 0.0][step]
            } else {
                u8::from(matches!(step, 1..=4 | 6)) as f32
            };
            ensure!(values[7] == amount);
            ensure!(
                pose.set_arp_fk_influence(&r.rig_bind, id, amount),
                "{label} switch"
            );
            let angles = std::array::from_fn(|i| Vec3::from_slice(&values[8 + 3 * i..11 + 3 * i]));
            if amount > 0.0 && step != 6 {
                ensure!(
                    pose.change_arp_fk_angles(&r.rig_bind, id, angles),
                    "{label} edit"
                );
            }
            ensure!(
                pose.arp_fk_angles(id) == Some(angles),
                "{label} lost FK channels"
            );
            if edit_fk {
                let length = values[22];
                let toe = Vec3::from_slice(&values[23..26]);
                if step == 2 {
                    ensure!(pose.change_arp_fk_length(&r.rig_bind, id, length));
                }
                if matches!(step, 2 | 3) {
                    ensure!(pose.change_arp_fk_toes(&r.rig_bind, id, toe));
                }
                ensure!(pose.arp_fk_length(id) == Some(length), "{label} FK length");
                ensure!(pose.arp_fk_toes(id) == Some(toe), "{label} FK toe");
                ensure!(pose.arp_fk_influence(id) == Some(amount), "{label} blend");
            }
        }
        if toes {
            let chain = def.ik_chain.unwrap();
            if step == 5 {
                model_core::pose::solve_two_bone_ik(
                    &r.rig_bind,
                    &mut pose,
                    chain,
                    target,
                    -Vec3::Y,
                );
            }
            let cursor = Vec3::new(values[5], 0., values[6]);
            let angles = Vec3::from_slice(&values[7..10]);
            ensure!(pose.change_arp_foot_cursor(&r.rig_bind, id, cursor));
            ensure!(pose.change_arp_toe_rotation(&r.rig_bind, id, angles));
            ensure!(pose.arp_foot_cursor(&r.rig_bind, id) == Some(cursor));
            ensure!(pose.arp_toe_rotation(&r.rig_bind, id) == Some(angles));
            let other = if id == "foot_l" { "foot_r" } else { "foot_l" };
            ensure!(pose.arp_toe_rotation(&r.rig_bind, other) == Some(Vec3::ZERO));
        }
        if twist {
            let angles = [0., 0.43, -0.43, 1.5, -1.5, 3.14, -3.14, 6., -6., 0.125, 0.];
            ensure!(values[5] == angles[step]);
            ensure!(values[..2] == if step == 10 { [1., 0.] } else { [0.85, 0.375] });
            pose.change_arp_stretch(&r.rig_bind, def.ik_chain.unwrap(), values[0], values[1]);
            pose.change_arp_ik_twist(&r.rig_bind, id, values[5]);
        }
        let matrices = compute_joint_matrices(&r.rig_bind, &pose);
        if let Some(check) = &bone_check {
            check.compare(frame, label, &r.rig_bind, &matrices)?;
        }
        if reverse && std::env::var_os("ARP_TRACE_POLE").is_some() {
            let chain = def.ik_chain.expect("limb chain");
            let heads = chain.map(|name| {
                let i = r.rig_bind.bone_index(name).expect("limb bone");
                matrices[i]
                    .transform_point3(r.rig_bind.bone_head(i))
                    .to_array()
            });
            eprintln!("IK_HEADS {label} {heads:?}");
        }
        if trajectory {
            let root = controller_by_id("root").unwrap();
            ensure!(
                pose.control_anchor(&r.rig_bind, &matrices, root)
                    .unwrap()
                    .length()
                    < 1e-5
            );
        }
        if pose.arp_fk_influence(id) != Some(1.0) {
            ensure!(
                pose.control_anchor(&r.rig_bind, &matrices, def)
                    .unwrap()
                    .distance(target)
                    < 1e-4,
                "{label} IK target"
            );
        }
        let palettes = [
            JointsUniform::palette(&matrices, false),
            JointsUniform::for_pose(&r.rig_bind, &matrices),
        ];
        for (k, mode) in ["lbs", "dq"].into_iter().enumerate() {
            let expected = points(&dir.join(format!("{label}-{mode}.bin")), count)?;
            let actual = gpu(&palettes[k])?;
            ensure!(actual.len() == samples.len());
            let mut over = 0;
            let mut worst = (0.0_f32, 0);
            for (i, &(vertex, reference)) in indices.iter().enumerate() {
                let err = actual[i].distance(expected[reference]);
                ensure!(err.is_finite());
                if err >= 1e-4 {
                    over += 1;
                    if err > worst.0 {
                        worst = (err, i);
                    }
                }
                motion[k] = motion[k].max(expected[reference].distance(samples[i].0));
                if err > peak[k].0 {
                    peak[k] = (err, label, vertex);
                }
            }
            if over > 0 {
                failed[k] += 1;
                let (vertex, reference) = indices[worst.1];
                if k == 1 && std::env::var_os("ARP_TRACE_DQ").is_some() {
                    let (p, row) = &samples[worst.1];
                    let cpu = palettes[k].position(*p, row.iter().copied());
                    eprintln!(
                        "DQ_POINT {label} {reference} {:?} {:?} {:?} {:?}",
                        p.to_array(),
                        cpu.to_array(),
                        actual[worst.1].to_array(),
                        expected[reference].to_array()
                    );
                    for &(j, w) in row {
                        eprintln!(
                            "DQ_JOINT {label} {} {w} {:?} {:?}",
                            r.rig_bind.names[j],
                            palettes[k].rotations[j],
                            matrices[j].to_cols_array()
                        );
                    }
                }
                let part = r
                    .parts
                    .iter()
                    .find(|p| (p.vertex_start..p.vertex_start + p.vertex_count).contains(&vertex))
                    .unwrap();
                eprintln!(
                    "{label} {mode} over={over} peak={} {}#{} vertex={vertex} reference={reference}",
                    worst.0, part.node, part.primitive
                );
            }
        }
    }
    eprintln!(
        "{} runtime vertices x {} frames, LBS / DQ peak (m, frame, vertex) {peak:?}, movement {motion:?}",
        samples.len(),
        ids.len() * steps
    );
    eprintln!("failed frames LBS / DQ {failed:?}");
    ensure!(motion.iter().all(|&m| m > 1e-4) && peak.iter().all(|p| p.0 < 1e-4));
    Ok(())
}
