use turn_manager::*;
fn setup(name: &str) -> TurnManager<MockDecision> {
    let mut p = Policy::load(name).unwrap();
    p.matrix = [[0, 100]; 4];
    let mut m = TurnManager::new(MockDecision, MockLlm, p.persona()).with_thinking();
    m.set_policy(p);
    m
}
fn finish(m: &mut TurnManager<MockDecision>) {
    for _ in 0..160 {
        m.tick(m.turn_id());
    }
    assert_eq!(m.state(), State::Listening);
}
#[test]
fn personality_waits_and_clarifies_once() {
    for (name, wait) in [("lively", 2750), ("gentle", 5000)] {
        let mut m = setup(name);
        assert_eq!(m.poll_initiative(0), None);
        m.input("我想，", Input::Text, 1).unwrap();
        assert_eq!(m.poll_initiative(wait), None);
        assert_eq!(m.poll_initiative(wait + 1), Some(Initiative::Clarify));
        assert_eq!(m.request().unwrap().trigger, "我想，");
        finish(&mut m);
        assert!(m.history()[0].heard.contains("接着说"));
        for now in [10000, 60000, 120000] {
            assert_eq!(m.poll_initiative(now), None);
        }
        assert_eq!(m.records().len(), 1);
    }
}
#[test]
fn feedback_once_without_advancing_reply() {
    let mut m = setup("default");
    m.input("你好", Input::Text, 0).unwrap();
    assert_eq!(m.poll_initiative(0), None);
    assert_eq!(m.poll_initiative(1499), None);
    assert_eq!(m.poll_initiative(1500), Some(Initiative::Feedback));
    assert_eq!(m.poll_initiative(25000), None);
    assert_eq!(m.progress().played, 0);
    assert_eq!(m.state(), State::Thinking);
    m.input("再补充", Input::Text, 26000).unwrap();
    assert_eq!(m.history().len(), 1);
}
#[test]
fn extends_once_without_inventing_user() {
    let mut m = setup("default");
    m.input("周末旅行", Input::Text, 0).unwrap();
    finish(&mut m);
    assert_eq!(m.poll_initiative(2000), None);
    assert_eq!(m.poll_initiative(9999), None);
    assert_eq!(m.poll_initiative(10000), Some(Initiative::Continue));
    let r = m.request().unwrap();
    assert!(r.trigger.is_empty());
    assert_eq!(r.history.len(), 1);
    finish(&mut m);
    assert!(m.history()[1].heard.contains("周末旅行"));
    assert_eq!(m.poll_initiative(99000), None);
    assert_eq!(m.poll_initiative(199000), None);
}
#[test]
fn interrupt_and_rearm_after_cooldown() {
    let mut m = setup("default");
    m.input("我想，", Input::Text, 0).unwrap();
    assert_eq!(m.poll_initiative(3000), Some(Initiative::Clarify));
    m.tick(m.turn_id());
    assert_eq!(
        m.input("我还没说完", Input::Text, 3100).unwrap(),
        Action::Yield
    );
    m.input("其实，", Input::Text, 3300).unwrap();
    assert_eq!(m.poll_initiative(7000), None);
    assert_eq!(m.poll_initiative(16500), Some(Initiative::Clarify));
    m.reset_session();
    assert_eq!(m.poll_initiative(99999), None);
}
#[test]
fn stop_hold_and_goodbye_suppress_idle() {
    let mut m = setup("default");
    m.input("我想，", Input::Text, 0).unwrap();
    m.input("北京", Input::Partial(0.2), 2900).unwrap();
    assert_eq!(m.poll_initiative(3000), None);
    m.timeout(3500);
    assert_eq!(m.poll_initiative(9999), None);
    m.input("北京", Input::Text, 10000).unwrap();
    m.input("停一下", Input::Text, 11000).unwrap();
    assert_eq!(m.poll_initiative(90000), None);
    m.reset_session();
    m.input("再见", Input::Text, 0).unwrap();
    finish(&mut m);
    m.poll_initiative(1000);
    assert_eq!(m.poll_initiative(60000), None);
}
