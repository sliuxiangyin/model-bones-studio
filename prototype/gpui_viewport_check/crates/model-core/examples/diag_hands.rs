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
    for (label, path) in [
        ("nren-12_preview", "D:/code/model-bones-studio/assets/characters/nren-12_preview.glb"),
        ("role-1_export", "D:/code/model-bones-studio/assets/characters/role-1_export.glb"),
    ] {
        dump(label, path);
    }
}
