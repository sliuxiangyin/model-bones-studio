use super::*;
use model_core::face::{
    control_rig::{ControlLayout, RigConfig, SliderDef},
    expression_set::ExpressionSet,
};
use std::{collections::BTreeMap, fs, path::Path};
#[derive(Clone)]
pub(crate) enum RigEdit {
    Generate,
    Update,
    Connect,
    Group(String),
    Target(String),
    Add,
    Remove(usize),
    Rename(usize, String),
    Up(usize),
    Range(usize),
    Link(usize),
    Gain(usize, f32),
    Export,
    Import,
}
fn path(model: &Path, set: ExpressionSet, kind: &str) -> Result<std::path::PathBuf> {
    Ok(project::paths_for(model)?.file(Group::Morphs, &format!("face-{kind}-{set:?}.json")))
}
pub(crate) fn load_config(model: &Path, set: ExpressionSet) -> Result<RigConfig> {
    match fs::read(path(model, set, "rig")?) {
        Ok(b) => RigConfig::decode(&b, &set.channel_names()?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e.into()),
    }
}
fn toggle(set: &mut std::collections::BTreeSet<String>, key: String) {
    if !set.remove(&key) {
        set.insert(key);
    }
}
pub(super) fn change(cfg: &mut RigConfig, action: RigEdit, active: Option<String>) -> Result<()> {
    use RigEdit::*;
    let channel = || active.clone().context("请在表情页选择通道");
    let sliders = &mut cfg.sliders;
    match action {
        Generate => ensure!(cfg.revision == 0, "已有控制器，请使用更新"),
        Update => ensure!(cfg.revision > 0, "请先生成控制器"),
        Connect => cfg.connected = !cfg.connected,
        Group(k) => toggle(&mut cfg.hidden, k),
        Target(k) => toggle(&mut cfg.excluded, k),
        Add => {
            let n = channel()?;
            sliders.push(SliderDef {
                name: format!(
                    "滑块 {}",
                    cfg.revision.checked_add(1).context("修订号已满")?
                ),
                signed: false,
                links: BTreeMap::from([(n, 1.)]),
            });
        }
        Up(i) if i > 0 && i < sliders.len() => sliders.swap(i - 1, i),
        Remove(i) if i < sliders.len() => {
            cfg.regions.remove(&sliders.remove(i).name);
        }
        Rename(i, n) => {
            let s = sliders.get_mut(i).context("滑块已移除")?;
            let old = std::mem::replace(&mut s.name, n.trim().to_owned());
            if let Some(region) = cfg.regions.remove(&old) {
                cfg.regions.insert(s.name.clone(), region);
            }
        }
        Range(i) => {
            let s = sliders.get_mut(i).context("滑块已移除")?;
            s.signed = !s.signed;
        }
        Link(i) => {
            let n = channel()?;
            let s = sliders.get_mut(i).context("滑块已移除")?;
            if s.links.remove(&n).is_none() {
                s.links.insert(n, 1.);
            }
        }
        Gain(i, v) => {
            let n = channel()?;
            *sliders
                .get_mut(i)
                .and_then(|s| s.links.get_mut(&n))
                .context("请先关联当前通道")? = v;
        }
        _ => anyhow::bail!("操作无效"),
    }
    Ok(())
}
impl StudioPrototype {
    pub(crate) fn rig_targets(&self) -> Vec<String> {
        self.shared_rig
            .get()
            .and_then(|r| {
                r.preview_geometry
                    .as_ref()
                    .map(|g| g.control_targets().into_iter().map(|(k, _)| k).collect())
            })
            .unwrap_or_default()
    }
    pub(crate) fn edit_rig(&mut self, action: RigEdit) {
        if self.annotation_busy() {
            return;
        }
        self.face_player = None;
        self.finish_control_drag(true);
        self.annotation_note = self
            .apply_rig(action)
            .unwrap_or_else(|e| format!("控制器 · {e:#}"));
    }
    fn apply_rig(&self, action: RigEdit) -> Result<String> {
        let model = self.current_model().context("缺少模型")?;
        let rig = self
            .shared_rig
            .get()
            .filter(|r| r.model_path == model)
            .context("模型已切换")?;
        let snapshot = self.annotation_state();
        let set = snapshot.expression_set;
        let names = set.channel_names()?;
        let mut cfg = load_config(&model, set)?;
        ensure!(cfg == snapshot.rig_config, "工程配置已变化，请重新生成面骨");
        let template = path(&model, set, "controller-template")?;
        let mut controls = snapshot.preview_controls.clone();
        if matches!(action, RigEdit::Target(_))
            && let Some(mask) = controls.as_mut().and_then(|c| c.target_mask.take())
        {
            cfg.excluded = mask;
        }
        match action {
            RigEdit::Export => {
                let portable = RigConfig {
                    sliders: cfg.sliders.clone(),
                    regions: cfg.regions.clone(),
                    ..Default::default()
                };
                let (bytes, format) = if set == ExpressionSet::Arkit {
                    match portable.export_template(&names) {
                        Ok(bytes) => (bytes, "FaceIt（原版加载倍率为 1）".to_owned()),
                        Err(e) => (
                            serde_json::to_vec_pretty(&portable)?,
                            format!("Studio（{e}）"),
                        ),
                    }
                } else {
                    (serde_json::to_vec_pretty(&portable)?, "Studio".to_owned())
                };
                store::replace(&template, &bytes)?;
                return Ok(format!("已保存 {format} · {}", template.display()));
            }
            RigEdit::Import => {
                cfg.import_template(&fs::read(&template)?, &names, true)?;
            }
            _ => change(&mut cfg, action.clone(), snapshot.active_control_name())?,
        }
        cfg.validate(&names)?;
        cfg.revision = cfg.revision.checked_add(1).context("修订号已满")?;
        let layout = if matches!(action, RigEdit::Generate | RigEdit::Update) {
            let rows: Vec<_> = snapshot
                .points
                .iter()
                .filter(|p| p.set == model_core::annotation::AnnotationSet::Face)
                .cloned()
                .collect();
            Some(std::sync::Arc::new(ControlLayout::fit(
                &rows,
                &rig.face_locators,
            )?))
        } else {
            snapshot.control_layout.clone()
        };
        ensure!(layout.is_some(), "请先生成面骨");
        if let Some(c) = &mut controls {
            for old in &snapshot.rig_config.sliders {
                if !cfg
                    .sliders
                    .iter()
                    .any(|s| s.links == old.links && s.signed == old.signed)
                {
                    c.clear_links(old);
                }
            }
        }
        let dest = path(&model, set, "rig")?;
        let bytes = serde_json::to_vec_pretty(&cfg)?;
        let mut state = self.annotation_overlay.lock().ok().context("预览不可用")?;
        ensure!(
            state.expression_set == set
                && state.points == snapshot.points
                && state.face_preview.is_some(),
            "预览已变化"
        );
        store::replace(&dest, &bytes)?;
        state.rig_config = cfg;
        state.control_layout = layout;
        state.preview_controls = controls;
        state.custom_slider = None;
        state.control_hover = None;
        state.touch();
        Ok(format!("控制器已保存 · 修订 {}", state.rig_config.revision))
    }
}
