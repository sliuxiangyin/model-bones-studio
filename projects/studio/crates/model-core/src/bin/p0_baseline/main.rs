//! Read-only, one fresh process per sample. No GPU, texture decoding or report sink.
mod motion;
mod quality;
use anyhow::{Context, Result, ensure};
use model_core::{loader, pose, skeleton, skinning};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Instant};

#[cfg(windows)]
fn memory() -> Result<Value> {
    // PROCESS_MEMORY_COUNTERS; PeakWorkingSetSize is cumulative, not a sampled maximum.
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        faults: u32,
        peak: usize,
        current: usize,
        rest: [usize; 6],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn K32GetProcessMemoryInfo(
            handle: *mut std::ffi::c_void,
            out: *mut Counters,
            size: u32,
        ) -> i32;
    }
    let mut c = Counters {
        size: std::mem::size_of::<Counters>() as u32,
        ..Default::default()
    };
    // SAFETY: the OS pseudo-handle is valid for this call, c is writable, C layout and size match.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.size) };
    if ok == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(json!({"resident":c.current,"peak_resident":c.peak}))
}
#[cfg(not(windows))]
fn memory() -> Result<Value> {
    Ok(Value::Null)
}

fn checks(r: &skeleton::StructureReport) -> Value {
    let items: Vec<_> = r
        .checks
        .iter()
        .map(|c| json!({"label":c.label,"passed":c.passed,"detail":c.detail,"errors":c.errors}))
        .collect();
    json!({"passed":r.passed_count(),"total":items.len(),"items":items})
}
fn main() -> Result<()> {
    let path = PathBuf::from(std::env::args_os().nth(1).context("expected a GLB path")?);
    let before = memory()?;
    let start = Instant::now();
    let (m, timing) = loader::load_glb_profiled(&path)?;
    let load = start.elapsed();
    let loaded = memory()?;
    ensure!(
        m.weights.per_vertex.len() == m.body_mesh.positions.len(),
        "vertex/weight length mismatch"
    );
    ensure!(
        m.skeleton.character_height.is_finite() && m.skeleton.character_height > 0.,
        "invalid height"
    );
    let audit = Instant::now();
    let mesh = &m.body_mesh;
    let rig = skeleton::check_structure(&m.skeleton, &m.landmarks);
    let weights = skinning::check_weights(&m.weights, mesh, &m.skeleton);
    let quality = quality::measure(&m);
    let bind = pose::RigBind::build(&m.skeleton);
    let (_, legacy, text) = pose::run_probes(&bind, mesh, &m.weights);
    let motion_start = Instant::now();
    let actions = motion::measure(&m)?;
    let action_ms = motion_start.elapsed().as_secs_f64() * 1000.;
    let audit_ms = audit.elapsed().as_secs_f64() * 1000.;
    let end = memory()?;
    let report = json!({"model":path.file_name().unwrap().to_string_lossy(),"solver":m.weights.solver,
        "height":m.skeleton.character_height,"vertices":mesh.positions.len(),"triangles":mesh.triangles.len(),
        "bones":m.skeleton.bones.len(),"deform":m.weights.palette.len(),"hand_note":m.hand_note,
        "edited_body":m.landmarks.iter().filter(|x|x.edited).count(),"confirmed_body":m.landmarks.iter().filter(|x|x.confirmed).count(),
        "timing_ms":{"load":load.as_secs_f64()*1000.,"solve":timing.solve.as_secs_f64()*1000.,"local_rules":timing.local_rules.as_secs_f64()*1000.,"audit":audit_ms,"motions":action_ms},
        "bytes":{"before":before,"loaded":loaded,"audited":end},"structure":checks(&rig),"weight_checks":checks(&weights),
        "legacy_probes":checks(&legacy),"legacy_text":text,"quality":quality,"actions":actions});
    println!("{}", serde_json::to_string(&report)?);
    Ok(())
}
