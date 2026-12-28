//! Temporary single-hand session. Only explicit acceptance changes the annotation draft.
use super::StudioPrototype;
use crate::hand::capture::{Frame, ShotRequest, Worker};
use glam::Vec3;
use gpui_kit::{Context, RenderImage};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
};

type Uv = [f32; 2];
type Roi = [f32; 4];
const FULL: Roi = [0., 0., 1., 1.];

/// Incomplete chains never enter the rig. The parent Save transaction owns disk writes.
#[derive(Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Notes {
    signature: String,
    pub(crate) sides: [Vec<[f32; 3]>; 2],
    #[serde(skip)]
    pub(crate) dirty: bool,
}
impl Notes {
    pub(crate) fn read(model: &std::path::Path, signature: &str) -> anyhow::Result<Self> {
        let file = crate::project::data_path(
            model,
            crate::project::Group::Annotations,
            crate::project::files::FINGER_DRAFT,
        )?;
        if !file.try_exists()? {
            return Ok(Self::default());
        }
        let notes: Self = serde_json::from_slice(&std::fs::read(file)?)?;
        anyhow::ensure!(
            notes.signature == signature
                && notes
                    .sides
                    .iter()
                    .all(|v| v.len() < 21 && v.iter().flatten().all(|x| x.is_finite())),
            "手部草稿与模型不匹配"
        );
        Ok(notes)
    }
    pub(crate) fn save(&mut self, model: &std::path::Path, signature: &str) -> anyhow::Result<()> {
        self.signature = signature.to_owned();
        let file = crate::project::data_path(
            model,
            crate::project::Group::Annotations,
            crate::project::files::FINGER_DRAFT,
        )?;
        if self.sides.iter().all(Vec::is_empty) {
            if file.try_exists()? {
                std::fs::remove_file(file)?;
            }
        } else {
            crate::regen::write_atomic(&file, &serde_json::to_vec(self)?)?;
        }
        Ok(())
    }
}

type Face = ([Vec3; 21], Vec<Uv>);

enum Drag {
    Corner(Uv),
    Move(Uv, Roi),
}

#[derive(Default)]
pub(crate) struct HandEditor {
    model: Option<PathBuf>,
    pub(crate) left: bool,
    pub(crate) overview: bool,
    focus: Option<Vec3>,
    flip: bool,
    turn: i32,
    frame: Option<Arc<Frame>>,
    pub(crate) image: Option<Arc<RenderImage>>,
    worker: Option<Worker>,
    shot_pending: bool,
    pending: Option<Receiver<anyhow::Result<Face>>>,
    pub(crate) roi: Option<Roi>,
    drag: Option<Drag>,
    pub(crate) manual: bool,
    points: Vec<Vec3>,
    pub(crate) marks: Vec<Uv>,
    pub(crate) note: String,
}

impl StudioPrototype {
    pub(crate) fn open_hand_editor(&mut self, left: bool, cx: &mut Context<Self>) {
        if let Some(model) = self.current_model() {
            let worker = Worker::spawn(model.clone());
            self.hand_editor = HandEditor {
                model: Some(model),
                worker: Some(worker),
                left,
                ..Default::default()
            };
            self.hand_editor.shot(false, false);
        } else {
            self.model_note = "未找到当前模型，无法取景".into();
        }
        cx.notify();
    }

    pub(crate) fn stage_partial_hand(&mut self) {
        if !self.hand_editor.manual || self.hand_editor.points.len() >= 21 {
            return;
        }
        self.record_annotations();
        let e = &self.hand_editor;
        self.hand_notes.sides[usize::from(!e.left)] =
            e.points.iter().map(|p| p.to_array()).collect();
        self.hand_notes.dirty = true;
        self.annotation_note = "待补点已放入草稿，点击保存后可下次继续".into();
        self.close_hand_editor();
        self.record_annotations();
    }
    pub(crate) fn resume_partial_hand(&mut self) {
        let e = &mut self.hand_editor;
        if e.busy() || e.overview {
            return;
        }
        e.start_manual();
        let Some(frame) = e.frame.as_ref() else {
            return;
        };
        for p in &self.hand_notes.sides[usize::from(!e.left)] {
            let p = Vec3::from_array(*p);
            e.marks.push(frame.project(p));
            e.points.push(p);
        }
        e.manual_prompt();
    }

    pub(crate) fn hand_editor_active(&self) -> bool {
        self.hand_editor.model.is_some()
    }

    pub(crate) fn close_hand_editor(&mut self) -> bool {
        // Dropping the per-request receiver isolates late replies, even on same-model reopen.
        if !self.hand_editor_active() {
            return false;
        }
        self.hand_editor = HandEditor::default();
        true
    }

    pub(crate) fn poll_hand_editor(&mut self) -> bool {
        if !self.hand_editor_active() {
            return false;
        }
        if !self.annotation_session_open() || self.current_model() != self.hand_editor.model {
            return self.close_hand_editor();
        }
        self.hand_editor.poll()
    }

    pub(crate) fn accept_hand_preview(&mut self) {
        if !self.annotation_adjust_active || self.current_model() != self.hand_editor.model {
            self.close_hand_editor();
            return;
        }
        let editor = &self.hand_editor;
        if editor.busy() {
            return;
        }
        let Ok(points) = <[Vec3; 21]>::try_from(editor.points.as_slice()) else {
            return;
        };
        let (left, manual) = (editor.left, editor.manual);
        if let Some(frame) = &editor.frame
            && !frame.same_wrist(points[0])
        {
            self.hand_editor.note = "腕点与所选手的手腕不符，请核对左右侧及腕点".into();
            return;
        }
        // apply_hand_points records the completed edit, including removal of the partial chain.
        self.record_annotations();
        let slot = &mut self.hand_notes.sides[usize::from(!left)];
        if !slot.is_empty() {
            slot.clear();
            self.hand_notes.dirty = true;
        }
        self.close_hand_editor();
        self.apply_hand_points(left, points, manual);
    }
}

impl HandEditor {
    pub(crate) fn busy(&self) -> bool {
        self.shot_pending || self.pending.is_some()
    }

    fn run(&mut self, work: impl FnOnce() -> anyhow::Result<Face> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.drag = None;
        match std::thread::Builder::new()
            .name("hand-detect".into())
            .spawn(move || {
                let _ = tx.send(work());
            }) {
            Ok(_) => self.pending = Some(rx),
            Err(err) => self.note = format!("无法启动手部任务：{err}"),
        }
    }

    pub(crate) fn reframe(&mut self) {
        if self.busy() || self.manual {
            return;
        }
        if self.overview {
            let Some((frame, roi)) = self.frame.as_ref().zip(self.roi) else {
                self.note = "请先框选目标手".into();
                return;
            };
            match frame.focus_at(roi) {
                Ok(center) => self.focus = Some(center),
                Err(e) => {
                    self.note = e.to_string();
                    return;
                }
            }
            self.overview = false;
        } else {
            self.overview = true;
            self.focus = None;
        }
        self.flip = false;
        self.turn = 0;
        self.shot(false, false);
    }

    pub(crate) fn shot(&mut self, flip: bool, rotate: bool) {
        if self.busy() || self.manual {
            return;
        }
        let Some(model) = self.model.clone() else {
            return;
        };
        self.flip ^= flip;
        self.turn = (self.turn + i32::from(rotate)) % 4;
        self.reset_box();
        self.image = None;
        self.frame = None;
        self.note = "正在准备手部特写…".into();
        if self.worker.is_none() {
            self.worker = Some(Worker::spawn(model));
        }
        let request = ShotRequest {
            left: self.left,
            overview: self.overview,
            flip: self.flip,
            turn: self.turn,
            focus: self.focus,
        };
        match &self.worker {
            Some(worker) if worker.request(request) => self.shot_pending = true,
            _ => self.note = "手部任务中断".into(),
        }
    }

    pub(crate) fn detect(&mut self) {
        if self.busy() || self.manual {
            return;
        }
        self.points.clear();
        self.marks.clear();
        let Some(frame) = self.frame.clone() else {
            return;
        };
        let roi = self.roi.unwrap_or(FULL);
        self.note = "正在识别框内手指…".into();
        self.run(move || {
            let points = frame.detect(roi)?;
            anyhow::ensure!(
                points.iter().all(|p| p.is_finite()),
                "关节坐标无效，请重新框选"
            );
            let marks = points.iter().map(|p| frame.project(*p)).collect();
            Ok((points, marks))
        });
    }

    fn poll(&mut self) -> bool {
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("手部任务中断")),
                Ok(result) => result,
            };
            self.pending = None;
            match result {
                Ok((points, marks)) => {
                    self.points = points.to_vec();
                    self.marks = marks;
                    self.note = "已识别 21 点，请核对左右侧和五指位置。".into();
                }
                Err(error) => self.note = format!("{error:#}。请重试或调整取景。"),
            }
            return true;
        }
        if !self.shot_pending {
            return false;
        }
        let received = match &self.worker {
            Some(worker) => worker.try_recv(),
            None => Err(TryRecvError::Disconnected),
        };
        let result = match received {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("手部任务中断")),
            Ok(result) => result,
        };
        self.shot_pending = false;
        match result {
            Ok(frame) => {
                let mut bgra = frame.image.clone();
                for pixel in bgra.pixels_mut() {
                    pixel.0.swap(0, 2);
                }
                self.frame = Some(Arc::new(frame));
                self.image = Some(Arc::new(RenderImage::new(vec![image::Frame::new(bgra)])));
                self.note = if self.overview {
                    "从全身图框住指定侧的手腕、手掌和全部指尖，再点击定位特写。"
                } else {
                    "只显示该侧手部。框住手腕、手掌和全部指尖；未画框时识别整只手。"
                }
                .into();
            }
            Err(error) => self.note = format!("{error:#}。请重试或调整取景。"),
        }
        true
    }

    pub(crate) fn reset_box(&mut self) {
        if self.busy() {
            return;
        }
        self.drag = None;
        self.roi = None;
        self.manual = false;
        self.points.clear();
        self.marks.clear();
        self.note = "拖出选框，拖框内移动、拖四角缩放。".into();
    }

    pub(crate) fn start_manual(&mut self) {
        if self.busy() || self.frame.is_none() || self.manual {
            return;
        }
        self.reset_box();
        self.manual = true;
        self.manual_prompt();
    }

    pub(crate) fn undo(&mut self) {
        if self.manual {
            self.points.pop();
            self.marks.pop();
            self.manual_prompt();
        }
    }

    fn manual_prompt(&mut self) {
        let n = self.points.len();
        self.note = match n {
            0 => "请点选手腕中心（仅作手部锚点）".into(),
            21 => "已点完 21 点，请核对后接受。".into(),
            _ => {
                let finger = ["拇指", "食指", "中指", "无名指", "小指"][(n - 1) / 4];
                let joint = if n <= 4 {
                    ["腕掌关节", "掌指关节", "指间关节", "指尖"]
                } else {
                    ["掌指关节", "近端关节", "远端关节", "指尖"]
                };
                format!("请点选{finger} · {}", joint[(n - 1) % 4])
            }
        };
    }

    pub(crate) fn press(&mut self, uv: Uv) {
        if self.busy() {
            return;
        }
        let Some(frame) = &self.frame else {
            return;
        };
        if self.manual {
            if self.points.len() == 21 {
                return;
            }
            if let Some(p) = frame.point(uv).filter(|p| p.is_finite()) {
                if self.points.iter().any(|q| q.distance_squared(p) < 1e-10) {
                    self.note = "该位置已有标注，请点选另一个关节".into();
                    return;
                }
                self.points.push(p);
                self.marks.push(uv);
                self.manual_prompt();
            } else {
                self.manual_prompt();
                self.note.push_str("（未命中手部，请重试）");
            }
            return;
        }
        self.points.clear();
        self.marks.clear();
        self.note = "拖框内移动，拖四角缩放。".into();
        self.drag = Some(begin_drag(self.roi, uv));
    }

    pub(crate) fn drag_to(&mut self, uv: Uv, release: bool) -> bool {
        let Some(drag) = &self.drag else {
            return false;
        };
        let roi = drag.rect(uv);
        self.roi = Some(roi);
        if release {
            self.drag = None;
            if roi[2] - roi[0] < 0.04 || roi[3] - roi[1] < 0.04 {
                self.reset_box();
                self.note = "选框过小，请重新拖框。".into();
            }
        }
        true
    }
}

fn begin_drag(roi: Option<Roi>, [x, y]: Uv) -> Drag {
    if let Some([l, t, r, b]) = roi {
        for (a, c) in [(l, r), (r, l)] {
            for (d, e) in [(t, b), (b, t)] {
                if (x - a).abs() < 0.035 && (y - d).abs() < 0.035 {
                    return Drag::Corner([c, e]);
                }
            }
        }
        if (l..=r).contains(&x) && (t..=b).contains(&y) {
            return Drag::Move([x, y], [l, t, r, b]);
        }
    }
    Drag::Corner([x, y])
}

impl Drag {
    fn rect(&self, [x, y]: Uv) -> Roi {
        match *self {
            Drag::Corner([a, b]) => [x.min(a), y.min(b), x.max(a), y.max(b)],
            Drag::Move([a, b], [l, t, r, d]) => {
                let dx = (x - a).clamp(-l, 1. - r);
                let dy = (y - b).clamp(-t, 1. - d);
                [l + dx, t + dy, r + dx, d + dy]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_fingers_are_separate_from_rig_data() {
        let mut notes = Notes::default();
        notes.signature = "a1".into();
        notes.sides[0] = vec![[1., 2., 3.]; 7];
        notes.dirty = true;
        let restored: Notes = serde_json::from_slice(&serde_json::to_vec(&notes).unwrap()).unwrap();
        assert!(!restored.dirty);
        assert_eq!(restored.sides[0].len(), 7);
        assert!(restored.sides[1].is_empty());
    }

    #[test]
    fn reverse_resize_and_move_stay_normalized() {
        let roi = begin_drag(None, [0.75, 0.75]).rect([0.25, 0.25]);
        assert_eq!(roi, [0.25, 0.25, 0.75, 0.75]);
        assert_eq!(
            begin_drag(Some(roi), [0.25, 0.75]).rect([0., 1.]),
            [0., 0.25, 0.75, 1.]
        );
        assert_eq!(
            begin_drag(Some(roi), [0.5, 0.5]).rect([1., 0.]),
            [0.5, 0., 1., 0.5]
        );
    }
}
