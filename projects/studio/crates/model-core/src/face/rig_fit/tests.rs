use super::*;

/// 相似变换必须能从带噪声的数据里还原出已知的 s·R·t。
#[test]
fn similarity_fit_recovers_known_transform() {
    let rotation = Quat::from_rotation_y(0.35) * Quat::from_rotation_x(-0.2);
    let scale = 6.75_f32;
    let translation = Vec3::new(0.01, -0.32, 5.91);
    let sources = [
        Vec3::new(0.0, 0.11, 0.04),
        Vec3::new(0.05, -0.01, 0.22),
        Vec3::new(-0.07, 0.02, 0.15),
        Vec3::new(0.09, 0.08, 0.07),
        Vec3::new(-0.02, -0.05, 0.26),
        Vec3::new(0.03, 0.0, 0.1),
    ];
    let pairs: Vec<(Vec3, Vec3)> = sources
        .iter()
        .map(|src| (*src, rotation * *src * scale + translation))
        .collect();
    let (fit_scale, fit_rotation, fit_translation, rms) = fit_similarity_3d(&pairs).unwrap();
    assert!((fit_scale - scale).abs() < 1e-4, "scale {fit_scale}");
    assert!(rms < 1e-5, "rms {rms}");
    assert!(
        (fit_rotation.dot(rotation)).abs() > 0.99999,
        "rotation mismatch"
    );
    assert!(fit_translation.distance(translation) < 1e-4);
}

/// 反射（左右镜像）不是合法解：拟合必须给出纯旋转。
#[test]
fn similarity_fit_never_reflects() {
    let sources = [
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(1.0, 1.0, 1.0),
    ];
    // 目标 = 镜像（x 取反），纯旋转拟合无法精确命中，但 det 必须是 +1。
    let pairs: Vec<(Vec3, Vec3)> = sources
        .iter()
        .map(|s| (*s, Vec3::new(-s.x, s.y, s.z)))
        .collect();
    let (_, rotation, _, _) = fit_similarity_3d(&pairs).unwrap();
    let det = glam::Mat3::from_quat(rotation).determinant();
    assert!((det - 1.0).abs() < 1e-4, "det {det}");
}

/// 用「参考遮罩布局 + 凸面深度」造一张像人脸的输入，摆骨后每根 DEF 骨的 head
/// 必须精确落在它最终的落点上，且 90 根变形骨一根不少。
///
/// 深度用中心最靠前的抛物面模拟人脸（地标深度集中在正面），这样才不会被可用性
/// 闸门当成离群点拒掉；也正因为如此，这里**不**断言拟合比例——参考遮罩与参考
/// 骨网本身比例就不一致（见模块文档）。
#[test]
fn placement_pins_every_deform_bone_head() {
    let assets = FaceItAssets::load().unwrap();
    let mirror_pairs = crate::face::faceit::mirror_pairs();
    let rotation = Quat::from_rotation_z(0.05);
    let scale = 0.45_f32;
    let translation = Vec3::new(0.006, -0.31, 5.93);
    let transform = |point: Vec3| rotation * point * scale + translation;

    // 遮罩是平面（y=0）的正面轮廓；按到中心的归一化半径给一个凸面深度。
    let center_z = assets
        .reference_landmarks()
        .iter()
        .map(|p| p.z)
        .sum::<f32>()
        / assets.reference_landmarks().len() as f32;
    let landmarks: Vec<Option<Vec3>> = assets
        .reference_landmarks()
        .iter()
        .map(|point| {
            let radius = ((point.x / 0.72).powi(2) + ((point.z - center_z) / 0.8).powi(2)).sqrt();
            let depth = -0.5 * (1.0 - radius * radius).max(0.0);
            Some(transform(Vec3::new(point.x, depth, point.z)))
        })
        .collect();

    let locators = LocatorInputs {
        automatic_centers: [None; 4],
        jaw_pivot: None,
        upper_locator: None,
        lower_locator: None,
        eye_pivot_l: Some(transform(Vec3::new(0.04, -0.21, 0.15))),
        eye_pivot_r: Some(transform(Vec3::new(-0.04, -0.21, 0.15))),
        upper_teeth: Some(vec![
            transform(Vec3::new(0.02, -0.05, 0.08)),
            transform(Vec3::new(-0.02, -0.03, 0.09)),
        ]),
        lower_teeth: Some(vec![
            transform(Vec3::new(0.02, -0.06, 0.05)),
            transform(Vec3::new(-0.02, -0.04, 0.06)),
        ]),
        tongue: Some(vec![
            transform(Vec3::new(0.0, -0.09, 0.05)),
            transform(Vec3::new(0.01, -0.02, 0.04)),
        ]),
    };

    let rig = place_with(&assets, &landmarks, &locators, &mirror_pairs).unwrap();
    assert!(rig.similarity.pairs >= 70, "pairs {}", rig.similarity.pairs);
    assert!(rig.warnings.is_empty(), "warnings: {:?}", rig.warnings);
    assert_eq!(rig.deform_bones().len(), 90, "变形骨应全部保留");

    // 每根 DEF 骨的 head 必须等于它最后一条 head/all 条目的地标（或定位器）目标。
    let mut last_target: HashMap<&str, Option<Vec3>> = HashMap::new();
    for entry in &assets.entries {
        let target = match entry.index {
            0..=99 => landmarks[entry.index as usize],
            101 => locators.eye_pivot_l,
            111 => locators.eye_pivot_r,
            102 | 109 => None, // 依赖 jaw.L/R 的当前 head，单独校验
            103 | 104 | 105 => None,
            106 => locators
                .upper_teeth
                .as_ref()
                .map(|verts| teeth_target(verts)),
            107 => locators
                .lower_teeth
                .as_ref()
                .map(|verts| teeth_target(verts)),
            _ => continue,
        };
        for name in entry.head.iter().chain(entry.all.iter()) {
            last_target.insert(name.as_str(), target);
        }
    }
    let mut offenders = Vec::new();
    for bone in rig.deform_bones() {
        let Some(target) = last_target.get(bone.name.as_str()) else {
            continue;
        };
        let Some(target) = target else { continue };
        let head = Vec3::from_array(bone.head);
        if head.distance(*target) > 1e-5 {
            offenders.push(format!(
                "{} head {:?} != target {:?}",
                bone.name, head, target
            ));
        }
    }
    assert!(
        offenders.is_empty(),
        "head 未钉在目标上：\n{}",
        offenders.join("\n")
    );

    // Only 102 follows Jaw Pivot. 109 stays at the midpoint.
    let mut manual = locators;
    let jaw = Vec3::from(rig.bone("jaw_master").unwrap().head) - Vec3::Z * 0.01;
    manual.jaw_pivot = Some(jaw);
    manual.upper_locator = Some(jaw + Vec3::Y * 0.03);
    manual.lower_locator = Some(jaw + Vec3::Y * 0.04);
    let placed = place_with(&assets, &landmarks, &manual, &mirror_pairs).unwrap();
    for (name, target) in [
        ("jaw_master", manual.jaw_pivot),
        ("DEF-teeth.T", manual.upper_locator),
        ("DEF-teeth.B", manual.lower_locator),
    ] {
        assert!(Vec3::from(placed.bone(name).unwrap().head).distance(target.unwrap()) < 1e-6);
    }
    for name in ["DEF-face", "MCH-eyes_parent", "DEF-jaw", "jaw.L", "jaw.R"] {
        assert_eq!(
            placed.bone(name).unwrap().head,
            rig.bone(name).unwrap().head
        );
    }

    // 唯一一对相连骨必须满足 子.head == 父.tail。
    let parent = rig.bone("DEF_forhead_01.L").unwrap();
    let child = rig.bone("DEF_forhead_02.L").unwrap();
    assert!(
        Vec3::from_array(parent.tail).distance(Vec3::from_array(child.head)) < 1e-5,
        "相连骨脱开"
    );
}

/// 可用性闸门：深度穿到后脑的点必须被拒，且不影响其余点。
#[test]
fn usability_gate_rejects_depth_outliers() {
    let mut landmarks: Vec<Option<Vec3>> = (0..LANDMARK_COUNT)
        .map(|index| {
            Some(Vec3::new(
                index as f32 * 0.01,
                -0.34 + (index % 5) as f32 * 0.01,
                5.9,
            ))
        })
        .collect();
    landmarks[41] = Some(Vec3::new(0.3, 0.11, 5.9)); // 穿到后脑
    landmarks[42] = Some(Vec3::new(-0.3, 0.13, 5.9));
    landmarks[7] = None; // 本来就缺
    let (filtered, rejected) = usable_landmarks(&landmarks);
    let rejected_indices: Vec<usize> = rejected.iter().map(|(index, _)| *index).collect();
    assert_eq!(rejected_indices, vec![41, 42], "rejected: {rejected:?}");
    assert!(filtered[41].is_none() && filtered[42].is_none());
    assert!(filtered[7].is_none());
    assert!(filtered[0].is_some());
}

/// 缺牙齿/舌头时必须标记 removed，且不牵连其他骨。
#[test]
fn missing_teeth_and_tongue_mark_bones_removed() {
    let assets = FaceItAssets::load().unwrap();
    let mirror_pairs = crate::face::faceit::mirror_pairs();
    let landmarks: Vec<Option<Vec3>> = assets
        .reference_landmarks()
        .iter()
        .map(|point| {
            Some(Vec3::new(
                point.x * 7.0,
                point.y * 7.0 - 0.3,
                point.z * 7.0 + 5.9,
            ))
        })
        .collect();
    let rig = place_with(
        &assets,
        &landmarks,
        &LocatorInputs::default(),
        &mirror_pairs,
    )
    .unwrap();
    let removed: Vec<&str> = rig
        .bones
        .iter()
        .filter(|bone| bone.removed)
        .map(|bone| bone.name.as_str())
        .collect();
    assert!(
        removed.contains(&"DEF-teeth.T"),
        "上牙骨应被标记 removed：{removed:?}"
    );
    assert!(
        removed.contains(&"DEF-teeth.B"),
        "下牙骨应被标记 removed：{removed:?}"
    );
    assert!(
        removed.contains(&"DEF-tongue"),
        "舌骨应被标记 removed：{removed:?}"
    );
    assert!(!rig.warnings.is_empty());
    // 眼球枢轴缺失只警告，不删骨。
    assert!(!removed.contains(&"DEF_eye.L"));
}
