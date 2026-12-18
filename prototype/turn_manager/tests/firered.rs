use turn_manager::*;
#[test]
fn reliable_final_is_not_stranded() {
    struct Moderate;
    impl Decider for Moderate {
        fn predict(&mut self, _: bool, _: &[Exchange], _: &str) -> anyhow::Result<Prediction> {
            Ok(Prediction {
                keep: false,
                confidence: 0.84,
            })
        }
    }
    let mut m = TurnManager::new(
        Moderate,
        MockLlm,
        Persona {
            prompt: String::new(),
            interrupt: false,
            competitive_refuse: 0.,
        },
    );
    assert_eq!(
        m.input("我想去北京旅游", Input::Final(0.95), 0).unwrap(),
        Action::Respond
    );
}
#[test]
fn standalone_only() {
    for s in ["嗯。", "对对对", "你继续", "然后呢"] {
        assert!(keep_speaking(s));
    }
    for s in [
        "嗯，等一下",
        "对，但我说的是",
        "停",
        "不是这个意思",
        "我有个问题",
        "你胡说",
    ] {
        assert!(!keep_speaking(s));
    }
}
#[test]
fn stop_overrides_persona() {
    let mut m = TurnManager::new(
        MockDecision,
        MockLlm,
        Persona {
            prompt: String::new(),
            interrupt: true,
            competitive_refuse: 1.,
        },
    );
    m.input("你好", Input::Text, 0).unwrap();
    assert_eq!(
        m.input("你胡说，别说了", Input::Text, 10).unwrap(),
        Action::Yield
    );
}
#[cfg(feature = "onnx")]
#[test]
#[ignore = "requires local FireRed files"]
fn cpu() -> anyhow::Result<()> {
    use std::time::Instant;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("models/firered");
    let t = Instant::now();
    let mut d = firered::FireRed::load(&root, &root.join("onnxruntime.dll"))?;
    println!("load {:?}", t.elapsed());
    let texts = [
        "我今天想去",
        "我今天想去北京旅游",
        "其实我觉得这个事情",
        "其实我觉得这个事情不太合理",
        "请问明天的天气怎么样",
        "我想问一下那个",
    ];
    for s in texts {
        println!("{s} {:.5}", d.probability(s)?);
    }
    let mut ms = vec![];
    for i in 0..60 {
        let t = Instant::now();
        d.predict(false, &[], texts[i % texts.len()])?;
        ms.push(t.elapsed().as_micros());
    }
    ms.sort();
    println!("n=60 p50={}us p95={}us max={}us", ms[29], ms[56], ms[59]);
    assert!(d.predict(false, &[], texts[0])?.keep);
    assert!(!d.predict(false, &[], texts[4])?.keep);
    let mut m = TurnManager::new(
        d,
        MockLlm,
        Persona {
            prompt: String::new(),
            interrupt: false,
            competitive_refuse: 0.,
        },
    );
    assert_eq!(m.input(texts[4], Input::Text, 0)?, Action::Respond);
    m.tick(1);
    assert_eq!(m.input("嗯", Input::Text, 10)?, Action::Refuse);
    assert_eq!(m.input("嗯，等一下", Input::Text, 20)?, Action::Yield);
    assert_eq!(m.history()[0].heard, "你");
    Ok(())
}
