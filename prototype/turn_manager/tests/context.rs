use turn_manager::*;
fn setup() -> TurnManager<MockDecision> {
    let mut p = Policy::load("rational").unwrap();
    p.matrix[1][1] = 100;
    p.cooldown = 0;
    let mut m = TurnManager::new(MockDecision, MockLlm, p.persona());
    m.set_policy(p);
    m
}
fn finish(m: &mut TurnManager<MockDecision>) {
    let id = m.turn_id();
    for _ in 0..200 {
        m.tick(id);
    }
}
#[test]
fn seven_turns_keep_each_played_exchange_in_order() {
    let mut m = setup();
    let mut played = Vec::new();
    for i in 1..=7 {
        let question = format!("请介绍第{i}个方案。");
        m.input(&question, Input::Text, i * 10000).unwrap();
        let req = m.request().unwrap();
        assert_eq!(req.trigger, question);
        assert_eq!(req.history.len(), played.len());
        for (h, (user, heard)) in req.history.iter().zip(&played) {
            assert_eq!((&h.user, &h.heard), (user, heard));
        }
        finish(&mut m);
        let last = m.history().last().unwrap();
        assert_eq!(last.user, question);
        assert!(!last.heard.is_empty());
        played.push((question, last.heard.clone()));
    }
}

#[test]
fn rollback_preview() {
    for play in [false, true] {
        let mut m = setup();
        m.input("第一轮", Input::Text, 0).unwrap();
        m.advance(1, 10, play);
        m.input("等一下", Input::Text, 1).unwrap();
        let r = m.records()[0];
        assert_eq!(
            r.status,
            if play {
                ReplyStatus::Interrupted
            } else {
                ReplyStatus::Unplayed
            }
        );
        assert_eq!(r.progress.generated, 10);
        assert_eq!(r.progress.played, usize::from(play));
        m.resume(2).unwrap();
        let req = m.request().unwrap();
        assert_eq!(req.history.len(), 1);
        assert_eq!(req.history[0].heard, if play { "关" } else { "" });
        assert_eq!(req.trigger, "等一下");
        assert!(req.system.contains("[STRATEGY=RESPOND]"));
    }
}
#[test]
fn follow_up_once() {
    let mut m = setup();
    m.auto_reply = true;
    m.input("你好", Input::Text, 0).unwrap();
    for text in ["嗯", "为什么呢？"] {
        assert_eq!(m.input(text, Input::Text, 1).unwrap(), Action::Refuse);
    }
    assert_eq!(m.request().unwrap().trigger, "你好");
    finish(&mut m);
    assert_eq!(m.turn_id(), 2);
    let req = m.request().unwrap();
    assert!(req.follow_up);
    assert_eq!(req.trigger, "为什么呢？");
    assert_eq!(req.history[0].heard, m.history()[0].heard);
    assert_eq!(m.records()[0].status, ReplyStatus::Completed);
    m.input("怎么办？", Input::Text, 2).unwrap();
    finish(&mut m);
    assert_eq!(m.state(), State::Listening);
    assert_eq!(m.draft(), "怎么办？");
    assert_eq!(m.turn_id(), 2);
}
#[test]
fn partial_or_stop_never_triggers_followup() {
    for stop in [false, true] {
        let mut m = setup();
        m.auto_reply = true;
        m.input("你好", Input::Text, 0).unwrap();
        m.input("为什么", Input::Partial(0.99), 1).unwrap();
        if stop {
            m.input("别说了", Input::Text, 2).unwrap();
        }
        finish(&mut m);
        assert_eq!(m.turn_id(), 1);
        assert_eq!(m.state(), State::Listening);
    }
}
#[test]
fn tension_counts_confirmed_inputs_only() {
    let mut m = setup();
    let mut p = Policy::load("default").unwrap();
    p.matrix[0] = [0, 100];
    p.cooldown = 0;
    m.set_policy(p);
    m.input("你好", Input::Text, 0).unwrap();
    for _ in 0..3 {
        m.input("你胡说", Input::Partial(0.98), 1).unwrap();
    }
    assert_eq!(m.tension(1), 0);
    assert!(m.input_checked("你胡说", Input::Text, 1, || false).is_err());
    m.input("你胡说", Input::Final(0.98), 2).unwrap();
    m.input("你胡说", Input::Text, 3).unwrap();
    assert_eq!(m.tension(3), 2);
    assert_eq!(m.effective_rates(Intent::Competitive, 3), [0, 100]);
    m.set_policy(Policy::load("rational").unwrap());
    assert_eq!(m.effective_rates(Intent::Competitive, 3), [25, 40]);
    assert_eq!(m.effective_rates(Intent::Competitive, 10003), [15, 30]);
    m.input("嗯", Input::Text, 4).unwrap();
    assert_eq!(m.tension(4), 1);
    m.reset_session();
    assert_eq!(m.tension(5), 0);
    assert!(m.request().is_none() && m.records().is_empty());
}
#[test]
fn bounded_context() {
    let mut m = setup();
    for i in 0..130 {
        m.input(&i.to_string(), Input::Text, i).unwrap();
        finish(&mut m);
    }
    assert_eq!(m.history().len(), 128);
    assert_eq!(m.records()[0].id, 3);
    let req = m.request().unwrap();
    assert_eq!(req.history.len(), 12);
    assert_eq!(req.history[0].user, "117");
    assert_eq!(req.trigger, "129");
}
