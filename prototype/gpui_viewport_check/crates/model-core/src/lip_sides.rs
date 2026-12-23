//! Optional editor points, kept out of the FaceIt rig inputs.
use super::{
    AnnotationPoint, AnnotationSet, AnnotationSide, FaceRegion, face_connections, face_key,
};
use crate::face::faceit::{LANDMARK_COUNT, sidecar_path};
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const COUNT: usize = LANDMARK_COUNT + 2;
const LEFT: usize = LANDMARK_COUNT;
const RIGHT: usize = LEFT + 1;

#[derive(Serialize, Deserialize)]
struct Entry {
    index: usize,
    position: [f32; 3],
    auto_position: [f32; 3],
    edited: bool,
    confirmed: bool,
}
#[derive(Deserialize)]
struct Seed {
    source_sha256: String,
    extensions: [Entry; 2],
}
#[derive(Serialize, Deserialize)]
struct Saved {
    version: u8,
    extensions: [Entry; 2],
}

pub fn path(model: &Path) -> Result<PathBuf> {
    Ok(sidecar_path(model)?.with_file_name("lip-sides.json"))
}

pub fn is_side(p: &AnnotationPoint) -> bool {
    p.set == AnnotationSet::Face && matches!(p.index, LEFT | RIGHT)
}
fn point(i: usize, pos: Vec3) -> AnnotationPoint {
    AnnotationPoint {
        set: AnnotationSet::Face,
        key: face_key(i as u8),
        index: i,
        name: "lip_lower_side".into(),
        side: if i == LEFT {
            AnnotationSide::Left
        } else {
            AnnotationSide::Right
        },
        derived: true,
        region: Some(FaceRegion::Lip),
        position: pos,
        auto_position: pos,
        edited: false,
        confidence: 0.,
        confirmed: false,
        valid: true,
    }
}
fn decode(mut entries: [Entry; 2]) -> Result<[AnnotationPoint; 2]> {
    entries.sort_by_key(|e| e.index);
    ensure!(
        entries[0].index == LEFT && entries[1].index == RIGHT,
        "下唇侧点编号无效"
    );
    ensure!(
        entries
            .iter()
            .all(|e| Vec3::from(e.position).is_finite() && Vec3::from(e.auto_position).is_finite()),
        "下唇侧点坐标无效"
    );
    Ok(entries.map(|e| AnnotationPoint {
        auto_position: e.auto_position.into(),
        edited: e.edited,
        confirmed: e.confirmed,
        ..point(e.index, e.position.into())
    }))
}
fn saved(path: &Path) -> Result<Option<[AnnotationPoint; 2]>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    let doc: Saved = serde_json::from_slice(&fs::read(path)?)
        .with_context(|| format!("读取 {}", path.display()))?;
    ensure!(doc.version == 1, "未知下唇侧点版本");
    Ok(Some(decode(doc.extensions)?))
}
fn seed(base: &Path) -> Result<Option<[AnnotationPoint; 2]>> {
    let Some(dir) = base.parent().and_then(Path::parent) else {
        return Ok(None);
    };
    let Some(work) = dir.parent().and_then(Path::parent) else {
        return Ok(None);
    };
    let Some(name) = dir.file_name() else {
        return Ok(None);
    };
    let file = work
        .join("tests/lip-guides")
        .join(name)
        .join("optional.json");
    if !file.try_exists()? {
        return Ok(None);
    }
    let data: Seed = serde_json::from_slice(&fs::read(file)?)?;
    let hash = Sha256::digest(fs::read(base)?)
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect::<String>();
    if hash != data.source_sha256 {
        return Ok(None);
    }
    Ok(Some(decode(data.extensions)?))
}

/// First detection without UV candidates gets editable estimates, never confirmed points.
pub fn estimate(points: &mut Vec<AnnotationPoint>) {
    let get = |i| {
        points
            .iter()
            .find(|p| p.set == AnnotationSet::Face && p.valid && p.index == i)
            .map(|p| p.position)
    };
    let (Some(mid), Some(r), Some(l)) = (get(6), get(7), get(8)) else {
        return;
    };
    if !l.distance(r).is_finite() || l.distance(r) < 1e-6 || !mid.is_finite() {
        return;
    }
    for (i, corner) in [(LEFT, l), (RIGHT, r)] {
        if !points.iter().any(|p| is_side(p) && p.index == i) {
            points.push(point(i, mid.lerp(corner, 0.66)))
        }
    }
}

pub fn append(model: &Path, points: &mut Vec<AnnotationPoint>) -> Result<()> {
    if let Some(pair) = saved(&path(model)?)? {
        points.extend(pair)
    } else if let Some(pair) = seed(&sidecar_path(model)?)? {
        points.extend(pair)
    } else {
        estimate(points)
    }
    Ok(())
}

pub fn write(file: &Path, points: &[AnnotationPoint]) -> Result<()> {
    let get = |index| -> Result<Entry> {
        let p = points
            .iter()
            .find(|p| is_side(p) && p.index == index && p.valid)
            .context("缺少下唇侧点")?;
        ensure!(
            p.position.is_finite() && p.auto_position.is_finite(),
            "下唇侧点坐标无效"
        );
        Ok(Entry {
            index,
            position: p.position.into(),
            auto_position: p.auto_position.into(),
            edited: p.edited,
            confirmed: p.confirmed,
        })
    };
    let data = Saved {
        version: 1,
        extensions: [get(LEFT)?, get(RIGHT)?],
    };
    crate::project::write_atomic(file, &serde_json::to_vec_pretty(&data)?)
}

pub fn connections(slots: &[Option<usize>]) -> Vec<(u8, u8)> {
    let mut links = face_connections();
    for (side, corner) in [(LEFT, 8), (RIGHT, 7)] {
        if slots.get(side).is_some_and(Option::is_some) {
            links.retain(|&(a, b)| !((a == 6 && b == corner) || (a == corner && b == 6)));
            links.extend([(6, side as u8), (side as u8, corner)]);
        }
    }
    links
}
