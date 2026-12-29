//! 「未确认的部件不加骨 / 不校正枢轴」的回归测试。
//!
//! 两条规则都只卡在部件分类的 confirmed 上：
//! * 面部骨（上睑骨、眉骨）只由**已确认**的眼球 / 眉部件推导；
//! * 眼球骨枢轴只在眼球部件**已确认**时才校正到包围盒中心。
//!
//! 资产级用例同时钉住反向不变量：已确认的部件照旧出骨、照旧校正——基准角色
//! 不该因为这两条规则少一根骨。

use std::path::Path;

use glam::{Mat3, Vec3};

use super::weights::{apply_face_weight_rules, derive_face_bones};
use super::*;
use crate::skinning::{BodyMesh, Influence, SkinWeights};
use crate::config::BoneName;
use crate::face::parts::{PartClassification, PartGeometry, PartKind};
use crate::skeleton::{DraftSkeleton, RigStatus, SkeletonBone};

fn part(
    node: &str,
    kind: PartKind,
    confirmed: bool,
    center: Vec3,
) -> (PartGeometry, PartClassification) {
    let half = Vec3::new(0.05, 0.05, 0.05);
    (
        PartGeometry {
            node: node.to_string(),
            primitive: 0,
            triangles: 64,
            min: center - half,
            max: center + half,
        },
        PartClassification {
            node: node.to_string(),
            primitive: 0,
            kind,
            bone: None,
            confidence: if confirmed { 0.95 } else { 0.60 },
            confirmed,
            note: String::new(),
            manual: false,
        },
    )
}

/// 两只眼 + 两条眉，confirmed 一致。
fn face_parts(confirmed: bool) -> (Vec<PartGeometry>, Vec<PartClassification>) {
    let items = [
        ("eye-l", PartKind::Eyeball, Vec3::new(0.3, 0.0, 5.6)),
        ("eye-r", PartKind::Eyeball, Vec3::new(-0.3, 0.0, 5.6)),
        ("brow-l", PartKind::Brow, Vec3::new(0.3, 0.0, 5.7)),
        ("brow-r", PartKind::Brow, Vec3::new(-0.3, 0.0, 5.7)),
    ];
    let mut geometry = Vec::new();
    let mut classifications = Vec::new();
    for (node, kind, center) in items {
        let (part, classification) = part(node, kind, confirmed, center);
        geometry.push(part);
        classifications.push(classification);
    }
    (geometry, classifications)
}

fn eye_bone(name: BoneName, head: Vec3) -> SkeletonBone {
    SkeletonBone {
        name: name.as_str().to_string(),
        parent: Some(BoneName::Head.as_str().to_string()),
        head,
        tail: head + Vec3::new(0.0, 0.0, 0.05),
        deform: false,
        axes: Mat3::IDENTITY,
    }
}

/// 眼球骨停在 landmark 估算点上。
fn eye_skeleton() -> DraftSkeleton {
    DraftSkeleton {
        status: RigStatus::Draft,
        bones: vec![
            eye_bone(BoneName::EyeL, Vec3::new(0.28, 0.0, 5.55)),
            eye_bone(BoneName::EyeR, Vec3::new(-0.28, 0.0, 5.55)),
        ],
        character_height: 7.0,
    }
}

/// 未确认的部件不推导任何面部骨，也就没有上睑权重带。
#[test]
fn unconfirmed_parts_add_no_facial_bones() {
    let (geometry, classifications) = face_parts(false);
    let brow_meshes = vec![Vec::new(), Vec::new()];
    let (specs, bands) = derive_face_bones(None, &geometry, &classifications, &brow_meshes);
    assert!(specs.is_empty(), "未确认的部件不该推导面部骨，实得 {} 根", specs.len());
    assert!(bands.is_empty(), "没有上睑骨就不该有上睑权重带");
}

/// 已确认的部件照旧出骨：两根上睑骨 + 两根眉骨。
#[test]
fn confirmed_parts_still_derive_their_facial_bones() {
    let (geometry, classifications) = face_parts(true);
    let brow_meshes = vec![Vec::new(), Vec::new()];
    let (specs, _bands) = derive_face_bones(None, &geometry, &classifications, &brow_meshes);
    let names: Vec<&str> = specs.iter().map(|spec| spec.name.as_str()).collect();
    for expected in [BoneName::LidUpperL, BoneName::LidUpperR, BoneName::BrowL, BoneName::BrowR] {
        assert!(names.contains(&expected.as_str()), "缺少 {}", expected.as_str());
    }
}

/// 未确认的眼球部件不校正枢轴：骨头留在 landmark 估算点。
#[test]
fn unconfirmed_eyeball_keeps_the_landmark_pivot() {
    let (geometry, classifications) = face_parts(false);
    let mut skeleton = eye_skeleton();
    let before: Vec<Vec3> = skeleton.bones.iter().map(|bone| bone.head).collect();
    let pivots = relocate_eye_pivots(&mut skeleton, &geometry, &classifications, &[]);
    assert!(pivots.is_empty(), "未确认的眼球部件不该校正枢轴");
    let after: Vec<Vec3> = skeleton.bones.iter().map(|bone| bone.head).collect();
    assert_eq!(before, after, "骨头必须留在估算点，不能被挪走");
}

/// 已确认的眼球部件照旧把枢轴校正到包围盒中心。
#[test]
fn confirmed_eyeball_moves_the_pivot_to_the_part_centre() {
    let (geometry, classifications) = face_parts(true);
    let mut skeleton = eye_skeleton();
    let pivots = relocate_eye_pivots(&mut skeleton, &geometry, &classifications, &[]);
    assert_eq!(pivots.len(), 2, "两只眼各校正一次");
    let eye_l = skeleton
        .bones
        .iter()
        .find(|bone| bone.name == BoneName::EyeL.as_str())
        .expect("骨架里应当有 eye_l");
    assert!(
        (eye_l.head - Vec3::new(0.3, 0.0, 5.6)).length() < 1e-5,
        "eye_l 应当落在眼球部件包围盒中心，实得 {:?}",
        eye_l.head
    );
}

/// 真实资产上的不变量：有没有面部骨、校正没校正枢轴，只取决于对应部件是否已确认。
#[test]
fn face_bones_and_pivots_follow_the_confirmation_on_real_assets() {
    for name in ["nren-12_preview.glb", "role-1_export.glb"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../workspace/characters")
            .join(name);
        let Ok(loaded) = crate::loader::load_glb(&path) else {
            eprintln!("skip: 资产 {name} 不在仓库里");
            continue;
        };
        let eyes_confirmed = loaded
            .classifications
            .iter()
            .any(|entry| entry.kind == PartKind::Eyeball && entry.confirmed);
        let brows_confirmed = loaded
            .classifications
            .iter()
            .any(|entry| entry.kind == PartKind::Brow && entry.confirmed);
        let bones: Vec<&str> = loaded.skeleton.bones.iter().map(|bone| bone.name.as_str()).collect();
        let has_lid = bones
            .iter()
            .any(|bone| *bone == BoneName::LidUpperL.as_str() || *bone == BoneName::LidUpperR.as_str());
        let has_brow = bones
            .iter()
            .any(|bone| *bone == BoneName::BrowL.as_str() || *bone == BoneName::BrowR.as_str());
        assert_eq!(has_lid, eyes_confirmed, "{name}: 上睑骨只该在眼球部件已确认时出现");
        assert_eq!(has_brow, brows_confirmed, "{name}: 眉骨只该在眉部件已确认时出现");
        assert_eq!(
            !loaded.eye_pivots.is_empty(),
            eyes_confirmed,
            "{name}: 枢轴校正只该在眼球部件已确认时发生"
        );
    }
}

/// 全部顶点都挂在 head 上的权重表，交给面部规则去改。
fn head_only_weights(mesh: &BodyMesh) -> SkinWeights {
    let palette = vec![
        BoneName::Head.as_str().to_string(),
        BoneName::Jaw.as_str().to_string(),
    ];
    let per_vertex = (0..mesh.positions.len())
        .map(|_| {
            [
                Influence { bone: 0, weight: 1.0 },
                Influence { bone: 0, weight: 0.0 },
                Influence { bone: 0, weight: 0.0 },
                Influence { bone: 0, weight: 0.0 },
            ]
        })
        .collect();
    SkinWeights {
        solver: String::new(),
        palette,
        per_vertex,
        jaw_region: None,
    }
}

fn jaw_weight(slot: &[Influence; 4]) -> f32 {
    slot.iter()
        .filter(|influence| influence.bone == 1)
        .map(|influence| influence.weight)
        .sum()
}

/// 未确认的下牙部件不驱动面部权重规则；确认之后规则才把下唇顶点判给 jaw。
#[test]
fn unconfirmed_teeth_do_not_drive_the_face_weight_rules() {
    let geometry = vec![PartGeometry {
        node: "teeth-lower".to_string(),
        primitive: 0,
        triangles: 32,
        min: Vec3::new(-0.05, -0.30, 5.40),
        max: Vec3::new(0.05, -0.20, 5.50),
    }];
    let mut classifications = vec![PartClassification {
        node: "teeth-lower".to_string(),
        primitive: 0,
        kind: PartKind::TeethLower,
        bone: None,
        confidence: 0.60,
        confirmed: false,
        note: String::new(),
        manual: false,
    }];
    // 第一个点在下牙顶面以下（会被规则判给 jaw），第二个点在头顶方向。
    let mesh = BodyMesh {
        positions: vec![Vec3::new(0.0, -0.25, 5.45), Vec3::new(0.0, -0.25, 6.00)],
        triangles: Vec::new(),
    };
    let body_ranges = vec![(0_u32, 2_usize, 0_usize)];
    let head_floor = Some(5.0);

    let untouched = head_only_weights(&mesh);
    let mut weights = head_only_weights(&mesh);
    apply_face_weight_rules(
        &mut weights,
        &mesh,
        &geometry,
        &classifications,
        &body_ranges,
        None,
        None,
        head_floor,
    );
    for (index, slot) in weights.per_vertex.iter().enumerate() {
        let head: f32 = slot
            .iter()
            .filter(|influence| influence.bone == 0)
            .map(|influence| influence.weight)
            .sum();
        assert!(
            jaw_weight(slot) <= 1e-6,
            "未确认的部件不该改任何权重（顶点 {index} 拿到了 jaw）"
        );
        assert!(
            (head - 1.0).abs() < 1e-5,
            "权重应当原封不动留在 head（顶点 {index} 实得 {head}）"
        );
    }
    let _ = &untouched;

    classifications[0].confirmed = true;
    let mut weights = head_only_weights(&mesh);
    apply_face_weight_rules(
        &mut weights,
        &mesh,
        &geometry,
        &classifications,
        &body_ranges,
        None,
        None,
        head_floor,
    );
    assert!(
        jaw_weight(&weights.per_vertex[0]) > 0.0,
        "确认之后规则应当把下唇顶点判给 jaw"
    );
    assert!(
        jaw_weight(&weights.per_vertex[1]) <= 1e-6,
        "头顶方向的顶点不该被规则碰"
    );
}
