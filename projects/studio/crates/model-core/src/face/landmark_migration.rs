//! Only the lip indices are translated. Other v1 point semantics still need review.
use super::{Source, landmarks};
use crate::face::faceit::LANDMARK_COUNT;
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use serde_json::Value;

/// A borrowed preview cannot replace the original annotation document.
pub struct LipMigration<'a> {
    pub original: &'a Source,
    pub candidate: [Vec3; LANDMARK_COUNT],
    pub old_outer: [Vec3; 2],
}

impl Source {
    pub fn preview_lip_migration(&self) -> Result<LipMigration<'_>> {
        let doc: Value = serde_json::from_slice(&self.marks)?;
        ensure!(
            doc["version"] == 1 && doc.get("layout").is_none(),
            "需要未转换的 Studio v1 标注"
        );
        let (points, _) = landmarks(&self.marks)?;
        let rows = doc["landmarks"].as_array().context("缺少旧标注")?;
        for (index, name, side) in [
            (7, "mouth_corner", "R"),
            (8, "mouth_corner", "L"),
            (12, "mouth_side", "L"),
            (13, "mouth_side", "R"),
        ] {
            let row = rows
                .iter()
                .find(|p| p["index"] == index)
                .context("缺少嘴角")?;
            ensure!(
                row["name"] == name && row["side"] == side,
                "旧点 {index} 语义不匹配"
            );
        }
        let [left, right] = self.lip_positions()?.map(|p| p.as_vec3());
        ensure!(left.is_finite() && right.is_finite(), "无效下唇侧点");
        let old_outer = [points[12], points[13]];
        let candidate = translate(points, left, right)?;
        Ok(LipMigration {
            original: self,
            candidate,
            old_outer,
        })
    }
}

fn translate(points: Vec<Vec3>, left: Vec3, right: Vec3) -> Result<[Vec3; LANDMARK_COUNT]> {
    let axis = points[8] - points[7];
    let along = |p: Vec3| (p - points[7]).dot(axis);
    ensure!(
        0. < along(right)
            && along(right) < along(points[6])
            && along(points[6]) < along(left)
            && along(left) < axis.length_squared(),
        "下唇点顺序异常，需人工核对"
    );
    let mut candidate: [Vec3; LANDMARK_COUNT] =
        points.try_into().map_err(|_| anyhow::anyhow!("点数异常"))?;
    candidate[12] = candidate[8];
    candidate[13] = candidate[7];
    candidate[8] = left;
    candidate[7] = right;
    Ok(candidate)
}

#[derive(Debug, PartialEq)]
pub struct PreviewPose {
    pub label: String,
    pub lines: Vec<[Vec3; 2]>,
}

pub(crate) fn draft_points(
    rows: &[crate::annotation::AnnotationPoint],
) -> Result<[Vec3; LANDMARK_COUNT]> {
    use crate::annotation::{
        AnnotationSet,
        AnnotationSide::{Left, Right},
        lip_sides,
    };
    let mut slots = [None; lip_sides::COUNT];
    for row in rows.iter().filter(|p| p.set == AnnotationSet::Face) {
        let slot = slots.get_mut(row.index).context("未知面部点位布局")?;
        ensure!(
            slot.is_none() && row.valid && row.position.is_finite(),
            "面部点 {} 重复或无效",
            row.index
        );
        *slot = Some(row);
    }
    let points = slots
        .into_iter()
        .enumerate()
        .map(|(i, p)| p.with_context(|| format!("缺少面部点 {i}，请补齐面部和下唇侧点")))
        .collect::<Result<Vec<_>>>()?;
    // Check Studio indices before translating the lip slots into FaceIt order.
    for spec in &crate::face::faceit::TABLE {
        let i = usize::from(spec.index);
        ensure!(
            points[i].name == spec.name && points[i].side == crate::annotation::face_side(spec.side),
            "面部点 {i} 名称或侧别不匹配，预期 {} {:?}",
            spec.name,
            spec.side
        );
    }
    for (i, name, side) in [
        (72, "lip_lower_side", Left),
        (73, "lip_lower_side", Right),
    ] {
        ensure!(
            points[i].name == name && points[i].side == side,
            "面部点 {i} 语义不匹配"
        );
    }
    translate(
        points[..LANDMARK_COUNT]
            .iter()
            .map(|p| p.position)
            .collect(),
        points[72].position,
        points[73].position,
    )
}

/// Read-only preview from the current Studio working copy, including unsaved edits.
pub fn preview_deform_bones(
    rows: &[crate::annotation::AnnotationPoint],
    locators: &crate::face::rig_fit::LocatorInputs,
) -> Result<Vec<PreviewPose>> {
    preview_set(
        rows,
        locators,
        crate::face::expression_set::ExpressionSet::Arkit,
    )
}

pub fn preview_set(
    rows: &[crate::annotation::AnnotationPoint],
    locators: &crate::face::rig_fit::LocatorInputs,
    set: crate::face::expression_set::ExpressionSet,
) -> Result<Vec<PreviewPose>> {
    use crate::face::rig_fit::{ClassicConstraints, FaceItAssets};
    let candidate = draft_points(rows)?;
    let assets = FaceItAssets::load()?;
    let template = ClassicConstraints::embedded(&assets)?;
    let (rig, bones) = template.fit_applied(&assets, &candidate, locators)?;
    let mut segments = Vec::new();
    for (i, input) in bones.iter().enumerate() {
        let bone = rig.bone(&input.name).context("缺少预览骨")?;
        if bone.deform && !bone.removed {
            segments.push((i, [Vec3::from(bone.head), Vec3::from(bone.tail)]));
        }
    }
    ensure!(!segments.is_empty(), "没有可预览的变形骨");
    let graph = crate::face::constraint_pose::PoseGraph::compile(bones)?;
    let file = set.file()?;
    let frames = graph.classic_local_peaks(&file)?;
    frames
        .into_iter()
        .map(|frame| {
            let evaluated = graph.evaluate(&frame.basis, &frame.properties)?;
            let lines: Vec<_> = segments
                .iter()
                .map(|(i, segment)| segment.map(|p| evaluated.skin[*i].transform_point3(p)))
                .collect();
            ensure!(
                lines.iter().flatten().all(|p| p.is_finite()),
                "面部骨架无效"
            );
            Ok(PreviewPose {
                label: frame.label,
                lines,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_preserves_corners_and_rejects_ambiguous_lips() {
        let mut points = vec![Vec3::ZERO; LANDMARK_COUNT];
        points[7] = -Vec3::X;
        points[8] = Vec3::X;
        let left = Vec3::X * 0.6;
        let right = -left;
        assert!(translate(points.clone(), right, left).is_err());
        assert!(translate(points.clone(), left, left).is_err());
        let result = translate(points, left, right).unwrap();
        assert_eq!(
            [result[7], result[8], result[12], result[13]],
            [right, left, Vec3::X, -Vec3::X]
        );
        assert!(draft_points(&[]).is_err());
    }

    #[test]
    #[ignore = "requires isolated v1 snapshots"]
    fn snapshot_lip_migration() -> Result<()> {
        let root = std::path::PathBuf::from(
            std::env::var_os("FACEIT_SNAPSHOT").context("FACEIT_SNAPSHOT")?,
        );
        ensure!(root.join("snapshot.json").is_file());
        for model in ["role-1_export", "role-1", "nren-12_preview"] {
            let mut source = Source::read(
                &root
                    .join("workspace/models")
                    .join(model)
                    .join("annotations/faceit-landmarks.json"),
            )?;
            let before = source.hashes();
            let (old, _) = landmarks(&source.marks)?;
            let preview = source.preview_lip_migration()?;
            let [left, right] = source.lip_positions()?.map(|p| p.as_vec3());
            for (i, p) in preview.candidate.iter().enumerate() {
                assert_eq!(
                    *p,
                    match i {
                        7 => right,
                        8 => left,
                        12 => old[8],
                        13 => old[7],
                        _ => old[i],
                    }
                );
            }
            assert_eq!(preview.old_outer, [old[12], old[13]]);
            assert_eq!(before, preview.original.hashes());
            let mut doc: Value = serde_json::from_slice(&source.marks)?;
            doc["layout"] = Value::from("faceit-asymmetric");
            source.marks = serde_json::to_vec(&doc)?;
            assert!(source.preview_lip_migration().is_err());
        }
        Ok(())
    }
}
