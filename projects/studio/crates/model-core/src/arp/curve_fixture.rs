//! 与后台 Blender 原版 maths_geo 曲线夹具（assets/arp/curve_fixture.json）的逐点对照。

use super::curve::{generate_nurbs_curve, get_curve_length, resample_curve};
use glam::Vec3;
use serde_json::Value;

const FIXTURE: &[u8] = include_bytes!("../../../../../../assets/arp/curve_fixture.json");
const TOLERANCE: f32 = 2e-4;

fn vec3(v: &Value) -> Vec3 {
    let a = v.as_array().expect("坐标为数组");
    Vec3::new(
        a[0].as_f64().unwrap() as f32,
        a[1].as_f64().unwrap() as f32,
        a[2].as_f64().unwrap() as f32,
    )
}

fn assert_points(label: &str, got: &[Vec3], want: &[Vec3]) {
    assert_eq!(got.len(), want.len(), "{label}: 点数不一致");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        let diff = (*g - *w).abs().max_element();
        assert!(diff <= TOLERANCE, "{label}[{i}]: got {g}, want {w}, diff {diff}");
    }
}

#[test]
fn curve_helpers_match_blender_fixture() {
    let root: Value = serde_json::from_slice(FIXTURE).expect("夹具 JSON");
    let cases = root["cases"].as_array().expect("cases");
    assert!(!cases.is_empty());
    for (ci, case) in cases.iter().enumerate() {
        let points: Vec<Vec3> = case["points"].as_array().unwrap().iter().map(vec3).collect();
        let degree = case["degree"].as_u64().unwrap() as usize;
        let num_points = case["num_points"].as_u64().unwrap() as usize;
        let nurbs = generate_nurbs_curve(&points, degree, num_points);
        let want_nurbs: Vec<Vec3> = case["nurbs"].as_array().unwrap().iter().map(vec3).collect();
        assert_points(&format!("case{ci} nurbs"), &nurbs, &want_nurbs);

        let length = get_curve_length(&nurbs);
        let want_length = case["length"].as_f64().unwrap() as f32;
        assert!(
            (length - want_length).abs() <= TOLERANCE,
            "case{ci} length: got {length}, want {want_length}"
        );

        for (ri, sample) in case["resamples"].as_array().unwrap().iter().enumerate() {
            let got = resample_curve(
                &nurbs,
                length,
                sample["amount"].as_u64().unwrap() as usize,
                sample["symmetrical"].as_bool().unwrap(),
                sample["offset_first"].as_bool().unwrap(),
                sample["keep_tip"].as_bool().unwrap(),
            );
            let want: Vec<Vec3> = sample["out"].as_array().unwrap().iter().map(vec3).collect();
            assert_points(&format!("case{ci} resample{ri}"), &got, &want);
        }
    }
}
