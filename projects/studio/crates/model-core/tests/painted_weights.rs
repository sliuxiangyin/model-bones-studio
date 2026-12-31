//! 使用模型副本执行真实权重读写，并直接读取导出 GLB 的关节与权重访问器。
use anyhow::Result;
use model_core::loader::{self, painted};
use std::{collections::BTreeMap, fs, path::Path};

#[test]
#[ignore = "需要仓库模型"]
fn painted_round_trip() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../workspace/characters");
    for name in ["nren-12_preview.glb", "role-1_export.glb"] {
        let tmp = model_core::project::workdir()?.join(format!("painted-test-{name}"));
        fs::create_dir_all(&tmp)?;
        exercise(&root, &tmp, name)?;
        assert_eq!(fs::read_dir(&tmp)?.count(), 1, "模型目录只应有 GLB");
    }
    Ok(())
}
#[test]
#[ignore = "需要含手绘层的隔离工程"]
fn painted_reload() -> Result<()> {
    let input = std::path::PathBuf::from(std::env::var("MODEL_BONES_TEST_MODEL")?);
    let path = model_core::project::data_path(
        &input,
        model_core::project::Group::Skin,
        model_core::project::files::PAINTED_WEIGHTS,
    )?;
    let bytes = fs::read(&path)?;
    let record = loader::partition::Editor::open(&input, true)?
        .unwrap()
        .record;
    let (mut loaded, _, _) = loader::load_partition_candidate(&input, record.clone())?;
    model_core::arp::runtime::attach_runtime_rig(&input, &mut loaded)?;
    let data: serde_json::Value = serde_json::from_slice(&bytes)?;
    let rows = data["vertices"].as_object().unwrap();
    assert!(!rows.is_empty());
    let body: Vec<_> = loaded
        .parts
        .iter()
        .filter(|p| p.is_body)
        .flat_map(|p| &loaded.vertices[p.vertex_start..p.vertex_start + p.vertex_count])
        .collect();
    for (key, value) in rows {
        let i: usize = key.parse()?;
        let v = body[i];
        let (old, weights): ([u32; 4], [f32; 4]) = serde_json::from_value(value.clone())?;
        assert_eq!(v.weights, weights);
        for slot in 0..4 {
            if weights[slot] > 0. {
                assert_eq!(
                    loaded.skeleton.bones[v.joints[slot] as usize].name,
                    data["bones"][old[slot] as usize].as_str().unwrap(),
                    "vertex {i} slot {slot}"
                );
            }
        }
        assert!(!loaded.full_skin.contains_key(&i));
    }
    eprintln!("verified {} painted rows", rows.len());
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../workspace/tests/paint-repro");
    if fixture.is_dir() && path.canonicalize()?.starts_with(fixture.canonicalize()?) {
        record.publish(&input, &[], &[], &[])?;
        let mut reopened = loader::rebuild_body_binding(&input)?;
        model_core::arp::runtime::recalculate(&input, &mut reopened)?;
        let mut cached = loader::load_glb(&input)?;
        model_core::arp::runtime::attach_runtime_rig(&input, &mut cached)?;
        assert_eq!(loaded.weights.palette, reopened.weights.palette);
        assert_eq!(reopened.weights.palette, cached.weights.palette);
        for key in rows.keys() {
            let i: usize = key.parse()?;
            assert_eq!(
                loaded.weights.per_vertex[i].map(|v| (v.bone, v.weight)),
                reopened.weights.per_vertex[i].map(|v| (v.bone, v.weight))
            );
            assert_eq!(
                reopened.weights.per_vertex[i].map(|v| (v.bone, v.weight)),
                cached.weights.per_vertex[i].map(|v| (v.bone, v.weight))
            );
        }
        eprintln!("published and reopened");
    }
    assert_eq!(fs::read(path)?, bytes);
    eprintln!("loaded {} bones", loaded.skeleton.bones.len());
    Ok(())
}
fn exercise(root: &Path, tmp: &Path, name: &str) -> Result<()> {
    let input = tmp.join(name);
    fs::copy(root.join(name), &input)?;
    let original = loader::load_glb(&input)?;
    let part = original
        .parts
        .iter()
        .find(|p| p.is_body && p.index_count > 0)
        .unwrap();
    let first = original
        .parts
        .iter()
        .take_while(|p| p.vertex_start != part.vertex_start)
        .filter(|p| p.is_body)
        .map(|p| p.vertex_count)
        .sum::<usize>();
    let ids = original
        .skeleton
        .bones
        .iter()
        .enumerate()
        .filter(|(_, b)| b.deform)
        .map(|(i, _)| i as u32)
        .take(2)
        .collect::<Vec<_>>();
    let row = ([ids[0], ids[1], 0, 0], [0.75, 0.25, 0., 0.]);
    let save = |i, slots| {
        painted::save(
            &input,
            &original.body_mesh,
            &original.skeleton,
            &BTreeMap::from([(i, slots)]),
        )
    };
    let path = save(first, row)?;
    save(first + 1, row)?;
    let before = fs::read(&path)?;
    assert!(save(usize::MAX, row).is_err());
    assert!(save(first, (row.0, [0.5; 4])).is_err());
    assert_eq!(fs::read(&path)?, before);
    let loaded = loader::load_glb(&input)?;
    for i in 0..2 {
        let v = &loaded.vertices[part.vertex_start + i];
        assert_eq!((v.joints, v.weights), row);
        assert_eq!(loaded.weights.per_vertex[first + i][0].weight, 0.75);
    }
    let output = painted::export_copy(&input)?;
    assert_ne!(output, painted::export_copy(&input)?);
    assert_eq!(fs::read(&input)?, fs::read(root.join(name))?);
    let file = gltf::Gltf::open(output)?;
    let index = original
        .parts
        .iter()
        .filter(|p| p.index_count > 0)
        .position(|p| p.vertex_start == part.vertex_start)
        .unwrap();
    let mesh = file.meshes().nth(index).unwrap();
    let primitive = mesh.primitives().next().unwrap();
    let reader = primitive.reader(|_| file.blob.as_deref());
    assert_eq!(
        reader.read_joints(0).unwrap().into_u16().next().unwrap(),
        row.0.map(|v| v as u16)
    );
    assert_eq!(
        reader.read_weights(0).unwrap().into_f32().next().unwrap(),
        row.1
    );
    fs::write(&path, b"invalid")?;
    assert!(save(first, row).is_err());
    assert_eq!(fs::read(path)?, b"invalid");
    Ok(())
}
