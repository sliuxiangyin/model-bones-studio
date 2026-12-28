//! 变形骨输出契约测试：用全链路夹具（assets/arp/pipeline_fixture.json）5 组参数验证
//! `DeformRig` 的骨集、rest 数据与解剖链父级映射。

use super::deform_rig::DeformRig;
use super::pipeline_fixture::build_case_rig;
use serde_json::Value;

const FIXTURE: &[u8] = include_bytes!("../../../../../../assets/arp/pipeline_fixture.json");
const POS_TOL: f32 = 2e-4;
const AXIS_TOL: f32 = 5e-4;

fn expect_parent(deform: &DeformRig, id: &str, bone: &str, want: &str) {
    assert_eq!(
        deform.parent_name(bone),
        Some(want),
        "{id}: {bone} 父级应为 {want}"
    );
}

fn base_of(name: &str) -> &str {
    let name = name.strip_suffix(".x").unwrap_or(name);
    name.strip_suffix(".l")
        .or_else(|| name.strip_suffix(".r"))
        .unwrap_or(name)
}

/// 分支挂点/反向根骨与父骨首尾不相接（肩、乳腺根、髋关节起始段、掌骨根、拇指根、root）；
/// 脊柱骨在 ARCHED 造型下各段自成参考段（首尾不接），不做几何连续性断言。
fn is_branch_root(name: &str) -> bool {
    let base = base_of(name);
    matches!(base, "root" | "shoulder" | "thigh_twist" | "thumb1")
        || matches!(base, "c_breast_01" | "c_breast_02")
        || base.starts_with("spine_")
        || base.ends_with("1_base")
}

fn check_rest(id: &str, deform: &DeformRig, rig: &super::edit_rig::EditRig) {
    for b in deform.bones() {
        let src = rig.index_of(&b.name).expect("源骨架含该骨");
        let rb = rig.bone(src);
        assert_eq!(b.head, rb.head, "{id} {} head", b.name);
        assert_eq!(b.tail, rb.tail, "{id} {} tail", b.name);
        assert_eq!(b.roll, rb.roll, "{id} {} roll", b.name);
        assert!(
            (b.x_axis() - rig.x_axis(src)).abs().max_element() <= AXIS_TOL,
            "{id} {} x_axis",
            b.name
        );
        assert!(
            (b.z_axis() - rig.z_axis(src)).abs().max_element() <= AXIS_TOL,
            "{id} {} z_axis",
            b.name
        );
    }
}

fn check_parents(id: &str, deform: &DeformRig) {
    for (i, b) in deform.bones().iter().enumerate() {
        if let Some(p) = b.parent {
            assert!(p < deform.len(), "{id} {} 父索引越界", b.name);
            assert_ne!(p, i, "{id} {} 自引用", b.name);
            let mut cursor = Some(p);
            let mut steps = 0usize;
            while let Some(c) = cursor {
                assert_ne!(c, i, "{id} {} 父子成环", b.name);
                steps += 1;
                assert!(steps <= deform.len(), "{id} {} 父链过长", b.name);
                cursor = deform.bones()[c].parent;
            }
        }
    }
    assert_eq!(deform.parent_name("root.x"), None, "{id}: root.x 应为根");
    let parent = deform.index_of("root.x").map(|i| deform.bones()[i].parent);
    assert_eq!(parent, Some(None), "{id}: root.x 无父级");
}

fn check_continuity(id: &str, deform: &DeformRig) {
    for b in deform.bones() {
        let Some(p) = b.parent else {
            continue;
        };
        if is_branch_root(&b.name) {
            continue;
        }
        let pt = deform.bones()[p].tail;
        let diff = (b.head - pt).abs().max_element();
        assert!(
            diff <= POS_TOL,
            "{id} {} 首端应与父骨 {} 尾端相接 (diff={diff})",
            b.name,
            deform.bones()[p].name
        );
    }
}

fn check_torso(id: &str, deform: &DeformRig, s: &Value) {
    let spine_count = s["spine_count"].as_u64().unwrap() as usize;
    let neck_count = s["neck_count"].as_u64().unwrap() as usize;
    let top = format!("spine_{:02}.x", spine_count - 1);
    expect_parent(deform, id, "spine_01.x", "root.x");
    for k in 2..spine_count {
        let bone = format!("spine_{:02}.x", k);
        expect_parent(deform, id, &bone, &format!("spine_{:02}.x", k - 1));
    }
    for i in 1..neck_count {
        let want = if i == 1 { top.clone() } else { format!("subneck_twist_{}.x", i - 1) };
        expect_parent(deform, id, &format!("subneck_twist_{i}.x"), &want);
    }
    let neck_parent = if neck_count > 1 {
        format!("subneck_twist_{}.x", neck_count - 1)
    } else {
        top.clone()
    };
    expect_parent(deform, id, "neck.x", &neck_parent);
    expect_parent(deform, id, "head.x", "neck.x");
    for side in [".l", ".r"] {
        expect_parent(deform, id, &format!("shoulder{side}"), &top);
    }
    if s["breast"].as_bool().unwrap() {
        for side in [".l", ".r"] {
            expect_parent(deform, id, &format!("c_breast_01{side}"), &top);
            expect_parent(
                deform,
                id,
                &format!("c_breast_02{side}"),
                &format!("c_breast_01{side}"),
            );
        }
    }
}

fn check_limbs(id: &str, deform: &DeformRig, s: &Value) {
    let twist = s["twist_count"].as_u64().unwrap() as usize;
    for side in [".l", ".r"] {
        expect_parent(deform, id, &format!("c_arm_twist_offset{side}"), &format!("shoulder{side}"));
        for k in 2..=twist {
            let want = if k == 2 {
                format!("c_arm_twist_offset{side}")
            } else {
                format!("arm_twist_{}{side}", k - 1)
            };
            expect_parent(deform, id, &format!("arm_twist_{k}{side}"), &want);
        }
        let arm_stretch_parent = if twist >= 2 {
            format!("arm_twist_{twist}{side}")
        } else {
            format!("c_arm_twist_offset{side}")
        };
        expect_parent(deform, id, &format!("arm_stretch{side}"), &arm_stretch_parent);
        expect_parent(deform, id, &format!("forearm_stretch{side}"), &format!("arm_stretch{side}"));
        for k in 2..=twist {
            let want = if k == twist {
                format!("forearm_stretch{side}")
            } else {
                format!("forearm_twist_{}{side}", k + 1)
            };
            expect_parent(deform, id, &format!("forearm_twist_{k}{side}"), &want);
        }
        let ft_parent = if twist >= 2 {
            format!("forearm_twist_2{side}")
        } else {
            format!("forearm_stretch{side}")
        };
        expect_parent(deform, id, &format!("forearm_twist{side}"), &ft_parent);
        expect_parent(deform, id, &format!("hand{side}"), &format!("forearm_twist{side}"));

        expect_parent(deform, id, &format!("thigh_twist{side}"), "root.x");
        for k in 2..=twist {
            let want = if k == 2 {
                format!("thigh_twist{side}")
            } else {
                format!("thigh_twist_{}{side}", k - 1)
            };
            expect_parent(deform, id, &format!("thigh_twist_{k}{side}"), &want);
        }
        let ts_parent = if twist >= 2 {
            format!("thigh_twist_{twist}{side}")
        } else {
            format!("thigh_twist{side}")
        };
        expect_parent(deform, id, &format!("thigh_stretch{side}"), &ts_parent);
        expect_parent(deform, id, &format!("leg_stretch{side}"), &format!("thigh_stretch{side}"));
        for k in 2..=twist {
            let want = if k == twist {
                format!("leg_stretch{side}")
            } else {
                format!("leg_twist_{}{side}", k + 1)
            };
            expect_parent(deform, id, &format!("leg_twist_{k}{side}"), &want);
        }
        let lt_parent = if twist >= 2 {
            format!("leg_twist_2{side}")
        } else {
            format!("leg_stretch{side}")
        };
        expect_parent(deform, id, &format!("leg_twist{side}"), &lt_parent);
        expect_parent(deform, id, &format!("foot{side}"), &format!("leg_twist{side}"));
        expect_parent(deform, id, &format!("toes_01{side}"), &format!("foot{side}"));
    }
}

fn check_fingers(id: &str, deform: &DeformRig, side: &str, to_detect: u8) {
    let enabled = match to_detect {
        5 => vec!["thumb", "index", "middle", "ring", "pinky"],
        4 => vec!["thumb", "middle", "ring", "pinky"],
        _ => vec![],
    };
    for finger in ["thumb", "index", "middle", "ring", "pinky"] {
        let present = enabled.contains(&finger);
        assert_eq!(
            deform.index_of(&format!("{finger}1{side}")).is_some(),
            present,
            "{id}: {finger}1{side} 存在性"
        );
        if !present {
            continue;
        }
        let first = format!("{finger}1{side}");
        let base_parent = if finger == "thumb" {
            format!("hand{side}")
        } else {
            let base = format!("c_{finger}1_base{side}");
            expect_parent(deform, id, &base, &format!("hand{side}"));
            base
        };
        expect_parent(deform, id, &first, &base_parent);
        expect_parent(deform, id, &format!("c_{finger}2{side}"), &first);
        expect_parent(
            deform,
            id,
            &format!("c_{finger}3{side}"),
            &format!("c_{finger}2{side}"),
        );
    }
}

#[test]
fn deform_rig_keeps_rest_and_reparents_anatomically() {
    let root: Value = serde_json::from_slice(FIXTURE).expect("夹具 JSON");
    let cases = root["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 5, "夹具用例数量");
    for case in cases {
        let id = case["settings"]["id"].as_str().unwrap_or("case");
        let rig = build_case_rig(case);
        let deform = DeformRig::from_edit(&rig);
        let mut edit_deform: Vec<String> = rig
            .bones()
            .iter()
            .filter(|b| b.deform)
            .map(|b| b.name.clone())
            .collect();
        edit_deform.sort();
        let mut out: Vec<String> = deform.bones().iter().map(|b| b.name.clone()).collect();
        out.sort();
        assert_eq!(out, edit_deform, "{id}: 输出骨集应等于 use_deform 骨集");
        assert_eq!(
            deform.len(),
            case["bones"].as_object().expect("bones").len(),
            "{id}: 变形骨数量"
        );
        check_rest(id, &deform, &rig);
        check_parents(id, &deform);
        check_continuity(id, &deform);
        check_torso(id, &deform, &case["settings"]);
        check_limbs(id, &deform, &case["settings"]);
        let to_detect = case["match_settings"]["fingers_to_detect"].as_u64().unwrap() as u8;
        let fingers_enable = case["match_settings"]["fingers_enable"].as_bool().unwrap();
        let effective = if fingers_enable { to_detect } else { 0 };
        for side in [".l", ".r"] {
            check_fingers(id, &deform, side, effective);
        }
    }
}
