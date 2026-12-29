use crate::{annotation::AnnotationSide, render::AnnotationOverlayState};

pub(super) fn selected_label(state: &AnnotationOverlayState) -> Option<String> {
    if !state.visible {
        return None;
    }
    let point = state.find(state.selected.as_deref()?)?;
    state
        .visible_for(point)
        .then(|| numbered(label(&point.name, point.side), point.set, point.index))
}

fn numbered(text: String, set: crate::annotation::AnnotationSet, index: usize) -> String {
    if set == crate::annotation::AnnotationSet::Face && index < crate::faceit_landmarks::LANDMARK_COUNT {
        format!("#{} {text}", index + 1)
    } else if set == crate::annotation::AnnotationSet::Face && matches!(index, 101 | 102 | 106 | 107 | 111 | 112) {
        format!("#{index} {text}")
    } else {
        text
    }
}

fn label(name: &str, side: AnnotationSide) -> String {
    let (zh, en, base) = match side {
        AnnotationSide::Mid => ("", "", name),
        AnnotationSide::Left => ("左", "Left ", name.strip_suffix("_l").unwrap_or(name)),
        AnnotationSide::Right => ("右", "Right ", name.strip_suffix("_r").unwrap_or(name)),
    };
    let (chinese, english) = match base {
        "root" => ("根节点", "Root"),
        "pelvis" => ("骨盆", "Pelvis"),
        "spine_01" => ("脊柱第一段", "Spine 01"),
        "spine_02" => ("脊柱第二段", "Spine 02"),
        "chest" => ("胸部", "Chest"),
        "neck" => ("颈部", "Neck"),
        "head" => ("头部", "Head"),
        "shoulder" => ("肩关节", "Shoulder"),
        "elbow" => ("肘关节", "Elbow"),
        "wrist" => ("腕关节", "Wrist"),
        "hand_tip" => ("手部末端", "Hand Tip"),
        "hip" => ("髋关节", "Hip"),
        "knee" => ("膝关节", "Knee"),
        "ankle" => ("踝关节", "Ankle"),
        "toe" => ("脚趾", "Toe"),
        "jaw" => ("身体下颌", "Body Jaw"),
        "neck_anchor" | "neck_anchor_chin" => ("颈前固定点", "Neck Anchor"),
        "jaw_axis" => ("下颌转轴", "Jaw Pivot"),
        "eye_pivot" => ("眼旋转中心", "Eye Pivot"),
        "upper_locator" => ("上牙定位点", "Upper Teeth"),
        "lower_locator" => ("下牙定位点", "Lower Teeth"),
        "eye" => ("眼球中心", "Eye Center"),
        "chin_bottom" => ("下巴底部", "Chin Bottom"),
        "jaw_pivot" => ("下颌骨定位点", "Jaw Landmark"),
        "chin_center" => ("下巴中心", "Chin Center"),
        "lip_lower_bottom" => ("下唇下缘", "Lower Lip Edge"),
        "chin_side" => ("下巴侧缘", "Chin Side"),
        "lip_lower_center" => ("下唇中心", "Lower Lip Center"),
        "lip_lower_side" => ("下唇侧点", "Lower Lip Side"),
        "mouth_corner" => ("嘴角", "Mouth Corner"),
        "lip_upper_center" => ("上唇中心", "Upper Lip Center"),
        "lip_upper_corner" => ("上唇角", "Upper Lip Corner"),
        "mouth_side" => ("嘴角外侧", "Mouth Side"),
        "philtrum" => ("人中", "Philtrum"),
        "cheek_lower" => ("面颊下部", "Lower Cheek"),
        "nose_ala" => ("鼻翼", "Nasal Ala"),
        "jaw_mid" => ("下颌线中段", "Mid Jawline"),
        "nose_tip" => ("鼻尖", "Nose Tip"),
        "cheek_upper" => ("面颊上部", "Upper Cheek"),
        "jaw_hinge" => ("下颌关节", "Jaw Hinge"),
        "nose_bridge_side" => ("鼻梁侧面", "Nasal Bridge Side"),
        "lid_lower_inner" => ("下眼睑内侧", "Inner Lower Eyelid"),
        "lid_lower_mid" => ("下眼睑中部", "Mid Lower Eyelid"),
        "canthus_inner" => ("内眼角", "Inner Eye Corner"),
        "lid_lower_outer" => ("下眼睑外侧", "Outer Lower Eyelid"),
        "nose_bridge_top" => ("鼻梁上端", "Nasal Bridge Top"),
        "lid_upper_inner" => ("上眼睑内侧", "Inner Upper Eyelid"),
        "brow_inner_bottom" => ("眉头下缘", "Lower Inner Brow"),
        "canthus_outer" => ("外眼角", "Outer Eye Corner"),
        "lid_upper_mid" => ("上眼睑中部", "Mid Upper Eyelid"),
        "lid_upper_outer" => ("上眼睑外侧", "Outer Upper Eyelid"),
        "brow_inner" => ("眉头", "Inner Brow"),
        "brow_outer_root" => ("眉尾根部", "Outer Brow Root"),
        "brow_outer_bottom" => ("眉尾下缘", "Lower Outer Brow"),
        "brow_mid_bottom" => ("眉中下缘", "Lower Mid Brow"),
        "brow_bottom" => ("眉下缘", "Lower Brow"),
        "brow_inner_top" => ("眉头上缘", "Upper Inner Brow"),
        "temple" => ("太阳穴", "Temple"),
        "brow_outer" => ("眉尾", "Outer Brow"),
        "brow_mid" => ("眉中", "Mid Brow"),
        "forehead_top" => ("额顶", "Forehead Top"),
        "forehead_root" => ("额根", "Forehead Base"),
        "forehead_outer" => ("额头外侧", "Outer Forehead"),
        "forehead_high" => ("前额上部", "Upper Forehead"),
        _ => {
            return finger_label(base, zh, en)
                .unwrap_or_else(|| format!("{zh}标注点 · {en}{base}"));
        }
    };
    format!("{zh}{chinese} · {en}{english}")
}

fn finger_label(base: &str, zh: &str, en: &str) -> Option<String> {
    let (digit, joint) = base.split_once('_')?;
    let (finger, english) = match digit {
        "thumb" => ("拇指", "Thumb"),
        "index" => ("食指", "Index Finger"),
        "middle" => ("中指", "Middle Finger"),
        "ring" => ("无名指", "Ring Finger"),
        "pinky" => ("小指", "Little Finger"),
        _ => return None,
    };
    Some(if joint == "4" {
        format!("{zh}{finger}指尖 · {en}{english} Tip")
    } else {
        format!("{zh}{finger}第{joint}关节 · {en}{english} Joint {joint}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use AnnotationSide::*;

    #[test]
    #[ignore = "requires sample GLB and FaceIt landmarks"]
    fn model_selection() -> anyhow::Result<()> {
        use crate::annotation::{body_annotation_points, face_annotation_points};
        let path = crate::runtime::test_model_path()?;
        let model = crate::loader::load_glb(&path)?;
        let mut points = body_annotation_points(&model.landmarks);
        points.extend(face_annotation_points(
            &crate::faceit_landmarks::load_document(&path)?.unwrap(),
        ));
        let mut state = AnnotationOverlayState {
            points,
            visible: true,
            show_body: true,
            show_face: true,
            ..Default::default()
        };
        assert!(state.points.len() >= 98);
        for point in &state.points {
            let text = label(&point.name, point.side);
            assert!(!text.contains("标注点"), "{}", point.name);
            state.selected = Some(point.key.clone());
            assert_eq!(
                selected_label(&state),
                state.visible_for(point).then(|| numbered(text, point.set, point.index))
            );
        }
        state.selected = Some("body:shoulder_l".into());
        assert_eq!(
            selected_label(&state).as_deref(),
            Some("左肩关节 · Left Shoulder")
        );
        state.show_body = false;
        assert_eq!(selected_label(&state), None);
        state.show_body = true;
        state.selected = None;
        assert_eq!(selected_label(&state), None);
        Ok(())
    }

    #[test]
    fn face_numbers_only() {
        use crate::annotation::AnnotationSet::*;
        for (index, expected) in [(0, "#1 点"), (11, "#12 点"), (71, "#72 点"), (72, "点")] {
            assert_eq!(numbered("点".into(), Face, index), expected);
        }
        assert_eq!(numbered("左肩关节 · Left Shoulder".into(), Body, 11), "左肩关节 · Left Shoulder");
    }

    #[test]
    fn bilingual_labels() {
        assert_eq!(label("shoulder_l", Left), "左肩关节 · Left Shoulder");
        assert_eq!(
            label("canthus_inner", Right),
            "右内眼角 · Right Inner Eye Corner"
        );
        assert_eq!(label("nose_tip", Mid), "鼻尖 · Nose Tip");
        assert_eq!(
            label("index_4_l", Left),
            "左食指指尖 · Left Index Finger Tip"
        );
    }
}
