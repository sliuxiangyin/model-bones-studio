//! ARP 3.78.46 auto_rig.py 14500–14510. Input is the joined mesh in unit-scale space.
use super::{PolyMesh, RemeshInfo};
use anyhow::{ensure, Context, Result};
#[cfg(arp_openvdb)]
use glam::Vec3;

fn voxel_size(extent: f32, resolution: i32) -> Result<f32> {
    ensure!(
        (3..=12).contains(&resolution) && extent.is_finite() && extent > 0.,
        "invalid VOXEL input"
    );
    let base = match resolution {
        7 => 6,
        9 => 10,
        n => n,
    };
    Ok(((f64::from(extent) * 0.003) / (f64::from(base) / 8.)) as f32)
}

pub(super) fn remesh(source: &PolyMesh, resolution: i32) -> Result<(PolyMesh, RemeshInfo)> {
    let (lo, hi) = source.bounds().context("empty VOXEL input")?;
    let original_dimensions = hi - lo;
    let size = voxel_size(original_dimensions.max_element(), resolution)?;
    let mesh = convert(source, size)?;
    let (a, b) = mesh.bounds().context("empty VOXEL output")?;
    Ok((
        mesh,
        RemeshInfo {
            iterations: 0,
            scale: 1.,
            flood_fill: false,
            valid: [true; 3],
            original_dimensions,
            output_dimensions: b - a,
        },
    ))
}

#[cfg(not(arp_openvdb))]
fn convert(_: &PolyMesh, _: f32) -> Result<PolyMesh> {
    anyhow::bail!("VOXEL 需要构建时设置 ARP_OPENVDB_ROOT 并提供 OpenVDB 与 TBB")
}

#[cfg(arp_openvdb)]
fn convert(source: &PolyMesh, size: f32) -> Result<PolyMesh> {
    type Emit = unsafe extern "C" fn(
        *mut std::ffi::c_void,
        *const [f32; 3],
        usize,
        *const [u32; 4],
        usize,
        *const [u32; 3],
        usize,
    );
    unsafe extern "C" {
        fn arp_vdb(
            xyz: *const [f32; 3],
            n: usize,
            faces: *const [u32; 3],
            m: usize,
            size: f32,
            out: *mut std::ffi::c_void,
            emit: Emit,
        ) -> i32;
    }
    unsafe extern "C" fn emit(
        out: *mut std::ffi::c_void,
        p: *const [f32; 3],
        n: usize,
        q: *const [u32; 4],
        nq: usize,
        t: *const [u32; 3],
        nt: usize,
    ) {
        // SAFETY: bridge calls synchronously with live packed arrays; zero-sized buffers may be null.
        unsafe {
            let mesh = &mut *out.cast::<PolyMesh>();
            mesh.vertices.extend(
                std::slice::from_raw_parts(p, n)
                    .iter()
                    .copied()
                    .map(Vec3::from_array),
            );
            if nq != 0 {
                for &[a, b, c, d] in std::slice::from_raw_parts(q, nq) {
                    mesh.faces.push(vec![a, d, c, b]);
                }
            }
            if nt != 0 {
                for &[a, b, c] in std::slice::from_raw_parts(t, nt) {
                    mesh.faces.push(vec![c, b, a]);
                }
            }
        }
    }
    let vertices: Vec<_> = source.vertices.iter().map(|v| v.to_array()).collect();
    ensure!(
        source.vertices.iter().all(|v| v.is_finite())
            && source
                .faces
                .iter()
                .all(|f| f.len() >= 3 && f.iter().all(|&i| (i as usize) < vertices.len())),
        "invalid VOXEL topology"
    );
    let triangles = source.triangles();
    ensure!(!triangles.is_empty(), "no VOXEL triangles");
    let mut out = PolyMesh::new(vec![], vec![]);
    // SAFETY: the bridge borrows both slices until return and emits only into the unique output.
    let status = unsafe {
        arp_vdb(
            vertices.as_ptr(),
            vertices.len(),
            triangles.as_ptr(),
            triangles.len(),
            size,
            std::ptr::addr_of_mut!(out).cast(),
            emit,
        )
    };
    ensure!(status == 0, "OpenVDB conversion failed ({status})");
    Ok(out)
}

#[cfg(all(test, arp_openvdb))]
#[test]
#[ignore = "requires Blender modifier capture ARP_VDB_CAPTURE"]
fn voxel_matches_blender() -> Result<()> {
    let data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(std::env::var("ARP_VDB_CAPTURE")?)?)?;
    let points = |v: &serde_json::Value| {
        serde_json::from_value::<Vec<[f32; 3]>>(v.clone())
            .unwrap()
            .into_iter()
            .map(Vec3::from_array)
            .collect::<Vec<_>>()
    };
    let mesh = PolyMesh::new(
        points(&data["vertices"]),
        serde_json::from_value(data["triangles"].clone())?,
    );
    let cases = data["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 3);
    for (case, r) in cases.iter().zip([3, 7, 9]) {
        assert_eq!(case["res"], r);
        assert_eq!(voxel_size(2., r)?, case["size"].as_f64().unwrap() as f32);
        let (out, _) = remesh(&mesh, r)?;
        let expected = points(&case["points"]);
        assert_eq!(out.vertices.len(), expected.len());
        let faces: Vec<Vec<u32>> = serde_json::from_value(case["faces"].clone())?;
        assert_eq!(out.faces.len(), faces.len());
        for (i, (a, b)) in out.faces.iter().zip(faces).enumerate() {
            assert_eq!(a, &b, "{r} face {i}");
        }
        let mut peak = 0f32;
        for (p, q) in out.vertices.iter().zip(expected) {
            let d = p.distance(q);
            assert!(d < 1e-6, "{r} {d}");
            peak = peak.max(d);
        }
        eprintln!(
            "VOXEL {r}: {} vertices, {} faces, peak {peak}",
            out.vertices.len(),
            out.faces.len()
        );
    }
    Ok(())
}
