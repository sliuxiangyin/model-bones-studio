use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::collections::HashSet;

// Full default-human acceptance only. Older partial captures remain diagnostic inputs.
pub(super) fn validate(capture: &Value) -> Result<()> {
    let bones = capture["bones"].as_object().context("missing bones")?;
    let deform = bones.values().filter(|b| b["deform"] == true).count();
    ensure!(
        deform == 68 && capture["counts"]["deform"] == deform,
        "{deform} deform bones"
    );
    if capture["ik_grid"] == true {
        check_axes(&capture["ik_axes"])?;
    }
    for (key, count) in [
        ("body_cases", 6),
        ("upper_cases", 12),
        ("foot_cases", 10),
        ("foot_combos", 8),
        ("sequence_cases", 17),
        ("switch_cases", 24),
        (
            "mode_cases",
            if capture["ik_grid"] == true { 64 } else { 16 },
        ),
        ("twist_cases", 24),
        ("finger_cases", 22),
        ("thumb_cases", 10),
    ] {
        let cases = capture[key]
            .as_array()
            .with_context(|| format!("missing {key}"))?;
        ensure!(
            cases.len() == count,
            "{key}: expected {count}, got {}",
            cases.len()
        );
        if key == "mode_cases" && capture["ik_grid"] == true {
            for limb in cases.chunks_exact(16) {
                for (i, row) in limb.iter().enumerate() {
                    let expected = if i >= 4 && capture["ik_blend"] == true {
                        [0.25, 0.5, 0.75][(i - 4) / 4]
                    } else if row["mode"] == "auto" {
                        1.0
                    } else {
                        0.0
                    };
                    if capture["ik_blend"] == true || row.get("influence").is_some() {
                        ensure!(
                            row["influence"] == expected,
                            "wrong influence {}",
                            row["label"]
                        );
                    }
                }
            }
        }
        let mut labels = HashSet::new();
        for case in cases {
            let label = case["label"].as_str().context("missing frame label")?;
            ensure!(
                !label.is_empty() && labels.insert(label),
                "{key}: invalid label {label}"
            );
        }
    }
    for (id, control) in [
        ("hand_l", "c_hand_ik.l"),
        ("foot_l", "c_foot_ik.l"),
        ("hand_r", "c_hand_ik.r"),
        ("foot_r", "c_foot_ik.r"),
    ] {
        check_order(
            &capture["switch_cases"],
            id,
            &format!("switch/{id}"),
            &["ik", "fk", "return", "reverse_fk", "reverse_ik", "release"],
            false,
        )?;
        let modes = &capture["mode_cases"];
        check_order(
            modes,
            id,
            control,
            &["fk", "ik_return", "auto", "length"],
            capture["ik_grid"] == true,
        )?;
    }
    Ok(())
}

fn check_axes(axes: &Value) -> Result<()> {
    ensure!(axes.as_object().context("missing IK axes")?.len() == 16);
    for side in ["l", "r"] {
        for chain in ["ik", "ik_nostr"] {
            for stem in ["arm", "forearm", "thigh", "leg"] {
                let name = format!("{stem}_{chain}.{side}");
                let rows = axes[&name].as_array().with_context(|| name.clone())?;
                ensure!(rows.len() == 3, "missing axis for {name}");
                for (i, axis) in rows.iter().enumerate() {
                    let locked = i < 2 && matches!(stem, "forearm" | "leg");
                    ensure!(
                        axis[0] == locked && axis[1] == false,
                        "unsupported {name} axis {i}: {axis}"
                    );
                }
            }
        }
    }
    Ok(())
}

fn check_grid<'a>(
    mut grid: impl Iterator<Item = &'a Value>,
    id: &str,
    control: &str,
) -> Result<()> {
    let positions = [
        [0.03, 0.07, -0.04],
        [-0.12, 0.19, 0.09],
        [0.13, -0.17, 0.08],
        [-0.04, -0.03, -0.21],
    ];
    for i in 0..12 {
        let row = grid
            .next()
            .with_context(|| format!("missing grid {id} {i}"))?;
        ensure!(
            row["label"] == format!("{control}/auto_{}", i + 4)
                && row["mode"] == "auto"
                && row["length"] == [0.85, 1.0, 1.2][i / 4]
                && row["location"] == serde_json::json!(positions[i % 4]),
            "bad grid {id} {i}"
        );
    }
    ensure!(grid.next().is_none(), "extra grid case {id}");
    Ok(())
}

fn check_order(cases: &Value, id: &str, prefix: &str, phases: &[&str], grid: bool) -> Result<()> {
    let mut rows = cases
        .as_array()
        .context("missing switch inputs")?
        .iter()
        .filter(|c| c["id"] == id);
    for phase in phases {
        let label = format!("{prefix}/{phase}");
        let row = rows.next().with_context(|| format!("missing {label}"))?;
        ensure!(
            row["label"] == label,
            "expected {label}, got {}",
            row["label"]
        );
        if prefix.starts_with("c_") {
            ensure!(row["mode"] == *phase, "wrong mode for {label}");
        } else {
            let fk = matches!(*phase, "fk" | "reverse_fk");
            ensure!(row["fk"] == fk, "wrong FK flag for {label}");
            let twist = row["twist"].as_f64().context("missing twist")?;
            ensure!(
                (twist == 0.0) == (*phase == "release"),
                "wrong twist for {label}"
            );
        }
    }
    if grid {
        return check_grid(rows, id, prefix);
    }
    ensure!(rows.next().is_none(), "extra phase for {id}");
    Ok(())
}

pub(super) fn vertex_peak(
    samples: &[(glam::Vec3, Vec<(usize, f32)>)],
    actual: &[glam::Mat4],
    reference: &[glam::Mat4],
    scale: f32,
    label: &str,
    worst: &mut f32,
) {
    let previous = *worst;
    let mut index = 0;
    for (vertex, (p, row)) in samples.iter().enumerate() {
        let mut delta = glam::Vec3::ZERO;
        for &(j, w) in row {
            delta += (actual[j].transform_point3(*p) - reference[j].transform_point3(*p)) * w;
        }
        let error = delta.length() / scale;
        assert!(error.is_finite(), "{label} vertex {vertex}");
        if error > *worst {
            *worst = error;
            index = vertex;
        }
    }
    if *worst > previous {
        eprintln!("{label} peak vertex {index} error {worst} m");
    }
}

#[test]
fn rejects_changed_locks_and_active_angle_limits() {
    let mut axes = serde_json::json!({});
    for side in ["l", "r"] {
        for chain in ["ik", "ik_nostr"] {
            for (stem, locked) in [
                ("arm", false),
                ("thigh", false),
                ("forearm", true),
                ("leg", true),
            ] {
                axes[format!("{stem}_{chain}.{side}")] =
                    serde_json::json!([[locked, false], [locked, false], [false, false]]);
            }
        }
    }
    check_axes(&axes).unwrap();
    axes["leg_ik.r"][2][1] = true.into();
    assert!(check_axes(&axes).is_err());
    axes["leg_ik.r"][2][1] = false.into();
    axes["forearm_ik_nostr.l"][0][0] = false.into();
    assert!(check_axes(&axes).is_err());
}

#[test]
fn rejects_repeated_phase_and_wrong_mode() {
    let mut cases = serde_json::json!([{"id":"a","label":"c_a/fk","mode":"fk"},
        {"id":"a","label":"c_a/auto","mode":"auto"}]);
    let check = |rows: &Value| check_order(rows, "a", "c_a", &["fk", "auto"], false);
    check(&cases).unwrap();
    cases[1]["mode"] = "fk".into();
    assert!(check(&cases).is_err());
    cases[1] = cases[0].clone();
    assert!(check(&cases).is_err());
}
