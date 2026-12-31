use anyhow::{Context, Result, ensure};
use glam::{Mat3, Mat4};
use model_core::pose::RigBind;
use std::{fs, path::Path};

pub(super) struct BoneCheck {
    indices: Vec<usize>,
    rest: Vec<Mat4>,
    frames: Vec<(String, Vec<Mat4>)>,
}

fn matrices(values: &str, count: usize, scale: f32) -> Result<Vec<Mat4>> {
    let values = values
        .split_whitespace()
        .map(str::parse::<f32>)
        .collect::<Result<Vec<_>, _>>()?;
    ensure!(values.len() == count * 16);
    ensure!(values.iter().all(|v| v.is_finite()));
    Ok(values
        .chunks_exact(16)
        .map(|row| {
            let mut matrix = Mat4::from_cols_array(row.try_into().unwrap()).transpose();
            matrix.w_axis = (matrix.w_axis.truncate() * scale).extend(1.0);
            matrix
        })
        .collect())
}

impl BoneCheck {
    pub(super) fn load(path: &Path, bind: &RigBind, frame_count: usize) -> Result<Self> {
        let text = fs::read_to_string(path.join("bone-matrices.txt"))?;
        let mut lines = text.lines();
        let mut header = lines
            .next()
            .context("missing bone header")?
            .split_whitespace();
        let scale: f32 = header.next().context("missing armature scale")?.parse()?;
        ensure!(scale.is_finite() && scale > 0.0);
        let names = header.collect::<Vec<_>>();
        ensure!(matches!(names.len(), 30 | 68) && names.windows(2).all(|p| p[0] < p[1]));
        let indices = names
            .iter()
            .map(|name| {
                bind.bone_index(name)
                    .with_context(|| format!("missing {name}"))
            })
            .collect::<Result<Vec<_>>>()?;
        let rest = matrices(
            lines.next().context("missing rest matrices")?,
            indices.len(),
            scale,
        )?;
        for (&index, matrix) in indices.iter().zip(&rest) {
            ensure!(
                bind.bone_head(index).distance(matrix.w_axis.truncate()) < 1e-4,
                "{} rest head",
                bind.names[index]
            );
        }
        let frames = lines
            .map(|line| {
                let (label, values) = line.split_once(' ').context("missing pose matrices")?;
                Ok((label.to_owned(), matrices(values, indices.len(), scale)?))
            })
            .collect::<Result<Vec<_>>>()?;
        ensure!(frames.len() == frame_count);
        Ok(Self {
            indices,
            rest,
            frames,
        })
    }

    pub(super) fn compare(
        &self,
        frame: usize,
        label: &str,
        bind: &RigBind,
        joints: &[Mat4],
    ) -> Result<()> {
        let (reference_label, reference) = &self.frames[frame];
        ensure!(reference_label == label);
        let mut head_peak = (0.0_f32, "");
        let mut axis_peak = (0.0_f32, "");
        for ((&index, rest), expected) in self.indices.iter().zip(&self.rest).zip(reference) {
            let name = bind.names[index].as_str();
            let actual_head = joints[index].transform_point3(bind.bone_head(index));
            let head_error = actual_head.distance(expected.w_axis.truncate());
            let actual = Mat3::from_mat4(joints[index] * rest);
            let axes_error = (actual - Mat3::from_mat4(*expected))
                .to_cols_array()
                .into_iter()
                .map(f32::abs)
                .fold(0.0, f32::max);
            ensure!(
                head_error.is_finite() && axes_error.is_finite(),
                "{label} {name}"
            );
            if head_error > head_peak.0 {
                head_peak = (head_error, name);
            }
            if axes_error > axis_peak.0 {
                axis_peak = (axes_error, name);
            }
        }
        eprintln!(
            "{label}: {} bones, head {head_peak:?} m, axes {axis_peak:?}",
            self.indices.len()
        );
        ensure!(
            head_peak.0 < 1e-4 && axis_peak.0 < 5e-4,
            "{label} bone mismatch"
        );
        Ok(())
    }
}
