//! Local, native-endian, fixed-width records. Never allocate from file counts.
use super::*;
use crate::skinning::Influence;
use anyhow::ensure;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};

const MAGIC: [u8; 8] = *b"MBIND001";

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Header {
    magic: [u8; 8],
    key: u64,
    vertices: u64,
    hands: [u64; 2],
    gated: u64,
    jaw_band: f32,
    has_jaw: u32,
    checksum: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Row {
    bones: [u16; 4],
    weights: [f32; 4],
}

impl Header {
    fn digest(mut self, rows: &[Row]) -> u64 {
        self.checksum = 0;
        let mut h = DefaultHasher::new();
        h.write(bytemuck::bytes_of(&self));
        h.write(bytemuck::cast_slice(rows));
        h.finish()
    }

    // Endpoints come directly from the skeleton and mouth sheet. Verify that
    // they round-trip before publishing, storing only the rule-specific data.
    fn jaw(&self, input: &BindingInputs<'_>) -> Result<Option<JawRegion>> {
        let bone = input
            .skeleton
            .bone(BoneName::Jaw.as_str())
            .filter(|b| b.deform);
        let Some(jaw) = bone else {
            ensure!(
                self.has_jaw == 0 && self.gated == 0 && self.jaw_band == 0.0,
                "unexpected jaw gate"
            );
            return Ok(None);
        };
        ensure!(self.has_jaw == 1 && self.jaw_band > 0.0, "invalid jaw gate");
        let region = JawRegion {
            condyle: jaw.head,
            chin: jaw.tail,
            mouth_line_z: input.sheet.map(|sheet| {
                let (left, right) = sheet.gap_ends();
                (left.z + right.z) * 0.5
            }),
            band: self.jaw_band,
            gated: self.gated as usize,
        };
        ensure!(
            region.condyle.is_finite()
                && region.chin.is_finite()
                && region.band.is_finite()
                && region.mouth_line_z.is_none_or(f32::is_finite),
            "invalid jaw geometry"
        );
        Ok(Some(region))
    }
}

fn palette<'a>(input: &'a BindingInputs<'_>) -> impl Iterator<Item = &'a str> {
    input
        .skeleton
        .bones
        .iter()
        .filter(|b| b.deform)
        .map(|b| b.name.as_str())
}

pub(super) fn validate_weights(input: &BindingInputs<'_>, weights: &SkinWeights) -> Result<()> {
    ensure!(
        weights.per_vertex.len() == input.mesh.positions.len(),
        "wrong vertex count"
    );
    ensure!(
        weights
            .palette
            .iter()
            .map(String::as_str)
            .eq(palette(input)),
        "wrong deform palette"
    );
    for row in &weights.per_vertex {
        let mut sum = 0.0;
        for (i, inf) in row.iter().enumerate() {
            ensure!(
                (inf.bone as usize) < weights.palette.len(),
                "invalid palette index"
            );
            ensure!((0.0..=1.0).contains(&inf.weight), "invalid weight");
            ensure!(
                i == 0 || inf.weight <= row[i - 1].weight,
                "unordered weights"
            );
            if inf.weight > 0.0 {
                ensure!(
                    !row[..i].iter().any(|a| a.bone == inf.bone),
                    "duplicate influence"
                );
            } else {
                ensure!(inf.bone == 0, "nonempty padding");
            }
            sum += inf.weight;
        }
        ensure!((sum - 1.0).abs() <= 1e-5, "unnormalized weights");
    }
    Ok(())
}

pub(super) fn read(
    path: &Path,
    key: u64,
    input: &BindingInputs<'_>,
    solver: &str,
) -> Result<Binding> {
    let mut file = File::open(path)?;
    let n = input.mesh.positions.len();
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() == (size_of::<Header>() + n * size_of::<Row>()) as u64,
        "wrong cache length"
    );
    let mut header = Header::zeroed();
    file.read_exact(bytemuck::bytes_of_mut(&mut header))?;
    ensure!(
        header.magic == MAGIC && header.key == key && header.vertices == n as u64,
        "stale header"
    );
    ensure!(
        header.gated <= header.vertices
            && header.hands[0]
                .checked_add(header.hands[1])
                .is_some_and(|n| n <= header.vertices),
        "invalid counts"
    );
    let mut rows = vec![Row::zeroed(); n];
    file.read_exact(bytemuck::cast_slice_mut(&mut rows))?;
    ensure!(
        file.read(&mut [0])? == 0 && header.digest(&rows) == header.checksum,
        "bad checksum"
    );
    let weights = SkinWeights {
        solver: solver.to_owned(),
        palette: palette(input).map(str::to_owned).collect(),
        per_vertex: rows
            .iter()
            .map(|r| {
                std::array::from_fn(|i| Influence {
                    bone: r.bones[i],
                    weight: r.weights[i],
                })
            })
            .collect(),
        jaw_region: header.jaw(input)?,
    };
    validate_weights(input, &weights)?;
    Ok((
        weights,
        (header.hands[0] as usize, header.hands[1] as usize),
    ))
}

pub(super) fn publish(
    path: &Path,
    key: u64,
    input: &BindingInputs<'_>,
    (weights, hands): &Binding,
) -> Result<()> {
    validate_weights(input, weights)?;
    let mut header = Header {
        magic: MAGIC,
        key,
        vertices: weights.per_vertex.len() as u64,
        hands: [hands.0 as u64, hands.1 as u64],
        gated: weights.jaw_region.map_or(0, |j| j.gated as u64),
        jaw_band: weights.jaw_region.map_or(0.0, |j| j.band),
        has_jaw: u32::from(weights.jaw_region.is_some()),
        checksum: 0,
    };
    let fields = |j: JawRegion| (j.condyle, j.chin, j.mouth_line_z, j.band, j.gated);
    ensure!(
        header.jaw(input)?.map(fields) == weights.jaw_region.map(fields),
        "jaw rule changed"
    );
    let rows: Vec<Row> = weights
        .per_vertex
        .iter()
        .map(|row| Row {
            bones: row.map(|i| i.bone),
            weights: row.map(|i| i.weight),
        })
        .collect();
    header.checksum = header.digest(&rows);
    fs::create_dir_all(path.parent().context("missing cache directory")?)?;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = File::create_new(&tmp)?;
    let written = file
        .write_all(bytemuck::bytes_of(&header))
        .and_then(|_| file.write_all(bytemuck::cast_slice(&rows)))
        .and_then(|_| file.sync_all());
    drop(file);
    if let Err(error) = written.and_then(|_| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(&tmp);
        return Err(error.into());
    }
    Ok(())
}
