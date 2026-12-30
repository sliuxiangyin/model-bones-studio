//! Blender polygon mesh minimal data for ARP 3.3 operators and PSEUDO_VOXELS binding.
//! Faces keep Blender loop order (triangles, quads or n-gons).

use glam::Vec3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PolyMesh {
    pub vertices: Vec<Vec3>,
    pub faces: Vec<Vec<u32>>,
}

pub(super) fn quad_triangles(vertices: &[Vec3], f: &[u32]) -> [[u32; 3]; 2] {
    let [a, b, c, d] = [f[0], f[1], f[2], f[3]];
    if f.iter().all(|&i| (i as usize) < vertices.len()) {
        let [p, q, r, s] = [a, b, c, d].map(|i| vertices[i as usize]);
        if (q - p).cross(r - p).dot((r - p).cross(s - p)) < 0.0 {
            return [[a, b, d], [b, c, d]];
        }
    }
    [[a, b, c], [a, c, d]]
}

#[test]
fn concave_quad_uses_blender_diagonal() {
    let v = [Vec3::ZERO, Vec3::new(0.25, 0.25, 0.0), Vec3::X, Vec3::Y];
    assert_eq!(quad_triangles(&v, &[0, 1, 2, 3]), [[0, 1, 3], [1, 2, 3]]);
    assert_eq!(quad_triangles(&v, &[1, 2, 3, 0]), [[1, 2, 3], [1, 3, 0]]);
}

impl PolyMesh {
    pub fn new(vertices: Vec<Vec3>, faces: Vec<Vec<u32>>) -> Self {
        Self { vertices, faces }
    }

    pub fn from_triangles(vertices: Vec<Vec3>, triangles: &[[u32; 3]]) -> Self {
        Self {
            vertices,
            faces: triangles.iter().map(|t| t.to_vec()).collect(),
        }
    }

    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let first = *self.vertices.first()?;
        let mut min = first;
        let mut max = first;
        for &v in &self.vertices[1..] {
            min = min.min(v);
            max = max.max(v);
        }
        Some((min, max))
    }

    /// Blender `mesh.loop_triangles` order, including flipped concave quads.
    pub fn triangles(&self) -> Vec<[u32; 3]> {
        let mut out = Vec::new();
        for face in &self.faces {
            match face.len() {
                0..=2 => {}
                3 => out.push([face[0], face[1], face[2]]),
                4 => out.extend(quad_triangles(&self.vertices, face)),
                _ => {
                    for i in 1..face.len() - 1 {
                        out.push([face[0], face[i], face[i + 1]]);
                    }
                }
            }
        }
        out
    }
}
