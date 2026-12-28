//! 部件确认 sidecar 的往返：人工确认要盖回自动分类，部件几何变了就整份作废。
//!
//! 这一层没有 GLB 参与：签名由 PartGeometry 直接算出来，写和读都只认
//! 模型同名加 .part-classification.json 这一个文件。

use std::path::PathBuf;

use glam::Vec3;

use super::*;
use crate::face::parts::{PartClassification, PartGeometry, PartKind};

fn geometry() -> Vec<PartGeometry> {
    vec![
        PartGeometry {
            node: "HG_Eyes".into(),
            primitive: 0,
            triangles: 120,
            min: Vec3::new(-0.1, 0.0, 1.5),
            max: Vec3::new(0.1, 0.2, 1.6),
        },
        PartGeometry {
            node: "HG_TeethUpper".into(),
            primitive: 0,
            triangles: 80,
            min: Vec3::new(-0.05, 0.0, 1.4),
            max: Vec3::new(0.05, 0.1, 1.45),
        },
    ]
}

/// 自动分类的结果：两个部件都判不出，都待确认。
fn auto_classifications() -> Vec<PartClassification> {
    vec![
        PartClassification {
            node: "HG_Eyes".into(),
            primitive: 0,
            kind: PartKind::Unknown,
            bone: None,
            confidence: 0.2,
            confirmed: false,
            note: "名称与几何都判不出".into(),
            manual: false,
        },
        PartClassification {
            node: "HG_TeethUpper".into(),
            primitive: 0,
            kind: PartKind::Unknown,
            bone: None,
            confidence: 0.2,
            confirmed: false,
            note: "名称与几何都判不出".into(),
            manual: false,
        },
    ]
}

fn scratch_model(name: &str) -> PathBuf {
    let dir = crate::project::workdir()
        .unwrap()
        .join(format!("mbs-part-sidecar-{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("model.glb");
    std::fs::write(&path, b"glb").unwrap();
    path
}

#[test]
fn manual_confirmation_overrides_the_automatic_classification() {
    let model = scratch_model("restore");
    let parts = geometry();
    let signature = part_classification_signature(&parts);
    write_part_classifications(
        &model,
        &signature,
        &[("HG_Eyes".to_string(), 0, PartKind::Eyeball)],
    )
    .expect("写 sidecar 失败");

    let mut classifications = auto_classifications();
    restore_part_classifications(&model, &signature, &mut classifications);

    let eyes = &classifications[0];
    assert_eq!(eyes.kind, PartKind::Eyeball, "人工确认的类别要盖掉自动分类");
    assert!(
        eyes.confirmed && eyes.manual,
        "人工确认的部件必须是已确认且标记人工"
    );
    assert!(
        (eyes.confidence - 1.0).abs() < f32::EPSILON,
        "人工确认的置信度记为 1.0"
    );

    let teeth = &classifications[1];
    assert_eq!(
        teeth.kind,
        PartKind::Unknown,
        "sidecar 里没有的部件保持自动分类"
    );
    assert!(!teeth.manual && !teeth.confirmed);

    let _ = std::fs::remove_dir_all(model.parent().unwrap());
}

#[test]
fn a_changed_part_geometry_drops_every_manual_entry() {
    let model = scratch_model("stale");
    let parts = geometry();
    let signature = part_classification_signature(&parts);
    write_part_classifications(
        &model,
        &signature,
        &[("HG_Eyes".to_string(), 0, PartKind::Eyeball)],
    )
    .expect("写 sidecar 失败");

    // 部件尺寸变了：签名跟着变，旧的人工确认不能再用。
    let mut changed = geometry();
    changed[0].max.x += 0.5;
    let mut classifications = auto_classifications();
    restore_part_classifications(
        &model,
        &part_classification_signature(&changed),
        &mut classifications,
    );

    assert!(
        classifications
            .iter()
            .all(|entry| !entry.manual && !entry.confirmed),
        "签名不符时整份 sidecar 作废，不能留半份人工结论"
    );
    assert!(
        classifications[0].note.contains("作废"),
        "要告诉用户旧确认为什么没生效：{}",
        classifications[0].note
    );

    let _ = std::fs::remove_dir_all(model.parent().unwrap());
}

#[test]
fn an_empty_manual_list_removes_the_sidecar() {
    let model = scratch_model("empty");
    let parts = geometry();
    let signature = part_classification_signature(&parts);
    write_part_classifications(
        &model,
        &signature,
        &[("HG_Eyes".to_string(), 0, PartKind::Eyeball)],
    )
    .expect("写 sidecar 失败");
    let sidecar = crate::project::data_path(
        &model,
        crate::project::Group::Annotations,
        crate::project::files::PART_CLASSIFICATION,
    )
    .unwrap();
    assert!(sidecar.exists(), "有人工确认时 sidecar 必须存在");

    write_part_classifications(&model, &signature, &[]).expect("清空 sidecar 失败");
    assert!(!sidecar.exists(), "撤销全部人工确认后不该留一份空表");

    let mut classifications = auto_classifications();
    restore_part_classifications(&model, &signature, &mut classifications);
    assert!(classifications.iter().all(|entry| !entry.manual));

    let _ = std::fs::remove_dir_all(model.parent().unwrap());
}

#[test]
fn a_missing_or_broken_sidecar_falls_back_to_the_automatic_classification() {
    let model = scratch_model("broken");
    let parts = geometry();
    let signature = part_classification_signature(&parts);

    // 没有 sidecar：静默回退。
    let mut classifications = auto_classifications();
    restore_part_classifications(&model, &signature, &mut classifications);
    assert!(classifications.iter().all(|entry| !entry.manual));

    // 坏掉的 sidecar：同样不能让模型加载失败。
    std::fs::write(
        crate::project::data_path(
            &model,
            crate::project::Group::Annotations,
            crate::project::files::PART_CLASSIFICATION,
        )
        .unwrap(),
        b"{ not json",
    )
    .expect("写坏 sidecar 失败");
    let mut classifications = auto_classifications();
    restore_part_classifications(&model, &signature, &mut classifications);
    assert!(classifications.iter().all(|entry| !entry.manual));

    let _ = std::fs::remove_dir_all(model.parent().unwrap());
}

#[test]
fn same_name_nodes_have_distinct_persistent_keys() {
    let mut registry = super::ComponentRegistry::default();
    for label in ["Body", "Body", "Body [#7]"] {
        registry.reserve(label);
    }
    let first = registry.id_for(7, "Body");
    let second = registry.id_for(8, "Body");
    let literal = registry.id_for(9, "Body [#7]");
    assert_eq!(registry.id_for(7, "Body"), first);
    assert_ne!(first, second);
    assert_eq!(registry.names[literal as usize - 1], "Body [#7]");
    let distinct: std::collections::HashSet<_> = registry.names.iter().collect();
    assert_eq!(distinct.len(), 3);

    let mut entries = auto_classifications();
    for (entry, name) in entries.iter_mut().zip(&registry.names) {
        entry.node.clone_from(name);
        entry.primitive = 0;
    }
    let path = scratch_model("same-name");
    let selection = [(registry.names[1].clone(), 0, PartKind::Tongue)];
    write_part_classifications(&path, "signature", &selection).unwrap();
    restore_part_classifications(&path, "signature", &mut entries);
    assert!(!entries[0].manual);
    assert!(entries[1].manual && entries[1].kind == PartKind::Tongue);
    write_part_classifications(&path, "signature", &[]).unwrap();
}
