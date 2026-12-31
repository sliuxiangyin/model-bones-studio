//! 指针控制队尾，渲染回传只交给队首。跨笔操作按输入顺序执行。
use super::{AppMode, StudioPrototype, history::EditHistory};
use crate::config::{HEIGHT, WIDTH};
use crate::render::{
    BrushAnswer, BrushAnswerKind, BrushCursor, BrushRequest, BrushRequestKind, BrushStroke,
    WeightBrush,
};
use crate::skinning::brush::WeightChange;
use gpui_kit::{Context, Pixels, Point};
use std::{
    collections::{HashMap, VecDeque},
    time::Instant,
};

#[cfg(test)]
#[path = "weight_brush_tests.rs"]
mod tests;

/// 屏幕像素的笔刷半径 → 参考帧（1280）的纵向半径。
///
/// 参考帧是正方形并被面板拉伸，屏幕上的 1px 在参考帧里纵向是 `WIDTH / 面板高`；
/// 横向由渲染层按面板宽高比还原，所以刷到的范围在面板上仍是圆。
pub(crate) fn frame_radius_from_screen(radius: f32, panel_height: f32) -> f32 {
    radius * WIDTH as f32 / panel_height.max(1.0)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BrushTool {
    Paint,
    Erase,
}
impl BrushTool {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Paint => "涂抹",
            Self::Erase => "擦除",
        }
    }
}

#[derive(Default)]
struct Stroke {
    id: u64,
    pending: Vec<BrushRequest>,
    inflight: usize,
    closed: bool,
    cancel: bool,
    clear: bool,
    changes: Vec<WeightChange>,
    index: HashMap<usize, usize>,
    locked: usize,
    no_slot: usize,
    covered: usize,
}

impl Stroke {
    fn accept(&mut self, answer: BrushAnswer) {
        let expected = if self.clear {
            BrushAnswerKind::Clear
        } else {
            BrushAnswerKind::Stroke
        };
        if self.id != answer.stroke_id || answer.kind != expected || self.inflight == 0 {
            return;
        }
        self.inflight -= 1;
        self.locked += answer.outcome.locked;
        self.no_slot += answer.outcome.no_slot;
        self.covered += answer.outcome.covered;
        // 渲染线程按提交顺序处理，同一顶点只保留原值和最终结果。
        for (vertex, before, after) in answer.changes {
            if let Some(&slot) = self.index.get(&vertex) {
                self.changes[slot].2 = after;
            } else {
                self.index.insert(vertex, self.changes.len());
                self.changes.push((vertex, before, after));
            }
        }
    }

    fn report(&self) -> String {
        let mut text = if self.changes.is_empty() && !self.clear && self.covered == 0 {
            "未命中主体表面。".to_string()
        } else {
            let action = if self.clear { "清除" } else { "修改" };
            format!("已{action} {} 个顶点的权重。", self.changes.len())
        };
        if self.locked > 0 {
            text.push_str("仅受该骨控制的权重已保留。");
        }
        if self.no_slot > 0 {
            text.push_str("部分顶点四槽已满，可提高力度。");
        }
        text
    }
}

#[path = "weight_save.rs"]
mod save;

enum Operation {
    Save,
    Paint(Stroke),
    History(bool),
}

pub(crate) struct WeightBrushState {
    pub(crate) open: bool,
    pub(crate) tool: BrushTool,
    pub(crate) strength: f32,
    pub(crate) falloff: f32,
    pub(crate) radius: f32,
    pub(crate) status_line: String,
    pub(crate) confirm_clear: Option<u32>,
    note: Option<(String, Instant)>,
    channel: WeightBrush,
    generation: u64,
    next_id: u64,
    active: Option<BrushStroke>,
    queue: VecDeque<Operation>,
    pub(crate) save: save::SaveState,
}

impl Default for WeightBrushState {
    fn default() -> Self {
        Self {
            open: false,
            tool: BrushTool::Paint,
            strength: 0.5,
            falloff: 0.5,
            radius: 60.,
            status_line: "还没有涂抹记录。".into(),
            confirm_clear: None,
            note: None,
            channel: WeightBrush::new(),
            generation: 0,
            next_id: 0,
            active: None,
            queue: VecDeque::new(),
            save: Default::default(),
        }
    }
}

impl WeightBrushState {
    pub(crate) fn has_uncommitted_weights(&self) -> bool {
        self.active.is_some() || !self.queue.is_empty() || self.save.busy() || self.save.dirty()
    }

    pub(crate) fn with_channel(channel: WeightBrush) -> Self {
        Self {
            channel,
            ..Default::default()
        }
    }

    // 仅模型或绑定被替换时丢弃队列。编号不能重用，旧模型的迟到回传会被忽略。
    pub(crate) fn end_and_clear(&mut self) {
        *self = Self {
            generation: self.channel.generation(),
            next_id: self.next_id,
            channel: self.channel.clone(),
            ..Self::default()
        };
    }

    fn begin(&mut self, sample: Option<BrushStroke>) {
        self.next_id += 1;
        self.confirm_clear = None;
        self.note = None;
        self.active = sample;
        self.queue.push_back(Operation::Paint(Stroke {
            id: self.next_id,
            clear: sample.is_none(),
            closed: sample.is_none(),
            ..Default::default()
        }));
    }

    fn finish(&mut self, cancel: bool) -> bool {
        if self.active.take().is_none() {
            return false;
        }
        if let Some(Operation::Paint(stroke)) = self.queue.back_mut() {
            stroke.closed = true;
            stroke.cancel = cancel;
        }
        true
    }

    fn receive(&mut self) -> bool {
        let answers = self.channel.take_answers();
        let changed = !answers.is_empty();
        if let Some(Operation::Paint(stroke)) = self.queue.front_mut() {
            for answer in answers {
                stroke.accept(answer);
            }
        }
        changed
    }

    // 只有队首可以发请求。恢复命令也走同一个 FIFO，下一笔读取恢复后的槽位。
    fn advance(&mut self, history: &mut EditHistory) -> Option<BrushRequestKind> {
        while let Some(op) = self.queue.front_mut() {
            if let Operation::Paint(stroke) = op {
                for request in stroke.pending.drain(..) {
                    if self.channel.push_for(self.generation, request) != 0 {
                        stroke.inflight += 1;
                    }
                }
                if !stroke.closed || stroke.inflight != 0 {
                    break;
                }
            }
            match self.queue.pop_front()? {
                Operation::Save => self.save.start(),
                Operation::History(redo) => {
                    let action = if redo { "恢复" } else { "撤销" };
                    if let Some(changes) = history.step_weights(redo) {
                        self.save.record(&changes, !redo);
                        self.status_line =
                            format!("已{action}一笔，涉及 {} 个顶点。", changes.len());
                        return Some(BrushRequestKind::Restore {
                            changes,
                            undo: !redo,
                        });
                    }
                    self.status_line = format!("没有可{action}的权重操作。");
                }
                Operation::Paint(mut stroke) => {
                    stroke.changes.retain(|(_, before, after)| before != after);
                    if stroke.cancel {
                        self.status_line = "已取消本笔。".into();
                        if !stroke.changes.is_empty() {
                            return Some(BrushRequestKind::Restore {
                                changes: stroke.changes,
                                undo: true,
                            });
                        }
                    } else {
                        self.status_line = stroke.report();
                        self.save.record(&stroke.changes, false);
                        history.record_weights(stroke.changes);
                    }
                }
            }
        }
        None
    }
}

impl StudioPrototype {
    /// 当前笔刷半径（参考帧口径）。
    ///
    /// 面板高度变化时，界面上的屏幕尺寸保持不变。
    pub(crate) fn brush_radius_frame(&self) -> f32 {
        let panel_height = self.image_rect.map(|rect| rect.3).unwrap_or(HEIGHT as f32);
        frame_radius_from_screen(self.weight_brush.radius, panel_height)
    }

    pub(crate) fn toggle_weight_brush(&mut self, cx: &mut Context<Self>) {
        if self.partition.is_some() {
            self.status = "请先关闭身体分区工具，确认或放弃草稿".into();
            self.mode_menu_open=false;
            return;
        }
        if !self.weight_brush.open && (self.bottom.running || self.model_open_rx.is_some()) {
            self.status = "请等待识别与绑定结束，再编辑权重".into();
            cx.notify();
            return;
        }
        if self.weight_brush.open {
            self.end_weight_drag();
            self.weight_brush.open = false;
        } else if self.shared_rig.get().is_none() {
            self.status = "模型尚未加载完成，暂不能涂抹权重".into();
        } else if self.app_mode == AppMode::Edit && self.sculpt_camera.is_none() {
            self.weight_brush.open = true;
            self.shared_rig
                .set_skin_view(crate::render::service::SkinView::Weight);
            self.sync_weight_sliders(cx);
            self.inspector_tab = super::InspectorTab::Bone;
        }
        cx.notify();
    }

    pub(crate) fn set_weight_tool(&mut self, tool: BrushTool, cx: &mut Context<Self>) {
        self.end_weight_drag();
        self.weight_brush.tool = tool;
        cx.notify();
    }
    pub(crate) fn set_weight_strength(&mut self, value: f32, cx: &mut Context<Self>) {
        self.weight_brush.strength = value.clamp(0.05, 1.);
        cx.notify();
    }
    pub(crate) fn set_weight_falloff(&mut self, value: f32, cx: &mut Context<Self>) {
        self.weight_brush.falloff = value.clamp(0., 1.);
        cx.notify();
    }
    pub(crate) fn set_weight_radius(&mut self, value: f32, cx: &mut Context<Self>) {
        self.weight_brush.radius = value.clamp(10., 300.);
        cx.notify();
    }

    fn brush_target(&self) -> Result<u32, &'static str> {
        if !self.weight_brush.open
            || self.app_mode != AppMode::Edit
            || self.sculpt_camera.is_some()
            || self.annotation_adjust_active
            || self.annotation_busy()
            || self.model_open_rx.is_some()
            || self.bake_confirm
            || self.bake_rx.is_some()
            || self.auto_detect_progress.is_some()
        {
            return Err("当前无法修改权重，请等待操作结束。");
        }
        let index = self.selected().ok_or("请先选择需要调整权重的骨骼")?;
        let rig = self.shared_rig.get().ok_or("模型尚未加载完成")?;
        let bone = rig.skeleton.bones.get(index).ok_or("请重新选择骨骼")?;
        if !bone.deform {
            return Err("当前骨骼为控制骨，不支持权重涂抹");
        }
        Ok(index as u32)
    }

    fn checked_target(&mut self) -> Option<u32> {
        match self.brush_target() {
            Ok(bone) => Some(bone),
            Err(reason) => {
                self.status = reason.into();
                self.weight_brush.note = Some((reason.into(), Instant::now()));
                None
            }
        }
    }

    pub(crate) fn clear_weight_bone(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let confirm = self.weight_brush.confirm_clear.take();
        self.end_weight_drag();
        let Some(bone) = self.checked_target() else {
            return;
        };
        if confirm != Some(bone) {
            self.weight_brush.confirm_clear = Some(bone);
            return;
        }
        self.weight_brush.begin(None);
        self.submit_sample(BrushRequestKind::ClearBone { bone });
    }

    fn brush_request(&self, kind: BrushRequestKind) -> BrushRequest {
        let camera = self
            .camera
            .lock()
            .map(|g| *g)
            .unwrap_or(crate::render::CameraState {
                orthographic: false,
                yaw: 0.,
                pitch: 0.12,
                zoom: 0.7,
                pan_x: 0.,
                pan_y: 0.,
            });
        let pose = self
            .pose
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| crate::pose::PoseState::rest(crate::config::RUNTIME_JOINT_CAPACITY));
        let aspect = self.viewport_aspect.lock().map(|g| *g).unwrap_or(1.);
        BrushRequest {
            stroke_id: self.weight_brush.next_id,
            kind,
            camera,
            pose,
            aspect,
        }
    }

    fn submit_sample(&mut self, kind: BrushRequestKind) {
        let request = self.brush_request(kind);
        if let Some(Operation::Paint(stroke)) = self.weight_brush.queue.back_mut() {
            stroke.pending.push(request);
        }
        self.advance_brush();
    }

    fn advance_brush(&mut self) {
        while let Some(kind) = self.weight_brush.advance(&mut self.history) {
            self.weight_brush
                .channel
                .push_for(self.weight_brush.generation, self.brush_request(kind));
        }
    }

    pub(crate) fn poll_weight_brush(&mut self) -> bool {
        if self.weight_brush.generation != self.weight_brush.channel.generation() {
            self.weight_brush.end_and_clear();
            self.history.clear_weights();
            return true;
        }
        let saved = self.weight_brush.save.poll();
        if saved {
            self.status = self.weight_brush.save.message.clone();
            if self.status.contains("失败") || self.status.contains("中断") {
                self.project_alert = Some(self.status.clone());
            }
        }
        let changed = self.weight_brush.receive() || saved;
        if changed {
            self.advance_brush();
        }
        changed
    }

    pub(crate) fn weight_brush_pointer_down(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.weight_brush.open {
            return false;
        }
        self.end_weight_drag();
        cx.notify();
        let Some((x, y)) = self.image_pixel(position) else {
            return true;
        };
        let Some(bone) = self.checked_target() else {
            return true;
        };
        let radius = self.brush_radius_frame();
        let brush = &mut self.weight_brush;
        let sample = BrushStroke {
            bone,
            center: [x, y],
            radius,
            strength: brush.strength,
            falloff: brush.falloff,
            erase: brush.tool == BrushTool::Erase,
        };
        brush.begin(Some(sample));
        self.submit_sample(BrushRequestKind::Stroke(sample));
        self.update_brush_cursor([x, y], true);
        true
    }

    fn update_brush_cursor(&self, center: [f32; 2], ready: bool) {
        let b = &self.weight_brush;
        // 进行中的一笔沿用按下时的半径，静止时按当前滑杆值换算。
        let radius = b
            .active
            .map_or_else(|| self.brush_radius_frame(), |s| s.radius);
        b.channel.set_cursor(Some(BrushCursor {
            center,
            valid: self.brush_target().is_ok(),
            ready,
            active: b.active.is_some(),
            radius,
            erase: b.active.map_or(b.tool == BrushTool::Erase, |s| s.erase),
        }));
    }

    pub(crate) fn brush_modifier(&mut self, ready: bool) {
        if !self.weight_brush.open {
            return;
        }
        if !ready {
            self.weight_brush_pointer_up();
        }
        if let Some(cursor) = self.weight_brush.channel.cursor() {
            self.update_brush_cursor(cursor.center, ready);
        }
    }

    pub(crate) fn weight_brush_pointer_move(
        &mut self,
        position: Point<Pixels>,
        ready: bool,
        left: bool,
    ) -> bool {
        if !self.weight_brush.open {
            return false;
        }
        let Some((x, y)) = self.image_pixel(position) else {
            let active = self.weight_brush_pointer_up();
            self.weight_brush.channel.set_cursor(None);
            return active;
        };
        let active = self.weight_brush.active;
        if let Some(mut sample) = active {
            if ready && left && self.brush_target() == Ok(sample.bone) {
                sample.center = [x, y];
                self.submit_sample(BrushRequestKind::Stroke(sample));
            } else {
                self.weight_brush_pointer_up();
            }
        }
        self.update_brush_cursor([x, y], ready);
        active.is_some()
    }

    pub(crate) fn weight_brush_pointer_up(&mut self) -> bool {
        if !self.weight_brush.finish(false) {
            return false;
        }
        self.advance_brush();
        if let Some(cursor) = self.weight_brush.channel.cursor() {
            self.update_brush_cursor(cursor.center, cursor.ready);
        }
        true
    }

    pub(crate) fn end_weight_drag(&mut self) {
        self.weight_brush_pointer_up();
        self.weight_brush.channel.set_cursor(None);
        self.weight_brush.confirm_clear = None;
        self.weight_brush.note = None;
    }

    pub(crate) fn weight_brush_cancel(&mut self) -> bool {
        if !self.weight_brush.finish(true) {
            return false;
        }
        self.weight_brush.channel.set_cursor(None);
        self.advance_brush();
        true
    }

    pub(crate) fn step_weight_history(&mut self, redo: bool) -> bool {
        self.end_weight_drag();
        self.weight_brush.queue.push_back(Operation::History(redo));
        self.advance_brush();
        true
    }

    pub(crate) fn weight_counts(&self) -> (usize, usize) {
        self.history.weight_counts()
    }
    pub(crate) fn weight_brush_note(&self) -> Option<String> {
        let (text, at) = self.weight_brush.note.as_ref()?;
        (at.elapsed().as_secs() < 8).then(|| text.clone())
    }
}
