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
    let out = crate::regen::face_artifact(model, "morphs")?;
    let edits = out.with_file_name(crate::project::files::SCULPT);
    let weights_path = crate::regen::face_artifact(model, "weights")?;
    let pose_path = crate::regen::face_artifact(model, "pose_reanchored")?;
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
    let weights: Weights =
        serde_json::from_slice(&fs::read(weights_path).context("缺少当前模型的 FaceIt 权重表")?)?;
    let table = if pose_path.try_exists()? {
        PoseTable::load(&pose_path)?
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
    let dir = crate::project::data_dir(model, crate::project::Group::Backups)?
        .join(format!("backup-{id}"));
    fs::create_dir(&dir)?;
    let paths = [&out, &edits];
    for (path, data) in paths.iter().zip(&before) {
        if let Some(data) = data {
            let backup = dir.join(path.file_name().unwrap());
            fs::write(&backup, data)?;
            ensure!(fs::read(backup)? == *data, "备份校验失败");
        }
    }
    let staging = dir.join("stage");
    fs::create_dir(&staging)?;
    let stage = staging.join("new.json");
    fs::write(&stage, serde_json::to_vec(&baked)?)?;
    let mut next = StudioSculpt::load(&l, &stage)?.context("无法创建校准工程")?;
    let report = next.generate(keep.then_some(&old), &mut status)?;
    let mut next = StudioSculpt::load(&l, &stage)?.context("校准回读失败")?;
    next.runtime()?;
    let jaw_message = refresh_jaw_preview(model, &out, Some(&stage), &mut status);
    status("验证和保存校准结果".into());
    // 视口里的形态键工程和磁盘上的表可能不同步：模型刚打开、或表在别处
    // 被改过，都会让两者对不上。只有两件事必须挡住本次生成：视口里还有没
    // 保存的手工修形，以及模型几何已经变了（那样视口画面会和新表脱节）。
    // 单纯的「来源表过期」不算失败：这次烘焙本来就要重写那张表，末尾也会
    // 用新结果替换视口里的工程。
    let mut guard = live.as_ref().map(|x| x.lock().unwrap());
    let mut stale_live = false;
    if let Some(current) = guard.as_ref() {
        stale_live = check_live(current, &next, &old)?;
    }
    ensure!(
        [bytes(&out)?, bytes(&edits)?] == before,
        "生成期间文件已改变，取消替换"
    );
    replace_file(&stage, &out)?;
    if let Err(e) = replace_file(&stage.with_file_name(crate::project::files::SCULPT), &edits) {
        if before[0].is_some() {
            let restore = dir.join("restore.json");
            fs::copy(dir.join(out.file_name().unwrap()), &restore)?;
            replace_file(&restore, &out)?;
        } else {
            replace_file(&out, &stage)?;
        }
        return Err(e).context("校准表写入失败，已回滚");
    }
    // 两个文件均已发布，只清理空暂存目录，不触碰备份或残留文件。
    let _ = fs::remove_dir(&staging);
    next.activate(&out);
    if let Some(current) = guard.as_mut() {
        **current = next;
    }
    let mut msg = if before[0].is_some() {
        format!("{report} · 备份 {}", dir.display())
    } else {
        let _ = fs::remove_dir(&dir);
        report
    };
    if stale_live {
        msg = format!("{msg} · 视口里的形态键已过期，已换成新烘焙结果");
    }
    if let Some(note) = jaw_message {
        msg = format!("{msg} · {note}");
    }
    status(msg.clone());
    Ok(msg)
}

pub(crate) fn export_shell(model: &Path, dir: &Path) -> Result<()> {
    let loaded = loader::load_glb(model)?;
    let (base, map) = loader::head_shell_morph_map(&loaded).context("找不到头壳映射")?;
    let shell = loader::welded_head_shell(&loaded).context("找不到头壳")?.mesh;
    let part = loaded.parts.iter().find(|p| p.vertex_start == base && p.vertex_count == map.len())
        .context("头壳索引不匹配")?;
    let positions: Vec<_> = map.iter().map(|&i| shell.positions[i as usize].to_array()).collect();
    let faces: Vec<_> = loaded.indices[part.index_start..part.index_start + part.index_count]
        .chunks_exact(3).map(|t| [t[0], t[1], t[2]].map(|i| i as usize - base)).collect();
    ensure!(faces.iter().flatten().all(|&i| i < map.len()), "头壳三角面越界");
    fs::write(dir.join("shell.json"), serde_json::to_vec(&([positions], faces))?)?;
    fs::write(dir.join("map.json"), serde_json::to_vec(&map)?)?;
    Ok(())
}

// Local reference evaluator is opt-in, never run scripts from imported models.
pub(crate) fn refresh_jaw_preview(model: &Path, out: &Path, stage: Option<&Path>, status: &mut impl FnMut(String)) -> Option<String> {
    let tools = Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
    let config = fs::read(tools.join("eight-local.json")).ok()?;
    let cfg: serde_json::Value = serde_json::from_slice(&config).ok()?;
    let project = out.parent()?.parent()?;
    let models = Path::new(cfg["workspace"].as_str()?).join("models");
    if project.parent()?.canonicalize().ok()? != models.canonicalize().ok()? {
        return None;
    }
    if !["annotations/body-landmarks.json", "annotations/faceit-landmarks.json", "rig/faceit-rig.json"]
        .iter().all(|path| project.join(path).is_file()) {
        return Some("八点嘴型待生成，请先完成头部、面部标注和绑定".into());
    }
    status("校验八点嘴型，输入变化时重新求值并验证三视图".into());
    let mut cmd = std::process::Command::new(cfg["python"].as_str()?);
    cmd.arg(tools.join("rebuild_eight.py")).arg(model.canonicalize().ok()?)
        .arg(project.file_name()?).arg("--refresh")
        .env("EIGHT_EXE", std::env::current_exe().ok()?).env_remove("EIGHT_STAGE");
    if let Some(file) = stage {
        cmd.env("EIGHT_STAGE", file);
    }
    let result = cmd.status();
    Some(match result {
        Ok(code) if code.success() => "八点嘴型包已校验".into(),
        _ => "八点嘴型更新失败，请检查 Blender、标注和预览包".into(),
    })
}

/// 检查视口里的形态键工程能不能被这次烘焙替换。
///
/// 返回 true 表示视口里的工程比磁盘旧（本次烘焙会用新结果替换它）。
fn check_live(current: &StudioSculpt, next: &StudioSculpt, old: &StudioSculpt) -> Result<bool> {
    ensure!(
        current.edit.is_none(),
        "当前模型有未保存的修形，请先保存或撤销后再生成形态键"
    );
    ensure!(
        current.compatible(next),
        "模型文件已改变，请重新打开模型后再生成形态键"
    );
    Ok(!current.same_revision(old))
}

/// 覆盖式改名。Windows 上杀毒软件与索引器会在文件写完后短暂持有句柄，
/// 这时 rename 会撞上「拒绝访问」；重试几次就能写上。
pub(crate) fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut attempt = 0;
    loop {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) => {
                let retryable = error.kind() == std::io::ErrorKind::PermissionDenied && attempt < 9;
                if !retryable {
                    return Err(error);
                }
                std::thread::sleep(std::time::Duration::from_millis(40 * (attempt + 1)));
                attempt += 1;
            }
        }
    }
}

/// 视口里的形态键工程比磁盘旧时（来源表不同），不能挡住本次生成。
#[test]
#[ignore = "requires FaceIt test assets"]
fn stale_live_source_does_not_block_the_bake() -> Result<()> {
    // 测试用的 exe 在 target 下，runtime::resource 找不到随包资产：直接按仓库
    // 位置取（与 model-core 的 assets_root 同一个约定）。
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/characters");
    let source = assets.join("nren-12_preview.glb");
    let dir = crate::project::workdir()?.join("lid-guard");
    fs::create_dir_all(&dir)?;
    let model = dir.join("fixture.glb");
    fs::copy(&source, &model)?;
    let morph = assets.join("nren-12_preview_faceit_morphs.json");
    let stale = dir.join("stale.json");
    let fresh = crate::regen::face_artifact(&model, "morphs")?;
    fs::copy(&morph, &stale)?;
    fs::copy(&morph, &fresh)?;
    let l = loader::load_glb(&model)?;
    let current = StudioSculpt::load(&l, &stale)?.unwrap();
    let old = StudioSculpt::load(&l, &fresh)?.unwrap();
    // 来源表不同 → 视口里的工程过期；几何一致 → 允许被本次烘焙替换。
    assert!(check_live(&current, &current, &old)?);
    // 视口里还有没保存的修形 → 必须挡住。
    let mut edited = StudioSculpt::load(&l, &stale)?.unwrap();
    edited.edit = Some(model_core::face::sculpt::Edit {
        index: 0,
        delta: Vec::new(),
    });
    assert!(check_live(&edited, &edited, &old).is_err());
    Ok(())
}

#[test]
#[ignore = "requires FaceIt test assets"]
fn regenerate_live() -> Result<()> {
    use crate::project::files;
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/characters");
    let dir = crate::project::workdir()?.join("lid-regenerate");
    fs::create_dir_all(&dir)?;
    let model = dir.join("fixture.glb");
    fs::copy(assets.join("nren-12_preview.glb"), &model)?;
    let weights = crate::regen::face_artifact(&model, "weights")?;
    fs::copy(assets.join("nren-12_preview_faceit_weights.json"), &weights)?;
    fs::copy(
        assets.join("nren-12_preview_faceit_landmarks.json"),
        faceit_landmarks::sidecar_path(&model)?,
    )?;
    let file = crate::regen::face_artifact(&model, "morphs")?;
    let edits = file.with_file_name(files::SCULPT);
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
            orthographic: false,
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
    let saved = fs::read(&edits)?;
    let msg = bake(true)?;
    let backup = Path::new(msg.split_once(" · 备份 ").unwrap().1);
    assert_eq!(fs::read(backup.join(files::SCULPT))?, saved);
    assert!(!backup.join("stage").try_exists()?);
    let read = || -> Result<serde_json::Value> { Ok(serde_json::from_slice(&fs::read(&edits)?)?) };
    let result = read()?;
    let cfg = &result["lid_manual_v1"]["eyeSquintLeft"];
    assert_eq!(cfg["ratio"], 25);
    assert!(cfg["bend"][4].as_f64().unwrap() < 0.);
    let reopened = StudioSculpt::load(&l, &file)?.unwrap();
    assert!(reopened.runtime()?.entries == live.lock().unwrap().runtime()?.entries);
    bake(false)?;
    assert!(read()?["lid_manual_v1"].as_object().unwrap().is_empty());
    let before = fs::read(&file)?;
    assert_eq!(fs::read_dir(&dir)?.count(), 1, "模型目录只应有 GLB");
    fs::rename(&weights, weights.with_extension("missing"))?;
    assert!(bake(true).is_err());
    assert_eq!(before, fs::read(&file)?);
    Ok(())
}
