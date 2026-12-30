//! ARP 3.78.46 PSEUDO_VOXELS 引擎（auto_rig.py 14417–14743）：
//! Remesh SHARP 体素化与尺寸校验、体素网格骨热 + Improve、
//! POLYINTERP_NEAREST 权重回传原 skin、双侧 vertex_group_clean、fix_verts。
//! 当前仅实现 pseudo_voxels_type='1'（SHARP）；type='2'（VOXEL/OpenVDB）未移植。

use super::bind_heat::{
    BindHeatOptions, PreparedHeatBind, bind_mesh_heat, improve_bound_weights, prepare_heat_bind,
};
use super::edit_rig::EditRig;
use super::mesh_ops::{fix_missing_weights, vertex_group_clean};
use super::poly_mesh::PolyMesh;
use super::remesh::{SharpRemeshOptions, remesh_sharp};
use super::twist_weights::TwistInputs;
use super::weight_mesh::VGroupMesh;
use super::weight_transfer::{VertMapping, transfer_vgroup_weights};
use anyhow::{Result, anyhow};
use glam::Vec3;

const CLEAN_LIMIT: f32 = 0.01;
const DIMENSION_ERROR_LIMIT: f32 = 0.04;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PseudoVoxelsType {
    /// arp_pseudo_voxels_type='1'：Remesh SHARP + dualcon。
    Sharp,
    /// arp_pseudo_voxels_type='2'：Remesh VOXEL（OpenVDB），未移植。
    Voxel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindVoxelsOptions {
    pub remesh_type: PseudoVoxelsType,
    pub resolution: i32,
    pub improve_twists: bool,
    pub improve_hips: bool,
    pub improve_heels: bool,
}

#[derive(Clone, Debug)]
pub struct RemeshInfo {
    pub iterations: u32,
    pub scale: f32,
    pub flood_fill: bool,
    pub valid: [bool; 3],
    pub original_dimensions: Vec3,
    pub output_dimensions: Vec3,
}

#[derive(Clone, Debug)]
pub struct BindVoxelsResult {
    /// 最终原 skin（transfer + clean + fix_verts 后）。
    pub skin: VGroupMesh,
    /// 原 skin 在 fix_verts 之前（transfer + clean 后）。
    pub skin_pre_fix: VGroupMesh,
    /// 体素化网格 heat + improve 后、clean 前（权重回传源）。
    pub voxelized_pre_clean: VGroupMesh,
    /// 体素化网格经 ARP 选中对象副作用 clean 后（未 fix）。
    pub voxelized: VGroupMesh,
    pub voxelized_faces: Vec<Vec<u32>>,
    pub remesh: RemeshInfo,
    pub fixed_vertices: usize,
}

/// auto_rig.py 14458–14495 SHARP 体素化与尺寸校验循环（最多 3 次重网格）。
fn voxelize_sharp(source: &PolyMesh, resolution: i32) -> Result<(PolyMesh, RemeshInfo)> {
    let (lo, hi) = source.bounds().ok_or_else(|| anyhow!("体素化输入为空"))?;
    let original_dimensions = hi - lo;
    let mut options = SharpRemeshOptions::arp(resolution);
    let mut current = remesh_sharp(source, &options)?;
    let mut valid = [false; 3];
    let mut iterations = 0u32;
    loop {
        if valid == [true, true, true] || iterations >= 3 {
            break;
        }
        let (clo, chi) = current.bounds().ok_or_else(|| anyhow!("体素化结果为空"))?;
        let extents = chi - clo;
        let mut failed = None;
        for idx in 0..3 {
            let error_rate = (extents[idx] / original_dimensions[idx] - 1.0).abs();
            if error_rate > DIMENSION_ERROR_LIMIT {
                failed = Some(idx);
                break;
            }
            valid[idx] = true;
        }
        if let Some(idx) = failed {
            valid[idx] = false;
            match iterations {
                0 => {
                    options.scale = 0.9;
                    current = remesh_sharp(source, &options)?;
                }
                1 => {
                    options.flood_fill = false;
                    current = remesh_sharp(source, &options)?;
                }
                _ => {}
            }
            iterations += 1;
        }
    }
    let (olo, ohi) = current.bounds().ok_or_else(|| anyhow!("体素化结果为空"))?;
    let info = RemeshInfo {
        iterations,
        scale: options.scale,
        flood_fill: options.flood_fill,
        valid,
        original_dimensions,
        output_dimensions: ohi - olo,
    };
    Ok((current, info))
}

fn run_heat_and_improve(
    voxel_mesh: &PolyMesh,
    prepared: &PreparedHeatBind,
    options: &BindVoxelsOptions,
    twist_inputs: &TwistInputs,
) -> Result<VGroupMesh> {
    let triangles = voxel_mesh.triangles();
    // ARP PSEUDO_VOXELS 不拆分（split 仅在 HEAT_MAP 引擎生效）。
    let mut vox = bind_mesh_heat(&voxel_mesh.vertices, &triangles, prepared, false)?;
    #[cfg(test)]
    let rows = |mesh: &VGroupMesh| {
        mesh.memberships
            .iter()
            .map(|r| {
                r.iter()
                    .map(|&(i, w)| (mesh.groups[i].clone(), w))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    #[cfg(test)]
    let audit =
        std::env::var_os("ARP_VOXEL_DUMP").map(|p| (std::path::PathBuf::from(p), rows(&vox)));
    improve_bound_weights(
        &mut vox,
        &prepared.bones,
        twist_inputs,
        prepared,
        options.improve_twists,
    )?;
    #[cfg(test)]
    if let Some((path, raw)) = audit {
        std::fs::write(
            path.with_file_name("stages.json"),
            serde_json::to_vec(&(raw, rows(&vox), triangles))?,
        )?;
    }
    Ok(vox)
}

/// ARP PSEUDO_VOXELS 单对象绑定全流程。
/// 输入 skin 顶点必须与 faces/edges 对应；skin 可携带既有顶点组（按 NAME 保留并原位更新）。
pub fn bind_voxels(
    mut skin: VGroupMesh,
    skin_faces: &[Vec<u32>],
    skin_edges: &[[u32; 2]],
    rig: &mut EditRig,
    rig_scale: f32,
    options: &BindVoxelsOptions,
    twist_inputs: &TwistInputs,
) -> Result<BindVoxelsResult> {
    if options.remesh_type != PseudoVoxelsType::Sharp {
        return Err(anyhow!("PSEUDO_VOXELS type 2（Remesh VOXEL）尚未移植"));
    }
    if skin.vertices.is_empty() {
        return Err(anyhow!("绑定网格为空"));
    }
    let prepared = prepare_heat_bind(
        rig,
        rig_scale,
        BindHeatOptions {
            improve_hips: options.improve_hips,
            improve_heels: options.improve_heels,
        },
    );
    let base = PolyMesh::new(skin.vertices.clone(), skin_faces.to_vec());
    #[cfg(test)]
    let clock = std::time::Instant::now();
    #[cfg(test)]
    eprintln!("voxel start {}", skin.vertices.len());
    let (voxel_mesh, remesh) = voxelize_sharp(&base, options.resolution)?;
    #[cfg(test)]
    eprintln!("sharp {} {:?}", voxel_mesh.vertices.len(), clock.elapsed());
    let mut vox = run_heat_and_improve(&voxel_mesh, &prepared, options, twist_inputs)?;
    #[cfg(test)]
    eprintln!("heat+improve {:?}", clock.elapsed());
    let voxelized_pre_clean = vox.clone();
    transfer_vgroup_weights(
        &voxelized_pre_clean,
        &voxel_mesh.faces,
        &mut skin,
        VertMapping::PolyInterpNearest,
    )?;
    // ARP 14703–14707：active 切回原 skin，但体素化网格仍选中，
    // vertex_group_clean 会同时清理两个对象。
    vertex_group_clean(&mut skin, CLEAN_LIMIT, false);
    vertex_group_clean(&mut vox, CLEAN_LIMIT, false);
    let skin_pre_fix = skin.clone();
    let fixed_vertices = fix_missing_weights(&mut skin, skin_edges);
    #[cfg(test)]
    eprintln!("transfer+fix {:?}", clock.elapsed());
    Ok(BindVoxelsResult {
        skin,
        skin_pre_fix,
        voxelized_pre_clean,
        voxelized: vox,
        voxelized_faces: voxel_mesh.faces,
        remesh,
        fixed_vertices,
    })
}
