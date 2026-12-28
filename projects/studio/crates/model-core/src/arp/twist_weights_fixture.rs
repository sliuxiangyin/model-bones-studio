//! 与后台 Blender 原版权重后处理夹具（assets/arp/twist_weights_fixture.json）对照。
//! 夹具为 twist_count 1/2/3 的合成权重网格：get_transfer_twists_dict（含 use_previous）、
//! copy_twist_weights（OPERATOR 与 RAW）、smooth_twist_weights、create_twist_vgroups、
//! remove_previous_twist_groups 与 transfer_weight_verts，逐顶点逐组对照非零权重与组顺序。

use super::twist_weights::{
    copy_twist_weights, create_twist_vgroups, get_transfer_twists_dict,
    remove_previous_twist_groups, smooth_twist_weights, TransferTwists, TwistInputs, TwistSide,
};
use super::weight_improve::{improve_weights, BindImproveOptions};
use super::weight_mesh::{transfer_weight_verts, CopyMethod, VGroupMesh, WeightMode};
use glam::Vec3;
use serde_json::Value;
use std::collections::BTreeMap;

const FIXTURE: &[u8] = include_bytes!("../../../../../../assets/arp/twist_weights_fixture.json");
const WEIGHT_TOL: f32 = 1e-5;

fn vec3(v: &Value) -> Vec3 {
    let a = v.as_array().expect("坐标为数组");
    Vec3::new(
        a[0].as_f64().unwrap() as f32,
        a[1].as_f64().unwrap() as f32,
        a[2].as_f64().unwrap() as f32,
    )
}

fn parse_pairs(value: &Value) -> TransferTwists {
    let mut pairs = Vec::new();
    for item in value.as_array().expect("pairs") {
        let pair = item.as_array().expect("pair");
        pairs.push((
            pair[0].as_str().unwrap().to_owned(),
            pair[1].as_str().unwrap().to_owned(),
        ));
    }
    TransferTwists::from_pairs(pairs)
}

fn parse_amounts(value: &Value) -> Vec<(String, usize)> {
    value
        .as_object()
        .expect("amounts")
        .iter()
        .map(|(side, amount)| (side.clone(), amount.as_u64().unwrap() as usize))
        .collect()
}

fn sides(amounts: &[(String, usize)], previous: Option<usize>) -> Vec<TwistSide> {
    amounts
        .iter()
        .map(|(side, amount)| TwistSide {
            side: side.clone(),
            amount: *amount,
            previous_amount: previous,
        })
        .collect()
}

fn weight_rows(value: &Value) -> Vec<BTreeMap<String, f32>> {
    value
        .as_array()
        .expect("weights")
        .iter()
        .map(|row| {
            row.as_array()
                .expect("row")
                .iter()
                .map(|entry| {
                    let pair = entry.as_array().expect("entry");
                    (
                        pair[0].as_str().unwrap().to_owned(),
                        pair[1].as_f64().unwrap() as f32,
                    )
                })
                .collect()
        })
        .collect()
}

fn mesh_rows(mesh: &VGroupMesh) -> Vec<BTreeMap<String, f32>> {
    (0..mesh.vertices.len())
        .map(|vert| {
            mesh.memberships[vert]
                .iter()
                .filter(|&&(_, w)| w.abs() > 1e-9)
                .map(|&(g, w)| (mesh.groups[g].clone(), w))
                .collect()
        })
        .collect()
}

fn assert_rows(label: &str, got: &[BTreeMap<String, f32>], want: &[BTreeMap<String, f32>]) {
    assert_eq!(got.len(), want.len(), "{label}: 顶点数");
    for (vert, (a, b)) in got.iter().zip(want).enumerate() {
        for key in a.keys().chain(b.keys()) {
            let ga = a.get(key).copied().unwrap_or(0.0);
            let wa = b.get(key).copied().unwrap_or(0.0);
            assert!(
                (ga - wa).abs() <= WEIGHT_TOL,
                "{label}: 顶点 {vert} 组 {key} got {ga} want {wa}"
            );
        }
    }
}

fn mesh_from_dump(vertices: &[Vec3], dump: &Value) -> VGroupMesh {
    let mut mesh = VGroupMesh::new(vertices.to_vec());
    for name in dump["groups"].as_array().expect("groups") {
        mesh.new_group(name.as_str().unwrap());
    }
    for (vert, row) in weight_rows(&dump["weights"]).iter().enumerate() {
        for (name, w) in row {
            let group = mesh.group_index(name).expect("初始组存在");
            mesh.set_weight(vert, group, *w, WeightMode::Replace);
        }
    }
    mesh
}

fn assert_groups(label: &str, mesh: &VGroupMesh, want: &Value) {
    let want: Vec<&str> = want
        .as_array()
        .expect("groups")
        .iter()
        .map(|g| g.as_str().unwrap())
        .collect();
    let got: Vec<&str> = mesh.groups.iter().map(String::as_str).collect();
    assert_eq!(got, want, "{label}: 组顺序");
}

fn parse_segments(case: &Value) -> Vec<(String, Vec3, Vec3)> {
    case["segments"]
        .as_object()
        .expect("segments")
        .iter()
        .map(|(name, value)| (name.clone(), vec3(&value[0]), vec3(&value[1])))
        .collect()
}

fn parse_vertices(case: &Value) -> Vec<Vec3> {
    case["vertices"]
        .as_array()
        .expect("vertices")
        .iter()
        .map(vec3)
        .collect()
}

fn check_twist_maps(case: &Value) -> (TransferTwists, Vec<(String, usize)>, Vec<(String, usize)>) {
    let id = case["id"].as_str().unwrap();
    let twist_count = case["settings"]["twist_count"].as_u64().unwrap() as usize;
    let pairs = parse_pairs(&case["pairs"]);
    assert!(
        case["missing_bones"].as_array().unwrap().is_empty(),
        "{id}: 夹具缺骨"
    );
    let arm_amounts = parse_amounts(&case["arm_amounts"]);
    let leg_amounts = parse_amounts(&case["leg_amounts"]);
    let inputs = TwistInputs {
        arm: sides(&arm_amounts, None),
        leg: sides(&leg_amounts, None),
        use_previous: false,
        twist_based: false,
    };
    let result = get_transfer_twists_dict(&inputs).expect("get_transfer_twists_dict");
    assert_eq!(result.twists, pairs, "{id}: transfer_twists");
    assert_eq!(result.arm_amounts, arm_amounts, "{id}: arm_amounts");
    assert_eq!(result.leg_amounts, leg_amounts, "{id}: leg_amounts");
    let prev_case = &case["use_previous"];
    assert!(prev_case.get("error").is_none(), "{id}: prev 夹具错误");
    let prev_arm = parse_amounts(&prev_case["amounts"]["arm"]);
    let prev_leg = parse_amounts(&prev_case["amounts"]["leg"]);
    let prev_inputs = TwistInputs {
        arm: sides(&prev_arm, Some(twist_count)),
        leg: sides(&prev_leg, Some(twist_count)),
        use_previous: true,
        twist_based: false,
    };
    let prev_result = get_transfer_twists_dict(&prev_inputs).expect("use_previous");
    assert_eq!(
        prev_result.twists,
        parse_pairs(&prev_case["pairs"]),
        "{id}: prev-case twists"
    );
    assert_eq!(
        prev_result.previous,
        parse_pairs(&prev_case["prev"]),
        "{id}: previous twists"
    );
    (pairs, arm_amounts, leg_amounts)
}

fn check_variant(
    case: &Value,
    variant: &str,
    method: CopyMethod,
    pairs: &TransferTwists,
    arm_amounts: &[(String, usize)],
    leg_amounts: &[(String, usize)],
) {
    let id = case["id"].as_str().unwrap();
    let vertices = parse_vertices(case);
    let segments = parse_segments(case);
    let spec = &case["variants"][variant];
    let mut mesh = mesh_from_dump(&vertices, &spec["initial"]);
    assert_rows(
        &format!("{id} {variant} initial"),
        &mesh_rows(&mesh),
        &weight_rows(&spec["initial"]["weights"]),
    );
    copy_twist_weights(&mut mesh, pairs, method);
    assert_groups(
        &format!("{id} {variant} after_copy"),
        &mesh,
        &spec["after_copy"]["groups"],
    );
    assert_rows(
        &format!("{id} {variant} after_copy"),
        &mesh_rows(&mesh),
        &weight_rows(&spec["after_copy"]["weights"]),
    );
    smooth_twist_weights(&mut mesh, &segments, pairs, arm_amounts, leg_amounts)
        .expect("smooth_twist_weights");
    assert_groups(
        &format!("{id} {variant} after_smooth"),
        &mesh,
        &spec["after_smooth"]["groups"],
    );
    assert_rows(
        &format!("{id} {variant} after_smooth"),
        &mesh_rows(&mesh),
        &weight_rows(&spec["after_smooth"]["weights"]),
    );
}

fn check_group_helpers(case: &Value, pairs: &TransferTwists) {
    let id = case["id"].as_str().unwrap();
    let groups_test = &case["groups_test"];
    let mut mesh = VGroupMesh::new(vec![Vec3::ZERO, Vec3::Z]);
    for name in groups_test["initial"].as_array().unwrap() {
        mesh.new_group(name.as_str().unwrap());
    }
    let root_group = mesh.group_index("root.x").unwrap();
    mesh.set_weight(0, root_group, 1.0, WeightMode::Replace);
    create_twist_vgroups(&mut mesh, pairs);
    assert_groups(
        &format!("{id} create_twist_vgroups"),
        &mesh,
        &groups_test["after_create"],
    );
    let previous = TransferTwists::from_pairs([
        ("thigh_twist.l".to_owned(), "thigh_stretch.l".to_owned()),
        (
            "c_arm_twist_offset.l".to_owned(),
            "arm_stretch.l".to_owned(),
        ),
    ]);
    let current = TransferTwists::from_pairs([(
        "c_arm_twist_offset.l".to_owned(),
        "arm_stretch.l".to_owned(),
    )]);
    remove_previous_twist_groups(&mut mesh, &previous, &current);
    assert_groups(
        &format!("{id} remove_previous_twist_groups"),
        &mesh,
        &groups_test["after_remove"],
    );
}

fn check_transfer_weights(case: &Value) {
    let id = case["id"].as_str().unwrap();
    let transfer = &case["transfer_test"];
    let mut mesh = VGroupMesh::new(vec![Vec3::ZERO, Vec3::Z]);
    for name in transfer["initial"]["groups"].as_array().unwrap() {
        mesh.new_group(name.as_str().unwrap());
    }
    let thigh = mesh.group_index("c_thigh_b.l").unwrap();
    mesh.set_weight(0, thigh, 0.4, WeightMode::Replace);
    let heel = mesh.group_index("foot_heel_h.l").unwrap();
    mesh.set_weight(1, heel, 0.6, WeightMode::Replace);
    transfer_weight_verts(
        &mut mesh,
        &[("c_thigh_b.l".to_owned(), vec!["root.x".to_owned()])],
        true,
    );
    transfer_weight_verts(
        &mut mesh,
        &[("foot_heel_h".to_owned(), vec!["foot".to_owned()])],
        false,
    );
    assert_groups(
        &format!("{id} transfer_weight_verts"),
        &mesh,
        &transfer["after"]["groups"],
    );
    assert_rows(
        &format!("{id} transfer_weight_verts"),
        &mesh_rows(&mesh),
        &weight_rows(&transfer["after"]["weights"]),
    );
}

fn check_improve(case: &Value) {
    let id = case["id"].as_str().unwrap();
    let improve = &case["improve_test"];
    assert!(improve.get("error").is_none(), "{id}: improve 夹具错误");
    let vertices = parse_vertices(case);
    let segments = parse_segments(case);
    let arm_amounts = parse_amounts(&case["arm_amounts"]);
    let leg_amounts = parse_amounts(&case["leg_amounts"]);
    let inputs = TwistInputs {
        arm: sides(&arm_amounts, None),
        leg: sides(&leg_amounts, None),
        use_previous: false,
        twist_based: false,
    };
    let mut mesh = mesh_from_dump(&vertices, &improve["initial"]);
    improve_weights(&mut mesh, &segments, &inputs, &BindImproveOptions::default())
        .expect("improve_weights");
    assert_groups(
        &format!("{id} improve_weights"),
        &mesh,
        &improve["after"]["groups"],
    );
    assert_rows(
        &format!("{id} improve_weights"),
        &mesh_rows(&mesh),
        &weight_rows(&improve["after"]["weights"]),
    );
}

#[test]
fn twist_weights_match_blender() {
    let root: Value = serde_json::from_slice(FIXTURE).expect("夹具 JSON");
    let cases = root["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 3);
    for case in cases {
        let (pairs, arm_amounts, leg_amounts) = check_twist_maps(case);
        check_variant(
            case,
            "operator",
            CopyMethod::Operator,
            &pairs,
            &arm_amounts,
            &leg_amounts,
        );
        check_variant(
            case,
            "raw",
            CopyMethod::Raw,
            &pairs,
            &arm_amounts,
            &leg_amounts,
        );
        check_group_helpers(case, &pairs);
        check_transfer_weights(case);
        check_improve(case);
    }
}
