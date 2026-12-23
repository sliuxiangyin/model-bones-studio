//! A fence clips the brush by its plane. Existing labels only choose the side.
use super::{Editor, Ring, Vec3};

fn side(r: &Ring, p: Vec3) -> bool {
    (p - Vec3::from_array(r.center)).dot(Vec3::from_array(r.normal)) >= 0.
}

fn allowed_side(r: &Ring, target: impl Iterator<Item = Vec3>, start: Vec3) -> bool {
    let votes = target.fold(0isize, |sum, p| sum + if side(r, p) { 1 } else { -1 });
    if votes == 0 {
        side(r, start)
    } else {
        votes > 0
    }
}

impl Ring {
    // Only a lateral ellipse has a second, implicit plane. A waist cut stays flat.
    pub fn lateral(&self, x: f32) -> bool {
        let (u, v, _) = self.axes();
        (self.center[0] - x).abs() > (u.x * self.radii[0]).hypot(v.x * self.radii[1])
    }
    pub fn fence_point(&self, mut p: Vec3, x: f32, paired: bool) -> Vec3 {
        if paired && (p.x - x) * (self.center[0] - x) < 0. {
            p.x = 2. * x - p.x;
        }
        p
    }
}
impl Editor {
    pub fn brush_mask(
        &self,
        label: u8,
        fence: Option<&Ring>,
        visible: &[bool],
        start: usize,
        mirror: bool,
    ) -> Vec<bool> {
        let Some(r) = fence else {
            return vec![true; self.points.len()];
        };
        let x = self.record.symmetry;
        let paired = mirror && r.lateral(x);
        let project = |p| r.fence_point(p, x, paired);
        let other = if mirror {
            super::mirror_label(label)
        } else {
            label
        };
        let target = self.points.iter().enumerate().filter_map(|(i, &p)| {
            let id = self.record.labels[i];
            ((id == label || id == other) && self.selected(i) && visible[self.owner[i]])
                .then(|| project(p))
        });
        let keep = allowed_side(r, target, project(self.points[start]));
        self.points
            .iter()
            .map(|&p| {
                let distance =
                    (project(p) - Vec3::from_array(r.center)).dot(Vec3::from_array(r.normal));
                // The plane itself belongs to the paintable side in either orientation.
                if keep { distance >= 0. } else { distance <= 0. }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Ring, Vec3, allowed_side, side};
    #[test]
    fn thigh_clips_at_knee_even_when_stroke_starts_below() {
        let mut r = Ring {
            center: [1., 0., 0.],
            normal: [0., 0., -1.],
            radii: [0.2; 2],
            label: 10,
        };
        let keep = allowed_side(&r, [Vec3::Z, Vec3::Z * 2., -Vec3::Z].into_iter(), -Vec3::Z);
        assert_eq!(side(&r, Vec3::Z), keep);
        assert_ne!(side(&r, -Vec3::Z), keep);
        r.normal = [1., 0., -1.];
        let m = r.mirror(0.);
        for z in [0.05, 0.2] {
            assert_eq!(side(&r, Vec3::new(1.1, 0., z)), z < 0.1);
            assert_eq!(side(&m, Vec3::new(-1.1, 0., z)), z < 0.1);
        }
    }
}
