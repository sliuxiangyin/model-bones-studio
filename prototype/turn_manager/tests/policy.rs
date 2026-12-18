use turn_manager::*;
fn manager(p: Policy) -> TurnManager<MockDecision> {
    let mut m = TurnManager::new(MockDecision, MockLlm, p.persona());
    m.set_policy(p);
    m
}
#[test]
fn profiles_and_intents() {
    for name in PRESETS {
        Policy::load(name).unwrap();
    }
    assert!(Policy::load("missing").is_err());
    for (s, i) in [
        ("你胡说", Intent::Competitive),
        ("我说的是", Intent::Correction),
        ("请问", Intent::Question),
        ("嗯。", Intent::Backchannel),
        ("你胡说，等一下", Intent::Stop),
        ("周末", Intent::Other),
    ] {
        assert_eq!(keywords(s), i);
    }
}
#[test]
fn matrix_and_cooldown() {
    let mut p = Policy::load("gentle").unwrap();
    p.matrix[1] = [100, 100];
    p.cooldown = 500;
    let mut m = manager(p);
    assert_eq!(
        m.input("请问，", Input::Text, 1).unwrap(),
        Action::Interrupt
    );
    assert_eq!(m.input("请问", Input::Text, 2).unwrap(), Action::Refuse);
    assert_eq!(m.input("请问", Input::Text, 3).unwrap(), Action::Yield);
    assert!(m.last_strategy.contains("冷却"));
}
#[test]
fn review_after_playback() {
    for review in [true, false] {
        let mut p = Policy::load("default").unwrap();
        p.review = review;
        p.matrix[2][1] = 100;
        let mut m = manager(p);
        m.input("你好", Input::Text, 0).unwrap();
        m.input("嗯", Input::Text, 1).unwrap();
        assert_eq!(m.input("不对", Input::Text, 10).unwrap(), Action::Refuse);
        assert!(m.draft().is_empty());
        for _ in 0..120 {
            m.tick(1);
        }
        assert_eq!(m.draft(), if review { "不对" } else { "" });
        assert_eq!(m.history().len(), 1);
        assert!(m.pending().is_empty());
    }
}
#[test]
fn hard_stop_and_reset() {
    let mut p = Policy::load("dominant").unwrap();
    p.matrix = [[100, 100]; 4];
    let mut m = manager(p);
    m.input("你好", Input::Text, 1).unwrap();
    assert_eq!(
        m.input("你胡说，别说了", Input::Text, 2).unwrap(),
        Action::Yield
    );
    m.reset_session();
    assert!(m.last_intent.is_none());
    assert_eq!(m.input("你好", Input::Text, 3).unwrap(), Action::Interrupt);
}
