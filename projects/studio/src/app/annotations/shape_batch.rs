//! Explicit batch generation. Only the validated completion may replace the project file.
use super::*;
use anyhow::{Context, Result, ensure};
use model_core::{
    face::{expression_set::ExpressionBatch, morph::MorphRuntime},
    project::{Group, paths_for},
};
use std::{fs, io::Write, path::PathBuf};

struct Pending {
    temp: PathBuf,
    target: PathBuf,
}
impl Drop for Pending {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.temp);
    }
}
impl Pending {
    fn stage(target: PathBuf, bytes: &[u8]) -> Result<Self> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        fs::create_dir_all(target.parent().context("工程路径无效")?)?;
        let temp = target.with_added_extension(format!(
            "{}.{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = fs::File::create_new(&temp)?;
        let staged = Self { temp, target };
        let result = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file);
        result?;
        Ok(staged)
    }
    fn commit(self) -> Result<()> {
        if self.target.try_exists()? {
            fs::copy(&self.target, self.target.with_added_extension("bak"))
                .context("备份形态键失败")?;
        }
        fs::rename(&self.temp, &self.target).context("替换形态键失败")
    }
}

use model_core::loader::expression_preview::{pack, unpack};

type Weights = std::collections::BTreeMap<String, f32>;

// Blender relative shape keys: add each inactive sample relative to its own basis.
// Only the transient render copy gets an extra slot. Never encode it in a page.
fn accumulate(mesh: &MorphRuntime, weights: &Weights, delta: &mut Vec<[f32; 3]>) -> Result<()> {
    let mut factors: Vec<_> = mesh
        .names
        .iter()
        .map(|n| weights.get(n).copied().unwrap_or_default())
        .collect();
    factors[0] = -factors[1..].iter().sum::<f32>();
    if factors[0] == 0. {
        return Ok(());
    }
    if delta.is_empty() {
        delta.resize(mesh.offsets.len() - 1, [0.; 3]);
    }
    ensure!(delta.len() + 1 == mesh.offsets.len(), "跨套顶点数不匹配");
    for (d, span) in delta.iter_mut().zip(mesh.offsets.windows(2)) {
        for e in &mesh.entries[span[0] as usize..span[1] as usize] {
            let w = factors[e[3] as usize];
            for k in 0..3 {
                d[k] += w * e[k];
            }
        }
    }
    Ok(())
}

fn with_overlay(mesh: &MorphRuntime, delta: Vec<[f32; 3]>) -> Result<Option<MorphRuntime>> {
    if delta.is_empty() {
        return Ok(None);
    }
    let slot = mesh.names.len();
    ensure!(
        slot < model_core::face::morph::MORPH_WEIGHT_SLOTS && delta.len() + 1 == mesh.offsets.len(),
        "组合预览超出范围"
    );
    let mut out = MorphRuntime {
        names: mesh.names.clone(),
        offsets: vec![0],
        entries: Vec::with_capacity(mesh.entries.len() + delta.len()),
        max_entries_per_vertex: 0,
        touched_vertices: 0,
    };
    out.names.push("__other_pages".into());
    for (d, span) in delta.into_iter().zip(mesh.offsets.windows(2)) {
        out.entries
            .extend_from_slice(&mesh.entries[span[0] as usize..span[1] as usize]);
        if d != [0.; 3] {
            ensure!(d.iter().all(|v| v.is_finite()), "组合位移无效");
            out.entries.push([d[0], d[1], d[2], slot as f32]);
        }
        let end = u32::try_from(out.entries.len())?;
        let count = end - out.offsets.last().unwrap();
        out.touched_vertices += usize::from(count > 0);
        out.max_entries_per_vertex = out.max_entries_per_vertex.max(count);
        out.offsets.push(end);
    }
    Ok(Some(out))
}

pub(super) struct Ready {
    weights: Weights,
    mixed: Option<MorphRuntime>,
    pending: Option<Pending>,
    switching: bool,
    attachment_note: String,
    original_selection: Vec<ExpressionSet>,
    sets: Vec<ExpressionSet>,
    active: ExpressionSet,
    poses: Vec<PreviewPose>,
    mesh: MorphRuntime,
}
impl Ready {
    pub(super) fn publish(
        self,
        app: &mut StudioPrototype,
        points: Vec<AnnotationPoint>,
    ) -> Result<String> {
        let mut state = app.annotation_overlay.lock().ok().context("预览不可用")?;
        let mut next = state.clone();
        ensure!(
            next.publish_face_preview(points.clone(), self.poses),
            "标注已修改"
        );
        next.expression_set = self.active;
        ensure!(
            next.publish_preview_mesh(&points, self.mesh),
            "网格与动作不匹配"
        );
        let message = if let Some(staged) = self.pending {
            ensure!(
                state.shape_selection == self.original_selection,
                "选择已修改"
            );
            let model = app.current_model().context("模型已切换")?;
            let saved = app.annotation_saved.as_mut().context("标注尚未加载完毕")?;
            if app.face_draft.is_some()
                || !saved
                    .iter()
                    .filter(|p| p.set == AnnotationSet::Face)
                    .eq(points.iter())
            {
                crate::regen::commit_shape_inputs(&model, &points, app.face_draft.clone(), || {
                    staged.commit()
                })?;
                saved.retain(|p| p.set != AnnotationSet::Face);
                saved.extend(points);
                app.face_draft = None;
            } else {
                staged.commit()?;
            }
            if self.original_selection != self.sets {
                "未检测到可用舌头，已跳过舌部。已生成并保存"
            } else {
                "已生成并保存"
            }
        } else {
            "已恢复"
        };
        if !self.switching {
            next.shape_selection = self.sets.clone();
        }
        if self.switching {
            ensure!(
                state.shape_weights == self.weights && state.saved_shape_sets == self.sets,
                "预览已改变，请重新切换"
            );
        }
        next.set_shape_mix(self.weights, self.mixed);
        next.saved_shape_sets = self.sets;
        app.shape_selected = None;
        *state = next;
        Ok(format!(
            "{message} {} 套，当前预览 {}。{}",
            state.saved_shape_sets.len(),
            self.active.label(),
            self.attachment_note
        ))
    }
}
impl StudioPrototype {
    pub(crate) fn export_shape_glb(&mut self) {
        if self.annotation_busy() {
            return;
        }
        let state = self.annotation_state();
        if self.annotation_dirty() || self.face_draft.is_some() {
            self.annotation_note = "请先保存标注和部件，再导出".into();
            return;
        }
        if state.saved_shape_sets.is_empty() || state.shape_selection != state.saved_shape_sets {
            self.annotation_note = "请先按当前选择生成形态键".into();
            return;
        }
        let Some(input) = self.current_model() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.annotation_job_rx = Some(rx);
        self.annotation_note = "正在校验工程并导出 GLB…".into();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(|| -> Result<String> {
                let names: Vec<_> = ExpressionBatch::plan(&state.saved_shape_sets)?
                    .into_iter()
                    .flat_map(|p| p.names)
                    .collect();
                let stem = input.file_stem().context("缺少模型名")?.to_string_lossy();
                let mut output = input.with_file_name(format!("{stem}-studio.glb"));
                let mut n = 1;
                while output.try_exists()? {
                    output = input.with_file_name(format!("{stem}-studio-{n}.glb"));
                    n += 1;
                }
                let report = model_core::export::export_checked(&input, &output, Some(&names))?;
                let empty = report["emptyTargets"].as_array().map_or(0, Vec::len);
                let pending = report["pendingParts"].as_array().map_or(0, Vec::len);
                Ok(format!(
                    "已导出 {} 键，空键 {empty}，待确认部件 {pending} · {}",
                    names.len(),
                    output.display()
                ))
            });
            let msg = match result {
                Ok(Ok(message)) => message,
                Ok(Err(err)) => format!("导出失败 · {err:#}"),
                Err(_) => "导出任务异常".into(),
            };
            let _ = tx.send(AnnotationJobEvent::TrackDone(msg));
        });
    }

    pub(crate) fn restore_saved_shapes_on_open(&mut self) {
        let state = self.annotation_state();
        if !state.loaded
            || self.annotation_busy()
            || !self.shared_rig.get().is_some_and(|r| {
                self.current_model().as_ref() == Some(&r.model_path) && r.preview_geometry.is_some()
            })
        {
            return;
        }
        // Consume once per published overlay. A temporary rig preview is not a saved batch.
        self.shape_restore_pending = false;
        if self.face_draft.is_some()
            || !state.saved_shape_sets.is_empty()
            || !self.part_pending.is_empty()
        {
            return;
        }
        if self
            .current_model()
            .and_then(|model| paths_for(&model).ok())
            .is_some_and(|paths| {
                paths
                    .file(Group::Morphs, "face-shapes-selected.bin")
                    .is_file()
            })
        {
            self.shape_batch(false, None);
        }
    }
    pub(crate) fn toggle_shape_set(&mut self, set: ExpressionSet) {
        if self.annotation_busy() {
            return;
        }
        if let Ok(mut state) = self.annotation_overlay.lock() {
            if state.shape_selection.contains(&set) {
                state.shape_selection.retain(|&s| s != set);
            } else {
                state.shape_selection.push(set);
            }
        }
    }
    pub(crate) fn shape_batch(&mut self, generate: bool, requested: Option<ExpressionSet>) {
        if self.annotation_busy() {
            return;
        }
        let snapshot = self.annotation_state();
        if !self.part_pending.is_empty() {
            self.annotation_note = "请先保存部件指定".into();
            return;
        }
        let Some(rig) = self
            .shared_rig
            .get()
            .filter(|r| snapshot.loaded && self.current_model().as_ref() == Some(&r.model_path))
        else {
            self.annotation_note = "模型尚未就绪".into();
            return;
        };
        let locators = rig.face_locators.clone();
        let available =
            ExpressionSet::available(&snapshot.shape_selection, locators.tongue.is_some());
        if generate && available.is_empty() {
            self.annotation_note = if snapshot.shape_selection.is_empty() {
                "请至少选择一套表情"
            } else {
                "未检测到可用舌头，已跳过舌部，原形态键包保持不变。"
            }
            .into();
            return;
        }
        self.face_player = None;
        let (tx, rx) = mpsc::channel();
        self.annotation_job_rx = Some(rx);
        self.shape_restore_pending = false;
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.shape_cancel = generate.then(|| Arc::clone(&cancel));
        self.annotation_note = if generate {
            "正在生成所选形态键…"
        } else {
            "正在读取形态键包…"
        }
        .into();
        std::thread::spawn(move || {
            let mut points = snapshot.points;
            points.retain(|p| p.set == AnnotationSet::Face);
            let poses = std::panic::catch_unwind(|| -> Result<Output> {
                let checkpoint = || -> Result<()> {
                    ensure!(
                        !cancel.load(std::sync::atomic::Ordering::Relaxed),
                        "已取消生成"
                    );
                    Ok(())
                };
                checkpoint()?;
                let g = rig.preview_geometry.as_ref().context("缺少头壳几何")?;
                let path =
                    paths_for(&rig.model_path)?.file(Group::Morphs, "face-shapes-selected.bin");
                let bytes = if generate {
                    let mut index = 0;
                    let total = available.len();
                    let pages = g.map_baked_sets(
                        &points,
                        &locators,
                        &snapshot.shape_selection,
                        |set| {
                            index += 1;
                            let _ = tx.send(AnnotationJobEvent::Progress(format!(
                                "正在生成 {} · {index}/{total}",
                                set.label()
                            )));
                        },
                        |batch, mesh| {
                            checkpoint()?;
                            let data = g.encode_shapes(&points, &locators, &mesh)?;
                            checkpoint()?;
                            Ok((batch, data))
                        },
                    )?;
                    let _ = tx.send(AnnotationJobEvent::Progress("正在校验并保存形态键…".into()));
                    pack(pages)?
                } else {
                    fs::read(&path).context("无法读取形态键包，请先生成")?
                };
                let pages = unpack(&bytes)?;
                let sets: Vec<_> = pages.iter().map(|p| p.0).collect();
                let active = requested.unwrap_or(sets[0]);
                ensure!(sets.contains(&active), "工程未生成 {}", active.label());
                let mut selected = None;
                let weights = if requested.is_some() {
                    snapshot.shape_weights.clone()
                } else {
                    Weights::new()
                };
                let mut delta = Vec::new();
                for ((set, page), batch) in pages.into_iter().zip(ExpressionBatch::plan(&sets)?) {
                    checkpoint()?;
                    let mut mesh = g.decode_shapes(&points, &locators, set, page)?;
                    mesh.names[1..].clone_from_slice(&batch.names);
                    if set == active {
                        selected = Some(mesh);
                    } else {
                        accumulate(&mesh, &weights, &mut delta)?;
                    }
                }
                let mesh = selected.context("未找到预览页")?;
                let mixed = with_overlay(&mesh, delta)?;
                let mut poses = preview_set(&points, &locators, active)?;
                ensure!(
                    poses
                        .iter()
                        .map(|p| &p.label)
                        .eq(active.channel_names()?.iter()),
                    "预览动作顺序错误"
                );
                for (pose, label) in poses.iter_mut().zip(&mesh.names) {
                    pose.label.clone_from(label);
                }
                let pending = if generate {
                    checkpoint()?;
                    Some(Pending::stage(path, &bytes)?)
                } else {
                    None
                };
                Ok(Output::Batch(Ready {
                    pending,
                    switching: requested.is_some(),
                    attachment_note: {
                        let still = g.stationary_attachments(&mesh);
                        if still.is_empty() || !matches!(active, ExpressionSet::Arkit | ExpressionSet::Audio2Face) {
                            String::new()
                        } else {
                            format!("{}在当前表情集中没有位移。请检查部件指定，使用独立自动绑定时可改为“跟随面部皮肤”后重新生成。",still.join("、"))
                        }
                    },
                    original_selection: snapshot.shape_selection.clone(),
                    sets,
                    active,
                    poses,
                    mesh,
                    weights,
                    mixed,
                }))
            })
            .map_err(|_| "形态键任务异常".to_owned())
            .and_then(|r| r.map_err(|e| format!("形态键未更新 · {e:#}")));
            let _ = tx.send(AnnotationJobEvent::FacePreview(PreviewResult {
                locators,
                points,
                poses,
            }));
        });
    }
}

#[test]
#[ignore = "requires an isolated project with a saved shape batch"]
fn reopen_saved_shape_batch() -> Result<()> {
    use model_core::{
        annotation::{face_annotation_points, lip_sides},
        face::faceit::load_document,
        loader::{self, expression_preview::PreviewGeometry},
    };
    let input = std::env::var_os("FACEIT_REOPEN_MODEL").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../workspace/characters/nren-12_preview.glb")
    }).canonicalize()?;
    let path = paths_for(&input)?.file(Group::Morphs, "face-shapes-selected.bin");
    let root =
        PathBuf::from(std::env::var_os("MODEL_BONES_STUDIO_WORKDIR").context("缺少隔离工程")?)
            .canonicalize()?;
    ensure!(path.canonicalize()?.starts_with(root));
    let bytes = fs::read(&path)?;
    let mut points = face_annotation_points(&load_document(&input)?.context("缺少标注")?);
    lip_sides::append(&input, &mut points)?;
    let character = loader::load_glb(&input)?;
    let loc = loader::mouth::build_faceit_locators(&character);
    let shell = loader::welded_head_shell(&character).context("缺少头壳")?;
    let g = PreviewGeometry::capture(&character, shell).context("缺少部件")?;
    let pages = unpack(&bytes)?;
    let sets: Vec<_> = pages.iter().map(|p| p.0).collect();
    let mut names = std::collections::HashSet::new();
    for ((set, page), batch) in pages.into_iter().zip(ExpressionBatch::plan(&sets)?) {
        let mut mesh = g.decode_shapes(&points, &loc, set, page)?;
        ensure!(mesh.names.len() == batch.names.len() + 1 && mesh.touched_vertices > 0);
        let mut poses = preview_set(&points, &loc, set)?;
        ensure!(poses.iter().map(|p| &p.label).eq(set.channel_names()?.iter()));
        mesh.names[1..].clone_from_slice(&batch.names);
        for (pose, label) in poses.iter_mut().zip(&mesh.names) {
            pose.label.clone_from(label);
        }
        let mut overlay = crate::render::AnnotationOverlayState::default();
        overlay.loaded = true;
        overlay.points = points.clone();
        ensure!(overlay.publish_face_preview(points.clone(), poses));
        ensure!(overlay.publish_preview_mesh(&points, mesh));
        overlay.saved_shape_sets = sets.clone();
        overlay.touch();
        ensure!(overlay.preview_mesh.is_some() && overlay.saved_shape_sets == sets);
        for name in batch.names {
            ensure!(names.insert(name));
        }
    }
    assert_eq!(
        names.len(),
        std::env::var("EXPECTED_SHAPES")?.parse::<usize>()?
    );
    assert!(fs::read(path)? == bytes);
    println!("restored {} unique keys without regenerating", names.len());
    Ok(())
}

#[test]
fn staged_batch_only_replaces_on_commit() -> Result<()> {
    let root = std::env::temp_dir().join(format!("studio-shape-stage-{}", std::process::id()));
    fs::create_dir(&root)?;
    let target = root.join("selected.bin");
    Pending::stage(target.clone(), b"first")?.commit()?;
    let queued = Pending::stage(target.clone(), b"stale")?;
    let stale_path = queued.temp.clone();
    let mut cancel = Some(Arc::new(std::sync::atomic::AtomicBool::new(true)));
    assert!(super::super::accept_preview(&mut cancel, queued).is_none());
    assert!(cancel.is_none() && !stale_path.try_exists()?);
    assert_eq!(super::super::accept_preview(&mut cancel, 42), Some(42));
    assert_eq!(fs::read(&target)?, b"first");
    Pending::stage(target.clone(), b"second")?.commit()?;
    let backup = target.with_added_extension("bak");
    assert_eq!(fs::read(&target)?, b"second");
    assert_eq!(fs::read(&backup)?, b"first");
    fs::remove_file(&backup)?;
    // Simulate a backup destination that cannot be written as a file.
    fs::create_dir(&backup)?;
    let failed = Pending::stage(target.clone(), b"third")?;
    let temp = failed.temp.clone();
    assert!(failed.commit().is_err());
    assert!(!temp.try_exists()?);
    assert_eq!(fs::read(&target)?, b"second");
    fs::remove_dir(backup)?;
    fs::remove_file(target)?;
    fs::remove_dir(root)?;
    Ok(())
}

#[test]
fn relative_overlay_keeps_original_and_separate_names() -> Result<()> {
    let mut page = MorphRuntime {
        names: vec!["neutral".into(), "tongueOut".into()],
        offsets: vec![0, 2, 3, 3],
        entries: vec![[2., 0., 0., 0.], [6., 0., 0., 1.], [0., 4., 0., 1.]],
        max_entries_per_vertex: 2,
        touched_vertices: 2,
    };
    let weights = Weights::from([("tongueOut".into(), 0.25), ("tongueOut.001".into(), 0.5)]);
    let mut delta = Vec::new();
    accumulate(&page, &Weights::new(), &mut delta)?;
    assert!(with_overlay(&page, delta.clone())?.is_none());
    accumulate(&page, &weights, &mut delta)?;
    page.names[1] = "tongueOut.001".into();
    accumulate(&page, &weights, &mut delta)?;
    assert_eq!(delta, [[3., 0., 0.], [0., 3., 0.], [0.; 3]]);
    assert!(with_overlay(&page, vec![[0.; 3]]).is_err());
    let mixed = with_overlay(&page, delta)?.unwrap();
    assert_eq!(mixed.offsets, [0, 3, 5, 5]);
    assert_eq!(mixed.entries[2], [3., 0., 0., 2.]);
    assert_eq!(mixed.entries[4], [0., 3., 0., 2.]);
    assert_eq!(page.entries.len(), 3);
    assert_eq!(page.names.len(), 2);
    Ok(())
}

#[test]
fn batch_order_and_damage() -> Result<()> {
    let sets = [ExpressionSet::Tongue, ExpressionSet::Arkit];
    let mut bytes = pack(
        ExpressionBatch::plan(&sets)?
            .into_iter()
            .enumerate()
            .map(|(i, b)| (b, vec![i as u8]))
            .collect(),
    )?;
    assert_eq!(
        unpack(&bytes)?,
        vec![(sets[0], &[0u8][..]), (sets[1], &[1u8][..])]
    );
    bytes.pop();
    assert!(unpack(&bytes).is_err());
    Ok(())
}
