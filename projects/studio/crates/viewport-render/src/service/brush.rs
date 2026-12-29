//! UI ↔ 渲染线程的权重涂抹通道。
//!
//! 权威槽位只由渲染线程持有（`GpuRenderer::body_slots`）：UI 提交请求，渲染线程
//! 在当前投影/姿态下应用笔刷，再把「改动前的值」作为增量回传，UI 用它记账撤销。
//! 这样 GPU 写回、热图 uniform 与撤销数据不可能各说各话。
//!
//! 一次连续涂抹由 UI 侧合并成一步（见 `src/app/weight_brush.rs`），所以这里的
//! 请求/回传是逐事件的细粒度通道。

use crate::camera::CameraState;
use crate::pose::PoseState;
use model_core::skinning::brush::{BrushOutcome, WeightChange};
use std::sync::{Arc, Mutex};

/// 请求类型。
#[derive(Clone, Debug)]
pub enum BrushRequestKind {
    /// 一次笔刷事件（涂抹或擦除）。
    Stroke(BrushStroke),
    /// 清除当前骨骼在整副模型上的权重。
    ClearBone { bone: u32 },
    /// 撤销/重做：按增量写回改动前（undo=true）或改动后的槽位。
    Restore {
        changes: Vec<WeightChange>,
        undo: bool,
    },
}

/// 一次笔刷事件。像素为参考帧坐标（1280²），与 `image_pixel` 同一口径。
#[derive(Clone, Copy, Debug)]
pub struct BrushStroke {
    pub bone: u32,
    pub center: [f32; 2],
    pub radius: f32,
    pub strength: f32,
    pub falloff: f32,
    pub erase: bool,
}

/// UI 提交的请求，带上当时的相机/姿态快照，保证投影与界面所见一致。
#[derive(Clone)]
pub struct BrushRequest {
    pub stroke_id: u64,
    pub kind: BrushRequestKind,
    pub camera: CameraState,
    pub pose: PoseState,
    pub aspect: f32,
}

/// 回传属于哪类请求。UI 据此路由，不依赖通道内的到达顺序假设。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrushAnswerKind {
    /// 一次笔刷事件（涂抹/擦除）。
    Stroke,
    /// 清除当前骨骼的全部权重。
    Clear,
    /// 撤销 / 重做 / 取消一笔的恢复。
    Restore,
}

/// 渲染线程的回传：改动统计 + 每个改动顶点的 (下标, 改动前, 改动后)。
///
/// UI 用它做增量撤销：撤销写回「改动前」，重做写回「改动后」。全量快照约
/// 26k×32B，逐步保存会撑爆历史，所以这里只带真正改动的顶点。
#[derive(Clone, Debug)]
pub struct BrushAnswer {
    pub stroke_id: u64,
    pub kind: BrushAnswerKind,
    pub outcome: BrushOutcome,
    pub changes: Vec<WeightChange>,
}

/// 笔刷光标的屏幕状态（渲染线程据此画圆圈）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrushCursor {
    pub valid: bool,
    pub ready: bool,
    pub active: bool,
    pub center: [f32; 2],
    pub radius: f32,
    pub erase: bool,
}

#[derive(Default)]
struct Inner {
    generation: u64,
    requests: Vec<BrushRequest>,
    answers: Vec<BrushAnswer>,
    cursor: Option<BrushCursor>,
    /// 递增的改动代数：UI 用它判断 GPU 是否已经追上当前状态。
    revision: u64,
}

/// 可克隆的共享通道句柄。
#[derive(Clone, Default)]
pub struct WeightBrush {
    inner: Arc<Mutex<Inner>>,
}

impl WeightBrush {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn generation(&self) -> u64 {
        self.inner.lock().map(|g| g.generation).unwrap_or_default()
    }

    #[cfg(test)]
    fn push(&self, request: BrushRequest) -> u64 {
        self.push_for(self.generation(), request)
    }

    /// 在同一把锁内核对模型代次，拒绝旧绑定的写入。
    pub fn push_for(&self, generation: u64, request: BrushRequest) -> u64 {
        let Ok(mut guard) = self.inner.lock() else {
            return 0;
        };
        if guard.generation != generation {
            return 0;
        }
        guard.requests.push(request);
        guard.revision += 1;
        guard.revision
    }

    /// UI：更新笔刷光标（None 表示不画圆圈）。
    pub fn set_cursor(&self, cursor: Option<BrushCursor>) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return false;
        };
        if guard.cursor == cursor {
            return false;
        }
        guard.cursor = cursor;
        true
    }

    /// 渲染线程：读出光标。
    pub fn cursor(&self) -> Option<BrushCursor> {
        self.inner.lock().ok().and_then(|guard| guard.cursor)
    }

    /// 渲染线程：取走全部待处理请求。
    pub fn take_requests(&self) -> Vec<BrushRequest> {
        self.inner
            .lock()
            .map(|mut guard| std::mem::take(&mut guard.requests))
            .unwrap_or_default()
    }

    /// 渲染线程：回传结果并推进代数。
    pub fn push_answers(&self, answers: Vec<BrushAnswer>) -> u64 {
        let Ok(mut guard) = self.inner.lock() else {
            return 0;
        };
        guard.answers.extend(answers);
        guard.revision += 1;
        guard.revision
    }

    /// UI：取走全部回传（撤销记账）。
    pub fn take_answers(&self) -> Vec<BrushAnswer> {
        self.inner
            .lock()
            .map(|mut guard| std::mem::take(&mut guard.answers))
            .unwrap_or_default()
    }

    /// 是否有待渲染线程处理或 UI 未取的结果。
    pub fn has_pending(&self) -> bool {
        self.inner
            .lock()
            .map(|guard| !guard.requests.is_empty() || !guard.answers.is_empty())
            .unwrap_or(false)
    }

    /// 丢弃未处理请求与未取回传：换模型/重算绑定时用，旧下标已失效。
    pub fn reset(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.generation += 1;
            guard.requests.clear();
            guard.answers.clear();
            guard.cursor = None;
            guard.revision = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(bone: u32) -> BrushRequest {
        BrushRequest {
            stroke_id: 1,
            kind: BrushRequestKind::Stroke(BrushStroke {
                bone,
                center: [1., 2.],
                radius: 30.,
                strength: 0.5,
                falloff: 0.5,
                erase: false,
            }),
            camera: CameraState {
                orthographic: false,
                yaw: 0.,
                pitch: 0.,
                zoom: 1.,
                pan_x: 0.,
                pan_y: 0.,
            },
            pose: PoseState::rest(crate::config::RUNTIME_JOINT_CAPACITY),
            aspect: 1.0,
        }
    }

    #[test]
    fn requests_are_drained_once_and_answers_return() {
        let brush = WeightBrush::new();
        brush.push(request(2));
        brush.push(request(5));
        let taken = brush.take_requests();
        assert_eq!(taken.len(), 2);
        assert!(brush.take_requests().is_empty(), "同一请求不能被应用两次");
        let changes: Vec<WeightChange> = vec![(
            0,
            ([1, 0, 0, 0], [1., 0., 0., 0.]),
            ([2, 1, 0, 0], [0.6, 0.4, 0., 0.]),
        )];
        brush.push_answers(vec![BrushAnswer {
            stroke_id: 1,
            kind: BrushAnswerKind::Stroke,
            outcome: BrushOutcome::default(),
            changes,
        }]);
        let answers = brush.take_answers();
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0].changes.len(), 1);
        assert!(brush.take_answers().is_empty());
    }

    #[test]
    fn cursor_only_reports_real_changes() {
        let brush = WeightBrush::new();
        let at = BrushCursor {
            valid: true,
            ready: true,
            active: false,
            center: [10., 20.],
            radius: 40.,
            erase: false,
        };
        assert!(brush.set_cursor(Some(at)));
        assert!(!brush.set_cursor(Some(at)), "重复写入不该触发重绘");
        assert_eq!(brush.cursor(), Some(at));
        assert!(brush.set_cursor(None));
        assert!(brush.cursor().is_none());
    }

    #[test]
    fn reset_clears_stale_indices_after_a_rebind() {
        let brush = WeightBrush::new();
        brush.push(request(2));
        brush.push_answers(vec![BrushAnswer {
            stroke_id: 1,
            kind: BrushAnswerKind::Restore,
            outcome: BrushOutcome::default(),
            changes: Vec::new(),
        }]);
        brush.set_cursor(Some(BrushCursor {
            valid: true,
            ready: true,
            active: false,
            center: [0., 0.],
            radius: 10.,
            erase: true,
        }));
        brush.reset();
        assert!(brush.take_requests().is_empty());
        assert!(brush.take_answers().is_empty());
        assert!(brush.cursor().is_none());
    }
}
