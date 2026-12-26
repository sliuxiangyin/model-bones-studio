//! Correspondence comes from the unedited template, never from the user's face.
use super::{LANDMARK_COUNT, LandmarksDump};
use anyhow::{Context, Result, ensure};
use glam::Vec3;

pub const SYMMETRIC_COUNT: usize = 41;

pub struct LandmarkLayout {
    half: Vec<Vec3>,
    full: Vec<Vec3>,
    source: [usize; LANDMARK_COUNT],
    mirror: [usize; LANDMARK_COUNT],
}

fn template(dump: &LandmarksDump, name: &str, count: usize) -> Result<Vec<Vec3>> {
    let mut matches = dump.meshes.iter().filter(|mesh| mesh.object == name);
    let mesh = matches.next().with_context(|| format!("缺少模板 {name}"))?;
    ensure!(
        matches.next().is_none() && mesh.verts.len() == count,
        "模板重复或点数异常 {name}"
    );
    let points: Vec<_> = mesh.verts.iter().copied().map(Vec3::from_array).collect();
    for (i, point) in points.iter().enumerate() {
        ensure!(
            point.is_finite() && !points[..i].contains(point),
            "模板点无效或重复 {name}[{i}]"
        );
    }
    Ok(points)
}

impl LandmarkLayout {
    pub(super) fn from_dump(dump: &LandmarksDump) -> Result<Self> {
        let half = template(dump, "facial_landmarks", SYMMETRIC_COUNT)?;
        let full = template(dump, "facial_landmarks_asymmetric", LANDMARK_COUNT)?;
        let mut source = [0; LANDMARK_COUNT];
        let mut mirror = [0; LANDMARK_COUNT];
        // The two meshes in FaceitLandmarks.blend share exact local coordinates.
        for (i, &p) in full.iter().enumerate() {
            let positive = Vec3::new(p.x.abs(), p.y, p.z);
            let opposite = Vec3::new(-p.x, p.y, p.z);
            source[i] = half
                .iter()
                .position(|&q| q == positive)
                .with_context(|| format!("缺少对称点 {i}"))?;
            mirror[i] = full
                .iter()
                .position(|&q| q == opposite)
                .with_context(|| format!("缺少镜像点 {i}"))?;
        }
        ensure!(
            (0..half.len()).all(|i| source.contains(&i)),
            "对称模板有未映射点"
        );
        Ok(Self {
            half,
            full,
            source,
            mirror,
        })
    }

    pub fn asymmetric(&self) -> &[Vec3] {
        &self.full
    }
    pub fn symmetric(&self) -> &[Vec3] {
        &self.half
    }
    pub fn mirror_index(&self, index: usize) -> Option<usize> {
        self.mirror.get(index).copied()
    }
    pub fn symmetric_index(&self, index: usize) -> Option<usize> {
        self.source.get(index).copied()
    }

    /// Expand in face-aligned coordinates. Seam vertices stay on the mirror plane.
    pub fn expand(&self, edited: &[Vec3], center_x: f32) -> Result<[Vec3; LANDMARK_COUNT]> {
        ensure!(
            edited.len() == SYMMETRIC_COUNT
                && center_x.is_finite()
                && edited.iter().all(|p| p.is_finite()),
            "无效的对称标注或镜像平面"
        );
        let mut result = [Vec3::ZERO; LANDMARK_COUNT];
        for (i, p) in result.iter_mut().enumerate() {
            *p = edited[self.source[i]];
            if self.mirror[i] == i {
                p.x = center_x;
            } else if self.full[i].x < 0. {
                p.x = center_x - (p.x - center_x);
            }
            ensure!(p.is_finite(), "镜像溢出 {i}");
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::super::FaceItAssets;
    use super::*;

    #[test]
    fn original_templates_match_every_point() -> Result<()> {
        let assets = FaceItAssets::load()?;
        let layout = assets.landmark_layout();
        assert_eq!(
            layout.expand(layout.symmetric(), 0.)?.as_slice(),
            assets.reference_landmarks()
        );
        assert_eq!(layout.symmetric_index(0), Some(1));
        assert_eq!(layout.symmetric_index(1), Some(0));
        assert_eq!(layout.symmetric_index(7), Some(6));
        assert_eq!(layout.symmetric_index(12), Some(7));
        assert_eq!(layout.mirror_index(7), Some(8));
        assert_eq!(layout.mirror_index(12), Some(13));
        assert_eq!(layout.mirror_index(72), None);
        for i in 0..LANDMARK_COUNT {
            assert_eq!(
                layout.mirror_index(layout.mirror_index(i).unwrap()),
                Some(i)
            );
        }
        Ok(())
    }

    #[test]
    fn off_center_preserves_depth_and_rejects_bad_edits() -> Result<()> {
        let assets = FaceItAssets::load()?;
        let layout = assets.landmark_layout();
        let mut points = layout.symmetric().to_vec();
        points[6] = Vec3::new(3., -4., 5.);
        let expanded = layout.expand(&points, 2.)?;
        assert_eq!(expanded[7], Vec3::new(1., -4., 5.));
        assert_eq!(expanded[8], points[6]);
        assert_eq!(expanded[0].x, 2.);
        assert!(layout.expand(&points[..40], 2.).is_err());
        points[1].x = f32::NAN;
        assert!(layout.expand(&points, 2.).is_err());
        Ok(())
    }
}
