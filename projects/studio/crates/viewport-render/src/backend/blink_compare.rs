use super::*;

#[test]
#[ignore = "project model and GPU; BLINK_COMPARE_DIR selects output"]
fn blink_compare() -> Result<()> {
    let out = std::path::PathBuf::from(
        std::env::var_os("BLINK_COMPARE_DIR")
            .ok_or_else(|| anyhow::anyhow!("Set BLINK_COMPARE_DIR to a new output directory"))?,
    );
    std::fs::create_dir_all(&out)?;
    let path = crate::runtime::test_model_path()?;
    let l = load_glb(&path)?;
    let mut r = pollster::block_on(GpuRenderer::new_with_size(&path, 1280, 480))?;
    let shared = r.sculpt.clone().unwrap();
    let mut s = shared.lock().unwrap();
    let mut updates = vec![];
    let shell = crate::loader::welded_head_shell(&l).unwrap().mesh;
    let mut focus = Vec3::ZERO;
    let mut width = 0.;
    for name in ["eyeBlinkLeft", "eyeBlinkRight"] {
        let i = s
            .project
            .merged
            .shapes
            .iter()
            .position(|x| x.name == name)
            .unwrap();
        let mut rim = s.rim_for(i).unwrap().clone();
        assert!(rim.anchors.iter().all(|i| rim.ids.contains(i)));
        let cfg = s.project.manual.get(name);
        if let Some(settings) = cfg {
            rim.anchors = settings.anchors;
        }
        let sol = rim.calibrate(
            &s.project,
            i,
            cfg.map_or(Rim::ratio("eyeBlink"), |c| c.ratio),
            cfg.map_or(&[0.; 9][..], |c| &c.bend),
        )?;
        assert!(sol.valid());
        for &i in &rim.anchors[..2] {
            assert_eq!(sol.delta[i], Vec3::ZERO);
        }
        let p = &s.project.positions;
        let [a, b, u, d] = rim.anchors.map(|v| p[v]);
        focus += (a + b + u + d) / 8.;
        width += a.distance(b) * 0.5;
        let current = s.project.edit(i).delta;
        for (what, delta) in [("file", &current), ("generated", &sol.delta)] {
            let mut areas = vec![];
            let mut flipped = 0;
            for tri in &shell.triangles {
                let [x, y, z] = tri.map(|j| p[j as usize]);
                if ((x + y + z) / 3. - (a + b) * 0.5).length() > sol.width * 0.56 {
                    continue;
                }
                let [q, w, e] = tri.map(|j| p[j as usize] + delta[j as usize]);
                let n = (y - x).cross(z - x);
                let m = (w - q).cross(e - q);
                if n.length() > 1e-6 * sol.width * sol.width {
                    areas.push(m.length() / n.length());
                    flipped += usize::from(n.dot(m) < 0.);
                }
            }
            areas.sort_by(f32::total_cmp);
            if what == "generated" {
                assert!(
                    areas[areas.len() * 95 / 100] < 3. && *areas.last().unwrap() < 5.,
                    "{name}: excessive local stretch"
                );
            }
            println!(
                "{name} {what}: p95 {:.3} max {:.3} over90 {flipped} corners {:?} gaps {:?} penetration {}",
                areas[areas.len() * 95 / 100],
                areas.last().unwrap(),
                rim.anchors[..2]
                    .iter()
                    .map(|&k| delta[k].length())
                    .collect::<Vec<_>>(),
                sol.gaps,
                sol.penetration
            );
        }
        updates.push((i, sol));
    }
    if std::env::var_os("BLINK_COMPARE_GENERATED").is_some() {
        let src = path.with_file_name(format!(
            "{}_faceit_morphs.json",
            path.file_stem().unwrap().to_string_lossy()
        ));
        let temp = out.join("preview.json");
        anyhow::ensure!(
            !temp.exists() && !temp.with_extension("sculpt.json").exists(),
            "请选择空的对比目录"
        );
        std::fs::copy(&src, &temp)?;
        if src.with_extension("sculpt.json").exists() {
            std::fs::copy(
                src.with_extension("sculpt.json"),
                temp.with_extension("sculpt.json"),
            )?;
        }
        s.project.relocate(&temp);
        for (i, sol) in &updates {
            if !s.project.calibrated.contains(i) {
                s.project.calibrated.push(*i);
            }
            s.project.blink_stages.insert(*i, sol.stages.clone());
        }
        s.project.save_batch(
            &updates
                .iter()
                .map(|(i, sol)| (*i, sol.delta.as_slice()))
                .collect::<Vec<_>>(),
        )?;
        s.rebuild = true;
        s.dirty = true;
    }
    drop(s);
    r.sync_sculpt();
    let offset = scene(focus) - r.center;
    let dist = offset.z + width * 1.94;
    let camera = CameraState {
        orthographic: false,
        yaw: 0.,
        pitch: 0.,
        zoom: r.radius * 3.2 / dist,
        pan_x: offset.x / (dist * 0.8284271),
        pan_y: offset.y / (dist * 0.8284271),
    };
    r.set_hidden_bones(&l.skeleton.bones.iter().map(|b| b.name.clone()).collect());
    for (label, amount, lashes) in [
        ("open", 0., true),
        ("half", 0.5, true),
        ("close", 1., true),
        ("skin", 1., false),
        ("single", 1., true),
    ] {
        r.set_visible_parts(&|node, prim| {
            !l.classifications.iter().any(|c| {
                c.node == node
                    && c.primitive == prim
                    && (c.kind == model_core::face::PartKind::Hair
                        || (!lashes && c.kind == model_core::face::PartKind::Lash))
            })
        });
        r.clear_morph_weights();
        r.set_morph_weight("eyeBlinkRight", amount);
        if label != "single" {
            r.set_morph_weight("eyeBlinkLeft", amount);
        }
        let frame = r.render_interactive(
            camera,
            &PoseState::rest(RUNTIME_JOINT_CAPACITY),
            None,
            None,
            None,
            None,
        )?;
        std::fs::write(out.join(format!("{label}.bgra")), frame.color)?;
    }
    Ok(())
}
