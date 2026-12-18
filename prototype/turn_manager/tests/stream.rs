use turn_manager::*;
#[test]
fn six_mock_styles() {
    let mut unique = std::collections::HashSet::new();
    for key in PRESETS {
        let policy = Policy::load(key).unwrap();
        let text: String = MockLlm
            .stream(&policy.prompt, Action::Respond, &[], "下雨")
            .collect();
        assert!(unique.insert(text));
    }
}
#[test]
fn interruption_before_first_token() {
    let mut m = TurnManager::new(
        MockDecision,
        MockLlm,
        Policy::load("gentle").unwrap().persona(),
    );
    m.input("你好", Input::Text, 0).unwrap();
    assert_eq!(m.advance(1, 0, true), None);
    assert_eq!(m.input("停", Input::Text, 20).unwrap(), Action::Yield);
    assert_eq!(m.advance(1, 5, true), None);
    assert!(m.history()[0].heard.is_empty());
}
#[test]
fn frozen_and_rollback() {
    let mut m = TurnManager::new(
        MockDecision,
        MockLlm,
        Policy::load("default").unwrap().persona(),
    );
    m.input("你好", Input::Text, 0).unwrap();
    m.advance(1, 3, false);
    assert_eq!(m.progress().generated, 3);
    assert_eq!(m.progress().played, 0);
    m.advance(1, 0, true);
    assert_eq!(
        m.input("嗯", Input::Partial(0.3), 100).unwrap(),
        Action::Hold
    );
    m.advance(1, 4, true);
    assert_eq!(m.progress().generated, 3);
    assert_eq!(
        m.input("嗯", Input::Final(1.), 200).unwrap(),
        Action::Refuse
    );
    m.advance(1, 0, true);
    assert_eq!(m.input("停", Input::Text, 300).unwrap(), Action::Yield);
    assert_eq!(m.history()[0].heard.chars().count(), 2);
}
