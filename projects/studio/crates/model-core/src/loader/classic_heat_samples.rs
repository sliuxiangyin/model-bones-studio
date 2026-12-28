#[test]
#[ignore = "requires unnormalized Blender ARMATURE_AUTO output"]
fn classic_raw_heat() -> Result<()> {
    let (sample, triangles, rig, _, _) = inputs()?;
    check_heat(triangles, rig, Some(sample))
}

#[test]
#[ignore = "requires Blender heat geometry and mesh topology"]
fn classic_reference_heat_only() -> Result<()> {
    let root = PathBuf::from(env::var("FACEIT_SNAPSHOT")?);
    let name = env::var("FACEIT_APPLIED_MODEL")?;
    let (rig, _, _) = PlacedRig::sample_binding(&root, &name)?;
    check_heat(sample_triangles(&root, &name)?, rig, None)
}

#[test]
#[ignore = "requires matching Blender placement and heat snapshots"]
fn classic_heat_stages() -> Result<()> {
    let root = PathBuf::from(env::var("FACEIT_SNAPSHOT")?);
    let name = env::var("FACEIT_APPLIED_MODEL")?;
    let (mut rig, _, _) = PlacedRig::sample_binding(&root, &name)?;
    let triangles = sample_triangles(&root, &name)?;
    let stages = PlacedRig::reference_stages(&root, &name)?;
    let mut passed = true;
    for (label, stage) in ["evaluated_reference_rest", "pose", "applied"]
        .into_iter()
        .zip(stages)
    {
        for b in rig
            .bones
            .iter_mut()
            .filter(|b| b.deform && !b.removed && !is_part_bone(&b.name))
        {
            [b.head, b.tail] = stage[&b.name];
        }
        println!("stage {label}");
        passed &= measure_heat(&triangles, &rig, None, true)?;
    }
    ensure!(passed, "参考阶段的热权重存在差异");
    Ok(())
}

// Counterfactual diagnostic only. Keep this separate from the full acceptance test.
#[test]
#[ignore = "requires matching Blender placement and heat snapshots"]
fn classic_lip_heat_isolation() -> Result<()> {
    let root = PathBuf::from(env::var("FACEIT_SNAPSHOT")?);
    let name = env::var("FACEIT_APPLIED_MODEL")?;
    let (mut rig, _, _) = PlacedRig::sample_binding(&root, &name)?;
    let triangles = sample_triangles(&root, &name)?;
    let [evaluated, pose, _] = PlacedRig::reference_stages(&root, &name)?;
    for isolate_lips in [true, false] {
        let mut lip_count = 0;
        for b in rig
            .bones
            .iter_mut()
            .filter(|b| b.deform && !b.removed && !is_part_bone(&b.name))
        {
            let lip = matches!(b.name.as_str(), "DEF-lip.B.L.001" | "DEF-lip.B.R.001");
            lip_count += usize::from(lip);
            let source = if lip == isolate_lips {
                &evaluated
            } else {
                &pose
            };
            [b.head, b.tail] = source[&b.name];
        }
        ensure!(lip_count == 2, "下唇变形骨不完整");
        println!("{name} evaluated lips only={isolate_lips}");
        let within = measure_heat(&triangles, &rig, None, true)?;
        println!("within tolerance={within}");
    }
    Ok(())
}

fn check_heat(triangles: Vec<[u32; 3]>, rig: PlacedRig, sample: Option<Sample>) -> Result<()> {
    ensure!(
        measure_heat(&triangles, &rig, sample, false)?,
        "自动权重超差"
    );
    Ok(())
}

fn measure_heat(
    triangles: &[[u32; 3]],
    rig: &PlacedRig,
    sample: Option<Sample>,
    stage: bool,
) -> Result<bool> {
    #[derive(serde::Deserialize)]
    struct Heat {
        segments: std::collections::BTreeMap<String, [[f32; 3]; 2]>,
        positions: Vec<[f32; 3]>,
        weights: Weights,
    }
    let name = env::var("FACEIT_APPLIED_MODEL")?;
    let path = PathBuf::from(env::var("FACEIT_SNAPSHOT")?)
        .join("scratch")
        .join(format!("{name}.heat.json"));
    let truth: Heat = serde_json::from_slice(&fs::read(path)?)?;
    let faces: Vec<_> = triangles
        .into_iter()
        .map(|t| t.map(|i| i as usize))
        .collect();
    let vertices: Vec<_> = truth.positions.into_iter().map(Vec3::from).collect();
    assert_eq!(vertices.len(), truth.weights.len());
    ensure!(!vertices.is_empty() && !faces.is_empty(), "空热扩散样本");
    let world = if stage {
        Some(vertices.clone())
    } else {
        sample.map(|s| {
            assert_eq!(vertices.len(), s.positions.len());
            let points: Vec<_> = s
                .positions
                .into_iter()
                .map(|p| Vec3::from(p) * 100.)
                .collect();
            let offset = vertices
                .iter()
                .zip(&points)
                .map(|(a, b)| a.distance(*b))
                .fold(0f32, f32::max);
            println!("geometry peak {offset}");
            points
        })
    };
    let mut passed = true;
    let mut reference_sources = Vec::new();
    for (reference, geometry) in
        std::iter::once((true, &vertices)).chain(world.as_ref().map(|w| (false, w)))
    {
        let mut bones = Vec::new();
        let mut diff = 0f32;
        for b in rig
            .bones
            .iter()
            .filter(|b| b.deform && !b.removed && !is_part_bone(&b.name))
        {
            let expected = truth.segments[&b.name];
            let actual = [b.head, b.tail].map(|p| (Vec3::from(p) * 100.).to_array());
            for (x, y) in actual.iter().zip(expected) {
                diff = diff.max(Vec3::from(*x).distance(Vec3::from(y)));
            }
            let [head, tail] = if reference { expected } else { actual };
            bones.push(Bone {
                name: b.name.clone(),
                head,
                tail,
                deform: true,
                removed: false,
            });
        }
        assert_eq!(bones.len(), truth.segments.len());
        let rows = heat_rows(geometry, &faces, &bones, true);
        let weights = selection_heat::solve_signed(&rows, &bones)?;
        let mut worst = (0f64, 0, "", 0., 0.);
        let mut count = 0;
        for (i, (row, target)) in weights.iter().zip(&truth.weights).enumerate() {
            let mut outside = false;
            for (n, _) in row.iter().chain(target) {
                let value =
                    |r: &Vec<(String, f64)>| r.iter().find(|(k, _)| k == n).map_or(0., |x| x.1);
                let (a, b) = (value(row), value(target));
                let e = (a - b).abs();
                if e > worst.0 {
                    worst = (e, i, n, a, b);
                }
                outside |= e >= 1e-5;
            }
            count += usize::from(outside);
        }
        let sources: Vec<_> = rows[worst.1]
            .sources
            .iter()
            .map(|&i| &bones[i].name)
            .collect();
        println!(
            "reference geometry {reference} segments peak {diff} raw peak {worst:?} outside {count} seeds {sources:?}"
        );
        if reference && world.is_some() {
            reference_sources = rows.iter().map(|r| (r.sources.clone(), r.heat)).collect();
        } else if !reference {
            let changed = rows
                .iter()
                .zip(&reference_sources)
                .filter(|(r, (ids, _))| &r.sources != ids)
                .count();
            let mut changes = std::collections::BTreeMap::new();
            for (row, (ids, _)) in rows.iter().zip(&reference_sources) {
                if row.sources != *ids {
                    for &id in row.sources.iter().chain(ids) {
                        if row.sources.contains(&id) != ids.contains(&id) {
                            *changes.entry(&bones[id].name).or_insert(0usize) += 1;
                        }
                    }
                }
            }
            println!("source membership changes {changes:?}");
            let (ids, heat) = &reference_sources[worst.1];
            let expected: Vec<_> = ids.iter().map(|&i| &bones[i].name).collect();
            println!(
                "changed source sets {changed}, peak vertex {} reference seeds {expected:?}, heat {heat} -> {}",
                worst.1, rows[worst.1].heat
            );
        }
        passed &= count == 0;
    }
    Ok(passed)
}
