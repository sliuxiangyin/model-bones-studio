use super::{ControlClip, Group, Result, project};
use anyhow::Context;
use model_core::face::expression_set::ExpressionSet;
use std::{fs, path::Path};

pub(super) fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    match fs::read(path) {
        Ok(old) => project::write_atomic(&path.with_added_extension("bak"), &old)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e).context("无法备份原轨道"),
    }
    project::write_atomic(path, bytes)?;
    Ok(())
}

use super::super::AnnotationJobEvent;
use anyhow::ensure;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering::SeqCst},
        mpsc,
    },
};

const RUNNING: u8 = 0;
const CANCELLED: u8 = 1;
const WRITING: u8 = 2;
#[derive(Default, Clone)]
pub(crate) struct TrackJob(Arc<AtomicU8>);
impl TrackJob {
    pub(crate) fn cancel(&self) {
        let _ = self.0.compare_exchange(RUNNING, CANCELLED, SeqCst, SeqCst);
    }
    pub(crate) fn status(&self, note: &str) -> String {
        match self.0.load(SeqCst) {
            CANCELLED => "正在取消".into(),
            WRITING => "正在保存轨道".into(),
            _ => note.into(),
        }
    }
    pub(crate) fn running(&self) -> bool {
        self.0.load(SeqCst) == RUNNING
    }
    fn commit(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        ensure!(
            self.0
                .compare_exchange(RUNNING, WRITING, SeqCst, SeqCst)
                .is_ok(),
            "烘焙已取消"
        );
        replace(path, bytes)
    }
}

impl super::StudioPrototype {
    pub(super) fn start_track(&mut self, reverse: bool) -> Result<String> {
        let state = self.annotation_state();
        let names = state.preview_names().context("请先计算网格")?.to_vec();
        let model = self.current_model().context("缺少模型")?;
        ensure!(
            self.shared_rig.get().is_some_and(|r| r.model_path == model),
            "模型已切换"
        );
        let project = project::paths_for(&model)?;
        let set = state.expression_set;
        let ids = self.rig_targets();
        let targets: BTreeMap<_, _> = ids
            .iter()
            .map(|n| (n.clone(), !state.rig_config.excluded.contains(n)))
            .collect();
        ensure!(
            state.rig_config.connected
                && !targets.is_empty()
                && targets.len() == ids.len(),
            "请连接驱动并检查目标部件"
        );
        let job = TrackJob::default();
        let worker = job.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("face-track".into())
            .spawn(move || {
                let mut last = None;
                let result = convert_with(
                    &project,
                    set,
                    &names,
                    reverse,
                    &targets,
                    &worker,
                    |percent| {
                        if last != Some(percent) {
                            let label = if reverse { "反烘焙" } else { "烘焙" };
                            tx.send(AnnotationJobEvent::Progress(format!(
                                "{label} · {percent}%"
                            )))
                            .map_err(|_| anyhow::anyhow!("面板已关闭"))?;
                            last = Some(percent);
                        }
                        Ok(())
                    },
                );
                let msg = match result {
                    Ok(msg) => msg,
                    Err(_) if worker.0.load(SeqCst) == CANCELLED => {
                        "已取消烘焙，原轨道未改变".into()
                    }
                    Err(e) => format!("烘焙失败 · {e:#}"),
                };
                let _ = tx.send(AnnotationJobEvent::TrackDone(msg));
            })?;
        self.track_job = Some(job);
        self.annotation_job_rx = Some(rx);
        Ok("准备烘焙".into())
    }
}

#[cfg(test)]
fn convert(
    project: &project::ProjectPaths,
    set: ExpressionSet,
    names: &[String],
    reverse: bool,
) -> Result<String> {
    convert_with(
        project,
        set,
        names,
        reverse,
        &BTreeMap::from([("主体".into(), true)]),
        &TrackJob::default(),
        |_| Ok(()),
    )
}

fn convert_with(
    project: &project::ProjectPaths,
    set: ExpressionSet,
    names: &[String],
    reverse: bool,
    targets: &BTreeMap<String, bool>,
    job: &TrackJob,
    mut notify: impl FnMut(usize) -> Result<()>,
) -> Result<String> {
    let progress = |done: usize, total: usize| {
        ensure!(job.running(), "烘焙已取消");
        notify(done * 100 / total)
    };
    let shapes = project.file(Group::Morphs, &format!("face-weights-{set:?}.json"));
    if reverse {
        let bytes = fs::read(&shapes).context("请先烘焙整段形态键权重")?;
        let clip = ControlClip::inverse_targets(&bytes, set, names, targets, progress)?;
        let output = project.file(Group::Morphs, &format!("face-inverse-{set:?}.json"));
        job.commit(&output, &serde_json::to_vec(&clip)?)?;
        Ok("已生成独立控制轨道，可用读取反解查看当前帧".into())
    } else {
        let input = project.file(Group::Morphs, &format!("face-controls-{set:?}.json"));
        let clip = ControlClip::decode(&fs::read(input).context("请先保存关键帧")?, set, names)?;
        job.commit(&shapes, &clip.bake_targets(targets, progress)?)?;
        Ok("已将首尾关键帧之间的每帧权重写入工程".into())
    }
}

#[test]
fn control_clip_disk_roundtrip() -> Result<()> {
    use model_core::face::control_rig::{ControlRig, Controls};
    let root = std::env::temp_dir().join(format!(
        "studio-control-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&root)?;
    let model = root.join("a.glb");
    let other = root.join("b.glb");
    fs::write(&model, b"model-a")?;
    fs::write(&other, b"model-b")?;
    let mut a = project::ProjectPaths::open_in(&root, &model)?;
    let b = project::ProjectPaths::open_in(&root, &other)?;
    a.ensure_group(Group::Morphs)?;
    for set in ExpressionSet::ALL {
        let names: Vec<String> = std::iter::once("neutral".into())
            .chain(set.file()?.timeline().map(|(_, n, _)| n.to_owned()))
            .collect();
        let mut clip = ControlClip::new(set, &names)?;
        let mut c = Controls::for_set(set, &names);
        let file = format!("face-controls-{set:?}.json");
        let src = a.file(Group::Morphs, &file);
        clip.insert(1, &c)?;
        let old = serde_json::to_vec(&clip)?;
        replace(&src, &old)?;
        let rig = ControlRig::embedded()?;
        rig.set(&mut c, &names[1], 0.75)?;
        clip.insert(17, &c)?;
        let saved = serde_json::to_vec(&clip)?;
        replace(&src, &saved)?;
        assert_eq!(fs::read(src.with_extension("json.bak"))?, old);
        assert!(!b.file(Group::Morphs, &file).exists());
        use super::manage::{RigEdit, change};
        use model_core::face::control_rig::RigConfig;
        let config_name = format!("face-rig-{set:?}.json");
        let config = a.file(Group::Morphs, &config_name);
        let mut cfg = RigConfig::default();
        for action in [
            RigEdit::Generate,
            RigEdit::Add,
            RigEdit::Rename(0, "测试组合".into()),
            RigEdit::Range(0),
            RigEdit::Connect,
            RigEdit::Update,
        ] {
            change(&mut cfg, action, Some(names[1].clone()))?;
            cfg.validate(&names)?;
            cfg.revision += 1;
            replace(&config, &serde_json::to_vec(&cfg)?)?;
        }
        assert!(!b.file(Group::Morphs, &config_name).exists());
        drop(a);
        a = project::ProjectPaths::open_in(&root, &model)?;
        let loaded = RigConfig::decode(&fs::read(a.file(Group::Morphs, &config_name))?, &names)?;
        assert_eq!(loaded, cfg);
        assert!(!loaded.connected && loaded.sliders[0].signed);
        let backup = RigConfig::decode(&fs::read(config.with_added_extension("bak"))?, &names)?;
        assert_eq!(backup.revision + 1, loaded.revision);
        assert_eq!(fs::read(&src)?, saved);
        convert(&a, set, &names, false)?;
        convert(&a, set, &names, true)?;
        let path = a.file(Group::Morphs, &format!("face-inverse-{set:?}.json"));
        let good = fs::read(&path)?;
        let targets = BTreeMap::from([("主体".into(), true), ("舌头".into(), false)]);
        let weights = a.file(Group::Morphs, &format!("face-weights-{set:?}.json"));
        convert_with(
            &a,
            set,
            &names,
            false,
            &targets,
            &TrackJob::default(),
            |_| Ok(()),
        )?;
        for (reverse, dest) in [(false, &weights), (true, &path)] {
            let original = fs::read(dest)?;
            let backup = dest.with_added_extension("bak");
            let previous = fs::read(&backup).ok();
            let job = TrackJob::default();
            let result = convert_with(&a, set, &names, reverse, &targets, &job, |_| {
                job.cancel();
                Ok(())
            });
            assert!(result.unwrap_err().to_string().contains("取消"));
            assert_eq!(fs::read(dest)?, original);
            assert_eq!(fs::read(backup).ok(), previous);
        }
        convert_with(
            &a,
            set,
            &names,
            true,
            &targets,
            &TrackJob::default(),
            |_| Ok(()),
        )?;
        for version in [1, 2] {
            let old = format!(r#"{{"version":{version}}}"#);
            fs::write(&weights, &old)?;
            let backup = path.with_added_extension("bak");
            let prior = fs::read(&backup)?;
            assert!(
                convert(&a, set, &names, true)
                    .unwrap_err()
                    .to_string()
                    .contains("重新烘焙")
            );
            assert_eq!(fs::read(&weights)?, old.as_bytes());
            assert_eq!(fs::read(&path)?, good);
            assert_eq!(fs::read(backup)?, prior);
        }
        let restored = ControlClip::decode(&good, set, &names)?;
        assert!((rig.amount(&restored.read(9, false)?, &names[1])? - 0.375).abs() < 1e-5);
        fs::write(
            a.file(Group::Morphs, &format!("face-weights-{set:?}.json")),
            b"{",
        )?;
        assert!(convert(&a, set, &names, true).is_err());
        assert_eq!(fs::read(path)?, good);
        assert_eq!(fs::read(src)?, saved);
    }
    assert_eq!(fs::read(model)?, b"model-a");
    drop((a, b));
    fs::remove_dir_all(root)?;
    Ok(())
}
