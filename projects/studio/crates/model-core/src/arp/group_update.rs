//! ARP 3.78.46 auto_rig.py 16258, 18027, 30559. Existing skin, secondary NONE.
use super::twist_weights::{
    copy_twist_weights, create_twist_vgroups, get_transfer_twists_dict,
    remove_previous_twist_groups, smooth_twist_weights, TwistInputs, TwistSide, TwistWeightsError,
};
use super::weight_mesh::{CopyMethod, VGroupMesh};
use glam::Vec3;

fn rename(mesh: &mut VGroupMesh, mut resolve: impl FnMut(&str) -> Option<String>) {
    for i in 0..mesh.groups.len() {
        let Some(mut name) = resolve(&mesh.groups[i]) else {
            continue;
        };
        if name == mesh.groups[i] {
            continue;
        }
        if mesh.group_index(&name).is_some() {
            let base = name;
            let mut suffix = 1;
            loop {
                name = format!("{base}.{suffix:03}");
                if mesh.group_index(&name).is_none() {
                    break;
                }
                suffix += 1;
            }
        }
        mesh.groups[i] = name;
    }
}

pub fn update_spine_vgroups(mesh: &mut VGroupMesh, side: &str, stretchy: bool) {
    rename(mesh, |name| {
        let body = name.strip_suffix(side)?;
        if matches!(body, "root" | "c_root_bend") {
            return Some(format!("root{side}"));
        }
        let digits = body
            .strip_prefix("c_spine_")
            .and_then(|v| v.strip_suffix("_bend"))
            .or_else(|| body.strip_prefix("spine_str_cns_"))
            .or_else(|| body.strip_prefix("spine_"))?;
        if digits.len() != 2 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let prefix = if stretchy { "spine_str_cns" } else { "spine" };
        Some(format!("{prefix}_{digits}{side}"))
    });
}

#[derive(Clone, Copy)]
pub enum Limb {
    Arm,
    Leg,
}

fn limb_name(name: &str, side: &str, limb: Limb) -> Option<String> {
    let body = name.strip_suffix(side)?;
    let plain = body.strip_prefix("c_").unwrap_or(body);
    let (part, kind) = plain.split_once('_')?;
    match (limb, part) {
        (Limb::Arm, "arm" | "forearm") | (Limb::Leg, "thigh" | "leg") => (),
        _ => return None,
    }
    let kind = if matches!(limb, Limb::Arm) && kind == "twist_offset" && body.starts_with("c_") {
        "twist"
    } else {
        kind
    };
    if part == "arm" && kind == "twist" {
        return Some(format!("c_arm_twist_offset{side}"));
    }
    if !matches!(kind, "stretch" | "twist") {
        let n = kind.strip_prefix("twist_")?;
        if !(1..=2).contains(&n.len()) || !n.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    Some(format!("{part}_{kind}{side}"))
}

pub fn update_limb_vgroups(
    mesh: &mut VGroupMesh,
    limb: Limb,
    change: TwistSide,
    segments: &[(String, Vec3, Vec3)],
) -> Result<(), TwistWeightsError> {
    rename(mesh, |name| limb_name(name, &change.side, limb));
    if change.previous_amount.unwrap_or(change.amount) == change.amount {
        return Ok(());
    }
    let mut inputs = TwistInputs {
        use_previous: true,
        ..Default::default()
    };
    match limb {
        Limb::Arm => inputs.arm.push(change),
        Limb::Leg => inputs.leg.push(change),
    }
    let transfer = get_transfer_twists_dict(&inputs)?;
    if !mesh
        .groups
        .iter()
        .any(|g| transfer.previous.is_twist_or_stretch(g))
    {
        return Ok(());
    }
    create_twist_vgroups(mesh, &transfer.twists);
    let mut all = transfer.previous.clone();
    for pair in &transfer.twists.pairs {
        if !all.contains_twist(&pair.0) {
            all.pairs.push(pair.clone());
        }
    }
    copy_twist_weights(mesh, &all, CopyMethod::Raw);
    remove_previous_twist_groups(mesh, &transfer.previous, &transfer.twists);
    smooth_twist_weights(
        mesh,
        segments,
        &transfer.twists,
        &transfer.arm_amounts,
        &transfer.leg_amounts,
    )
}

#[cfg(test)]
#[test]
fn group_updates_match_blender() {
    use super::bind_heat_fixture::{assert_rows, fixture_rows, vec3};
    let cases: Vec<serde_json::Value> = serde_json::from_slice(include_bytes!(
        "../../../../../../assets/arp/group_update_fixture.json"
    ))
    .unwrap();
    assert_eq!(cases.len(), 2);
    for case in cases {
        let mut mesh = VGroupMesh::new(
            case["points"]
                .as_array()
                .unwrap()
                .iter()
                .map(vec3)
                .collect(),
        );
        mesh.groups = serde_json::from_value(case["before"]["groups"].clone()).unwrap();
        for (i, row) in fixture_rows(&case["before"]).into_iter().enumerate() {
            for (name, w) in row {
                let g = mesh.group_index(&name).unwrap();
                mesh.memberships[i].push((g, w));
            }
        }
        let segments: Vec<_> = case["segments"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(n, v)| (n.clone(), vec3(&v[0]), vec3(&v[1])))
            .collect();
        update_spine_vgroups(&mut mesh, ".x", false);
        for (limb, side) in [(Limb::Arm, ".l"), (Limb::Leg, ".r")] {
            let change = TwistSide {
                side: side.into(),
                amount: case["amount"].as_u64().unwrap() as usize,
                previous_amount: Some(case["prev"].as_u64().unwrap() as usize),
            };
            update_limb_vgroups(&mut mesh, limb, change, &segments).unwrap();
        }
        assert_eq!(serde_json::json!(mesh.groups), case["after"]["groups"]);
        // RAW updates preserve explicit zero members, unlike the heat fixture's filtered rows.
        let got: Vec<std::collections::BTreeMap<_, _>> = mesh
            .memberships
            .iter()
            .map(|row| {
                row.iter()
                    .map(|&(i, w)| (mesh.groups[i].clone(), w))
                    .collect()
            })
            .collect();
        let want = fixture_rows(&case["after"]);
        assert_rows("group update", &got, &want);
        for (a, b) in got.iter().zip(want) {
            assert!(a.keys().eq(b.keys()));
        }
    }
}
