use super::*;

#[test]
#[ignore = "requires isolated annotated project and full Classic bake"]
fn annotated_shapes_roundtrip() -> Result<()> {
    use crate::{
        annotation::{face_annotation_points, lip_sides},
        face::{
            expression_set::{ExpressionBatch, ExpressionSet},
            faceit::load_document,
        },
        loader::expression_preview::{PreviewGeometry, pack},
        project::{Group, WORKDIR_ENV, paths_for},
    };
    let root = Path::new(&std::env::var_os(WORKDIR_ENV).context("需要隔离工作目录")?)
        .canonicalize()?;
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../workspace/characters")
        .join(
            std::env::var("FACE_TEST_MODEL").unwrap_or_else(|_| "nren-12_preview.glb".into()),
        );
    let path = paths_for(&input)?.file(Group::Morphs, "face-shapes-selected.bin");
    fs::create_dir_all(path.parent().unwrap())?;
    ensure!(
        path.parent().unwrap().canonicalize()?.starts_with(&root) && !path.try_exists()?,
        "请使用全新隔离副本"
    );
    let mut rows = face_annotation_points(&load_document(&input)?.context("缺少标注")?);
    lip_sides::append(&input, &mut rows)?;
    let mut character = loader::load_glb(&input)?;
    if std::env::var_os("FACE_TEST_UNASSIGN_TONGUE").is_some() {
        use crate::face::parts::PartKind;
        let sidecar = paths_for(&input)?.file(
            Group::Annotations,
            crate::project::files::PART_CLASSIFICATION,
        );
        ensure!(!sidecar.try_exists()?, "测试不覆盖已有部件指定");
        let manual: Vec<_> = character
            .classifications
            .iter()
            .filter(|c| c.kind == PartKind::Tongue)
            .map(|c| (c.node.clone(), c.primitive, PartKind::Unknown))
            .collect();
        ensure!(!manual.is_empty(), "需要原本有舌头的样本");
        loader::write_part_classifications(&input, &character.part_signature, &manual)?;
        character = loader::load_glb(&input)?;
        assert!(
            loader::mouth::build_faceit_locators(&character)
                .tongue
                .is_none()
        );
    }
    let loc = loader::mouth::build_faceit_locators(&character);
    let shell = loader::welded_head_shell(&character).context("缺少头壳")?;
    let geometry = PreviewGeometry::capture(&character, shell).context("缺少部件")?;
    let sets = ExpressionSet::ALL;
    let pages = geometry.map_baked_sets(
        &rows,
        &loc,
        &sets,
        |set| eprintln!("{}", set.label()),
        |batch, mesh| Ok((batch, geometry.encode_shapes(&rows, &loc, &mesh)?)),
    )?;
    let bytes = pack(pages)?;
    fs::File::create_new(&path)?.write_all(&bytes)?;
    let expected = ExpressionSet::available(&sets, loc.tongue.is_some());
    let names: Vec<_> = ExpressionBatch::plan(&expected)?
        .into_iter()
        .flat_map(|b| b.names)
        .collect();
    let restored = project_pages(&input, &character)?;
    assert_eq!(
        restored
            .iter()
            .flat_map(|p| &p.names[1..])
            .collect::<Vec<_>>(),
        names.iter().collect::<Vec<_>>()
    );
    let output = path.with_extension("glb");
    let report = export_checked(&input, &output, Some(&names))?;
    eprintln!(
        "{} bytes, empty targets {}, skin {}",
        bytes.len(),
        report["emptyTargets"],
        report["skinName"]
    );
    let file = fs::read(output)?;
    let doc = gltf::Gltf::from_slice(&file)?;
    verify::roundtrip(&input, &file, &doc, &character, &restored, &names, &report)?;
    assert_eq!(doc.skins().count(), 1);
    let skin = doc.skins().next().unwrap();
    assert_eq!(skin.name(), Some(report["skinName"].as_str().unwrap()));
    assert_eq!(
        skin.joints().count(),
        report["boneCount"].as_u64().unwrap() as usize
    );
    let count = if loc.tongue.is_some() { 130 } else { 119 };
    assert_eq!(names.len(), count);
    let mut moved = vec![false; count];
    for mesh in doc.meshes().filter(|m| m.weights().is_some()) {
        assert_eq!(mesh.weights().unwrap(), vec![0.; count]);
        let primitive = mesh.primitives().next().unwrap();
        assert_eq!(primitive.morph_targets().count(), count);
        for (i, (positions, _, _)) in primitive
            .reader(|_| doc.blob.as_deref())
            .read_morph_targets()
            .enumerate()
        {
            for delta in positions.context("缺少形态位移")? {
                assert!(delta.iter().all(|x| x.is_finite()));
                moved[i] |= delta != [0.; 3];
            }
        }
    }
    let empty: Vec<_> = names
        .iter()
        .zip(moved)
        .filter_map(|(name, active)| (!active).then_some(name))
        .collect();
    assert_eq!(json!(empty), report["emptyTargets"]);
    assert!(
        empty
            .iter()
            .all(|name| loc.tongue.is_none() && name.as_str() == "tongueOut"),
        "无位移的键 {empty:?}"
    );
    Ok(())
}

#[test]
fn all_presets_glb_roundtrip() -> Result<()> {
    use crate::face::expression_set::{ExpressionBatch, ExpressionSet};
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../workspace/characters/nren-12_preview.glb");
    let character = loader::load_glb(&input)?;
    let start = character
        .parts
        .iter()
        .filter(|p| p.index_count > 0 && p.vertex_count > 0)
        .min_by_key(|p| p.vertex_count)
        .unwrap()
        .vertex_start;
    let mut pages = vec![];
    let mut names = vec![];
    for batch in ExpressionBatch::plan(&ExpressionSet::ALL)? {
        let count = batch.names.len() as u32;
        let mut offsets = vec![0; character.vertices.len() + 1];
        offsets[start + 1..].fill(count);
        names.extend(batch.names.clone());
        pages.push(MorphRuntime {
            names: std::iter::once("neutral".into())
                .chain(batch.names)
                .collect(),
            offsets,
            entries: (1..=count).map(|i| [0.01, 0.02, 0.03, i as f32]).collect(),
            max_entries_per_vertex: count,
            touched_vertices: 1,
        });
    }
    let (report, file) = build_with_pages(&input, character, pages)?;
    assert_eq!(report["targetCount"], 130);
    assert_eq!(report["emptyTargets"], json!([]));
    assert_eq!(report["skinName"], "ARP Skeleton");
    assert_eq!(report["missingBones"], json!([]));
    assert!(names.contains(&"tongueOut.001".to_owned()));
    let doc = gltf::Gltf::from_slice(&file)?;
    let root: Value = serde_json::from_slice(&gltf::binary::Glb::from_slice(&file)?.json)?;
    let mesh = doc.meshes().find(|m| m.weights().is_some()).unwrap();
    assert_eq!(
        root["meshes"][mesh.index()]["extras"]["targetNames"],
        json!(names)
    );
    assert_eq!(mesh.weights().unwrap(), &[0.; 130]);
    assert_eq!(
        doc.skins().next().unwrap().joints().count(),
        report["boneCount"].as_u64().unwrap() as usize
    );
    let primitive = mesh.primitives().next().unwrap();
    let reader = primitive.reader(|_| doc.blob.as_deref());
    let mut count = 0;
    for (positions, _, _) in reader.read_morph_targets() {
        assert_eq!(positions.unwrap().next().unwrap(), [0.01, 0.03, -0.02]);
        count += 1;
    }
    assert_eq!(count, 130);
    Ok(())
}

#[test]
fn blink_normals_round_trip_as_glb_endpoint_deltas() -> Result<()> {
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../workspace/characters/nren-12_preview.glb");
    use crate::project::{Group, data_path, files, workdir};
    let fixture = workdir()?.join("blink-export.glb");
    fs::create_dir_all(fixture.parent().unwrap())?;
    fs::copy(&input, &fixture)?;
    let morphs = data_path(&fixture, Group::Morphs, files::FACEIT_MORPHS)?;
    fs::copy(
        input.with_file_name("nren-12_preview_faceit_morphs.json"),
        morphs,
    )?;
    // Use the old fixture only as synthetic endpoint input for the writer test.
    let character = loader::load_glb(&fixture)?;
    let (start, map) = loader::head_shell_morph_map(&character).unwrap();
    let shell = loader::welded_head_shell(&character).unwrap().mesh;
    let project = crate::face::sculpt::Project::open(
        &data_path(&fixture, Group::Morphs, files::FACEIT_MORPHS)?,
        shell.positions,
        shell.triangles,
    )?;
    let mut rt = MorphRuntime::build(&project.merged, &map, start, character.vertices.len())?;
    rt.names.insert(0, "neutral".into());
    for e in &mut rt.entries {
        e[3] += 1.;
    }
    let (report, file) = build_with_pages(&fixture, character, vec![rt])?;
    assert!(
        report["targetNames"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n != "neutral")
    );
    let glb = gltf::binary::Glb::from_slice(&file)?;
    let json: Value = serde_json::from_slice(&glb.json)?;
    let doc = gltf::Gltf::from_slice(&file)?;
    let mut found = vec![];
    for mesh in doc.meshes() {
        let names = &json["meshes"][mesh.index()]["extras"]["targetNames"];
        for primitive in mesh.primitives() {
            let reader = primitive.reader(|_| doc.blob.as_deref());
            for (slot, (positions, normals, _)) in reader.read_morph_targets().enumerate() {
                let Some(normals) = normals else { continue };
                found.push(names[slot].as_str().unwrap());
                let base = reader.read_normals().unwrap();
                assert_eq!(base.len(), normals.len());
                assert_eq!(base.len(), positions.unwrap().len());
                let mut changed = 0;
                for (n, d) in base.zip(normals) {
                    let delta = Vec3::from(d);
                    let endpoint = Vec3::from(n) + delta;
                    assert!((endpoint.length() - 1.).abs() < 1e-4);
                    changed += usize::from(delta.length_squared() > 1e-8);
                }
                assert!(changed > 0);
            }
        }
    }
    found.sort_unstable();
    assert_eq!(found, ["eyeBlinkLeft", "eyeBlinkRight"]);
    Ok(())
}
