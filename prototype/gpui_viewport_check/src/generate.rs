use super::build_faceit_locators;
use crate::{faceit_landmarks, loader, render::backend::sculpt::StudioSculpt, runtime};
use anyhow::{Context, Result, ensure};
use model_core::face::{
    morph_bake::{WeightRow, bake_with_palette},
    pose_bake::{PoseTable, ReanchorContext},
    rig_fit,
};
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
};
#[derive(serde::Deserialize)]
struct Weights {
    palette: Vec<String>,
    per_vertex: Vec<Vec<WeightRow>>,
}
fn bytes(p: &Path) -> Result<Option<Vec<u8>>> {
    if p.try_exists()? {
        Ok(Some(fs::read(p)?))
    } else {
        Ok(None)
    }
}
pub(crate) fn run(
    model: &Path,
    keep: bool,
    live: Option<Arc<Mutex<StudioSculpt>>>,
    mut status: impl FnMut(String),
) -> Result<String> {
    let stem = model.file_stem().context("无模型名")?.to_string_lossy();
    let file = |suffix: &str| model.with_file_name(format!("{stem}_faceit_{suffix}.json"));
    let out = file("morphs");
    let edits = out.with_extension("sculpt.json");
    let before = [bytes(&out)?, bytes(&edits)?];
    ensure!(
        before[0].is_some() || before[1].is_none(),
        "缺少校准所依赖的原始表"
    );
    status("读取当前模型和权重".into());
    let l = loader::load_glb(model)?;
    let old = StudioSculpt::load(&l, &out)?.context("未找到头壳")?;
    ensure!(
        !keep || !old.legacy(),
        "旧版没有可重放的校准参数；请选择备份后全自动生成"
    );
    let shell = loader::welded_head_shell(&l).context("未找到头壳")?;
    let weights: Weights = serde_json::from_slice(
        &fs::read(file("weights")).context("缺少当前模型的 FaceIt 权重表")?,
    )?;
    let table = if file("pose_reanchored").try_exists()? {
        PoseTable::load(&file("pose_reanchored"))?
    } else {
        status("根据当前模型地标重建姿态表".into());
        let points = faceit_landmarks::load(model)?.context("缺少重锚定姿态表和面部地标")?;
        let rig = rig_fit::place(
            &points,
            &build_faceit_locators(&l),
            &faceit_landmarks::mirror_pairs(),
        )?;
        let reference = serde_json::from_slice(&fs::read(runtime::resource(
            "assets/faceit/faceit_rig.json",
        )?)?)?;
        ReanchorContext::new(&reference, &rig, &rig.similarity)?.reanchor_table(
            &PoseTable::load(&runtime::resource("assets/faceit/faceit_def_pose.json")?)?,
        )?
    };
    let names: Vec<_> = table.expressions.iter().map(|e| e.name.as_str()).collect();
    ensure!(
        names.len() == 52 && names.iter().collect::<std::collections::HashSet<_>>().len() == 52,
        "需要 52 个不重复的 FaceIt 表情"
    );
    status("重新烘焙 52 个形态键".into());
    let baked = bake_with_palette(
        &shell.mesh.positions,
        &weights.per_vertex,
        &weights.palette,
        &table,
        1e-4,
        &names,
    )?;
    ensure!(baked.shapes.len() == 52, "烘焙表不完整");
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let dir = out.with_extension(format!("backup-{id}"));
    fs::create_dir(&dir)?;
    let paths = [&out, &edits];
    for (path, data) in paths.iter().zip(&before) {
        if let Some(data) = data {
            let backup = dir.join(path.file_name().unwrap());
            fs::write(&backup, data)?;
            ensure!(fs::read(backup)? == *data, "备份校验失败");
        }
    }
    let stage = dir.join("new.json");
    fs::write(&stage, serde_json::to_vec(&baked)?)?;
    let mut next = StudioSculpt::load(&l, &stage)?.context("无法创建校准工程")?;
    let report = next.generate(keep.then_some(&old), &mut status)?;
    let mut next = StudioSculpt::load(&l, &stage)?.context("校准回读失败")?;
    next.runtime()?;
    status("验证和保存校准结果".into());
    let mut guard = live.as_ref().map(|x| x.lock().unwrap());
    if let Some(current) = guard.as_ref() {
        ensure!(
            current.edit.is_none() && current.compatible(&next) && current.same_revision(&old),
            "当前模型、编辑状态或文件已改变，请重新打开"
        );
    }
    ensure!(
        [bytes(&out)?, bytes(&edits)?] == before,
        "生成期间文件已改变，取消替换"
    );
    fs::rename(&stage, &out)?;
    if let Err(e) = fs::rename(stage.with_extension("sculpt.json"), &edits) {
        if before[0].is_some() {
            let restore = dir.join("restore.json");
            fs::copy(dir.join(out.file_name().unwrap()), &restore)?;
            fs::rename(restore, &out)?;
        } else {
            fs::rename(&out, &stage)?;
        }
        return Err(e).context("校准表写入失败，已回滚");
    }
    next.activate(&out);
    if let Some(current) = guard.as_mut() {
        **current = next;
    }
    let msg = if before[0].is_some() {
        format!("{report} · 备份 {}", dir.display())
    } else {
        let _ = fs::remove_dir(&dir);
        report
    };
    status(msg.clone());
    Ok(msg)
}

#[test]
#[ignore = "requires FaceIt test assets"]
fn regenerate_live() -> Result<()> {
    let source = runtime::model_path()?;
    let dir = std::env::temp_dir().join(format!("lid-regenerate-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let model = dir.join("fixture.glb");
    fs::copy(&source, &model)?;
    for part in ["weights", "landmarks"] {
        fs::copy(
            source.with_file_name(format!("nren-12_preview_faceit_{part}.json")),
            dir.join(format!("fixture_faceit_{part}.json")),
        )?;
    }
    let file = dir.join("fixture_faceit_morphs.json");
    let l = loader::load_glb(&model)?;
    let live = Arc::new(Mutex::new(StudioSculpt::load(&l, &file)?.unwrap()));
    let bake = |keep| run(&model, keep, Some(live.clone()), |_| {});
    assert!(bake(true)?.contains("校准 8 键"));
    let slot;
    {
        let mut s = live.lock().unwrap();
        let rt = s.runtime()?;
        assert_eq!(rt.names.len(), 52);
        slot = rt.names.iter().position(|k| k == "eyeSquintLeft").unwrap();
        let mut camera = crate::render::CameraState {
            yaw: 0.,
            pitch: 0.,
            zoom: 1.,
            pan_x: 0.,
            pan_y: 0.,
        };
        s.start(slot, &mut camera, 1.);
        s.action("眼睑闭合校准");
        s.action("上睑+");
        s.action("抬高");
        assert!(s.action("保存更新"), "{}", s.note);
    }
    let saved = fs::read(file.with_extension("sculpt.json"))?;
    let msg = bake(true)?;
    let backup = Path::new(msg.split_once(" · 备份 ").unwrap().1);
    assert_eq!(
        fs::read(backup.join("fixture_faceit_morphs.sculpt.json"))?,
        saved
    );
    let read = || -> Result<serde_json::Value> {
        Ok(serde_json::from_slice(&fs::read(
            file.with_extension("sculpt.json"),
        )?)?)
    };
    let result = read()?;
    let cfg = &result["lid_manual_v1"]["eyeSquintLeft"];
    assert_eq!(cfg["ratio"], 25);
    assert!(cfg["bend"][4].as_f64().unwrap() < 0.);
    let reopened = StudioSculpt::load(&l, &file)?.unwrap();
    assert!(reopened.runtime()?.entries == live.lock().unwrap().runtime()?.entries);
    bake(false)?;
    assert!(read()?["lid_manual_v1"].as_object().unwrap().is_empty());
    let before = fs::read(&file)?;
    fs::rename(
        dir.join("fixture_faceit_weights.json"),
        dir.join("missing.json"),
    )?;
    assert!(bake(true).is_err());
    assert_eq!(before, fs::read(&file)?);
    for e in fs::read_dir(&dir)? {
        let path = e?.path();
        if path.is_dir() {
            for f in fs::read_dir(&path)? {
                fs::remove_file(f?.path())?;
            }
            fs::remove_dir(path)?;
        } else {
            fs::remove_file(path)?;
        }
    }
    fs::remove_dir(dir)?;
    Ok(())
}
