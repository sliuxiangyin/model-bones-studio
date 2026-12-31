//! Independent, unbound scene. Label 0 is unknown, 1..=15 follow BodyRegion::ROWS.
use super::{BodyRegion, MeshPart, SceneInput, glb_point_to_sha, read_scene};
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
};

/// 仅给可通过手动选择身体或修改分区解决的加载错误添加此上下文。
#[derive(Debug)]
pub struct NeedsPartition;

impl std::fmt::Display for NeedsPartition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("请确认身体分区")
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Ring {
    pub center: [f32; 3],
    pub normal: [f32; 3],
    pub radii: [f32; 2],
    pub label: u8,
}
impl Ring {
    pub fn axes(&self) -> (Vec3, Vec3, Vec3) {
        let n = Vec3::from_array(self.normal).normalize_or_zero();
        let u = n
            .cross(if n.y.abs() < 0.95 { Vec3::Y } else { Vec3::Z })
            .normalize_or_zero();
        (u, n.cross(u), n)
    }
    pub fn mirror(&self, x: f32) -> Self {
        let mut r = self.clone();
        r.center[0] = 2. * x - r.center[0];
        r.normal[0] *= -1.;
        r.label = mirror_label(r.label);
        r
    }
}
#[path = "fence.rs"]
mod fence;
#[path = "ring_direction.rs"]
mod ring_direction;
#[path = "ring_fit.rs"]
mod ring_fit;
pub fn mirror_label(v: u8) -> u8 {
    match v {
        4..=6 | 10..=12 => v + 3,
        7..=9 | 13..=15 => v - 3,
        _ => v,
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Record {
    signature: u64,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub source: Source,
    #[serde(default)]
    pub algorithm_version: u32,
    pub body: Vec<bool>,
    pub labels: Vec<u8>,
    pub rings: Vec<Ring>,
    pub symmetry: f32,
}
#[derive(Default, Serialize, Deserialize)]
struct File {
    version: u32,
    confirmed: Option<Record>,
    draft: Option<Record>,
}
fn location(path: &Path) -> Result<PathBuf> {
    Ok(crate::project::paths_for(path)?
        .dir()
        .join("segmentation/manifest.json"))
}
fn read(path: &Path) -> Result<File> {
    let p = location(path)?;
    if !p.try_exists()? {
        return Ok(File {
            version: 1,
            ..Default::default()
        });
    }
    let f: File = serde_json::from_slice(&fs::read(&p)?).context("分区记录损坏，请检查工程备份")?;
    ensure!(f.version == 1, "分区格式版本不兼容");
    Ok(f)
}
// 仅在确认 JSON 无法解析时重试自动识别。I/O 错误和未知版本必须原样上报。
fn recoverable_read(path: &Path, backup: bool) -> Result<File> {
    match read(path) {
        Err(error) if error.is::<serde_json::Error>() => {
            if backup {
                let original = location(path)?;
                let bytes = fs::read(&original)?;
                ensure!(
                    serde_json::from_slice::<File>(&bytes).is_err(),
                    "分区已更新，请重新打开模型"
                );
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_nanos();
                let copy = original
                    .with_file_name("backups")
                    .join(format!("manifest-{stamp}.json"));
                crate::project::write_atomic(&copy, &bytes).context("备份损坏分区失败")?;
                crate::arp::binding_store::report(
                    path,
                    format!("分区读取失败，原文件已备份到 {}", copy.display()),
                );
            }
            Ok(File {
                version: 1,
                ..Default::default()
            })
        }
        result => result,
    }
}
pub(super) fn confirmed(path: &Path) -> Result<Option<Record>> {
    Ok(recoverable_read(path, false)?.confirmed)
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Automatic,
    #[default]
    Manual,
}

// Serialize read-modify-write operations within the project's process lock.
static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) fn initialize(
    path: &Path,
    signature: u64,
    parts: &[MeshPart],
    vertex_count: usize,
    regions: &[BodyRegion],
) -> Result<()> {
    let mut labels = vec![0; vertex_count];
    let mut iter = regions.iter();
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for part in parts.iter().filter(|p| p.is_body) {
        min = min.min(part.min.x);
        max = max.max(part.max.x);
        for label in &mut labels[part.vertex_start..part.vertex_start + part.vertex_count] {
            let region = iter.next().context("自动分区顶点不足")?;
            *label = region.bit().trailing_zeros() as u8 + 1;
        }
    }
    ensure!(iter.next().is_none() && min <= max, "自动分区与主体不匹配");
    let _guard = WRITE
        .lock()
        .map_err(|_| anyhow::anyhow!("分区写入锁异常"))?;
    let mut file = recoverable_read(path, true)?;
    if let Some(active) = &file.confirmed {
        ensure!(
            active.signature == signature
                && active.labels == labels
                && active
                    .body
                    .iter()
                    .copied()
                    .eq(parts.iter().map(|p| p.is_body)),
            "分区在载入时已更新，请重新打开模型"
        );
        return Ok(());
    }
    // A pre-existing, unpublished draft must remain editable after initialization.
    if let Some(draft) = &mut file.draft {
        draft.revision = 1;
    }
    file.confirmed = Some(Record {
        signature,
        revision: 1,
        source: Source::Automatic,
        algorithm_version: 1,
        body: parts.iter().map(|p| p.is_body).collect(),
        labels,
        rings: Vec::new(),
        symmetry: (min + max) * 0.5,
    });
    crate::project::write_atomic(&location(path)?, &serde_json::to_vec(&file)?)
}

pub(super) fn signature(scene: &SceneInput) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for p in &scene.parts {
        (p.source_node, p.primitive, p.vertex_count, p.index_count).hash(&mut h);
    }
    for v in &scene.vertices {
        v.position.map(f32::to_bits).hash(&mut h);
    }
    scene.indices.hash(&mut h);
    h.finish()
}
impl Record {
    /// Back up the exact live weights (including unsaved brush strokes) before publishing.
    pub fn publish(
        &self,
        path: &Path,
        slots: &[([u32; 4], [f32; 4])],
        bones: &[String],
        ranges: &[(usize, usize)],
    ) -> Result<()> {
        self.validate(&read_scene(path, false)?, true)?;
        let _guard = WRITE
            .lock()
            .map_err(|_| anyhow::anyhow!("分区写入锁异常"))?;
        let previous = recoverable_read(path, true)?;
        let revision = previous.confirmed.as_ref().map_or(0, |r| r.revision);
        ensure!(
            revision == self.revision,
            "分区已更新，请重新打开分区编辑器"
        );
        let mut active = self.clone();
        active.revision = revision.checked_add(1).context("分区版本溢出")?;
        active.source = Source::Manual;
        let dir = crate::project::paths_for(path)?
            .dir()
            .join("segmentation/backups");
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let backup = dir.join(format!("binding-{stamp}.json"));
        crate::project::write_atomic(
            &backup,
            &serde_json::to_vec(&(previous, bones, ranges, slots))?,
        )?;
        let next = File {
            version: 1,
            confirmed: Some(active),
            draft: None,
        };
        crate::project::write_atomic(&location(path)?, &serde_json::to_vec(&next)?)
    }

    pub(super) fn validate(&self, scene: &SceneInput, complete: bool) -> Result<()> {
        ensure!(
            self.signature == signature(scene)
                && self.body.len() == scene.parts.len()
                && self.labels.len() == scene.vertices.len(),
            "模型网格发生变化，请重新确认身体分区"
        );
        ensure!(
            self.labels.iter().all(|&v| v <= 15)
                && self.rings.iter().all(|r| (1..=15).contains(&r.label)
                    && r.radii.iter().all(|&x| x > 0.)
                    && Vec3::from_array(r.normal).length_squared() > 0.5),
            "分区参数无效"
        );
        if complete {
            let mut valid = false;
            let mut lo = f32::INFINITY;
            let mut hi = f32::NEG_INFINITY;
            for (p, &selected) in scene.parts.iter().zip(&self.body) {
                if !selected {
                    continue;
                }
                let range = p.vertex_start..p.vertex_start + p.vertex_count;
                ensure!(!self.labels[range.clone()].contains(&0), "仍有未分区顶点");
                for v in &scene.vertices[range] {
                    lo = lo.min(v.position[1]);
                    hi = hi.max(v.position[1]);
                }
                for t in scene.indices[p.index_start..p.index_start + p.index_count].chunks_exact(3)
                {
                    let [a, b, c] = [t[0], t[1], t[2]]
                        .map(|i| Vec3::from_array(scene.vertices[i as usize].position));
                    if (b - a).cross(c - a).length_squared() > 0. {
                        valid = true;
                        break;
                    }
                }
            }
            ensure!(valid && hi - lo > 1e-5, "请先选择有效身体网格");
        }
        Ok(())
    }
    pub(super) fn selected_labels(&self, parts: &[MeshPart]) -> Vec<BodyRegion> {
        parts
            .iter()
            .filter(|p| p.is_body)
            .flat_map(|p| {
                self.labels[p.vertex_start..p.vertex_start + p.vertex_count]
                    .iter()
                    .map(|&v| BodyRegion::ROWS[v as usize - 1].0)
            })
            .collect()
    }
}
#[derive(Clone)]
pub struct Editor {
    pub path: PathBuf,
    pub points: Vec<Vec3>,
    pub indices: Vec<u32>,
    pub parts: Vec<MeshPart>,
    pub record: Record,
    pub note: String,
    edges: Vec<Vec<usize>>,
    pub owner: Vec<usize>,
}
impl Editor {
    pub fn open(path: &Path, force: bool) -> Result<Option<Self>> {
        let scene = read_scene(path, false)?;
        let file = recoverable_read(path, false)?;
        let saved = file.draft.as_ref().or(file.confirmed.as_ref());
        let valid = saved.is_some_and(|r| r.validate(&scene, file.draft.is_none()).is_ok());
        if valid && !force && file.draft.is_none() {
            return Ok(None);
        }
        let points: Vec<_> = scene
            .vertices
            .iter()
            .map(|v| glb_point_to_sha(Vec3::from_array(v.position)))
            .collect();
        let mut owner = vec![0; points.len()];
        let mut edges = vec![Vec::new(); points.len()];
        for (i, p) in scene.parts.iter().enumerate() {
            let range = p.vertex_start..p.vertex_start + p.vertex_count;
            owner[range.clone()].fill(i);
            // Traverse UV splits in the temporary editing graph only. Never join parts.
            let mut seams = std::collections::HashMap::<_, usize>::new();
            for k in range.clone() {
                let key = points[k]
                    .to_array()
                    .map(|x| if x == 0. { 0 } else { x.to_bits() });
                if let Some(j) = seams.insert(key, k) {
                    edges[k].push(j);
                    edges[j].push(k);
                }
            }
            for t in scene.indices[p.index_start..p.index_start + p.index_count].chunks_exact(3) {
                for j in 0..3 {
                    let (a, b) = (t[j] as usize, t[(j + 1) % 3] as usize);
                    ensure!(range.contains(&a) && range.contains(&b), "网格索引越界");
                    edges[a].push(b);
                    edges[b].push(a);
                }
            }
        }
        let note = if !valid && saved.is_some() {
            "网格已变化，旧分区未套用"
        } else if file.draft.is_some() {
            "已恢复草稿"
        } else {
            "在对象列表勾选身体，选择区域后开启笔刷"
        };
        let record = if valid {
            saved.unwrap().clone()
        } else {
            Record {
                signature: signature(&scene),
                source: Source::Manual,
                algorithm_version: 0,
                revision: file.confirmed.as_ref().map_or(0, |r| r.revision),
                body: vec![false; scene.parts.len()],
                labels: vec![0; points.len()],
                rings: vec![],
                symmetry: 0.,
            }
        };
        Ok(Some(Self {
            path: path.into(),
            points,
            indices: scene.indices,
            parts: scene.parts,
            record,
            note: note.into(),
            edges,
            owner,
        }))
    }
    pub fn save(&self, confirm: bool) -> Result<()> {
        if confirm {
            return self.record.publish(&self.path, &[], &[], &[]);
        }
        self.record
            .validate(&read_scene(&self.path, false)?, false)?;
        let _guard = WRITE
            .lock()
            .map_err(|_| anyhow::anyhow!("分区写入锁异常"))?;
        let mut f = read(&self.path)?;
        ensure!(
            self.record.revision == f.confirmed.as_ref().map_or(0, |r| r.revision),
            "分区已更新，请重新打开分区编辑器"
        );
        f.draft = Some(self.record.clone());
        crate::project::write_atomic(&location(&self.path)?, &serde_json::to_vec(&f)?)
    }
    pub fn selected(&self, i: usize) -> bool {
        self.record.body[self.owner[i]]
    }
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let any = self.record.body.contains(&true);
        self.points
            .iter()
            .enumerate()
            .filter(|(i, _)| !any || self.selected(*i))
            .fold(
                (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                |(a, b), (_, &p)| (a.min(p), b.max(p)),
            )
    }
    pub fn nearest(&self, p: Vec3) -> Option<usize> {
        (0..self.points.len())
            .filter(|&i| self.selected(i))
            .min_by_key(|&i| self.points[i].distance_squared(p).to_bits())
    }
    /// Only block real mesh edges that cross the finite disk. Reject a bypass around the cut.
    pub fn cut(&self, ring: &Ring, seed: usize) -> Result<Vec<usize>> {
        ensure!(
            seed < self.points.len() && self.selected(seed),
            "请点击身体表面"
        );
        let (u, v, n) = ring.axes();
        let c = Vec3::from_array(ring.center);
        let mut seen = vec![false; self.points.len()];
        let mut stack = vec![seed];
        seen[seed] = true;
        let mut far = Vec::new();
        let mut out = Vec::new();
        while let Some(i) = stack.pop() {
            out.push(i);
            let a = self.points[i] - c;
            let da = a.dot(n);
            for &j in &self.edges[i] {
                let b = self.points[j] - c;
                let db = b.dot(n);
                if (da >= 0.) != (db >= 0.) {
                    let q = a.lerp(b, da / (da - db));
                    if (q.dot(u) / ring.radii[0]).powi(2) + (q.dot(v) / ring.radii[1]).powi(2) <= 1.
                    {
                        far.push(j);
                        continue;
                    }
                }
                if !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        ensure!(
            !far.is_empty() && far.iter().all(|&i| !seen[i]),
            "分割环未闭合，请增大半径或移动截面"
        );
        Ok(out)
    }
    pub fn component(&self, seed: usize) -> Vec<usize> {
        let mut ids = Vec::new();
        let mut seen = vec![false; self.points.len()];
        let mut todo = vec![seed];
        while let Some(i) = todo.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            ids.push(i);
            todo.extend_from_slice(&self.edges[i]);
        }
        ids
    }
    pub fn fill_component(&mut self, seed: usize, label: u8) {
        if seed >= self.points.len() || !self.selected(seed) || label > 15 {
            return;
        }
        for i in self.component(seed) {
            self.record.labels[i] = label;
        }
    }
    pub fn suggest(&mut self) {
        self.record.labels = self.suggestion_job()();
    }
    /// Own just the inputs needed by the worker, never the topology or the UI.
    pub fn suggestion_job(&self) -> impl FnOnce() -> Vec<u8> + Send + 'static + use<> {
        let (lo, hi) = self.bounds();
        let symmetry = self.record.symmetry;
        let mut labels = self.record.labels.clone();
        let pending: Vec<_> = self
            .points
            .iter()
            .copied()
            .enumerate()
            .filter(|(i, _)| self.selected(*i) && labels[*i] == 0)
            .collect();
        move || {
            let h = (hi.z - lo.z).max(1e-5);
            for (i, p) in pending {
                let z = (p.z - lo.z) / h;
                let x = (p.x - symmetry) / h;
                let side = if x >= 0. { 0 } else { 3 };
                let d = x.abs();
                labels[i] = if z > 0.84 && d < 0.12 {
                    1
                } else if z > 0.48 && d > 0.095 {
                    // Use each side's actual reach, including stylised characters with short arms.
                    let reach = if x >= 0. {
                        hi.x - symmetry
                    } else {
                        symmetry - lo.x
                    };
                    let along = d * h / reach.max(1e-5);
                    side + if along > 0.80 {
                        6
                    } else if along > 0.56 {
                        5
                    } else {
                        4
                    }
                } else if z > 0.57 {
                    2
                } else if z > 0.46 {
                    3
                } else {
                    side + if z > 0.265 {
                        10
                    } else if z > 0.065 {
                        11
                    } else {
                        12
                    }
                };
            }
            labels
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn damaged_manifest_is_backed_up_before_recovery() -> Result<()> {
        let dir = crate::project::workdir()?.join("partition-recovery-test");
        fs::create_dir_all(&dir)?;
        let input = dir.join(format!(
            "case-{}.glb",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::write(&input, b"fixture")?;
        let file = location(&input)?;
        crate::project::write_atomic(&file, b"{")?;
        assert!(confirmed(&input)?.is_none());
        assert_eq!(fs::read(&file)?, b"{");
        assert!(recoverable_read(&input, true)?.confirmed.is_none());
        let backup = fs::read_dir(file.with_file_name("backups"))?
            .next()
            .unwrap()?
            .path();
        assert_eq!(fs::read(backup)?, b"{");
        crate::project::write_atomic(&file, br#"{"version":2,"confirmed":null,"draft":null}"#)?;
        assert!(confirmed(&input).is_err());
        Ok(())
    }
    #[test]
    fn finite_ring_rejects_bypass_and_keeps_other_shell() {
        let e = Editor {
            path: PathBuf::new(),
            parts: vec![],
            points: vec![
                Vec3::new(-1., 0., 0.),
                Vec3::X,
                Vec3::new(1., 1., 0.),
                Vec3::new(-1., 1., 0.),
                Vec3::X,
            ],
            indices: vec![],
            edges: vec![vec![1, 3], vec![0, 2], vec![1, 3], vec![0, 2], vec![]],
            owner: vec![0; 5],
            record: Record {
                signature: 0,
                source: Source::Manual,
                algorithm_version: 0,
                revision: 0,
                body: vec![true],
                labels: vec![0; 5],
                rings: vec![],
                symmetry: 0.,
            },
            note: String::new(),
        };
        let mut ring = Ring {
            label: 6,
            center: [0.; 3],
            normal: [1., 0., 0.],
            radii: [0.5; 2],
        };
        assert!(e.cut(&ring, 1).is_err());
        ring.radii = [2.; 2];
        assert_eq!(e.cut(&ring, 1).unwrap(), vec![1, 2]);
        let other = ring.mirror(0.25);
        assert_eq!(other.center[0], 0.5);
        assert_eq!(other.label, 9);
        assert_eq!(other.mirror(0.25).label, 6);
    }
    #[test]
    #[ignore = "requires local GLBs and isolated workdir"]
    fn partition_roundtrip() -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../..")
            .canonicalize()?;
        let work = root
            .join("workspace/tests")
            .join(format!("partition-{}", std::process::id()));
        fs::create_dir(&work)?;
        crate::project::set_workdir_override(Some(work.clone()));
        for name in ["nren-12_preview", "role-1_export"] {
            let path = root.join("workspace/characters").join(format!("{name}.glb"));
            ensure!(location(&path)?.starts_with(&work), "测试目录未隔离");
            let automatic = super::super::load_glb(&path)?;
            assert!(!automatic.display_regions.labels.is_empty());
            let initial = fs::read(location(&path)?)?;
            let active = confirmed(&path)?.unwrap();
            assert_eq!((active.revision, active.source), (1, Source::Automatic));
            assert_eq!(
                active.selected_labels(&automatic.parts),
                automatic.display_regions.labels
            );
            let reopened = super::super::load_glb(&path)?;
            assert_eq!(
                reopened.display_regions.labels,
                automatic.display_regions.labels
            );
            assert_eq!(
                reopened.skeleton.bones.len(),
                automatic.skeleton.bones.len()
            );
            for (a, b) in automatic
                .skeleton
                .bones
                .iter()
                .zip(&reopened.skeleton.bones)
            {
                assert_eq!(
                    (a.head, a.tail),
                    (b.head, b.tail),
                    "{name} 首次和重开骨架不一致"
                );
            }
            assert_eq!(automatic.weights.palette, reopened.weights.palette);
            assert!(
                automatic
                    .weights
                    .per_vertex
                    .iter()
                    .flatten()
                    .map(|v| (v.bone, v.weight))
                    .eq(reopened
                        .weights
                        .per_vertex
                        .iter()
                        .flatten()
                        .map(|v| (v.bone, v.weight)))
            );
            assert_eq!(fs::read(location(&path)?)?, initial);
            assert!(Editor::open(&path, false)?.is_none());
            let mut e = Editor::open(&path, true)?.unwrap();
            e.record.labels.fill(0);
            assert!(e.save(true).is_err());
            let (lo, hi) = e.bounds();
            e.record.symmetry = (lo.x + hi.x) * 0.5;
            e.suggest();
            e.save(false)?;
            let mut draft = Editor::open(&path, false)?.unwrap();
            assert_eq!(draft.record.labels, e.record.labels);
            let first = draft
                .owner
                .iter()
                .position(|&o| draft.record.body[o])
                .unwrap();
            draft.record.labels[first] = 9;
            let before = fs::read(location(&path)?)?;
            let candidate = super::super::load_partition_candidate(&path, draft.record.clone())?.0;
            assert_eq!(candidate.display_regions.labels[0], BodyRegion::Hand(false));
            assert_eq!(fs::read(location(&path)?)?, before);
            let mut invalid = draft.record.clone();
            invalid.labels[first] = 0;
            assert!(super::super::load_partition_candidate(&path, invalid).is_err());
            assert_eq!(fs::read(location(&path)?)?, before);
            draft
                .record
                .publish(&path, &[([0; 4], [1., 0., 0., 0.])], &[], &[(first, 1)])?;
            assert!(Editor::open(&path, false)?.is_none());
            let active = confirmed(&path)?.unwrap();
            assert_eq!((active.revision, active.source), (2, Source::Manual));
            assert!(draft.save(false).is_err());
            assert!(draft.record.publish(&path, &[], &[], &[]).is_err());
            let model = super::super::load_glb(&path)?;
            let expected = draft.record.selected_labels(&model.parts);
            assert_eq!(model.display_regions.labels, expected);
            assert_eq!(expected[0], BodyRegion::Hand(false));
            eprintln!("{name}: {} labels restored", expected.len());
        }
        Ok(())
    }
}
