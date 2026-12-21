# 实时数字人话轮决策（FireRedChat 中文 Q8 + Rust 插话规则）

**当前原型**：默认在倾听时用 FireRedChat 判断语义是否完整；播放时仅使用 Rust 插话规则。**XTurnix 已移除**（模型体积大、无必要依赖）；话轮决策器统一通过 `Decider` trait 接入，可替换。语音识别接入与模型可替换的规划见[需求设计文档](语音识别接入与话轮引擎升级需求设计.md)。

### v1.9 语音识别接入（2026-12-18）

已建立可替换的语音识别架构，全部默认构建，`cargo test` 全绿：

- `AsrEngine` trait（`src/asr/`）：`MockAsr` 脚本化实现 + `VoxNexusAsr`（可选 feature）。`AudioFrame` 统一 16 kHz f32 PCM。
- `VadEngine` trait（`src/vad/`）：`MockVad` 脚本化实现，Silero 待接入。
- `AudioSource` trait（`src/audio/`）：`WavSource`（16-bit PCM 解析 + 线性重采样），CPAL 麦克风待接入。
- `VoicePipeline`（`src/voice/pipeline.rs`）：两阶段插话。VAD 有效人声先临时冻结播放（不改 manager 状态、不让话），ASR 终稿到达再交话轮决策，实现"冻结与取消分离"。
- 无置信度兼容（`src/voice/bridge.rs`）：VoxNexus 不提供句级置信度，用终稿/中间稿状态推导门控值（终稿 0.9 越过门控、中间稿 0.5 继续防抖），不伪造模型分数；语义完整性仍由 FireRedChat 独立判断。
- 配置外置（`src/voice/config.rs`）：`voice.json` 描述 audio/vad/asr/eot 的 provider 与参数，源码不写死路径。
- CLI 演示：`cargo run -- --voice-demo <wav>` 打印 VAD/ASR/话轮事件时间线（Mock 识别，验证编排）。
- CLI 真实识别：`cargo run --features asr-voxnexus -- --asr-wav <16k单声道.wav>` 调用真实 VoxNexus 模型，打印中间稿/终稿时间线；`--asr-model DIR` 可指定模型目录，默认 `models/voxnexus-zh-int8`。

**模型已就位**：`models/voxnexus-zh-int8/` 已放入从 HF 下载的 int8 导出（`encoder.onnx` 29 MB / `decoder.onnx` 1.8 MB / `joiner.onnx` 1.5 MB / `tokens.txt`），四个文件 SHA256 校验通过。

**真实推理边界**：VoxNexus 是 gated 资源（需 HF 申请），`sherpa-onnx` 构建时下载约 130 MB 原生库（静态 win-x64）。两者都放在可选 feature `asr-voxnexus` 下，默认构建/测试完全不依赖。启用真实识别需 `cargo run --features asr-voxnexus`，首次构建会自动下载原生库。CPAL 麦克风与 Silero VAD 同理，接口已就绪、实现待接入。调试器语音面板为后续项。

> **历史文档说明**：第 0–12 节为早期 v1.1 的 XTurnix 伪代码方案，仅作话轮状态机设计参考，**已不适用于当前实现**，其中 `XTurnix` 一词可理解为抽象的「话轮决策器 D」。现行实现以 `src/manager.rs`、`src/lib.rs` 和上文各版本说明为准。

Windows x64 新机器运行 `python tools/setup_firered.py`（Python 3.11+、curl）一次即可获取并校验 `models/firered` 资源。正式运行无需 Python。指定 `--firered DIR` 可使用其他资源路径；缺少模型时报错，不回退。`cargo test --test firered -- --include-ignored --nocapture` 包含真实模型测试和 60 次 CPU 计时。


## v1.8 主动对话

在 `debugger` 下执行 `cargo run --locked -- --idle-demo`，或点击「沉默追问」。默认人格听到「我想问一下那个」并判定未说完后，等待约 3 秒再询问。`--think-demo` 可观察思考提示。CLI 和调试器均已接入，库调用方需在处理完排队输入后定期调用 `poll_initiative(now_ms)`。沉默按文本事件间隔估计，没有使用麦克风。

- 等待参数 W 复用当前人格的 cooldown，限制在 750 至 4000 ms。草稿静默 1500 + W ms 触发 CLARIFY。正常回复自然结束后，从首次轮询起等待 5000 + 2W ms，允许一次 CONTINUE。前轮以问号结尾、有待处理草稿、告别或明确停止时不延续。延续请求用历史提取话题，trigger 为空，接入真实服务时应跳过空用户消息。
- 主动发言冷却 12000 + W ms。追问和延续均通过模拟 LLM 和播放队列，用户实质性插话优先。没有新输入就不再次主动发言。思考超过 1500 ms 时显示一次临时文字提示，独立冷却 10 秒，不合成、不占用正式播放进度、不记入对话。
- `tests/initiative.rs` 用虚拟时间覆盖人格差异、冷却、打断和长时间静默。调试器的 `replay_silence` 使用本地 FireRed 模型复测。

## v1.7 思考与补充

在 `debugger` 目录执行 `cargo run --locked -- --think-demo`。演示将当前首字延迟调至 3000 ms，不自动保存。也可直接点击「思考补充」用当前速度重放。查看时间轴中的取消记录和「上下文」里的合并问题。首字播放太快时，第二句会按正常插话处理。

- CLI 和调试器使用 `TurnManager::new(d, AsyncMock, persona).with_thinking()`。库的旧构造方式仍直接进入 Speaking。`Thinking` 持续到第一个字符真正播出。普通补充按倾听路径重判，连续 ASR 快照替换当前片段，独立附和保留原流，停止指令让出。被替换的未播请求从会话记录移除，调试器时间轴保留取消事件。
- `Llm::start` 支持即时迭代器或独立异步通道。模拟后台线程使用容量为 4 的通道，取消、重置时关闭接收端，生产者在发送时退出。未来远程适配器仍须自行处理网络取消。CLI 默认首字前等待 300 ms，调试器沿用流速配置。播放在逗号等处额外停顿 100 ms，句末等处 220 ms。
- `refusal_limit` 默认 2，每次新回复重新计数。附和和中间稿不计数。人格冷却和明确停止仍优先。`set_seed` 可设置采样种子，四组场景使用 1700 至 1703。固定种子只复现相同采样顺序下的人格随机选择，真实推理耗时和系统调度仍会影响时序。

## v1.6 上下文与补答

在 `debugger` 下运行 `cargo run --locked -- --context --demo`，或点击「上下文」。上方是最近一次传给模拟 LLM 的系统提示、策略指令、历史和触发消息，下方是当前会话记录。拒让沿用原流，让出取消原流，两者都不新建请求。历史只记录已播回复，未播轮次仍保留用户输入。`records()` 与 `history()` 按索引对应，最多保留 128 轮，请求取此前最多 12 轮。重置或退出即清空，对话不落盘。

在「人格策略」选择理性，设提问拒让为 100%，在「上下文」开启自动补答。发送「请问明天的天气怎么样」，播放中发送「需要带伞吗？」。首轮自然完成后应出现 `[STRATEGY=FOLLOW_UP]`。自动补答默认关闭，不写入配置，需开启人格缓存复查。仅合并符合提问规则的文字或终稿，排除附和与停止。补答期间不再自动续答，剩余内容可重判。问题识别为关键词启发式，可能误判。

紧张度为 0 到 4。通过防抖的文字或终稿每次对抗加一级，普通交流减一级，停止不变，每隔 5 秒自然降一级。第二级起每级给对抗抢话、拒让的非零概率各增加 10 个百分点，最高 100%。仅修改运行时策略矩阵的采样结果，冷却仍生效。重判、补答和中间稿不累计。此策略用于调试，未经真人对话校准。

## v1.5 调试实验

在 `debugger` 下 `cargo run --locked`。人格策略页可复制到 A/B/C 后调参；保存时把 9 个槽、当前选择与模拟速度写入 `configs/studio.local.json`，不保存对话。启动自动加载，重新加载会放弃未保存的修改；`--policy` 直接选择反驳型。CLI 继续读取内置配置。首字延迟默认 300 ms，生成 30 字/秒、播放 10 字/秒；按字符模拟，不是实际 LLM token 或音频。事件页的连续插话、争论、识别抖动会重置会话后按时注入输入，停止重放只取消后续输入。概率策略仍会随机采样。时间轴仅在内存保留最近 80 条事件。

## v1.4 人格策略

在 `debugger` 下执行 `cargo run --locked -- --policy` 打开反驳型调参页。CLI 用 `--persona default|gentle|rational|lively|assertive|dominant`。`configs/personas.json` 内各矩阵按对抗、提问、纠正、其他排序，列为倾听时主动抢话和说话时拒绝让出的百分比，两个概率独立。未抢话时仍由模型判断是否正常接话；独立附和继续，明确停止优先。冷却分动作计时，修改时长从下次命中起生效。未保存的面板修改仅在本次运行生效。自然播完时可过滤附和并将其余缓存转入待续输入，不自动生成新回复；被打断时按原让出流程处理。意图仍由关键词识别，LLM 仍为模拟。

## Turn Studio 独立调试器

在 `prototype/turn_manager/debugger` 运行 `cargo run --locked`，追加 `-- --demo` 可自动发送累计片段、终稿和附和。使用 Rust 1.100.0 与 gpui-kit 1.0。依赖上级目录中已部署的 `models/firered`。左侧切换文字、中间片段、终稿和低置信输入，Enter 发送；点击「完整句」后在播放中点「附和」「打断」。右上角打开「人格策略」，反驳型下点「挑衅」；「重判草稿」用于让出后重新判断。右侧概率只属于本次模型推理，插话规则不伪造模型分数。三条进度以已生成字符数为分母，不代表预计总长度。后台线程拥有模型和话轮状态，排队及推理中的过期倾听片段会被更新的 ASR 快照替代。CLI 仍独立运行。

## Rust 原型运行（2026-12-18，优先于下文早期伪代码）

在 `prototype/turn_manager` 目录运行：

```sh
cargo test
cargo run -- --persona assertive
cargo run -- --mock
```

- `cargo run` 使用中文 Q8，保留最后 128 个 token，结束概率大于 0.5 视为完整。ASR 中间结果防抖，置信度至少 0.85 的终稿直接采用判断。播放中独立附和词继续，明确停止优先于人格。XTurnix 已移除，不再提供 `--onnx` 参数。
- `cargo run -- --mock` 明确使用 Mock：句尾逗号或省略号表示还没说完；播放中输入“嗯”继续、其他普通话让出。`assertive` 可在 `keep` 或 `start` 时主动反驳“你胡说，”等。配置在 `configs/personas.json`，编译时嵌入。意图函数可替换。
- `/p 0.9 我想，` 模拟累计 ASR 快照，`/f 0.95 我想问个问题` 为终稿。`/history` 看已播历史和缓存，`/resume` 对让出后保留的输入再判一次，`/quit` 退出。文字让出后不递归调用决策器，下一条文字会与保留输入合并。
- 库由调用方单线程持有，`input` 和 `timeout` 使用单调毫秒，`tick(turn_id)` 每次播放一个 Unicode 字符。LLM、合成和播放均为模拟；`REFUSE` 保持原流，不重新生成。真实模型同步推理期间 CLI 暂停推进模拟帧，非音频实时线程。
- FireRed 模式需自行准备可信的 ONNX Runtime 1.22 DLL（目录内 `onnxruntime.dll` 或 `ORT_DYLIB_PATH`）及其中文 Q8 模型资源。无自动模型下载或静默降级。XTurnix 相关权重与转换要求已随该决策器一并移除。

## 0. 一句话概述

系统有两个对话方：**A = 用户**，**B = 数字人**。  
**XTurnix 是 B 的话轮决策器 D**，只输出 `keep` / `start` / `stop` 三个动作，不生成任何回复文本，也不承担人格判断。  
**所有 B 的回复——包括正式回复、主动抢话反驳、拒绝让出后继续说完——都由大 LLM 生成**，人格（反驳型/温柔型/…）通过 LLM 的 system prompt 和策略注入来控制。  
A 输入语音或文字；B 输出大 LLM 流式文本 → TTS → 播放。  
B 说话时，A 一开口就算插话，XTurnix 给出 `stop` 或 `keep`；外层策略结合人格决定最终动作，LLM 再按动作控制 token 生成相应内容。  
拒绝让出期间，A 的话进入 `pending_cache`，不进入当前 LLM 上下文；B 说完后回 `A_TURN`，缓存后处理先 TODO。


## 1. 术语

| 术语 | 含义 |
|---|---|
| A | 用户 |
| B | 数字人 |
| D | 话轮决策器，本规格中为 **XTurnix**，只输出动作 token |
| 大 LLM | 生成 B 所有回复文本的模型，承载人格与内容 |
| 动作 token | XTurnix 输出：`<|keep|>`、`<|start|>`、`<|stop|>` |
| `state` | 输入给 XTurnix 的当前 AI 状态：`listening` 或 `speaking` |
| 片段 | A 的语音 ASR 中间结果，或一次性文字输入 |
| `pending_cache` | B 拒绝让出时缓存 A 插话内容的队列 |
| `played_cursor` | B 音频实际已被用户听到的位置 |
| `A_TURN` | A 说，B 听（XTurnix `state=listening`） |
| `B_TURN` | B 说，A 听（XTurnix `state=speaking`） |
| `B_REFUSE` | B 说，A 插话，外层决定 B 继续说完 |
| `B_YIELD` | 瞬时状态：B 被中断并让出话轮 |
| `B_THINK` | TODO：B 说完后的可选思考时间 |


## 2. 系统架构

```text
A 输入适配器
 ├─ 语音 → 流式 ASR → 文本片段
 └─ 文字 → 文本片段
          │
          ▼
     TurnManager
     维护状态、played_cursor、pending_cache
          │
          ├──► XTurnix（话轮决策器 D）
          │    输入：state + 对话历史 + 最新 user 片段
          │    输出：keep / start / stop + scores
          │
          ▼
     外层策略层（人格 × 动作仲裁）
     输入：XTurnix 动作 + 人格配置 + 意图信号
     输出：最终执行动作
          │
          ├─ LISTEN / HOLD：继续听
          ├─ RESPOND：A 说完，B 正式回复
          ├─ INTERRUPT_A：B 主动抢话
          ├─ YIELD：B 让出话轮
          ├─ REFUSE：B 拒绝让出，继续说完
          └─ HOLD：冻结/再判
          │
          ▼
       大 LLM（人格 prompt + 策略控制 token）
          │ 流式文本
          ▼
       TTS 小帧合成 → 播放缓冲 → played_cursor
```


## 3. 核心约束（与 v1.0 的关键差异）

1. **XTurnix 只做话轮动作分类，不生成回复文本。**
2. **XTurnix 不支持自定义人格，也不能修改 system prompt 来注入人格**；它的 system prompt 必须与预定义内容完全一致。人格策略必须放在外层。
3. **B 的所有回复必须走大 LLM**，包括主动抢话、正式回复、拒绝让出后的继续输出、未来道歉/解释。
4. **XTurnix 输出的 `stop` / `keep` / `start` 是“话轮倾向”，不是最终动作**。外层策略结合人格和意图，可以升级、降级或覆盖 XTurnix 的结果。
5. A 在 `B_TURN` 一开口，立即把 A 片段送给 XTurnix 判断；不等 ASR 完整。
6. B 说完后自动回到 `A_TURN`。
7. `REFUSE` 期间 A 的话进入 `pending_cache`，不进入当前 B 的 LLM 上下文。
8. `YIELD` 时 B 中断输出，会话上下文回滚到 `played_cursor`。
9. 文字输入一次性触发；语音输入流式触发，并做防抖。


## 4. XTurnix 决策器规格

### 4.1 模型与部署

| 项 | 内容 |
|---|---|
| 中文模型 | `xcczach/xturnix-zh-base`（基于 Qwen3 0.6B） |
| 多语言预训练 | `xcczach/xturnix-pt` |
| 输出动作 | `<|start|>`、`<|keep|>`、`<|stop|>` |
| 状态输入 | `listening` 或 `speaking` |
| 最大序列长度 | 2048 tokens |
| 许可 | Apache 2.0 |
| 部署方式 | Transformers pipeline（`trust_remote_code=True`）或 vLLM |

### 4.2 输入输出映射

XTurnix 的行为完全由**当前 AI 状态 + 对话历史 + 最新用户输入**决定：

| 当前 state | XTurnix 判断 | 输出 | 含义 |
|---|---|---|---|
| `listening` | 用户尚未说完 | `keep` | 继续听 |
| `listening` | 用户已完成当前话轮 | `start` | 开始回复 |
| `speaking` | 用户输入不要求 AI 让出 | `keep` | 继续说完 |
| `speaking` | 用户输入要求 AI 停止并转为倾听 | `stop` | 让出话轮 |

**XTurnix 的内部合法动作空间由 state 约束**：`listening` 下只允许 `start` / `keep`；`speaking` 下只允许 `stop` / `keep`。

### 4.3 输入格式

XTurnix 要求对话历史中**最后一条消息必须是 `user`**，并按完整 user/assistant 轮次截断；末尾标点会被清理。如果传入 system 消息，必须与 XTurnix 预定义的 system prompt 完全一致，否则推理管线会报错。

推荐调用形态：

```python
result = pipe(
    conversation_history,   # 最后一条为 user
    state="listening",      # 或 "speaking"
)
# result: {"action": "<|start|>", "scores": {...}}
```

### 4.4 防抖与冷却

- 语音 ASR 片段低置信度时，外层优先输出 `HOLD`，不立即把 XTurnix 的 `stop` 升级为 `YIELD` 或把 `start` 升级为 `INTERRUPT_A`。
- 连续两次同向动作或分数超过阈值才生效。
- `INTERRUPT_A` / `REFUSE` 后进入冷却窗口，冷却期内同类触发降级为 `HOLD` 或 `LISTEN`。


## 5. 人格策略层（外层，不在 XTurnix 内）

### 5.1 核心原则

XTurnix 回答的是**“话轮上该不该动”**，不回答“用什么性格动”。人格、是否反驳、用什么语气，**全部由外层策略 + 大 LLM 承担**。PersonaKit 的做法可以直接借鉴：把打断意图分类后，通过 JSON 配置把意图映射到概率化动作，再把选定的策略作为控制 token 注入 LLM 的 system prompt。

### 5.2 人格配置 JSON

```json
{
  "persona": "反驳型",
  "interrupt_intents": {
    "insult_against_b": "competitive",
    "question": "cooperative",
    "backchannel": "backchannel",
    "topic_change": "topic_change"
  },
  "strategy_matrix": {
    "competitive": {
      "yield": 0.10,
      "refuse": 0.60,
      "interrupt_a": 0.30
    },
    "cooperative": {
      "yield": 0.80,
      "refuse": 0.20
    },
    "backchannel": {
      "refuse": 1.0
    }
  },
  "llm_control_tokens": {
    "refuse": "[STRATEGY=REFUSE]: 继续说完你当前的话，不要被用户插话打断。",
    "yield": "[STRATEGY=YIELD]: 停止当前输出，把话轮交给用户。",
    "interrupt_a": "[STRATEGY=INTERRUPT_A]: 用户的话触发了你的人格反应，你可以直接反驳或抢话。"
  }
}
```

### 5.3 策略仲裁规则

当 XTurnix 输出动作后，外层按以下规则决定最终执行动作：

**`A_TURN`（state=listening）**

| XTurnix 输出 | 外层条件 | 最终动作 |
|---|---|---|
| `keep` | — | `LISTEN` |
| `start` | 人格策略无特殊覆盖 | `RESPOND`（大 LLM 正式回复） |
| `start` | 用户片段被识别为 `insult_against_b`，人格=反驳型 | `INTERRUPT_A`（大 LLM 抢话反驳） |
| 低置信度/防抖窗口 | — | `HOLD` |

**`B_TURN`（state=speaking）**

| XTurnix 输出 | 外层条件 | 最终动作 |
|---|---|---|
| `keep` | — | `REFUSE`（B 继续说完，A 插话进缓存） |
| `stop` | 人格策略默认 | `YIELD`（中断 B，让出话轮） |
| `stop` | 人格=反驳型且插话意图=competitive，策略采样为 refuse | `REFUSE`（覆盖 XTurnix 的 `stop`，B 继续说完） |
| 低置信度 | — | `HOLD`（冻结 TTS 推流，再判） |

**关键点**：XTurnix 的 `stop` 是**话轮倾向**，外层可以用人格策略把它**降级为 `REFUSE`**；XTurnix 的 `start` 也可以被外层**升级为 `INTERRUPT_A`**。人格不改变 XTurnix 的权重，只改变外层如何解释和覆盖它的输出。

### 5.4 大 LLM 的提示注入

最终动作确定后，把对应的 `llm_control_tokens` 注入 LLM 的 system prompt，让 LLM 在生成时知道当前应该“继续说完”“让出”还是“主动抢话”。人格 prompt 同时携带，例如：

```text
你是反驳型数字人。当用户针对你进行侮辱或挑衅时，你可以直接反驳，不必等用户说完。
当前策略：[STRATEGY=INTERRUPT_A] 用户触发了你的人格反应，请生成一句简短的反驳。
```

**LLM 输出仍然受话轮动作约束**：`REFUSE` 时 LLM 应该继续当前回复，而不是生成新的独立回复；`INTERRUPT_A` 时 LLM 可以生成抢话短句。


## 6. 状态机

### 6.1 状态定义

| 状态 | XTurnix state | 含义 |
|---|---|---|
| `A_TURN` | `listening` | A 说，B 听 |
| `B_TURN` | `speaking` | B 说，A 听 |
| `B_REFUSE` | `speaking` | B 说，A 插话，外层决定 B 继续说完 |
| `B_YIELD` | 瞬时 | B 中断输出并让出话轮 |
| `B_THINK` | — | TODO |

### 6.2 状态转移表

| 当前状态 | 事件 | XTurnix 输出 | 外层最终动作 | 新状态 | 执行 |
|---|---|---|---|---|---|
| `A_TURN` | A 片段 | `keep` | `LISTEN` | `A_TURN` | 继续听 |
| `A_TURN` | A 片段 | `start` | `RESPOND` | `B_TURN` | 大 LLM 正式回复 → TTS |
| `A_TURN` | A 片段 + 人格触发 | `start` | `INTERRUPT_A` | `B_TURN` | 大 LLM 抢话回复 → TTS |
| `B_TURN` | A 一开口 | `keep` | `REFUSE` | `B_REFUSE` | B 继续说完；A 插话进缓存 |
| `B_TURN` | A 一开口 | `stop` | `YIELD` | `A_TURN` | 中断 B，回滚到 `played_cursor` |
| `B_TURN` | A 一开口 + 人格覆盖 | `stop` | `REFUSE` | `B_REFUSE` | 覆盖 XTurnix，B 继续说完 |
| `B_TURN` | B 输出完成 | — | — | `A_TURN` | 自动交话轮 |
| `B_REFUSE` | B 输出完成 | — | — | `A_TURN` | 缓存后处理 TODO |
| `B_REFUSE` | A 继续插话 | `stop` | `YIELD`（或再次 `REFUSE`） | `A_TURN` / `B_REFUSE` | 依外层策略 |


## 7. 流程 1：A → B

```text
A_TURN（XTurnix state=listening）

A 输入
 ├─ 文字 → 一次性片段
 └─ 语音 → 流式 ASR → 每 2~3 词/200~300ms 片段
          │
          ▼
     XTurnix
     输入：state=listening + 对话历史 + 最新 user 片段
          │
     ┌────┴────┐
     ▼         ▼
   keep      start
     │         │
     ▼         ▼
   外层策略仲裁
     │
     ├─ LISTEN：继续听
     ├─ HOLD：低置信度/防抖，再等
     ├─ RESPOND：大 LLM 正式回复 → B_TURN
     └─ INTERRUPT_A：人格触发，大 LLM 抢话 → B_TURN
```

**规则：**
- XTurnix 的 `start` 不必然等于正式回复；人格=反驳型且意图=insult 时，外层可升级为 `INTERRUPT_A`。
- `INTERRUPT_A` 仍然由大 LLM 生成回复，XTurnix 不写话。


## 8. 流程 2：B → A

```text
B_TURN（XTurnix state=speaking）

大 LLM 流式文本 → TTS 小帧 → 播放 → played_cursor

A 一开口（语音/文字）就算插话
          │
          ▼
     XTurnix
     输入：state=speaking + 对话历史 + 最新 user 片段
          │
     ┌────┴────┐
     ▼         ▼
   keep      stop
     │         │
     ▼         ▼
   外层策略仲裁
     │
     ├─ REFUSE：B 继续说完；A 插话进 pending_cache
     ├─ YIELD：中断 B，回滚 played_cursor，回 A_TURN
     └─ HOLD：低置信度，冻结 TTS 推流，再判
```

**规则：**
- XTurnix 的 `stop` 在默认人格下映射为 `YIELD`；反驳型人格可以用策略矩阵把它覆盖为 `REFUSE`。
- `REFUSE` 期间 A 的话只进缓存，不进入当前 LLM 上下文。
- `YIELD` 时中断链路：取消 LLM 流 → 取消 TTS 合成 → 停 TTS 推流 → 清播放缓冲 → 回滚到 `played_cursor`。


## 9. 接口伪代码

```python
class TurnManager:
    state = "A_TURN"
    pending_cache = []
    played_cursor = 0

    def on_a_fragment(self, fragment, input_type, confidence):
        # 1. 调用 XTurnix 做话轮动作分类
        x_action, x_scores = XTurnixClient.predict(
            history=ContextStore.get_visible_history(),
            latest_user=fragment,
            ai_state="listening" if self.state == "A_TURN" else "speaking",
        )

        # 2. 外层人格 × 动作仲裁
        final_action = PersonaArbiter.resolve(
            x_action=x_action,
            x_scores=x_scores,
            state=self.state,
            a_fragment=fragment,
            persona=PersonaPolicy.current,
            confidence=confidence,
        )

        if self.state == "A_TURN":
            if final_action == "LISTEN":
                return
            if final_action == "HOLD":
                return schedule_recheck()
            if final_action == "RESPOND":
                self.start_b_reply(fragment, strategy="RESPOND")
            if final_action == "INTERRUPT_A":
                self.start_b_reply(fragment, strategy="INTERRUPT_A")

        elif self.state in ("B_TURN", "B_REFUSE"):
            if final_action == "YIELD":
                self.yield_to_a(fragment)
            elif final_action == "REFUSE":
                self.state = "B_REFUSE"
                self.pending_cache.append(fragment)
                # 不进入当前 LLM 上下文
            elif final_action == "HOLD":
                TTSService.freeze()
                schedule_recheck(default="YIELD")

    def start_b_reply(self, trigger, strategy):
        self.state = "B_TURN"
        control_token = PersonaPolicy.current.llm_control_tokens[strategy]
        reply_stream = LLMService.generate(
            persona_prompt=PersonaPolicy.current.system_prompt,
            control_token=control_token,
            context=ContextStore.get_visible_context(),
            user_trigger=trigger,
        )
        TTSService.stream_interruptible(reply_stream, cursor=self.played_cursor)

    def yield_to_a(self, a_fragment):
        LLMService.cancel()
        TTSService.cancel_synthesis()
        TTSService.stop_push()
        PlaybackBuffer.clear()
        ContextStore.rollback_to(self.played_cursor)
        self.pending_cache.clear()
        self.state = "A_TURN"
        self.on_a_fragment(a_fragment, "asr_partial", confidence=1.0)

    def on_b_output_done(self):
        if self.state in ("B_TURN", "B_REFUSE"):
            self.state = "A_TURN"
            if self.pending_cache:
                PendingCachePostProcessor.process_todo(self.pending_cache)
                self.pending_cache.clear()
```


## 10. 边界与 TODO

### 当前必须实现

- XTurnix 作为决策器，输出 `keep` / `start` / `stop`，state 由 TurnManager 传入。
- 外层人格策略仲裁：XTurnix 动作 → 最终动作（`LISTEN / HOLD / RESPOND / INTERRUPT_A / YIELD / REFUSE`）。
- 大 LLM 承载人格与全部回复生成；XTurnix 不生成任何回复文本。
- XTurnix 的 system prompt 不可修改；人格 prompt 只进大 LLM，不进 XTurnix。
- `REFUSE` 时 A 插话进 `pending_cache`，不进入当前 LLM 上下文。
- `YIELD` 时中断 LLM/TTS/播放缓冲，回滚到 `played_cursor`。
- B 说完自动回 `A_TURN`。

### 先 TODO，不实现

1. `pending_cache` 后处理：道歉“对不起我激动了没听见”、对缓存内容回应、或忽略。
2. `B_THINK`：B 说完后增加思考时间。
3. 声学快速路径：A 开口先发 `SUSPECTED_BARGE_IN` 冻结 TTS，再等 XTurnix 确认。
4. 重叠时长上限 / 连续 `REFUSE` 上限。
5. AI 即将说完时 `YIELD` 降级为让 B 说完。
6. XTurnix 概率分数的校准与阈值调参。
7. 多模态辅助判断。


## 11. 验收测试用例

| 编号 | 场景 | 期望 |
|---|---|---|
| T1 | A 说“你是世界上最傻的人”，人格=反驳型，XTurnix 输出 `start` | 外层升级为 `INTERRUPT_A`，大 LLM 生成抢话回复 |
| T2 | B 正在说，A 不插话 | B 说完自动回 `A_TURN` |
| T3 | B 正在说，A 插话，XTurnix 输出 `keep` | 外层 `REFUSE`，B 继续说完，A 进缓存 |
| T4 | B 正在说，A 插话，XTurnix 输出 `stop`，人格默认 | 外层 `YIELD`，中断 B，回滚 `played_cursor`，回 `A_TURN` |
| T5 | B 正在说，A 插话，XTurnix 输出 `stop`，人格=反驳型，策略采样 refuse | 外层覆盖为 `REFUSE`，B 继续说完 |
| T6 | A 文字输入 | 一次性触发 XTurnix |
| T7 | ASR 低置信度抖动 | 外层输出 `HOLD`，不立即升级动作 |
| T8 | XTurnix 输出任何动作 | 不得生成 `reply_text`；B 回复只来自大 LLM |
| T9 | 尝试给 XTurnix 传入自定义 system prompt | 必须报错或被拒绝；人格 prompt 只进大 LLM |


## 12. 交付结论

开发实现时请牢记：

> **XTurnix 只管“话轮上该不该动”：`keep` / `start` / `stop`。**  
> **外层策略管“动的时候用什么人格动”：把 XTurnix 的动作升级、降级或覆盖为 `LISTEN / RESPOND / INTERRUPT_A / YIELD / REFUSE`。**  
> **大 LLM 管“动的时候说什么”：所有回复文本，包括反驳、抢话、继续说完，都由大 LLM 生成，人格通过 system prompt + 策略控制 token 注入。**  
> **XTurnix 的 system prompt 不能改；人格不能塞进 XTurnix，只能放在外层和 LLM 侧。**
