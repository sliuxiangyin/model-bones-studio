//! Offline candidate. Writes a new file only. No Blender or preview inputs.
use anyhow::{Context, Result, ensure};
use model_core::{
    face::{
        faceit,
        faceit_weights::{self, WeightInputs},
        jaw_heat,
        jaw_native::annotation_hash,
        jaw_package, rig_fit,
    },
    loader,
};
use std::{fs, io::Write, path::Path};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(
        args.len() == 3 || (args.len() == 5 && args[3] == "--native"),
        "jaw_bind <model.glb> <faceit-landmarks.json> <new-output.json> [--native <faceit-assets>]"
    );
    let model = Path::new(&args[0]);
    let output = Path::new(&args[2]);
    ensure!(!output.try_exists()?, "output exists");
    let loaded = loader::load_glb(model)?;
    let shell = loader::welded_head_shell(&loaded).context("missing head shell")?;
    let v = &shell.mesh.positions;
    let t = &shell.mesh.triangles;
    if args.len() == 5 {
        let source = jaw_package::Source::read(Path::new(&args[1]))?;
        let bytes = source.generate(&shell, Path::new(&args[4]))?;
        #[derive(serde::Deserialize)]
        struct Summary {
            choice: usize,
        }
        let summary: Summary = serde_json::from_slice(&bytes)?;
        let mut file = fs::File::create_new(output)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        println!(
            "{} vertices, 9 pivots, choice {}, 4 levels, sha256 {}",
            v.len(),
            summary.choice,
            annotation_hash(&bytes)
        );
        return Ok(());
    }
    let (landmarks, locators) = jaw_package::landmarks(&fs::read(&args[1])?)?;
    let points: Vec<_> = landmarks.iter().copied().map(Some).collect();
    let rig = rig_fit::place(&points, &locators, &faceit::mirror_pairs())?;
    let heat = jaw_heat::bind(v, t, &rig, &landmarks)?;
    let raw_rig = rig_fit::place_reference_points(&landmarks, &locators)?;
    let raw = jaw_heat::bind(v, t, &raw_rig, &landmarks)?;
    let front_limit = loader::face_front_limit_y(&loaded).unwrap_or(f32::NEG_INFINITY);
    let old = faceit_weights::solve(&WeightInputs {
        rig: &rig,
        positions: v,
        triangles: t,
        mouth_sheet: loaded
            .mouth_sheet
            .as_ref()
            .filter(|_| front_limit.is_finite()),
        label_index: None,
        front_limit,
    })
    .map_err(anyhow::Error::msg)?;
    let baseline: jaw_heat::Weights = old
        .per_vertex
        .iter()
        .map(|row| {
            row.iter()
                .filter(|x| x.weight > 0.)
                .map(|x| (old.palette[x.bone as usize].clone(), x.weight as f64))
                .collect()
        })
        .collect();
    let rest: Vec<_> = v.iter().map(|p| p.to_array()).collect();
    let result = serde_json::json!({"unfiltered":raw,"heat":heat,"baseline":baseline,"rest":rest,"triangles":t});
    fs::File::create_new(output)?.write_all(&serde_json::to_vec(&result)?)?;
    println!(
        "{} vertices, {} faces, {} max influences",
        v.len(),
        t.len(),
        heat.iter().map(Vec::len).max().unwrap_or(0)
    );
    Ok(())
}
