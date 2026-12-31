//! ARP 3.78.46 set_toes, default FK without metatarsals (auto_rig.py 27035–27732).
//! Module coordinates are pretransformed by the original arp_offset_matrix.
use super::{edit_rig::EditRig, math::ebone_roll_to_vector, smart_skeleton::SkeletonError};
use glam::{Mat3, Vec3};
use std::collections::BTreeMap;

const DIGITS: [&str; 5] = ["thumb", "index", "middle", "ring", "pinky"];
const MODULES: &[u8] = include_bytes!("../../../../../../assets/arp/toe_modules.json");

/// Flags are ordered from the big toe to the little toe. Existing edited chains are preserved.
pub fn set_toes(rig: &mut EditRig, side: &str, flags: [bool; 5]) -> Result<(), SkeletonError> {
    let modules: BTreeMap<String, Vec<[[f32; 3]; 3]>> = serde_json::from_slice(MODULES)
        .map_err(|_| SkeletonError::Unsupported("invalid ARP toe module data"))?;
    let root = format!("toes_ref{side}");
    let index = rig
        .index_of(&root)
        .ok_or_else(|| SkeletonError::MissingBone(root.clone()))?;
    let origin = rig.bone(index).head;
    let scale = origin.distance(rig.bone(index).tail) * 19.0;
    let basis = Mat3::from_cols_array_2d(&rig.matrix(index));
    for (digit, enabled) in DIGITS.into_iter().zip(flags) {
        let chain = modules
            .get(&format!("{digit}{side}"))
            .ok_or(SkeletonError::Unsupported("ARP toe side"))?;
        if enabled && rig.index_of(&format!("toes_{digit}1_ref{side}")).is_some() {
            continue;
        }
        let mut parent = [rig.index_of(&root), rig.index_of(&format!("toes_01{side}"))];
        for (j, &[h, t, z]) in chain.iter().enumerate() {
            let stem = format!("toes_{digit}{}", j + 1);
            let names = [format!("{stem}_ref{side}"), format!("c_{stem}{side}")];
            if !enabled {
                for name in names {
                    rig.remove_bone(&name);
                }
                continue;
            }
            let head = origin + (basis * Vec3::from_array(h)) * scale;
            let tail = origin + (basis * Vec3::from_array(t)) * scale;
            let roll = ebone_roll_to_vector(head, tail, basis * Vec3::from_array(z), false);
            for (k, name) in names.iter().enumerate() {
                let bone = rig.create_bone(name, k == 1, k == 0);
                rig.set_head(bone, head);
                rig.set_tail(bone, tail);
                rig.set_roll(bone, roll);
                rig.set_parent(bone, parent[k]);
                rig.set_connect(bone, k == 0 && j > 0);
                parent[k] = Some(bone);
            }
        }
    }
    Ok(())
}

#[test]
fn bilateral_fk_toe_switch_matches_blender() {
    let cases: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../../../../assets/arp/toe_switch_fixture.json"
    ))
    .unwrap();
    let mut rig = EditRig::from_template();
    let vec = |v: &serde_json::Value| Vec3::from_array(serde_json::from_value(v.clone()).unwrap());
    assert_eq!(cases.as_array().unwrap().len(), 6);
    for case in cases.as_array().unwrap() {
        let side = format!(".{}", case[0].as_str().unwrap());
        let input = &case[1];
        let root = rig.index_of(&format!("toes_ref{side}")).unwrap();
        rig.set_head(root, vec(&input["head"]));
        rig.set_tail(root, vec(&input["tail"]));
        rig.set_roll(root, input["roll"].as_f64().unwrap() as f32);
        set_toes(
            &mut rig,
            &side,
            serde_json::from_value(case[2].clone()).unwrap(),
        )
        .unwrap();
        let expected = case[3].as_object().unwrap();
        for (name, row) in expected {
            if name.starts_with("toes_01.") || name.starts_with("toes_ref.") {
                continue;
            }
            let i = rig.index_of(name).unwrap();
            let b = rig.bone(i);
            assert_eq!(
                b.parent.map(|p| rig.bone(p).name.as_str()),
                row["parent"].as_str(),
                "{name}"
            );
            assert_eq!(b.deform, row["deform"].as_bool().unwrap(), "{name}");
            assert_eq!(b.connect, row["connect"].as_bool().unwrap(), "{name}");
            for (actual, key) in [(b.head, "head"), (b.tail, "tail"), (rig.x_axis(i), "x")] {
                assert!(
                    actual.abs_diff_eq(vec(&row[key]), 1e-5),
                    "{name} {key}: {actual} vs {}",
                    row[key]
                );
            }
        }
        for b in rig.bones().iter().filter(|b| {
            b.name.ends_with(&side) && DIGITS.iter().any(|d| b.name.contains(&format!("toes_{d}")))
        }) {
            assert!(expected.contains_key(&b.name), "stale {}", b.name);
        }
    }
}
