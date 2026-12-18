use turn_manager::*;
use Action::*;
fn setup(assertive: bool) -> TurnManager<MockDecision> {
    TurnManager::new(
        MockDecision,
        MockLlm,
        Persona {
            prompt: "test".into(),
            interrupt: assertive,
            competitive_refuse: if assertive { 1. } else { 0. },
        },
    )
}
#[test]
fn superseded_result_does_not_commit() {
    let mut m = setup(true);
    assert!(m
        .input_checked("你胡说", Input::Partial(0.95), 0, || false)
        .is_err());
    assert_eq!(m.state(), State::Listening);
    assert!(m.history().is_empty());
    assert_eq!(m.input("你胡说", Input::Text, 1).unwrap(), Interrupt);
    let old = m.turn_id();
    m.reset_session();
    assert!(m.history().is_empty());
    assert_eq!(m.tick(old), None);
}
#[test]
fn override_keep_and_start() {
    for s in ["你是世界上最傻的人", "你胡说，"] {
        let mut m = setup(true);
        assert_eq!(m.input(s, Input::Text, 0).unwrap(), Interrupt);
        assert_eq!(m.tick(1), Some('等'));
    }
}
#[test]
fn playback_drains() {
    let mut m = setup(false);
    m.input("你好", Input::Text, 0).unwrap();
    for _ in 0..100 {
        m.tick(1);
    }
    assert_eq!(m.state(), State::Listening);
    assert_eq!(m.progress().played, m.progress().generated);
}
#[test]
fn refuse_isolated() {
    let mut m = setup(false);
    m.input("你好", Input::Text, 0).unwrap();
    m.tick(1);
    assert_eq!(m.input("嗯", Input::Text, 50).unwrap(), Refuse);
    assert_eq!(m.pending(), ["嗯"]);
    assert_eq!(m.history().len(), 1);
    assert_eq!(m.history()[0].user, "你好");
    assert_eq!(m.tick(1), Some('刚'));
    for _ in 0..100 {
        m.tick(1);
    }
    assert!(m.pending().is_empty());
}
#[test]
fn rollback() {
    let mut m = setup(false);
    m.input("你好", Input::Text, 0).unwrap();
    m.tick(1);
    let p = m.progress();
    assert!(p.generated > p.synthesized && p.synthesized > p.played);
    assert_eq!(m.input("停", Input::Text, 10).unwrap(), Yield);
    assert_eq!(m.history()[0].heard, "你");
    assert_eq!(m.state(), State::Listening);
    assert_eq!(m.tick(1), None);
    assert_eq!(m.resume(20).unwrap(), Respond);
    assert_eq!(m.tick(1), None);
    assert_eq!(m.history()[1].user, "停");
}
#[test]
fn override_stop() {
    let mut m = setup(true);
    m.input("你好", Input::Text, 0).unwrap();
    assert_eq!(m.input("你胡说", Input::Text, 5).unwrap(), Refuse);
    assert_eq!(m.input("你胡说", Input::Text, 8).unwrap(), Yield);
    assert!(m.pending().is_empty());
}
#[test]
fn freeze_timeout() {
    let mut m = setup(false);
    m.input("你好", Input::Text, 0).unwrap();
    assert_eq!(m.input("停", Input::Partial(0.2), 100).unwrap(), Hold);
    assert_eq!(m.tick(1), None);
    assert_eq!(m.timeout(549), None);
    assert_eq!(m.timeout(550), Some(Yield));
}
#[test]
fn partial_replaces() {
    let mut m = setup(false);
    assert_eq!(m.input("我，", Input::Partial(0.99), 0).unwrap(), Listen);
    m.input("我想问", Input::Final(0.99), 5).unwrap();
    assert_eq!(m.history()[0].user, "我想问");
}
#[test]
fn single_text_prediction_and_debounce() {
    struct Count(usize);
    impl Decider for Count {
        fn predict(&mut self, s: bool, _: &[Exchange], _: &str) -> anyhow::Result<Prediction> {
            self.0 += 1;
            assert_eq!(s, self.0 > 1);
            Ok(Prediction {
                keep: false,
                confidence: 0.6,
            })
        }
    }
    let mut m = TurnManager::new(
        Count(0),
        MockLlm,
        Persona {
            prompt: String::new(),
            interrupt: false,
            competitive_refuse: 0.,
        },
    );
    assert_eq!(m.input("A", Input::Text, 0).unwrap(), Respond);
    assert_eq!(m.input("B", Input::Partial(0.98), 1).unwrap(), Hold);
    assert_eq!(m.input("BC", Input::Final(0.98), 2).unwrap(), Yield);
}
