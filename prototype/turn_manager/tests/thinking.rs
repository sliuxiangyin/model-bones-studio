use turn_manager::*;
fn manager() -> TurnManager<MockDecision> {
    let p = Policy::load("default").unwrap();
    let mut m = TurnManager::new(MockDecision, MockLlm, p.persona()).with_thinking();
    m.set_policy(p);
    m
}
#[test]
fn replace_until_first_play() {
    let mut m = manager();
    m.input("明天的天气", Input::Text, 0).unwrap();
    let id = m.turn_id();
    m.advance(id, 10, false);
    assert_eq!(m.state(), State::Thinking);
    assert_eq!(m.progress().synthesized, 5);
    m.input("北京", Input::Partial(0.99), 1).unwrap();
    m.input("北京市区", Input::Final(0.99), 2).unwrap();
    let r = m.request().unwrap();
    assert_eq!(r.trigger, "明天的天气 北京市区");
    assert!(r.history.is_empty());
    assert_eq!(m.records().len(), 1);
    assert_eq!(m.tick(id), None);
    assert_eq!(m.progress().generated, 0);
    assert!(m.tick(m.turn_id()).is_some());
    assert_eq!(m.state(), State::Speaking);
    assert_eq!(m.input("我还有话", Input::Text, 3).unwrap(), Action::Yield);
    assert_eq!(m.records()[0].status, ReplyStatus::Interrupted);
}
#[test]
fn keep_then_final() {
    let mut m = manager();
    m.input("明天", Input::Text, 0).unwrap();
    assert_eq!(
        m.input("北京，", Input::Partial(0.99), 1).unwrap(),
        Action::Listen
    );
    assert!(m.history().is_empty());
    assert_eq!(m.tick(1), None);
    m.input("北京下雨吗", Input::Final(0.99), 2).unwrap();
    assert_eq!(m.request().unwrap().trigger, "明天 北京下雨吗");
}
#[test]
fn stale_hold_ack_and_stop() {
    let mut m = manager();
    m.input("今天", Input::Text, 0).unwrap();
    assert!(m.input_checked("过去", Input::Text, 1, || false).is_err());
    assert_eq!(m.input("嗯", Input::Text, 2).unwrap(), Action::Refuse);
    assert_eq!(m.state(), State::Thinking);
    assert_eq!(
        m.input("北京", Input::Partial(0.2), 3).unwrap(),
        Action::Hold
    );
    assert!(m.tick(1).is_none());
    assert_eq!(m.request().unwrap().trigger, "今天");
    assert_eq!(
        m.input("停一下", Input::Final(0.99), 4).unwrap(),
        Action::Yield
    );
    assert_eq!(m.records()[0].status, ReplyStatus::Unplayed);
    assert!(m.tick(1).is_none());
}
#[test]
fn refusal_limit_excludes_backchannels() {
    let mut m = manager();
    let mut p = Policy::load("default").unwrap();
    p.matrix[1][1] = 100;
    p.cooldown = 0;
    m.set_policy(p);
    m.input("开始", Input::Text, 0).unwrap();
    m.tick(1);
    for t in ["为什么", "嗯", "怎么了"] {
        assert_eq!(m.input(t, Input::Text, 1).unwrap(), Action::Refuse);
    }
    assert_eq!(m.input("请问呢", Input::Text, 2).unwrap(), Action::Yield);
    assert!(m.last_strategy.contains("连续拒让"));
}
#[test]
fn seeded_choices_and_pauses() {
    let sample = |seed| {
        let mut m = manager();
        let mut p = Policy::load("default").unwrap();
        p.matrix[1][0] = 50;
        m.set_policy(p);
        m.set_seed(seed);
        (0..32)
            .map(|_| {
                m.reset_session();
                m.input("请问", Input::Text, 0).unwrap()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(sample(42), sample(42));
    assert_ne!(sample(42), sample(43));
    assert!(pause_ms('。') > pause_ms('，'));
    assert_eq!(pause_ms('好'), 0);
}
#[test]
fn cancellation_disconnects_async_producer() {
    use std::sync::mpsc;
    struct Probe(mpsc::Sender<mpsc::Sender<char>>);
    impl Llm for Probe {
        fn start(&mut self, _: &LlmRequest) -> ReplyStream {
            let (tx, rx) = mpsc::channel();
            self.0.send(tx).unwrap();
            ReplyStream::Async(rx)
        }
        fn stream(
            &mut self,
            _: &str,
            _: Action,
            _: &[Exchange],
            _: &str,
        ) -> Box<dyn Iterator<Item = char>> {
            unreachable!()
        }
    }
    let p = Policy::load("default").unwrap();
    let (tx, rx) = mpsc::channel();
    let mut m = TurnManager::new(MockDecision, Probe(tx), p.persona()).with_thinking();
    m.input("第一句", Input::Text, 0).unwrap();
    assert!(m.tick(1).is_none());
    assert_eq!(m.state(), State::Thinking);
    m.input("第二句", Input::Text, 1).unwrap();
    assert_eq!(m.history().len(), 1);
    assert!(rx.try_recv().unwrap().send('旧').is_err());
    let current = rx.try_recv().unwrap();
    current.send('新').unwrap();
    assert_eq!(m.tick(2), Some('新'));
    m.reset_session();
    assert!(current.send('迟').is_err());
    assert!(m.history().is_empty());
}
