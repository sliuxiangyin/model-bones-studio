//! 场景层单元测试：ID 唯一性、引用闭合、层级环、移除保护与包围盒口径。

use glam::Vec3;

use super::*;

fn scene_with_asset() -> Scene {
    let mut scene = Scene::new();
    scene
        .register_asset(AssetId::new("chair").unwrap(), unit_bounds())
        .unwrap();
    scene
}

fn add(scene: &mut Scene, id: &str, parent: Option<&str>) {
    scene
        .add_instance(instance(id, "chair", Transform::IDENTITY, parent).unwrap())
        .unwrap();
}

#[test]
fn rejects_duplicate_asset_and_instance_ids() {
    let mut scene = scene_with_asset();
    assert!(
        scene
            .register_asset(AssetId::new("chair").unwrap(), unit_bounds())
            .is_err()
    );
    add(&mut scene, "a", None);
    assert!(
        scene
            .add_instance(instance("a", "chair", Transform::IDENTITY, None).unwrap())
            .is_err()
    );
}

#[test]
fn replace_asset_updates_bounds_and_rejects_unknown_ids() {
    let mut scene = scene_with_asset();
    let id = AssetId::new("chair").unwrap();
    let wider = Aabb {
        min: Vec3::splat(-2.0),
        max: Vec3::splat(2.0),
    };
    scene.replace_asset(&id, wider).unwrap();
    assert_eq!(scene.asset_local_bounds(&id), Some(wider));
    assert!(
        scene
            .replace_asset(&AssetId::new("ghost").unwrap(), wider)
            .is_err()
    );
}

#[test]
fn rejects_unknown_asset_and_unknown_parent() {
    let mut scene = scene_with_asset();
    assert!(
        scene
            .add_instance(instance("a", "table", Transform::IDENTITY, None).unwrap())
            .is_err()
    );
    assert!(
        scene
            .add_instance(instance("a", "chair", Transform::IDENTITY, Some("ghost")).unwrap())
            .is_err()
    );
}

#[test]
fn rejects_hierarchy_cycles_and_keeps_structure() {
    let mut scene = scene_with_asset();
    add(&mut scene, "a", None);
    add(&mut scene, "b", Some("a"));
    let error = scene
        .set_parent(
            &InstanceId::new("a").unwrap(),
            Some(InstanceId::new("b").unwrap()),
        )
        .unwrap_err();
    assert!(format!("{error:#}").contains("环"));
    assert_eq!(
        scene
            .instance(&InstanceId::new("a").unwrap())
            .unwrap()
            .parent,
        None
    );
}

#[test]
fn refuses_to_remove_an_instance_with_children() {
    let mut scene = scene_with_asset();
    add(&mut scene, "a", None);
    add(&mut scene, "b", Some("a"));
    assert!(
        scene
            .remove_instance(&InstanceId::new("a").unwrap())
            .is_err()
    );
    scene
        .remove_instance(&InstanceId::new("b").unwrap())
        .unwrap();
    scene
        .remove_instance(&InstanceId::new("a").unwrap())
        .unwrap();
    assert_eq!(scene.instance_count(), 0);
}

#[test]
fn counts_asset_references() {
    let mut scene = scene_with_asset();
    add(&mut scene, "a", None);
    add(&mut scene, "b", None);
    assert_eq!(scene.asset_refcounts()[&AssetId::new("chair").unwrap()], 2);
}

#[test]
fn empty_scene_has_empty_bounds_and_snapshot() {
    let scene = Scene::new();
    assert!(scene.bounds().is_empty());
    let snapshot = scene.snapshot().unwrap();
    assert!(snapshot.instances.is_empty());
    assert!(snapshot.bounds.is_empty());
}

#[test]
fn hidden_instances_do_not_contribute_bounds() {
    let mut scene = scene_with_asset();
    scene
        .add_instance(
            instance(
                "a",
                "chair",
                Transform::from_translation(Vec3::new(10.0, 0.0, 0.0)),
                None,
            )
            .unwrap(),
        )
        .unwrap();
    let mut hidden = instance("b", "chair", Transform::IDENTITY, None).unwrap();
    hidden.visible = false;
    scene.add_instance(hidden).unwrap();
    let bounds = scene.bounds();
    assert!(bounds.min.x > 9.0, "隐藏实例不应进入包围盒：{bounds:?}");
}
