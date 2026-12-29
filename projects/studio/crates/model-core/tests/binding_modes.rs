//! Local integration tests. Only the transfer regression needs licensed data.
#[test]
#[ignore = "requires converted SMPL-X and local character assets"]
fn real_template_transfer_preserves_limb_isolation() -> Result<()> {
    let template = Path::new("../../../../assets/smplx/neutral.smplx.json");
    for name in [
        MODEL,
        "../../../../workspace/characters/role-1.glb",
        "../../../../workspace/characters/nren-12_preview.glb",
    ] {
        let path = Path::new(name);
        let m = load_glb_with_binding(path, &BindingMode::Smplx(template.into()))?;
        assert_eq!(m.weights.solver, "smplx-transfer");
        let local = load_glb_with_binding(path, &BindingMode::Adaptive)?;
        let changed = m
            .vertices
            .iter()
            .zip(&local.vertices)
            .filter(|(a, b)| a.joints != b.joints || a.weights != b.weights)
            .count();
        eprintln!("{name}: {changed} changed vertices");
        ensure!(changed > 0, "template had no effect");
        let skin = model_core::skinning::check_weights(&m.weights, &m.body_mesh, &m.skeleton);
        let bind = model_core::pose::RigBind::build(&m.skeleton);
        let (_, motion, _) = model_core::pose::run_probes(&bind, &m.body_mesh, &m.weights);
        for check in skin.checks.iter().chain(&motion.checks) {
            if !check.passed {
                eprintln!("{name} [FAIL] {} {}", check.label, check.detail);
            }
            if check.label.contains("isolation")
                || check.label.starts_with("finger stretch")
                || check.label == "torso_twist"
                || check.label.contains("jaw")
            {
                ensure!(check.passed, "{name} {} {}", check.label, check.detail);
            }
        }
    }
    Ok(())
}
use anyhow::{Result, ensure};
use model_core::{
    export::export_glb,
    loader::{BindingMode, load_glb_with_binding},
};
use std::path::Path;

const MODEL: &str = "../../../../workspace/characters/role-1_export.glb";

#[test]
#[ignore = "requires role-1_export.glb"]
fn explicit_failures_and_auto_fallback() -> Result<()> {
    let model = Path::new(MODEL);
    let missing = model.with_extension("missing-template.json");
    ensure!(!missing.try_exists()?);
    let adaptive = load_glb_with_binding(model, &BindingMode::Adaptive)?;
    for mode in [BindingMode::Original, BindingMode::Smplx(missing.clone())] {
        assert!(load_glb_with_binding(model, &mode).is_err());
    }
    let auto = load_glb_with_binding(
        model,
        &BindingMode::Auto {
            template: Some(missing),
        },
    )?;
    assert_eq!(auto.weights.solver, adaptive.weights.solver);
    assert_eq!(auto.vertices.len(), adaptive.vertices.len());
    for (a, b) in auto.vertices.iter().zip(&adaptive.vertices) {
        assert_eq!(a.joints, b.joints);
        assert_eq!(a.weights, b.weights);
    }
    Ok(())
}

#[test]
#[ignore = "requires role-1_export.glb and scratch space for a standalone GLB"]
fn exported_sha_keeps_original_skin_without_annotations() -> Result<()> {
    for name in [MODEL, "../../../../workspace/characters/nren-12_preview.glb"] {
        compare_export(Path::new(name))?;
    }
    Ok(())
}

fn compare_export(model: &Path) -> Result<()> {
    let expected = load_glb_with_binding(model, &BindingMode::Adaptive)?;
    let output = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("binding-roundtrip-{}.glb", std::process::id()));
    export_glb(model, &output)?;
    let loaded = load_glb_with_binding(&output, &BindingMode::Original);
    let auto = load_glb_with_binding(&output, &BindingMode::Auto { template: None });
    std::fs::remove_file(output)?;
    let actual = loaded?;
    assert_eq!(auto?.weights.solver, "original");
    assert_eq!(actual.weights.solver, "original");
    assert_eq!(actual.vertices.len(), expected.vertices.len());
    assert_eq!(actual.skeleton.bones.len(), expected.skeleton.bones.len());
    for (i, (a, b)) in actual.vertices.iter().zip(&expected.vertices).enumerate() {
        for (index, weight) in b.joints.iter().zip(b.weights).filter(|(_, w)| *w > 0.) {
            let name = &expected.skeleton.bones[*index as usize].name;
            let sum: f32 = a
                .joints
                .iter()
                .zip(a.weights)
                .filter(|(j, _)| actual.skeleton.bones[**j as usize].name == *name)
                .map(|(_, w)| w)
                .sum();
            ensure!(
                (sum - weight).abs() < 1e-5,
                "vertex {i} {name}: {weight} -> {sum}"
            );
        }
    }
    Ok(())
}
