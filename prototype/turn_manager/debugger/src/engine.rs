use crate::lab::{self, Clock, LABELS};
use anyhow::Result;
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    time::{Duration, Instant},
};
use turn_manager::*;

#[derive(Clone, Copy)]
pub enum Edit {
    Select(usize),
    Rate(usize, usize, i16),
    Cool(i32),
    Review,
    Restore,
}
fn tune(profiles: &mut [Policy], index: &mut usize, edit: Edit) -> Result<()> {
    let p = &mut profiles[*index];
    match edit {
        Edit::Select(i) => *index = i,
        Edit::Rate(i, j, delta) => {
            p.matrix[i][j] = (p.matrix[i][j] as i16 + delta).clamp(0, 100) as u8
        }
        Edit::Cool(d) => p.cooldown = (p.cooldown as i32 + d).clamp(0, 10000) as u64,
        Edit::Review => p.review = !p.review,
        Edit::Restore => *p = Policy::load(PRESETS.get(*index).unwrap_or(&"default"))?,
    }
    Ok(())
}
#[test]
fn live_edits_are_bounded_and_isolated() -> Result<()> {
    let mut profiles = PRESETS
        .iter()
        .map(|name| Policy::load(name))
        .collect::<Result<Vec<_>>>()?;
    let mut index = 0;
    for edit in [
        Edit::Select(4),
        Edit::Rate(0, 0, 5),
        Edit::Rate(0, 1, -5),
        Edit::Cool(-250),
        Edit::Review,
    ] {
        tune(&mut profiles, &mut index, edit)?;
    }
    assert_eq!(profiles[4].matrix[0], [100, 55]);
    assert_eq!(profiles[4].cooldown, 1250);
    assert!(!profiles[4].review);
    assert_eq!(profiles[0].matrix[0], [0, 0]);
    tune(&mut profiles, &mut index, Edit::Restore)?;
    assert_eq!(profiles[4].matrix[0], [100, 60]);
    assert!(profiles[4].review);
    Ok(())
}
struct Trace {
    model: firered::FireRed,
    last: Option<f32>,
}
impl Decider for Trace {
    fn predict(&mut self, s: bool, h: &[Exchange], u: &str) -> Result<Prediction> {
        let p = self.model.predict(s, h, u)?;
        self.last = (!s).then_some(if p.keep {
            1. - p.confidence
        } else {
            p.confidence
        });
        Ok(p)
    }
}
#[derive(Clone)]
pub enum Cmd {
    Say(String, Input),
    Reset,
    Tune(Edit),
    Resume,
    Copy(usize),
    Save,
    Load,
    Speed(usize, i64),
    Scenario(usize),
    Cancel,
    ToggleAuto,
    /// 开启/关闭麦克风实时识别（GUI 语音按钮）。
    MicToggle,
    SetLanguage(turn_manager::voice::config::AsrLanguageMode),
    SetAsrModel(asr::AsrModel),
    /// 语音线程上报的状态文本（中间稿/终稿/提示）。
    MicNotice(String),
    /// 语音线程上报的识别文本，注入话轮引擎。
    MicText(asr::AsrResult),
    /// VAD 人声边沿：true=开始说话，false=静音。用于阶段1软冻结。
    MicVad(bool),
    MicEnded(Option<String>),
    /// 切换回复来源：true=真实大模型，false=内置模拟回复。
    LlmToggle(bool),
    Shutdown,
}
#[derive(Default, Clone)]
pub struct Snapshot {
    pub status: String,
    pub ready: bool,
    pub index: usize,
    pub policy: Policy,
    pub detail: String,
    pub state: String,
    pub turn: u64,
    pub events: VecDeque<String>,
    pub input: String,
    pub heard: String,
    pub draft: String,
    pub cache: String,
    pub reason: String,
    pub action: String,
    pub prob: Option<f32>,
    pub ms: f32,
    pub progress: Progress,
    pub speed: [u64; 3],
    pub notice: String,
    pub tension: u8,
    pub rates: [u8; 2],
    pub auto: bool,
    pub request: Option<LlmRequest>,
    pub archive: Vec<(TurnRecord, Exchange)>,
    /// 麦克风实时识别是否运行中。
    pub mic_active: bool,
    pub language: turn_manager::voice::config::AsrLanguageMode,
    pub asr_model: asr::AsrModel,
    /// 麦克风识别状态/提示文本。
    pub mic_status: String,
    /// VAD 是否检测到人声（阶段1插话指示）。
    pub vad_active: bool,
    /// VAD 引擎名称（未启用/降级时为空）。
    pub vad_name: String,
    /// 当前生成回复的模型名称。
    pub llm_name: String,
    /// 大模型不可用或调用失败时的提示；正常时为空。
    pub llm_note: String,
    /// 当前是否使用真实大模型生成回复。
    pub llm_real: bool,
}
/// 依据配置构造大模型，返回（模型、名称、提示）。真实模型不可用时回退到模拟回复。
#[cfg(feature = "llm-siliconflow")]
fn build_llm(real: bool, cfg: LlmCfg) -> (Box<dyn Llm>, String, String) {
    let cfg = cfg.as_ref();
    if real {
        if let Some(c) = cfg {
            if let Ok(l) = llm::SiliconFlowLlm::new(c.clone()) {
                let name = l.name();
                return (Box::new(l), name, String::new());
            }
        }
        let hint = cfg.map_or_else(
            || String::new(),
            |c| {
                c.api_key_file.as_ref().map_or_else(
                    || format!("请设置环境变量 {}", c.api_key_env),
                    |p| format!("请设置环境变量 {}，或把密钥写入 {}", c.api_key_env, p.display()),
                )
            },
        );
        return (
            Box::new(AsyncMock),
            "模拟 LLM".into(),
            format!("真实大模型未启用 · {hint}"),
        );
    }
    (Box::new(AsyncMock), "模拟 LLM".into(), String::new())
}
#[cfg(feature = "llm-siliconflow")]
type LlmCfg = Option<llm::LlmConfig>;
#[cfg(not(feature = "llm-siliconflow"))]
type LlmCfg = Option<()>;
#[cfg(not(feature = "llm-siliconflow"))]
fn build_llm(real: bool, _: LlmCfg) -> (Box<dyn Llm>, String, String) {
    (
        Box::new(AsyncMock),
        "模拟 LLM".into(),
        if real { "未编译 llm-siliconflow feature".into() } else { String::new() },
    )
}
pub struct Engine {
    tx: Sender<Cmd>,
    rx: Receiver<Snapshot>,
    mic_stop: Arc<AtomicBool>,
}
impl Drop for Engine {
    fn drop(&mut self) {
        self.mic_stop.store(false, Ordering::SeqCst);
        self.send(Cmd::Shutdown);
    }
}
impl Engine {
    /// 读取 configs/llm.json：有密钥则用真实大模型，否则使用模拟回复并在界面提示。
    pub fn new() -> Self {
        Self::start(Self::load_llm_config().as_ref().is_some_and(llm::LlmConfig::is_real))
    }
    /// 固定使用模拟回复，供不依赖网络的回归测试使用。
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn mock() -> Self {
        Self::start(false)
    }
    fn start(real: bool) -> Self {
        let cfg = Self::load_llm_config();
        let (tx, commands) = mpsc::channel();
        let (updates, rx) = mpsc::channel();
        let mic_stop = Arc::new(AtomicBool::new(false));
        let stop_for_run = Arc::clone(&mic_stop);
        let tx_for_run = tx.clone();
        std::thread::spawn(move || {
            if let Err(e) = run(commands, &updates, tx_for_run, stop_for_run, real, cfg) {
                let _ = updates.send(Snapshot {
                    status: format!("{e:#}"),
                    ..Default::default()
                });
            }
        });
        Self { tx, rx, mic_stop }
    }
    #[cfg(feature = "llm-siliconflow")]
    fn load_llm_config() -> Option<llm::LlmConfig> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../configs/llm.json");
        llm::LlmConfig::load(&path).ok()
    }
    #[cfg(not(feature = "llm-siliconflow"))]
    fn load_llm_config() -> Option<()> {
        None
    }
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
    pub fn read(&self) -> Option<Snapshot> {
        self.rx.try_iter().last()
    }
}
fn log(s: &mut Snapshot, start: Instant, msg: String) {
    s.events
        .push_front(format!("{:>6.2}s   {}", start.elapsed().as_secs_f32(), msg));
    s.events.truncate(80);
}
#[test]
#[ignore = "requires local FireRed weights"]
fn replay_real_model() {
    let e = Engine::mock();
    for (i, expected) in [(0, "Yield"), (1, "Yield"), (2, "Refuse")] {
        e.send(Cmd::Tune(Edit::Select(if i == 1 { 4 } else { 0 })));
        e.send(Cmd::Tune(Edit::Restore));
        // Force the correction to be refused so the subsequent hard stop
        // actually lands during playback rather than a new listening turn.
        if i == 1 {
            e.send(Cmd::Tune(Edit::Rate(2, 1, 100)));
        }
        e.send(Cmd::Speed(0, -3000));
        e.send(Cmd::Speed(2, -50));
        e.send(Cmd::Scenario(i));
        let end = Instant::now() + Duration::from_secs(12);
        loop {
            let s =
                e.rx.recv_timeout(end.saturating_duration_since(Instant::now()))
                    .unwrap();
            assert!(s.ready, "{}", s.status);
            if s.action == expected && s.input == ["等一下", "别说了", "嗯"][i] {
                println!("{i}: {:?}", s.events);
                assert!(s.events.iter().any(|x| x.contains(if i == 2 {
                    "Hold"
                } else if i == 1 {
                    "Interrupt"
                } else {
                    "Refuse"
                })));
                break;
            }
        }
    }
}
#[test]
#[ignore = "requires local FireRed weights"]
fn replay_follow_up() {
    let e = Engine::mock();
    for cmd in [
        Cmd::Tune(Edit::Select(2)),
        Cmd::Tune(Edit::Restore),
        Cmd::Tune(Edit::Rate(1, 1, 100)),
        Cmd::Speed(0, -3000),
        Cmd::Speed(1, 100),
        Cmd::Speed(2, 50),
        Cmd::ToggleAuto,
        Cmd::Say("请问明天的天气怎么样".into(), Input::Final(0.99)),
    ] {
        e.send(cmd);
    }
    let end = Instant::now() + Duration::from_secs(15);
    // This is a barge-in, so wait until playback actually starts.
    loop {
        let s =
            e.rx.recv_timeout(end.saturating_duration_since(Instant::now()))
                .unwrap();
        assert!(s.ready, "{}", s.status);
        if s.progress.played > 0 {
            break;
        }
    }
    e.send(Cmd::Say("需要带伞吗？".into(), Input::Text));
    loop {
        let s =
            e.rx.recv_timeout(end.saturating_duration_since(Instant::now()))
                .unwrap();
        assert!(s.ready, "{}", s.status);
        if s.archive.len() == 2 && s.archive[0].0.status == ReplyStatus::Completed {
            let r = s.request.unwrap();
            assert!(r.follow_up);
            assert_eq!(r.trigger, "需要带伞吗？");
            assert_eq!(r.history[0].heard, s.archive[1].1.heard);
            assert!(s.heard.contains("模拟补答"));
            break;
        }
    }
}
#[test]
#[ignore = "requires local FireRed weights"]
fn replay_thinking() {
    let e = Engine::mock();
    for cmd in [
        Cmd::Tune(Edit::Select(0)),
        Cmd::Tune(Edit::Restore),
        Cmd::Speed(0, 3000),
        Cmd::Scenario(3),
    ] {
        e.send(cmd);
    }
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let s =
            e.rx.recv_timeout(end.saturating_duration_since(Instant::now()))
                .unwrap();
        assert!(s.ready, "{}", s.status);
        if s.events.iter().any(|v| v.contains("取消未播请求")) {
            assert_eq!(s.archive.len(), 1);
            let req = s.request.unwrap();
            assert!(req.history.is_empty());
            assert_eq!(req.trigger, "请问明天的天气怎么样 请问北京会下雨吗？");
            assert_eq!(s.progress.played, 0);
            break;
        }
    }
}
#[test]
#[ignore = "requires local FireRed weights"]
fn replay_silence() {
    let e = Engine::mock();
    for c in [
        Cmd::Tune(Edit::Select(0)),
        Cmd::Tune(Edit::Restore),
        Cmd::Scenario(4),
    ] {
        e.send(c);
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let s =
            e.rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
        assert!(s.ready, "{}", s.status);
        if s.action == "沉默追问" {
            assert!(s.request.unwrap().system.contains("STRATEGY=CLARIFY"));
            assert_eq!(s.input, "我想问一下那个");
            break;
        }
    }
}
fn run(
    rx: Receiver<Cmd>,
    tx: &Sender<Snapshot>,
    cmd_tx: Sender<Cmd>,
    mic_stop: Arc<AtomicBool>,
    llm_real: bool,
    llm_cfg: LlmCfg,
) -> Result<()> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../models/firered");
    let model = firered::FireRed::load(&root, &root.join("onnxruntime.dll"))?;
    let mut notice = "尚未保存".to_string();
    let (mut profiles, index, speed) = match lab::load(lab::path()) {
        Ok(data) => {
            notice = "已加载本地配置".into();
            data
        }
        Err(e) => {
            if lab::path().exists() {
                notice = format!("加载失败：{e}");
            }
            (lab::defaults()?, 0, lab::SPEED)
        }
    };
    let (llm, llm_name, llm_note) = build_llm(llm_real, llm_cfg.clone());
    let base_llm_note = llm_note.clone();
    let llm_real = llm_real && llm_note.is_empty();
    let mut m = TurnManager::new(
        Trace { model, last: None },
        llm,
        profiles[index].persona(),
    )
    .with_thinking();
    m.set_policy(profiles[index].clone());
    let start = Instant::now();
    let mut clock = Clock::default();
    let mut last = 0;
    let mut replay: VecDeque<(u64, Cmd)> = VecDeque::new();
    let mut origin = 0;
    let mut s = Snapshot {
        ready: true,
        status: "FireRedChat   /   Q8   ·   CPU".into(),
        index,
        speed,
        notice,
        llm_name,
        llm_note: llm_note.clone(),
        llm_real,
        ..Default::default()
    };
    match turn_manager::voice::config::AsrLanguageMode::configured() {
        Ok(mode) => s.language = mode,
        Err(err) => s.mic_status = format!("语音配置错误，使用中文优先 · {err:#}"),
    }
    if !llm_note.is_empty() {
        log(&mut s, start, format!("大模型 · {llm_note}"));
    }
    // 真实大模型的调用失败不进入对话历史，单独提示。
    let mut llm_error = Some(None);
    let mut queue = VecDeque::new();
    let mut dirty = true;
    // 麦克风中间稿只暂缓播放和主动追问，丢失终稿也能自动恢复。
    let mut preview_until = 0u64;
    loop {
        if dirty {
            s.policy = profiles[s.index].clone();
            s.turn = m.turn_id();
            s.tension = m.tension(last);
            s.rates = m.effective_rates(Intent::Competitive, last);
            s.auto = m.auto_reply;
            s.request = m.request().cloned();
            s.archive = m
                .records()
                .iter()
                .copied()
                .zip(m.history().iter().cloned())
                .rev()
                .collect();
            s.state = if preview_until > last {
                "识别中 · 等待断句"
            } else if m.is_frozen() {
                "冻结待判"
            } else {
                match m.state() {
                    State::Listening => "倾听中",
                    State::Thinking => "思考中 · 可补充",
                    State::Speaking => "回复中",
                    State::Refusing => "继续说话",
                }
            }
            .into();
            s.heard = m
                .history()
                .last()
                .map(|h| h.heard.clone())
                .unwrap_or_default();
            s.progress = m.progress();
            s.cache = m.pending().join(" / ");
            s.draft = m.draft().into();
            if tx.send(s.clone()).is_err() {
                return Ok(());
            }
            dirty = false;
        }
        if queue.is_empty() {
            match rx.recv_timeout(Duration::from_millis(16)) {
                Ok(cmd) => queue.push_back(cmd),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                _ => (),
            }
        }
        queue.extend(rx.try_iter());
        let now = start.elapsed().as_millis() as u64;
        if m.is_frozen() || (preview_until > last && m.state() != State::Listening) {
            clock.freeze(now - last)
        }
        if preview_until != 0 && now >= preview_until {
            preview_until = 0;
            dirty = true;
        }
        last = now;
        if s.tension != m.tension(now) {
            dirty = true;
            log(&mut s, start, format!("紧张度恢复至 {}/4", m.tension(now)));
        }
        if queue.is_empty() && replay.front().is_some_and(|(at, _)| now >= origin + at) {
            let cmd = replay.pop_front().unwrap().1;
            if m.state() == State::Listening && matches!(&cmd,Cmd::Say(t,_) if explicit_stop(t)) {
                log(&mut s, start, "已让出，跳过重放中的停止指令".into());
                dirty = true;
            } else {
                queue.push_back(cmd);
            }
        }
        if let Some(a) = m.timeout(now) {
            s.detail.clear();
            s.prob = None;
            s.ms = 0.;
            log(
                &mut s,
                start,
                format!(
                    "超时 · 保留已播 {} 字 · 草稿 {}",
                    m.progress().played,
                    m.draft()
                ),
            );
            s.action = format!("{a:?}");
            s.reason = "防抖窗口超时".into();
            log(&mut s, start, format!("超时 → {a:?}"));
            dirty = true;
        }
        while matches!(m.state(), State::Listening | State::Thinking)
            && matches!(queue.front(), Some(Cmd::Say(_, Input::Partial(_))))
            && matches!(
                queue.get(1),
                Some(Cmd::Say(_, Input::Partial(_) | Input::Final(_)))
            )
        {
            queue.pop_front();
            log(&mut s, start, "合并排队中的 ASR 快照".into());
        }
        if let Some(cmd) = queue.pop_front() {
            dirty = true;
            if matches!(&cmd, Cmd::Say(..) | Cmd::Reset | Cmd::Scenario(_) | Cmd::Resume) {
                preview_until = 0;
            }
            match cmd {
                Cmd::ToggleAuto => {
                    m.auto_reply = !m.auto_reply;
                    continue;
                }
                Cmd::SetLanguage(mode) => {
                    if !s.mic_active {
                        s.language = mode;
                    }
                }
                Cmd::SetAsrModel(model) => {
                    if !s.mic_active {
                        s.asr_model = model;
                    }
                }
                Cmd::MicToggle => {
                    mic_toggle(&cmd_tx, &mic_stop, &mut s);
                    continue;
                }
                Cmd::Shutdown => {
                    mic_stop.store(false, Ordering::SeqCst);
                    return Ok(());
                }
                Cmd::MicNotice(text) => {
                    if mic_stop.load(Ordering::SeqCst) {
                        if text == "VAD 已就绪" {
                            s.vad_name = "silero-vad".into();
                        }
                        s.mic_status = text;
                    }
                    continue;
                }
                Cmd::MicEnded(error) => {
                    preview_until = 0;
                    mic_stop.store(false, Ordering::SeqCst);
                    s.mic_active = false;
                    s.vad_active = false;
                    s.vad_name.clear();
                    let status = error.unwrap_or_else(|| "麦克风已停止".into());
                    log(&mut s, start, format!("语音状态 · {status}"));
                    s.mic_status = status;
                    continue;
                }
                Cmd::LlmToggle(real) => {
                    let (llm, name, note) = build_llm(real, llm_cfg.clone());
                    m.set_llm(llm);
                    s.llm_name = name;
                    s.llm_note = note.clone();
                    s.llm_real = real && note.is_empty();
                    llm_error = Some(None);
                    if real && !s.llm_real {
                        log(&mut s, start, format!("大模型 · 切换失败，继续使用模拟回复 · {note}"));
                    } else {
                        let name = s.llm_name.clone();
                        log(&mut s, start, format!("大模型 · 已切换为 {name}"));
                    }
                    continue;
                }
                Cmd::MicVad(active) => {
                    let changed = s.vad_active != active;
                    s.vad_active = active;
                    if active && changed {
                        // 阶段1：检测到人声，先临时冻结播放（不改 manager 状态、不让话）。
                        // 是否真正让话/停止，交由随后到达的 ASR 终稿决定。
                        if matches!(m.state(), State::Speaking | State::Refusing) {
                            preview_until = preview_until.max(now + 2200);
                            log(&mut s, start, "VAD 人声 · 临时冻结播放".into());
                        } else {
                            log(&mut s, start, "VAD 人声 · 用户开口".into());
                        }
                    } else if !active && changed {
                        log(&mut s, start, "VAD 静音 · 等待 ASR 断句".into());
                    }
                    continue;
                }
                Cmd::MicText(r) => {
                    let label = if r.is_final { "终稿" } else { "中间稿" };
                    s.mic_status = format!("{label} · {}", r.text);
                    if !r.is_final {
                        // 覆盖两个约 960ms 的解码周期，独立于文字输入防抖。
                        preview_until = preview_until.max(now + 2200);
                        s.input = r.text;
                        continue;
                    }
                    // 终稿到达：解除阶段1临时冻结，让终稿判定立即生效。
                    preview_until = 0;
                    let (text, kind) = voice::to_input(&r);
                    log(&mut s, start, format!("语音终稿「{text}」"));
                    queue.push_front(Cmd::Say(text, kind));
                    continue;
                }
                Cmd::Save => {
                    s.notice = match lab::save(lab::path(), &profiles, s.index, s.speed) {
                        Ok(()) => "已保存本地配置".into(),
                        Err(e) => format!("保存失败：{e}"),
                    };
                    continue;
                }
                Cmd::Load => {
                    match lab::load(lab::path()) {
                        Ok((ps, i, speed)) => {
                            profiles = ps;
                            s.index = i;
                            s.speed = speed;
                            m.set_policy(profiles[i].clone());
                            s.notice = "已加载本地配置".into()
                        }
                        Err(e) => s.notice = format!("加载失败：{e}"),
                    };
                    continue;
                }
                Cmd::Speed(i, d) => {
                    s.speed[i] =
                        (s.speed[i] as i64 + d).clamp([0, 1, 1][i], [3000, 100, 50][i]) as u64;
                    s.notice = "流速已修改，未保存".into();
                    continue;
                }
                Cmd::Copy(i) => {
                    profiles[i] = profiles[s.index].clone();
                    s.index = i;
                    s.notice = format!("已复制到 {}，未保存", LABELS[i]);
                    continue;
                }
                Cmd::Cancel => {
                    replay.clear();
                    log(&mut s, start, "已取消后续重放输入".into());
                    continue;
                }
                Cmd::Scenario(_) | Cmd::Reset => {
                    replay.clear();
                    origin = now;
                    if let Cmd::Scenario(i) = cmd {
                        replay = lab::scenario(i);
                    }
                    m.reset_session();
                    if let Cmd::Scenario(i) = cmd {
                        m.set_seed(1700 + i as u64);
                    }
                    s = Snapshot {
                        ready: true,
                        status: s.status,
                        index: s.index,
                        speed: s.speed,
                        notice: s.notice,
                        mic_active: s.mic_active,
                        language: s.language,
                        asr_model: s.asr_model,
                        mic_status: std::mem::take(&mut s.mic_status),
                        llm_name: s.llm_name,
                        llm_note: s.llm_note,
                        llm_real: s.llm_real,
                        ..Default::default()
                    };
                    llm_error = Some(None);
                    continue;
                }
                Cmd::Tune(edit) => {
                    tune(&mut profiles, &mut s.index, edit)?;
                    m.set_policy(profiles[s.index].clone());
                    s.notice = "已修改，未保存".into();
                    let name = LABELS[s.index];
                    log(&mut s, start, format!("{name} · 策略已更新"));
                    continue;
                }
                cmd => {
                    let partial = matches!(cmd, Cmd::Say(_, Input::Partial(_)));
                    let final_say = matches!(cmd, Cmd::Say(_, Input::Final(_)));
                    let speaking = matches!(m.state(), State::Speaking | State::Refusing);
                    let thinking = m.state() == State::Thinking;
                    let prior = m.turn_id();
                    let time = Instant::now();
                    let mut stale = false;
                    let result = if let Cmd::Say(text, kind) = cmd {
                        s.input = text;
                        m.input_checked(&s.input, kind, now, || {
                            queue.extend(rx.try_iter());
                            stale = partial
                                && !speaking
                                && matches!(
                                    queue.front(),
                                    Some(Cmd::Say(_, Input::Partial(_) | Input::Final(_)))
                                );
                            !stale
                        })
                    } else {
                        s.input = m.draft().into();
                        m.resume(now)
                    };
                    if stale {
                        log(&mut s, start, "已合并 ASR 快照".into());
                        continue;
                    }
                    s.ms = time.elapsed().as_secs_f32() * 1000.;
                    let mut a = match result {
                        Ok(a) => a,
                        Err(e) => {
                            s.reason = e.to_string();
                            s.action = "Error".into();
                            s.prob = None;
                            continue;
                        }
                    };
                    // 终稿触发让话（用户在数字人说话时插话）：yield_to 会把用户的话放进
                    // draft 并清空 output，但不会设置 draft_at/finished，poll_initiative
                    // 因此永远不会消费它——状态机会永久停在 Listening + draft，播放冻结。
                    // 用户说完的终稿是一句完整输入，应立即重新评估：用 resume() 消费草稿，
                    // 此时 output 已为 None，会走正常 Respond/Listen 判定，不再重复让话。
                    if final_say && a == Action::Yield && !explicit_stop(&s.input) {
                        match m.resume(now) {
                            Ok(next) => {
                                log(&mut s, start, "让话后自动消费终稿草稿".into());
                                a = next;
                            }
                            Err(e) => {
                                s.reason = e.to_string();
                                s.action = "Error".into();
                                s.prob = None;
                                continue;
                            }
                        }
                    }
                    if thinking && matches!(a, Action::Respond | Action::Interrupt | Action::Listen)
                    {
                        log(
                            &mut s,
                            start,
                            format!("取消未播请求 #{prior} · 已合并补充并重判"),
                        );
                    }
                    s.detail = if a == Action::Hold {
                        String::new()
                    } else {
                        format!(
                            "{} · {} · {} · 紧张 {}/4",
                            LABELS[s.index],
                            m.last_intent.map_or("—", Intent::label),
                            m.last_strategy,
                            m.tension(now)
                        )
                    };
                    s.prob = m.decider().last;
                    s.action = format!("{a:?}");
                    s.reason = match a {
                        Action::Listen if explicit_stop(&s.input) => "停止主动对话，继续倾听",
                        Action::Listen => "语义未完，继续听",
                        Action::Respond => "语义完整，开始回复",
                        Action::Hold => "低置信度，等待确认",
                        Action::Interrupt => "人格策略主动抢话",
                        Action::Yield if explicit_stop(&s.input) => "明确停止，优先让出",
                        Action::Yield => "检测到插话，保留已播内容",
                        Action::Refuse if keep_speaking(&s.input) => "独立附和，不中断播放",
                        Action::Refuse => "人格策略拒绝让出",
                    }
                    .into();
                    if matches!(a, Action::Respond | Action::Interrupt) {
                        clock = Clock::begin(start.elapsed().as_millis() as u64, s.speed);
                    }
                    let raw = s
                        .prob
                        .map(|v| format!("结束 {:.1}%", v * 100.))
                        .unwrap_or_else(|| "插话规则".into());
                    let line = format!(
                        "#{}  {} → {a:?} · {} · {:.1}ms  {} | 已播 {} · 缓存 {} · 草稿 {}",
                        m.turn_id(),
                        raw,
                        s.detail,
                        s.ms,
                        s.input,
                        m.progress().played,
                        m.pending().len(),
                        m.draft()
                    );
                    log(&mut s, start, line);
                }
            }
        }
        if preview_until > now { continue; }
        // 大模型调用失败：写入事件时间轴与状态提示，不作为回复内容播出。
        let err = m.last_llm_error();
        if llm_error != Some(err.clone()) {
            let failed_before = llm_error.as_ref().is_some_and(Option::is_some);
            llm_error = Some(err.clone());
            if let Some(e) = err {
                s.llm_note = format!("调用失败 · {e}");
                log(&mut s, start, format!("大模型调用失败 · {e}"));
                dirty = true;
            } else if failed_before {
                s.llm_note = base_llm_note.clone();
                dirty = true;
            }
        }
        if queue.is_empty() && replay.is_empty() {
            let at = start.elapsed().as_millis() as u64;
            if let Some(event) = m.poll_initiative(at) {
                dirty = true;
                log(&mut s, start, format!("主动对话 · {}", event.label()));
                if event == Initiative::Feedback {
                    s.reason = event.label().into();
                } else {
                    clock = Clock::begin(at, s.speed);
                    s.input = m.request().unwrap().trigger.clone();
                    s.action = event.label().into();
                    s.reason = "等待期间未收到新输入".into();
                    s.prob = None;
                    s.ms = 0.;
                    s.detail = "主动发言 · 用户插话优先".into();
                }
            }
        }
        if m.state() != State::Listening && !m.is_frozen() {
            let elapsed = start.elapsed().as_millis() as u64;
            let (budget, play) = clock.due(elapsed, s.speed);
            let before = m.progress();
            let turn = m.turn_id();
            if let Some(c) = m.advance(turn, budget, play) {
                clock.pause(c);
            }
            if m.turn_id() != turn {
                clock = Clock::begin(elapsed, s.speed);
                s.input = m.request().unwrap().trigger.clone();
                s.action = "Respond".into();
                s.reason = "上一轮播放完成，补答缓存问题".into();
                s.detail = "自动补答 · 无新判定".into();
                s.ms = 0.;
                s.prob = None;
                let line = format!("#{turn} 播放完成 → #{} 补答 {}", m.turn_id(), s.input);
                log(&mut s, start, line);
                dirty = true;
                continue;
            }
            let after = m.progress();
            if before.generated == 0 && after.generated > 0 {
                log(
                    &mut s,
                    start,
                    format!("首字生成 · {} ms", elapsed - clock.start),
                );
            }
            if before.played == 0 && after.played > 0 {
                if s.reason == Initiative::Feedback.label() {
                    s.reason = "已开始播放".into();
                }
                log(
                    &mut s,
                    start,
                    format!("开始播放 · {} ms", elapsed - clock.start),
                );
            }
            dirty |= before.generated != after.generated || before.played != after.played;
            if m.state() == State::Listening {
                dirty = true;
                log(
                    &mut s,
                    start,
                    format!(
                        "播放完成 → Listening · 已播 {} · 草稿 {}",
                        after.played,
                        m.draft()
                    ),
                );
            }
        }
    }
}

/// 切换麦克风实时识别。开启时启动独立线程：麦克风采集 → VoxNexus → Cmd::MicText 注入话轮。
#[cfg(all(feature = "mic", feature = "asr-voxnexus"))]
fn mic_toggle(cmd_tx: &Sender<Cmd>, stop: &Arc<AtomicBool>, s: &mut Snapshot) {
    use turn_manager::asr::{AsrEngine, VoxNexusAsr};
    use turn_manager::audio::MicrophoneSource;
    use std::thread;

    // 线程确认退出前始终占用本次采集，反复点击停止也不会启动第二个线程。
    if s.mic_active {
        stop.store(false, Ordering::SeqCst);
        s.mic_status = "正在收尾…".into();
        return;
    }

    let asr_model = s.asr_model;
    let dir = asr_model.directory();
    let tx = cmd_tx.clone();
    let stop_flag = Arc::clone(stop);
    stop.store(true, Ordering::SeqCst);
    s.mic_active = true;
    s.mic_status = "麦克风启动中…".into();

    let language = s.language;
    let asr_model_name = asr_model.label();
    thread::spawn(move || {
        let run = || -> Result<()> {
            let mut asr = VoxNexusAsr::load_with_mode(&dir, 4, language)?;
            asr.start()?;
            if !stop_flag.load(Ordering::SeqCst) { return Ok(()); }

            // Silero VAD：模型缺失或加载失败时降级为纯 ASR 流程，不阻断识别。
            #[cfg(feature = "silero-vad")]
            let mut vad: Option<turn_manager::vad::SileroVad> = {
                use turn_manager::vad::SileroVad;
                let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../models/silero-vad/silero_vad.onnx");
                match SileroVad::load(&p) {
                    Ok(v) => {
                        let _ = tx.send(Cmd::MicNotice("VAD 已就绪".into()));
                        Some(v)
                    }
                    Err(e) => {
                        let _ = tx.send(Cmd::MicNotice(format!("VAD 未启用 · {e}")));
                        None
                    }
                }
            };
            #[cfg(feature = "silero-vad")]
            let mut vad_on = false;

            let mut mic = MicrophoneSource::open(None, 16000, 20)?;
            use turn_manager::audio::AudioSource;
            let _ = tx.send(Cmd::MicNotice(format!("识别中 · {} · {}", asr_model_name, mic.name())));

            let mut gate = voice::pipeline::TranscriptGate::default();
            // 一帧音频：先过 VAD（阶段1），再过 ASR（阶段2），结果转 Cmd 注入话轮。
            macro_rules! feed {
                ($frame:expr) => {{
                    #[cfg(feature = "silero-vad")]
                    if let Some(v) = vad.as_mut() {
                        use turn_manager::vad::VadEngine;
                        let events = v.push_audio(&$frame)?;
                        let speaking = events.iter().any(|e| matches!(
                            e, turn_manager::vad::VadEvent::SpeechStart | turn_manager::vad::VadEvent::SpeechActive
                        )) || (!events.is_empty() && v.probability() >= 0.5);
                        let silence = events.iter().any(|e| matches!(
                            e, turn_manager::vad::VadEvent::SpeechPause | turn_manager::vad::VadEvent::SpeechEnd
                        ));
                        if speaking && !vad_on {
                            vad_on = true;
                            let _ = tx.send(Cmd::MicVad(true));
                        } else if silence && vad_on {
                            vad_on = false;
                            let _ = tx.send(Cmd::MicVad(false));
                        }
                    }
                    for r in gate.accept(asr.push_audio(&$frame)?)? {
                        if tx.send(Cmd::MicText(r)).is_err() { anyhow::bail!("话轮线程已退出"); }
                    }
                }};
            }
            while stop_flag.load(Ordering::SeqCst) {
                match mic.read()? {
                    Some(frame) => feed!(frame),
                    None => thread::sleep(Duration::from_millis(5)),
                }
            }
            mic.close()?;
            while let Some(frame) = mic.read()? {
                feed!(frame);
            }
            #[cfg(feature = "silero-vad")]
            if let Some(v) = vad.as_mut() {
                v.flush();
                if vad_on { let _ = tx.send(Cmd::MicVad(false)); }
            }
            for r in gate.accept(asr.finish()?)? {
                if tx.send(Cmd::MicText(r)).is_err() { anyhow::bail!("话轮线程已退出"); }
            }
            Ok(())
        };
        let error = run().err().map(|e| format!("语音失败 · {e:#}"));
        let _ = tx.send(Cmd::MicEnded(error));
    });
}

#[cfg(all(test, feature = "mic", feature = "asr-voxnexus"))]
mod microphone_tests {
    use super::*;

    #[test]
    fn stopping_twice_keeps_the_worker_slot_reserved() {
        let (tx, _rx) = mpsc::channel();
        let running = Arc::new(AtomicBool::new(true));
        let mut s = Snapshot { mic_active: true, ..Default::default() };
        for _ in 0..2 {
            mic_toggle(&tx, &running, &mut s);
            assert!(s.mic_active);
            assert!(!running.load(Ordering::SeqCst));
        }
    }

    #[test]
    #[ignore = "requires local FireRed weights"]
    fn vad_edges_update_snapshot() {
        let e = Engine::mock();
        let deadline = Instant::now() + Duration::from_secs(12);
        let next = || e.rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap();
        // 等待引擎就绪。
        loop { if next().ready { break; } }

        e.send(Cmd::MicVad(true));
        loop {
            let s = next();
            if s.vad_active {
                assert!(s.events.iter().any(|x| x.contains("VAD 人声")));
                break;
            }
        }
        e.send(Cmd::MicVad(false));
        loop {
            let s = next();
            if !s.vad_active {
                assert!(s.events.iter().any(|x| x.contains("VAD 静音")));
                break;
            }
        }
        e.send(Cmd::MicEnded(None));
    }

    #[test]
    #[ignore = "requires local models and microphone"]
    fn physical_mic_reopens_after_stop() {
        let e = Engine::mock();
        use turn_manager::voice::config::AsrLanguageMode::{Auto, ChineseFirst, ChineseOnly};
        for mode in [ChineseFirst, ChineseOnly, Auto] {
            e.send(Cmd::SetLanguage(mode));
            e.send(Cmd::MicToggle);
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut started = false;
            let mut stopping = false;
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                assert!(!remaining.is_zero());
                let s = e.rx.recv_timeout(remaining).unwrap();
                assert!(s.ready, "{}", s.status);
                if s.mic_active {
                    started = true;
                    assert_eq!(s.language, mode);
                }
                if !stopping && s.mic_status.starts_with("识别中") {
                    // 即使收到迟到的切换命令，当前会话仍需显示实际使用的模式。
                    e.send(Cmd::SetLanguage(if mode == Auto { ChineseOnly } else { Auto }));
                    std::thread::sleep(Duration::from_millis(1200));
                    e.send(Cmd::MicToggle);
                    stopping = true;
                }
                if started && !s.mic_active {
                    assert_eq!(s.mic_status, "麦克风已停止");
                    assert_eq!(s.language, mode);
                    assert!(stopping);
                    break;
                }
            }
        }
    }

    #[test]
    #[ignore = "requires local FireRed weights"]
    fn preview_then_stop_delivers_final_once() {
        let e = Engine::mock();
        e.send(Cmd::Tune(Edit::Select(0)));
        e.send(Cmd::Tune(Edit::Restore));
        e.send(Cmd::MicText(asr::AsrResult {
            text: "错误失败已停止".into(), ..Default::default()
        }));
        let deadline = Instant::now() + Duration::from_secs(12);
        let next = || e.rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap();
        loop {
            let s = next();
            assert!(s.ready, "{}", s.status);
            if s.input == "错误失败已停止" {
                assert!(s.request.is_none());
                assert!(s.events.iter().all(|x| !x.contains("语音状态")));
                break;
            }
        }
        let text = "你好,怎么不说话?";
        e.send(Cmd::MicText(asr::AsrResult {
            text: text.into(), is_final: true, ..Default::default()
        }));
        e.send(Cmd::MicEnded(None));
        loop {
            let s = next();
            if s.mic_status == "麦克风已停止" && s.progress.played > 0 {
                assert_eq!(s.request.unwrap().trigger, text);
                assert_eq!(s.events.iter().filter(|x| x.contains("语音终稿")).count(), 1);
                break;
            }
        }
    }

    /// 没有密钥时切换到真实大模型必须安全回退到模拟回复，并在界面说明原因。
    #[test]
    fn llm_toggle_without_key_keeps_mock_and_explains() {
        let e = Engine::mock();
        let deadline = Instant::now() + Duration::from_secs(12);
        let next = || e.rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap();
        loop {
            if next().ready { break; }
        }
        e.send(Cmd::LlmToggle(true));
        // 本机可能配有密钥：两种结果都必须自洽。
        loop {
            let s = next();
            assert!(s.ready, "{}", s.status);
            if let Some(x) = s.events.front().filter(|x| x.contains("大模型 · ")) {
                if s.llm_real {
                    assert!(s.llm_note.is_empty(), "{}", s.llm_note);
                    assert!(s.llm_name.contains("SiliconFlow"));
                } else {
                    assert_eq!(s.llm_name, "模拟 LLM");
                    assert!(s.llm_note.contains("真实大模型未启用"), "{}", s.llm_note);
                    assert!(x.contains("切换失败"), "{x}");
                }
                break;
            }
        }
        // 切回模拟始终可用。
        e.send(Cmd::LlmToggle(false));
        loop {
            let s = next();
            if s.events.front().is_some_and(|x| x.contains("已切换为 模拟 LLM")) {
                assert!(!s.llm_real);
                assert!(s.llm_note.is_empty());
                break;
            }
        }
    }

    /// 端到端：文字输入 → FireRedChat 判定 → 真实大模型流式生成 → 模拟播放 → 写入聊天记录。
    /// 需要本机配置 SiliconFlow 密钥；未配置时直接跳过。
    #[test]
    #[ignore = "requires SiliconFlow API key"]
    fn real_llm_reply_streams_into_chat_history() {
        if !turn_manager::llm::LlmConfig::load(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../configs/llm.json"
        )))
        .is_ok_and(|c| c.is_real() && c.resolve_key().is_some())
        {
            eprintln!("未配置密钥，跳过");
            return;
        }
        let e = Engine::new();
        let deadline = Instant::now() + Duration::from_secs(30);
        let next = || e.rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap();
        loop {
            let s = next();
            assert!(s.ready, "{}", s.status);
            assert!(s.llm_real, "{}", s.llm_note);
            if s.status.contains("FireRedChat") && s.archive.is_empty() {
                break;
            }
        }
        e.send(Cmd::Say("请用一句话介绍你自己".into(), Input::Text));
        loop {
            let s = next();
            assert!(s.llm_note.is_empty(), "{}", s.llm_note);
            if let Some((r, h)) = s.archive.first() {
                if r.status == turn_manager::ReplyStatus::Completed && !h.heard.is_empty() {
                    assert_eq!(h.user, "请用一句话介绍你自己");
                    assert!(!h.heard.contains("模拟"), "{}", h.heard);
                    assert!(r.progress.played >= 4, "{:?}", r.progress);
                    break;
                }
            }
        }
    }

    /// 复现：数字人播放中用户插话，终稿触发 Yield 让话后，草稿必须被自动消费，
    /// 否则状态机会永久停在 Listening + draft（界面表现为"卡住"、播放冻结）。
    #[test]
    #[ignore = "requires local FireRed weights"]
    fn final_barge_in_resumes_draft_instead_of_stalling() {
        let e = Engine::mock();
        e.send(Cmd::Tune(Edit::Select(0)));
        e.send(Cmd::Tune(Edit::Restore));
        e.send(Cmd::Speed(0, -3000)); // 放慢生成，维持播放态
        // 让数字人先进入回复播放。
        e.send(Cmd::Say("你好，请介绍一下你自己".into(), Input::Text));
        let deadline = Instant::now() + Duration::from_secs(20);
        let next = || e.rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap();
        loop {
            let s = next();
            assert!(s.ready, "{}", s.status);
            if s.progress.played > 0 {
                break;
            }
        }
        // 播放中插话，终稿 —— 与用户截图相同的原句。
        e.send(Cmd::Say("你真的很猫火".into(), Input::Final(0.9)));
        loop {
            let s = next();
            assert!(s.ready, "{}", s.status);
            if s.events.iter().any(|x| x.contains("让话后自动消费终稿草稿")) {
                // 修复命中：草稿被重新评估，进入新一轮回复（request 已重建）。
                assert!(s.request.is_some(), "终稿应触发新一轮回复，而不是卡在倾听");
                break;
            }
        }
    }
}

/// 未启用语音 feature 时，点击按钮给出明确提示。
#[cfg(not(all(feature = "mic", feature = "asr-voxnexus")))]
fn mic_toggle(_cmd_tx: &Sender<Cmd>, _stop: &Arc<AtomicBool>, s: &mut Snapshot) {
    s.mic_status = "未启用语音功能：需用 --features \"mic,asr-voxnexus\" 编译".into();
}
