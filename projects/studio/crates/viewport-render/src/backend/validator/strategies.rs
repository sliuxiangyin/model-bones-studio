//! Isolated Petite strategy comparison. Run each workdir in a fresh process.
use super::super::contact;
use super::*;
use std::{
    collections::BTreeMap,
    hash::{DefaultHasher, Hash, Hasher},
};
fn inpaint(m: &mut Mesh, dir: &std::path::Path, n: usize, body: &[usize]) -> Result<()> {
    let xyz: Vec<_> = m.v.iter().map(|v| v.p.to_array()).collect();
    std::fs::write(dir.join("xyz.bin"), bytemuck::cast_slice(&xyz))?;
    let mut labels = vec![0u32; m.tri.len()];
    let mut cloth = std::collections::BTreeSet::new();
    for &i in body {
        labels[i] = 1;
    }
    for (name, range, _) in &m.parts {
        let code = match name.as_str() {
            "Sand crop top" => 2,
            "Sand track shorts" => 3,
            _ => continue,
        };
        for i in range.clone() {
            assert_eq!(labels[i], 0);
            labels[i] = code;
            cloth.extend(m.tri[i]);
        }
    }
    let faces: Vec<_> = m
        .tri
        .iter()
        .zip(labels)
        .map(|(&[a, b, c], k)| [a, b, c, k])
        .collect();
    std::fs::write(dir.join("faces.bin"), bytemuck::cast_slice(&faces))?;
    let mut w = vec![0f32; xyz.len() * n];
    for i in 0..xyz.len() - 1 {
        for (j, a) in m.row(i) {
            w[i * n + j] += a;
        }
    }
    std::fs::write(dir.join("weights.bin"), bytemuck::cast_slice(&w))?;
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/validator_inpaint.py");
    ensure!(
        std::process::Command::new("python")
            .arg(script)
            .arg(dir)
            .env("PYTHONPATH", dir.parent().unwrap().join("deps"))
            .env("OPENBLAS_NUM_THREADS", "1")
            .status()?
            .success(),
        "inpainting failed"
    );
    let out = std::fs::read(dir.join("candidate.bin"))?;
    ensure!(out.len() == w.len() * 4);
    let mut rows = vec![];
    let mut v = m.v.clone();
    for i in 0..xyz.len() - 1 {
        v[i].start = rows.len() as u32;
        if cloth.contains(&(i as u32)) {
            let mut sum = 0.;
            for (j, chunk) in out[4 * i * n..4 * (i + 1) * n].chunks_exact(4).enumerate() {
                let a = f32::from_le_bytes(chunk.try_into()?);
                ensure!(a.is_finite() && a >= 0.);
                if a > 0. {
                    sum += a;
                    rows.push([j as u32, a.to_bits()]);
                }
            }
            ensure!((sum - 1.).abs() < 1e-5);
        } else {
            rows.extend_from_slice(&m.w[m.v[i].start as usize..m.v[i + 1].start as usize]);
        }
    }
    v.last_mut().unwrap().start = rows.len() as u32;
    m.v = v;
    m.w = rows;
    Ok(())
}
#[derive(Default)]
struct Stats {
    total: usize,
    flags: [usize; 4],
    any: usize,
    added: usize,
    cleared: usize,
    worst: f32,
    weights: DefaultHasher,
}
#[test]
#[ignore = "requires isolated validator-abc A/B/C workdirs and historical matrices"]
fn petite_strategies() -> Result<()> {
    let dir =
        std::path::PathBuf::from(std::env::var("MODEL_BONES_STUDIO_WORKDIR")?).canonicalize()?;
    let source = dir.file_name().unwrap().to_str().unwrap();
    let group = if std::env::var_os("STUDIO_TEST_INPAINT").is_some() {
        ensure!(source == "C");
        "D"
    } else {
        source
    };
    ensure!(
        matches!(source, "A" | "B" | "C") && dir.parent().unwrap().ends_with("tests/validator-abc"),
        "expected isolated ABC fixture"
    );
    let path = model_core::runtime::test_model_path()?;
    let r = pollster::block_on(GpuRenderer::new_with_size(&path, 640, 640))?;
    let mut m = Mesh::snapshot(&r)?;
    let groups = if group == "D" {
        vec!["C", "D"]
    } else {
        vec![group]
    };
    for group in groups {
        let dir = dir.parent().unwrap().join(group);
        let body: Vec<_> = m
            .parts
            .iter()
            .filter(|(n, _, _)| r.parts.iter().any(|p| p.is_body && p.node == *n))
            .flat_map(|(_, range, _)| range.clone())
            .collect();
        ensure!(!body.is_empty());
        if group == "D" {
            std::fs::create_dir_all(&dir)?;
            inpaint(&mut m, &dir, r.rig_bind.bone_count(), &body)?;
        }
        let b = &r.rig_bind;
        let c = poses::generate(b);
        let palettes: Vec<_> = c
            .list
            .iter()
            .map(|(_, p)| JointsUniform::for_pose(b, &compute_joint_matrices(b, p)))
            .collect();
        let historical = historical_palette(b, dir.join("../../shoulder-2030/mat.txt"))?;
        let mut sig = DefaultHasher::new();
        b.names.hash(&mut sig);
        m.tri.hash(&mut sig);
        m.parts.hash(&mut sig);
        for v in &m.v {
            v.p.to_array().map(f32::to_bits).hash(&mut sig);
        }
        eprintln!("ABC {group} geometry {:x}", sig.finish());
        for (name, _) in &c.list {
            name.hash(&mut sig);
        }
        let frozen = dir.join("../A/poses.bin");
        let bytes = bytemuck::cast_slice::<JointsUniform, u8>(&palettes);
        if group == "A" {
            std::fs::write(&frozen, bytes)?;
        }
        let data = std::fs::read(frozen)?;
        assert_eq!(data.len(), bytes.len());
        let mut diff = 0f32;
        for (a, b) in data.chunks_exact(4).zip(bytes.chunks_exact(4)) {
            diff = diff.max(
                (f32::from_ne_bytes(a.try_into().unwrap())
                    - f32::from_ne_bytes(b.try_into().unwrap()))
                .abs(),
            );
        }
        eprintln!("ABC {group} generated palette max diff={diff}");
        let palettes: Vec<JointsUniform> = data
            .chunks_exact(std::mem::size_of::<JointsUniform>())
            .map(bytemuck::pod_read_unaligned)
            .collect();
        for ((name, _), p) in c.list.iter().zip(&palettes) {
            name.hash(&mut sig);
            sig.write(bytemuck::bytes_of(p));
        }
        sig.write(bytemuck::bytes_of(&historical));
        let fingerprint = sig.finish();
        eprintln!(
            "ABC {group} geometry+poses {fingerprint:x} poses={} faces={}",
            palettes.len(),
            m.tri.len()
        );
        assert_eq!(palettes.len(), 154);
        assert_eq!(m.tri.len(), 488583);
        let peaks = gpu::run(&r.device, &r.queue, &m, &palettes)?;
        let cpu = m.cpu(&palettes);
        let mut masks = fingerprint.to_le_bytes().to_vec();
        for (p, q) in peaks.iter().zip(&cpu) {
            let mut mask = 0u8;
            for k in 0..4 {
                assert_eq!(p.value[k] >= LIMIT[k], q.value[k] >= LIMIT[k]);
                if q.value[k] >= LIMIT[k] {
                    mask |= 1 << k;
                }
            }
            masks.push(mask);
        }
        let baseline = dir.join("../A/peak-mask.bin");
        let reference = if group == "A" {
            masks.clone()
        } else {
            std::fs::read(baseline)?
        };
        assert_eq!(masks.len(), reference.len());
        assert_eq!(masks[..8], reference[..8]);
        if std::env::var_os("STUDIO_REGION_EXPORT").is_some() {
            let mut data = fingerprint.to_le_bytes().to_vec();
            for v in &m.v {
                data.extend(v.start.to_le_bytes());
            }
            data.extend_from_slice(bytemuck::cast_slice(&m.w));
            std::fs::write(dir.join("region-rows.bin"), data)?;
        }
        let mut stats = BTreeMap::<String, Stats>::new();
        let mut hair_count = 0;
        let mut rigid = 0;
        let mut found = false;
        for (part, (name, range, base)) in m.parts.iter().enumerate() {
            let stat = stats.entry(name.clone()).or_default();
            let mut vertices = std::collections::BTreeSet::new();
            for i in range.clone() {
                vertices.extend(m.tri[i]);
                let flag = masks[i + 8];
                let old = reference[i + 8];
                stat.total += 1;
                stat.any += usize::from(flag != 0);
                stat.added += usize::from(flag != 0 && old == 0);
                stat.cleared += usize::from(flag == 0 && old != 0);
                for k in 0..4 {
                    stat.flags[k] += usize::from(flag & (1 << k) != 0);
                }
                stat.worst = stat.worst.max(cpu[i].value[0]);
            }
            for &v in &vertices {
                let row = m.row(v as usize).collect::<Vec<_>>();
                for &(j, w) in &row {
                    (v, j, w.to_bits()).hash(&mut stat.weights);
                }
                if name == "Baked hair cards" {
                    hair_count += 1;
                    if row.len() == 1
                        && (row[0].1 - 1.).abs() < 1e-6
                        && b.names[row[0].0] == "head.x"
                    {
                        rigid += 1;
                    }
                }
            }
            if name.contains("crop top")
                && range.clone().any(|i| {
                    [35191, 35192]
                        .iter()
                        .all(|v| m.tri[i].contains(&((*base + v) as u32)))
                })
            {
                let [x, y] = [base + 35191, base + 35192];
                let file = dir.join("../A/shoulder-faces.bin");
                if group == "A" {
                    let ids = repair::reference_faces(&m, range.clone(), [x, y]);
                    std::fs::write(
                        &file,
                        ids.iter()
                            .flat_map(|&i| (i as u32).to_le_bytes())
                            .collect::<Vec<_>>(),
                    )?;
                }
                let ids = std::fs::read(file)?
                    .chunks_exact(4)
                    .map(|a| u32::from_le_bytes(a.try_into().unwrap()) as usize)
                    .collect::<Vec<_>>();
                assert_eq!(ids.len(), 240);
                if group == "A" && std::env::var_os("STUDIO_REGION_SELECT").is_some() {
                    let chosen = repair::select(
                        &m,
                        range.clone(),
                        [x, y],
                        &body,
                        &palettes,
                        &historical,
                        dir.parent().unwrap(),
                        fingerprint,
                    )?;
                    let check = gpu::run(&r.device, &r.queue, &chosen, &palettes)?;
                    let reference = chosen.cpu(&palettes);
                    for (a, b) in check.iter().zip(&reference) {
                        for k in 0..4 {
                            assert_eq!(a.value[k] >= LIMIT[k], b.value[k] >= LIMIT[k]);
                        }
                    }
                }
                contact::check(
                    &m,
                    &body,
                    &ids,
                    &palettes,
                    &historical,
                    group,
                    &c.list.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(),
                );
                let mut local = [0; 4];
                let mut any = 0;
                let mut added = 0;
                let mut cleared = 0;
                let mut worst = 0f32;
                for &i in &ids {
                    let new = masks[i + 8];
                    let old = reference[i + 8];
                    any += usize::from(new != 0);
                    added += usize::from(new != 0 && old == 0);
                    cleared += usize::from(new == 0 && old != 0);
                    for k in 0..4 {
                        local[k] += usize::from(new & (1 << k) != 0);
                    }
                    worst = worst.max(cpu[i].value[0]);
                }
                eprintln!(
                    "ABC {group} shoulder any={any} added={added} cleared={cleared} flags={local:?} worst={worst}"
                );
                let ratio = |p: &JointsUniform| {
                    p.position(m.v[x].p, m.row(x))
                        .distance(p.position(m.v[y].p, m.row(y)))
                        / m.v[x].p.distance(m.v[y].p)
                };
                let (id, peak) = palettes
                    .iter()
                    .map(ratio)
                    .enumerate()
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap();
                eprintln!(
                    "ABC {group} #{part} peak={peak:.4} action={} historical={:.4} weights={:?}",
                    c.list[id].0,
                    ratio(&historical),
                    [x, y].map(|i| m.row(i).map(|(j, w)| (&b.names[j], w)).collect::<Vec<_>>())
                );
                if group == "A" {
                    assert!((peak - 17.072).abs() < 0.02);
                }
                found = true;
            }
        }
        assert!(found && hair_count > 0);
        assert_eq!(rigid == hair_count, group != "A");
        eprintln!("ABC {group} rigid hair {rigid}/{hair_count}");
        for (name, s) in stats {
            eprintln!(
                "ABC {group} {name} any={}/{} added={} cleared={} flags={:?} max={:.2} weights={:x}",
                s.any,
                s.total,
                s.added,
                s.cleared,
                s.flags,
                s.worst,
                s.weights.finish()
            );
        }
        if group == "D" {
            let orig = std::fs::read(dir.join("../C/peak-mask.bin"))?;
            assert_eq!(orig[..8], masks[..8]);
            for &i in &body {
                assert_eq!(orig[i + 8], masks[i + 8]);
            }
            for item in ["Sand crop top", "Sand track shorts"] {
                let mut delta = [0; 2];
                for (_, range, _) in m.parts.iter().filter(|x| x.0 == item) {
                    for i in range.clone() {
                        match (orig[i + 8] != 0, masks[i + 8] != 0) {
                            (false, true) => delta[0] += 1,
                            (true, false) => delta[1] += 1,
                            _ => (),
                        }
                    }
                }
                eprintln!("paired {item} added/cleared {delta:?}");
            }
        }
        std::fs::write(dir.join("peak-mask.bin"), masks)?;
    }
    Ok(())
}
