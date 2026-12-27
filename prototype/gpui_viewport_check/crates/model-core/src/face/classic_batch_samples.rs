mod batch_samples {
    use super::{FaceItAssets, studio_inputs, template};
    use crate::face::{
        expression_file::ExpressionFile,
        morph_bake::{ClassicBinding, ClassicMesh, ClassicPart, MorphSet},
    };
    use crate::loader::{MouthKind, MouthPart};
    use anyhow::{Context, Result, ensure};
    use glam::Vec3;
    use serde::Deserialize;
    use std::{env, fs, path::PathBuf};

    #[derive(Deserialize)]
    struct Head {
        positions: Vec<[f32; 3]>,
        triangles: Vec<[u32; 3]>,
        lash: [usize; 3],
        eyes: [Option<[f32; 3]>; 2],
    }
    #[derive(Deserialize)]
    struct Oral {
        labels: Vec<String>,
        objects: Vec<Object>,
    }
    #[derive(Deserialize)]
    struct Object {
        group: String,
        positions: Vec<[f32; 3]>,
        triangles: Vec<[u32; 3]>,
    }
    fn mouth((primitive, obj): (usize, Object)) -> Result<MouthPart> {
        let kind = [
            MouthKind::TeethUpper,
            MouthKind::TeethLower,
            MouthKind::Tongue,
        ]
        .into_iter()
        .find(|k| k.faceit_group() == obj.group)
        .context("未知口腔部件")?;
        Ok(MouthPart {
            kind,
            node: obj.group,
            primitive,
            gpu_base: 0,
            vertex_count: obj.positions.len(),
            positions: obj.positions.into_iter().map(Vec3::from).collect(),
            triangles: obj.triangles,
        })
    }

    fn compare(rest: &[Vec3], set: &MorphSet, path: Option<PathBuf>, label: &str) -> Result<f32> {
        let truth = path.map(fs::read).transpose()?;
        let stride = rest.len() * 12;
        if let Some(bytes) = &truth {
            assert_eq!(bytes.len(), stride * set.shapes.len());
        }
        let mut peak = (0f32, "", 0);
        let mut movement = 0f32;
        for (frame, shape) in set.shapes.iter().enumerate() {
            let mut posed = rest.to_vec();
            for d in &shape.deltas {
                let delta = Vec3::from(d.delta);
                ensure!(delta.is_finite());
                movement = movement.max(delta.length());
                posed[d.vertex as usize] += delta;
            }
            if let Some(bytes) = &truth {
                for (i, p) in posed.iter().enumerate() {
                    let offset = frame * stride + i * 12;
                    let target = Vec3::from_array(std::array::from_fn(|j| {
                        let a = offset + 4 * j;
                        f32::from_le_bytes(bytes[a..a + 4].try_into().unwrap())
                    }));
                    let error = p.distance(target);
                    ensure!(error.is_finite());
                    if error > peak.0 {
                        peak = (error, &shape.name, i);
                    }
                }
            } else if label == "eye" {
                for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                    ensure!((posed[a].distance(posed[b]) - rest[a].distance(rest[b])).abs() < 1e-5);
                }
            }
        }
        if truth.is_some() {
            println!("{label} peak {peak:?}");
        } else {
            println!("{label} probe movement peak {movement}");
            ensure!(movement > 1e-5, "眼部未运动");
        }
        Ok(peak.0)
    }

    #[test]
    #[ignore = "requires isolated head, oral and action snapshots"]
    fn classic_timeline_tracks() -> Result<()> {
        #[derive(Deserialize)]
        struct Sample {
            frame: u32,
            lock: f32,
            basis: std::collections::HashMap<String, [f32; 16]>,
        }
        let root = PathBuf::from(env::var("FACEIT_SNAPSHOT")?);
        let name = env::var("FACEIT_APPLIED_MODEL")?;
        let (points, locators) = studio_inputs(&root, &name)?;
        let assets = FaceItAssets::load()?;
        let binding = ClassicBinding::fit(&assets, &template(&assets)?, &points, &locators)?;
        let file = ExpressionFile::parse(&fs::read(env::var("FACEIT_CLASSIC_ACTION")?)?)?;
        let truth: Vec<Sample> = serde_json::from_slice(&fs::read(
            root.join("scratch")
                .join(format!("{name}.local-frames.json")),
        )?)?;
        assert_eq!(truth.len(), 522);
        let mut peak = (0f32, 0, String::new());
        for (i, expected) in truth.iter().enumerate() {
            assert_eq!(i as u32, expected.frame);
            let frame = binding
                .graph()
                .classic_local_frames(&file, &[expected.frame])?
                .pop()
                .unwrap();
            assert_eq!(
                frame.properties[r#"pose.bones["jaw_master"]["mouth_lock"]"#], expected.lock,
                "frame {i}"
            );
            assert!(expected.basis.keys().all(|k| frame.basis.contains_key(k)));
            for (key, actual) in &frame.basis {
                let target = expected
                    .basis
                    .get(key)
                    .copied()
                    .unwrap_or(glam::Mat4::IDENTITY.to_cols_array());
                for (a, b) in actual.iter().zip(target) {
                    let e = (a - b).abs();
                    ensure!(e.is_finite());
                    if e > peak.0 {
                        peak = (e, i, key.clone());
                    }
                }
            }
        }
        println!("local timeline peak {peak:?}");
        ensure!(peak.0 < 1e-5, "连续动作超差");
        Ok(())
    }

    #[test]
    #[ignore = "requires isolated Studio draft, head and oral geometry"]
    fn studio_mesh_preview() -> Result<()> {
        use crate::annotation::{face_annotation_points, lip_sides};
        use crate::face::faceit::snapshot_document;
        use crate::loader::expression_preview::PreviewGeometry;
        let root = PathBuf::from(env::var("FACEIT_SNAPSHOT")?);
        let name = env::var("FACEIT_APPLIED_MODEL")?;
        let dir = root
            .join("workspace/models")
            .join(&name)
            .join("annotations");
        let doc = snapshot_document(&fs::read(dir.join("faceit-landmarks.json"))?)?;
        let mut rows = face_annotation_points(&doc);
        rows.extend(lip_sides::snapshot_pair(&dir.join("lip-sides.json"))?);
        let (_, mut locators) = studio_inputs(&root, &name)?;
        let head: Head = serde_json::from_slice(&fs::read(env::var("FACEIT_BATCH_INPUT")?)?)?;
        [locators.eye_pivot_l, locators.eye_pivot_r] = head.eyes.map(|p| p.map(Vec3::from));
        let oral: Oral = serde_json::from_slice(&fs::read(env::var("FACEIT_ORAL_SAMPLE")?)?)?;
        let mouths = oral
            .objects
            .into_iter()
            .enumerate()
            .map(mouth)
            .collect::<Result<Vec<_>>>()?;
        let count = head.positions.len();
        let geometry = PreviewGeometry::sample(
            head.positions.into_iter().map(Vec3::from).collect(),
            head.triangles,
            mouths,
        );
        use crate::face::expression_set::ExpressionSet;
        for set in ExpressionSet::ALL.into_iter().skip(1) {
            if set == ExpressionSet::Tongue && locators.tongue.is_none() {
                continue;
            }
            let poses = crate::face::jaw_package::preview_set(&rows, &locators, set)?;
            let mesh = geometry.bake_set(&rows, &locators, set)?;
            let bytes = geometry.encode_shapes(&rows, &locators, &mesh)?;
            let loaded = geometry.decode_shapes(&rows, &locators, set, &bytes)?;
            assert_eq!(loaded.offsets, mesh.offsets);
            assert!(loaded.entries == mesh.entries);
            let mut changed = rows.clone();
            changed[0].position.x += 0.001;
            assert!(
                geometry
                    .decode_shapes(&changed, &locators, set, &bytes)
                    .is_err()
            );
            assert!(mesh.names.iter().eq(poses.iter().map(|p| &p.label)));
            assert!(mesh.entries.iter().flatten().all(|x| x.is_finite()));
            assert!(
                mesh.entries.iter().any(|v| v[3] > 0.
                    && v[3] < 64.
                    && Vec3::new(v[0], v[1], v[2]).length() > 1e-5)
            );
            eprintln!("{set:?} poses {}", poses.len());
        }
        let runtime = geometry.bake(&rows, &locators)?;
        let bytes = geometry.encode_shapes(&rows, &locators, &runtime)?;
        let loaded = geometry.decode_shapes(
            &rows,
            &locators,
            crate::face::expression_set::ExpressionSet::Arkit,
            &bytes,
        )?;
        assert!(loaded.offsets == runtime.offsets && loaded.entries == runtime.entries);
        assert_eq!(runtime.names, oral.labels);
        assert_eq!(runtime.names.len(), 53);
        let entries = |i: usize| {
            &runtime.entries[runtime.offsets[i] as usize..runtime.offsets[i + 1] as usize]
        };
        assert_eq!(entries(2), entries(count + 2));
        for i in [0, 1, count + 3, runtime.offsets.len() - 2] {
            assert!(entries(i).is_empty());
        }
        let jaw = runtime.index_of("jawOpen").context("jawOpen")?;
        let moving = |i| {
            entries(i)
                .iter()
                .any(|e| e[3] == jaw as f32 && Vec3::new(e[0], e[1], e[2]).length() > 1e-4)
        };
        let head_count = (2..count + 2).filter(|&i| moving(i)).count();
        let oral_count = (count + 4..runtime.offsets.len() - 1)
            .filter(|&i| moving(i))
            .count();
        eprintln!(
            "{name} jawOpen head={head_count} oral={oral_count} entries={}",
            runtime.entries.len()
        );
        ensure!(head_count > 0 && oral_count > 0);
        Ok(())
    }

    #[test]
    #[ignore = "requires isolated head, oral and action snapshots"]
    fn classic_full_mesh_tracks() -> Result<()> {
        #[derive(Deserialize)]
        struct Parts {
            parts: Vec<Object>,
        }
        let root = PathBuf::from(env::var("FACEIT_SNAPSHOT")?);
        let name = env::var("FACEIT_APPLIED_MODEL")?;
        let scratch = root.join("scratch");
        let (points, locators) = studio_inputs(&root, &name)?;
        let assets = FaceItAssets::load()?;
        let binding = ClassicBinding::fit(&assets, &template(&assets)?, &points, &locators)?;
        let head: Head =
            serde_json::from_slice(&fs::read(root.join(format!("{name}.batch-input.json")))?)?;
        let raw: Parts =
            serde_json::from_slice(&fs::read(root.join(format!("{name}.parts.json")))?)?;
        let mouths = raw
            .parts
            .into_iter()
            .enumerate()
            .map(mouth)
            .collect::<Result<Vec<_>>>()?;
        let eyes: Vec<Object> =
            serde_json::from_slice(&fs::read(scratch.join(format!("{name}.eyes.json")))?)?;
        let coords: Vec<_> = eyes
            .iter()
            .map(|o| {
                o.positions
                    .iter()
                    .copied()
                    .map(Vec3::from)
                    .collect::<Vec<_>>()
            })
            .collect();
        let v: Vec<_> = head.positions.into_iter().map(Vec3::from).collect();
        let mut parts = vec![ClassicPart {
            node: 0,
            primitive: 0,
            mesh: ClassicMesh::Head(&v, &head.triangles),
        }];
        for m in &mouths {
            parts.push(ClassicPart {
                node: parts.len(),
                primitive: m.primitive,
                mesh: ClassicMesh::Mouth(m),
            });
        }
        for (obj, vertices) in eyes.iter().zip(&coords) {
            ensure!(vertices.len() > 3 && !obj.triangles.is_empty());
            let mesh = match obj.group.as_str() {
                "faceit_left_eyeball" => ClassicMesh::LeftEye(vertices),
                "faceit_right_eyeball" => ClassicMesh::RightEye(vertices),
                "faceit_eyelashes" => ClassicMesh::Eyelashes(vertices, &obj.triangles),
                _ => anyhow::bail!("未知眼部组"),
            };
            parts.push(ClassicPart {
                node: parts.len(),
                primitive: 0,
                mesh,
            });
        }
        compare_full_sets(&binding, &parts, &scratch, &name, locators.tongue.is_some())
    }

    fn compare_full_sets(
        binding: &ClassicBinding,
        parts: &[ClassicPart<'_>],
        scratch: &std::path::Path,
        name: &str,
        has_tongue: bool,
    ) -> Result<()> {
        use crate::face::expression_set::ExpressionSet;
        let mut ok = true;
        for (set, key, count) in [
            (ExpressionSet::Audio2Face, "A2F", 46),
            (ExpressionSet::Tongue, "TONGUE", 11),
            (ExpressionSet::Phoneme, "PHONEMES", 21),
            (ExpressionSet::Arkit, "ARKIT", 52),
        ] {
            if set == ExpressionSet::Tongue && !has_tongue {
                continue;
            }
            let dir = scratch.join(format!("{name}.{key}"));
            let labels: Vec<String> = serde_json::from_slice(&fs::read(dir.join("labels.json"))?)?;
            let frames = binding.graph().classic_local_peaks(&set.file()?)?;
            assert_eq!(labels.len(), count + 1);
            assert!(
                frames.iter().map(|f| &f.label).eq(&labels),
                "{key} {labels:?}"
            );
            let baked = binding.bake_parts(parts, &frames, 0.)?;
            assert_eq!(baked.len(), parts.len());
            for (i, (out, part)) in baked.iter().zip(parts).enumerate() {
                let (rest, group): (&[Vec3], &str) = match part.mesh {
                    ClassicMesh::Head(v, _) => (v, "head"),
                    ClassicMesh::Mouth(m) => (&m.positions, &m.node),
                    ClassicMesh::SharedEyes(v, _) => (v, "shared"),
                    ClassicMesh::LeftEye(v) => (v, "left"),
                    ClassicMesh::RightEye(v) => (v, "right"),
                    ClassicMesh::FacialHair(v, _) | ClassicMesh::Eyelashes(v, _) => (v, "lash"),
                };
                assert_eq!(out.node, i);
                assert_eq!(out.morphs.vertex_count, rest.len());
                assert!(out.morphs.shapes.iter().map(|s| &s.name).eq(&labels));
                let label = format!("{name} {key} {i} {group} n={}", rest.len());
                ok &= compare(
                    rest,
                    &out.morphs,
                    Some(dir.join(format!("{i}.f32"))),
                    &label,
                )? < 1e-5;
            }
        }
        ensure!(ok, "完整网格超差");
        Ok(())
    }

    #[test]
    #[ignore = "requires isolated head, oral and action snapshots"]
    fn classic_batch_tracks() -> Result<()> {
        let root = PathBuf::from(env::var("FACEIT_SNAPSHOT")?);
        let (points, locators) = studio_inputs(&root, &env::var("FACEIT_APPLIED_MODEL")?)?;
        let assets = FaceItAssets::load()?;
        let binding = ClassicBinding::fit(&assets, &template(&assets)?, &points, &locators)?;
        let action = ExpressionFile::parse(&fs::read(env::var("FACEIT_CLASSIC_ACTION")?)?)?;
        let frames = binding.graph().classic_local_peaks(&action)?;
        let oral_path = PathBuf::from(env::var("FACEIT_ORAL_SAMPLE")?);
        let oral: Oral = serde_json::from_slice(&fs::read(&oral_path)?)?;
        assert_eq!(frames.len(), 53);
        assert!(frames.iter().map(|f| &f.label).eq(&oral.labels));
        let mouths = oral
            .objects
            .into_iter()
            .enumerate()
            .map(mouth)
            .collect::<Result<Vec<_>>>()?;
        let head: Head = serde_json::from_slice(&fs::read(env::var("FACEIT_BATCH_INPUT")?)?)?;
        let v: Vec<_> = head.positions.into_iter().map(Vec3::from).collect();
        let lash = head.lash.map(|i| v[i]);
        let eyes = head
            .eyes
            .map(|e| e.map(|p| [Vec3::X, Vec3::Y, Vec3::Z].map(|d| Vec3::from(p) + 0.01 * d)));
        let mut parts = vec![ClassicPart {
            node: 2,
            primitive: 0,
            mesh: ClassicMesh::Eyelashes(&lash, &[[0, 1, 2]]),
        }];
        for (primitive, eye) in eyes.iter().enumerate() {
            if let Some(e) = eye {
                parts.push(ClassicPart {
                    node: 1,
                    primitive,
                    mesh: if primitive == 0 {
                        ClassicMesh::LeftEye(e)
                    } else {
                        ClassicMesh::RightEye(e)
                    },
                });
            }
        }
        for m in &mouths {
            parts.push(ClassicPart {
                node: 3,
                primitive: m.primitive,
                mesh: ClassicMesh::Mouth(m),
            });
        }
        parts.push(ClassicPart {
            node: 0,
            primitive: 0,
            mesh: ClassicMesh::Head(&v, &head.triangles),
        });
        let baked = binding.bake_parts(&parts, &frames, 0.)?;
        assert_eq!(parts.len(), baked.len());
        let mut ok = true;
        for (part, out) in parts.iter().zip(baked) {
            assert_eq!((part.node, part.primitive), (out.node, out.primitive));
            let (rest, path, label): (&[Vec3], _, _) = match part.mesh {
                ClassicMesh::Head(v, _) => (
                    v,
                    Some(PathBuf::from(env::var("FACEIT_BAKE_SAMPLE")?).with_extension("f32")),
                    "head",
                ),
                ClassicMesh::Mouth(m) => (
                    &m.positions,
                    Some(oral_path.with_extension(format!("{}.f32", m.primitive))),
                    m.node.as_str(),
                ),
                ClassicMesh::SharedEyes(v, _)
                | ClassicMesh::LeftEye(v)
                | ClassicMesh::RightEye(v) => (v, None, "eye"),
                ClassicMesh::FacialHair(v, _) | ClassicMesh::Eyelashes(v, _) => (v, None, "lash"),
            };
            assert_eq!(out.weights.len(), rest.len());
            assert_eq!(out.morphs.vertex_count, rest.len());
            assert!(out.morphs.shapes.iter().map(|s| &s.name).eq(&oral.labels));
            ok &= compare(rest, &out.morphs, path, label)? < 1e-5;
        }
        ensure!(ok, "自主多图元轨迹超差");
        Ok(())
    }
}
