//! 场景绘制与资产检查的参数解析。
//!
//! 解析只做纯文本与数值检查，不触碰文件系统；场景操作按命令行出现顺序保存，
//! 由入口层依次应用，因此「先移动再移除」这类顺序可以直接写出来。

use std::path::PathBuf;

use crate::environment::LocalTimeSample;

use super::{CliError, parse_output, parse_size};

/// 场景装配操作，按出现顺序应用。
#[derive(Debug, Clone, PartialEq)]
pub enum SceneOp {
    /// 登记资产：`ID=路径`。
    RegisterAsset { id: String, path: PathBuf },
    /// 强制重新解码并覆盖同 ID 的资产：`ID=路径`。失败时保留原资产。
    ReloadAsset { id: String, path: PathBuf },
    /// 新增实例：`实例ID=资产ID`。
    AddInstance { id: String, asset: String },
    /// 设置父实例：`实例ID=父实例ID`，父实例写 `none` 表示置空。
    SetParent { id: String, parent: Option<String> },
    /// 设置完整变换：`实例ID=tx,ty,tz,yaw,sx,sy,sz`，yaw 为绕 +Y 的角度。
    SetTransform {
        id: String,
        translation: [f32; 3],
        yaw_degrees: f32,
        scale: [f32; 3],
    },
    /// 移除实例：`实例ID`。
    RemoveInstance { id: String },
}

/// 一次场景绘制所需的全部参数。
#[derive(Debug, Clone, PartialEq)]
pub struct SceneArgs {
    pub width: u32,
    pub height: u32,
    pub output: PathBuf,
    pub ops: Vec<SceneOp>,
    pub reverse_order: bool,
    pub fov_y_degrees: f32,
    /// 固定相机：位置与目标，必须成对出现。
    pub camera: Option<([f32; 3], [f32; 3])>,
    /// 取景视线方向；缺省时用相机模块的默认方向。
    pub view_direction: Option<[f32; 3]>,
    /// 写出实例变换、资源统计与绘制计数的 JSON 路径。
    pub report: Option<PathBuf>,
    /// 与已有 PNG 逐像素比较，用于前后图核对。
    pub compare: Option<PathBuf>,
    /// 灯光条目（原始 JSON 对象），按出现顺序组成 lights 数组。
    pub lights: Vec<serde_json::Value>,
    /// 环境对象（原始 JSON 对象）；缺省为空对象。
    pub environment: Option<serde_json::Value>,
    /// 光照路径的多重采样数：1 或 4。
    pub sample_count: u32,
    /// 开发固定时间样本；仅自动昼夜启用时参与求值，缺省取宿主本地时间。
    pub time: Option<LocalTimeSample>,
}

/// 一次资产检查所需的参数。
#[derive(Debug, Clone, PartialEq)]
pub struct InspectArgs {
    pub path: PathBuf,
    pub report: Option<PathBuf>,
}

/// 场景模式独有的开关，出现在参数里就进入场景模式。
const SCENE_FLAGS: &[&str] = &[
    "--asset",
    "--reload",
    "--instance",
    "--parent",
    "--set",
    "--remove",
    "--reverse-order",
    "--fov",
    "--camera",
    "--target",
    "--view-dir",
    "--report",
    "--compare",
    "--light",
    "--env",
    "--msaa",
    "--time",
];

/// 参数是否属于场景模式。
pub fn is_scene_flag(arg: &str) -> bool {
    SCENE_FLAGS.contains(&arg)
}

fn next_value<I>(args: &mut I, flag: &str) -> Result<String, CliError>
where
    I: Iterator<Item = String>,
{
    args.next()
        .ok_or_else(|| CliError(format!("{flag} 缺少取值")))
}

/// 解析 `键=值`。
fn split_pair(flag: &str, value: &str) -> Result<(String, String), CliError> {
    let (key, rest) = value
        .split_once('=')
        .ok_or_else(|| CliError(format!("{flag} 需要 <键>=<值> 形式，收到 {value}")))?;
    if key.trim().is_empty() || rest.trim().is_empty() {
        return Err(CliError(format!("{flag} 的键和值都不能为空，收到 {value}")));
    }
    Ok((key.trim().to_string(), rest.trim().to_string()))
}

fn parse_f32(flag: &str, value: &str) -> Result<f32, CliError> {
    value
        .parse::<f32>()
        .ok()
        .filter(|parsed| parsed.is_finite())
        .ok_or_else(|| CliError(format!("{flag} 需要有限数值，收到 {value}")))
}

fn parse_vec3(flag: &str, value: &str) -> Result<[f32; 3], CliError> {
    let parts: Vec<&str> = value.split(',').collect();
    if parts.len() != 3 {
        return Err(CliError(format!(
            "{flag} 需要三个逗号分隔的数值，收到 {value}"
        )));
    }
    Ok([
        parse_f32(flag, parts[0].trim())?,
        parse_f32(flag, parts[1].trim())?,
        parse_f32(flag, parts[2].trim())?,
    ])
}

/// 解析一个 JSON 对象；解析失败或不是对象都返回参数错误。
fn parse_json_object(flag: &str, value: &str) -> Result<serde_json::Value, CliError> {
    let parsed: serde_json::Value = serde_json::from_str(value)
        .map_err(|error| CliError(format!("{flag} 需要合法 JSON：{error}")))?;
    if !parsed.is_object() {
        return Err(CliError(format!("{flag} 需要 JSON 对象，收到 {value}")));
    }
    Ok(parsed)
}

/// 解析 `实例ID=tx,ty,tz,yaw,sx,sy,sz`。
fn parse_transform(flag: &str, value: &str) -> Result<SceneOp, CliError> {
    let (id, rest) = split_pair(flag, value)?;
    let parts: Vec<&str> = rest.split(',').collect();
    if parts.len() != 7 {
        return Err(CliError(format!(
            "{flag} 需要 tx,ty,tz,yaw,sx,sy,sz 七个数值，收到 {rest}"
        )));
    }
    let numbers: Vec<f32> = parts
        .iter()
        .map(|part| parse_f32(flag, part.trim()))
        .collect::<Result<Vec<f32>, CliError>>()?;
    Ok(SceneOp::SetTransform {
        id,
        translation: [numbers[0], numbers[1], numbers[2]],
        yaw_degrees: numbers[3],
        scale: [numbers[4], numbers[5], numbers[6]],
    })
}

/// 场景参数的累积状态，按命令行顺序应用。
struct SceneParser {
    headless: bool,
    size: Option<(u32, u32)>,
    output: Option<PathBuf>,
    ops: Vec<SceneOp>,
    reverse_order: bool,
    fov_y_degrees: f32,
    camera_position: Option<[f32; 3]>,
    camera_target: Option<[f32; 3]>,
    view_direction: Option<[f32; 3]>,
    report: Option<PathBuf>,
    compare: Option<PathBuf>,
    lights: Vec<serde_json::Value>,
    environment: Option<serde_json::Value>,
    sample_count: u32,
    time: Option<LocalTimeSample>,
}

impl Default for SceneParser {
    fn default() -> Self {
        Self {
            headless: false,
            size: None,
            output: None,
            ops: Vec::new(),
            reverse_order: false,
            fov_y_degrees: 45.0,
            camera_position: None,
            camera_target: None,
            view_direction: None,
            report: None,
            compare: None,
            lights: Vec::new(),
            environment: None,
            sample_count: 1,
            time: None,
        }
    }
}

impl SceneParser {
    /// 应用一个开关及其取值；未知开关返回错误。
    fn apply<I>(&mut self, arg: &str, args: &mut I) -> Result<(), CliError>
    where
        I: Iterator<Item = String>,
    {
        match arg {
            "--headless" | "--size" | "--output" => self.apply_common(arg, args),
            "--asset" | "--reload" | "--instance" | "--parent" | "--set" | "--remove" => {
                self.apply_operation(arg, args)
            }
            "--reverse-order" | "--fov" | "--camera" | "--target" | "--view-dir" => {
                self.apply_view(arg, args)
            }
            "--report" | "--compare" => self.apply_extra_output(arg, args),
            "--light" | "--env" | "--msaa" => self.apply_lighting(arg, args),
            "--time" => {
                if self.time.is_some() {
                    return Err(CliError("--time 重复".into()));
                }
                let value = next_value(args, "--time")?;
                self.time = Some(
                    LocalTimeSample::parse(&value)
                        .map_err(|error| CliError(format!("--time 时间规格无效：{error:#}")))?,
                );
                Ok(())
            }
            other => Err(CliError(format!("未知参数 {other}"))),
        }
    }

    /// 无头开关、画幅与主输出。
    fn apply_common<I>(&mut self, arg: &str, args: &mut I) -> Result<(), CliError>
    where
        I: Iterator<Item = String>,
    {
        match arg {
            "--headless" => {
                if self.headless {
                    return Err(CliError("--headless 重复".into()));
                }
                self.headless = true;
            }
            "--size" => {
                if self.size.is_some() {
                    return Err(CliError("--size 重复".into()));
                }
                self.size = Some(parse_size(&next_value(args, "--size")?)?);
            }
            _ => {
                if self.output.is_some() {
                    return Err(CliError("--output 重复".into()));
                }
                self.output = Some(parse_output(&next_value(args, "--output")?)?);
            }
        }
        Ok(())
    }

    /// 场景装配操作，按出现顺序追加。
    fn apply_operation<I>(&mut self, arg: &str, args: &mut I) -> Result<(), CliError>
    where
        I: Iterator<Item = String>,
    {
        let operation = match arg {
            "--asset" => {
                let (id, path) = split_pair("--asset", &next_value(args, "--asset")?)?;
                SceneOp::RegisterAsset {
                    id,
                    path: PathBuf::from(path),
                }
            }
            "--reload" => {
                let (id, path) = split_pair("--reload", &next_value(args, "--reload")?)?;
                SceneOp::ReloadAsset {
                    id,
                    path: PathBuf::from(path),
                }
            }
            "--instance" => {
                let (id, asset) = split_pair("--instance", &next_value(args, "--instance")?)?;
                SceneOp::AddInstance { id, asset }
            }
            "--parent" => {
                let (id, parent) = split_pair("--parent", &next_value(args, "--parent")?)?;
                SceneOp::SetParent {
                    id,
                    parent: (parent != "none").then_some(parent),
                }
            }
            "--set" => parse_transform("--set", &next_value(args, "--set")?)?,
            _ => SceneOp::RemoveInstance {
                id: next_value(args, "--remove")?,
            },
        };
        self.ops.push(operation);
        Ok(())
    }

    /// 绘制顺序、视场角与相机。
    fn apply_view<I>(&mut self, arg: &str, args: &mut I) -> Result<(), CliError>
    where
        I: Iterator<Item = String>,
    {
        match arg {
            "--reverse-order" => {
                if self.reverse_order {
                    return Err(CliError("--reverse-order 重复".into()));
                }
                self.reverse_order = true;
            }
            "--fov" => {
                let fov = parse_f32("--fov", &next_value(args, "--fov")?)?;
                if !(0.0..180.0).contains(&fov) || fov <= 0.0 {
                    return Err(CliError(format!(
                        "--fov 必须在 0 到 180 度之间，收到 {fov}"
                    )));
                }
                self.fov_y_degrees = fov;
            }
            "--camera" => {
                if self.camera_position.is_some() {
                    return Err(CliError("--camera 重复".into()));
                }
                self.camera_position =
                    Some(parse_vec3("--camera", &next_value(args, "--camera")?)?);
            }
            "--target" => {
                if self.camera_target.is_some() {
                    return Err(CliError("--target 重复".into()));
                }
                self.camera_target = Some(parse_vec3("--target", &next_value(args, "--target")?)?);
            }
            _ => {
                if self.view_direction.is_some() {
                    return Err(CliError("--view-dir 重复".into()));
                }
                self.view_direction =
                    Some(parse_vec3("--view-dir", &next_value(args, "--view-dir")?)?);
            }
        }
        Ok(())
    }

    /// 报告与比较图输出。
    fn apply_extra_output<I>(&mut self, arg: &str, args: &mut I) -> Result<(), CliError>
    where
        I: Iterator<Item = String>,
    {
        let (slot, flag) = if arg == "--report" {
            (&mut self.report, "--report")
        } else {
            (&mut self.compare, "--compare")
        };
        if slot.is_some() {
            return Err(CliError(format!("{flag} 重复")));
        }
        *slot = Some(parse_output(&next_value(args, flag)?)?);
        Ok(())
    }

    /// 灯光条目、环境对象与多重采样。
    fn apply_lighting<I>(&mut self, arg: &str, args: &mut I) -> Result<(), CliError>
    where
        I: Iterator<Item = String>,
    {
        match arg {
            "--light" => {
                let value = next_value(args, "--light")?;
                self.lights.push(parse_json_object("--light", &value)?);
            }
            "--env" => {
                if self.environment.is_some() {
                    return Err(CliError("--env 重复".into()));
                }
                let value = next_value(args, "--env")?;
                self.environment = Some(parse_json_object("--env", &value)?);
            }
            _ => {
                let value = next_value(args, "--msaa")?;
                self.sample_count = value
                    .parse::<u32>()
                    .ok()
                    .filter(|samples| *samples == 1 || *samples == 4)
                    .ok_or_else(|| CliError(format!("--msaa 只接受 1 或 4，收到 {value}")))?;
            }
        }
        Ok(())
    }

    /// 收尾校验并组装参数。
    fn finish(self) -> Result<SceneArgs, CliError> {
        if !self.headless {
            return Err(CliError(
                "缺少 --headless：场景模式同样只在无头模式下运行".into(),
            ));
        }
        let (width, height) = self.size.ok_or_else(|| CliError("缺少 --size".into()))?;
        let output = self
            .output
            .ok_or_else(|| CliError("缺少 --output".into()))?;
        let camera = match (self.camera_position, self.camera_target) {
            (Some(position), Some(target)) => Some((position, target)),
            (None, None) => None,
            _ => return Err(CliError("--camera 与 --target 必须成对出现".into())),
        };
        Ok(SceneArgs {
            width,
            height,
            output,
            ops: self.ops,
            reverse_order: self.reverse_order,
            fov_y_degrees: self.fov_y_degrees,
            camera,
            view_direction: self.view_direction,
            report: self.report,
            compare: self.compare,
            lights: self.lights,
            environment: self.environment,
            sample_count: self.sample_count,
            time: self.time,
        })
    }
}

/// 解析场景模式参数。
pub fn parse_scene<I, S>(args: I) -> Result<SceneArgs, CliError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut parser = SceneParser::default();
    let mut args = args.into_iter().map(|item| item.as_ref().to_string());
    while let Some(arg) = args.next() {
        parser.apply(&arg, &mut args)?;
    }
    parser.finish()
}

/// 解析资产检查参数。
pub fn parse_inspect<I, S>(args: I) -> Result<InspectArgs, CliError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut headless = false;
    let mut path: Option<PathBuf> = None;
    let mut report: Option<PathBuf> = None;
    let mut args = args.into_iter().map(|item| item.as_ref().to_string());

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--headless" => {
                if headless {
                    return Err(CliError("--headless 重复".into()));
                }
                headless = true;
            }
            "--inspect" => {
                if path.is_some() {
                    return Err(CliError("--inspect 重复".into()));
                }
                path = Some(PathBuf::from(next_value(&mut args, "--inspect")?));
            }
            "--report" => {
                if report.is_some() {
                    return Err(CliError("--report 重复".into()));
                }
                report = Some(parse_output(&next_value(&mut args, "--report")?)?);
            }
            other => return Err(CliError(format!("未知参数 {other}"))),
        }
    }

    if !headless {
        return Err(CliError(
            "缺少 --headless：资产检查同样只在无头模式下运行".into(),
        ));
    }
    let path = path.ok_or_else(|| CliError("缺少 --inspect 的取值".into()))?;
    Ok(InspectArgs { path, report })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(args: &[&str]) -> SceneArgs {
        match parse_scene(args) {
            Ok(parsed) => parsed,
            Err(CliError(message)) => panic!("期望解析成功，实际 {message}"),
        }
    }

    fn scene_error(args: &[&str]) -> String {
        match parse_scene(args) {
            Err(CliError(message)) => message,
            Ok(parsed) => panic!("期望参数错误，实际 {parsed:?}"),
        }
    }

    fn base<'a>(extra: &'a [&'a str]) -> Vec<&'a str> {
        let mut args = vec!["--headless", "--size", "64x32", "--output", "out.png"];
        args.extend_from_slice(extra);
        args
    }

    #[test]
    fn keeps_operations_in_command_line_order() {
        let parsed = scene(&base(&[
            "--asset",
            "chair=assets/chair.glb",
            "--instance",
            "a=chair",
            "--instance",
            "b=chair",
            "--set",
            "b=1,0,2,90,1,1,1",
            "--remove",
            "a",
        ]));
        assert_eq!(parsed.ops.len(), 5);
        assert_eq!(
            parsed.ops[0],
            SceneOp::RegisterAsset {
                id: "chair".into(),
                path: PathBuf::from("assets/chair.glb"),
            }
        );
        assert_eq!(
            parsed.ops[3],
            SceneOp::SetTransform {
                id: "b".into(),
                translation: [1.0, 0.0, 2.0],
                yaw_degrees: 90.0,
                scale: [1.0, 1.0, 1.0],
            }
        );
        assert_eq!(parsed.ops[4], SceneOp::RemoveInstance { id: "a".into() });
    }

    #[test]
    fn empty_scene_is_allowed() {
        let parsed = scene(&base(&[]));
        assert!(parsed.ops.is_empty());
        assert!(!parsed.reverse_order);
        assert!(parsed.camera.is_none());
        assert_eq!(parsed.fov_y_degrees, 45.0);
    }

    #[test]
    fn parent_none_clears_the_parent() {
        let parsed = scene(&base(&["--parent", "a=none", "--parent", "b=a"]));
        assert_eq!(
            parsed.ops[0],
            SceneOp::SetParent {
                id: "a".into(),
                parent: None
            }
        );
        assert_eq!(
            parsed.ops[1],
            SceneOp::SetParent {
                id: "b".into(),
                parent: Some("a".into())
            }
        );
    }

    #[test]
    fn camera_and_target_must_come_together() {
        assert!(scene_error(&base(&["--camera", "1,2,3"])).contains("成对"));
        assert!(scene_error(&base(&["--target", "0,0,0"])).contains("成对"));
        let parsed = scene(&base(&["--camera", "1,2,3", "--target", "0,0,0"]));
        assert_eq!(parsed.camera, Some(([1.0, 2.0, 3.0], [0.0, 0.0, 0.0])));
    }

    #[test]
    fn rejects_malformed_values() {
        assert!(scene_error(&base(&["--asset", "chair"])).contains("="));
        assert!(scene_error(&base(&["--set", "a=1,2,3"])).contains("七个数值"));
        assert!(scene_error(&base(&["--set", "a=1,2,3,4,5,6,x"])).contains("有限数值"));
        assert!(scene_error(&base(&["--camera", "1,2"])).contains("三个"));
        assert!(scene_error(&base(&["--fov", "0"])).contains("--fov"));
        assert!(scene_error(&base(&["--fov", "180"])).contains("--fov"));
        assert!(scene_error(&base(&["--unknown"])).contains("未知参数"));
    }

    #[test]
    fn requires_headless_size_and_output() {
        assert!(scene_error(&["--size", "1x1", "--output", "a.png"]).contains("--headless"));
        assert!(scene_error(&["--headless", "--output", "a.png"]).contains("--size"));
        assert!(scene_error(&["--headless", "--size", "1x1"]).contains("--output"));
    }

    #[test]
    fn inspect_parses_path_and_report() {
        let parsed = parse_inspect(["--headless", "--inspect", "a.glb"]).unwrap();
        assert_eq!(parsed.path, PathBuf::from("a.glb"));
        assert!(parsed.report.is_none());
        let with_report =
            parse_inspect(["--headless", "--inspect", "a.glb", "--report", "r.json"]).unwrap();
        assert_eq!(with_report.report, Some(PathBuf::from("r.json")));
        assert!(parse_inspect(["--inspect", "a.glb"]).is_err());
        assert!(parse_inspect(["--headless"]).is_err());
    }

    #[test]
    fn scene_flags_are_recognised() {
        assert!(is_scene_flag("--asset"));
        assert!(is_scene_flag("--reverse-order"));
        assert!(is_scene_flag("--light"));
        assert!(is_scene_flag("--env"));
        assert!(is_scene_flag("--msaa"));
        assert!(!is_scene_flag("--headless"));
        assert!(!is_scene_flag("--inspect"));
    }

    #[test]
    fn lights_environment_and_msaa_are_parsed() {
        let parsed = scene(&base(&[
            "--light",
            "{\"id\":\"sun\",\"kind\":\"directional\",\"intensity\":2.0}",
            "--light",
            "{\"id\":\"bulb\",\"kind\":\"point\"}",
            "--env",
            "{\"hdri\":\"env/a.hdr\",\"background\":{\"enabled\":true}}",
            "--msaa",
            "4",
        ]));
        assert_eq!(parsed.lights.len(), 2);
        assert_eq!(parsed.lights[0]["id"], serde_json::json!("sun"));
        assert_eq!(parsed.lights[1]["kind"], serde_json::json!("point"));
        assert_eq!(
            parsed
                .environment
                .as_ref()
                .map(|value| value["hdri"].clone()),
            Some(serde_json::json!("env/a.hdr"))
        );
        assert_eq!(parsed.sample_count, 4);
    }

    #[test]
    fn lighting_arguments_are_validated() {
        assert!(scene_error(&base(&["--light", "not json"])).contains("合法 JSON"));
        assert!(scene_error(&base(&["--light", "[1,2]"])).contains("JSON 对象"));
        assert!(scene_error(&base(&["--env", "{}", "--env", "{}"])).contains("重复"));
        assert!(scene_error(&base(&["--msaa", "2"])).contains("--msaa"));
        assert!(scene_error(&base(&["--msaa", "x"])).contains("--msaa"));
    }

    #[test]
    fn lighting_defaults_keep_the_unlit_path() {
        let parsed = scene(&base(&[]));
        assert!(parsed.lights.is_empty());
        assert!(parsed.environment.is_none());
        assert_eq!(parsed.sample_count, 1);
    }
}
