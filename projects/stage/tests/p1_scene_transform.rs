//! P1.1 集成测试：资产、实例、局部与世界变换、重复 ID 与层级环、包围盒与取景。
//!
//! 期望值全部手算，不引用被测实现里的矩阵构造，避免自证。

use glam::Vec3;
use stage::{
    camera::{default_view_direction, frame_bounds},
    scene::{
        Aabb, AssetId, InstanceId, InstanceSnapshot, Scene, SceneSnapshot, Transform, instance,
        unit_bounds,
    },
};

/// 实测与手算的最大分量差不超过 1e-5。
fn assert_close(actual: Vec3, expected: Vec3, label: &str) {
    let delta = (actual - expected).abs().max_element();
    assert!(
        delta <= 1e-5,
        "{label}：实测 {actual:?}，手算 {expected:?}，最大分量差 {delta}"
    );
}

fn snapshot_entry<'a>(snapshot: &'a SceneSnapshot, id: &str) -> &'a InstanceSnapshot {
    snapshot
        .instances
        .iter()
        .find(|entry| entry.id.as_str() == id)
        .unwrap_or_else(|| panic!("快照里没有实例 {id}"))
}

/// 一个椅子资产、两个同源实例的基准场景，与 A13/A14 的现场一致。
fn two_chairs() -> Scene {
    let mut scene = Scene::new();
    scene
        .register_asset(AssetId::new("chair").unwrap(), unit_bounds())
        .unwrap();
    scene
        .add_instance(
            instance(
                "chair-a",
                "chair",
                Transform::from_rotation_y(90.0).with_translation(Vec3::new(-1.5, 0.0, 0.0)),
                None,
            )
            .unwrap(),
        )
        .unwrap();
    scene
        .add_instance(
            instance(
                "chair-b",
                "chair",
                Transform::from_rotation_y(-90.0).with_translation(Vec3::new(1.5, 0.0, 0.0)),
                None,
            )
            .unwrap(),
        )
        .unwrap();
    scene
}

#[test]
fn parent_rotation_child_translation_and_non_uniform_scale_match_hand_computation() {
    let mut scene = Scene::new();
    scene
        .register_asset(AssetId::new("box").unwrap(), unit_bounds())
        .unwrap();
    scene
        .add_instance(
            instance(
                "parent",
                "box",
                Transform::from_rotation_y(90.0).with_translation(Vec3::new(1.0, 0.0, 0.0)),
                None,
            )
            .unwrap(),
        )
        .unwrap();
    scene
        .add_instance(
            instance(
                "child",
                "box",
                Transform::IDENTITY
                    .with_translation(Vec3::new(0.0, 2.0, 0.0))
                    .with_scale(Vec3::new(2.0, 1.0, 0.5)),
                Some("parent"),
            )
            .unwrap(),
        )
        .unwrap();

    let world = scene
        .world_matrix(&InstanceId::new("child").unwrap())
        .unwrap();

    // 手算：绕 +Y 转 90° 把 (x, y, z) 变成 (z, y, -x)。
    // 子节点先缩放 (2, 1, 0.5) 再平移 (0, 2, 0)，父节点再旋转并平移 (1, 0, 0)：
    // world(p) = (0.5·pz + 1, py + 2, -2·px)。
    for point in [
        Vec3::ZERO,
        Vec3::new(1.0, 1.0, 1.0),
        Vec3::new(-0.5, 0.25, 2.0),
    ] {
        let expected = Vec3::new(0.5 * point.z + 1.0, point.y + 2.0, -2.0 * point.x);
        let actual = (world * point.extend(1.0)).truncate();
        assert_close(actual, expected, "子实例世界矩阵");
    }

    let snapshot = scene.snapshot().unwrap();
    let parent = snapshot_entry(&snapshot, "parent");
    let child = snapshot_entry(&snapshot, "child");
    assert_eq!(parent.parent, None);
    assert_eq!(
        child.parent.as_ref().map(InstanceId::as_str),
        Some("parent")
    );

    // 父实例：world(p) = (pz + 1, py, -px)，对单位盒八角点取外包。
    assert_close(
        parent.world_bounds.min,
        Vec3::new(0.5, -0.5, -0.5),
        "父实例包围盒下界",
    );
    assert_close(
        parent.world_bounds.max,
        Vec3::new(1.5, 0.5, 0.5),
        "父实例包围盒上界",
    );
    // 子实例：world(p) = (0.5·pz + 1, py + 2, -2·px)。
    assert_close(
        child.world_bounds.min,
        Vec3::new(0.75, 1.5, -1.0),
        "子实例包围盒下界",
    );
    assert_close(
        child.world_bounds.max,
        Vec3::new(1.25, 2.5, 1.0),
        "子实例包围盒上界",
    );
    // 场景包围盒是可见实例的并。
    assert_close(
        snapshot.bounds.min,
        Vec3::new(0.5, -0.5, -1.0),
        "场景包围盒下界",
    );
    assert_close(
        snapshot.bounds.max,
        Vec3::new(1.5, 2.5, 1.0),
        "场景包围盒上界",
    );
}

#[test]
fn duplicate_ids_and_cycles_are_rejected_without_side_effects() {
    let mut scene = Scene::new();
    let chair = AssetId::new("chair").unwrap();
    scene.register_asset(chair.clone(), unit_bounds()).unwrap();
    assert!(
        scene.register_asset(chair.clone(), unit_bounds()).is_err(),
        "重复资产 ID 必须拒绝"
    );

    scene
        .add_instance(instance("a", "chair", Transform::IDENTITY, None).unwrap())
        .unwrap();
    let before = scene.snapshot().unwrap();
    assert!(
        scene
            .add_instance(instance("a", "chair", Transform::IDENTITY, None).unwrap())
            .is_err(),
        "重复实例 ID 必须拒绝"
    );
    scene
        .add_instance(instance("b", "chair", Transform::IDENTITY, Some("a")).unwrap())
        .unwrap();
    assert!(
        scene
            .add_instance(instance("c", "chair", Transform::IDENTITY, Some("ghost")).unwrap())
            .is_err(),
        "父实例不存在必须拒绝"
    );
    assert!(
        scene
            .add_instance(instance("d", "table", Transform::IDENTITY, None).unwrap())
            .is_err(),
        "引用未登记资产必须拒绝"
    );

    let a = InstanceId::new("a").unwrap();
    let b = InstanceId::new("b").unwrap();
    let error = scene.set_parent(&a, Some(b.clone())).unwrap_err();
    assert!(
        format!("{error:#}").contains("环"),
        "成环必须拒绝：{error:#}"
    );
    assert!(
        scene.set_parent(&b, Some(b.clone())).is_err(),
        "自挂必须拒绝"
    );
    assert_eq!(
        scene.instance(&a).unwrap().parent,
        None,
        "失败不得改动父指针"
    );
    assert_eq!(scene.instance(&b).unwrap().parent.as_ref(), Some(&a));

    let after = scene.snapshot().unwrap();
    assert_eq!(scene.instance_count(), 2);
    assert_eq!(after.instances.len(), before.instances.len() + 1);
    assert_eq!(after.asset_refcounts[&chair], 2);
}

#[test]
fn refuses_to_remove_an_instance_that_still_has_children() {
    let mut scene = Scene::new();
    scene
        .register_asset(AssetId::new("chair").unwrap(), unit_bounds())
        .unwrap();
    scene
        .add_instance(instance("a", "chair", Transform::IDENTITY, None).unwrap())
        .unwrap();
    scene
        .add_instance(instance("b", "chair", Transform::IDENTITY, Some("a")).unwrap())
        .unwrap();

    let a = InstanceId::new("a").unwrap();
    let error = scene.remove_instance(&a).unwrap_err();
    assert!(
        format!("{error:#}").contains("子实例"),
        "应说明原因：{error:#}"
    );
    assert_eq!(scene.instance_count(), 2, "拒绝后结构不变");

    scene
        .remove_instance(&InstanceId::new("b").unwrap())
        .unwrap();
    scene.remove_instance(&a).unwrap();
    assert_eq!(scene.instance_count(), 0);
    assert!(scene.snapshot().unwrap().bounds.is_empty());
}

#[test]
fn empty_scene_still_frames_a_valid_camera() {
    let scene = Scene::new();
    let snapshot = scene.snapshot().unwrap();
    assert!(snapshot.bounds.is_empty(), "空场景没有包围盒");

    let camera = frame_bounds(&snapshot.bounds, 16.0 / 9.0, 45.0, default_view_direction());
    camera.validate().expect("空场景也必须得到合法相机");
    assert_eq!(camera.target, Vec3::ZERO);

    // 空包围盒按单位盒处理；严格落在单位盒内的盒子必须完整进入视锥。
    let inside = Aabb {
        min: Vec3::splat(-0.25),
        max: Vec3::splat(0.25),
    };
    for corner in inside.corners() {
        let clip = camera.view_projection() * corner.extend(1.0);
        assert!(clip.w > 0.0, "角点 {corner:?} 落在相机后方");
        let ndc = clip.truncate() / clip.w;
        assert!(
            ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0 && (0.0..=1.0).contains(&ndc.z),
            "角点 {corner:?} 落在视锥外：{ndc:?}"
        );
    }
}

#[test]
fn snapshot_is_sorted_by_id_and_keeps_parents_and_refcounts() {
    let scene = two_chairs();
    let snapshot = scene.snapshot().unwrap();

    let ids: Vec<&str> = snapshot
        .instances
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(ids, vec!["chair-a", "chair-b"], "快照按实例 ID 稳定排序");
    assert_eq!(snapshot.asset_refcounts[&AssetId::new("chair").unwrap()], 2);
    // 手算：椅子 A 绕 +Y 转 90° 再平移 (-1.5, 0, 0)，world(p) = (pz - 1.5, py, -px)。
    let chair_a = snapshot_entry(&snapshot, "chair-a");
    assert_close(
        chair_a.world_bounds.min,
        Vec3::new(-2.0, -0.5, -0.5),
        "椅子 A 下界",
    );
    assert_close(
        chair_a.world_bounds.max,
        Vec3::new(-1.0, 0.5, 0.5),
        "椅子 A 上界",
    );
    assert_close(snapshot.bounds.min, Vec3::new(-2.0, -0.5, -0.5), "场景下界");
    assert_close(snapshot.bounds.max, Vec3::new(2.0, 0.5, 0.5), "场景上界");
}

#[test]
fn hidden_instances_stay_in_the_snapshot_but_leave_the_bounds() {
    let mut scene = two_chairs();
    let mut hidden = instance("chair-c", "chair", Transform::IDENTITY, None).unwrap();
    hidden.visible = false;
    scene.add_instance(hidden).unwrap();

    let snapshot = scene.snapshot().unwrap();
    assert_eq!(snapshot.instances.len(), 3);
    assert!(!snapshot_entry(&snapshot, "chair-c").visible);
    assert_close(
        snapshot.bounds.max,
        Vec3::new(2.0, 0.5, 0.5),
        "隐藏实例不进入包围盒",
    );
}

#[test]
fn moving_and_removing_one_chair_leaves_the_other_untouched() {
    let mut scene = two_chairs();
    let before = scene.snapshot().unwrap();
    let chair_a_before = snapshot_entry(&before, "chair-a").clone();

    scene
        .set_transform(
            &InstanceId::new("chair-b").unwrap(),
            Transform::from_rotation_y(45.0).with_translation(Vec3::new(0.5, 0.0, 1.0)),
        )
        .unwrap();
    let moved = scene.snapshot().unwrap();
    let chair_a_moved = snapshot_entry(&moved, "chair-a");
    assert_eq!(
        chair_a_moved.world, chair_a_before.world,
        "另一把椅子位置不变"
    );
    assert_eq!(chair_a_moved.world_bounds, chair_a_before.world_bounds);
    assert!(chair_a_moved.visible, "另一把椅子仍然可见");
    assert_ne!(
        snapshot_entry(&moved, "chair-b").world,
        snapshot_entry(&before, "chair-b").world,
        "被移动的椅子变换确实改变"
    );

    scene
        .remove_instance(&InstanceId::new("chair-b").unwrap())
        .unwrap();
    let after = scene.snapshot().unwrap();
    assert_eq!(after.instances.len(), 1);
    assert_eq!(
        snapshot_entry(&after, "chair-a").world,
        chair_a_before.world
    );
    assert_eq!(after.asset_refcounts[&AssetId::new("chair").unwrap()], 1);
}
