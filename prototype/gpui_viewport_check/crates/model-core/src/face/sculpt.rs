//! Welded SHA-space morph editing. Disk writes are separate from baking.
use super::morph_bake::{MorphSet, VertexDelta};
use anyhow::{Result, ensure};
use glam::Vec3;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[path = "eyelid.rs"]
pub mod eyelid;
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    pub anchors: [usize; 4],
    pub ratio: i32,
    pub bend: Vec<f32>,
}
pub struct Edit {
    pub index: usize,
    pub delta: Vec<Vec3>,
}
pub struct Project {
    pub manual: std::collections::BTreeMap<String, Settings>,
    pub legacy: bool,
    pub calibrated: Vec<usize>,
    pub blink_stages: std::collections::BTreeMap<usize, eyelid::contact::Stages>,
    pub positions: Vec<Vec3>,
    pub faces: Vec<[u32; 3]>,
    edges: Vec<Vec<usize>>,
    pub merged: MorphSet,
    original: MorphSet,
    source: PathBuf,
    signature: u64,
    disk: Option<u64>,
}
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(14695981039346656037u64, |h, b| {
        (h ^ *b as u64).wrapping_mul(1099511628211)
    })
}
fn dense(set: &MorphSet, i: usize) -> Vec<Vec3> {
    let mut result = vec![Vec3::ZERO; set.vertex_count];
    for d in &set.shapes[i].deltas {
        result[d.vertex as usize] = d.delta.into();
    }
    result
}
impl Project {
    pub fn same_revision(&self, b: &Self) -> bool {
        self.source == b.source && self.signature == b.signature && self.disk == b.disk
    }
    pub fn open(source: &Path, positions: Vec<Vec3>, faces: Vec<[u32; 3]>) -> Result<Self> {
        let bytes = fs::read(source)?;
        Self::read(source, positions, faces, bytes, true)
    }
    pub fn blank(source: &Path, positions: Vec<Vec3>, faces: Vec<[u32; 3]>) -> Result<Self> {
        let set = MorphSet {
            source_pose: String::new(),
            source_weights: String::new(),
            vertex_count: positions.len(),
            bone_count: 0,
            threshold: 0.,
            shapes: vec![],
        };
        Self::read(source, positions, faces, serde_json::to_vec(&set)?, false)
    }
    fn read(
        source: &Path,
        positions: Vec<Vec3>,
        faces: Vec<[u32; 3]>,
        bytes: Vec<u8>,
        existing: bool,
    ) -> Result<Self> {
        let mut manual = std::collections::BTreeMap::<String, Settings>::new();
        let mut legacy = false;
        let original: MorphSet = serde_json::from_slice(&bytes)?;
        ensure!(
            original.vertex_count == positions.len(),
            "形态键顶点数不匹配"
        );
        let geometry = positions
            .iter()
            .flat_map(|v| v.to_array())
            .collect::<Vec<_>>();
        let signature = hash(&bytes)
            ^ hash(bytemuck::cast_slice(&geometry)).rotate_left(17)
            ^ hash(bytemuck::cast_slice(&faces)).rotate_left(33);
        let path = source.with_file_name(crate::project::files::SCULPT);
        let file = if existing && path.try_exists()? {
            Some(fs::read(&path)?)
        } else {
            None
        };
        let mut calibrated = vec![];
        let mut blink_stages = std::collections::BTreeMap::<usize, eyelid::contact::Stages>::new();
        let merged = if let Some(data) = &file {
            let value: serde_json::Value = serde_json::from_slice(data)?;
            ensure!(
                value["sculpt_v1"].as_u64() == Some(signature),
                "修形数据与当前网格或烘焙表不匹配：{}",
                path.display()
            );
            if let Some(list) = value.get("calibrated_blinks") {
                calibrated = serde_json::from_value(list.clone())?;
            }
            if let Some(rows) = value.get("blink_stages_v1") {
                blink_stages = serde_json::from_value(rows.clone())?;
                for (&slot, table) in &blink_stages {
                    ensure!(
                        calibrated.contains(&slot)
                            && original
                                .shapes
                                .get(slot)
                                .is_some_and(|s| eyelid::kind(&s.name).is_some())
                            && table.iter().all(|(&i, row)| i < positions.len()
                                && row.iter().flatten().all(|x| x.is_finite())),
                        "眼睑中间形态数据异常"
                    );
                }
            }
            if let Some(m) = value.get("lid_manual_v1") {
                manual = serde_json::from_value(m.clone())?;
            }
            legacy = value
                .get("lid_legacy")
                .and_then(|v| v.as_bool())
                .unwrap_or(value.get("lid_manual_v1").is_none());
            for (name, cfg) in &manual {
                ensure!(
                    eyelid::kind(name).is_some()
                        && original.shapes.iter().any(|s| s.name == *name)
                        && cfg.anchors.iter().all(|&i| i < positions.len())
                        && (3..=21).contains(&cfg.bend.len())
                        && cfg.bend.len() % 2 == 1
                        && (5..=95).contains(&cfg.ratio),
                    "手动眼睑参数异常"
                );
            }
            let set: MorphSet = serde_json::from_value(value)?;
            ensure!(
                set.vertex_count == positions.len()
                    && set
                        .shapes
                        .iter()
                        .map(|s| &s.name)
                        .eq(original.shapes.iter().map(|s| &s.name)),
                "修形表不匹配"
            );
            set
        } else {
            original.clone()
        };
        for shape in original.shapes.iter().chain(&merged.shapes) {
            ensure!(
                shape
                    .deltas
                    .iter()
                    .all(|d| (d.vertex as usize) < positions.len()
                        && Vec3::from(d.delta).is_finite()),
                "无效形态键位移"
            );
        }
        let mut edges = vec![vec![]; positions.len()];
        for tri in &faces {
            let t = tri.map(|i| i as usize);
            for a in t {
                for b in t {
                    if a != b && !edges[a].contains(&b) {
                        edges[a].push(b);
                    }
                }
            }
        }
        Ok(Self {
            manual,
            legacy,
            calibrated,
            blink_stages,
            positions,
            faces,
            edges,
            merged,
            original,
            source: source.into(),
            signature,
            disk: file.as_deref().map(hash),
        })
    }
    pub fn edit(&self, i: usize) -> Edit {
        Edit {
            index: i,
            delta: dense(&self.merged, i),
        }
    }
    pub fn raw(&self, i: usize) -> Vec<Vec3> {
        dense(&self.original, i)
    }
    pub fn relocate(&mut self, path: &Path) {
        self.source = path.to_owned();
    }
    pub fn save_batch(&mut self, edits: &[(usize, &[Vec3])]) -> Result<()> {
        let mut next = self.merged.clone();
        for &(index, delta) in edits {
            ensure!(
                index < next.shapes.len() && delta.len() == self.positions.len(),
                "形态键数据不匹配"
            );
            let shape = &mut next.shapes[index];
            shape.deltas.clear();
            let mut sum = Vec3::ZERO;
            let mut center = Vec3::ZERO;
            let mut max = 0f32;
            for (i, &d) in delta.iter().enumerate() {
                if d == Vec3::ZERO {
                    continue;
                }
                ensure!(d.length().is_finite(), "无效位移");
                sum += d;
                center += self.positions[i];
                max = max.max(d.length());
                shape.deltas.push(VertexDelta {
                    vertex: i as u32,
                    delta: d.to_array(),
                });
            }
            shape.count = shape.deltas.len();
            let n = shape.count.max(1) as f32;
            shape.mean_delta = (sum / n).to_array();
            shape.centroid = (center / n).to_array();
            shape.max_displacement = max;
        }
        let mut value = serde_json::to_value(&next)?;
        value["sculpt_v1"] = self.signature.into();
        value["calibrated_blinks"] = serde_json::to_value(&self.calibrated)?;
        value["blink_stages_v1"] = serde_json::to_value(&self.blink_stages)?;
        value["lid_manual_v1"] = serde_json::to_value(&self.manual)?;
        value["lid_legacy"] = self.legacy.into();
        let data = serde_json::to_vec(&value)?;
        let path = self.source.with_file_name(crate::project::files::SCULPT);
        let tmp = path.with_extension("json.tmp");
        let mut f = fs::File::create_new(&tmp)?;
        let result = (|| -> Result<()> {
            let existing = if path.try_exists()? {
                Some(hash(&fs::read(&path)?))
            } else {
                None
            };
            ensure!(existing == self.disk, "修形文件已变化，请重开");
            f.write_all(&data)?;
            f.sync_all()?;
            drop(f);
            fs::rename(&tmp, &path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result?;
        self.disk = Some(hash(&data));
        self.merged = next;
        Ok(())
    }
}
