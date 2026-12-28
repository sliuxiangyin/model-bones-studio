//! Shared native jaw inputs and package encoding for Studio and jaw_bind.
use super::{
    faceit, jaw_heat,
    jaw_native::{Inputs, annotation_hash},
    pose_bake::{PoseTable, ReanchorContext},
    rig_fit,
    shell::WeldedShell,
};
use anyhow::{Context, Result, ensure};
use glam::{DVec3, Vec3};
use serde::Deserialize;
use std::{fs, path::Path};

#[derive(Deserialize)]
struct Marks {
    landmarks: Vec<Point>,
    iris_left: Option<[f32; 3]>,
    iris_right: Option<[f32; 3]>,
}
#[derive(Deserialize)]
struct Point {
    index: usize,
    position: [f32; 3],
}

pub fn landmarks(bytes: &[u8]) -> Result<(Vec<Vec3>, rig_fit::LocatorInputs)> {
    let marks: Marks = serde_json::from_slice(bytes)?;
    let mut points = vec![None; faceit::LANDMARK_COUNT];
    for point in marks.landmarks {
        let slot = points
            .get_mut(point.index)
            .context("invalid landmark index")?;
        let p = Vec3::from(point.position);
        ensure!(
            slot.is_none() && p.is_finite(),
            "duplicate or invalid landmark"
        );
        *slot = Some(p);
    }
    let locators = rig_fit::LocatorInputs {
        eye_pivot_l: marks.iris_left.map(Vec3::from),
        eye_pivot_r: marks.iris_right.map(Vec3::from),
        ..Default::default()
    };
    Ok((
        points
            .into_iter()
            .collect::<Option<_>>()
            .context("missing landmark")?,
        locators,
    ))
}

#[path = "landmark_migration.rs"]
mod migration;
pub(crate) use migration::draft_points;

/// Validate the same working copy used by face fitting before committing edits.
pub fn validate_face_draft(rows: &[crate::annotation::AnnotationPoint]) -> anyhow::Result<()> {
    draft_points(rows).map(|_| ())
}
pub use migration::{LipMigration, PreviewPose, preview_deform_bones, preview_set};

pub struct Source {
    pub marks: Vec<u8>,
    pub lips: Vec<u8>,
    pub body: Vec<u8>,
}
impl Source {
    pub fn read(path: &Path) -> Result<Self> {
        let dir = path.parent().context("missing annotations")?;
        Ok(Self {
            marks: fs::read(path)?,
            lips: fs::read(dir.join("lip-sides.json"))?,
            body: fs::read(dir.join("body-landmarks.json"))?,
        })
    }
    pub fn hashes(&self) -> [String; 3] {
        [&self.marks, &self.lips, &self.body].map(|data| annotation_hash(data))
    }
    fn lip_positions(&self) -> Result<[DVec3; 2]> {
        let doc: serde_json::Value = serde_json::from_slice(&self.lips)?;
        ensure!(doc["version"] == 1, "invalid lip version");
        let mut pair = [None; 2];
        for pt in doc["extensions"].as_array().context("missing sides")? {
            let index = match pt["index"].as_u64() {
                Some(72) => 0,
                Some(73) => 1,
                _ => anyhow::bail!("unknown side"),
            };
            ensure!(pair[index].is_none(), "duplicate side");
            pair[index] = Some(DVec3::from_array(serde_json::from_value(
                pt["position"].clone(),
            )?));
        }
        Ok([pair[0].context("missing 72")?, pair[1].context("missing 73")?])
    }
    fn extensions(&self) -> Result<([DVec3; 2], f64)> {
        let pair = self.lip_positions()?;
        let body: serde_json::Value = serde_json::from_slice(&self.body)?;
        let head = body["points"]
            .as_array()
            .context("missing body")?
            .iter()
            .find(|p| p["id"] == "head")
            .context("missing head")?;
        Ok((
            pair,
            head["sha_position"][1].as_f64().context("head depth")?,
        ))
    }
    pub fn generate(&self, shell: &WeldedShell, assets: &Path) -> Result<Vec<u8>> {
        let (marks, locators) = landmarks(&self.marks)?;
        let points: Vec<_> = marks.iter().copied().map(Some).collect();
        let rig = rig_fit::place(&points, &locators, &faceit::mirror_pairs())?;
        let (sides, depth) = self.extensions()?;
        let table = PoseTable::load(&assets.join("faceit_def_pose.json"))?;
        let reference = serde_json::from_slice(&fs::read(assets.join("faceit_rig.json"))?)?;
        let context = ReanchorContext::new(&reference, &rig, &rig.similarity)?;
        let mesh = &shell.mesh;
        let start = std::time::Instant::now();
        let heat = jaw_heat::bind(&mesh.positions, &mesh.triangles, &rig, &marks)?;
        let bound = std::time::Instant::now();
        let vectors = |v: &[Vec3]| v.iter().map(|p| p.as_dvec3()).collect::<Vec<_>>();
        let input = Inputs {
            rest: &vectors(&mesh.positions),
            faces: &mesh
                .triangles
                .iter()
                .map(|f| f.map(|i| i as usize))
                .collect::<Vec<_>>(),
            points: &vectors(&marks),
            sides,
            depth,
            rig: &rig,
            context: &context,
            table: &table,
        };
        let b = input.generate(heat)?;
        let solved = std::time::Instant::now();
        let points = |v: &[DVec3]| v.iter().map(|p| p.to_array()).collect::<Vec<_>>();
        let poses = |v: &[Vec<DVec3>]| v.iter().map(|x| points(x)).collect::<Vec<_>>();
        // Serialize directly without a serde_json::Value allocation per coordinate.
        #[derive(serde::Serialize)]
        struct Level {
            percent: u16,
            factors: [f64; 3],
            poses: Vec<Vec<[f64; 3]>>,
        }
        #[derive(serde::Serialize)]
        struct Package<'a> {
            format: &'static str,
            annotation_hashes: [String; 3],
            mapping: &'a [u32],
            rest: Vec<[f64; 3]>,
            original: Vec<[f64; 3]>,
            grid: Vec<[f64; 3]>,
            candidates: Vec<Vec<[f64; 3]>>,
            choice: usize,
            pivot: [f64; 3],
            levels: Vec<Level>,
        }
        let bytes = serde_json::to_vec(&Package {
            format: "rust-jaw-candidate-v1",
            annotation_hashes: self.hashes(),
            mapping: &shell.raw_to_welded,
            rest: points(input.rest),
            original: points(&b.original),
            grid: points(&b.grid),
            candidates: poses(&b.candidates),
            choice: b.choice,
            pivot: b.pivot.to_array(),
            levels: b
                .levels
                .iter()
                .map(|l| Level {
                    percent: l.percent,
                    factors: l.factors,
                    poses: poses(&l.poses),
                })
                .collect(),
        })?;
        eprintln!(
            "[Rust 八点嘴型] 权重 {:?} · 支点与校正 {:?} · 编码 {:?}",
            bound - start,
            solved - bound,
            solved.elapsed()
        );
        Ok(bytes)
    }
}
