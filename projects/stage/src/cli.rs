//! 命令行解析：P0 的无头清屏验证，以及 P1 的资产检查与场景绘制。
//!
//! 解析过程不触碰文件系统。出现 `--inspect` 进入资产检查，出现场景专用开关
//! 进入场景绘制，两者都没有时保持 P0 的清屏验证。

mod scene_args;

use std::path::PathBuf;

pub use scene_args::{InspectArgs, SceneArgs, SceneOp, is_scene_flag};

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
  stage --help

通用参数：
  --headless        无窗口运行
  --size <宽>x<高>   离屏目标尺寸，两个方向都必须大于 0
  --output <路径>    读回后写出的 PNG 路径，父目录不存在时创建
  --report <路径>    写出 JSON 报告的路径
  --help            显示本用法

资产检查：
  --inspect <路径>   只解码资产并打印节点、网格、材质、贴图与未实现特性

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
    if args.iter().any(|arg| arg == "--inspect") {
        return scene_args::parse_inspect(&args).map(Command::Inspect);
    }
    if args.iter().any(|arg| is_scene_flag(arg)) {
        return scene_args::parse_scene(&args).map(Command::Scene);
    }
    parse_clear(&args).map(Command::Clear)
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
}
