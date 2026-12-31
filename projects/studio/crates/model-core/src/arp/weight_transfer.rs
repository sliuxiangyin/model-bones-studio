//! Blender Data Transfer 顶点组语义（deform.cc vgroups_datatransfer_interp 与
//! mesh_remap.cc POLYINTERP_NEAREST），供 PSEUDO_VOXELS 与 3.1/3.2 复用。

use super::poly_interp::interp_weights_poly_v3;
use super::tri_nearest::TriNearest;
use super::weight_mesh::VGroupMesh;
use crate::face::jaw_heat::selection_transfer::TransferGeometry;
use anyhow::{Result, ensure};
use glam::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VertMapping {
    Nearest,
    PolyInterpNearest,
}

/// 每个目的顶点的源采样：源顶点索引与插值权重（Blender MeshRemap item）。
fn sample_sources(
    src: &VGroupMesh,
    src_faces: &[Vec<u32>],
    dst_vertices: &[Vec3],
    mapping: VertMapping,
) -> Result<Vec<Vec<(usize, f32)>>> {
    ensure!(
        src.vertices
            .iter()
            .chain(dst_vertices)
            .all(|p| p.is_finite()),
        "权重转移坐标无效"
    );
    match mapping {
        VertMapping::Nearest => {
            if dst_vertices.is_empty() {
                return Ok(Vec::new());
            }
            let indices = TransferGeometry {
                evaluated: &src.vertices,
                queries: dst_vertices,
            }
            .indices()?;
            Ok(indices.into_iter().map(|i| vec![(i, 1.0)]).collect())
        }
        VertMapping::PolyInterpNearest => {
            ensure!(
                src_faces
                    .iter()
                    .flatten()
                    .all(|&i| (i as usize) < src.vertices.len()),
                "面顶点索引越界"
            );
            let index = TriNearest::new(&src.vertices, src_faces)?;
            let mut out = Vec::with_capacity(dst_vertices.len());
            // Blender mesh_remap_bvhtree_query_nearest seeds the distance with
            // the last hit. Keep it unless the next candidate is strictly closer.
            let mut previous: Option<(usize, glam::Vec3)> = None;
            for &p in dst_vertices {
                let Some((tri, co, distance_sq)) = index.nearest(&src.vertices, p) else {
                    out.push(Vec::new());
                    continue;
                };
                let (tri, co) = previous
                    .filter(|&(_, last)| p.distance_squared(last) <= distance_sq)
                    .unwrap_or((tri, co));
                previous = Some((tri, co));
                let face = &src_faces[index.face_of(tri).expect("最近三角形存在")];
                if face.len() < 3 {
                    out.push(Vec::new());
                    continue;
                }
                let vcos: Vec<[f32; 3]> = face
                    .iter()
                    .map(|&vi| src.vertices[vi as usize].to_array())
                    .collect();
                let mut weights = vec![0.0f32; face.len()];
                interp_weights_poly_v3(&mut weights, &vcos, co.to_array());
                out.push(
                    face.iter()
                        .zip(weights)
                        .map(|(&vi, w)| (vi as usize, w))
                        .collect(),
                );
            }
            Ok(out)
        }
    }
}

#[test]
fn nearest_tie_keeps_last_hit_only_within_one_destination() -> Result<()> {
    let mut points = Vec::new();
    for z in [-1.0, 1.0] {
        let p = Vec3::Z * z;
        points.extend([p, p + Vec3::X, p + Vec3::Y]);
    }
    let src = VGroupMesh::new(points);
    let faces = [vec![0, 1, 2], vec![3, 4, 5]];
    let sample = |dst: &[Vec3]| sample_sources(&src, &faces, dst, VertMapping::PolyInterpNearest);
    let rows = sample(&[Vec3::Z, Vec3::ZERO, -Vec3::Z])?;
    assert_eq!(rows[1][0], (3, 1.0));
    assert_eq!(rows[2][0], (0, 1.0));
    assert_eq!(sample(&[Vec3::ZERO])?[0][0], (0, 1.0));
    Ok(())
}

/// deform.cc vgroups_datatransfer_interp（mix_mode=CDT_MIX_TRANSFER, mix_factor=1）。
fn apply_group(
    src: &VGroupMesh,
    dst: &mut VGroupMesh,
    vert: usize,
    idx_src: usize,
    idx_dst: usize,
    sources: &[(usize, f32)],
) {
    let mut weight_src = 0.0f32;
    let mut has_dw_sources = false;
    for &(sv, w) in sources.iter().rev() {
        if let Some(&(_, weight)) = src.memberships[sv]
            .iter()
            .rev()
            .find(|&&(g, _)| g == idx_src)
        {
            weight_src += weight * w;
            has_dw_sources = true;
        }
    }
    let clamped = weight_src.clamp(0.0, 1.0);
    let existing = dst.memberships[vert]
        .iter_mut()
        .find(|entry| entry.0 == idx_dst);
    if !has_dw_sources {
        if let Some(entry) = existing {
            entry.1 = clamped;
        }
    } else if let Some(entry) = existing {
        entry.1 = clamped;
    } else {
        dst.memberships[vert].push((idx_dst, clamped));
    }
}

/// OBJECT_OT_data_transfer VGROUP_WEIGHTS：layers_select_src='ALL'，
/// layers_select_dst='NAME'，use_create=true，use_delete=false，mix_factor=1。
pub fn transfer_vgroup_weights(
    src: &VGroupMesh,
    src_faces: &[Vec<u32>],
    dst: &mut VGroupMesh,
    mapping: VertMapping,
) -> Result<()> {
    ensure!(
        src.memberships.len() == src.vertices.len() && dst.memberships.len() == dst.vertices.len(),
        "权重转移顶点与成员表数量不一致"
    );
    if src.groups.is_empty() {
        return Ok(());
    }
    let samples = sample_sources(src, src_faces, &dst.vertices, mapping)?;
    #[cfg(test)]
    if let Some(path) = std::env::var_os("ARP_TRACE_TRANSFER_DIR") {
        if dst.vertices.len() > src.vertices.len() {
            let path = std::path::Path::new(&path).join(format!("samples-{}.json", dst.vertices.len()));
            serde_json::to_writer(std::io::BufWriter::new(std::fs::File::create(path)?), &samples)?;
        }
    }
    let mut map: Vec<(usize, usize)> = Vec::with_capacity(src.groups.len());
    for (idx_src, name) in src.groups.iter().enumerate() {
        let idx_dst = match dst.group_index(name) {
            Some(idx) => idx,
            None => dst.new_group(name),
        };
        map.push((idx_src, idx_dst));
    }
    for (vert, sources) in samples.iter().enumerate() {
        for &(idx_src, idx_dst) in &map {
            apply_group(src, dst, vert, idx_src, idx_dst, sources);
        }
    }
    Ok(())
}
