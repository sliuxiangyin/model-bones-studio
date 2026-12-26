use super::{Pixels, Point, StudioPrototype, Vec3};
use anyhow::{Context, Result, ensure};
use glam::Vec2;
use model_core::{
    face::control_rig::{ControlClip, ControlRig, Controls},
    project::{self, Group},
};
#[derive(Clone, Copy)]
pub(crate) enum ClipAction {
    Previous,
    Next,
    Save,
    Load,
    Inverse,
    Erase,
    Bind,
    Unbind,
    BakeTrack,
    ReverseTrack,
    ReadReverse,
    Jump(bool),
    Shift(i32),
    Duplicate,
    Mirror,
    MirrorTrack,
    ReadMirror,
}

#[path = "control_manage.rs"]
mod manage;
#[path = "control_store.rs"]
mod store;
pub(crate) use store::TrackJob;
pub(crate) use manage::{RigEdit, load_config};
#[derive(Clone, Copy)]
pub(crate) enum DragKind {
    Axis,
    Shape,
    Slider(&'static str),
    Gain,
    AutoClose,
    Custom,
    Pad,
    Gaze,
    Target,
    Depth,
    Tracking,
    Timeline,
    User(usize),
    Eye(bool),
    EyeDepth(bool),
}
#[path = "control_pick.rs"]
mod pick;
use pick::{captured_axis, nearest_axis};
impl StudioPrototype {
    pub(crate) fn shape_asset(&mut self, save: bool) {
        if self.annotation_busy() {
            return;
        }
        self.annotation_note = self
            .transfer_shapes(save)
            .unwrap_or_else(|e| format!("形态键操作失败 · {e:#}"));
    }
    fn transfer_shapes(&self, save: bool) -> Result<String> {
        use model_core::annotation::AnnotationSet;
        let s = self.annotation_state();
        let model = self.current_model().context("缺少模型")?;
        let rig = self
            .shared_rig
            .get()
            .filter(|r| r.model_path == model)
            .context("模型已切换")?;
        ensure!(
            self.part_pending.is_empty() && s.face_preview.is_some(),
            "请先保存部件并生成面骨"
        );
        let geometry = rig.preview_geometry.as_ref().context("缺少头壳几何")?;
        let rows: Vec<_> = s
            .points
            .iter()
            .filter(|p| p.set == AnnotationSet::Face)
            .cloned()
            .collect();
        let path = project::paths_for(&model)?.file(
            Group::Morphs,
            &format!("face-shapes-{:?}.bin", s.expression_set),
        );
        if save {
            let mesh = s.preview_runtime().context("请先计算表情网格")?;
            let bytes = geometry.encode_shapes(&rows, &rig.face_locators, mesh)?;
            store::replace(&path, &bytes)?;
            Ok(format!(
                "已保存 {} 个通道的顶点位移，含中性姿态",
                mesh.names.len()
            ))
        } else {
            ensure!(s.preview_mesh.is_none(), "请先返回骨架预览");
            let bytes = std::fs::read(path).context("无法读取当前动作集的形态键")?;
            let mesh =
                geometry.decode_shapes(&rows, &rig.face_locators, s.expression_set, &bytes)?;
            let mut state = self.annotation_overlay.lock().ok().context("预览不可用")?;
            ensure!(
                state.expression_set == s.expression_set
                    && state.preview_mesh.is_none()
                    && state.publish_preview_mesh(&rows, mesh),
                "预览已变更"
            );
            Ok("已从工程恢复形态键网格".into())
        }
    }
    pub(super) fn control_pointer(&mut self, p: Point<Pixels>, start: bool) -> Option<bool> {
        let (x, y, w, h) = self.image_rect?;
        let view = self.annotation_view_projection()?;
        let mut state = self.annotation_overlay.lock().ok()?;
        let mouse = Vec2::new(p.x.as_f32(), p.y.as_f32());
        let project = |v: Vec3| {
            let q = view * Vec3::new(v.x, v.z, -v.y).extend(1.);
            (
                Vec2::new(
                    x + w * 0.5 * (1. + q.x / q.w),
                    y + h * 0.5 * (1. - q.y / q.w),
                ),
                q.w,
            )
        };
        if !start && let Some((name, _)) = &state.control_drag {
            let rig = ControlRig::embedded().ok()?;
            let c = state.preview_controls.as_ref()?;
            let layout = state.control_layout.as_ref()?;
            if let Some(k) = name
                .strip_prefix("@g")
                .and_then(|s| s.parse::<usize>().ok())
            {
                let (_, h) = layout.gaze_axes(c).into_iter().nth(k)?;
                let axis = k % 3;
                let group = k / 3;
                let Some(step) = pick::gaze_step(
                    mouse,
                    project(h.start),
                    project(h.end),
                    state.gaze_grab,
                    h.start.distance(h.end),
                    layout.eye_distance(group == 2),
                ) else {
                    return Some(true);
                };
                let c = state.preview_controls.as_mut()?;
                if group == 0 {
                    let mut v = c.look_at();
                    v[axis] = (v[axis] + step).clamp(-1., if axis == 1 { 0.9 } else { 1. });
                    c.set_look_at(v).ok()?;
                } else {
                    let mut v = c.eye_offsets()[group - 1];
                    v[axis] = (v[axis] + step).clamp(-1., 1.);
                    c.set_eye_offset(group == 2, v).ok()?;
                }
                state.touch();
                return Some(true);
            }
            if let Some(i) = name
                .strip_prefix("@s")
                .and_then(|s| s.parse::<usize>().ok())
            {
                let s = state.rig_config.sliders.get(i)?.clone();
                let h = layout.slider_handle(c, i, &s)?;
                let (_, v) = pick::axis_sample(mouse, project(h.start), project(h.end))?;
                s.apply(state.preview_controls.as_mut()?, v).ok()?;
                state.touch();
                return Some(true);
            }
            let other = rig.opposite_axis(c, name);
            let axes = std::iter::once(name.as_str()).chain(other).filter_map(|n| {
                let h = layout.axis_handle(c, n)?;
                Some((n.to_owned(), project(h.start), project(h.end)))
            });
            let Some((selected, value)) = captured_axis(mouse, name, other, axes) else {
                return Some(true);
            };
            rig.set_fraction(
                state.preview_controls.as_mut()?,
                &selected,
                value.clamp(0., 1.),
            )
            .ok()?;
            state.control_selected = Some(selected);
            state.control_hover = None;
            state.touch();
            return Some(true);
        }
        let hit = nearest_axis(
            mouse,
            state
                .control_axes()
                .into_iter()
                .map(|(name, h)| (name, project(h.start), project(h.end))),
        );
        if !start {
            let hover = hit.map(|(name, _)| name);
            let found = hover.is_some();
            if state.control_hover != hover {
                state.control_hover = hover;
                state.touch();
            }
            return found.then_some(true);
        }
        let (name, value) = hit?;
        let rig = ControlRig::embedded().ok()?;
        let mut effective = state.effective_controls()?;
        if name.starts_with("@g") {
            state.control_layout.as_ref()?.bind_gaze(&mut effective);
            state.gaze_grab = value;
        }
        if let Some(i) = name
            .strip_prefix("@s")
            .and_then(|v| v.parse::<usize>().ok())
        {
            state
                .rig_config
                .sliders
                .get(i)?
                .apply(&mut effective, value)
                .ok()?;
        }
        self.face_player = None;
        state.control_drag = Some((name.clone(), state.preview_controls.clone()));
        state.preview_controls = Some(effective);
        state.custom_slider = None;
        if name.starts_with('@') {
            state.control_hover = Some(name);
            state.touch();
            return Some(true);
        }
        state.control_selected = Some(name.clone());
        state.control_hover = Some(name.clone());
        rig.set_fraction(state.preview_controls.as_mut()?, &name, value.clamp(0., 1.))
            .ok()?;
        state.touch();
        Some(true)
    }
    pub(super) fn finish_control_drag(&self, cancel: bool) -> bool {
        let Ok(mut s) = self.annotation_overlay.lock() else {
            return false;
        };
        let Some((_, old)) = s.control_drag.take() else {
            return false;
        };
        if cancel {
            s.preview_controls = old;
            s.control_hover = None;
            s.touch();
        } else {
            s.custom_slider = None;
            s.touch();
        }
        true
    }
    pub(crate) fn edit_control_key(&mut self, action: ClipAction) {
        if self.annotation_busy() {
            return;
        }
        self.face_player = None;
        self.finish_control_drag(false);
        if matches!(action, ClipAction::BakeTrack | ClipAction::ReverseTrack) {
            self.annotation_note = self.start_track(matches!(action, ClipAction::ReverseTrack))
                .unwrap_or_else(|e| format!("启动烘焙失败 · {e:#}"));
            return;
        }
        self.annotation_note = self
            .control_key(action)
            .unwrap_or_else(|e| format!("表情编辑失败 · {e:#}"));
    }
    fn control_key(&self, action: ClipAction) -> Result<String> {
        use ClipAction::*;
        if matches!(action, Mirror) {
            let mut state = self.annotation_overlay.lock().ok().context("预览不可用")?;
            ensure!(
                state.expression_set == model_core::face::expression_set::ExpressionSet::Arkit,
                "仅支持 ARKit 镜像"
            );
            let mirrored = state
                .preview_controls
                .as_ref()
                .context("请开启组合表情")?
                .mirrored()?;
            state.preview_controls = Some(mirrored);
            state.custom_slider = None;
            state.control_drag = None;
            state.touch();
            return Ok("已左右镜像当前组合，尚未写入关键帧".into());
        }
        if matches!(action, Unbind) {
            let mut state = self.annotation_overlay.lock().ok().context("预览不可用")?;
            state.custom_slider = None;
            state.touch();
            return Ok("已解除自定义滑块，保留当前组合".into());
        }
        if matches!(action, Previous | Next) {
            let mut state = self.annotation_overlay.lock().ok().context("预览不可用")?;
            state.control_frame = if matches!(action, Next) {
                state.control_frame.saturating_add(1)
            } else {
                state.control_frame.saturating_sub(1)
            };
            return Ok(format!("第 {} 帧，读取可恢复该帧", state.control_frame));
        }
        self.edit_saved_clip(action)
    }
    fn edit_saved_clip(&self, action: ClipAction) -> Result<String> {
        use ClipAction::*;
        let s = self.annotation_state();
        let names = s.preview_names().context("请先计算网格")?;
        let model = self.current_model().context("缺少模型")?;
        ensure!(
            self.shared_rig.get().is_some_and(|r| r.model_path == model),
            "模型已切换"
        );
        let project = project::paths_for(&model)?;
        let kind = match action {
            ReadReverse => "inverse",
            ReadMirror => "mirror",
            _ => "controls",
        };
        let path = project.file(
            Group::Morphs,
            &format!("face-{kind}-{:?}.json", s.expression_set),
        );
        let frame = s.control_frame;
        let mut clip = match std::fs::read(&path) {
            Ok(bytes) => ControlClip::decode(&bytes, s.expression_set, names)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && matches!(action, Save) => {
                ControlClip::new(s.expression_set, names)?
            }
            Err(e) => return Err(e).context("无法读取当前动作集存档"),
        };
        match action {
            Save => {
                let mut c = s.preview_controls.clone().context("请开启组合表情")?;
                c.target_mask.get_or_insert_with(|| s.rig_config.excluded.clone());
                clip.insert(frame, &c)?;
            }
            Erase => ensure!(clip.erase(frame), "当前帧没有关键帧"),
            Bind => {
                let target = clip.read(frame, false)?;
                let mut state = self.annotation_overlay.lock().ok().context("预览不可用")?;
                ensure!(state.preview_mesh == s.preview_mesh, "预览已变更");
                let start = state.preview_controls.clone().context("请开启组合表情")?;
                state.custom_slider = Some(std::sync::Arc::new(
                    model_core::face::control_rig::CustomSlider {
                        frame,
                        start,
                        target,
                        amount: 0.,
                    },
                ));
                state.touch();
                return Ok(format!("自定义滑块已连接至第 {frame} 帧快照"));
            }
            MirrorTrack => {
                let copy = clip.mirrored()?;
                let destination = project.file(
                    Group::Morphs,
                    &format!("face-mirror-{:?}.json", s.expression_set),
                );
                store::replace(&destination, &serde_json::to_vec(&copy)?)?;
                return Ok("已另存整段镜像，原控制轨道保持不变".into());
            }
            Shift(_) | Duplicate | Jump(_) | Load | Inverse | ReadReverse | ReadMirror => {
                let dest = match action {
                    Jump(forward) => clip.adjacent(frame, forward)?,
                    Shift(delta) => frame.checked_add_signed(delta).context("目标帧越界")?,
                    Duplicate => frame.checked_add(1).context("目标帧越界")?,
                    _ => frame,
                };
                if matches!(action, Shift(_) | Duplicate) {
                    clip.relocate(frame, dest, matches!(action, Duplicate))?;
                    store::replace(&path, &serde_json::to_vec(&clip)?)?;
                }
                let frame = dest;
                let controls = if matches!(action, Inverse) {
                    clip.read(frame, true)?
                } else {
                    clip.sample(frame)?
                };
                let mut state = self.annotation_overlay.lock().ok().context("预览不可用")?;
                ensure!(state.preview_mesh == s.preview_mesh, "预览已变更");
                state.custom_slider = None;
                state.control_frame = frame;
                state.preview_controls = Some(controls);
                state.show_face = true;
                state.touch();
                return Ok(format!("已恢复第 {frame} 帧"));
            }
            Previous | Next | Unbind | Mirror | BakeTrack | ReverseTrack => unreachable!(),
        }
        store::replace(&path, &serde_json::to_vec(&clip)?)?;
        Ok(format!(
            "第 {frame} 帧已{}",
            if matches!(action, Save) {
                "保存控制量与烘焙权重"
            } else {
                "移除"
            }
        ))
    }
    pub(crate) fn drag_face_axis(&mut self, pos: [f32; 2], kind: DragKind) {
        if matches!(kind, DragKind::Timeline) {
            self.seek_face_clip(pos[0]);
            return;
        }
        self.face_player = None;
        let shape_name = self.shape_selected.clone();
        if let Ok(mut state) = self.annotation_overlay.lock() {
            let value = pos[0];
            if matches!(kind, DragKind::Custom) {
                if let Some(s) = state.custom_slider.as_mut()
                    && let Ok(c) = s.start.blend(&s.target, value)
                {
                    std::sync::Arc::make_mut(s).amount = value;
                    state.preview_controls = Some(c);
                    state.touch();
                }
                return;
            }
            state.custom_slider = None;
            let Some(pose_name) = state.preview_pose().map(|p| p.label.clone()) else {
                return;
            };
            let Ok(rig) = ControlRig::embedded() else {
                return;
            };
            if state.preview_controls.is_none() {
                let names = super::preview_channel_names(&state);
                let mut c = Controls::for_set(state.expression_set, &names);
                if pose_name != "neutral" && rig.set(&mut c, &pose_name, 1.).is_err() {
                    return;
                }
                state.preview_controls = Some(c);
            }
            let name = state
                .active_control_name()
                .unwrap_or_else(|| pose_name.clone());
            let fallback_shape = if matches!(kind, DragKind::Shape) && shape_name.is_none() {
                super::face_panel::preview_channel_names(&state)
                    .into_iter()
                    .nth(1)
            } else {
                None
            };
            let slider = if let DragKind::User(i) = kind {
                state.rig_config.sliders.get(i).cloned()
            } else {
                None
            };
            let layout = state.control_layout.clone();
            let Some(c) = state.preview_controls.as_mut() else {
                return;
            };
            if matches!(
                kind,
                DragKind::Target
                    | DragKind::Depth
                    | DragKind::Tracking
                    | DragKind::Eye(_)
                    | DragKind::EyeDepth(_)
            ) && let Some(layout) = layout
            {
                layout.bind_gaze(c);
            }
            let result = match kind {
                DragKind::Shape => {
                    match shape_name.as_deref().map(str::to_owned).or(fallback_shape) {
                        Some(target) if target != "neutral" => rig.set_fraction(c, &target, value),
                        _ => return,
                    }
                }
                DragKind::Slider(target) => rig.set_fraction(c, target, value),
                DragKind::User(_) => {
                    if let Some(s) = slider {
                        s.apply(c, value)
                    } else {
                        return;
                    }
                }
                DragKind::Eye(r) | DragKind::EyeDepth(r) => {
                    let mut offset = c.eye_offsets()[r as usize];
                    if matches!(kind, DragKind::Eye(_)) {
                        offset[0] = 2. * pos[0] - 1.;
                        offset[2] = 1. - 2. * pos[1];
                    } else {
                        offset[1] = 2. * value - 1.;
                    }
                    c.set_eye_offset(r, offset)
                }
                DragKind::Gain => rig.set_gain(c, &name, 2. * value),
                DragKind::Pad => c.set_pad(&name, pos),
                DragKind::Gaze => c.set_gaze_pad(pos),
                DragKind::Target | DragKind::Depth | DragKind::Tracking => {
                    let [x, y, z, t] = c.look_at();
                    let target = match kind {
                        DragKind::Target => [2. * pos[0] - 1., y, 1. - 2. * pos[1], t],
                        DragKind::Depth => [x, 1.9 * value - 1., z, t],
                        _ => [x, y, z, value],
                    };
                    c.set_look_at(target)
                }
                DragKind::AutoClose => rig.set_auto_close(c, value),
                _ => rig.set_fraction(c, &name, value),
            };
            if result.is_ok() {
                state.touch();
            }
        }
    }
}
