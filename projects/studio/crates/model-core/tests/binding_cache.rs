//! Run with cargo test --locked -p model-core --test binding_cache -- --ignored --nocapture
use anyhow::Result;
use model_core::{
    export::export_glb,
    loader::{self, LoadedCharacter},
    skinning::{JawRegion, NearestSegmentSolver},
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn compare(a: &LoadedCharacter, b: &LoadedCharacter) {
    assert_eq!(a.hand_rebuilt, b.hand_rebuilt);
    let jaw = |j: JawRegion| {
        (
            j.condyle.to_array().map(f32::to_bits),
            j.chin.to_array().map(f32::to_bits),
            j.mouth_line_z.map(f32::to_bits),
            j.band.to_bits(),
            j.gated,
        )
    };
    assert_eq!(a.weights.jaw_region.map(jaw), b.weights.jaw_region.map(jaw));
    assert_eq!(a.weights.solver, b.weights.solver);
    assert_eq!(a.weights.palette, b.weights.palette);
    assert_eq!(a.weights.per_vertex.len(), b.weights.per_vertex.len());
    for (i, (x, y)) in a
        .weights
        .per_vertex
        .iter()
        .zip(&b.weights.per_vertex)
        .enumerate()
    {
        let bits = |inf: model_core::skinning::Influence| (inf.bone, inf.weight.to_bits());
        assert_eq!(x.map(bits), y.map(bits), "body vertex {i}");
    }
    assert_eq!(a.vertices.len(), b.vertices.len());
    for (i, (x, y)) in a.vertices.iter().zip(&b.vertices).enumerate() {
        assert_eq!(x.joints, y.joints, "joints {i}");
        assert_eq!(
            x.weights.map(f32::to_bits),
            y.weights.map(f32::to_bits),
            "weights {i}"
        );
    }
}

fn compare_export(path: &Path, model: &LoadedCharacter) -> Result<()> {
    let doc = gltf::Gltf::open(path)?;
    let mut vertices = model.vertices.iter();
    for p in doc.meshes().flat_map(|m| m.primitives()) {
        let reader = p.reader(|_| doc.blob.as_deref());
        let joints = reader.read_joints(0).unwrap().into_u16();
        let weights = reader.read_weights(0).unwrap().into_f32();
        assert_eq!(joints.count(), weights.count());
        let joints = reader.read_joints(0).unwrap().into_u16();
        let weights = reader.read_weights(0).unwrap().into_f32();
        for (j, w) in joints.zip(weights) {
            let vertex = vertices.next().unwrap();
            assert_eq!(vertex.joints, j.map(u32::from));
            assert_eq!(vertex.weights.map(f32::to_bits), w.map(f32::to_bits));
        }
    }
    assert_eq!(vertices.len(), 0);
    Ok(())
}

fn exercise(model: &Path, cache: &Path, mode: &str) -> Result<()> {
    if mode != "normal" {
        let direct = loader::load_glb_with_solver(model, &NearestSegmentSolver::default())?;
        compare(&direct, &loader::load_glb(model)?);
        assert!(cache.is_file() || !cache.exists());
        return Ok(());
    }
    let (baseline, timing) = loader::load_glb_profiled(model)?;
    assert!(!timing.solve.is_zero() && !timing.local_rules.is_zero());
    assert!(!cache.exists());
    let cold = loader::load_glb(model)?;
    compare(&baseline, &cold);
    let mut entries = fs::read_dir(cache)?;
    let file = entries.next().unwrap()?.path();
    assert!(entries.next().is_none());
    let bytes = fs::read(&file)?;
    let (hot, _, _) = loader::load_glb_with_images(model)?;
    compare(&cold, &hot);
    let out = model.with_extension("export.glb");
    export_glb(model, &out)?;
    compare_export(&out, &baseline)?;
    eprintln!(
        "{} body={} vertices={} hands={:?} cache_bytes={}",
        model.display(),
        cold.weights.per_vertex.len(),
        cold.vertices.len(),
        cold.hand_rebuilt,
        bytes.len()
    );
    let mut damaged = bytes.clone();
    *damaged.last_mut().unwrap() ^= 1;
    fs::write(&file, &damaged)?;
    compare(&cold, &loader::load_glb_profiled(model)?.0);
    assert_eq!(fs::read(&file)?, damaged);
    compare(&cold, &loader::load_glb(model)?);
    assert_eq!(fs::read(&file)?, bytes);
    Ok(())
}

#[test]
#[ignore = "requires local character GLBs and sidecars"]
fn real_bindings() -> Result<()> {
    if let Ok(mode) = std::env::var("MBIND_TEST_CHILD") {
        return exercise(
            Path::new(&std::env::var_os("MBIND_TEST_MODEL").unwrap()),
            Path::new(&std::env::var_os("MODEL_BONES_BINDING_CACHE_DIR").unwrap()),
            &mode,
        );
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let assets = root.join("../../../../workspace/characters");
    let dir = root
        .join("tests")
        .join(format!("bindings-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let dir = Scratch(dir);
    for stem in ["nren-12_preview", "role-1_export"] {
        for suffix in [
            ".glb",
            ".body-landmarks.json",
            ".part-classification.json",
            "_hand_joints.json",
        ] {
            let name = format!("{stem}{suffix}");
            if assets.join(&name).try_exists()? {
                fs::copy(assets.join(&name), dir.0.join(&name))?;
            }
        }
        for mode in ["normal", "disabled", "unwritable"] {
            if mode != "normal" && stem != "nren-12_preview" {
                continue;
            }
            let cache = dir.0.join(format!("{stem}-{mode}"));
            if mode == "unwritable" {
                fs::write(&cache, b"file, not directory")?;
            }
            let mut child = Command::new(std::env::current_exe()?);
            child
                .args(["--ignored", "--nocapture", "--exact", "real_bindings"])
                .env("MBIND_TEST_CHILD", mode)
                .env("MBIND_TEST_MODEL", dir.0.join(format!("{stem}.glb")))
                .env("MODEL_BONES_BINDING_CACHE_DIR", &cache)
                .env("MODEL_BONES_BINDING_CACHE_TRACE", "1")
                .env_remove("MODEL_BONES_DISABLE_BINDING_CACHE");
            if mode == "disabled" {
                child.env("MODEL_BONES_DISABLE_BINDING_CACHE", "1");
            }
            let out = child.output()?;
            let log = String::from_utf8_lossy(&out.stderr);
            eprintln!("{log}");
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stdout)
            );
            match mode {
                "normal" => {
                    assert_eq!(log.matches("[binding-cache] hit").count(), 2);
                    assert_eq!(log.matches("[binding-cache] miss").count(), 2);
                    assert_eq!(log.matches("[binding-cache] stored").count(), 2);
                }
                "disabled" => assert!(!log.contains("[binding-cache]")),
                _ => assert!(log.contains("write skipped")),
            }
        }
    }
    Ok(())
}
