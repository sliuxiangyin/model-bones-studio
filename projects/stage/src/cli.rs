//! 命令行解析：P0 的无头清屏验证，以及 P1 的资产检查与场景绘制。
//!
//! 解析过程不触碰文件系统。出现 `--inspect` 进入资产检查，出现场景专用开关
//! 进入场景绘制，两者都没有时保持 P0 的清屏验证。

mod perf_args;
mod scene_args;

use std::path::PathBuf;

use crate::editor::Mode;

pub use perf_args::{BenchArgs, BenchMode, SwitchLoopArgs};
pub use scene_args::{InspectArgs, SceneArgs, SceneOp, is_scene_flag};

/// 一次编辑会话脚本执行所需的全部参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionArgs {
    pub script: PathBuf,
    pub report: Option<PathBuf>,
    pub size: (u32, u32),
    pub mode: Mode,
}

/// 一次无头清屏验证所需的全部参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearArgs {
    pub width: u32,
    pub height: u32,
    pub output: PathBuf,
}

/// 解析结果。
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Help,
    Clear(ClearArgs),
    Inspect(InspectArgs),
    Scene(SceneArgs),
    Session(SessionArgs),
    Bench(BenchArgs),
    SwitchLoop(SwitchLoopArgs),
}

/// 参数错误：消息面向使用者，调用方负责打印用法并返回非零退出码。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliError(pub String);

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CliError {}

/// 用法文本，--help 与参数错误时都会打印。
pub const USAGE: &str = "\
用法：
  stage --headless --size <宽>x<高> --output <PNG 路径>
  stage --headless --inspect <资产路径> [--report <JSON 路径>]
  stage --headless --size <宽>x<高> --output <PNG 路径> [场景参数]
  stage --headless --session <脚本路径> [--report <JSON 路径>] [--size <宽>x<高>] [--mode edit|run]
  stage --headless --bench <场景路径> --report <JSON 路径> --raw <JSONL 路径> [--png <PNG 路径>] [性能参数]
  stage --headless --switch-loop <场景A路径> --scene-b <场景B路径> --report <JSON 路径> [切换参数]
  stage --help

通用参数：
  --headless        无窗口运行
  --size <宽>x<高>   离屏目标尺寸，两个方向都必须大于 0
  --output <路径>    读回后写出的 PNG 路径，父目录不存在时创建
  --report <路径>    写出 JSON 报告的路径
  --help            显示本用法

资产检查：
  --inspect <路径>   只解码资产并打印节点、网格、材质、贴图与未实现特性

编辑会话脚本（P2）：
  --session <路径>   按行执行编辑脚本，逐行打印结果；行首加 ! 表示该命令必须被拒绝
  --mode edit|run    脚本执行前的会话模式，默认 edit
  --size <宽>x<高>   拾取步骤使用的视口像素尺寸，默认 1280x720

场景参数（按出现顺序应用，可重复）：
  --asset <ID>=<路径>                     登记资产
  --reload <ID>=<路径>                    强制重新解码并覆盖同 ID 资产，失败保留原资产
  --instance <实例ID>=<资产ID>            新增实例
  --parent <实例ID>=<父实例ID|none>       设置或清除父实例
  --set <实例ID>=tx,ty,tz,yaw,sx,sy,sz    设置完整变换，yaw 为绕 +Y 的角度
  --remove <实例ID>                       移除实例
  --reverse-order                         反转实例绘制顺序
  --fov <度>                              垂直视场角，默认 45
  --camera <x>,<y>,<z> 与 --target <x>,<y>,<z>  固定相机，必须成对出现
  --view-dir <x>,<y>,<z>                  取景视线方向，缺省用默认斜上方
  --compare <PNG 路径>                    与已有 PNG 逐像素比较，用于前后图核对
  --light <JSON 对象>                     追加一盏灯，可重复；字段见 scene/lighting.rs
  --env <JSON 对象>                       环境对象：hdri、background、lighting、exposure、tonemap、daylight
  --msaa <1|4>                            光照路径的多重采样数，默认 1
  --time <ISO|HH:MM>                      开发固定时刻（仅 daylight 启用时生效，不写入场景；缺省取宿主时间）

性能基线（P8）：
  --bench <路径>                打开场景并逐帧同步绘制与读回；预热后按采样时长收集原始帧耗时
  --raw <路径>                  逐帧原始耗时 JSONL（只写采样阶段）
  --png <路径>                  保存采样阶段最后一帧 PNG
  --mode fixed|move             固定机位（默认）或在两个已保存机位间往返运镜
  --warmup-seconds <秒>         预热秒数，默认 10；预热帧不计入统计
  --sample-seconds <秒>         采样秒数，默认 60
  --snapshot-interval-ms <毫秒> 内存与显存趋势采样间隔，默认 1000
  --msaa <1|4>                  光照路径多重采样数，默认 1
  --time <ISO|HH:MM>            固定时刻（仅 daylight 启用时生效；缺省取启动时宿主时间）
  --move-cycle-seconds <秒>     运镜往返周期，默认 12
  --move-from <机位ID>          运镜起点机位（默认默认机位）
  --move-to <机位ID>            运镜终点机位（默认首个其他机位）

场景切换探测（P8）：
  --switch-loop <路径>          起始场景 A 的 JSON
  --scene-b <路径>              第二场景 B 的 JSON
  --rounds <次数>               A→B→A 往返轮数，默认 5
  --shots-dir <目录>            每步保存 PNG 的目录（可选）
  --corrupt <路径>              损坏场景文件，可重复；失败后核对当前场景与机位保持不变

退出码：
  0  成功，且写出的 PNG 通过独立解码校验
  1  运行期失败（设备、渲染、读写或校验）
  2  参数无效";

/// 解析命令行参数，不含程序名。
pub fn parse_args<I, S>(args: I) -> Result<Command, CliError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<String> = args
        .into_iter()
        .map(|item| item.as_ref().to_string())
        .collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Ok(Command::Help);
    }
    if args.iter().any(|arg| arg == "--bench") {
        return perf_args::parse_bench(&args).map(Command::Bench);
    }
    if args.iter().any(|arg| arg == "--switch-loop") {
        return perf_args::parse_switch_loop(&args).map(Command::SwitchLoop);
    }
    if args.iter().any(|arg| arg == "--session") {
        return parse_session(&args).map(Command::Session);
    }
    if args.iter().any(|arg| arg == "--inspect") {
        return scene_args::parse_inspect(&args).map(Command::Inspect);
    }
    if args.iter().any(|arg| is_scene_flag(arg)) {
        return scene_args::parse_scene(&args).map(Command::Scene);
    }
    parse_clear(&args).map(Command::Clear)
}

/// 解析编辑会话脚本参数：脚本路径必填，其余可选。
fn parse_session(args: &[String]) -> Result<SessionArgs, CliError> {
    let mut headless = false;
    let mut script: Option<PathBuf> = None;
    let mut report: Option<PathBuf> = None;
    let mut size: Option<(u32, u32)> = None;
    let mut mode = Mode::Edit;
    let mut args = args.iter().map(String::as_str);

    while let Some(arg) = args.next() {
        match arg {
            "--headless" => headless = true,
            "--session" => {
                if script.is_some() {
                    return Err(CliError("--session 重复".into()));
                }
                let value = args
                    .next()
                    .ok_or_else(|| CliError("--session 缺少取值".into()))?;
                if value.trim().is_empty() {
                    return Err(CliError("--session 不能为空".into()));
                }
                script = Some(PathBuf::from(value));
            }
            "--report" => {
                if report.is_some() {
                    return Err(CliError("--report 重复".into()));
                }
                let value = args
                    .next()
                    .ok_or_else(|| CliError("--report 缺少取值".into()))?;
                report = Some(parse_output(value)?);
            }
            "--size" => {
                if size.is_some() {
                    return Err(CliError("--size 重复".into()));
                }
                let value = args
                    .next()
                    .ok_or_else(|| CliError("--size 缺少取值".into()))?;
                size = Some(parse_size(value)?);
            }
            "--mode" => {
                let value = args
                    .next()
                    .ok_or_else(|| CliError("--mode 缺少取值".into()))?;
                mode = match value {
                    "edit" => Mode::Edit,
                    "run" => Mode::Run,
                    other => {
                        return Err(CliError(format!("--mode 只接受 edit 或 run，收到 {other}")));
                    }
                };
            }
            other => return Err(CliError(format!("未知参数 {other}"))),
        }
    }

    if !headless {
        return Err(CliError("缺少 --headless：编辑会话脚本只有无头模式".into()));
    }
    Ok(SessionArgs {
        script: script.ok_or_else(|| CliError("缺少 --session".into()))?,
        report,
        size: size.unwrap_or((1280, 720)),
        mode,
    })
}

/// 解析 P0 清屏验证参数。
fn parse_clear(args: &[String]) -> Result<ClearArgs, CliError> {
    let mut headless = false;
    let mut size: Option<(u32, u32)> = None;
    let mut output: Option<PathBuf> = None;
    let mut args = args.iter().map(String::as_str);

    while let Some(arg) = args.next() {
        match arg {
            "--headless" => {
                if headless {
                    return Err(CliError("--headless 重复".into()));
                }
                headless = true;
            }
            "--size" => {
                if size.is_some() {
                    return Err(CliError("--size 重复".into()));
                }
                let value = args
                    .next()
                    .ok_or_else(|| CliError("--size 缺少取值".into()))?;
                size = Some(parse_size(value)?);
            }
            "--output" => {
                if output.is_some() {
                    return Err(CliError("--output 重复".into()));
                }
                let value = args
                    .next()
                    .ok_or_else(|| CliError("--output 缺少取值".into()))?;
                output = Some(parse_output(value)?);
            }
            other => return Err(CliError(format!("未知参数 {other}"))),
        }
    }

    if !headless {
        return Err(CliError("缺少 --headless：清屏验证只有无头模式".into()));
    }
    let (width, height) = size.ok_or_else(|| CliError("缺少 --size".into()))?;
    let output = output.ok_or_else(|| CliError("缺少 --output".into()))?;
    Ok(ClearArgs {
        width,
        height,
        output,
    })
}

/// 解析 `<宽>x<高>`，两个方向都必须大于 0。
pub(super) fn parse_size(value: &str) -> Result<(u32, u32), CliError> {
    let (width, height) = value
        .split_once(['x', 'X'])
        .ok_or_else(|| CliError(format!("--size 需要 <宽>x<高> 形式，收到 {value}")))?;
    let parse = |part: &str, name: &str| {
        part.parse::<u32>()
            .ok()
            .filter(|v| *v > 0)
            .ok_or_else(|| CliError(format!("--size 的{name}必须是大于 0 的整数，收到 {value}")))
    };
    Ok((parse(width, "宽")?, parse(height, "高")?))
}

/// 解析输出路径：只做纯文本检查，文件系统校验在落盘前由入口层完成。
pub(super) fn parse_output(value: &str) -> Result<PathBuf, CliError> {
    if value.trim().is_empty() {
        return Err(CliError("--output 不能为空".into()));
    }
    if value.ends_with('/') || value.ends_with('\\') {
        return Err(CliError(format!("--output 需要包含文件名，收到 {value}")));
    }
    let path = PathBuf::from(value);
    if path.file_name().is_none() {
        return Err(CliError(format!("--output 需要包含文件名，收到 {value}")));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clear(args: &[&str]) -> ClearArgs {
        match parse_args(args) {
            Ok(Command::Clear(clear)) => clear,
            other => panic!("期望 Clear，实际 {other:?}"),
        }
    }

    fn error(args: &[&str]) -> String {
        match parse_args(args) {
            Err(CliError(message)) => message,
            other => panic!("期望参数错误，实际 {other:?}"),
        }
    }

    #[test]
    fn parses_the_acceptance_command() {
        let parsed = clear(&[
            "--headless",
            "--size",
            "321x181",
            "--output",
            "out/clear.png",
        ]);
        assert_eq!(parsed.width, 321);
        assert_eq!(parsed.height, 181);
        assert_eq!(parsed.output, PathBuf::from("out/clear.png"));
    }

    #[test]
    fn accepts_upper_case_size_separator() {
        assert_eq!(
            clear(&["--headless", "--size", "8X4", "--output", "a.png"]).width,
            8
        );
    }

    #[test]
    fn help_wins_over_other_arguments() {
        assert_eq!(
            parse_args(["--size", "1x1", "--help"]).unwrap(),
            Command::Help
        );
    }

    #[test]
    fn rejects_missing_and_unknown_arguments() {
        assert!(error(&["--size", "1x1", "--output", "a.png"]).contains("--headless"));
        assert!(error(&["--headless", "--output", "a.png"]).contains("--size"));
        assert!(error(&["--headless", "--size", "1x1"]).contains("--output"));
        assert!(error(&["--headless", "--size"]).contains("缺少取值"));
        assert!(error(&["--headless", "--size", "1x1", "--output"]).contains("缺少取值"));
        assert!(error(&["--headless", "--verbose"]).contains("未知参数"));
        assert!(
            error(&[
                "--headless",
                "--headless",
                "--size",
                "1x1",
                "--output",
                "a.png"
            ])
            .contains("重复")
        );
    }

    #[test]
    fn rejects_zero_and_malformed_sizes() {
        for bad in [
            "0x1", "1x0", "0x0", "321", "321x", "x181", "-1x2", "1.5x2", "",
        ] {
            let message = error(&["--headless", "--size", bad, "--output", "a.png"]);
            assert!(
                message.contains("--size"),
                "{bad} 应报 --size 错误，实际 {message}"
            );
        }
    }

    #[test]
    fn rejects_output_without_file_name() {
        assert!(error(&["--headless", "--size", "1x1", "--output", "   "]).contains("不能为空"));
        assert!(error(&["--headless", "--size", "1x1", "--output", "out/"]).contains("文件名"));
        assert!(error(&["--headless", "--size", "1x1", "--output", "out/.."]).contains("文件名"));
    }

    #[test]
    fn scene_flags_switch_to_scene_mode() {
        let args = [
            "--headless",
            "--size",
            "8x4",
            "--output",
            "a.png",
            "--asset",
            "chair=chair.glb",
            "--instance",
            "a=chair",
        ];
        match parse_args(args) {
            Ok(Command::Scene(scene)) => {
                assert_eq!(scene.width, 8);
                assert_eq!(scene.ops.len(), 2);
            }
            other => panic!("期望 Scene，实际 {other:?}"),
        }
    }

    #[test]
    fn inspect_switches_to_inspect_mode() {
        match parse_args(["--headless", "--inspect", "a.glb"]) {
            Ok(Command::Inspect(inspect)) => assert_eq!(inspect.path, PathBuf::from("a.glb")),
            other => panic!("期望 Inspect，实际 {other:?}"),
        }
    }

    #[test]
    fn plain_clear_command_stays_in_clear_mode() {
        assert!(matches!(
            parse_args(["--headless", "--size", "1x1", "--output", "a.png"]),
            Ok(Command::Clear(_))
        ));
    }

    #[test]
    fn bench_and_switch_loop_switch_to_their_modes() {
        match parse_args([
            "--headless",
            "--bench",
            "scene.json",
            "--report",
            "r.json",
            "--raw",
            "f.jsonl",
        ]) {
            Ok(Command::Bench(bench)) => {
                assert_eq!(bench.scene, PathBuf::from("scene.json"));
                assert_eq!(bench.mode, BenchMode::Fixed);
            }
            other => panic!("期望 Bench，实际 {other:?}"),
        }
        match parse_args([
            "--headless",
            "--switch-loop",
            "a.json",
            "--scene-b",
            "b.json",
            "--report",
            "r.json",
        ]) {
            Ok(Command::SwitchLoop(switch)) => {
                assert_eq!(switch.scene_a, PathBuf::from("a.json"));
                assert_eq!(switch.scene_b, PathBuf::from("b.json"));
                assert_eq!(switch.rounds, 5);
            }
            other => panic!("期望 SwitchLoop，实际 {other:?}"),
        }
    }
}
