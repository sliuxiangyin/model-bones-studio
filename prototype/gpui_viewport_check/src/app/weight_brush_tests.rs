use super::*;

fn answer(id: u64, from: u32, to: u32) -> BrushAnswer {
    let slots = |bone| ([bone, 0, 0, 0], [1., 0., 0., 0.]);
    BrushAnswer {
        stroke_id: id,
        kind: BrushAnswerKind::Stroke,
        outcome: Default::default(),
        changes: vec![(7, slots(from), slots(to))],
    }
}

fn start(b: &mut WeightBrushState, samples: usize) {
    b.begin(Some(BrushStroke {
        bone: 2,
        center: [1., 1.],
        radius: 5.,
        strength: 0.5,
        falloff: 0.5,
        erase: false,
    }));
    let Some(Operation::Paint(s)) = b.queue.back_mut() else {
        panic!()
    };
    s.inflight = samples;
}

#[test]
fn rapid_strokes_then_immediate_undo_and_redo() {
    let mut b = WeightBrushState::default();
    let mut h = EditHistory::default();
    start(&mut b, 2);
    b.finish(false);
    start(&mut b, 1);
    b.finish(false);
    b.queue.push_back(Operation::History(false));
    b.channel.push_answers(vec![answer(1, 1, 2)]);
    b.receive();
    assert!(b.advance(&mut h).is_none());
    assert_eq!(h.weight_counts(), (0, 0));
    b.channel.push_answers(vec![answer(1, 2, 3)]);
    b.receive();
    assert!(b.advance(&mut h).is_none());
    assert_eq!(h.weight_counts(), (1, 0));
    let mut restore = answer(2, 0, 1);
    restore.kind = BrushAnswerKind::Restore;
    b.channel
        .push_answers(vec![answer(1, 9, 8), restore, answer(2, 3, 4)]);
    b.receive();
    let Some(BrushRequestKind::Restore {
        changes,
        undo: true,
    }) = b.advance(&mut h)
    else {
        panic!()
    };
    assert_eq!(changes, answer(2, 3, 4).changes);
    assert_eq!(h.step_weights(false).unwrap(), answer(1, 1, 3).changes);
    assert_eq!(h.step_weights(true).unwrap(), answer(1, 1, 3).changes);
    assert_eq!(h.step_weights(true).unwrap(), changes);
}

#[test]
fn cancel_waits_for_last_sample_and_keeps_redo() {
    let mut b = WeightBrushState::default();
    let mut h = EditHistory::default();
    h.record_weights(answer(0, 1, 2).changes);
    h.step_weights(false);
    start(&mut b, 2);
    b.channel.push_answers(vec![answer(1, 1, 3)]);
    b.receive();
    assert!(b.finish(true));
    assert!(!b.finish(false));
    assert!(b.advance(&mut h).is_none());
    b.channel.push_answers(vec![answer(1, 3, 4)]);
    b.receive();
    let Some(BrushRequestKind::Restore {
        changes,
        undo: true,
    }) = b.advance(&mut h)
    else {
        panic!()
    };
    assert_eq!(changes, answer(1, 1, 4).changes);
    assert_eq!(h.weight_counts(), (0, 1));
}

#[test]
fn no_op_preserves_redo_and_clear_forks_once() {
    let mut b = WeightBrushState::default();
    let mut h = EditHistory::default();
    for i in 1..=105 {
        h.record_weights(answer(0, i, i + 1).changes);
    }
    assert_eq!(h.weight_counts(), (100, 0));
    h.step_weights(false);
    start(&mut b, 2);
    b.finish(false);
    b.channel
        .push_answers(vec![answer(1, 1, 2), answer(1, 2, 1)]);
    b.receive();
    b.advance(&mut h);
    assert_eq!(h.weight_counts(), (99, 1));
    b.begin(None);
    let Some(Operation::Paint(s)) = b.queue.back_mut() else {
        panic!()
    };
    s.inflight = 1;
    let mut clear = answer(2, 2, 1);
    clear.kind = BrushAnswerKind::Clear;
    b.channel.push_answers(vec![answer(2, 1, 9), clear]);
    b.receive();
    b.advance(&mut h);
    assert_eq!(h.weight_counts(), (100, 0));
    assert_eq!(h.step_weights(false).unwrap(), answer(2, 2, 1).changes);
}

#[test]
fn undo_to_disk_baseline_clears_dirty_and_redo_marks_dirty() {
    use super::save::SaveState;
    let mut save = SaveState::default();
    let delta = answer(1, 1, 2).changes;
    save.record(&delta, false);
    assert!(save.dirty());
    save.record(&delta, true);
    assert!(!save.dirty());
    save.record(&delta, false);
    assert!(save.dirty());
}

#[test]
fn model_change_rejects_late_samples() {
    let mut b = WeightBrushState::default();
    let mut h = EditHistory::default();
    start(&mut b, 1);
    b.channel.reset();
    b.end_and_clear();
    start(&mut b, 1);
    b.finish(false);
    b.channel
        .push_answers(vec![answer(1, 1, 2), answer(2, 3, 4)]);
    b.receive();
    b.advance(&mut h);
    assert_eq!(h.step_weights(false).unwrap(), answer(2, 3, 4).changes);
}
