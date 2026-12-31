//! Blender 5.2.3 Remesh 修改器的 SHARP 分支（vendored `intern/dualcon`）。
//! 参数与 `source/blender/modifiers/intern/MOD_remesh.cc` 一致；VOXEL 分支待补。

use super::poly_mesh::PolyMesh;
use anyhow::{Result, ensure};
use glam::Vec3;
use std::ffi::c_void;

unsafe extern "C" {
    fn mbs_dualcon_run(
        coords: *const f32,
        nverts: i32,
        tris: *const u32,
        ntris: i32,
        bounds_min: *const f32,
        bounds_max: *const f32,
        mode: i32,
        flags: i32,
        threshold: f32,
        hermite_num: f32,
        scale: f32,
        depth: i32,
    ) -> *mut c_void;
    fn mbs_dualcon_vert_count(handle: *const c_void) -> i32;
    fn mbs_dualcon_quad_count(handle: *const c_void) -> i32;
    fn mbs_dualcon_copy_verts(handle: *const c_void, dst: *mut f32);
    fn mbs_dualcon_copy_quads(handle: *const c_void, dst: *mut i32);
    fn mbs_dualcon_free(handle: *mut c_void);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DualConMode {
    Centroid = 0,
    MassPoint = 1,
    SharpFeatures = 2,
}

#[derive(Clone, Debug)]
pub struct SharpRemeshOptions {
    pub depth: i32,
    pub scale: f32,
    pub threshold: f32,
    pub flood_fill: bool,
    pub hermite_num: f32,
}

impl SharpRemeshOptions {
    /// ARP PSEUDO_VOXELS SHARP 初始修改器参数（auto_rig.py 14473–14478）。
    pub fn arp(resolution: i32) -> Self {
        // DNA_modifier_types.h: hermite_num 默认 1.0（RNA sharpness）。
        Self { depth: resolution, scale: 0.95, threshold: 0.82, flood_fill: true, hermite_num: 1.0 }
    }
}

/// `dualcon` 只吃三角形：使用与 Blender `mesh.corner_tris` 等价的三角化输入。
fn run_dualcon(
    mesh: &PolyMesh,
    triangles: &[[u32; 3]],
    options: &SharpRemeshOptions,
    mode: DualConMode,
) -> Result<PolyMesh> {
    ensure!(!mesh.vertices.is_empty() && !triangles.is_empty(), "重网格输入为空");
    let (min, max) = mesh.bounds().expect("非空网格");
    let coords: Vec<f32> = mesh.vertices.iter().flat_map(|v| v.to_array()).collect();
    let tris: Vec<u32> = triangles.iter().flat_map(|t| *t).collect();
    let flags = i32::from(options.flood_fill);
    // Each Octree initialization rewrites the process-wide InternalNode tables (octree.h).
    static DUALCON: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let guard = DUALCON.lock().map_err(|_| anyhow::anyhow!("dualcon lock poisoned"))?;
    // SAFETY: input arrays stay live for this synchronous call. No concurrent table writer.
    let handle = unsafe {
        mbs_dualcon_run(
            coords.as_ptr(),
            mesh.vertices.len() as i32,
            tris.as_ptr(),
            triangles.len() as i32,
            min.to_array().as_ptr(),
            max.to_array().as_ptr(),
            mode as i32,
            flags,
            options.threshold,
            options.hermite_num,
            options.scale,
            options.depth,
        )
    };
    drop(guard);
    ensure!(!handle.is_null(), "dualcon 未返回结果");
    let (nv, nq) = unsafe { (mbs_dualcon_vert_count(handle), mbs_dualcon_quad_count(handle)) };
    let mut verts = vec![0.0f32; nv as usize * 3];
    let mut quads = vec![0i32; nq as usize * 4];
    unsafe {
        mbs_dualcon_copy_verts(handle, verts.as_mut_ptr());
        mbs_dualcon_copy_quads(handle, quads.as_mut_ptr());
        mbs_dualcon_free(handle);
    }
    if let Some((i, bad)) = quads.iter().enumerate().find(|(_, j)| **j < 0 || **j >= nv) {
        anyhow::bail!("dualcon 输出错误：{nv} 顶点 {nq} 面，面 {} 索引 {bad} 越界", i / 4);
    }
    let vertices = verts.chunks_exact(3).map(|c| Vec3::from_slice(c)).collect();
    let faces = quads
        .chunks_exact(4)
        .map(|q| q.iter().map(|&i| i as u32).collect())
        .collect();
    Ok(PolyMesh { vertices, faces })
}

/// Remesh 修改器 SHARP 模式（MOD_REMESH_SHARP_FEATURES → DUALCON_SHARP_FEATURES）。
pub fn remesh_sharp(
    mesh: &PolyMesh,
    options: &SharpRemeshOptions,
) -> Result<PolyMesh> {
    ensure!(options.scale != 0.0, "Zero scale cannot be solved");
    ensure!((1..=12).contains(&options.depth), "octree_depth 越界");
    let triangles = mesh.triangles();
    run_dualcon(mesh, &triangles, options, DualConMode::SharpFeatures)
}
