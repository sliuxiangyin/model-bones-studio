//! Correct posed shell displacements. All coordinates are in the same SHA frame.
use anyhow::Result;
use glam::DVec3;
use model_core::face::lip_eight::Correction;
use serde::Deserialize;
use std::io::{self, Read, Write};

#[derive(Deserialize)]
struct Batch {
    rest: Vec<[f64; 3]>,
    triangles: Vec<[usize; 3]>,
    marks: [[f64; 3]; 8],
    poses: Vec<Vec<[f64; 3]>>,
}
fn main() -> Result<()> {
    let mut bytes = Vec::new();
    io::stdin().read_to_end(&mut bytes)?;
    let input: Batch = serde_json::from_slice(&bytes)?;
    let vecs = |points: Vec<[f64; 3]>| points.into_iter().map(DVec3::from).collect::<Vec<_>>();
    let solver = Correction::new(
        &vecs(input.rest),
        &input.triangles,
        input.marks.map(DVec3::from),
    )?;
    let mut result = Vec::new();
    for pose in input.poses {
        let corrected = solver.correct(&vecs(pose))?;
        result.push(corrected.iter().map(|p| p.to_array()).collect::<Vec<_>>());
    }
    io::stdout()
        .lock()
        .write_all(&serde_json::to_vec(&result)?)?;
    Ok(())
}
