//! Test-only full-row LBS comparison with independent Blender weights and deltas.
use super::RigBind;
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec3};
use std::collections::BTreeSet;

type Row = Vec<(usize, f32)>;
type Sample = (Vec3, Row);

pub(super) struct Audit {
    rows: Vec<Row>,
    seen: BTreeSet<String>,
    scale: f32,
    peak: (f32, String, usize),
    native: Option<std::path::PathBuf>,
    native_peak: (f32, String, usize),
    reference_peak: f32,
    dq: Option<std::path::PathBuf>,
    indices: Vec<usize>,
    frame_count: usize,
}

impl Audit {
    pub(super) fn load(
        path: std::ffi::OsString,
        bind: &RigBind,
        samples: &[Sample],
        scale: f32,
        grid: bool,
    ) -> Result<Self> {
        let (names, mut rows): (Vec<String>, Vec<Row>) =
            serde_json::from_slice(&std::fs::read(path)?)?;
        ensure!(
            rows.len() == samples.len() && names.len() == 68 && scale.is_finite() && scale > 0.
        );
        let indices = names
            .iter()
            .map(|n| bind.bone_index(n).with_context(|| n.clone()))
            .collect::<Result<Vec<_>>>()?;
        ensure!(indices.iter().collect::<BTreeSet<_>>().len() == 68);
        let mut peak = (0_f32, 0);
        for (v, (row, (_, actual))) in rows.iter_mut().zip(samples).enumerate() {
            let sum: f32 = row.iter().map(|x| x.1).sum();
            ensure!(
                sum.is_finite() && sum > 0. && !actual.is_empty(),
                "empty row {v}"
            );
            for (j, w) in row.iter_mut() {
                *j = *indices.get(*j).context("invalid Blender group")?;
                ensure!(*w >= 0.);
                *w /= sum;
            }
            for &(j, _) in row.iter().chain(actual) {
                let weight = |r: &Row| r.iter().filter(|x| x.0 == j).map(|x| x.1).sum::<f32>();
                let d = (weight(row) - weight(actual)).abs();
                ensure!(d.is_finite());
                if d > peak.0 {
                    peak = (d, v);
                }
            }
        }
        if let Some(path) = std::env::var_os("ARP_DQ_AXES") {
            use std::io::Write;
            let mut file = std::fs::File::create_new(path)?;
            for &i in &indices {
                for x in bind.bone_axes(i).to_cols_array() {
                    file.write_all(&x.to_le_bytes())?;
                }
            }
        }
        eprintln!("independent normalized weight peak {peak:?}");
        ensure!(peak.0 <= 1e-5, "weight mismatch {peak:?}");
        Ok(Self {
            rows,
            seen: BTreeSet::new(),
            scale,
            peak: (0., String::new(), 0),
            native: std::env::var_os("ARP_NATIVE_FRAMES").map(Into::into),
            native_peak: (0., String::new(), 0),
            reference_peak: 0.,
            dq: std::env::var_os("ARP_DQ_CAPTURE").map(Into::into),
            indices,
            frame_count: if grid { 239 } else { 191 },
        })
    }

    pub(super) fn frame(&mut self, label: &str, samples: &[Sample], a: &[Mat4], b: &[Mat4]) {
        assert!(self.seen.insert(label.to_owned()), "duplicate {label}");
        if let Some(dir) = &self.dq {
            self.write_dq(dir, label, samples, a, b).unwrap();
        }
        let native = self.native.as_ref().map(|dir| {
            let file = dir.join(format!("{}.bin", label.replace('/', "_")));
            let data = std::fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            assert_eq!(data.len(), 12 * samples.len());
            data
        });
        for (v, ((p, actual), expected)) in samples.iter().zip(&self.rows).enumerate() {
            let lbs = |m: &[Mat4], r: &Row| {
                r.iter()
                    .map(|&(i, w)| m[i].transform_point3(*p) * w)
                    .sum::<Vec3>()
            };
            let got = lbs(a, actual);
            let reference = lbs(b, expected);
            if let Some(data) = &native {
                let xyz = Vec3::from_array(std::array::from_fn(|axis| {
                    let offset = 12 * v + 4 * axis;
                    f32::from_le_bytes(data[offset..offset + 4].try_into().unwrap())
                }));
                assert!(xyz.is_finite());
                self.reference_peak = self.reference_peak.max(reference.distance(xyz));
                let distance = got.distance(xyz);
                if distance > self.native_peak.0 {
                    self.native_peak = (distance, label.to_owned(), v);
                }
            }
            let d = got.distance(reference) / self.scale;
            assert!(d.is_finite(), "{label} {v}");
            if d > self.peak.0 {
                self.peak = (d, label.to_owned(), v);
            }
        }
    }

    fn write_dq(
        &self,
        dir: &std::path::Path,
        label: &str,
        samples: &[Sample],
        a: &[Mat4],
        b: &[Mat4],
    ) -> Result<()> {
        use std::io::Write;
        let n = self.seen.len() - 1;
        if n == 0 {
            let mut out =
                std::io::BufWriter::new(std::fs::File::create_new(dir.join("points.bin"))?);
            for k in [samples.len(), self.indices.len(), self.frame_count] {
                out.write_all(&(k as u32).to_le_bytes())?;
            }
            if self.frame_count == 239 {
                out.write_all(&self.scale.to_le_bytes())?;
            }
            for (p, row) in samples {
                for x in (*p / self.scale).to_array() {
                    out.write_all(&x.to_le_bytes())?;
                }
                out.write_all(&(row.len() as u32).to_le_bytes())?;
                for &(j, w) in row {
                    let slot = self
                        .indices
                        .iter()
                        .position(|&i| i == j)
                        .context("unknown joint")?;
                    out.write_all(&(slot as u32).to_le_bytes())?;
                    out.write_all(&w.to_le_bytes())?;
                }
            }
            out.flush()?;
        }
        let mut motion = std::fs::OpenOptions::new()
            .append(true)
            .create_new(n == 0)
            .open(dir.join("studio.bin"))?;
        let mut frame = std::fs::File::create_new(dir.join(format!("frame-{n}.bin")))?;
        for (matrices, file) in [(a, &mut motion), (b, &mut frame)] {
            let mut file = std::io::BufWriter::new(file);
            for &i in &self.indices {
                let mut m = matrices[i];
                m.w_axis = (m.w_axis.truncate() / self.scale).extend(1.);
                for x in m.to_cols_array() {
                    file.write_all(&x.to_le_bytes())?;
                }
            }
            file.flush()?;
        }
        let native = dir
            .join("native")
            .join(format!("{}.bin", label.replace('/', "_")));
        let coords = std::fs::read(native)?;
        ensure!(coords.len() == samples.len() * 12);
        frame.write_all(&coords)?;
        Ok(())
    }

    pub(super) fn finish(self, capture: &serde_json::Value) {
        let frames = capture["frames"].as_object().unwrap();
        assert_eq!(self.seen.len(), self.frame_count);
        assert_eq!(self.seen, frames.keys().cloned().collect());
        eprintln!(
            "independent LBS {} vertex-frames peak {:?} m",
            self.rows.len() * frames.len(),
            self.peak
        );
        if self.native.is_some() {
            eprintln!(
                "native model peak {:?}, local {}, reference model {}",
                self.native_peak,
                self.native_peak.0 / self.scale,
                self.reference_peak
            );
            assert!(self.reference_peak / self.scale < 0.0001);
            assert!(self.native_peak.0 / self.scale < 0.0001);
            assert!(
                self.native_peak.0 < 0.0001,
                "model-space LBS {:?}",
                self.native_peak
            );
        }
        assert!(self.peak.0 < 0.0001);
    }
}
