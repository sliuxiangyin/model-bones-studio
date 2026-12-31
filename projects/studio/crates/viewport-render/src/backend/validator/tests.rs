use super::*;
#[path = "attachment_motion.rs"]
mod attachment_motion;
#[path = "strategies.rs"]
mod strategies;
fn historical_palette(b: &RigBind, fixture: std::path::PathBuf) -> Result<JointsUniform> {
    let mut mats = vec![glam::Mat4::IDENTITY; b.bone_count()];
    for line in std::fs::read_to_string(fixture)?.lines() {
        let (name, data) = line.split_once(' ').unwrap();
        let values = data
            .trim_matches(['[', ']'])
            .split(',')
            .map(|x| x.trim().parse::<f32>())
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(i) = b.bone_index(name) {
            mats[i] = glam::Mat4::from_cols_slice(&values);
        }
    }
    Ok(JointsUniform::for_pose(b, &mats))
}
#[test]
fn rigid_and_scaled() {
    let a = [Vec3::ZERO, Vec3::X, Vec3::Y];
    assert_eq!(scores(a, a.map(|x| x + Vec3::Z)), [1.; 4]);
    assert_eq!(scores(a, a.map(|x| x * 2.)), [2., 0.5, 4., 0.25]);
    assert_eq!(scores(a, [Vec3::ZERO; 3])[3], 1e6);
}
#[test]
#[ignore = "requires an isolated ARP project with selected attachments and a hardware GPU"]
fn attachment_pose_readback() -> Result<()> {
    let path = model_core::runtime::test_model_path()?;
    let r = pollster::block_on(GpuRenderer::new_with_size(&path, 640, 640))?;
    let mesh = Mesh::snapshot(&r)?;
    let mut samples = Vec::new();
    let mut ranges = Vec::new();
    for (name, _, base) in &mesh.parts {
        let part = r
            .parts
            .iter()
            .find(|part| part.vertex_start == *base)
            .unwrap();
        if part.is_body {
            continue;
        }
        let start = samples.len();
        for i in *base..*base + part.vertex_count {
            let row: Vec<_> = mesh.row(i).collect();
            if !row.is_empty() {
                samples.push((mesh.v[i].p, row));
            }
        }
        assert!(samples.len() > start, "{name} has no weighted vertices");
        ranges.push((name, start..samples.len()));
    }
    assert!(!ranges.is_empty());
    let probe = super::super::volume::probe_skin(&samples)?;
    let mut moved = vec![0.0_f32; ranges.len()];
    let mut drift = 0.0_f32;
    let poses = poses::generate(&r.rig_bind);
    for (label, pose) in &poses.list {
        let matrices = compute_joint_matrices(&r.rig_bind, pose);
        let palette = JointsUniform::for_pose(&r.rig_bind, &matrices);
        let gpu = probe(&palette)?;
        assert_eq!(gpu.len(), samples.len());
        for ((name, range), motion) in ranges.iter().zip(&mut moved) {
            for i in range.clone() {
                let (p, row) = &samples[i];
                let error = gpu[i].distance(palette.position(*p, row.iter().copied()));
                assert!(error < 1e-5, "{label} {name} {i}: {error}");
                drift = drift.max(error);
                *motion = motion.max(gpu[i].distance(*p));
            }
        }
    }
    for ((name, range), motion) in ranges.iter().zip(moved) {
        eprintln!("{name} {} vertices, motion {motion}", range.len());
        if motion <= 1e-5 {
            eprintln!(
                "{name} first weight row {:?}, rig {:?}",
                samples[range.start].1, r.rig_bind.names
            );
        }
        assert!(motion > 1e-5, "{name} never moved");
    }
    eprintln!(
        "{} poses, {} weighted points, max drift {drift}",
        poses.list.len(),
        samples.len()
    );
    Ok(())
}

#[test]
#[ignore = "isolated Petite and GPU"]
fn petite_validator() -> Result<()> {
    let path = model_core::runtime::test_model_path()?;
    let r = pollster::block_on(GpuRenderer::new_with_size(&path, 640, 640))?;
    let m = Mesh::snapshot(&r)?;
    let b = &r.rig_bind;
    let c = poses::generate(b);
    let palettes: Vec<_> = c
        .list
        .iter()
        .map(|(_, p)| JointsUniform::for_pose(b, &compute_joint_matrices(b, p)))
        .collect();
    assert!(palettes.len() > 40);
    let now = std::time::Instant::now();
    let peaks = gpu::run(&r.device, &r.queue, &m, &palettes)?;
    eprintln!("gpu {:?}", now.elapsed());
    let report = summary(&m, b, &c, &peaks, &palettes, "test".into());
    for line in report.lines.iter().take(14) {
        eprintln!("{line}");
    }
    let now = std::time::Instant::now();
    let cpu = m.cpu(&palettes);
    eprintln!("cpu {:?}", now.elapsed());
    let mut tested = 0;
    let mut diff = 0;
    let mut found = false;
    for (name, range, base) in &m.parts {
        for i in range.clone() {
            for k in 0..4 {
                tested += 1;
                assert_eq!(
                    cpu[i].value[k] >= LIMIT[k],
                    peaks[i].value[k] >= LIMIT[k],
                    "threshold {i} {k}"
                );
                let v = cpu[i].value[k];
                if (v - peaks[i].value[k]).abs() > 0.01 * v.max(1.) {
                    diff += 1;
                }
            }
            let t = m.tri[i].map(|x| x as usize - base);
            if name.contains("crop top") && t.contains(&35191) && t.contains(&35192) {
                eprintln!("shoulder {name} {:?} {:?} {:?}", t, cpu[i], peaks[i]);
                found |= cpu[i].value[0] > 2. && peaks[i].value[0] > 2.;
            }
        }
    }
    eprintln!("diff {diff}/{tested}");
    assert!(diff < tested / 1000);
    assert!(found);
    let (_, pose) = c
        .list
        .iter()
        .find(|(name, _)| name.starts_with("双臂斜举"))
        .unwrap();
    let fixture = std::path::PathBuf::from(std::env::var("MODEL_BONES_STUDIO_WORKDIR")?)
        .join("../shoulder-2030/mat.txt");
    let pal = historical_palette(b, fixture)?;
    if std::env::var_os("STUDIO_TEST_REPAIR").is_some() {
        super::repair::compare(&r, &m, &palettes, &pal, &peaks)?;
    }
    let historical = gpu::run(&r.device, &r.queue, &m, std::slice::from_ref(&pal))?;
    let mut reproduced = false;
    // Historical replay remains independent of the generated poses.
    for (name, range, base) in &m.parts {
        if name.contains("crop top")
            && range
                .clone()
                .any(|i| m.tri[i].contains(&((*base + 35192) as u32)))
        {
            let [a, z] = [base + 35191, base + 35192];
            let point = |i: usize| pal.position(m.v[i].p, m.row(i));
            let ratio = point(a).distance(point(z)) / m.v[a].p.distance(m.v[z].p);
            eprintln!(
                "historical ratio {ratio} weights {:?} {:?}",
                m.row(a).collect::<Vec<_>>(),
                m.row(z).collect::<Vec<_>>()
            );
            assert!(range.clone().any(|i| m.tri[i].contains(&(a as u32))
                && m.tri[i].contains(&(z as u32))
                && historical[i].value[0] > 9.));
            reproduced |= (ratio - 9.66).abs() < 0.1;
        }
    }
    let mut r = r;
    r.set_hidden_bones(&r.rig_bind.names.iter().cloned().collect());
    r.set_skin_view(3);
    r.validator_overlay(true);
    let camera = crate::camera::CameraState {
        orthographic: true,
        yaw: 0.,
        pitch: 0.,
        zoom: 0.83,
        pan_x: 0.,
        pan_y: 0.07,
    };
    let mut pixels = r
        .render_interactive(camera, pose, None, None, None, None)?
        .color;
    for p in pixels.chunks_exact_mut(4) {
        p.swap(0, 2);
        p[3] = 255;
    }
    let out = std::path::PathBuf::from(std::env::var("MODEL_BONES_STUDIO_WORKDIR")?);
    image::save_buffer(
        out.join("validator.png"),
        &pixels,
        640,
        640,
        image::ColorType::Rgba8,
    )?;
    assert!(reproduced);
    let validation = Validator::default();
    assert!(!validation.status().0);
    validation.start();
    validation.process(&r);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while validation.status().0 {
        assert!(std::time::Instant::now() < until);
        std::thread::park_timeout(std::time::Duration::from_millis(20));
    }
    let (_, lines, hits, _) = validation.status();
    assert!(hits > 0, "{lines:?}");
    eprintln!("total {}", lines[0]);
    for line in lines
        .iter()
        .filter(|l| l.contains("衣物专项") || l.contains("峰值 "))
    {
        eprintln!("garment {line}");
    }
    for tag in ["新增穿插 · 峰值", "疑似急折 · 峰值"] {
        let slot = lines
            .iter()
            .skip(lines.len() - hits)
            .position(|l| l.contains("crop top") && l.contains(tag))
            .expect("garment pose missing");
        validation.select(Some(slot));
        assert!(validation.preview().is_some());
    }
    // Blender 5.2.3 ARP Sharp 7, body + hair + shorts + top. Validate before rounding.
    let base = m
        .parts
        .iter()
        .find(|(name, _, _)| name.contains("crop top"))
        .unwrap()
        .2;
    let [x, y] = [base + 35191, base + 35192];
    let (joint, high) = m.row(y).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    let low = m.row(x).find(|(j, _)| *j == joint).unwrap().1;
    assert!((low - 0.07731874).abs() < 1e-5 && (high - 0.5341844).abs() < 1e-5);
    let jump = format!("相差 {:.2} 个百分点", 100. * (high - low));
    let index = lines
        .iter()
        .position(|l| {
            l.contains("crop top")
                && l.contains("疑似权重突变")
                && l.contains("35191–35192")
                && l.contains(&jump)
        })
        .expect("shoulder jump missing from report");
    validation.select(Some(index - (lines.len() - hits)));
    let preview = validation.preview().unwrap();
    let pal = JointsUniform::for_pose(&r.rig_bind, &compute_joint_matrices(&r.rig_bind, &preview));
    let moved = |i: usize| pal.position(m.v[i].p, m.row(i));
    assert!(moved(x).distance(moved(y)) / m.v[x].p.distance(m.v[y].p) > 17.);
    assert!(
        lines
            .iter()
            .any(|l| l.contains("疑似衰减不连续") && l.contains("35192–35191–35190"))
    );
    assert!(validation.changed());
    validation.select(Some(0));
    assert!(validation.preview().is_some());
    validation.select(None);
    assert!(validation.preview().is_none());
    validation.clear();
    assert_eq!(validation.status().2, 0);
    Ok(())
}
