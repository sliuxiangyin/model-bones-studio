//! 与后台 Blender 原版 _auto_detect 夹具的对照（assets/arp/auto_detect_fixture.json）。
//!
//! 夹具含两组：smart_depth=true（默认路径）与 smart_depth=false（网格前后表面深度）；
//! 脚标记刻意偏离脚中心，使 foot_dir 与 bank 三点覆盖脚朝向旋转符号。

use super::auto_detect::{auto_detect, AutoDetectError, AutoDetectInput, BodyMesh};
use super::body_markers::BodyMarkers;
use glam::Vec3;
use serde_json::Value;

const FIXTURE: &[u8] = include_bytes!("../../../../../../assets/arp/auto_detect_fixture.json");
const TOLERANCE: f32 = 5e-4;

fn vec3(v: &Value) -> Vec3 {
    let a = v.as_array().expect("坐标为数组");
    Vec3::new(
        a[0].as_f64().unwrap() as f32,
        a[1].as_f64().unwrap() as f32,
        a[2].as_f64().unwrap() as f32,
    )
}

struct Fixture {
    root: Value,
}

impl Fixture {
    fn load() -> Self {
        let root: Value = serde_json::from_slice(FIXTURE).expect("夹具 JSON");
        Self { root }
    }

    fn vertices(&self) -> Vec<Vec3> {
        self.root["vertices"]
            .as_array()
            .expect("vertices")
            .iter()
            .map(vec3)
            .collect()
    }

    fn triangles(&self) -> Vec<u32> {
        self.root["triangles"]
            .as_array()
            .expect("triangles")
            .iter()
            .flat_map(|tri| {
                tri.as_array()
                    .expect("三角形")
                    .iter()
                    .map(|id| id.as_u64().unwrap() as u32)
            })
            .collect()
    }

    fn markers(&self) -> BodyMarkers {
        let mut markers = BodyMarkers::new();
        for (name, value) in self.root["manual_markers"].as_object().expect("manual_markers") {
            markers.insert(name.clone(), vec3(value));
        }
        markers
    }
}

/// 对一组夹具输出逐标记与 foot_dir 比对。
fn assert_case(fixture: &Fixture, smart_depth: bool, case: &Value) {
    let vertices = fixture.vertices();
    let triangles = fixture.triangles();
    let markers = fixture.markers();
    let body = BodyMesh { vertices: &vertices, triangles: &triangles };
    let input = AutoDetectInput { smart_depth };
    let output = auto_detect(&markers, &body, &input).expect("自动检测成功");
    let expected = case["auto_markers"].as_object().expect("auto_markers");
    assert_eq!(output.markers.len(), expected.len(), "标记数量与原版不一致");
    for (name, value) in expected {
        let want = vec3(value);
        let got = output.markers.get(name).unwrap_or_else(|| panic!("缺少 {name}"));
        let diff = (got - want).abs().max_element();
        assert!(diff <= TOLERANCE, "depth={smart_depth} {name}: got {got}, want {want}, diff {diff}");
    }
    let want_foot = [vec3(&case["foot_dir_l"]), vec3(&case["foot_dir_r"])];
    for (i, want) in want_foot.iter().enumerate() {
        let got = output.foot_dir[i];
        let diff = (got - *want).abs().max_element();
        assert!(diff <= TOLERANCE, "depth={smart_depth} foot_dir[{i}]: got {got}, want {want}, diff {diff}");
    }
}

#[test]
fn auto_detect_matches_blender_fixture_smart_depth() {
    let fixture = Fixture::load();
    assert_case(&fixture, true, &fixture.root);
}

#[test]
fn auto_detect_matches_blender_fixture_mesh_depth() {
    let fixture = Fixture::load();
    let case = &fixture.root["smart_depth_false"];
    assert_eq!(case["error"], false, "原版夹具不应报错");
    assert_case(&fixture, false, case);
}

#[test]
fn auto_detect_passes_through_existing_auto_markers() {
    let fixture = Fixture::load();
    let vertices = fixture.vertices();
    let triangles = fixture.triangles();
    let mut markers = fixture.markers();
    let finger = Vec3::new(0.6, 0.012, 1.1);
    markers.insert("index1_phal_2_auto", finger);
    let body = BodyMesh { vertices: &vertices, triangles: &triangles };
    let input = AutoDetectInput { smart_depth: true };
    let output = auto_detect(&markers, &body, &input).expect("自动检测成功");
    assert_eq!(output.markers.get("index1_phal_2_auto"), Some(finger));
    assert!(output.markers.get("root_loc").is_none(), "手动标记不应复制进输出");
}

#[test]
fn auto_detect_reports_missing_required_marker() {
    let fixture = Fixture::load();
    let vertices = fixture.vertices();
    let triangles = fixture.triangles();
    let markers = without(fixture.markers(), "hand_loc");
    let body = BodyMesh { vertices: &vertices, triangles: &triangles };
    let input = AutoDetectInput { smart_depth: true };
    let err = auto_detect(&markers, &body, &input).expect_err("应报缺失标记");
    assert_eq!(err, AutoDetectError::MissingMarker("hand_loc".to_string()));
}

/// 标记在网格外导致颈/脊柱射线未命中：原版 BODY 分支报 Aborted，不静默造值。
#[test]
fn auto_detect_reports_ray_miss_outside_mesh() {
    let fixture = Fixture::load();
    let vertices = fixture.vertices();
    let triangles = fixture.triangles();
    let mut markers = fixture.markers();
    markers.insert("neck_loc", Vec3::new(0.0, 0.0, 5.0));
    let body = BodyMesh { vertices: &vertices, triangles: &triangles };
    let input = AutoDetectInput { smart_depth: false };
    let err = auto_detect(&markers, &body, &input).expect_err("应报射线未命中");
    assert_eq!(
        err,
        AutoDetectError::Aborted("Could not find the neck,marker out of mesh?")
    );
}

fn without(markers: BodyMarkers, name: &str) -> BodyMarkers {
    let mut next = BodyMarkers::new();
    for key in markers.names() {
        if key != name {
            next.insert(key, markers.get(key).unwrap());
        }
    }
    next
}
