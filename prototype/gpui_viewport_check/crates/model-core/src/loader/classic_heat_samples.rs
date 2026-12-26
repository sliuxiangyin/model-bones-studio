#[test]
#[ignore = "requires unnormalized Blender ARMATURE_AUTO output"]
fn classic_raw_heat() -> Result<()> {
    #[derive(serde::Deserialize)]
    struct Heat {
        segments: std::collections::BTreeMap<String, [[f32; 3]; 2]>,
        positions: Vec<[f32; 3]>,
        weights: Weights,
    }
    let (sample, triangles, rig, _, _) = inputs()?;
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
    assert_eq!(vertices.len(), sample.positions.len());
    assert_eq!(vertices.len(), truth.weights.len());
    let world: Vec<_> = sample
        .positions
        .into_iter()
        .map(|p| Vec3::from(p) * 100.)
        .collect();
    let offset = vertices
        .iter()
        .zip(&world)
        .map(|(a, b)| a.distance(*b))
        .fold(0f32, f32::max);
    println!("geometry peak {offset}");
    let mut passed = true;
    for reference in [true, false] {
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
        let rows = heat_rows(
            if reference { &vertices } else { &world },
            &faces,
            &bones,
            true,
        );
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
        passed &= count == 0;
    }
    ensure!(passed, "自动权重超差");
    Ok(())
}
