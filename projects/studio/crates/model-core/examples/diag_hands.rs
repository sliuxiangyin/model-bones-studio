//! Temporary read-only diagnostic (will be emptied after use).
//! Compares nren-12_preview vs role-1_export: skeleton parents, finger joint
//! propagation, and which bones dominate finger-region vertices.
use glam::Vec3;
use model_core::pose::{PoseState, RigBind, compute_joint_matrices};

fn dump(label: &str, path: &str) {
    eprintln!("===== {label} =====");
    let loaded = match model_core::loader::load_glb(std::path::Path::new(path)) {
        Ok(l) => l,
        Err(e) => { eprintln!("load error: {e:#}"); return; }
    };
    let bind = RigBind::build(&loaded.skeleton);
    eprintln!("bones={} verts={} palette={}", bind.bone_count(), loaded.vertices.len(), loaded.weights.palette.len());
    let idx = |n: &str| bind.bone_index(n);
    for name in ["hand_l", "hand_r", "thumb_01_l", "index_01_l", "index_03_l", "middle_03_l", "ring_03_l", "pinky_03_l"] {
        match idx(name) {
            Some(i) => eprintln!("  {name:12} idx={i:2} parent={:?}", bind.parent_index[i].map(|p| bind.names[p].as_str())),
            None => eprintln!("  {name:12} MISSING"),
        }
    }
    // Rotate hand_l via Edit-mode gizmo path (add_axis_delta) and measure.
    let Some(hand) = idx("hand_l") else { eprintln!("no hand_l"); return; };
    let rest = PoseState::rest(bind.bone_count());
    let mut posed = rest.clone();
    posed.add_axis_delta(hand, 0, 60.0);
    let jr = compute_joint_matrices(&bind, &rest);
    let jp = compute_joint_matrices(&bind, &posed);
    for name in ["hand_l", "thumb_01_l", "index_03_l", "pinky_03_l"] {
        let Some(i) = idx(name) else { continue };
        let a = jr[i].transform_point3(bind.bone_head(i));
        let b = jp[i].transform_point3(bind.bone_head(i));
        eprintln!("  pose {name:12} head Δ={:.4}", (a - b).length());
    }
    // Which bones dominate vertices near the fingertips (bind space)?
    let tips: Vec<(String, Vec3)> = ["index_4_l", "middle_4_l", "ring_4_l", "pinky_4_l"]
        .iter()
        .filter_map(|n| loaded.landmarks.iter().find(|l| l.id == *n).map(|l| (n.to_string(), l.position)))
        .collect();
    eprintln!("  fingertip landmarks: {}", tips.len());
    for (name, tip) in &tips {
        let mut best: Vec<(usize, f32, usize)> = loaded
            .body_mesh
            .positions
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p.distance(*tip), i))
            .collect();
        best.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
        let closest: Vec<(usize, f32)> = best.iter().take(3).map(|(i, d, _)| (*i, *d)).collect();
        for (vi, d) in closest {
            let slot = &loaded.weights.per_vertex[vi];
            let names: Vec<String> = slot
                .iter()
                .filter(|s| s.weight > 0.01)
                .map(|s| format!("{}={:.2}", loaded.weights.palette.get(s.bone as usize).cloned().unwrap_or_default(), s.weight))
                .collect();
            eprintln!("  tip {name} v{vi} d={d:.3} -> {}", names.join(" "));
        }
    }
    // Count vertices whose dominant bone is any finger bone.

    // --- Is the finger geometry inside the body mesh at all? ---
    eprintln!("  body_mesh verts={} | total mesh verts={}", loaded.body_mesh.positions.len(), loaded.vertices.len());
    for (name, tip) in &tips {
        let near_body: Vec<f32> = {
            let mut d: Vec<f32> = loaded.body_mesh.positions.iter().map(|p| p.distance(*tip)).collect();
            d.sort_by(|a, b| a.partial_cmp(b).unwrap());
            d.truncate(3); d
        };
        eprintln!("  {name} closest BODY-MESH distance = {:?}", near_body.iter().map(|d| format!("{d:.4}")).collect::<Vec<_>>());
    }
    // body mesh spatial extent near the left hand
    let wrist = idx("hand_l").map(|i| bind.bone_head(i)).unwrap_or(Vec3::ZERO);
    let in_hand = loaded.body_mesh.positions.iter().filter(|p| p.distance(wrist) < 0.12 * loaded.skeleton.character_height).count();
    eprintln!("  body verts within 12%H of wrist_l: {in_hand}");


    // --- Fresh solver output (bypass cache + hand/face rules) ---
    use model_core::skinning::{NearestSegmentSolver, WeightSolver};
    let solver = NearestSegmentSolver::default();
    match solver.solve(&loaded.body_mesh, &loaded.skeleton) {
        Ok(raw) => {
            for (name, tip) in &tips {
                let mut d: Vec<(usize, f32)> = loaded.body_mesh.positions.iter().enumerate().map(|(i, p)| (i, p.distance(*tip))).collect();
                d.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
                for (vi, dist) in d.iter().take(1) {
                    let slot = &raw.per_vertex[*vi];
                    let names: Vec<String> = slot.iter().filter(|s| s.weight > 0.01)
                        .map(|s| format!("{}={:.2}", raw.palette.get(s.bone as usize).cloned().unwrap_or_default(), s.weight)).collect();
                    eprintln!("  RAW {name} v{vi} d={dist:.4} -> {}", names.join(" "));
                }
            }
        }
        Err(e) => eprintln!("  raw solve error {e}"),
    }


    // --- Segment geometry: where are the finger bones actually built? ---
    for name in ["pinky_01_l", "pinky_02_l", "pinky_03_l", "pelvis", "hand_l"] {
        let Some(i) = idx(name) else { continue };
        eprintln!("  seg {name:12} head={:?} tail={:?} len={:.4}", bind.bone_head(i), bind.bone_tail(i), (bind.bone_tail(i)-bind.bone_head(i)).length());
    }


    // --- deform flags + palette membership ---
    eprintln!("  palette has pinky_03_l? {} | deform in skeleton? {}", loaded.weights.palette.iter().any(|n| n=="pinky_03_l"), format!("{:?}", loaded.skeleton.bone("pinky_03_l").map(|b| b.deform)));
    eprintln!("  palette has pelvis? {} | raw palette len (solver output) computed above", loaded.weights.palette.iter().any(|n| n=="pelvis"));
    let deform_count = loaded.skeleton.bones.iter().filter(|b| b.deform).count();
    eprintln!("  skeleton deform bones={deform_count} (bone count={})", loaded.skeleton.bones.len());
    let non_deform_fingers: Vec<&str> = loaded.skeleton.bones.iter().filter(|b| !b.deform && b.name.starts_with(["thumb","index","middle","ring","pinky"][0])).map(|b| b.name.as_str()).collect();
    eprintln!("  non-deform fingers sample: {:?}", non_deform_fingers);
    let all_non_deform: Vec<&str> = loaded.skeleton.bones.iter().filter(|b| !b.deform).map(|b| b.name.as_str()).collect();
    eprintln!("  ALL non-deform bones: {:?}", all_non_deform);


    // --- Manual distance check on the pinky fingertip vertex ---
    if let Some((_, tip)) = tips.iter().find(|(n, _)| n == "pinky_4_l") {
        let mut d: Vec<(usize, f32)> = loaded.body_mesh.positions.iter().enumerate().map(|(i, p)| (i, p.distance(*tip))).collect();
        d.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
        let (vi, _) = d[0];
        let p = loaded.body_mesh.positions[vi];
        eprintln!("  vertex {vi} pos={p:?}");
        for (name, head, tail) in loaded.skeleton.bones.iter().filter(|b| b.deform).map(|b| (b.name.as_str(), b.head, b.tail)) {
            if !["pinky_01_l", "pinky_02_l", "pinky_03_l", "pelvis", "hand_l", "root", "ring_03_l"].contains(&name) { continue; }
            let ab = tail - head;
            let t = if ab.length_squared() <= 1e-12 { 0.0 } else { ((p - head).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) };
            let closest = head + ab * t;
            let dist = (p - closest).length();
            eprintln!("    dist to {name:12} = {dist:.5}  (t={t:.2})");
        }
        // Is the vertex part of the solver mesh positions actually the same as body_mesh?
        eprintln!("    positions finite? {} len={}", p.is_finite(), loaded.body_mesh.positions.len());
    }


    // --- Custom strategy: same solver + same local rules, NO cache ---
    let solver2 = model_core::skinning::NearestSegmentSolver::default();
    match model_core::loader::load_glb_with_solver(std::path::Path::new(path), &solver2) {
        Ok(fresh) => {
            for (name, tip) in &tips {
                let mut d: Vec<(usize, f32)> = fresh.body_mesh.positions.iter().enumerate().map(|(i, p)| (i, p.distance(*tip))).collect();
                d.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
                let (vi, _) = d[0];
                let slot = &fresh.weights.per_vertex[vi];
                let names: Vec<String> = slot.iter().filter(|s| s.weight > 0.01)
                    .map(|s| format!("{}={:.2}", fresh.weights.palette.get(s.bone as usize).cloned().unwrap_or_default(), s.weight)).collect();
                eprintln!("  FRESH {name} v{vi} -> {}", names.join(" "));
            }
        }
        Err(e) => eprintln!("  fresh error {e:#}"),
    }

    let mut finger_dom = 0usize;
    let mut hand_dom = 0usize;
    for slot in &loaded.weights.per_vertex {
        let Some(name) = loaded.weights.palette.get(slot[0].bone as usize) else { continue };
        if name.starts_with("hand_") { hand_dom += 1; }
        if ["thumb", "index", "middle", "ring", "pinky"].iter().any(|p| name.starts_with(p)) { finger_dom += 1; }
    }
    eprintln!("  dominant: finger bones={finger_dom}, hand bones={hand_dom}");
}

fn main() {
    let paths = std::env::args().skip(1);
    if paths.len() == 0 {
        eprintln!("用法：diag_hands <模型.glb> [更多模型.glb ...]");
        std::process::exit(2);
    }
    for path in paths {
        let label = std::path::Path::new(&path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&path);
        dump(label, &path);
    }
}
