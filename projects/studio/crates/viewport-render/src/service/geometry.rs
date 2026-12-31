//! One reader per viewport. A newer request drops the previous result receiver.
use crate::backend::Model;
use std::{path::PathBuf, sync::mpsc, time::Instant};
type Answer = mpsc::SyncSender<Result<String, String>>;
type ResultModel = Result<Model, String>;
type Draft = Option<model_core::loader::partition::Record>;
type Request = (PathBuf, Draft, mpsc::SyncSender<ResultModel>);
pub(super) struct Queue(mpsc::Sender<Request>);
pub(super) struct Pending {
    pub path: PathBuf,
    pub draft: Draft,
    pub reply: Answer,
    pub start: Instant,
    rx: mpsc::Receiver<ResultModel>,
}
impl Queue {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<Request>();
        std::thread::spawn(move || {
            while let Ok(mut next) = rx.recv() {
                // Coalesce requests while one parse is in flight. The old sender can
                // never reach a newer receiver, even on A -> B -> A.
                while let Ok(latest) = rx.try_recv() {
                    next = latest;
                }
                let (path, draft, send) = next;
                let loaded = std::panic::catch_unwind(|| match draft {
                    Some(record) => model_core::loader::load_partition_candidate(&path, record),
                    None => crate::loader::load_glb_with_images(&path),
                })
                .map_err(|_| "模型解析线程异常".to_owned())
                .and_then(|res| res.map_err(|e| super::load_failure("模型加载失败", e)));
                let _ = send.send(loaded);
            }
        });
        Self(tx)
    }
    pub fn request(&self, path: PathBuf, reply: Answer) -> Pending {
        self.prepare(path, reply, None)
    }
    pub fn prepare(&self, path: PathBuf, reply: Answer, draft: Draft) -> Pending {
        let start = Instant::now();
        let (tx, rx) = mpsc::sync_channel(1);
        let _ = self.0.send((path.clone(), draft.clone(), tx));
        Pending {
            draft,
            path,
            reply,
            start,
            rx,
        }
    }
}
impl Pending {
    pub fn poll(&self) -> Option<ResultModel> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err("几何读取已中断".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_partition_errors_trigger_the_editor() {
        let other = anyhow::anyhow!("手绘权重加载失败，请确认身体分区");
        assert!(
            !super::super::load_failure("加载", other)
                .starts_with(super::super::PARTITION_REQUIRED)
        );
        let selection = anyhow::anyhow!("主体不明确")
            .context(model_core::loader::partition::NeedsPartition)
            .context("读取模型");
        assert!(
            super::super::load_failure("初始化", selection)
                .starts_with(super::super::PARTITION_REQUIRED)
        );
    }
    #[test]
    fn newer_request_cannot_receive_old_geometry() {
        let (tx, rx) = mpsc::channel();
        let queue = Queue(tx);
        let (reply, answer) = mpsc::sync_channel(1);
        let first = queue.request("a.glb".into(), reply.clone());
        let second = queue.request("b.glb".into(), reply);
        drop(first);
        let (_, first_draft, early) = rx.recv().unwrap();
        let (_, second_draft, latest) = rx.recv().unwrap();
        assert!(first_draft.is_none() && second_draft.is_none());
        assert!(early.send(Err("stale".into())).is_err());
        assert!(second.poll().is_none());
        assert!(latest.send(Err("latest".into())).is_ok());
        assert!(matches!(second.poll(),Some(Err(msg)) if msg=="latest"));
        drop(second);
        assert!(answer.recv().is_err());
    }
}
