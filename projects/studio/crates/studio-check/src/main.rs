//! 无界面校验入口：只编译/链接 `model-core`，不依赖 gpui、wgpu 与 MediaPipe。
//!
//! 用法与 `studio --check` / `--check-binding` 对齐：
//!   studio-check --input <模型.glb> --check
//!   studio-check --input <模型.glb> --check-binding [--binding auto|original|smplx|adaptive]

use std::path::PathBuf;

use model_core::loader::{self, BindingMode};
use model_core::runtime;

const USAGE: &str = "\
用法: studio-check --input <模型.glb> --check [--body-node <n>]
      studio-check --input <模型.glb> --check-binding [--binding auto|original|smplx|adaptive] [--smplx-template <json>]

无界面运行 ARP 运行时检查；不打开窗口，不链接 GUI / GPU 依赖。
";

fn main() {
    if let Err(error) = run() {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}

fn run() -> anyhow::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();

    if let Some(i) = args.iter().position(|s| s == "--input") {
        let path = args
            .get(i + 1)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("--input 需要 GLB 路径"))?;
        runtime::select_model(std::path::Path::new(path))
            .map_err(|error| anyhow::anyhow!("导入失败: {error:#}"))?;
        args.drain(i..=i + 1);
    }
    if let Some(i) = args.iter().position(|s| s == "--body-node") {
        let Some(index) = args.get(i + 1).and_then(|s| s.parse::<usize>().ok()) else {
            anyhow::bail!("--body-node 需要节点编号");
        };
        let _ = runtime::BODY_NODE_INDEX.set(index);
        args.drain(i..=i + 1);
    }

    let mut binding = parse_binding(&mut args)?;
    if binding.is_none() {
        // 与 studio 一致：本地存在默认 SMPL-X 模板时作为 auto 模式的模板。
        binding = Some(BindingMode::Auto {
            template: runtime::resource("assets/smplx/neutral.smplx.json").ok(),
        });
    }
    loader::configure_binding(binding.unwrap())
        .map_err(|error| anyhow::anyhow!("绑定失败: {error:#}"))?;

    // --check-binding 优先于 --check，与 studio 的命令分发顺序一致。
    if args.iter().any(|s| s == "--check-binding") {
        args.retain(|s| s != "--check-binding");
        return run_check_binding(&args).map_err(|error| anyhow::anyhow!("绑定失败: {error:#}"));
    }
    if args.iter().any(|s| s == "--check") {
        args.retain(|s| s != "--check");
        ensure_no_extra_args(&args)?;
        return run_check();
    }

    anyhow::bail!("{USAGE}");
}

fn run_check() -> anyhow::Result<()> {
    let model_path = runtime::model_path()?;
    let outcome = model_core::arp::runtime::run_runtime_check(&model_path)
        .map_err(|error| anyhow::anyhow!("ARP runtime check failed: {error:#}"))?;
    println!("{}", outcome.report);
    model_core::arp::runtime::emit_runtime_check(&outcome, "arp-body-runtime-report.txt");
    if !outcome.pending_passed {
        eprintln!(
            "unconfirmed parts FAILED: confirm the category, or register the part \
             in face::parts::ACCEPTED_PENDING_PARTS if it is a known deferred gap"
        );
    }
    if !outcome.weights_passed {
        eprintln!("ARP runtime weight slot checks FAILED");
    }
    if !outcome.head_pose_passed {
        eprintln!("head.x follow checks FAILED");
    }
    if !outcome.passed {
        std::process::exit(1);
    }
    Ok(())
}

fn run_check_binding(args: &[String]) -> anyhow::Result<()> {
    ensure_no_extra_args(args)?;
    let path = runtime::model_path()?;
    let mut model = loader::load_glb(&path)?;
    if let Some(map) = &model.regions {
        println!(
            "Regions: {} · BodyPix votes {}/{}",
            if map.bodypix {
                "BodyPix + geometry"
            } else {
                "geometry"
            },
            map.supported,
            map.labels.len()
        );
    }
    let outcome = model_core::arp::runtime::run_runtime_check_loaded(&path, &mut model)?;
    println!("{}", outcome.report);
    if !outcome.weights_passed {
        eprintln!("[FAIL] ARP 运行时权重槽检查未通过");
    }
    if !outcome.head_pose_passed {
        eprintln!("[FAIL] head.x 头部件跟随检查未通过");
    }
    if !outcome.pending_passed {
        eprintln!("[FAIL] 待确认部件未通过");
    }
    anyhow::ensure!(
        outcome.passed,
        "ARP 运行时检查未通过，请查看报告中的 FAIL 项"
    );
    Ok(())
}

fn ensure_no_extra_args(args: &[String]) -> anyhow::Result<()> {
    if let Some(extra) = args.first() {
        anyhow::bail!("未知参数: {extra}\n{USAGE}");
    }
    Ok(())
}

fn option(args: &mut Vec<String>, key: &str) -> anyhow::Result<Option<String>> {
    let Some(i) = args.iter().position(|s| s == key) else {
        return Ok(None);
    };
    let value = args
        .get(i + 1)
        .filter(|s| !s.is_empty() && !s.starts_with("--"))
        .ok_or_else(|| anyhow::anyhow!("{key} 需要参数"))?
        .clone();
    args.drain(i..=i + 1);
    anyhow::ensure!(!args.iter().any(|s| s == key), "{key} 重复指定");
    Ok(Some(value))
}

/// 解析 `--binding` / `--smplx-template`，语义与 studio 的 binding_cli 一致。
fn parse_binding(args: &mut Vec<String>) -> anyhow::Result<Option<BindingMode>> {
    let mode = option(args, "--binding")?;
    let template = option(args, "--smplx-template")?.map(PathBuf::from);
    if mode.is_none() && template.is_none() {
        return Ok(None);
    }
    let default_template = runtime::resource("assets/smplx/neutral.smplx.json").ok();
    let binding = match mode.as_deref().unwrap_or("auto") {
        "auto" => BindingMode::Auto {
            template: template.or(default_template),
        },
        "smplx" => BindingMode::Smplx(
            template
                .or(default_template)
                .ok_or_else(|| anyhow::anyhow!("smplx 需要 --smplx-template 指定模板"))?,
        ),
        "adaptive" | "original" if template.is_some() => {
            anyhow::bail!("仅 auto 和 smplx 可使用 --smplx-template")
        }
        "adaptive" => BindingMode::Adaptive,
        "original" => BindingMode::Original,
        other => anyhow::bail!("未知绑定模式 {other}，可选 auto、original、smplx、adaptive"),
    };
    Ok(Some(binding))
}
