//! 保存标记与笔画共用队列，快照只包含点击保存时已经提交的操作。
use super::{Operation, StudioPrototype, WeightChange};
use model_core::{
    loader::painted,
    skeleton::DraftSkeleton,
    skinning::{BodyMesh, Slots},
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
};

struct Target {
    input: PathBuf,
    mesh: Arc<BodyMesh>,
    rig: Arc<DraftSkeleton>,
}

#[derive(Default)]
pub(crate) struct SaveState {
    edits: BTreeMap<usize, Slots>,
    pending: Option<Target>,
    worker: Option<Receiver<(bool, String)>>,
    baseline: BTreeMap<usize, Slots>,
    writing: Arc<BTreeMap<usize, Slots>>,
    pub(crate) message: String,
}

impl SaveState {
    pub(crate) fn busy(&self) -> bool {
        self.pending.is_some() || self.worker.is_some()
    }
    pub(crate) fn dirty(&self) -> bool {
        !self.edits.is_empty()
    }

    pub(super) fn record(&mut self, changes: &[WeightChange], undo: bool) {
        if changes.is_empty() {
            return;
        }
        for &(index, before, after) in changes {
            let (previous, current) = if undo {
                (after, before)
            } else {
                (before, after)
            };
            let initial = *self.baseline.entry(index).or_insert(previous);
            if current == initial {
                self.edits.remove(&index);
            } else {
                self.edits.insert(index, current);
            }
        }
        if !self.busy() {
            self.message.clear();
        }
    }

    pub(super) fn start(&mut self) {
        let Some(target) = self.pending.take() else {
            return;
        };
        self.writing = Arc::new(self.edits.clone());
        let edits = self.writing.clone();
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("weight-save".into())
            .spawn(move || {
                let result = match painted::save(&target.input, &target.mesh, &target.rig, &edits) {
                    Err(e) => (false, format!("权重保存失败：{e:#}")),
                    Ok(path) => (true, format!("权重已保存到 {}", path.display())),
                };
                let _ = tx.send(result);
            });
        match worker {
            Ok(_) => self.worker = Some(rx),
            Err(e) => self.message = format!("无法启动权重保存：{e}"),
        }
    }

    pub(super) fn poll(&mut self) -> bool {
        let Some(rx) = &self.worker else { return false };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => self.message = "权重保存任务意外中断".into(),
            Ok((ok, message)) => {
                if ok {
                    // 后台保存期间可能继续涂抹，甚至撤回到旧基线。
                    for (&id, &saved) in self.writing.iter() {
                        let current = self.edits.remove(&id).unwrap_or(self.baseline[&id]);
                        self.baseline.insert(id, saved);
                        if current != saved {
                            self.edits.insert(id, current);
                        }
                    }
                }
                self.message = message;
            }
        }
        self.writing = Default::default();
        self.worker = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn undo_while_saving_remains_dirty() {
        let mut save = SaveState::default();
        let delta = [(1, ([1; 4], [1., 0., 0., 0.]), ([2; 4], [1., 0., 0., 0.]))];
        save.record(&delta, false);
        save.writing = Arc::new(save.edits.clone());
        let (tx, rx) = mpsc::channel();
        save.worker = Some(rx);
        save.record(&delta, true);
        tx.send((true, String::new())).unwrap();
        assert!(save.poll());
        assert_eq!(save.edits[&1], delta[0].1);
        save.record(&delta, false);
        assert!(!save.dirty());
    }
}

impl StudioPrototype {
    pub(crate) fn save_painted_weights(&mut self) {
        if !self.weight_brush.open || self.weight_brush.save.busy() {
            return;
        }
        if self.model_open_rx.is_some()
            || self.annotation_busy()
            || self.bake_rx.is_some()
            || self.weight_brush.generation != self.weight_brush.channel.generation()
        {
            self.weight_brush.save.message = "模型正在切换或重算，请稍后保存。".into();
            return;
        }
        let Some(rig) = self.shared_rig.get() else {
            return;
        };
        self.end_weight_drag();
        self.weight_brush.save.pending = Some(Target {
            input: rig.model_path.clone(),
            mesh: rig.body_surface.clone(),
            rig: rig.skeleton.clone(),
        });
        self.weight_brush.save.message = "正在保存权重…".into();
        self.weight_brush.queue.push_back(Operation::Save);
        self.advance_brush();
    }
}
