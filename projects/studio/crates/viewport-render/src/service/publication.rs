use super::*;

/// Publish the rig of the loaded model to the UI (picking, pose buttons).
pub(super) fn publish_rig(renderer: &GpuRenderer, shared_rig: &SharedRigHandle) {
    let partition_source = shared_rig
        .get()
        .filter(|old| Arc::ptr_eq(&old.body_surface, &renderer.body_mesh))
        .map(|old| old.partition_source.clone())
        .unwrap_or_else(|| {
            Arc::new((
                renderer.parts().iter().map(|p| p.is_body).collect(),
                renderer.region_bits.clone(),
            ))
        });
    let morph_owner = renderer.sculpt.as_ref().map(|s| s.lock().unwrap().owner());
    shared_rig.set(SharedRig {
        preview_geometry: renderer.preview_geometry.clone(),
        face_locators: renderer.face_locators.clone(),
        partition_source,

        binding_label: match renderer.weights.solver.as_str() {
            "original" => "保留原始绑定",
            "smplx-transfer" => "SMPL-X 模板迁移",
            _ => "自适应绑定",
        },
        triangle_view_available: renderer.supports_triangle_view(),
        bone_stats: inspection::statistics(&renderer.body_slots, renderer.skeleton.bones.len()),
        loading_textures: renderer.loading_textures(),
        loading_shapes: renderer.loading_shapes(),
        load_error: (!renderer.stream_errors().is_empty())
            .then(|| renderer.stream_errors().join("；")),
        sculpt: renderer.sculpt.clone(),
        morph_owner,
        skeleton: renderer.skeleton.clone(),
        bind: RigBind::build(&renderer.skeleton),
        center: renderer.center,
        radius: renderer.radius,
        components: renderer.components().to_vec(),
        face_snap: renderer.face_snap.clone(),
        body_surface: renderer.body_mesh.clone(),
        available_regions: renderer.region_bits.iter().fold(0, |mask, bit| mask | bit),
        correction: Default::default(),
        part_classifications: renderer.classifications.clone(),
        part_nodes: renderer.parts().iter().map(|p| p.source_node).collect(),
        part_signature: renderer.part_signature.clone(),
        model_path: renderer.model_path.clone(),
        pivot: renderer.sculpt.as_ref().and_then(|s| {
            let names = &renderer.morph_runtime.as_ref()?.names;
            s.lock().ok()?.jaw_preview.as_ref()?.pivot_for(names)
        }),
    });
}

/// Publish the annotation working copy of the model that is loaded.
///
/// Keeps the show/hide flags the user picked and replaces the point set with
/// the candidates of the current file: the body landmarks generated from the
/// mesh plus the FaceIt sidecar when the model has one.
pub(super) fn publish_annotations(
    renderer: &GpuRenderer,
    model_path: &std::path::Path,
    annotation_overlay: &Arc<Mutex<AnnotationOverlayState>>,
) {
    publish_page(renderer, model_path, annotation_overlay, false);
}

pub(super) fn publish_page(
    renderer: &GpuRenderer,
    model_path: &std::path::Path,
    annotation_overlay: &Arc<Mutex<AnnotationOverlayState>>,
    keep_face: bool,
) {
    let Ok(mut state) = annotation_overlay.lock() else {
        return;
    };
    let body = model_core::annotation::body_annotation_points(&renderer.landmarks);
    let revision = state.revision.wrapping_add(1);
    let (face, face_available, face_status) = if keep_face {
        (
            state
                .points
                .iter()
                .filter(|p| p.set == model_core::annotation::AnnotationSet::Face)
                .cloned()
                .collect(),
            state.face_available,
            state.face_status.clone(),
        )
    } else {
        match model_core::face::faceit::load_document(model_path) {
            Ok(Some(set)) => {
                let mut points = model_core::annotation::face_annotation_points(&set);
                let count = points.len();
                let status =
                    match model_core::annotation::lip_sides::append(model_path, &mut points) {
                        Ok(()) if points.len() > count => {
                            format!("{count} 个面部地标 + 2 个下唇侧点")
                        }
                        Ok(()) => format!("{count} 个面部地标已加载"),
                        Err(e) => format!("已加载 {count} 点，下唇侧点读取失败 {e:#}"),
                    };
                (points, true, status)
            }
            Ok(None) => (
                Vec::new(),
                false,
                "未找到面部标注 sidecar（<模型名>_faceit_landmarks.json）".to_string(),
            ),
            Err(error) => (Vec::new(), false, format!("面部标注读取失败：{error:#}")),
        }
    };
    let mut points = body;
    points.extend(face);
    let keep = (state.show_body, state.show_face, state.visible);
    let mut used = vec![false; renderer.weights.palette.len()];
    for w in renderer
        .weights
        .per_vertex
        .iter()
        .flatten()
        .filter(|w| w.weight > 0.0001)
    {
        if let Some(slot) = used.get_mut(w.bone as usize) {
            *slot = true;
        }
    }
    let mut finger_issues = [Vec::new(), Vec::new()];
    let mut weighted_fingers = [0; 2];
    for (name, head, tail) in model_core::skeleton::finger_bone_segments() {
        let side = usize::from(name.ends_with("_r"));
        let reason = match renderer.weights.palette.iter().position(|b| b == name) {
            Some(i) if used[i] => {
                weighted_fingers[side] += 1;
                continue;
            }
            Some(_) => "无有效权重顶点",
            None if renderer.skeleton.bone(name).is_none() => "骨架缺少该指骨",
            None => "未加入蒙皮骨骼表",
        };
        finger_issues[side].push((name, head, tail, reason));
    }
    if keep_face {
        state.points = points;
        state.weighted_fingers = weighted_fingers;
        state.finger_issues = finger_issues;
        state.body_signature =
            crate::loader::body_annotation_signature(&renderer.body_mesh.positions);
        state.revision = revision;
        return;
    }
    *state = AnnotationOverlayState {
        show_body: keep.0,
        show_fingers: state.show_fingers,
        weighted_fingers,
        finger_issues,
        show_face: keep.1,
        visible: keep.2,
        points,
        face_available,
        face_status,
        body_signature: crate::loader::body_annotation_signature(&renderer.body_mesh.positions),
        loaded: true,
        revision,
        shape_restore_pending: true,
        ..Default::default()
    };
}
