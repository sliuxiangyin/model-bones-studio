use super::*;

/// 合成点云的 x：左弧/左侧点 +0.5、右弧/右侧点 −0.5、中线点 0。
///
/// 早期版本只给少数几个索引赋 ±0.5，眉弓弧上大部分点都是 0，`Lift` 引用
/// 另一侧地标（68/69 引 brow_outer）这类错误测不出来，所以改成按侧整体赋值。
fn synthetic_x(i: u16) -> f32 {
    const MID: [u16; 9] = [152, 199, 175, 17, 0, 2, 4, 168, 10];
    // 表里用到的镜像对 / 虹膜点（按实测 x 符号：左 = +X）。
    const EXTRA_L: [u16; 8] = [291, 270, 280, 278, 362, 263, 425, 474];
    const EXTRA_R: [u16; 8] = [61, 40, 50, 48, 133, 33, 205, 469];
    if MID.contains(&i) {
        return 0.0;
    }
    let left = [
        UPPER_LID_L.as_slice(),
        LOWER_LID_L.as_slice(),
        BROW_L.as_slice(),
        BROW_LOWER_L.as_slice(),
        JAW_L.as_slice(),
        EXTRA_L.as_slice(),
    ]
    .concat();
    let right = [
        UPPER_LID_R.as_slice(),
        LOWER_LID_R.as_slice(),
        BROW_R.as_slice(),
        BROW_LOWER_R.as_slice(),
        JAW_R.as_slice(),
        EXTRA_R.as_slice(),
    ]
    .concat();
    if left.contains(&i) {
        0.5
    } else if right.contains(&i) {
        -0.5
    } else {
        0.0
    }
}

/// 用一份合成的 478 点验证：每个地标都能求出位置、左右不串、镜像对按 x 正负分边。
#[test]
fn every_landmark_resolves_on_synthetic_cloud() {
    let mut mp = vec![None; MP_POINT_COUNT];
    for (i, slot) in mp.iter_mut().enumerate() {
        let x = synthetic_x(i as u16);
        let z = match i {
            152 => 0.0,
            10 | 151 => 1.5,
            4 => 0.72,
            168 => 1.1,
            0 => 0.47,
            17 => 0.34,
            175 => 0.2,
            199 => 0.095,
            2 => 0.63,
            _ => 1.0,
        };
        *slot = Some(Vec3::new(x, 0.0, z + i as f32 * 1e-4));
    }
    let set = map(&mp);
    assert!(!set.sides_flipped);
    let missing: Vec<String> = set
        .landmarks
        .iter()
        .filter(|lm| lm.position.is_none())
        .map(|lm| format!("{}:{}:{}", lm.index, lm.name, lm.source))
        .collect();
    assert!(missing.is_empty(), "unresolved landmarks: {missing:?}");
    for lm in &set.landmarks {
        let p = lm.position.unwrap();
        match lm.side {
            Side::Left => assert!(
                p.x > 0.0,
                "{} ({} {}) should be on +X, got {:+.4}",
                lm.index,
                lm.name,
                lm.source,
                p.x
            ),
            Side::Right => assert!(
                p.x < 0.0,
                "{} ({} {}) should be on -X, got {:+.4}",
                lm.index,
                lm.name,
                lm.source,
                p.x
            ),
            Side::Mid => assert!(
                p.x.abs() < 1e-3,
                "{} ({} {}) should be on the midline",
                lm.index,
                lm.name,
                lm.source
            ),
        }
    }
    // 下巴底 → 额头顶必须单调向上；下颌枢轴在下巴底之下。
    let z = |i: u8| set.landmarks[i as usize].position.unwrap().z;
    assert!(z(1) < z(0));
    assert!(
        z(0) < z(2) && z(2) < z(3) && z(3) < z(6) && z(6) < z(9) && z(9) < z(14) && z(14) < z(21)
    );
    assert!(z(65) > z(36));
}

/// 镜像输入必须触发整体对调，且对调后左右仍然正确。
#[test]
fn flipped_input_swaps_sides() {
    let mut mp = vec![None; MP_POINT_COUNT];
    for (i, slot) in mp.iter_mut().enumerate() {
        *slot = Some(Vec3::new(-synthetic_x(i as u16), 0.0, i as f32 * 1e-3));
    }
    let set = map(&mp);
    assert!(set.sides_flipped);
    for lm in &set.landmarks {
        let p = lm.position.unwrap();
        match lm.side {
            // 输入镜像后，FaceIt 左侧点应取到落在 +X 的那组 MediaPipe 点。
            Side::Left => assert!(p.x > 0.0, "{} ({}) x={:+.4}", lm.index, lm.source, p.x),
            Side::Right => assert!(p.x < 0.0, "{} ({}) x={:+.4}", lm.index, lm.source, p.x),
            Side::Mid => {}
        }
    }
}

/// 镜像对必须覆盖全部 62 个侧点（31 对），且每对的两端侧别正确。
///
/// 回归用：早期按「右索引 > 左索引」配对，漏掉了 `7/8`、`22/23` 这类右在左前的对。
#[test]
fn mirror_pairs_cover_every_lateral_landmark() {
    let pairs = mirror_pairs();
    assert_eq!(pairs.len(), 31, "pairs: {pairs:?}");
    let mut covered = std::collections::HashSet::new();
    for (left, right) in &pairs {
        assert_eq!(TABLE[*left].side, Side::Left, "{left} 应为左侧");
        assert_eq!(TABLE[*right].side, Side::Right, "{right} 应为右侧");
        assert_eq!(TABLE[*left].name, TABLE[*right].name);
        assert!(covered.insert(*left) && covered.insert(*right), "重复覆盖");
    }
    let lateral = TABLE.iter().filter(|spec| spec.side != Side::Mid).count();
    assert_eq!(covered.len(), lateral, "侧点 {lateral} 个，应全部配对");
}

/// S3 摆骨前置回归：TABLE 的 `side` 必须与 FaceIt 原始地标顶点的 x 符号一致。
///
/// 依据 `assets/faceit/faceit_landmarks_dump.json`（直读 `FaceitLandmarks.blend`
/// 导出的 `facial_landmarks_asymmetric` 72 顶点）。曾有 9 对（22/23、43/44、
/// 51/52、53/54、55/56、61/62、66/67、68/69、70/71）写反，导致眉/额/上睑/上颊
/// 左右对调，见 `蓝图/P2-形态键方案.md` §5.1.1。
#[test]
fn table_sides_match_faceit_vertex_x() {
    #[derive(Deserialize)]
    struct DumpMesh {
        object: String,
        verts: Vec<[f32; 3]>,
    }
    #[derive(Deserialize)]
    struct Dump {
        meshes: Vec<DumpMesh>,
    }

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../assets/faceit/faceit_landmarks_dump.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("missing {}: {e}", path.display()));
    let dump: Dump = serde_json::from_str(&text).expect("valid landmarks dump");
    let mesh = dump
        .meshes
        .iter()
        .find(|m| m.object == "facial_landmarks_asymmetric")
        .expect("asymmetric landmark mesh");
    assert_eq!(
        mesh.verts.len(),
        LANDMARK_COUNT,
        "FaceIt 资产应为 72 个顶点"
    );

    let mut wrong = Vec::new();
    for spec in TABLE.iter() {
        let x = mesh.verts[spec.index as usize][0];
        let ok = match spec.side {
            Side::Mid => x.abs() < 1e-4,
            Side::Left => x > 0.0,
            Side::Right => x < 0.0,
        };
        if !ok {
            wrong.push(format!(
                "{} {} side={:?} faceit_x={x:+.4}",
                spec.index, spec.name, spec.side
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "TABLE 侧别与 FaceIt 顶点不一致：\n{}",
        wrong.join("\n")
    );
}

/// 唇角收口：汇合点必须贴到嘴角附近，不能留在脸颊高处。
///
/// 回归用：收口前汇合点按「嘴角 → 脸颊轮廓点」混出来，落在脸颊上
///（比嘴角外 0.11、高 0.13），上下唇链在汇合点处方向相反，唇线在角点
/// 折成 13° 的尖角；收口后应沿下唇缘方向贴到嘴角，轮廓回到模型自己的唇形。
#[test]
fn lip_corner_convergence_pulls_the_convergence_to_the_corner() {
    let mut results: Vec<Option<Vec3>> = vec![None; LANDMARK_COUNT];
    let mut sources: Vec<String> = vec![String::new(); LANDMARK_COUNT];
    // 下唇中心在原点；左侧嘴角 (0.09, 0, 0.05)；汇合点原本落在脸颊高处。
    results[6] = Some(Vec3::new(0.0, 0.0, 0.0));
    results[8] = Some(Vec3::new(0.09, 0.0, 0.05));
    results[12] = Some(Vec3::new(0.20, 0.02, 0.18));
    apply_lip_corner_convergence(&mut results, &mut sources, 0.0);
    let moved = results[12].expect("汇合点");
    let corner = results[8].expect("嘴角");
    let lower = results[6].expect("下唇中心");
    // 收口后离嘴角 0.08×嘴宽 = 0.08×0.09 ≈ 0.0072。
    let offset = (moved - corner).length();
    assert!(offset < 0.01, "收口后离嘴角 {offset:.4}，应贴着嘴角");
    // 方向沿下唇缘（从下唇中心指向嘴角）向外。
    assert!(
        (moved - corner).dot(corner - lower) > 0.0,
        "收口方向必须沿下唇缘向外"
    );
}

/// 下巴三点不能塌成同一点，否则摆骨后 DEF-jaw / DEF-chin 变零长骨
/// （S4 烘焙的重锚定依赖骨方向，见 蓝图/P2-形态键方案.md §4.7）。
/// 刻意让 mp:152 与 mp:175 重合（模拟两者吸附到同一壳缘像素），
/// 断言 landmark 2 由 mp:17 外推、landmark 1 由 Lift 外推，三点仍分开。
#[test]
fn chin_triplet_never_collapses_when_mp152_equals_mp175() {
    let mut mp = vec![None; MP_POINT_COUNT];
    let chin = Vec3::new(0.0, 0.0, 5.55);
    mp[152] = Some(chin);
    mp[175] = Some(chin); // 故意与 152 重合
    mp[17] = Some(Vec3::new(0.0, 0.0, 5.63)); // 下唇中心，明显高于下巴

    let set = map(&mp);
    let p = |i: usize| set.landmarks[i].position.expect("下巴点应有位置");
    let (p0, p1, p2) = (p(0), p(1), p(2));

    // 修复后 chin_center 走 mp:152→mp:17 外推，不再等于塌陷的 mp:175。
    assert!(
        p2.z > p0.z + 0.01,
        "chin_center 应高于 chin_bottom：{} vs {}",
        p2.z,
        p0.z
    );
    // jaw_pivot = lift(chin_center, chin_bottom, 1.85)，越过后者继续向下。
    assert!(
        p1.z < p0.z - 0.01,
        "jaw_pivot 应低于 chin_bottom：{} vs {}",
        p1.z,
        p0.z
    );
    let jaw_len = p0.distance(p1);
    let chin_len = p0.distance(p2);
    assert!(jaw_len > 0.01, "DEF-jaw 骨长不能退化：{jaw_len}");
    assert!(chin_len > 0.01, "DEF-chin 骨长不能退化：{chin_len}");
    // 范式和注释里记的比例：chin_center 在 152→17 的 28.18% 处。
    let expected = chin.z + (5.63 - chin.z) * 0.2818;
    assert!(
        (p2.z - expected).abs() < 1e-4,
        "chin_center 未按遮罩比例外推：{} vs {}",
        p2.z,
        expected
    );
}

#[test]
fn redetection_keeps_final_points_and_refreshes_candidates() {
    let mut previous = map(&vec![None; MP_POINT_COUNT]);
    let mut detected = map(&vec![None; MP_POINT_COUNT]);
    for i in [6, 7, 8] {
        previous.landmarks[i].position = Some(Vec3::X);
        previous.landmarks[i].auto_position = Some(Vec3::Y);
        detected.landmarks[i].position = Some(Vec3::Z);
        detected.landmarks[i].auto_position = Some(Vec3::Z);
    }
    previous.landmarks[7].edited = true;
    previous.landmarks[8].confirmed = true;
    previous.landmarks.reverse();
    detected.preserve_adjustments(&previous);
    assert_eq!(detected.landmarks[6].position, Some(Vec3::Z));
    for i in [7, 8] {
        assert_eq!(detected.landmarks[i].position, Some(Vec3::X));
        assert_eq!(detected.landmarks[i].auto_position, Some(Vec3::Z));
    }
    assert!(detected.landmarks[7].edited && detected.landmarks[8].confirmed);
}

#[test]
fn sidecar_roundtrip_preserves_auto_position_and_edited() {
    let mut mp = vec![None; MP_POINT_COUNT];
    for (i, slot) in mp.iter_mut().enumerate() {
        *slot = Some(Vec3::new(synthetic_x(i as u16), 0.0, i as f32 * 1e-3));
    }
    let mut set = map(&mp);
    let auto = set.landmarks[0].position.unwrap();
    let moved = auto + Vec3::new(0.02, -0.01, 0.03);
    set.landmarks[0].position = Some(moved);
    set.landmarks[0].auto_position = Some(auto);
    set.landmarks[0].edited = true;
    set.landmarks[0].confirmed = true;
    let projected = Vec3::new(0.034, -0.012, 0.9);
    set.landmarks[12].position = Some(projected);

    let dir = std::env::temp_dir().join(format!("model-core-faceit-annot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let glb = dir.join("sample.glb");
    std::fs::write(&glb, b"fixture").unwrap();
    let path = save(&glb, &set).expect("save sidecar");
    let loaded = load_document(&glb)
        .expect("load document")
        .expect("document");
    let lm = loaded.landmarks.iter().find(|lm| lm.index == 0).unwrap();
    assert!(lm.edited && lm.confirmed);
    assert_eq!(loaded.landmarks[12].position, Some(projected));
    assert!((lm.position.unwrap() - moved).length() < 1e-5);
    assert!((lm.auto_position.unwrap() - auto).length() < 1e-5);

    // Legacy sidecar without auto_position/edited: auto falls back to position.
    let text = std::fs::read_to_string(&path).unwrap();
    let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
    json.as_object_mut().unwrap().remove("final_positions");
    for landmark in json["landmarks"].as_array_mut().unwrap() {
        let object = landmark.as_object_mut().unwrap();
        object.remove("auto_position");
        object.remove("edited");
        object.remove("confirmed");
    }
    std::fs::write(&path, serde_json::to_string(&json).unwrap()).unwrap();
    let legacy = load_document(&glb).unwrap().unwrap();
    let legacy_lm = legacy.landmarks.iter().find(|lm| lm.index == 0).unwrap();
    assert!(!legacy_lm.edited && !legacy_lm.confirmed);
    assert_ne!(legacy.landmarks[12].position, Some(projected));
    assert!((legacy_lm.position.unwrap() - moved).length() < 1e-5);
    assert!((legacy_lm.auto_position.unwrap() - moved).length() < 1e-5);
    let _ = std::fs::remove_dir_all(&dir);
}
