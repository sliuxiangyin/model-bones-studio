//! P6 A62：摆放贴合（排除移动子树、真实支撑面、旋转缩放、桌边/桌下、隐藏、撤销与重开）。

use std::{path::PathBuf, sync::Arc};

use glam::{EulerRot, Quat, Vec3};
use stage::{
    asset::{AssetCache, AssetData, MeshData, NodeData, PrimitiveData},
    editor::{Command, EditorSession, Mode},
    scene::{Aabb, AssetId, InstanceId, Transform},
};

#[path = "p6_common/mod.rs"]
mod common;

fn repo_root() -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root
}

fn unit_box_asset() -> Arc<AssetData> {
    let positions = vec![
        [-0.5, -0.5, -0.5],
        [0.5, -0.5, -0.5],
        [0.5, 0.5, -0.5],
        [-0.5, 0.5, -0.5],
        [-0.5, -0.5, 0.5],
        [0.5, -0.5, 0.5],
        [0.5, 0.5, 0.5],
        [-0.5, 0.5, 0.5],
    ];
    let indices = vec![
        0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6, 0, 4, 5, 0, 5, 1, 2, 6, 7, 2, 7, 3, 0, 3, 7, 0, 7, 4,
        1, 5, 6, 1, 6, 2,
    ];
    Arc::new(AssetData {
        source: PathBuf::from("synthetic_box.glb"),
        scene_index: 0,
        used_default_scene: true,
        roots: vec![0],
        nodes: vec![NodeData {
            name: Some("box".into()),
            parent: None,
            transform: Transform::IDENTITY,
            mesh: Some(0),
            world: glam::Mat4::IDENTITY,
        }],
        meshes: vec![MeshData {
            name: Some("boxmesh".into()),
            primitives: vec![PrimitiveData {
                material: None,
                positions,
                normals: None,
                tangents: None,
                uvs: None,
                indices: Some(indices),
            }],
        }],
        materials: Vec::new(),
        images: Vec::new(),
        bounds: Aabb {
            min: Vec3::splat(-0.5),
            max: Vec3::splat(0.5),
        },
        external_inputs: Vec::new(),
        unsupported: Vec::new(),
        skipped: Vec::new(),
        stats: Default::default(),
    })
}

fn import_box(session: &mut EditorSession, id: &str) {
    session
        .apply(Command::ImportAsset {
            id: AssetId::new(id).unwrap(),
            path: None,
            data: unit_box_asset(),
        })
        .unwrap();
}

fn add_box(
    session: &mut EditorSession,
    id: &str,
    asset: &str,
    transform: Transform,
    parent: Option<&str>,
) {
    session
        .apply(Command::CreateInstance {
            id: InstanceId::new(id).unwrap(),
            name: id.to_string(),
            asset: AssetId::new(asset).unwrap(),
            parent: parent.map(|parent| InstanceId::new(parent).unwrap()),
            transform,
        })
        .unwrap();
}

fn box_world_bottom_y(transform: &Transform) -> f32 {
    let matrix = transform.matrix();
    let mut min_y = f32::INFINITY;
    for x in [-0.5f32, 0.5] {
        for y in [-0.5f32, 0.5] {
            for z in [-0.5f32, 0.5] {
                let world = matrix * Vec3::new(x, y, z).extend(1.0);
                min_y = min_y.min(world.y);
            }
        }
    }
    min_y
}

fn box_session() -> EditorSession {
    let mut session = EditorSession::new(Mode::Edit);
    import_box(&mut session, "box");
    session.set_viewport(1280, 720).unwrap();
    session
}

#[test]
fn a62_cup_snaps_to_real_table_cloth_with_signed_distance_and_history() {
    let root = repo_root();
    let cup_path = root.join("workspace/tests/stage/P1/assets/prepared/cup.glb");
    let table_path =
        root.join("workspace/tests/stage/P1/assets/polyhaven/dining_table/dining_table.gltf");
    let mut cache = AssetCache::new();
    let cup_data = cache.load(&cup_path).expect("加载 cup.glb");
    let table_data = cache.load(&table_path).expect("加载餐桌");
    assert!(
        (cup_data.bounds.min.y - 0.002385602565482259).abs() < 1e-7,
        "杯底局部最低点应保持 P1/P4 几何：{}",
        cup_data.bounds.min.y
    );

    let mut session = EditorSession::new(Mode::Edit);
    session.set_viewport(1280, 720).unwrap();
    session
        .apply(Command::ImportAsset {
            id: AssetId::new("cup").unwrap(),
            path: Some(cup_path),
            data: cup_data,
        })
        .unwrap();
    session
        .apply(Command::ImportAsset {
            id: AssetId::new("table").unwrap(),
            path: Some(table_path),
            data: table_data,
        })
        .unwrap();
    add_box(&mut session, "table", "table", Transform::IDENTITY, None);
    add_box(
        &mut session,
        "cup",
        "cup",
        Transform::from_translation(Vec3::new(0.3, 0.8703, 0.1)),
        None,
    );
    session
        .apply(Command::Select {
            ids: vec![InstanceId::new("cup").unwrap()],
        })
        .unwrap();
    let before_origin = session
        .scene()
        .world_matrix(&InstanceId::new("cup").unwrap())
        .unwrap()
        .w_axis
        .truncate();
    assert!((before_origin.y - 0.8703).abs() < 1e-6);

    let effect = session
        .apply(Command::SnapToSupport {
            id: InstanceId::new("cup").unwrap(),
        })
        .expect("贴合应成功");
    assert!(effect.model_changed && effect.history_pushed, "{effect:?}");
    let report = session.last_snap().expect("应记录贴合报告").clone();
    assert!(report.supported, "{report:?}");
    assert_eq!(report.instance.as_str(), "cup");
    assert_eq!(report.support.as_ref().unwrap().instance.as_str(), "table");
    assert_eq!(report.support.as_ref().unwrap().node, "dining_table_cloth");
    assert!(report.bottom_sample_count >= 32);
    assert_eq!(report.supported_sample_count, report.bottom_sample_count);
    assert_eq!(report.unsupported_sample_count, 0);
    // P4 r2-run04 独立双精度几何核验的接触平移 0.8083942117801578。
    let p4_contact_cup_y = 0.8083942117801578;
    let p4_world_bottom_y = p4_contact_cup_y + 0.002385602565482259;
    assert!(
        (report.world_origin_after.y - p4_contact_cup_y).abs() < 2e-4,
        "贴合后杯实例 y={} 与 P4 参考 {} 偏差过大",
        report.world_origin_after.y,
        p4_contact_cup_y
    );
    assert!(
        (report.world_delta.y - (p4_contact_cup_y - 0.8703)).abs() < 2e-4,
        "世界位移 {:?}",
        report.world_delta
    );
    assert!(report.world_delta.x.abs() < 1e-5 && report.world_delta.z.abs() < 1e-5);
    assert!(report.local_delta.distance(report.world_delta) < 1e-5);
    let signed_before = report.signed_distance_before.unwrap();
    let signed_after = report.signed_distance_after.unwrap();
    assert!(
        signed_before > 0.06,
        "悬空阶段有符号距离应约 0.062：{signed_before}"
    );
    assert!(
        (signed_before + report.world_delta.y).abs() < 1e-5,
        "有符号距离应等于落距：{signed_before} vs {}",
        report.world_delta.y
    );
    assert!(
        signed_after.abs() < 1e-6,
        "贴合后有符号距离应接触为 0：{signed_after}"
    );
    assert!(
        (report.bottom_min_y_after.unwrap() - p4_world_bottom_y).abs() < 1e-4,
        "杯底世界最低 y={:?} 应贴近 P4 参考 {}",
        report.bottom_min_y_after,
        p4_world_bottom_y
    );
    assert!(
        (report.support_y.unwrap() - p4_world_bottom_y).abs() < 0.001,
        "接触支撑面高度 {:?} 与杯底差应在 1mm 内",
        report.support_y
    );
    // 只改平移；父子关系保持原样，不自动把杯子绑到桌子。
    let cup = session
        .scene()
        .instance(&InstanceId::new("cup").unwrap())
        .unwrap();
    assert!(cup.parent.is_none(), "贴合不应擅自改变父节点");
    assert!((cup.transform.scale - Vec3::ONE).length() < 1e-6);
    assert!((cup.transform.rotation - Quat::IDENTITY).length() < 1e-6);
    assert_eq!(session.selection().len(), 1);
    assert_eq!(session.selection()[0].as_str(), "cup");

    // 再次贴合应为零位移，不push历史。
    let history_before = session.history().undo_len();
    let repeat = session
        .apply(Command::SnapToSupport {
            id: InstanceId::new("cup").unwrap(),
        })
        .unwrap();
    let repeat_report = session.last_snap().unwrap().clone();
    assert!(
        !repeat.model_changed && !repeat.history_pushed,
        "{repeat:?} report={repeat_report:?}"
    );
    assert!(repeat_report.supported);
    assert!(
        repeat_report.world_delta.length() < 1e-5,
        "{repeat_report:?}"
    );
    assert_eq!(session.history().undo_len(), history_before);

    // 撤销回到原悬空位置，重做回到贴合位置。
    session.apply(Command::Undo).unwrap();
    let undone = session
        .scene()
        .world_matrix(&InstanceId::new("cup").unwrap())
        .unwrap()
        .w_axis
        .truncate();
    assert!((undone.y - 0.8703).abs() < 1e-5, "撤销后 y={}", undone.y);
    session.apply(Command::Redo).unwrap();
    let redone = session
        .scene()
        .world_matrix(&InstanceId::new("cup").unwrap())
        .unwrap()
        .w_axis
        .truncate();
    assert!((redone.y - report.world_origin_after.y).abs() < 1e-5);
}

#[test]
fn a62_rotated_and_scaled_box_uses_transformed_bottom() {
    let mut session = box_session();
    add_box(
        &mut session,
        "table",
        "box",
        Transform::from_translation(Vec3::new(0.0, 0.5, 0.0)).with_scale(Vec3::new(2.0, 0.2, 2.0)),
        None,
    );
    // 桌面顶部 y = 0.5 + 0.5*0.2 = 0.6。
    let rotation = Quat::from_euler(
        EulerRot::XYZ,
        25.0_f32.to_radians(),
        20.0_f32.to_radians(),
        15.0_f32.to_radians(),
    );
    let cup_transform = Transform::from_translation(Vec3::new(0.2, 1.0, 0.1))
        .with_rotation(rotation)
        .with_scale(Vec3::new(0.4, 0.3, 0.6));
    let bottom_before = box_world_bottom_y(&cup_transform);
    add_box(&mut session, "cup", "box", cup_transform, None);
    let effect = session
        .apply(Command::SnapToSupport {
            id: InstanceId::new("cup").unwrap(),
        })
        .unwrap();
    assert!(effect.model_changed && effect.history_pushed);
    let report = session.last_snap().unwrap();
    assert!(report.supported, "{report:?}");
    assert_eq!(report.support.as_ref().unwrap().instance.as_str(), "table");
    let expected_delta = 0.6 - bottom_before;
    assert!(
        (report.world_delta.y - expected_delta).abs() < 1e-4,
        "旋转缩放后位移 {:?} 应为 {expected_delta}",
        report.world_delta
    );
    let cup = session
        .scene()
        .instance(&InstanceId::new("cup").unwrap())
        .unwrap()
        .clone();
    assert!(
        (cup.transform.rotation - rotation).length() < 1e-5,
        "旋转应保留"
    );
    assert!(
        (cup.transform.scale - Vec3::new(0.4, 0.3, 0.6)).length() < 1e-5,
        "缩放应保留"
    );
    assert!(
        (cup.transform.translation - Vec3::new(0.2, 1.0 + expected_delta, 0.1)).length() < 1e-4
    );
    let bottom_after = box_world_bottom_y(&cup.transform);
    assert!(
        (bottom_after - 0.6).abs() < 1e-4,
        "贴合后底部应到桌面 0.6：{bottom_after}"
    );
    assert!(report.signed_distance_after.unwrap().abs() < 1e-6);
    assert!(cup.parent.is_none());
}

#[test]
fn a62_table_edge_overhang_snaps_with_partial_support() {
    let mut session = box_session();
    add_box(
        &mut session,
        "table",
        "box",
        Transform::from_translation(Vec3::new(0.0, 0.5, 0.0)).with_scale(Vec3::new(1.0, 0.2, 1.0)),
        None,
    );
    // 桌面 x∈[-0.5,0.5]，顶面 y=0.6；杯子中心 x=0.45，半宽 0.1，越过桌边。
    add_box(
        &mut session,
        "cup",
        "box",
        Transform::from_translation(Vec3::new(0.45, 1.0, 0.0)).with_scale(Vec3::splat(0.2)),
        None,
    );
    let effect = session
        .apply(Command::SnapToSupport {
            id: InstanceId::new("cup").unwrap(),
        })
        .unwrap();
    assert!(effect.model_changed);
    let report = session.last_snap().unwrap();
    assert!(report.supported, "{report:?}");
    assert_eq!(report.support.as_ref().unwrap().instance.as_str(), "table");
    assert!(
        report.supported_sample_count > 0 && report.unsupported_sample_count > 0,
        "桌边应同时有支撑与悬空采样点：{:?}",
        report
    );
    assert!((report.world_delta.y + 0.3).abs() < 1e-4, "{report:?}");
    let cup = session
        .scene()
        .instance(&InstanceId::new("cup").unwrap())
        .unwrap()
        .clone();
    assert!((box_world_bottom_y(&cup.transform) - 0.6).abs() < 1e-4);
    assert!(report.signed_distance_after.unwrap().abs() < 1e-6);
    assert!(cup.parent.is_none());
}

#[test]
fn a62_under_table_snaps_to_floor_not_upwards() {
    let mut session = box_session();
    // 桌面盒体 y∈[0.7,0.8]（顶 0.8、底 0.7），地面顶面 y=0。
    add_box(
        &mut session,
        "table",
        "box",
        Transform::from_translation(Vec3::new(0.0, 0.75, 0.0)).with_scale(Vec3::new(1.0, 0.1, 1.0)),
        None,
    );
    add_box(
        &mut session,
        "floor",
        "box",
        Transform::from_translation(Vec3::new(0.0, -0.05, 0.0))
            .with_scale(Vec3::new(4.0, 0.1, 4.0)),
        None,
    );
    // 杯子在桌下，底部 y=0.45，低于桌底 0.7。
    add_box(
        &mut session,
        "cup",
        "box",
        Transform::from_translation(Vec3::new(0.0, 0.5, 0.0)).with_scale(Vec3::splat(0.1)),
        None,
    );
    session
        .apply(Command::SnapToSupport {
            id: InstanceId::new("cup").unwrap(),
        })
        .unwrap();
    let report = session.last_snap().unwrap();
    assert!(report.supported, "{report:?}");
    assert_eq!(
        report.support.as_ref().unwrap().instance.as_str(),
        "floor",
        "桌下应向地面落下，不应穿桌向上贴到桌面"
    );
    assert!((report.world_delta.y + 0.45).abs() < 1e-4, "{report:?}");
    let cup = session
        .scene()
        .instance(&InstanceId::new("cup").unwrap())
        .unwrap()
        .clone();
    assert!((box_world_bottom_y(&cup.transform)).abs() < 1e-4);
}

#[test]
fn a62_hidden_support_and_hidden_target_are_not_used() {
    let mut session = box_session();
    add_box(
        &mut session,
        "table",
        "box",
        Transform::from_translation(Vec3::new(0.0, 0.75, 0.0)).with_scale(Vec3::new(1.0, 0.1, 1.0)),
        None,
    );
    add_box(
        &mut session,
        "floor",
        "box",
        Transform::from_translation(Vec3::new(0.0, -0.05, 0.0))
            .with_scale(Vec3::new(4.0, 0.1, 4.0)),
        None,
    );
    add_box(
        &mut session,
        "cup",
        "box",
        Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)).with_scale(Vec3::splat(0.1)),
        None,
    );
    // 隐藏桌子后，杯子上方物体只应看到地面。
    session
        .apply(Command::SetVisible {
            id: InstanceId::new("table").unwrap(),
            visible: false,
        })
        .unwrap();
    session
        .apply(Command::SnapToSupport {
            id: InstanceId::new("cup").unwrap(),
        })
        .unwrap();
    let report = session.last_snap().unwrap();
    assert!(report.supported);
    assert_eq!(report.support.as_ref().unwrap().instance.as_str(), "floor");
    assert!(report.world_delta.y < -0.9);

    // 隐藏地面后没有支撑：不改位置、不记历史。
    session.apply(Command::Undo).unwrap(); // 撤销贴合
    session
        .apply(Command::SetVisible {
            id: InstanceId::new("floor").unwrap(),
            visible: false,
        })
        .unwrap();
    let before = session.snapshot().unwrap();
    let history_before = session.history().undo_len();
    let effect = session
        .apply(Command::SnapToSupport {
            id: InstanceId::new("cup").unwrap(),
        })
        .unwrap();
    assert!(
        !effect.model_changed && !effect.history_pushed,
        "{effect:?}"
    );
    let report = session.last_snap().unwrap();
    assert!(
        !report.supported,
        "隐藏的桌子与地面都不应提供支撑：{report:?}"
    );
    assert_eq!(report.world_delta, Vec3::ZERO);
    assert_eq!(
        session.snapshot().unwrap(),
        before,
        "无命中不得改变已确认位置"
    );
    assert_eq!(session.history().undo_len(), history_before);

    // 隐藏移动对象本身：没有可见几何，不改变位置。
    session
        .apply(Command::SetVisible {
            id: InstanceId::new("cup").unwrap(),
            visible: false,
        })
        .unwrap();
    let effect = session
        .apply(Command::SnapToSupport {
            id: InstanceId::new("cup").unwrap(),
        })
        .unwrap();
    assert!(!effect.model_changed);
    let report = session.last_snap().unwrap();
    assert!(!report.supported);
    assert!(
        report.reason.as_deref().unwrap_or("").contains("可见几何"),
        "{report:?}"
    );
}

#[test]
fn a62_no_support_locked_and_moving_subtree_exclusion() {
    let mut session = box_session();
    add_box(
        &mut session,
        "floating",
        "box",
        Transform::from_translation(Vec3::new(0.0, 5.0, 0.0)),
        None,
    );
    let before = session.snapshot().unwrap();
    let history_before = session.history().undo_len();
    let effect = session
        .apply(Command::SnapToSupport {
            id: InstanceId::new("floating").unwrap(),
        })
        .unwrap();
    assert!(
        !effect.model_changed && !effect.history_pushed,
        "{effect:?}"
    );
    let report = session.last_snap().unwrap();
    assert!(!report.supported);
    assert_eq!(report.world_delta, Vec3::ZERO);
    assert_eq!(session.snapshot().unwrap(), before);
    assert_eq!(session.history().undo_len(), history_before);

    // 移动子树排除自身：父分组带子物体，子物体不应被自己支撑。
    let mut group_session = box_session();
    add_box(
        &mut group_session,
        "floor",
        "box",
        Transform::from_translation(Vec3::new(0.0, -0.05, 0.0))
            .with_scale(Vec3::new(4.0, 0.1, 4.0)),
        None,
    );
    group_session
        .apply(Command::CreateGroup {
            id: InstanceId::new("parent").unwrap(),
            name: "parent".into(),
            parent: None,
            transform: Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
        })
        .unwrap();
    add_box(
        &mut group_session,
        "child",
        "box",
        Transform::from_translation(Vec3::new(0.0, 0.0, 0.0)).with_scale(Vec3::new(0.5, 0.1, 0.5)),
        Some("parent"),
    );
    // 子盒局部 y=0 半高 0.1 => 世界中心 y=1.0、底部 0.9；其下只有地面。
    group_session
        .apply(Command::SnapToSupport {
            id: InstanceId::new("parent").unwrap(),
        })
        .unwrap();
    let report = group_session.last_snap().unwrap();
    assert!(report.supported, "{report:?}");
    assert_eq!(report.support.as_ref().unwrap().instance.as_str(), "floor");
    assert!(report.world_delta.y < -0.8, "{report:?}");
    // 子物体跟随父移动，父仍为 parent。
    let child = group_session
        .scene()
        .instance(&InstanceId::new("child").unwrap())
        .unwrap();
    assert_eq!(child.parent.as_ref().unwrap().as_str(), "parent");

    // 锁定对象拒绝贴合且不改任何状态。
    group_session
        .apply(Command::SetLocked {
            id: InstanceId::new("child").unwrap(),
            locked: true,
        })
        .unwrap();
    let before_locked = group_session.snapshot().unwrap();
    let error = group_session
        .apply(Command::SnapToSupport {
            id: InstanceId::new("child").unwrap(),
        })
        .expect_err("锁定对象应拒绝贴合");
    assert!(format!("{error:#}").contains("锁定"));
    assert_eq!(group_session.snapshot().unwrap(), before_locked);
}

#[test]
fn a62_flat_bottom_spanning_narrow_pedestal_uses_face_interior_support() {
    // 反例：宽平底面盒体架空在窄台上方，底面的四个顶点全部在窄台外。只从底部
    // 顶点向下投射会完全漏掉台面，直接穿过窄台落到地面；修复后应被台面支撑。
    for (label, pedestal_xz) in [("centered", (0.0_f32, 0.0_f32)), ("offset", (0.24, 0.24))] {
        let mut session = box_session();
        add_box(
            &mut session,
            "floor",
            "box",
            Transform::from_translation(Vec3::new(0.0, -0.05, 0.0))
                .with_scale(Vec3::new(4.0, 0.1, 4.0)),
            None,
        );
        // 窄台宽 4cm、高 20cm，顶面 y=0.6；底面 80cm×80cm 的盒体顶点全在台外。
        add_box(
            &mut session,
            "pedestal",
            "box",
            Transform::from_translation(Vec3::new(pedestal_xz.0, 0.5, pedestal_xz.1))
                .with_scale(Vec3::new(0.04, 0.2, 0.04)),
            None,
        );
        add_box(
            &mut session,
            "plank",
            "box",
            Transform::from_translation(Vec3::new(0.0, 1.0, 0.0))
                .with_scale(Vec3::new(0.8, 0.2, 0.8)),
            None,
        );
        for corner in [
            Vec3::new(-0.4, 0.9, -0.4),
            Vec3::new(0.4, 0.9, -0.4),
            Vec3::new(0.4, 0.9, 0.4),
            Vec3::new(-0.4, 0.9, 0.4),
        ] {
            let dx = (corner.x - pedestal_xz.0).abs();
            let dz = (corner.z - pedestal_xz.1).abs();
            assert!(dx > 0.02 && dz > 0.02, "{label}: 底面顶点应全部在窄台外");
        }
        let effect = session
            .apply(Command::SnapToSupport {
                id: InstanceId::new("plank").unwrap(),
            })
            .unwrap();
        assert!(effect.model_changed, "{label}: 应落到窄台而不是穿透");
        let report = session.last_snap().unwrap();
        assert!(report.supported, "{label}: {report:?}");
        assert_eq!(
            report.support.as_ref().unwrap().instance.as_str(),
            "pedestal",
            "{label}: 最近有效支撑应是窄台，不能穿透到地面：{report:?}"
        );
        assert!(
            (report.world_delta.y + 0.3).abs() < 1e-4,
            "{label}: 应从底 y=0.9 落到台面 y=0.6：{report:?}"
        );
        assert!(
            (report.signed_distance_before.unwrap() - 0.3).abs() < 1e-4,
            "{label}: {report:?}"
        );
        assert!(report.signed_distance_after.unwrap().abs() < 1e-6);
        let plank = session
            .scene()
            .instance(&InstanceId::new("plank").unwrap())
            .unwrap();
        assert!(
            (box_world_bottom_y(&plank.transform) - 0.6).abs() < 1e-4,
            "{label}: 贴合后底面应停在台面 y=0.6"
        );
        assert!(plank.parent.is_none());
    }
}

#[test]
fn a62_snap_saves_and_reopens_without_extra_movement() {
    use stage::asset::AssetCache;

    let dir = common::TestDir::acquire("p6-snap-reopen");
    let glb = dir.path().join("assets/box.glb");
    common::write_box_glb(&glb).expect("写盒体 GLB");
    let scene_path = dir.path().join("scene.json");
    let mut cache = AssetCache::new();
    let data = cache.load(&glb).expect("加载盒体");

    let mut session = EditorSession::new(Mode::Edit);
    session.set_viewport(1280, 720).unwrap();
    session
        .apply(Command::ImportAsset {
            id: AssetId::new("box").unwrap(),
            path: Some(glb),
            data,
        })
        .unwrap();
    add_box(
        &mut session,
        "table",
        "box",
        Transform::from_translation(Vec3::new(0.0, 0.5, 0.0)).with_scale(Vec3::new(2.0, 0.2, 2.0)),
        None,
    );
    add_box(
        &mut session,
        "cup",
        "box",
        Transform::from_translation(Vec3::new(0.1, 1.1, -0.1)).with_scale(Vec3::splat(0.2)),
        None,
    );
    session
        .apply(Command::SnapToSupport {
            id: InstanceId::new("cup").unwrap(),
        })
        .unwrap();
    let snapped_transform = session
        .scene()
        .instance(&InstanceId::new("cup").unwrap())
        .unwrap()
        .transform;
    let report = session.last_snap().unwrap().clone();
    assert!(report.supported);
    let snapped_origin_y = report.world_origin_after.y;
    stage::persist::save_scene_file(&mut session, Some(&scene_path), None).expect("保存场景");

    let mut reopened = EditorSession::new(Mode::Edit);
    reopened.set_viewport(1280, 720).unwrap();
    let mut cache = AssetCache::new();
    let mut loader = |path: &std::path::Path| cache.load(path);
    stage::persist::open_scene_file(&mut reopened, &scene_path, &mut loader).expect("重开场景");
    let reopened_cup = reopened
        .scene()
        .instance(&InstanceId::new("cup").unwrap())
        .unwrap();
    assert!((reopened_cup.transform.translation - snapped_transform.translation).length() < 1e-6);
    assert!((reopened_cup.transform.scale - snapped_transform.scale).length() < 1e-6);
    assert!((reopened_cup.transform.rotation - snapped_transform.rotation).length() < 1e-6);
    let reopened_world = reopened
        .scene()
        .world_matrix(&InstanceId::new("cup").unwrap())
        .unwrap()
        .w_axis
        .truncate();
    assert!((reopened_world.y - snapped_origin_y).abs() < 1e-6);

    let effect = reopened
        .apply(Command::SnapToSupport {
            id: InstanceId::new("cup").unwrap(),
        })
        .unwrap();
    assert!(
        !effect.model_changed && !effect.history_pushed,
        "{effect:?}"
    );
    let report = reopened.last_snap().unwrap();
    assert!(report.supported, "{report:?}");
    assert_eq!(report.support.as_ref().unwrap().instance.as_str(), "table");
    assert!(report.world_delta.length() < 1e-5, "{report:?}");
    assert!(report.signed_distance_after.unwrap().abs() < 1e-6);
}
