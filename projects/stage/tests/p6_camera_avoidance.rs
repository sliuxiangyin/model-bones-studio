//! P6 A63：镜头净空与连续路径（直通、薄墙、拐角、无效终点）。
//!
//! 合成薄墙/拐角盒体直接以 CPU 资产传入会话，不依赖 GPU；路径按 P5 过渡插值
//! 连续检测，受阻采用明确切镜，无效终点保留最后可用机位并提示。

use std::{path::PathBuf, sync::Arc};

use glam::{Mat4, Vec3};
use stage::{
    asset::{AssetData, MeshData, NodeData, PrimitiveData},
    camera::{CameraMode, CameraPose, CameraPreset, OutputAspect, camera_from_preset},
    editor::{CameraRouteAction, CameraRouteStatus, Command, EditorSession, Mode, parse_script},
    scene::{Aabb, AssetId, InstanceId, Transform},
    spatial::{ClearanceKind, check_path},
};

fn box_asset(name: &str, min: Vec3, max: Vec3) -> Arc<AssetData> {
    let positions = vec![
        [min.x, min.y, min.z],
        [max.x, min.y, min.z],
        [max.x, max.y, min.z],
        [min.x, max.y, min.z],
        [min.x, min.y, max.z],
        [max.x, min.y, max.z],
        [max.x, max.y, max.z],
        [min.x, max.y, max.z],
    ];
    let indices = vec![
        0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6, 0, 4, 5, 0, 5, 1, 2, 6, 7, 2, 7, 3, 0, 3, 7, 0, 7, 4,
        1, 5, 6, 1, 6, 2,
    ];
    Arc::new(AssetData {
        source: PathBuf::from(format!("{name}.glb")),
        scene_index: 0,
        used_default_scene: true,
        roots: vec![0],
        nodes: vec![NodeData {
            name: Some(name.into()),
            parent: None,
            transform: Transform::IDENTITY,
            mesh: Some(0),
            world: Mat4::IDENTITY,
        }],
        meshes: vec![MeshData {
            name: Some(format!("{name}-mesh")),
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
        bounds: Aabb { min, max },
        external_inputs: Vec::new(),
        unsupported: Vec::new(),
        skipped: Vec::new(),
        stats: Default::default(),
    })
}

fn empty_session() -> EditorSession {
    let mut session = EditorSession::new(Mode::Edit);
    session.set_viewport(1280, 720).unwrap();
    session
}

fn import_and_place(
    session: &mut EditorSession,
    asset_id: &str,
    instance_id: &str,
    data: Arc<AssetData>,
    transform: Transform,
) {
    session
        .apply(Command::ImportAsset {
            id: AssetId::new(asset_id).unwrap(),
            path: None,
            data,
        })
        .unwrap();
    session
        .apply(Command::CreateInstance {
            id: InstanceId::new(instance_id).unwrap(),
            name: instance_id.to_string(),
            asset: AssetId::new(asset_id).unwrap(),
            parent: None,
            transform,
        })
        .unwrap();
}

fn thin_wall() -> Arc<AssetData> {
    box_asset(
        "wall",
        Vec3::new(-0.005, -2.0, -3.0),
        Vec3::new(0.005, 2.0, 3.0),
    )
}

fn preset(
    id: &str,
    position: [f32; 3],
    target: [f32; 3],
    near: f32,
    far: f32,
    aspect: Option<OutputAspect>,
    mode: CameraMode,
    transition_secs: f32,
) -> CameraPreset {
    CameraPreset {
        id: id.to_string(),
        position,
        target,
        rotation: None,
        fov_y: 60.0,
        near: Some(near),
        far: Some(far),
        aspect,
        mode,
        target_object: None,
        transition_secs: Some(transition_secs),
    }
}

fn preset_with_fov(
    id: &str,
    position: [f32; 3],
    target: [f32; 3],
    fov_y: f32,
    near: f32,
    far: f32,
    aspect: Option<OutputAspect>,
    transition_secs: f32,
) -> CameraPreset {
    CameraPreset {
        id: id.to_string(),
        position,
        target,
        rotation: None,
        fov_y,
        near: Some(near),
        far: Some(far),
        aspect,
        mode: CameraMode::Free,
        target_object: None,
        transition_secs: Some(transition_secs),
    }
}

fn add_camera(session: &mut EditorSession, preset: CameraPreset) {
    session
        .apply(Command::AddCamera { preset })
        .unwrap_or_else(|error| panic!("新增机位 {} 失败：{error:#}", ""));
}

fn switch(
    session: &mut EditorSession,
    id: &str,
    secs: Option<f32>,
) -> stage::editor::CommandEffect {
    session
        .apply(Command::ViewSwitchCamera {
            id: id.to_string(),
            transition_secs: secs,
        })
        .unwrap_or_else(|error| panic!("切换机位 {id} 失败：{error:#}"))
}

fn probe(session: &mut EditorSession, id: &str, secs: Option<f32>) -> stage::editor::CommandEffect {
    session
        .apply(Command::ViewProbeCameraPath {
            id: id.to_string(),
            transition_secs: secs,
        })
        .unwrap_or_else(|error| panic!("探测机位 {id} 失败：{error:#}"))
}

#[test]
fn a63_direct_clear_path_probes_without_mutation_and_transitions_smoothly() {
    let mut session = empty_session();
    import_and_place(
        &mut session,
        "wall",
        "far-wall",
        thin_wall(),
        Transform::from_translation(Vec3::new(5.0, 1.0, 0.0)),
    );
    add_camera(
        &mut session,
        preset(
            "start",
            [-1.0, 1.0, 0.0],
            [0.5, 1.0, 0.0],
            0.1,
            20.0,
            Some(OutputAspect::Landscape16x9),
            CameraMode::Free,
            0.5,
        ),
    );
    add_camera(
        &mut session,
        preset(
            "end",
            [-1.0, 1.0, -2.0],
            [0.5, 1.0, -2.0],
            0.1,
            20.0,
            Some(OutputAspect::Landscape16x9),
            CameraMode::Free,
            0.5,
        ),
    );
    switch(&mut session, "start", Some(0.0));
    assert_eq!(session.active_camera(), Some("start"));
    assert_eq!(session.camera().position, Vec3::new(-1.0, 1.0, 0.0));
    assert_eq!(session.camera_warning(), None);

    let history_before = session.history().undo_len();
    let effect = probe(&mut session, "end", Some(0.5));
    assert!(
        !effect.model_changed && !effect.history_pushed,
        "{effect:?}"
    );
    let route = session
        .last_camera_route()
        .expect("探测应记录路径报告")
        .clone();
    assert_eq!(
        route.status,
        CameraRouteStatus::Clear,
        "{}",
        route.summary()
    );
    assert_eq!(route.action, CameraRouteAction::Transition);
    assert!(route.path_checked);
    assert!(route.witness.is_none());
    assert!(route.intervals > 0);
    // 探测不改变视角、活动机位、提示或过渡。
    assert_eq!(session.camera().position, Vec3::new(-1.0, 1.0, 0.0));
    assert_eq!(session.active_camera(), Some("start"));
    assert!(!session.has_transition());
    assert_eq!(session.camera_warning(), None);
    assert_eq!(session.history().undo_len(), history_before);

    let effect = switch(&mut session, "end", Some(0.5));
    assert!(effect.model_changed && !effect.history_pushed);
    assert_eq!(
        session.last_camera_route().unwrap().status,
        CameraRouteStatus::Clear
    );
    assert!(session.has_transition());
    assert_eq!(session.transition_target(), Some("end"));
    assert_eq!(session.active_camera(), Some("end"));
    assert_eq!(session.output_aspect(), Some(OutputAspect::Landscape16x9));
    assert_eq!(session.camera_warning(), None);
    session
        .apply(Command::ViewAdvanceTransition { delta_secs: 0.25 })
        .unwrap();
    assert!(
        (session.camera().position - Vec3::new(-1.0, 1.0, -1.0)).length() < 1e-4,
        "{:?}",
        session.camera().position
    );
    session
        .apply(Command::ViewAdvanceTransition { delta_secs: 0.25 })
        .unwrap();
    assert!(!session.has_transition());
    assert!((session.camera().position - Vec3::new(-1.0, 1.0, -2.0)).length() < 1e-4);
    assert_eq!(session.camera_warning(), None);
}

#[test]
fn a63_thin_wall_blocks_continuous_path_and_switches_by_explicit_cut() {
    let mut session = empty_session();
    import_and_place(
        &mut session,
        "wall",
        "wall",
        thin_wall(),
        Transform::IDENTITY,
    );
    add_camera(
        &mut session,
        preset(
            "start",
            [-2.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
            0.05,
            20.0,
            Some(OutputAspect::Landscape16x9),
            CameraMode::Free,
            0.5,
        ),
    );
    add_camera(
        &mut session,
        preset(
            "end",
            [2.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            0.05,
            20.0,
            Some(OutputAspect::Landscape16x9),
            CameraMode::Free,
            0.5,
        ),
    );
    switch(&mut session, "start", Some(0.0));
    assert_eq!(session.camera_warning(), None);

    let effect = probe(&mut session, "end", Some(0.5));
    assert!(!effect.model_changed);
    let route = session.last_camera_route().unwrap().clone();
    assert_eq!(
        route.status,
        CameraRouteStatus::BlockedCut,
        "{}",
        route.summary()
    );
    assert_eq!(route.action, CameraRouteAction::BlockedCut);
    assert!(route.path_checked);
    let witness = route.witness.as_ref().expect("受阻应有见证");
    assert_eq!(witness.instance.as_str(), "wall");
    assert!(witness.time > 0.3 && witness.time < 0.7, "{}", witness.time);
    assert!(route.intervals > 1);
    // 探测保持原状、不写提示。
    assert_eq!(session.camera().position, Vec3::new(-2.0, 1.0, 0.0));
    assert_eq!(session.active_camera(), Some("start"));
    assert!(!session.has_transition());
    assert_eq!(session.camera_warning(), None);

    let history_before = session.history().undo_len();
    let effect = switch(&mut session, "end", Some(0.5));
    assert!(effect.model_changed && !effect.history_pushed);
    let route = session.last_camera_route().unwrap().clone();
    assert_eq!(route.status, CameraRouteStatus::BlockedCut);
    assert_eq!(route.action, CameraRouteAction::BlockedCut);
    // 明确切镜：不建立过渡，直接到已校验终点。
    assert!(!session.has_transition());
    assert_eq!(session.camera().position, Vec3::new(2.0, 1.0, 0.0));
    assert_eq!(session.active_camera(), Some("end"));
    let warning = session.camera_warning().expect("受阻切镜应提示");
    assert!(
        warning.contains("路径受阻") && warning.contains("已切镜"),
        "{warning}"
    );
    assert_eq!(session.history().undo_len(), history_before);
    // 再推进时间不会出现插值中间帧。
    let tick = session
        .apply(Command::ViewAdvanceTransition { delta_secs: 0.25 })
        .unwrap();
    assert!(!tick.model_changed && !tick.history_pushed);
    assert_eq!(session.camera().position, Vec3::new(2.0, 1.0, 0.0));
}

#[test]
fn a63_corner_obstacle_blocks_path_even_when_endpoints_are_clear() {
    let mut session = empty_session();
    // 拐角：A 板位于 x=0、z∈[0,1.5]；B 板位于 z=0、x∈[0,1.5]；高度 y∈[0,2]。
    let panel_a = box_asset(
        "panel-a",
        Vec3::new(-0.005, -1.0, 0.0),
        Vec3::new(0.005, 1.0, 1.5),
    );
    let panel_b = box_asset(
        "panel-b",
        Vec3::new(0.0, -1.0, -0.005),
        Vec3::new(1.5, 1.0, 0.005),
    );
    import_and_place(
        &mut session,
        "panel-a",
        "wall-a",
        panel_a,
        Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
    );
    import_and_place(
        &mut session,
        "panel-b",
        "wall-b",
        panel_b,
        Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
    );
    add_camera(
        &mut session,
        preset(
            "start",
            [1.0, 1.0, -1.0],
            [2.0, 1.0, -2.0],
            0.05,
            20.0,
            Some(OutputAspect::Landscape16x9),
            CameraMode::Free,
            0.5,
        ),
    );
    add_camera(
        &mut session,
        preset(
            "end",
            [-1.0, 1.0, 1.0],
            [-2.0, 1.0, 2.0],
            0.05,
            20.0,
            Some(OutputAspect::Landscape16x9),
            CameraMode::Free,
            0.5,
        ),
    );
    switch(&mut session, "start", Some(0.0));
    assert_eq!(session.camera_warning(), None);

    probe(&mut session, "end", Some(0.5));
    let route = session.last_camera_route().unwrap().clone();
    assert_eq!(
        route.status,
        CameraRouteStatus::BlockedCut,
        "{}",
        route.summary()
    );
    let witness = route.witness.as_ref().expect("拐角路径应命中板材");
    assert!(
        witness.instance.as_str() == "wall-a" || witness.instance.as_str() == "wall-b",
        "{}",
        witness.label()
    );
    assert!(
        witness.time > 0.4 && witness.time < 0.65,
        "{}",
        witness.time
    );

    switch(&mut session, "end", Some(0.5));
    assert!(!session.has_transition());
    assert_eq!(session.camera().position, Vec3::new(-1.0, 1.0, 1.0));
    let warning = session.camera_warning().expect("受阻应提示");
    assert!(
        warning.contains("路径受阻") && warning.contains("已切镜"),
        "{warning}"
    );
}

#[test]
fn a63_invalid_endpoint_preserves_last_usable_camera_and_warns() {
    let mut session = empty_session();
    import_and_place(
        &mut session,
        "wall",
        "wall",
        thin_wall(),
        Transform::IDENTITY,
    );
    add_camera(
        &mut session,
        preset(
            "good",
            [-2.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
            0.05,
            20.0,
            Some(OutputAspect::Landscape16x9),
            CameraMode::Orbit,
            0.4,
        ),
    );
    add_camera(
        &mut session,
        preset(
            "bad",
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            0.05,
            20.0,
            Some(OutputAspect::Portrait9x16),
            CameraMode::Fixed,
            0.4,
        ),
    );
    // 重新切到 good，确保起始状态干净可用。
    switch(&mut session, "good", Some(0.0));
    assert_eq!(session.active_camera(), Some("good"));
    assert_eq!(session.observe_mode(), CameraMode::Orbit);
    assert_eq!(session.output_aspect(), Some(OutputAspect::Landscape16x9));
    assert_eq!(session.camera_warning(), None);
    let camera_before = *session.camera();
    let active_before = session.active_camera().map(str::to_string);
    let aspect_before = session.output_aspect();
    let mode_before = session.observe_mode();
    let target_before = session.target_object().map(str::to_string);
    let history_before = session.history().undo_len();

    let effect = probe(&mut session, "bad", Some(0.5));
    assert!(!effect.model_changed && !effect.history_pushed);
    let route = session.last_camera_route().unwrap().clone();
    assert_eq!(
        route.status,
        CameraRouteStatus::InvalidEndpoint,
        "{}",
        route.summary()
    );
    assert_eq!(route.action, CameraRouteAction::Rejected);
    assert!(!route.path_checked);
    let witness = route.witness.as_ref().expect("无效终点应记录占用来源");
    assert_eq!(witness.instance.as_str(), "wall");
    assert_eq!(witness.time, 1.0);
    assert!(
        route.message.contains("保留最后可用机位"),
        "{}",
        route.message
    );
    // 探测本身不写提示、不改相机或关联状态。
    assert_eq!(session.camera_warning(), None);
    assert_eq!(*session.camera(), camera_before);
    assert_eq!(session.active_camera().map(str::to_string), active_before);
    assert_eq!(session.output_aspect(), aspect_before);
    assert_eq!(session.observe_mode(), mode_before);
    assert_eq!(session.target_object().map(str::to_string), target_before);
    assert!(!session.has_transition());
    assert_eq!(session.history().undo_len(), history_before);

    // 真正切换到无效终点：命令不报错但零副作用地保留最后可用机位，并写入提示。
    let effect = switch(&mut session, "bad", Some(0.5));
    assert!(
        !effect.model_changed && !effect.history_pushed,
        "{effect:?}"
    );
    let route = session.last_camera_route().unwrap().clone();
    assert_eq!(route.status, CameraRouteStatus::InvalidEndpoint);
    assert_eq!(route.action, CameraRouteAction::Rejected);
    assert_eq!(
        *session.camera(),
        camera_before,
        "无效终点必须保留最后可用姿态"
    );
    assert_eq!(session.active_camera().map(str::to_string), active_before);
    assert_eq!(session.output_aspect(), aspect_before);
    assert_eq!(session.observe_mode(), mode_before);
    assert_eq!(session.target_object().map(str::to_string), target_before);
    assert!(!session.has_transition());
    assert_eq!(session.history().undo_len(), history_before);
    let warning = session.camera_warning().expect("无效终点应提示");
    assert!(
        warning.contains("无效") && warning.contains("保留最后可用机位"),
        "{warning}"
    );

    // 后续切回有效机位可清除提示并正常直切。
    switch(&mut session, "good", Some(0.0));
    assert_eq!(session.camera_warning(), None);
    assert_eq!(
        session.last_camera_route().unwrap().status,
        CameraRouteStatus::Clear
    );
}

#[test]
fn a63_simultaneous_near_and_fov_change_is_checked_between_samples() {
    let mut session = empty_session();
    let obstacle = box_asset(
        "obstacle",
        Vec3::new(0.15, -0.005, 0.165),
        Vec3::new(0.155, 0.005, 0.17),
    );
    import_and_place(
        &mut session,
        "obstacle",
        "obstacle",
        obstacle,
        Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
    );
    add_camera(
        &mut session,
        preset_with_fov(
            "start",
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            120.0,
            0.02,
            20.0,
            Some(OutputAspect::Landscape16x9),
            0.5,
        ),
    );
    add_camera(
        &mut session,
        preset_with_fov(
            "end",
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            40.0,
            0.26,
            20.0,
            Some(OutputAspect::Landscape16x9),
            0.5,
        ),
    );
    switch(&mut session, "start", Some(0.0));
    assert_eq!(session.camera_warning(), None);

    let effect = probe(&mut session, "end", Some(0.5));
    assert!(!effect.model_changed);
    let route = session.last_camera_route().unwrap().clone();
    assert_eq!(
        route.status,
        CameraRouteStatus::BlockedCut,
        "{}",
        route.summary()
    );
    assert_eq!(route.action, CameraRouteAction::BlockedCut);
    assert_eq!(
        route.certainty(),
        Some(ClearanceKind::Intersection),
        "{}",
        route.summary()
    );
    let witness = route.witness.as_ref().unwrap();
    assert_eq!(witness.instance.as_str(), "obstacle");
    assert!(
        witness.time > 0.5 && witness.time < 0.75,
        "应命中 near/FOV 同时变化的中间区段：{}",
        witness.time
    );
    assert!(witness.point.is_some(), "真实相交应给出实际交点");
    // 探测不改变相机、活动机位或过渡状态。
    assert_eq!(session.active_camera(), Some("start"));
    assert_eq!(session.camera().near, 0.02);
    assert!(!session.has_transition());

    switch(&mut session, "end", Some(0.5));
    let route = session.last_camera_route().unwrap().clone();
    assert_eq!(route.status, CameraRouteStatus::BlockedCut);
    assert_eq!(route.certainty(), Some(ClearanceKind::Intersection));
    assert!(
        !session.has_transition(),
        "受阻路径必须明确切镜而非生成穿模过渡"
    );
    assert_eq!(session.active_camera(), Some("end"));
    assert!((session.camera().near - 0.26).abs() < 1e-6);
    assert!(session.camera_warning().is_some());
}

#[test]
fn a63_aspect_switch_uses_target_aspect_for_route_and_frames() {
    let mut session = empty_session();
    let obstacle = box_asset(
        "obstacle",
        Vec3::new(-0.005, -0.005, 0.028),
        Vec3::new(0.005, 0.005, 0.032),
    );
    import_and_place(
        &mut session,
        "obstacle",
        "obstacle",
        obstacle,
        Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
    );
    add_camera(
        &mut session,
        preset(
            "start",
            [-0.2, 1.0, 0.0],
            [0.8, 1.0, 0.0],
            0.05,
            20.0,
            Some(OutputAspect::Landscape16x9),
            CameraMode::Free,
            0.5,
        ),
    );
    add_camera(
        &mut session,
        preset(
            "portrait-end",
            [0.2, 1.0, 0.0],
            [1.2, 1.0, 0.0],
            0.05,
            20.0,
            Some(OutputAspect::Portrait9x16),
            CameraMode::Free,
            0.5,
        ),
    );
    add_camera(
        &mut session,
        preset(
            "landscape-end",
            [0.2, 1.0, 0.0],
            [1.2, 1.0, 0.0],
            0.05,
            20.0,
            Some(OutputAspect::Landscape16x9),
            CameraMode::Free,
            0.5,
        ),
    );
    switch(&mut session, "start", Some(0.0));
    assert_eq!(session.output_aspect(), Some(OutputAspect::Landscape16x9));

    // 同一路径，切到竖屏目标时按目标 9:16 检查，侧面障碍在横向锥外，应直通。
    probe(&mut session, "portrait-end", Some(0.5));
    let route = session.last_camera_route().unwrap().clone();
    assert_eq!(
        route.status,
        CameraRouteStatus::Clear,
        "{}",
        route.summary()
    );
    assert_eq!(route.certainty(), None);
    switch(&mut session, "portrait-end", Some(0.5));
    assert!(session.has_transition(), "竖屏路径净空应建立过渡");
    assert_eq!(session.output_aspect(), Some(OutputAspect::Portrait9x16));
    assert!((session.camera().aspect - OutputAspect::Portrait9x16.ratio()).abs() < 1e-6);
    session
        .apply(Command::ViewAdvanceTransition { delta_secs: 0.25 })
        .unwrap();
    assert!((session.camera().aspect - OutputAspect::Portrait9x16.ratio()).abs() < 1e-6);
    session
        .apply(Command::ViewAdvanceTransition { delta_secs: 0.25 })
        .unwrap();
    assert!(!session.has_transition());
    assert!((session.camera().position.x - 0.2).abs() < 1e-4);
    assert_eq!(session.camera_warning(), None);

    // 切回横屏起点，再切横屏目标：同一路径在 16:9 下侧向视野更宽，真实撞上障碍。
    switch(&mut session, "start", Some(0.0));
    assert_eq!(session.output_aspect(), Some(OutputAspect::Landscape16x9));
    probe(&mut session, "landscape-end", Some(0.5));
    let route = session.last_camera_route().unwrap().clone();
    assert_eq!(
        route.status,
        CameraRouteStatus::BlockedCut,
        "{}",
        route.summary()
    );
    assert_eq!(
        route.certainty(),
        Some(ClearanceKind::Intersection),
        "{}",
        route.summary()
    );
    assert_eq!(
        route.witness.as_ref().unwrap().instance.as_str(),
        "obstacle"
    );
    assert!(route.witness.as_ref().unwrap().point.is_some());
    switch(&mut session, "landscape-end", Some(0.5));
    assert!(!session.has_transition());
    assert_eq!(session.output_aspect(), Some(OutputAspect::Landscape16x9));
    assert_eq!(session.active_camera(), Some("landscape-end"));
    assert!(session.camera_warning().is_some());
}

#[test]
fn a63_conservative_verdict_safely_cuts_and_never_fabricates_point() {
    let mut session = empty_session();
    let obstacle = box_asset(
        "obstacle",
        Vec3::new(0.049, -0.002, 0.079),
        Vec3::new(0.051, 0.002, 0.081),
    );
    import_and_place(
        &mut session,
        "obstacle",
        "obstacle",
        obstacle,
        Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
    );
    for id in ["start", "end"] {
        add_camera(
            &mut session,
            preset(
                id,
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
                0.1,
                20.0,
                Some(OutputAspect::Landscape16x9),
                CameraMode::Free,
                0.5,
            ),
        );
    }
    switch(&mut session, "start", Some(0.0));
    assert_eq!(session.camera_warning(), None);
    probe(&mut session, "end", Some(0.5));
    let route = session.last_camera_route().unwrap().clone();
    assert_eq!(
        route.status,
        CameraRouteStatus::BlockedCut,
        "{}",
        route.summary()
    );
    assert_eq!(
        route.certainty(),
        Some(ClearanceKind::Conservative),
        "{}",
        route.summary()
    );
    let witness = route.witness.as_ref().unwrap();
    assert!(witness.point.is_none(), "保守判定不得伪造交点：{witness:?}");
    assert!(
        route.message.contains("保守判定") && route.message.contains("安全切镜"),
        "{}",
        route.message
    );
    assert!(
        route.summary().contains("判定=conservative"),
        "{}",
        route.summary()
    );

    switch(&mut session, "end", Some(0.5));
    let route = session.last_camera_route().unwrap().clone();
    assert_eq!(route.action, CameraRouteAction::BlockedCut);
    assert_eq!(route.certainty(), Some(ClearanceKind::Conservative));
    assert!(!session.has_transition());
    assert_eq!(session.active_camera(), Some("end"));
    assert!(session.camera_warning().is_some());
}

#[test]
fn a63_interrupted_switch_checks_from_current_interpolated_pose_and_cuts() {
    let mut session = empty_session();
    let wall = box_asset(
        "wall",
        Vec3::new(-0.005, -1.0, -1.0),
        Vec3::new(0.005, 1.0, 1.0),
    );
    import_and_place(
        &mut session,
        "wall",
        "wall",
        wall,
        Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
    );
    add_camera(
        &mut session,
        preset(
            "cam-a",
            [-2.0, 1.0, 2.0],
            [-1.0, 1.0, 2.0],
            0.05,
            20.0,
            Some(OutputAspect::Landscape16x9),
            CameraMode::Free,
            1.0,
        ),
    );
    add_camera(
        &mut session,
        preset(
            "cam-b",
            [-2.0, 1.0, -2.0],
            [-1.0, 1.0, -2.0],
            0.05,
            20.0,
            Some(OutputAspect::Landscape16x9),
            CameraMode::Free,
            1.0,
        ),
    );
    add_camera(
        &mut session,
        preset(
            "cam-c",
            [2.0, 1.0, 0.4],
            [3.0, 1.0, 0.4],
            0.05,
            20.0,
            Some(OutputAspect::Landscape16x9),
            CameraMode::Free,
            1.0,
        ),
    );
    switch(&mut session, "cam-a", Some(0.0));
    switch(&mut session, "cam-b", Some(1.0));
    assert!(session.has_transition());
    assert_eq!(session.transition_target(), Some("cam-b"));
    session
        .apply(Command::ViewAdvanceTransition { delta_secs: 0.4 })
        .unwrap();
    let mid_camera = *session.camera();
    assert!(
        (mid_camera.position.z - 0.4).abs() < 1e-4,
        "{:?}",
        mid_camera.position
    );
    assert!((session.transition_progress().unwrap() - 0.4).abs() < 1e-5);

    // 若错误地从过渡起点 cam-a 检查到 cam-c，路径会从墙外掠过（净空）；从当前
    // 中间姿态到 cam-c 才真正穿墙，必须按当前姿态检查并安全切镜。
    let index = session.spatial_index().unwrap();
    let config = session.camera_config().unwrap();
    let aspect = OutputAspect::Landscape16x9.ratio();
    let pose_a =
        CameraPose::from_camera(&camera_from_preset(config.get("cam-a").unwrap(), aspect).unwrap());
    let pose_c =
        CameraPose::from_camera(&camera_from_preset(config.get("cam-c").unwrap(), aspect).unwrap());
    assert!(
        check_path(&index, &pose_a, &pose_c, aspect).is_clear(),
        "从旧起点 cam-a 到 cam-c 本应净空，用于证明必须使用当前中间姿态"
    );

    let effect = probe(&mut session, "cam-c", Some(0.5));
    assert!(!effect.model_changed);
    let route = session.last_camera_route().unwrap().clone();
    assert_eq!(
        route.status,
        CameraRouteStatus::BlockedCut,
        "{}",
        route.summary()
    );
    assert_eq!(
        route.certainty(),
        Some(ClearanceKind::Intersection),
        "{}",
        route.summary()
    );
    assert_eq!(route.witness.as_ref().unwrap().instance.as_str(), "wall");
    // 探测不得打断正在进行的过渡。
    assert_eq!(*session.camera(), mid_camera);
    assert!(session.has_transition());
    assert_eq!(session.transition_target(), Some("cam-b"));
    assert_eq!(session.camera_warning(), None);

    switch(&mut session, "cam-c", Some(0.5));
    let route = session.last_camera_route().unwrap().clone();
    assert_eq!(route.action, CameraRouteAction::BlockedCut);
    assert!(!session.has_transition(), "中断改切后不得保留旧过渡");
    assert_eq!(session.active_camera(), Some("cam-c"));
    assert!((session.camera().position - Vec3::new(2.0, 1.0, 0.4)).length() < 1e-4);
    let warning = session.camera_warning().expect("中断改切应提示");
    assert!(
        warning.contains("路径受阻") && warning.contains("已切镜"),
        "{warning}"
    );
    session
        .apply(Command::ViewAdvanceTransition { delta_secs: 0.25 })
        .unwrap();
    assert!((session.camera().position - Vec3::new(2.0, 1.0, 0.4)).length() < 1e-4);
}

#[test]
fn a63_script_verbs_parse_and_classify_route_states() {
    let lines = parse_script(
        "snap cup\nassert-snap-supported true\nassert-snap-surface table\nassert-snap-gap 0.0 0.001\ncamera-path end 0.5\nassert-camera-route blocked-cut\nassert-camera-route-witness wall\nassert-camera-route-kind conservative\n",
    )
    .expect("P6 脚本指令应可解析");
    assert_eq!(lines.len(), 8);
    assert!(parse_script("assert-camera-route nonsense").is_err());
    assert!(parse_script("assert-camera-route-kind nonsense").is_err());
    assert!(parse_script("assert-snap-gap 0.0").is_err());
}
