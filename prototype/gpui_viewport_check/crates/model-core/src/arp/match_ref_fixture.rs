//! 与后台 Blender 原版 `_match_ref` 夹具的逐骨对照（`assets/arp/match_ref_fixture.json`）。

use super::body_markers::BodyMarkers;
use super::match_ref::{initial_scale, match_ref, MatchRefInput};
use super::ref_rig::RefRig;
use glam::Vec3;
use serde_json::Value;

const FIXTURE: &[u8] = include_bytes!("../../../../../../assets/arp/match_ref_fixture.json");
const TOLERANCE: f32 = 5e-4;

fn vec3(v: &Value) -> Vec3 {
    let a = v.as_array().expect("坐标为数组");
    Vec3::new(
        a[0].as_f64().unwrap() as f32,
        a[1].as_f64().unwrap() as f32,
        a[2].as_f64().unwrap() as f32,
    )
}

fn wrap_angle_delta(a: f32, b: f32) -> f32 {
    let two_pi = std::f32::consts::TAU;
    let d = (a - b).rem_euclid(two_pi);
    d.min(two_pi - d)
}

struct Fixture {
    root: Value,
}

impl Fixture {
    fn load() -> Self {
        let root: Value = serde_json::from_slice(FIXTURE).expect("夹具 JSON");
        Self { root }
    }

    fn markers(&self) -> BodyMarkers {
        let mut markers = BodyMarkers::new();
        for (name, value) in self.root["markers"].as_object().expect("markers") {
            // 下巴标记只服务于首期已剔除的面部块。
            if name == "chin_loc" {
                continue;
            }
            markers.insert(name.clone(), vec3(value));
        }
        markers
    }

    fn settings(&self) -> Value {
        self.root["settings"].clone()
    }

    fn input(&self) -> MatchRefInput {
        let settings = self.settings();
        let rig_scale = self.root["rig_scale"][0].as_f64().unwrap() as f32;
        MatchRefInput {
            rig_scale,
            foot_dir: [vec3(&settings["foot_dir_l"]), vec3(&settings["foot_dir_r"])],
            fingers_enable: settings["fingers_enable"].as_bool().unwrap(),
            fingers_to_detect: settings["fingers_to_detect"].as_u64().unwrap() as u8,
            smart_depth: settings["smart_depth"].as_bool().unwrap(),
        }
    }
}

#[test]
fn initial_scale_matches_blender_rig_scale() {
    let fixture = Fixture::load();
    let body_z = fixture.root["body_dimensions_z"].as_f64().unwrap() as f32;
    let reference_scale = fixture.root["rig_scale"][0].as_f64().unwrap() as f32;
    let scale = initial_scale(body_z);
    assert!(
        (scale - reference_scale).abs() < 1e-5,
        "初始缩放 {scale} 与 Blender {reference_scale} 不一致"
    );
    let template_z = fixture.root["template_dimensions"][2].as_f64().unwrap() as f32;
    assert!((initial_scale(template_z) - 1.0).abs() < 1e-6);
}

#[test]
fn match_ref_matches_blender_reference_bones() {
    let fixture = Fixture::load();
    let markers = fixture.markers();
    let input = fixture.input();
    let mut rig = RefRig::from_template();
    match_ref(&mut rig, &markers, &input).expect("match_ref 执行失败");
    let bones = fixture.root["bones"].as_array().expect("bones");

    let mut worst_pos = (0.0f32, String::new());
    let mut worst_axis = (0.0f32, String::new());
    let mut worst_roll = (0.0f32, String::new());
    for bone in bones {
        let name = bone["name"].as_str().expect("name");
        let i = rig.index_of(name).unwrap_or_else(|| panic!("模板缺少骨骼 {name}"));
        let dpos = (rig.head(i) - vec3(&bone["head"]))
            .length()
            .max((rig.tail(i) - vec3(&bone["tail"])).length());
        if dpos > worst_pos.0 {
            worst_pos = (dpos, name.to_string());
        }
        let daxis = (rig.x_axis(i) - vec3(&bone["x_axis"]))
            .length()
            .max((rig.z_axis(i) - vec3(&bone["z_axis"])).length());
        if daxis > worst_axis.0 {
            worst_axis = (daxis, name.to_string());
        }
        let droll = wrap_angle_delta(rig.roll(i), bone["roll"].as_f64().unwrap() as f32);
        if droll > worst_roll.0 {
            worst_roll = (droll, name.to_string());
        }
    }
    assert!(
        worst_pos.0 < TOLERANCE,
        "位置最大偏差 {} 于 {}",
        worst_pos.0,
        worst_pos.1
    );
    assert!(
        worst_axis.0 < TOLERANCE,
        "轴向最大偏差 {} 于 {}",
        worst_axis.0,
        worst_axis.1
    );
    assert!(
        worst_roll.0 < TOLERANCE,
        "roll 最大偏差 {} 于 {}",
        worst_roll.0,
        worst_roll.1
    );
}
