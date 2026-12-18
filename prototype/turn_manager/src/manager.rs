use super::*;
use std::collections::VecDeque;

use rand::{rngs::StdRng, Rng, SeedableRng};
use std::{sync::mpsc, task::Poll};

/// Each request owns its receiver. Dropping it cancels even a blocked producer.
pub enum ReplyStream {
    Immediate(Box<dyn Iterator<Item = char>>),
    Async(mpsc::Receiver<char>),
}
impl ReplyStream {
    /// 非阻塞地取下一个字符；`Poll::Pending` 表示暂时没有数据，`Ready(None)` 表示生成结束。
    pub fn poll(&mut self) -> Poll<Option<char>> {
        match self {
            Self::Immediate(iter) => Poll::Ready(iter.next()),
            Self::Async(rx) => match rx.try_recv() {
                Ok(c) => Poll::Ready(Some(c)),
                Err(mpsc::TryRecvError::Empty) => Poll::Pending,
                Err(mpsc::TryRecvError::Disconnected) => Poll::Ready(None),
            },
        }
    }
}
pub trait Llm {
    fn start(&mut self, r: &LlmRequest) -> ReplyStream {
        ReplyStream::Immediate(self.stream(&r.system, r.action, &r.history, &r.trigger))
    }
    // Real implementation: stream(persona + strategy, history, trigger).
    // Dropping the stream must cancel generation.
    fn stream(
        &mut self,
        persona: &str,
        strategy: Action,
        history: &[Exchange],
        trigger: &str,
    ) -> Box<dyn Iterator<Item = char>>;
    /// 最近一次生成失败的原因；失败时不产出字符，由宿主单独提示。
    fn last_error(&self) -> Option<String> {
        None
    }
}
impl<T: Llm + ?Sized> Llm for Box<T> {
    fn start(&mut self, r: &LlmRequest) -> ReplyStream {
        (**self).start(r)
    }
    fn stream(
        &mut self,
        persona: &str,
        strategy: Action,
        history: &[Exchange],
        trigger: &str,
    ) -> Box<dyn Iterator<Item = char>> {
        (**self).stream(persona, strategy, history, trigger)
    }
    fn last_error(&self) -> Option<String> {
        (**self).last_error()
    }
}
pub struct AsyncMock;
impl Llm for AsyncMock {
    fn start(&mut self, r: &LlmRequest) -> ReplyStream {
        let (tx, rx) = mpsc::sync_channel(4);
        let request = r.clone();
        std::thread::spawn(move || {
            for c in MockLlm.stream(
                &request.system,
                request.action,
                &request.history,
                &request.trigger,
            ) {
                if tx.send(c).is_err() {
                    break;
                }
            }
        });
        ReplyStream::Async(rx)
    }
    fn stream(
        &mut self,
        p: &str,
        a: Action,
        h: &[Exchange],
        s: &str,
    ) -> Box<dyn Iterator<Item = char>> {
        MockLlm.stream(p, a, h, s)
    }
}
#[derive(Default)]
struct InitiativeClock {
    draft_at: Option<u64>,
    started: Option<u64>,
    finished_at: Option<u64>,
    finished: bool,
    proactive: bool,
    feedback: bool,
    after: u64,
    feedback_after: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Initiative {
    Clarify,
    Continue,
    Feedback,
}
impl Initiative {
    pub fn label(self) -> &'static str {
        match self {
            Self::Clarify => "沉默追问",
            Self::Continue => "延续话题",
            Self::Feedback => "嗯，让我想想……",
        }
    }
}
pub struct MockLlm;
impl Llm for MockLlm {
    fn stream(
        &mut self,
        persona: &str,
        a: Action,
        history: &[Exchange],
        s: &str,
    ) -> Box<dyn Iterator<Item = char>> {
        let cut = a == Action::Interrupt;
        let text = if persona.contains("[STRATEGY=CLARIFY]") {
            "我在听，你刚才想接着说什么？".into()
        } else if persona.contains("[STRATEGY=CONTINUE]") {
            let topic: String = history
                .last()
                .map_or("", |h| h.user.as_str())
                .chars()
                .take(24)
                .collect();
            format!("刚才聊到「{topic}」，你还想聊聊哪一部分？")
        } else if persona.contains("[STRATEGY=FOLLOW_UP]") {
            format!("回到你刚才的问题「{s}」。这是模拟补答。")
        } else if persona.starts_with("温柔") {
            if cut {
                "抱歉，能让我先确认一下吗？".into()
            } else {
                format!("我听到了，你说的是「{s}」。慢慢来，我在听，你还有想补充的吗？")
            }
        } else if persona.starts_with("区分") {
            if cut {
                "先确认一下，这里说的是事实还是推测？".into()
            } else {
                format!("关于「{s}」，我们可以分两步：先确认已知信息，再讨论结论。")
            }
        } else if persona.starts_with("热情") {
            if cut {
                "等等，我有个新想法！".into()
            } else {
                format!("好呀！说到「{s}」，你最想先聊哪一点？")
            }
        } else if persona.starts_with("直接") {
            if cut {
                "先听我说重点。".into()
            } else {
                format!("直说吧，重点是「{s}」。")
            }
        } else if persona.starts_with("有主见") && !cut {
            format!("你提到「{s}」。我有不同的看法，先说说你的依据吧。")
        } else if cut {
            "等一下，我不同意这个说法。我们可以就事论事。".to_string()
        } else {
            format!("你刚才说的是「{s}」。这是模拟回复，你可以在我说话时随时插话。")
        };
        Box::new(text.chars().collect::<Vec<_>>().into_iter())
    }
}
#[derive(Default, Debug, Clone, Copy)]
pub struct Progress {
    pub generated: usize,
    pub synthesized: usize,
    pub played: usize,
}
struct Output {
    stream: ReplyStream,
    // Prefix preceding the current cumulative ASR snapshot.
    prefix: Option<String>,
    text: VecDeque<char>,
    audio: VecDeque<char>,
    end: bool,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    Text,
    Partial(f32),
    Final(f32),
}
struct Hold {
    until: u64,
    user: String,
    keep: bool,
    source: Input,
}
pub struct TurnManager<D, L = MockLlm> {
    decision: D,
    llm: L,
    persona: Persona,
    policy: Option<Policy>,
    records: Vec<TurnRecord>,
    request: Option<LlmRequest>,
    mood: context::Mood,
    pub auto_reply: bool,
    thinking_enabled: bool,
    initiative: InitiativeClock,
    rng: StdRng,
    refusals: u8,
    draft_prefix: Option<String>,
    pub refusal_limit: u8,
    pub last_intent: Option<Intent>,
    pub last_strategy: String,
    state: State,
    id: u64,
    history: Vec<Exchange>,
    pending: Vec<String>,
    output: Option<Output>,
    progress: Progress,
    hold: Option<Hold>,
    interrupt_after: u64,
    refuse_after: u64,
    pub classify: fn(&str) -> Intent,
    draft: String,
    partial: bool,
}
impl<D: Decider, L: Llm> TurnManager<D, L> {
    pub fn new(decision: D, llm: L, persona: Persona) -> Self {
        Self {
            decision,
            llm,
            persona,
            policy: None,
            records: vec![],
            request: None,
            mood: Default::default(),
            auto_reply: false,
            thinking_enabled: false,
            initiative: Default::default(),
            rng: StdRng::from_entropy(),
            refusals: 0,
            refusal_limit: 2,
            draft_prefix: None,
            last_intent: None,
            last_strategy: String::new(),
            state: State::Listening,
            id: 0,
            history: vec![],
            pending: vec![],
            output: None,
            progress: Progress::default(),
            hold: None,
            interrupt_after: 0,
            refuse_after: 0,
            classify: keywords,
            draft: String::new(),
            partial: false,
        }
    }
    pub fn decider(&self) -> &D {
        &self.decision
    }
    /// 运行时替换大模型（如在真实模型与模拟回复之间切换）。只影响之后发起的生成。
    pub fn set_llm(&mut self, llm: L) {
        self.llm = llm;
    }
    pub fn last_llm_error(&self) -> Option<String> {
        self.llm.last_error()
    }
    pub fn with_thinking(mut self) -> Self {
        self.thinking_enabled = true;
        self
    }
    pub fn set_seed(&mut self, seed: u64) {
        self.rng = StdRng::seed_from_u64(seed);
    }
    pub fn reset_session(&mut self) {
        self.initiative = Default::default();
        self.draft_prefix = None;
        self.refusals = 0;
        self.id += 1;
        self.history.clear();
        self.records.clear();
        self.request = None;
        self.mood = Default::default();
        self.pending.clear();
        self.output = None;
        self.draft.clear();
        self.partial = false;
        self.hold = None;
        self.state = State::Listening;
        self.progress = Progress::default();
        self.interrupt_after = 0;
        self.refuse_after = 0;
        self.last_intent = None;
        self.last_strategy.clear();
    }
    pub fn set_persona(&mut self, persona: Persona) {
        self.policy = None;
        self.persona = persona;
    }
    pub fn set_policy(&mut self, policy: Policy) {
        self.persona = policy.persona();
        self.policy = Some(policy);
    }
    pub fn records(&self) -> &[TurnRecord] {
        &self.records
    }
    pub fn request(&self) -> Option<&LlmRequest> {
        self.request.as_ref()
    }
    pub fn tension(&self, now: u64) -> u8 {
        self.mood.level(now)
    }
    pub fn effective_rates(&self, intent: Intent, now: u64) -> [u8; 2] {
        let base = self.policy.as_ref().map_or([0; 2], |p| p.rates(intent));
        if intent == Intent::Competitive {
            self.mood.rates(base, now)
        } else {
            base
        }
    }
    fn sample(&mut self, intent: Intent, speaking: bool, now: u64) -> bool {
        let chance = self
            .policy
            .as_ref()
            .map(|_| self.effective_rates(intent, now)[usize::from(speaking)] as f64 / 100.)
            .unwrap_or_else(|| {
                if intent != Intent::Competitive {
                    0.
                } else if speaking {
                    self.persona.competitive_refuse
                } else {
                    f64::from(self.persona.interrupt as u8)
                }
            });
        let deadline = if speaking {
            self.refuse_after
        } else {
            self.interrupt_after
        };
        if now < deadline {
            self.last_strategy = format!("冷却剩余 {} ms", deadline - now);
            return false;
        }
        let hit = self.rng.gen::<f64>() < chance;
        self.last_strategy = format!(
            "{} {:.0}% · {}",
            if speaking { "拒让" } else { "抢话" },
            chance * 100.,
            if hit { "命中" } else { "未命中" }
        );
        hit
    }
    pub fn state(&self) -> State {
        self.state
    }
    pub fn history(&self) -> &[Exchange] {
        &self.history
    }
    pub fn draft(&self) -> &str {
        &self.draft
    }
    /// Explicit re-evaluation after yielding, without duplicating the input.
    pub fn resume(&mut self, now: u64) -> Result<Action> {
        ensure!(
            self.output.is_none() && !self.draft.is_empty(),
            "no waiting input"
        );
        let draft = std::mem::take(&mut self.draft);
        let result = self.evaluate(&draft, Input::Text, now, || true, false);
        if result.is_err() {
            self.draft = draft;
        }
        result
    }
    pub fn pending(&self) -> &[String] {
        &self.pending
    }
    pub fn progress(&self) -> Progress {
        self.progress
    }
    pub fn turn_id(&self) -> u64 {
        self.id
    }
    pub fn is_frozen(&self) -> bool {
        self.hold.is_some() && self.output.is_some()
    }
    pub fn input(&mut self, text: &str, source: Input, now: u64) -> Result<Action> {
        self.input_checked(text, source, now, || true)
    }
    /// Discard obsolete inference before mutating history, output or cooldowns.
    pub fn input_checked(
        &mut self,
        text: &str,
        source: Input,
        now: u64,
        current: impl FnOnce() -> bool,
    ) -> Result<Action> {
        self.evaluate(text, source, now, current, true)
    }
    fn evaluate(
        &mut self,
        text: &str,
        source: Input,
        now: u64,
        current: impl FnOnce() -> bool,
        fresh: bool,
    ) -> Result<Action> {
        let text = text.trim();
        ensure!(!text.is_empty(), "empty input");
        let thinking = self.state == State::Thinking;
        let replace = thinking && !explicit_stop(text) && !keep_speaking(text);
        let speaking = self.output.is_some() && !replace;
        let snapshot = !matches!(source, Input::Text);
        let prefix = if replace {
            let old = self.output.as_ref().unwrap();
            old.prefix
                .as_deref()
                .filter(|_| snapshot)
                .unwrap_or(&self.history.last().unwrap().user)
        } else if speaking {
            ""
        } else if snapshot && self.partial {
            self.draft_prefix.as_deref().unwrap_or("")
        } else {
            &self.draft
        };
        let user = if prefix.is_empty() {
            text.to_owned()
        } else {
            format!("{prefix} {text}")
        };
        let partial_prefix = matches!(source, Input::Partial(_)).then(|| prefix.to_owned());
        let end = self.history.len() - usize::from(replace);
        let p = self
            .decision
            .predict(speaking, &self.history[..end], &user)?;
        ensure!(
            (0.0..=1.0).contains(&p.confidence),
            "invalid decision confidence"
        );
        ensure!(current(), "superseded input");
        let repeated = self.hold.as_ref().is_some_and(|h| {
            h.keep == p.keep
                && now < h.until
                && matches!(h.source,Input::Partial(c)|Input::Final(c) if c>=0.65)
        });
        if let Input::Partial(c) | Input::Final(c) = source {
            ensure!((0.0..=1.0).contains(&c), "invalid ASR confidence");
            // A reliable final snapshot has no subsequent partial to confirm it.
            let final_snapshot = matches!(source, Input::Final(conf) if conf >= 0.85);
            if c < 0.65 || (!final_snapshot && p.confidence < 0.85 && !repeated) {
                self.initiative.finished = false;
                self.initiative.draft_at = None;
                let until = self.hold.as_ref().map_or(now + 450, |h| h.until);
                self.hold = Some(Hold {
                    until,
                    user,
                    keep: p.keep,
                    source,
                });
                return Ok(Action::Hold);
            }
        }
        self.hold = None;
        self.initiative.finished = false;
        self.initiative.draft_at = None;
        if replace {
            self.initiative.proactive = false;
            // Only commit cancellation after the new inference passes freshness and debounce.
            self.output = None;
            self.history.pop();
            self.records.pop();
            self.pending.clear();
            self.state = State::Listening;
            self.partial = false;
            self.progress = Progress::default();
            if self
                .request
                .as_ref()
                .is_some_and(|r| r.action == Action::Interrupt)
            {
                self.interrupt_after = 0;
            }
            self.request = None;
        }
        let intent = (self.classify)(&user);
        if fresh && !matches!(source, Input::Partial(_)) {
            self.mood.observe((self.classify)(text), now);
        }
        self.last_intent = Some(intent);
        let cooldown = self.policy.as_ref().map(|p| p.cooldown);
        if speaking {
            let refuse = if explicit_stop(&user) {
                self.last_strategy = "明确停止优先".into();
                false
            } else if p.keep {
                self.last_strategy = "继续播放原流".into();
                true
            } else if self.initiative.proactive {
                self.last_strategy = "主动发言让出".into();
                false
            } else if self.refusals >= self.refusal_limit {
                self.last_strategy = format!("已连续拒让 {} 次，主动让出", self.refusals);
                false
            } else {
                self.sample(intent, true, now)
            };
            if refuse {
                if self.partial && !matches!(source, Input::Text) {
                    self.pending.pop();
                }
                self.partial = matches!(source, Input::Partial(_));
                self.pending.push(user);
                if !thinking {
                    self.state = State::Refusing;
                }
                if !p.keep && !self.partial {
                    self.refusals = self.refusals.saturating_add(1);
                    self.refuse_after = now.saturating_add(cooldown.unwrap_or(1000));
                }
                return Ok(Action::Refuse);
            }
            self.yield_to(user, source, false);
            return Ok(Action::Yield);
        }
        self.initiative.proactive = false;
        if fresh && explicit_stop(text) {
            self.draft.clear();
            self.partial = false;
            self.draft_prefix = None;
            self.last_strategy = "停止主动对话，继续倾听".into();
            return Ok(Action::Listen);
        }
        let action = if self.sample(intent, false, now) {
            self.interrupt_after = now.saturating_add(cooldown.unwrap_or(1500));
            Action::Interrupt
        } else if p.keep {
            self.partial = matches!(source, Input::Partial(_));
            if !explicit_stop(&user) && !keep_speaking(&user) {
                self.initiative.draft_at = Some(now);
            }
            self.draft_prefix = partial_prefix;
            self.draft = user;
            return Ok(Action::Listen);
        } else {
            Action::Respond
        };
        self.begin(user, action, false, None);
        self.output.as_mut().unwrap().prefix = partial_prefix;
        Ok(action)
    }
    fn begin(
        &mut self,
        user: String,
        action: Action,
        follow_up: bool,
        initiative: Option<Initiative>,
    ) {
        self.initiative = InitiativeClock {
            proactive: initiative.is_some(),
            after: self.initiative.after,
            feedback_after: self.initiative.feedback_after,
            ..Default::default()
        };
        let mut req = LlmRequest::new(
            &self.persona.prompt,
            action,
            &self.history,
            &user,
            follow_up,
        );
        if let Some(kind) = initiative {
            let control = match kind {
                Initiative::Clarify => "[STRATEGY=CLARIFY] 简短询问用户是否愿意继续。",
                Initiative::Continue => "[STRATEGY=CONTINUE] 根据上轮话题提出一个简短问题。",
                Initiative::Feedback => unreachable!(),
            };
            req.system = format!("{}\n{control}", self.persona.prompt);
        }
        let stream = self.llm.start(&req);
        self.refusals = 0;
        self.draft_prefix = None;
        self.request = Some(req);
        if !follow_up {
            self.draft.clear();
        }
        if self.history.len() == 128 {
            self.history.remove(0);
            self.records.remove(0);
        }
        self.records.push(TurnRecord {
            id: self.id + 1,
            progress: Progress::default(),
            status: ReplyStatus::Streaming,
            reason: "输出中",
        });
        self.partial = false;
        self.id += 1;
        self.progress = Progress::default();
        self.history.push(Exchange {
            user,
            heard: String::new(),
        });
        self.output = Some(Output {
            stream,
            prefix: None,
            text: VecDeque::new(),
            audio: VecDeque::new(),
            end: false,
        });
        self.state = if self.thinking_enabled {
            State::Thinking
        } else {
            State::Speaking
        };
    }
    fn yield_to(&mut self, user: String, source: Input, timeout: bool) {
        let record = self.records.last_mut().unwrap();
        record.status = if self.progress.played == 0 {
            ReplyStatus::Unplayed
        } else {
            ReplyStatus::Interrupted
        };
        record.reason = if timeout {
            "防抖超时"
        } else if explicit_stop(&user) {
            "明确停止"
        } else {
            "用户插话"
        };
        // History is commit-on-play: dropping the unplayed queues is the rollback.
        self.output = None;
        self.initiative.proactive = false;
        self.pending.clear();
        self.state = State::Listening;
        self.draft = user;
        self.partial = matches!(source, Input::Partial(_));
    }
    /// Poll after draining external input. The host supplies monotonic milliseconds.
    pub fn poll_initiative(&mut self, now: u64) -> Option<Initiative> {
        if self.hold.is_some() {
            return None;
        }
        let clock = &mut self.initiative;
        let wait = self
            .policy
            .as_ref()
            .map_or(1500, |p| p.cooldown)
            .clamp(750, 4000);
        if self.state == State::Thinking {
            let start = *clock.started.get_or_insert(now);
            if !clock.proactive
                && !clock.feedback
                && now >= clock.feedback_after
                && now.saturating_sub(start) >= 1500
            {
                clock.feedback = true;
                clock.feedback_after = now.saturating_add(10000);
                return Some(Initiative::Feedback);
            }
            return None;
        }
        if self.state != State::Listening || clock.proactive {
            return None;
        }
        let kind = if let Some(at) = clock.draft_at {
            if now.saturating_sub(at) < 1500 + wait || self.draft.is_empty() {
                return None;
            }
            Initiative::Clarify
        } else if clock.finished && self.draft.is_empty() {
            let at = *clock.finished_at.get_or_insert(now);
            if now.saturating_sub(at) < 5000 + wait * 2 {
                return None;
            }
            Initiative::Continue
        } else {
            return None;
        };
        if now < clock.after {
            return None;
        }
        clock.after = now.saturating_add(12000 + wait);
        let user = if kind == Initiative::Clarify {
            self.draft.clone()
        } else {
            String::new()
        };
        let prefix = self.draft_prefix.clone();
        self.begin(user, Action::Respond, false, Some(kind));
        self.output.as_mut().unwrap().prefix = prefix;
        self.last_strategy = kind.label().into();
        self.last_intent = None;
        Some(kind)
    }
    pub fn timeout(&mut self, now: u64) -> Option<Action> {
        if self.hold.as_ref()?.until > now {
            return None;
        }
        let h = self.hold.take()?;
        if self.output.is_some() {
            self.yield_to(h.user, h.source, true);
            Some(Action::Yield)
        } else {
            Some(Action::Listen)
        }
    }
    /// One virtual playback frame. Ignore callbacks from cancelled turns.
    pub fn tick(&mut self, id: u64) -> Option<char> {
        self.advance(id, 12, true)
    }
    /// Independent generation budget and playback clock for the realtime simulator.
    pub fn advance(&mut self, id: u64, mut budget: usize, play: bool) -> Option<char> {
        if id != self.id || self.is_frozen() {
            return None;
        }
        let out = self.output.as_mut()?;
        while budget > 0 && !out.end && out.text.len() < 12 {
            budget -= 1;
            match out.stream.poll() {
                Poll::Pending => break,
                Poll::Ready(Some(c)) => {
                    out.text.push_back(c);
                    self.progress.generated += 1
                }
                Poll::Ready(None) => out.end = true,
            }
        }
        while out.audio.len() < 5 {
            let Some(c) = out.text.pop_front() else { break };
            out.audio.push_back(c);
            self.progress.synthesized += 1;
        }
        let frame = if play { out.audio.pop_front() } else { None };
        if let Some(c) = frame {
            if self.state == State::Thinking {
                self.state = State::Speaking;
            }
            self.history.last_mut().unwrap().heard.push(c);
            self.progress.played += 1;
        }
        let record = self.records.last_mut().unwrap();
        record.progress = self.progress;
        if out.end && out.text.is_empty() && out.audio.is_empty() {
            record.status = ReplyStatus::Completed;
            record.reason = "自然完成";
            self.output = None;
            self.state = State::Listening;
            let auto = self.auto_reply && !self.request.as_ref().is_some_and(|r| r.follow_up);
            let review = self.policy.as_ref().is_some_and(|p| p.review);
            let mut questions = vec![];
            let count = self.pending.len();
            for (i, text) in self.pending.drain(..).enumerate() {
                if !review || keep_speaking(&text) || explicit_stop(&text) {
                    continue;
                }
                if auto
                    && !(self.partial && i + 1 == count)
                    && (self.classify)(&text) == Intent::Question
                    && text.chars().filter(|c| c.is_alphanumeric()).count() >= 2
                    && !matches!(text.as_str(), "请问" | "我有个问题")
                    && !text.ends_with(['，', ',', '…'])
                {
                    questions.push(text);
                } else {
                    if !self.draft.is_empty() {
                        self.draft.push(' ');
                    }
                    self.draft.push_str(&text);
                }
            }
            self.partial = false;
            if !questions.is_empty() {
                self.last_strategy = "缓存问题补答".into();
                self.last_intent = Some(Intent::Question);
                self.begin(questions.join(" "), Action::Respond, true, None);
            } else if let Some(h) = self.history.last() {
                self.initiative.finished = !h.heard.is_empty()
                    && !h.heard.ends_with(['？', '?'])
                    && !explicit_stop(&h.user)
                    && !keep_speaking(&h.user)
                    && !["再见", "拜拜", "不聊了", "不用了", "结束对话"]
                        .iter()
                        .any(|s| h.user.contains(s));
            }
        }
        frame
    }
}
