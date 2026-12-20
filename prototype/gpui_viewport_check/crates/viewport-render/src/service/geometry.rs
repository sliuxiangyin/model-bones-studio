//! One reader per viewport. A newer request drops the previous result receiver.
use crate::backend::Model;
use std::{path::PathBuf, sync::mpsc, time::Instant};
type Answer = mpsc::SyncSender<Result<String, String>>;
type ResultModel = Result<Model, String>;
type Request = (PathBuf, mpsc::SyncSender<ResultModel>);
pub(super) struct Queue(mpsc::Sender<Request>);
pub(super) struct Pending {
    pub path: PathBuf,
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
                let (path, send) = next;
                let loaded =
                    std::panic::catch_unwind(|| crate::loader::load_glb_with_images(&path))
                        .map_err(|_| "模型解析线程异常".to_owned())
                        .and_then(|res| res.map_err(|e| format!("模型加载失败：{e:#}")));
                let _ = send.send(loaded);
            }
        });
        Self(tx)
    }
    pub fn request(&self, path: PathBuf, reply: Answer) -> Pending {
        let start = Instant::now();
        let (tx, rx) = mpsc::sync_channel(1);
        let _ = self.0.send((path.clone(), tx));
        Pending {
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
    fn newer_request_cannot_receive_old_geometry() {
        let (tx, rx) = mpsc::channel();
        let queue = Queue(tx);
        let (reply, answer) = mpsc::sync_channel(1);
        let first = queue.request("a.glb".into(), reply.clone());
        let second = queue.request("b.glb".into(), reply);
        drop(first);
        let (_, early) = rx.recv().unwrap();
        let (_, latest) = rx.recv().unwrap();
        assert!(early.send(Err("stale".into())).is_err());
        assert!(second.poll().is_none());
        assert!(latest.send(Err("latest".into())).is_ok());
        assert!(matches!(second.poll(),Some(Err(msg)) if msg=="latest"));
        drop(second);
        assert!(answer.recv().is_err());
    }
}
