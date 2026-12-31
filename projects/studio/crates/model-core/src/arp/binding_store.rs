//! Cache only solver outputs, before attachment remapping and user edits.
use super::{
    body_export::{BodyBone, BodyExport, bind_voxel_body},
    edit_rig::EditRig,
};
use crate::{loader::FullSkin, project};
use glam::Vec3;
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::Mutex,
};

type Solution = (BodyExport, FullSkin);
type Bone = (String, Option<usize>, [f32; 3], [f32; 3], f32);
#[derive(serde::Serialize, serde::Deserialize)]
struct Saved {
    bones: Vec<Bone>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
    full: FullSkin,
    missing: Vec<String>,
}

static EVENTS: Mutex<VecDeque<(PathBuf, String)>> = Mutex::new(VecDeque::new());
pub fn timing(input: &Path, stage: &str, elapsed: std::time::Duration) {
    let text = format!("性能 · {stage} · {} ms", elapsed.as_millis());
    if std::env::var_os("MBS_LOAD_PROFILE").is_some() {
        println!("[load] {text}");
    }
    report(input, text);
}

pub(crate) fn report(input: &Path, text: impl Into<String>) {
    if let Ok(mut q) = EVENTS.lock() {
        if q.len() >= 64 {
            q.pop_front();
        }
        q.push_back((input.into(), text.into()));
    }
}
pub fn drain() -> Vec<(PathBuf, String)> {
    EVENTS
        .lock()
        .map(|mut q| q.drain(..).collect())
        .unwrap_or_default()
}
fn checksum(data: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    h.write(data);
    h.finish()
}
fn encode(key: u64, export: &BodyExport, full: &FullSkin) -> anyhow::Result<Vec<u8>> {
    let bones: Vec<_> = export
        .bones
        .iter()
        .map(|b| {
            (
                &b.name,
                b.parent,
                b.head.to_array(),
                b.tail.to_array(),
                b.roll,
            )
        })
        .collect();
    let mut bytes = vec![0; 16];
    serde_json::to_writer(
        &mut bytes,
        &serde_json::json!({"bones":bones,"joints":export.joints,"weights":export.weights,"full":full,"missing":export.missing}),
    )?;
    let sum = checksum(&bytes[16..]);
    bytes[..8].copy_from_slice(&key.to_le_bytes());
    bytes[8..16].copy_from_slice(&sum.to_le_bytes());
    Ok(bytes)
}
fn decode(data: &[u8], key: u64, n: usize) -> Option<Solution> {
    let payload = data.get(16..)?;
    if data[..8] != key.to_le_bytes() || data[8..16] != checksum(payload).to_le_bytes() {
        return None;
    }
    let s: Saved = serde_json::from_slice(payload).ok()?;
    let count = s.bones.len();
    if count == 0
        || s.joints.len() != n
        || s.weights.len() != n
        || s.bones.iter().any(|b| b.1.is_some_and(|p| p >= count))
        || s.joints.iter().flatten().any(|&j| j as usize >= count)
        || s.weights
            .iter()
            .flatten()
            .any(|w| !(0.0..=1.00001).contains(w))
        || s.full.iter().any(|(&i, row)| {
            i >= n
                || row
                    .iter()
                    .any(|&(j, w)| j >= count || !(0.0..=1.00001).contains(&w))
        })
    {
        return None;
    }
    let bones = s
        .bones
        .into_iter()
        .map(|(name, parent, h, t, roll)| BodyBone {
            name,
            parent,
            head: h.into(),
            tail: t.into(),
            roll,
        })
        .collect();
    Some((
        BodyExport {
            bones,
            joints: s.joints,
            weights: s.weights,
            missing: s.missing,
        },
        s.full,
    ))
}

pub(super) fn solve(
    input: &Path,
    labels: &[crate::loader::BodyRegion],
    rig: &mut EditRig,
    scale: f32,
    points: &[Vec3],
    faces: &[[u32; 3]],
    offsets: &[usize],
    resolution: i32,
    force: bool,
) -> anyhow::Result<Solution> {
    let requested = std::env::var("MBS_LOCAL_HAND_BIND").as_deref() == Ok("1");
    // Compare against a depth-7 baseline without changing saved plans or production settings.
    let depth7_probe = cfg!(test)
        && resolution == 7
        && std::env::var("MBS_TEST_LOCAL_HAND_DEPTH7").as_deref() == Ok("1");
    let local = requested && (resolution == 8 || depth7_probe);
    if requested && (!local || offsets.first() != Some(&labels.len())) {
        eprintln!(
            "ARP local hand skipped: resolution={resolution}, labels={}, body={:?}",
            labels.len(), offsets.first()
        );
    }
    let regions = local.then_some(labels);
    if (local && depth7_probe) || std::env::var_os("ARP_VOXEL_DUMP").is_some() {
        return bind_voxel_body(rig, scale, points, faces, offsets, resolution, regions);
    }
    let mut h = DefaultHasher::new();
    // Bump when changing solver semantics. Include all fitted bones, B-Bone properties and joined mesh order.
    ("arp-voxel-v5-dq-order", scale.to_bits(), resolution, offsets, faces).hash(&mut h);
    if local {
        ("local-long-v1", labels).hash(&mut h);
    }
    for p in points {
        p.to_array().map(f32::to_bits).hash(&mut h);
    }
    format!("{:?}", rig.bones()).hash(&mut h);
    let key = h.finish();
    let file = if local {
        "arp-local-long-v1.bin"
    } else {
        "arp-voxel-v1.bin"
    };
    let path = project::data_path(input, project::Group::Cache, file)?;
    if !force
        && let Ok(bytes) = std::fs::read(&path)
        && let Some(solution) = decode(&bytes, key, points.len())
    {
        report(input, "已复用 ARP 骨架及蒙皮权重");
        return Ok(solution);
    }
    report(input, "正在计算 ARP 蒙皮权重");
    let out = bind_voxel_body(rig, scale, points, faces, offsets, resolution, regions)?;
    if let Err(e) = encode(key, &out.0, &out.1).and_then(|b| project::write_atomic(&path, &b)) {
        report(input, format!("缓存写入失败：{e}"));
    } else {
        report(input, "ARP 蒙皮权重已缓存");
    }
    Ok(out)
}
#[test]
fn cache_invalidates_on_change() {
    let export = BodyExport {
        bones: vec![BodyBone {
            name: String::from("test"),
            parent: None,
            head: Vec3::ZERO,
            tail: Vec3::Z,
            roll: 0.,
        }],
        joints: vec![[0; 4]],
        weights: vec![[1., 0., 0., 0.]],
        missing: vec![],
    };
    let mut bytes = encode(7, &export, &FullSkin::new()).unwrap();
    assert_eq!(decode(&bytes, 7, 1).unwrap().0.weights, export.weights);
    assert!(decode(&bytes, 8, 1).is_none());
    assert!(decode(&bytes, 7, 2).is_none());
    bytes[17] ^= 1;
    assert!(decode(&bytes, 7, 1).is_none());
}
