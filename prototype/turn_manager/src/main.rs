use anyhow::{Context, Result};
use std::{
    io::{self, BufRead, Write},
    sync::mpsc,
    time::{Duration, Instant},
};
use turn_manager::*;
fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut name = "default".to_owned();
    let mut model = Some(concat!(env!("CARGO_MANIFEST_DIR"), "/models/firered").to_owned());
    let mut voice_demo: Option<String> = None;
    let mut asr_wav: Option<String> = None;
    let mut asr_model = turn_manager::asr::AsrModel::default().directory().to_string_lossy().into_owned();
    use turn_manager::voice::config::AsrLanguageMode;
    let mut language = None;
    let mut asr_threads = 2i32;
    let mut mic_list = false;
    let mut mic_live = false;
    let mut mic_device: Option<String> = None;
    let mut llm_chat: Option<String> = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--persona" => name = args.next().context("missing persona")?,
            "--firered" => model = Some(args.next().context("missing directory")?),
            "--mock" => model = None,
            "--voice-demo" => voice_demo = Some(args.next().context("missing WAV path")?),
            "--asr-wav" => asr_wav = Some(args.next().context("missing WAV path")?),
            "--asr-model" => {
                let value = args.next().context("missing ASR model")?;
                asr_model = match turn_manager::asr::AsrModel::parse(&value) {
                    Ok(m) => m.directory().to_string_lossy().into_owned(),
                    Err(_) => value, // 兼容直接传目录路径
                };
            }
            "--asr-language" => {
                let value = args.next().context("缺少识别语言模式")?;
                language = Some(serde_json::from_value::<AsrLanguageMode>(value.into())?);
            }
            "--asr-threads" => asr_threads = args.next().context("缺少线程数")?.parse()?,
            "--mic-list" => mic_list = true,
            "--mic" => mic_live = true,
            "--mic-device" => mic_device = Some(args.next().context("missing device name")?),
            "--llm-chat" => llm_chat = Some(args.next().context("missing message")?),
            _ => anyhow::bail!("usage: turn_manager [--persona NAME] [--mock | --firered DIR | --voice-demo WAV | --asr-wav WAV | --mic [--mic-device NAME]] [--asr-model voxnexus|zipformer|DIR] [--asr-threads N] [--asr-language auto|chinese_first|chinese_only] [--mic-list] [--llm-chat TEXT]"),
        }
    }
    if let Some(text) = llm_chat {
        // 直接验证真实大模型：不加载话轮模型，只发一句话并流式打印回复。
        #[cfg(feature = "llm-siliconflow")]
        {
            let cfg = llm::LlmConfig::load(std::path::Path::new(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/configs/llm.json"
            )))?;
            let mut llm = llm::SiliconFlowLlm::new(cfg)?;
            println!("{}   输入：{text}", llm.name());
            let policy = Policy::load(&name)?;
            let request = LlmRequest {
                system: format!("{}\n[STRATEGY=RESPOND] 正常回应用户。", policy.prompt),
                action: Action::Respond,
                history: vec![],
                trigger: text,
                follow_up: false,
            };
            use std::task::Poll;
            let mut stream = turn_manager::Llm::start(&mut llm, &request);
            let start = Instant::now();
            loop {
                match turn_manager::ReplyStream::poll(&mut stream) {
                    Poll::Ready(Some(c)) => {
                        print!("{c}");
                        io::stdout().flush()?;
                    }
                    Poll::Ready(None) => break,
                    Poll::Pending => std::thread::sleep(Duration::from_millis(5)),
                }
            }
            println!("\n（首包耗时见上，总耗时 {:.1}s）", start.elapsed().as_secs_f32());
            if let Some(e) = turn_manager::Llm::last_error(&llm) {
                anyhow::bail!("调用失败：{e}");
            }
            return Ok(());
        }
        #[cfg(not(feature = "llm-siliconflow"))]
        anyhow::bail!("--llm-chat 需要 llm-siliconflow feature：cargo run --features llm-siliconflow -- --llm-chat 你好");
        #[allow(unreachable_code)]
        return Ok(());
    }
    if mic_list {
        #[cfg(feature = "mic")]
        {
            turn_manager::voice::mic::list_devices()?;
            return Ok(());
        }
        #[cfg(not(feature = "mic"))]
        anyhow::bail!("--mic-list 需要 mic feature：cargo run --features mic -- --mic-list");
        #[allow(unreachable_code)]
        return Ok(());
    }
    if language.is_some() && !mic_live && asr_wav.is_none() {
        anyhow::bail!("--asr-language 需要 --mic 或 --asr-wav");
    }
    #[cfg(feature = "asr-voxnexus")]
    let resolve_language = || -> Result<AsrLanguageMode> {
        let mode = language.map_or_else(AsrLanguageMode::configured, Ok)?;
        println!("识别模式 · {}", mode.label());
        Ok(mode)
    };
    if mic_live {
        #[cfg(all(feature = "mic", feature = "asr-voxnexus"))]
        {
            let dir = std::path::Path::new(&asr_model);
            turn_manager::voice::mic::run_mic_with_mode(mic_device.as_deref(), dir, asr_threads, resolve_language()?)?;
            return Ok(());
        }
        #[cfg(not(all(feature = "mic", feature = "asr-voxnexus")))]
        anyhow::bail!("--mic 需要 mic 与 asr-voxnexus feature：cargo run --features \"mic,asr-voxnexus\" -- --mic");
        #[allow(unreachable_code)]
        return Ok(());
    }
    if let Some(wav) = voice_demo {
        turn_manager::voice::demo::run_voice_demo(std::path::Path::new(&wav))?;
        return Ok(());
    }
    if let Some(wav) = asr_wav {
        #[cfg(feature = "asr-voxnexus")]
        {
            use turn_manager::asr::transcribe_wav_with_mode;
            let wav = std::path::Path::new(&wav);
            let dir = std::path::Path::new(&asr_model);
            println!("VoxNexus 真实识别：{} | 模型 {}", wav.display(), dir.display());
            let events = transcribe_wav_with_mode(wav, dir, asr_threads, resolve_language()?)?;
            let mut last_text = String::new();
            for (ms, ev) in events {
                match ev {
                    turn_manager::asr::AsrEvent::SpeechStart => println!("[{ms:>6}ms] 检测到语音"),
                    turn_manager::asr::AsrEvent::SpeechEnd => println!("[{ms:>6}ms] 输入结束"),
                    turn_manager::asr::AsrEvent::Partial(r) => {
                        if r.text != last_text {
                            println!("[{ms:>6}ms] 中间稿 \"{}\"", r.text);
                            last_text = r.text.clone();
                        }
                    }
                    turn_manager::asr::AsrEvent::Final(r) => {
                        println!("[{ms:>6}ms] 终稿   \"{}\"", r.text);
                        last_text.clear();
                    }
                    turn_manager::asr::AsrEvent::Error(e) => eprintln!("[{ms:>6}ms] 错误 {e}"),
                }
            }
        }
        #[cfg(not(feature = "asr-voxnexus"))]
        anyhow::bail!("--asr-wav 需要 asr-voxnexus feature：cargo run --features asr-voxnexus -- --asr-wav <WAV>");
        #[allow(unreachable_code)]
        return Ok(());
    }
    let policy = Policy::load(&name)?;
    let persona = policy.persona();
    let d: Box<dyn Decider> = if let Some(dir) = model {
        #[cfg(feature = "onnx")]
        {
            let root = std::path::Path::new(&dir);
            let dll = std::env::var_os("ORT_DYLIB_PATH")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| root.join("onnxruntime.dll"));
            let d = firered::FireRed::load(root, &dll)?;
            println!("FireRedChat 中文 Q8 / CPU + Rust 插话规则");
            Box::new(d)
        }
        #[cfg(not(feature = "onnx"))]
        anyhow::bail!("ONNX feature disabled: {dir}")
    } else {
        println!("Mock 决策（未加载模型）");
        Box::new(MockDecision)
    };
    let mut m = TurnManager::new(d, AsyncMock, persona).with_thinking();
    m.set_policy(policy);
    println!("人格 {name} | 模拟 LLM / 播放 | 输入文字，/p 0.9 片段，/f 0.9 终稿，/history，/quit");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for s in io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(s).is_err() {
                break;
            }
        }
    });
    let clock = Instant::now();
    let mut next = Instant::now();
    let mut eof = false;
    let mut scheduled = 0;
    loop {
        if m.turn_id() != scheduled {
            scheduled = m.turn_id();
            next = Instant::now() + Duration::from_millis(300);
        }
        let now = clock.elapsed().as_millis() as u64;
        if let Some(a) = m.timeout(now) {
            println!("\n超时 {a:?}")
        }
        if Instant::now() >= next {
            let frame = m.tick(m.turn_id());
            if let Some(c) = frame {
                print!("{c}");
                io::stdout().flush()?;
                if m.state() == State::Listening {
                    println!("\n[Listening]")
                }
            }
            next = Instant::now() + Duration::from_millis(90 + frame.map_or(0, pause_ms));
        }
        if eof {
            if m.state() == State::Listening {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        let line = match rx.recv_timeout(Duration::from_millis(15)) {
            Ok(s) => s,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(event) = m.poll_initiative(now) {
                    println!("\n[{}]", event.label());
                }
                continue;
            }
            Err(_) => {
                eof = true;
                continue;
            }
        };
        let s = line.trim();
        match s {
            "/quit" => break,
            "/resume" => {
                println!("\n{:?}", m.resume(now));
                continue;
            }
            "/history" => {
                println!(
                    "\n{:?} {:?} pending={:?}",
                    m.history(),
                    m.progress(),
                    m.pending()
                );
                continue;
            }
            "" => continue,
            _ => {}
        }
        let (source, text) = if s.starts_with("/p ") || s.starts_with("/f ") {
            let Some((c, t)) = s[3..].split_once(' ') else {
                continue;
            };
            let Ok(c) = c.parse() else { continue };
            (
                if s.starts_with("/p") {
                    Input::Partial(c)
                } else {
                    Input::Final(c)
                },
                t,
            )
        } else {
            (Input::Text, s)
        };
        match m.input(text, source, clock.elapsed().as_millis() as u64) {
            Ok(a) => println!("\n{a:?} -> {:?} #{}", m.state(), m.turn_id()),
            Err(e) => eprintln!("{e:#}"),
        }
    }
    Ok(())
}
