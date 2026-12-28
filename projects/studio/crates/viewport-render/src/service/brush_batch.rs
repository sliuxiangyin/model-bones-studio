use super::*;

pub(super) fn process(
    renderer: &mut GpuRenderer,
    shared_rig: &SharedRigHandle,
    weight_brush: &WeightBrush,
) -> bool {
    // 权重涂抹：UI 提交请求，这里（唯一持有 GpuRenderer 的线程）按请求自带的
    // 相机/姿态快照应用笔刷，再把改动增量回传给 UI 记账撤销。
    let mut brush_changed = false;
    let mut brush_answers = Vec::new();
    for request in weight_brush.take_requests() {
        let answer = match request.kind {
            BrushRequestKind::Stroke(stroke) => {
                let (outcome, changes) = renderer.apply_weight_brush(
                    stroke.bone,
                    stroke.center,
                    stroke.radius,
                    stroke.strength,
                    stroke.falloff,
                    stroke.erase,
                    request.camera,
                    &request.pose,
                    request.aspect,
                );
                BrushAnswer {
                    stroke_id: request.stroke_id,
                    kind: BrushAnswerKind::Stroke,
                    outcome,
                    changes,
                }
            }
            BrushRequestKind::ClearBone { bone } => {
                let (outcome, changes) = renderer.clear_bone_weights(bone);
                BrushAnswer {
                    stroke_id: request.stroke_id,
                    kind: BrushAnswerKind::Clear,
                    outcome,
                    changes,
                }
            }
            BrushRequestKind::Restore { changes, undo } => {
                renderer.restore_weight_changes(&changes, undo);
                BrushAnswer {
                    stroke_id: request.stroke_id,
                    kind: BrushAnswerKind::Restore,
                    outcome: BrushOutcome::default(),
                    changes,
                }
            }
        };
        brush_changed |= !answer.changes.is_empty();
        brush_answers.push(answer);
    }
    // 一批写入只发布一次，撤销、恢复和右键回滚也需要刷新统计。
    if brush_changed {
        publish_rig(renderer, shared_rig);
    }
    if !brush_answers.is_empty() {
        weight_brush.push_answers(brush_answers);
    }
    // 笔刷光标圆圈：与写入同一坐标口径，位置变化即触发重绘。
    let brush_cursor = weight_brush.cursor();
    if renderer.brush_cursor != brush_cursor {
        renderer.brush_cursor = brush_cursor;
        brush_changed = true;
    }
    brush_changed
}
