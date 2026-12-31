//! 与后台 Blender 原版 ARP `_bind_to_rig` HEAT_MAP 夹具（assets/arp/bind_heat_fixture.json）
//! 对照对象级完整流程：`bind_prepare` → 骨热+改善 → modifier → 集合 → finalize →
//! restore_scale_fix → bind_parent，并核对权重/组顺序、父级与 parent_inverse、active/选择、
//! 集合追加与状态字段。

use super::bind_flow::{bind_prepare, bind_to_rig, BindMesh, BindOptions};
use super::bind_heat_fixture::{assert_rows, fixture_rows, mesh_rows, pipeline_default, vec3};
use super::bind_objects::{
    apply_scale_fix, restore_scale_fix, BindCollection, BindEngine, BindObject, BindPrefs,
    BindScene, BindState, ModifierType, ObjectType, PosePosition,
};
use super::pipeline_fixture::build_case_rig;
use super::twist_weights::TwistInputs;
use glam::{Mat4, Vec3};
use serde_json::Value;
use std::collections::BTreeMap;

const HEAT_FIXTURE: &[u8] = include_bytes!("../../../../../../assets/arp/bind_heat_fixture.json");
const PIPELINE_FIXTURE: &[u8] =
    include_bytes!("../../../../../../assets/arp/pipeline_fixture.json");
const FLOAT_TOL: f32 = 1e-4;

fn mat4(v: &Value) -> Mat4 {
    let rows = v.as_array().expect("矩阵为 4x4 行数组");
    let mut cols = [0.0f32; 16];
    for (r, row) in rows.iter().enumerate() {
        for (c, cell) in row.as_array().expect("矩阵行").iter().enumerate() {
            cols[c * 4 + r] = cell.as_f64().expect("矩阵元素") as f32;
        }
    }
    Mat4::from_cols_array(&cols)
}

fn assert_matrix(label: &str, got: Mat4, want: &Value) {
    let want = mat4(want);
    let peak = (got - want)
        .to_cols_array()
        .iter()
        .map(|v| v.abs())
        .fold(0.0f32, f32::max);
    assert!(peak <= FLOAT_TOL, "{label}: 矩阵差 {peak:e} 超过 {FLOAT_TOL:e}");
}

fn fixture_object<'a>(scene: &'a Value, name: &str) -> &'a Value {
    scene["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .find(|o| o["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("夹具缺少对象 {name}"))
}

fn build_scene(rig_scale: f32) -> BindScene {
    let mut scene = BindScene::default();
    let mut rig = BindObject::armature("rig");
    rig.parent = Some("char_grp".to_owned());
    rig.matrix_world = Mat4::from_scale(Vec3::splat(rig_scale));
    rig.scale = Vec3::splat(rig_scale);
    rig.selected = true;
    scene.add_object(rig);
    scene.add_object(BindObject::new("char_grp", ObjectType::Other("EMPTY".to_owned())));
    let mut skin = BindObject::mesh("skin_body");
    skin.selected = true;
    scene.add_object(skin);
    scene.active = Some("rig".to_owned());
    scene.engine = BindEngine::HeatMap;
    scene
}

/// 由夹具绑定后的集合状态反推绑定前：仅去掉 bind_set_collec 追加的 skin_body。
fn build_collections(want_scene: &Value) -> Vec<BindCollection> {
    want_scene["collections"]
        .as_array()
        .expect("collections")
        .iter()
        .map(|col| BindCollection {
            name: col["name"].as_str().unwrap().to_owned(),
            children: col["children"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_owned())
                .collect(),
            objects: col["objects"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .filter(|name| *name != "skin_body")
                .map(str::to_owned)
                .collect(),
        })
        .collect()
}

fn assert_scene(id: &str, scene: &BindScene, want_scene: &Value) {
    assert_eq!(scene.active.as_deref(), want_scene["active"].as_str(), "{id}: active");
    let want_skin = fixture_object(want_scene, "skin_body");
    let skin = scene.object("skin_body").expect("skin_body 对象");
    assert_eq!(skin.parent.as_deref(), want_skin["parent"].as_str(), "{id}: skin parent");
    assert_eq!(skin.parent_type, want_skin["parent_type"].as_str().unwrap(), "{id}: skin parent_type");
    assert_eq!(skin.selected, want_skin["selected"].as_bool().unwrap(), "{id}: skin selected");
    assert_matrix(&format!("{id}: skin parent_inverse"), skin.parent_inverse, &want_skin["parent_inverse"]);
    assert_matrix(&format!("{id}: skin world"), skin.matrix_world, &want_skin["matrix_world"]);
    let want_location = vec3(&want_skin["location"]);
    let want_scale = vec3(&want_skin["scale"]);
    assert!((skin.location - want_location).abs().max_element() <= FLOAT_TOL, "{id}: skin location");
    assert!((skin.scale - want_scale).abs().max_element() <= FLOAT_TOL, "{id}: skin scale");
    let want_mods = want_skin["modifiers"].as_array().expect("modifiers");
    assert_eq!(skin.modifiers.len(), want_mods.len(), "{id}: skin modifier 数量");
    for (got, want) in skin.modifiers.iter().zip(want_mods) {
        assert_eq!(got.name, want["name"].as_str().unwrap(), "{id}: modifier name");
        assert_eq!(got.kind, ModifierType::from_blender(want["type"].as_str().unwrap()), "{id}: modifier type");
        assert_eq!(got.object.as_deref(), want["object"].as_str(), "{id}: modifier object");
        assert_eq!(got.use_deform_preserve_volume, want["preserve"].as_bool().unwrap_or(false), "{id}: preserve");
        assert_eq!(got.show_in_editmode, want["editmode"].as_bool().unwrap_or(false), "{id}: editmode");
        assert_eq!(got.show_on_cage, want["on_cage"].as_bool().unwrap_or(false), "{id}: on_cage");
        assert_eq!(got.show_viewport, want["show_viewport"].as_bool().unwrap_or(true), "{id}: show_viewport");
        assert_eq!(got.vertex_group.as_deref(), want["vertex_group"].as_str(), "{id}: vertex_group");
    }
    let want_rig = fixture_object(want_scene, "rig");
    let rig = scene.object("rig").expect("rig 对象");
    assert_eq!(rig.selected, want_rig["selected"].as_bool().unwrap(), "{id}: rig selected");
    assert_eq!(rig.parent.as_deref(), want_rig["parent"].as_str(), "{id}: rig parent");
    let want_pose = if want_rig["pose_position"].as_str() == Some("REST") {
        PosePosition::Rest
    } else {
        PosePosition::Pose
    };
    assert_eq!(rig.pose_position, want_pose, "{id}: rig pose_position");
    for col in &scene.collections {
        let want_col = want_scene["collections"]
            .as_array()
            .expect("collections")
            .iter()
            .find(|c| c["name"].as_str() == Some(col.name.as_str()))
            .unwrap_or_else(|| panic!("{id}: 夹具缺少集合 {}", col.name));
        let want_children: Vec<&str> = want_col["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let want_objects: Vec<&str> = want_col["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(col.children, want_children, "{id}: 集合 {} children", col.name);
        assert_eq!(col.objects, want_objects, "{id}: 集合 {} objects", col.name);
    }
}

fn assert_state(id: &str, state: &BindState, outcome: &super::bind_flow::BindOutcome, want: &Value) {
    assert_eq!(state.rig.as_deref(), want["rig"].as_str(), "{id}: state.rig");
    assert_eq!(state.rig_add.as_deref(), want["rig_add"].as_str(), "{id}: state.rig_add");
    assert_eq!(state.rig_original.as_deref(), want["rig_original"].as_str(), "{id}: state.rig_original");
    assert_eq!(state.bind_rig, want["bind_rig"].as_bool().unwrap(), "{id}: state.bind_rig");
    assert_eq!(state.bind_rig_add, want["bind_rig_add"].as_bool().unwrap(), "{id}: state.bind_rig_add");
    let want_skin: Vec<&str> = want["obj_to_skin_save"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(state.obj_to_skin_save, want_skin, "{id}: state.obj_to_skin_save");
    assert_eq!(
        state.smooth_twists,
        want["smooth_twists"].as_bool().unwrap(),
        "{id}: state.smooth_twists"
    );
    assert!(
        (state.scale_ratio - want["scale_ratio"].as_f64().unwrap() as f32).abs() <= FLOAT_TOL,
        "{id}: state.scale_ratio"
    );
    let want_fixed: Vec<&str> = want["scale_fixed_objects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(state.scale_fixed_objects, want_fixed, "{id}: state.scale_fixed_objects");
    assert_eq!(
        outcome.improve_hips,
        want["improve_hips_skinning"].as_bool().unwrap(),
        "{id}: outcome.improve_hips"
    );
    assert_eq!(
        outcome.improve_heels,
        want["improve_heels_skinning"].as_bool().unwrap(),
        "{id}: outcome.improve_heels"
    );
    assert_eq!(
        outcome.smooth_twists,
        want["smooth_twists"].as_bool().unwrap(),
        "{id}: outcome.smooth_twists"
    );
}

#[test]
fn decimate_proxy_matches_blender() {
    for bytes in [
        include_bytes!("../../../../../../assets/arp/decimate.json").as_slice(),
        include_bytes!("../../../../../../assets/arp/decimate-regular.json").as_slice(),
    ] {
        check_decimate(bytes, 319);
    }
}

#[test]
#[ignore = "requires ARP_DECIMATE_LARGE from arp_decimate_probe.py --large"]
fn large_decimate_matches_blender() {
    let bytes = std::fs::read(std::env::var_os("ARP_DECIMATE_LARGE").unwrap()).unwrap();
    check_decimate(&bytes, 70_000);
}

fn check_decimate(bytes: &[u8], threshold: i32) {
        let case: Value = serde_json::from_slice(bytes).unwrap();
        let points: Vec<_> = case["input"]["vertices"].as_array().unwrap().iter().map(vec3).collect();
        let triangles: Vec<[u32; 3]> = serde_json::from_value(case["input"]["triangles"].clone()).unwrap();
        assert!(triangles.len() > threshold as usize);
        let edges: Vec<[u32; 2]> = serde_json::from_value(case["input"]["edges"].clone()).unwrap();
        let actual = super::split_order::blender_mesh_edges(&triangles);
        assert_eq!(actual.len(), edges.len());
        assert_eq!(actual.iter().zip(&edges).position(|(a,b)| a != b), None, "edge order");
        let (p, t) = super::decimate::reduce(&points, &triangles).unwrap();
        let want: Vec<_> = case["proxy"]["vertices"].as_array().unwrap().iter().map(vec3).collect();
        assert_eq!(p.len(), want.len());
        let peak = p.iter().zip(&want).map(|(a,b)| a.distance(*b)).fold(0f32, f32::max);
        assert!(peak < 1e-6, "Decimate proxy peak {peak}");
        let expected: Vec<[u32; 3]> = serde_json::from_value(case["proxy"]["triangles"].clone()).unwrap();
        assert_eq!(t.len(), expected.len());
        assert_eq!(t.iter().zip(&expected).position(|(a,b)| a != b), None, "triangle order");
        let input = pipeline_default();
        let scale = input["rig_scale"].as_f64().unwrap() as f32;
        let mut rig = build_case_rig(&input);
        let mut scene = build_scene(scale);
        let options = BindOptions {
            optimize_highres: true, highres_threshold: threshold,
            split_parts: false, preserve_volume: false, ..Default::default()
        };
        let mut meshes = BTreeMap::from([("skin_body".to_owned(), BindMesh::new(points, triangles))]);
        bind_to_rig(&mut scene, &mut BindState::default(), &mut rig, scale, &mut meshes,
                    &options, &BindPrefs::default()).unwrap();
        let mesh = &meshes["skin_body"].mesh;
        assert_eq!(serde_json::json!(mesh.groups), case["groups"]);
        assert_rows("Decimate", &mesh_rows(mesh), &fixture_rows(&case));
}

#[test]
fn multi_transformed_world_mesh_matches_blender() {
    check_multi_transfer(include_bytes!("../../../../../../assets/arp/multi_transform_fixture.json"),
        super::bind_voxels::PseudoVoxelsType::Sharp, 16987);
}

#[test]
fn multi_sharp_matches_blender_transfer_order() {
    check_multi_transfer(include_bytes!("../../../../../../assets/arp/multi_sharp_fixture.json"),
        super::bind_voxels::PseudoVoxelsType::Sharp, 11372);
}

#[cfg(arp_openvdb)]
#[test]
fn multi_voxel_matches_blender_transfer_order() {
    check_multi_transfer(include_bytes!("../../../../../../assets/arp/multi_voxel_fixture.json"),
        super::bind_voxels::PseudoVoxelsType::Voxel, 41991);
}

fn check_multi_transfer(bytes: &[u8], method: super::bind_voxels::PseudoVoxelsType, count: usize) {
    let data: Value = serde_json::from_slice(bytes).unwrap();
    check_multi_scene(&data, Some(method));
    let input = pipeline_default();
    let scale = input["rig_scale"].as_f64().unwrap() as f32;
    let mut rig = build_case_rig(&input);
    let twists = TwistInputs::from_rig(&rig);
    let mut points = Vec::new();
    let mut faces = Vec::new();
    let mut offsets = Vec::new();
    let mut active_start = 0;
    let objects = data["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 3);
    for object in objects {
        let mesh = &object["mesh"];
        let start = points.len() as u32;
        active_start = faces.len();
        points.extend(mesh["vertices"].as_array().unwrap().iter().map(vec3));
        let local: Vec<[u32; 3]> = serde_json::from_value(mesh["triangles"].clone()).unwrap();
        faces.extend(local.into_iter().map(|t| t.map(|i| i + start)));
        offsets.push(points.len());
    }
    faces.rotate_left(active_start);
    let result = super::body_export::bind_object_weights(
        &mut rig, scale, &points, &faces, &offsets, (method, 6), &twists,
    ).unwrap();
    assert_eq!(result.voxelized.vertices.len(), count);
    let got = mesh_rows(&result.skin);
    let mut start = 0;
    for (object, end) in objects.iter().zip(offsets) {
        let name = object["name"].as_str().unwrap();
        assert_eq!(serde_json::json!(result.skin.groups), object["groups"]);
        let want = fixture_rows(object);
        assert_rows(name, &got[start..end], &want);
        start = end;
    }
}

#[test]
fn multi_heat_matches_blender_view_layer_order() {
    let capture: Value = serde_json::from_slice(include_bytes!(
        "../../../../../../assets/arp/multi_heat_fixture.json"
    )).unwrap();
    check_multi_scene(&capture, None);
}

fn check_multi_scene(capture: &Value, method: Option<super::bind_voxels::PseudoVoxelsType>) {
    let input = pipeline_default();
    let scale = input["rig_scale"].as_f64().unwrap() as f32;
    let mut rig = build_case_rig(&input);
    let mut scene = build_scene(scale);
    if let Some(method) = method {
        scene.engine = BindEngine::PseudoVoxels;
        scene.voxel_type = method;
        scene.voxel_resolution = 6;
    }
    let mut state = BindState::default();
    let mut meshes = BTreeMap::new();
    let cases = capture["objects"].as_array().unwrap();
    assert_eq!(cases.len(), 3);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let mut object = BindObject::mesh(name);
        object.selected = true;
        scene.add_object(object);
        let mesh = &case["mesh"];
        let points = mesh["vertices"].as_array().unwrap().iter().map(vec3).collect();
        let faces = serde_json::from_value(mesh["triangles"].clone()).unwrap();
        meshes.insert(name.to_owned(), BindMesh::new(points, faces));
    }
    let options = BindOptions {
        split_parts: false, preserve_volume: false, scale_fix: false,
        improve_twists: true, improve_hips: true, improve_heels: true,
        ..Default::default()
    };
    let outcome = bind_to_rig(
        &mut scene, &mut state, &mut rig, scale, &mut meshes, &options, &BindPrefs::default(),
    ).unwrap();
    assert_eq!(serde_json::json!(outcome.obj_to_skin), capture["order"]);
    assert_eq!(serde_json::json!(scene.active), capture["active"]);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let mesh = &meshes[name].mesh;
        assert_eq!(serde_json::json!(scene.objects[name].parent), case["parent"]);
        assert_eq!(serde_json::json!(mesh.groups), case["groups"]);
        assert_rows(name, &mesh_rows(mesh), &fixture_rows(case));
    }
}

#[test]
fn bind_flow_matches_blender_heat_fixture() {
    let heat_root: Value = serde_json::from_slice(HEAT_FIXTURE).expect("热权重夹具 JSON");
    let default_case = pipeline_default();
    let rig_scale = default_case["rig_scale"].as_f64().unwrap() as f32;
    for case in heat_root["cases"].as_array().expect("cases") {
        let id = case["id"].as_str().unwrap();
        assert_eq!(case["error"].as_str().unwrap_or(""), "", "{id}: 原版夹具出错");
        let settings = &case["settings"];
        let mut options = BindOptions::default();
        options.preserve_volume = settings["preserve"].as_bool().unwrap_or(true);
        options.split_parts = settings["split"].as_bool().unwrap_or(false);
        options.improve_twists = settings["improve_twists"].as_bool().unwrap_or(false);
        options.improve_hips = settings["improve_hips"].as_bool().unwrap_or(false);
        options.improve_heels = settings["improve_heels"].as_bool().unwrap_or(false);
        let vertices: Vec<Vec3> = case["mesh"]["vertices"]
            .as_array()
            .expect("vertices")
            .iter()
            .map(vec3)
            .collect();
        let triangles: Vec<[u32; 3]> = case["mesh"]["triangles"]
            .as_array()
            .expect("triangles")
            .iter()
            .map(|t| {
                let ids = t.as_array().unwrap();
                [0, 1, 2].map(|i| ids[i].as_u64().unwrap() as u32)
            })
            .collect();
        let mut rig = build_case_rig(&default_case);
        let mut scene = build_scene(rig_scale);
        scene.collections = build_collections(&case["scene"]);
        let mut state = BindState::default();
        let mut meshes = BTreeMap::new();
        meshes.insert("skin_body".to_owned(), BindMesh::new(vertices, triangles));
        let prefs = BindPrefs::default();
        let outcome = bind_to_rig(
            &mut scene,
            &mut state,
            &mut rig,
            rig_scale,
            &mut meshes,
            &options,
            &prefs,
        )
        .unwrap_or_else(|error| panic!("{id}: {error}"));
        let mesh = &meshes["skin_body"].mesh;
        let got_groups: Vec<&str> = mesh.groups.iter().map(String::as_str).collect();
        let want_groups: Vec<&str> = case["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g.as_str().unwrap())
            .collect();
        assert_eq!(got_groups, want_groups, "{id}: 组顺序");
        assert_rows(id, &mesh_rows(mesh), &fixture_rows(case));
        assert_scene(id, &scene, &case["scene"]);
        assert_state(id, &state, &outcome, &case["state"]);
    }
}

#[test]
fn selected_vertices_match_blender_restore_and_clean() {
    check_selection(false, include_bytes!("../../../../../../assets/arp/bind_selected_fixture.json"));
}

#[test]
fn selected_bones_match_blender_heat() {
    check_selection(true, include_bytes!("../../../../../../assets/arp/bind_selected_bones_fixture.json"));
}

#[test]
fn combined_selection_at_highres_threshold_matches_blender() {
    check_selection(true, include_bytes!("../../../../../../assets/arp/bind_combined_selection_fixture.json"));
}

fn check_selection(bones: bool, fixture: &[u8]) {
    let expected: Value = serde_json::from_slice(fixture).unwrap();
    check_mask(bones, &expected, None);
}

#[test]
fn sharp_selection_matches_blender() {
    check_voxel_masks("sharp", super::bind_voxels::PseudoVoxelsType::Sharp);
}

#[cfg(arp_openvdb)]
#[test]
fn voxel_selection_matches_blender() {
    check_voxel_masks("voxel", super::bind_voxels::PseudoVoxelsType::Voxel);
}

fn check_voxel_masks(key: &str, method: super::bind_voxels::PseudoVoxelsType) {
    let data: Value = serde_json::from_slice(include_bytes!(
        "../../../../../../assets/arp/voxel_selection_fixture.json"
    )).unwrap();
    let cases = data[key].as_array().unwrap();
    assert_eq!(cases.len(), 3);
    for (i, case) in cases.iter().enumerate() {
        check_mask(i != 0, case, Some(method));
    }
}

fn check_mask(bones: bool, expected: &Value, method: Option<super::bind_voxels::PseudoVoxelsType>) {
    let combined = expected["threshold"].is_number();
    let base: Value = serde_json::from_slice(HEAT_FIXTURE).unwrap();
    let id = if combined { "heat_split_improve" } else { "heat_only" };
    let case = base["cases"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap();
    let input = pipeline_default();
    let scale = input["rig_scale"].as_f64().unwrap() as f32;
    let mut rig = build_case_rig(&input);
    let mut scene = build_scene(scale);
    scene.collections = build_collections(&case["scene"]);
    let mut entry = BindMesh::new(
        case["mesh"]["vertices"].as_array().unwrap().iter().map(vec3).collect(),
        serde_json::from_value(case["mesh"]["triangles"].clone()).unwrap(),
    );
    if let Some(method) = method {
        scene.engine = BindEngine::PseudoVoxels;
        scene.voxel_type = method;
        scene.voxel_resolution = 6;
    }
    if bones {
        scene.selected_pose_bones = Some(["root.x", "foot.l", "foot.r"].map(String::from).into());
    }
    if !bones || combined {
        entry.selection = Some((0..entry.mesh.vertices.len()).map(|i| i % 2 == 0).collect());
        let group = entry.mesh.ensure_group(expected["groups"][0].as_str().unwrap());
        for (i, w) in [(0, 0.75), (1, 0.75), (3, 0.005)] {
            entry.mesh.memberships[i].push((group, w));
        }
    }
    let mut meshes = BTreeMap::from([("skin_body".to_owned(), entry)]);
    let options = BindOptions {
        selected_bones: bones,
        selected_vertices: !bones || combined,
        split_parts: combined,
        preserve_volume: false,
        improve_twists: combined,
        improve_hips: combined,
        improve_heels: combined,
        optimize_highres: combined,
        highres_threshold: expected["threshold"].as_i64().unwrap_or(70_000) as i32,
        ..Default::default()
    };
    bind_to_rig(&mut scene, &mut BindState::default(), &mut rig, scale,
        &mut meshes, &options, &BindPrefs::default()).unwrap();
    let result = &meshes["skin_body"].mesh;
    assert_eq!(serde_json::json!(result.groups), expected["groups"]);
    assert_rows("selected", &mesh_rows(result), &fixture_rows(&expected));
}

#[cfg(arp_openvdb)]
#[test]
fn voxel_binding_matches_blender() {
    use super::bind_voxels::PseudoVoxelsType;
    check_voxel_binding(PseudoVoxelsType::Voxel, 3, 37_312, 37_310, include_bytes!("../../../../../../assets/arp/bind_vdb_fixture.json"));
    check_voxel_binding(PseudoVoxelsType::Voxel, 5, 35_166, 53_446, include_bytes!("../../../../../../assets/arp/bind_vdb_high_fixture.json"));
}

#[test]
fn sharp_high_binding_matches_blender() {
    check_voxel_binding(super::bind_voxels::PseudoVoxelsType::Sharp, 8, 40_911, 66_695,
        include_bytes!("../../../../../../assets/arp/bind_sharp_high_fixture.json"));
}

fn check_voxel_binding(remesh_type: super::bind_voxels::PseudoVoxelsType, resolution: i32, vertices: usize, polygons: usize, fixture: &[u8]) {
    use super::bind_voxels::{bind_voxels, BindVoxelsOptions};
    use super::weight_mesh::VGroupMesh;
    let expected: Value = serde_json::from_slice(fixture).unwrap();
    let input = pipeline_default();
    let scale = input["rig_scale"].as_f64().unwrap() as f32;
    let mut rig = build_case_rig(&input);
    let twists = TwistInputs::from_rig(&rig);
    let mesh = &expected["mesh"];
    let points = mesh["vertices"].as_array().unwrap().iter().map(vec3).collect();
    let faces: Vec<Vec<u32>> = serde_json::from_value(mesh["triangles"].clone()).unwrap();
    let edges: Vec<_> = faces.iter().flat_map(|f| [[f[0],f[1]],[f[1],f[2]],[f[2],f[0]]]).collect();
    let opts = BindVoxelsOptions {
        remesh_type, resolution,
        improve_twists: true, improve_hips: true, improve_heels: true,
    };
    let result = bind_voxels(VGroupMesh::new(points), &faces, &edges, &mut rig, scale, &opts, &twists).unwrap();
    assert_eq!(result.voxelized.vertices.len(), vertices);
    assert_eq!(result.voxelized_faces.len(), polygons);
    assert_eq!(serde_json::json!(result.skin.groups), expected["groups"]);
    let got = mesh_rows(&result.skin);
    let want = fixture_rows(&expected);
    assert_rows(&format!("{remesh_type:?} res={resolution}"), &got, &want);
    let mut peak = 0f32;
    for (a,b) in got.iter().zip(&want) {
        assert!(a.keys().eq(b.keys()));
        for (k,w) in a {
            let delta = (w - b[k]).abs();
            assert!(delta <= 1e-5, "{k}: {delta}");
            peak = peak.max(delta);
        }
    }
    eprintln!("{remesh_type:?} final weights peak {peak:e}");
}

#[test]
fn bind_options_default_matches_arp_defaults() {
    let options = BindOptions::default();
    assert!(options.preserve_volume);
    assert!(options.improve_twists);
    assert!(options.improve_hips);
    assert!(options.improve_heels);
    assert!(options.split_parts);
    assert!(!options.apply_shape_keys);
    assert!(!options.scale_fix);
    assert!(!options.selected_bones);
    assert!(!options.selected_vertices);
    assert!(!options.optimize_highres);
}

#[test]
fn twist_inputs_from_rig_covers_twist_counts() {
    let root: Value = serde_json::from_slice(PIPELINE_FIXTURE).expect("pipeline 夹具 JSON");
    let want_sides = [".l", ".r"];
    for case in root["cases"].as_array().expect("cases") {
        let id = case["settings"]["id"].as_str().unwrap();
        let twist_count = case["settings"]["twist_count"].as_u64().unwrap() as usize;
        let rig = build_case_rig(case);
        let inputs = TwistInputs::from_rig(&rig);
        assert!(!inputs.use_previous, "{id}: use_previous");
        assert!(!inputs.twist_based, "{id}: twist_based");
        assert_eq!(inputs.arm.len(), 2, "{id}: arm 侧数");
        assert_eq!(inputs.leg.len(), 2, "{id}: leg 侧数");
        for (idx, side) in want_sides.iter().enumerate() {
            assert_eq!(inputs.arm[idx].side, *side, "{id}: arm side");
            assert_eq!(inputs.arm[idx].amount, twist_count, "{id}: arm twist_count");
            assert_eq!(inputs.leg[idx].side, *side, "{id}: leg side");
            assert_eq!(inputs.leg[idx].amount, twist_count, "{id}: leg twist_count");
            assert!(inputs.arm[idx].previous_amount.is_none(), "{id}: arm prev");
            assert!(inputs.leg[idx].previous_amount.is_none(), "{id}: leg prev");
        }
    }
}

#[test]
fn bind_prepare_proxy_localizes_and_sets_state() {
    let default_case = pipeline_default();
    let rig_scale = default_case["rig_scale"].as_f64().unwrap() as f32;
    let mut rig = build_case_rig(&default_case);
    let mut scene = build_scene(rig_scale);
    scene.objects.get_mut("rig").unwrap().is_proxy = true;
    let mut rig_add = BindObject::armature("rig_add");
    rig_add.parent = Some("char_grp".to_owned());
    rig_add.hidden = true;
    rig_add.hide_viewport = true;
    scene.add_object(rig_add);
    let mut state = BindState::default();
    let prepared = bind_prepare(&mut scene, &mut state, &mut rig, rig_scale, &BindOptions::default())
        .expect("bind_prepare 代理分支");
    assert_eq!(prepared.obj_to_skin, vec!["skin_body".to_owned()]);
    assert_eq!(state.rig_original.as_deref(), Some("rig"));
    assert_eq!(state.rig.as_deref(), Some("rig_local"));
    assert_eq!(state.rig_add.as_deref(), Some("rig_add"));
    assert!(state.bind_rig && !state.bind_rig_add);
    assert_eq!(state.obj_to_skin_save, prepared.obj_to_skin);
    assert!(prepared.smooth_twists && state.smooth_twists);
    assert_eq!(scene.active.as_deref(), Some("rig_local"));
    let local = scene.object("rig_local").expect("本地化骨架");
    assert!(!local.is_proxy && !local.library);
    assert_eq!(local.pose_position, PosePosition::Rest);
    assert!(local.selected);
    let original = scene.object("rig").expect("原代理骨架");
    assert_eq!(original.pose_position, PosePosition::Pose);
    assert!(!original.selected);
    let rig_add = scene.object("rig_add").expect("rig_add");
    assert!(!rig_add.hidden && !rig_add.hide_viewport);
    let skin = scene.object("skin_body").expect("skin_body");
    assert!(!skin.use_mirror_topology && !skin.selected);
    assert!(!prepared.heat.bones.is_empty());
}

#[test]
fn bind_to_rig_rejects_missing_inputs_and_unsupported_paths() {
    let default_case = pipeline_default();
    let rig_scale = default_case["rig_scale"].as_f64().unwrap() as f32;
    let attempt = |mutate: &dyn Fn(&mut BindScene, &mut BindOptions)| {
        let mut rig = build_case_rig(&default_case);
        let mut scene = build_scene(rig_scale);
        let mut state = BindState::default();
        let mut options = BindOptions::default();
        mutate(&mut scene, &mut options);
        let mut meshes = BTreeMap::new();
        meshes.insert("skin_body".to_owned(), BindMesh::new(Vec::new(), Vec::new()));
        bind_to_rig(
            &mut scene,
            &mut state,
            &mut rig,
            rig_scale,
            &mut meshes,
            &options,
            &BindPrefs::default(),
        )
        .map(|_| ())
        .expect_err("非默认未实现分支应报错")
        .to_string()
    };
    assert!(attempt(&|_, o| o.apply_shape_keys = true).contains("Apply Shape Keys"));
    assert!(attempt(&|_, o| o.selected_bones = true).contains("Selected Bones"));
    assert!(attempt(&|_, o| o.selected_vertices = true).contains("Selected Vertices"));
    assert_eq!(BindOptions::default().highres_threshold, 70_000);
    assert!(attempt(&|_, o| {
        o.optimize_highres = true;
        o.highres_threshold = -1;
    }).contains("Decimate"));
    assert!(attempt(&|scene, _| scene.engine = BindEngine::PseudoVoxels).contains("网格无效"));
    assert!(attempt(&|scene, _| {
        scene.engine = BindEngine::PseudoVoxels;
        scene.voxel_resolution = 13;
    }).contains("精度越界"));
}

#[test]
fn apply_and_restore_scale_fix_roundtrip() {
    let mut scene = build_scene(1.0);
    let skin = scene.objects.get_mut("skin_body").unwrap();
    skin.location = Vec3::new(1.0, 2.0, 3.0);
    skin.scale = Vec3::new(0.5, 1.0, 2.0);
    skin.matrix_world = Mat4::from_translation(skin.location) * Mat4::from_scale(skin.scale);
    let mut state = BindState::default();
    state.rig = Some("rig".to_owned());
    state.obj_to_skin_save = vec!["skin_body".to_owned()];
    state.scale_ratio = 3.0;
    apply_scale_fix(&mut scene, &mut state).expect("apply_scale_fix");
    assert_eq!(state.scale_fixed_objects, vec!["skin_body".to_owned(), "rig".to_owned()]);
    let skin = scene.object("skin_body").unwrap();
    assert!((skin.location - Vec3::new(3.0, 6.0, 9.0)).abs().max_element() <= FLOAT_TOL);
    assert!((skin.scale - Vec3::new(1.5, 3.0, 6.0)).abs().max_element() <= FLOAT_TOL);
    restore_scale_fix(&mut scene, &mut state).expect("restore_scale_fix");
    assert!(state.scale_fixed_objects.is_empty());
    let skin = scene.object("skin_body").unwrap();
    assert!((skin.location - Vec3::new(1.0, 2.0, 3.0)).abs().max_element() <= FLOAT_TOL);
    assert!((skin.scale - Vec3::new(0.5, 1.0, 2.0)).abs().max_element() <= FLOAT_TOL);
    let rig = scene.object("rig").unwrap();
    assert!((rig.scale - Vec3::splat(1.0)).abs().max_element() <= FLOAT_TOL);
}
