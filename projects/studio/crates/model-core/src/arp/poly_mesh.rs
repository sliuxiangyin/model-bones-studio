//! Blender polygon mesh minimal data for ARP 3.3 operators and PSEUDO_VOXELS binding.
//! Faces keep Blender loop order (triangles, quads or n-gons).

use glam::Vec3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PolyMesh {
    pub vertices: Vec<Vec3>,
    pub faces: Vec<Vec<u32>>,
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

    /// Blender `mesh.loop_triangles` order; quads use shortest diagonal / fan fallback.
    pub fn triangles(&self) -> Vec<[u32; 3]> {
        let mut out = Vec::new();
        for face in &self.faces {
            match face.len() {
                0..=2 => {}
                3 => out.push([face[0], face[1], face[2]]),
                // Blender 5.2.3 convex/planar quad triangulation: diagonal 0-2.
                4 => {
                    out.push([face[0], face[1], face[2]]);
                    out.push([face[0], face[2], face[3]]);
                }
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
