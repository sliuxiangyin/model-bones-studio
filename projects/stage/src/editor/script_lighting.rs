//! 灯光与环境脚本动词：`light-add`、`light-set`、`light-remove` 与 `env-set`。
//!
//! 参数统一用 `key=value` 空白分隔；数值数组与现有动词一致用逗号分隔，
//! 布尔值写 `true` 或 `false`。未给出的字段取场景层默认值。

use anyhow::{Result, anyhow, bail, ensure};

use crate::scene::{
    DaylightDesc, DaylightPreset, EnvLayer, EnvironmentDesc, LightDesc, LightKind, ShadowBiasMode,
    Tonemap,
};

use super::{
    command::Command,
    script::{ScriptStep, numbers, parse_bool},
};

/// 解析四个灯光与环境动词；其他指令返回错误。
pub(super) fn parse(head: &str, rest: &str) -> Result<ScriptStep> {
    match head {
        "light-add" => Ok(ScriptStep::Command(Command::AddLight {
            light: parse_light(rest)?,
        })),
        "light-set" => {
            let light = parse_light(rest)?;
            Ok(ScriptStep::Command(Command::SetLight {
                id: light.id.clone(),
                light,
            }))
        }
        "light-remove" => Ok(ScriptStep::Command(Command::RemoveLight {
            id: parse_light_id(rest)?,
        })),
        "env-set" => Ok(ScriptStep::Command(Command::SetEnvironment {
            environment: parse_environment(rest)?,
        })),
        other => bail!("未知指令 {other:?}"),
    }
}

/// 拆出 `key=value` 列表；拒绝缺少等号、空键空值与重复键。
fn tokens(rest: &str, what: &str) -> Result<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    for token in rest.split_whitespace() {
        let (key, value) = token
            .split_once('=')
            .ok_or_else(|| anyhow!("{what} 参数需要 key=value 形式，收到 {token:?}"))?;
        ensure!(
            !key.trim().is_empty() && !value.trim().is_empty(),
            "{what} 参数键与取值都不能为空：{token:?}"
        );
        ensure!(
            !out.iter().any(|(existing, _)| existing == key),
            "{what} 参数重复：{key}"
        );
        out.push((key.trim().to_string(), value.trim().to_string()));
    }
    Ok(out)
}

fn lookup<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(existing, _)| existing == key)
        .map(|(_, value)| value.as_str())
}

fn number(value: &str, field: &str) -> Result<f32> {
    value
        .parse::<f32>()
        .map_err(|_| anyhow!("{field} 需要数值，收到 {value:?}"))
}

fn parse_light(rest: &str) -> Result<LightDesc> {
    let pairs = tokens(rest, "灯光")?;
    let id = lookup(&pairs, "id").ok_or_else(|| anyhow!("light-add/light-set 需要 id=<ID>"))?;
    let kind = match lookup(&pairs, "kind")
        .ok_or_else(|| anyhow!("light-add/light-set 需要 kind=directional|point|spot"))?
    {
        "directional" => LightKind::Directional,
        "point" => LightKind::Point,
        "spot" => LightKind::Spot,
        other => bail!("未知灯型 {other:?}（可选 directional/point/spot）"),
    };
    let mut light = LightDesc::new(id, kind)?;
    let mut explicit_bias = false;
    let mut explicit_normal_bias = false;
    let mut explicit_mode = false;
    for (key, value) in &pairs {
        match key.as_str() {
            "id" | "kind" => {}
            "color" => light.color = numbers::<3>(value)?,
            "intensity" => light.intensity = number(value, "intensity")?,
            "enabled" => light.enabled = parse_bool(value)?,
            "cast_shadow" => light.cast_shadow = parse_bool(value)?,
            "position" => light.position = numbers::<3>(value)?,
            "direction" => light.direction = numbers::<3>(value)?,
            "range" => light.range = number(value, "range")?,
            "inner_angle_deg" => light.inner_angle_deg = number(value, "inner_angle_deg")?,
            "outer_angle_deg" => light.outer_angle_deg = number(value, "outer_angle_deg")?,
            "shadow_bias" => {
                light.shadow_bias = number(value, "shadow_bias")?;
                explicit_bias = true;
            }
            "shadow_normal_bias" => {
                light.shadow_normal_bias = number(value, "shadow_normal_bias")?;
                explicit_normal_bias = true;
            }
            "shadow_bias_mode" => {
                light.shadow_bias_mode = match value.as_str() {
                    "linear" => ShadowBiasMode::Linear,
                    "legacy" => ShadowBiasMode::Legacy,
                    other => bail!("未知 shadow_bias_mode {other:?}（可选 linear/legacy）"),
                };
                explicit_mode = true;
            }
            other => bail!(
                "未知灯光参数 {other:?}（可选 id/kind/color/intensity/enabled/cast_shadow/position/direction/range/inner_angle_deg/outer_angle_deg/shadow_bias/shadow_normal_bias/shadow_bias_mode）"
            ),
        }
    }
    if !explicit_mode && explicit_bias {
        light.shadow_bias_mode = ShadowBiasMode::Legacy;
    }
    if light.shadow_bias_mode == ShadowBiasMode::Legacy {
        if !explicit_bias {
            light.shadow_bias = 0.002;
        }
        if !explicit_normal_bias {
            light.shadow_normal_bias = 0.02;
        }
    }
    light.validate()?;
    Ok(light)
}

fn parse_light_id(rest: &str) -> Result<String> {
    let trimmed = rest.trim();
    ensure!(
        !trimmed.is_empty(),
        "light-remove 需要灯光 ID（写 id=<ID> 或直接写 ID）"
    );
    let id = match trimmed.split_once('=') {
        Some((key, value)) => {
            ensure!(
                key.trim() == "id",
                "light-remove 只接受 id=<ID>，收到 {key:?}"
            );
            value.trim()
        }
        None => trimmed,
    };
    ensure!(
        !id.is_empty() && !id.chars().any(char::is_whitespace),
        "灯光 ID 不能为空或含空白：{id:?}"
    );
    Ok(id.to_string())
}

fn parse_environment(rest: &str) -> Result<EnvironmentDesc> {
    let pairs = tokens(rest, "环境")?;
    let mut environment = EnvironmentDesc::default();
    for (key, value) in &pairs {
        match key.as_str() {
            "hdri" => {
                environment.hdri = if value == "none" || value == "null" {
                    None
                } else {
                    Some(value.clone())
                }
            }
            "background" => environment.background = parse_layer(value, "background")?,
            "lighting" => environment.lighting = parse_layer(value, "lighting")?,
            "exposure" => environment.exposure = number(value, "exposure")?,
            "tonemap" => {
                environment.tonemap = match value.as_str() {
                    "none" => Tonemap::None,
                    "reinhard" => Tonemap::Reinhard,
                    "aces" => Tonemap::Aces,
                    other => bail!("未知 tonemap {other:?}（可选 none/reinhard/aces）"),
                }
            }
            "daylight" => {
                environment.daylight = match value.as_str() {
                    "true" => Some(DaylightDesc {
                        enabled: true,
                        preset: DaylightPreset::DemoCycle,
                    }),
                    "false" => Some(DaylightDesc {
                        enabled: false,
                        preset: DaylightPreset::DemoCycle,
                    }),
                    "none" | "null" => None,
                    other => bail!("daylight 需要 true、false 或 none，收到 {other:?}"),
                }
            }
            other => {
                bail!(
                    "未知环境参数 {other:?}（可选 hdri/background/lighting/exposure/tonemap/daylight）"
                )
            }
        }
    }
    environment.validate()?;
    Ok(environment)
}

/// 层写法：`<enabled>,<intensity>,<rotation_deg>`。
fn parse_layer(value: &str, name: &str) -> Result<EnvLayer> {
    let parts: Vec<&str> = value.split(',').map(str::trim).collect();
    ensure!(
        parts.len() == 3,
        "{name} 需要 <enabled>,<intensity>,<rotation_deg> 三个值，收到 {value:?}"
    );
    Ok(EnvLayer {
        enabled: parse_bool(parts[0])?,
        intensity: number(parts[1], name)?,
        rotation_deg: number(parts[2], name)?,
    })
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::Arc};

    use super::*;

    use crate::{
        asset::AssetData,
        editor::{Command, EditorSession, Mode, ScriptLine, parse_script, run_script},
    };

    fn one(text: &str) -> ScriptLine {
        let mut lines = parse_script(text).unwrap();
        assert_eq!(lines.len(), 1);
        lines.remove(0)
    }

    fn command(text: &str) -> Command {
        match one(text).step {
            super::ScriptStep::Command(command) => command,
            other => panic!("应解析为命令，实际 {other:?}"),
        }
    }

    #[test]
    fn parses_all_light_fields_and_env_fields() {
        let Command::AddLight { light } = command(
            "light-add id=sun kind=directional color=0.5,0.6,0.7 intensity=2 enabled=false cast_shadow=false position=1,2,3 direction=0,-1,-0.5 range=25 inner_angle_deg=10 outer_angle_deg=30 shadow_bias=0.01 shadow_normal_bias=0.1",
        ) else {
            panic!("应为 AddLight");
        };
        assert_eq!(light.id, "sun");
        assert_eq!(light.kind, LightKind::Directional);
        assert_eq!(light.color, [0.5, 0.6, 0.7]);
        assert_eq!(light.intensity, 2.0);
        assert!(!light.enabled && !light.cast_shadow);
        assert_eq!(light.position, [1.0, 2.0, 3.0]);
        assert_eq!(light.direction, [0.0, -1.0, -0.5]);
        assert_eq!(light.range, 25.0);
        assert_eq!(light.inner_angle_deg, 10.0);
        assert_eq!(light.outer_angle_deg, 30.0);
        assert_eq!(light.shadow_bias, 0.01);
        assert_eq!(light.shadow_normal_bias, 0.1);
        assert_eq!(light.shadow_bias_mode, ShadowBiasMode::Legacy);

        let Command::SetLight { light, .. } =
            command("light-set id=key kind=point shadow_bias=0.002 shadow_bias_mode=linear")
        else {
            panic!("应为 SetLight");
        };
        assert_eq!(light.shadow_bias_mode, ShadowBiasMode::Linear);
        assert_eq!(light.shadow_bias, 0.002);
        assert_eq!(light.shadow_normal_bias, 0.001);

        let Command::SetLight { id, light } = command("light-set id=key kind=point range=12")
        else {
            panic!("应为 SetLight");
        };
        assert_eq!(id, "key");
        assert_eq!(light.id, "key");
        assert_eq!(light.kind, LightKind::Point);
        assert_eq!(light.range, 12.0);

        assert_eq!(
            command("light-remove id=key"),
            Command::RemoveLight { id: "key".into() }
        );
        assert_eq!(
            command("light-remove key"),
            Command::RemoveLight { id: "key".into() }
        );

        let Command::SetEnvironment { environment } = command(
            "env-set hdri=env/studio.hdr background=true,2.0,90 lighting=false,1.0,0 exposure=1.5 tonemap=reinhard",
        ) else {
            panic!("应为 SetEnvironment");
        };
        assert_eq!(environment.hdri.as_deref(), Some("env/studio.hdr"));
        assert!(environment.background.enabled);
        assert_eq!(environment.background.intensity, 2.0);
        assert_eq!(environment.background.rotation_deg, 90.0);
        assert!(!environment.lighting.enabled);
        assert_eq!(environment.exposure, 1.5);
        assert_eq!(environment.tonemap, Tonemap::Reinhard);

        let Command::SetEnvironment { environment } = command("env-set hdri=none") else {
            panic!("应为 SetEnvironment");
        };
        assert_eq!(environment.hdri, None);

        let Command::SetEnvironment { environment } = command("env-set daylight=true") else {
            panic!("应为 SetEnvironment");
        };
        assert_eq!(
            environment.daylight,
            Some(DaylightDesc {
                enabled: true,
                preset: DaylightPreset::DemoCycle,
            })
        );
        let Command::SetEnvironment { environment } = command("env-set daylight=false") else {
            panic!("应为 SetEnvironment");
        };
        assert_eq!(
            environment.daylight.map(|daylight| daylight.enabled),
            Some(false)
        );
        let Command::SetEnvironment { environment } = command("env-set daylight=none") else {
            panic!("应为 SetEnvironment");
        };
        assert_eq!(environment.daylight, None);
        assert!(parse_script("env-set daylight=maybe").is_err());
    }

    #[test]
    fn reject_prefix_maps_lighting_verbs_to_expect_reject() {
        let line = one("!light-add id=sun kind=point");
        assert!(matches!(line.step, super::ScriptStep::ExpectReject(_)));
        let line = one("!env-set exposure=2");
        assert!(matches!(line.step, super::ScriptStep::ExpectReject(_)));
    }

    #[test]
    fn invalid_lighting_lines_are_reported() {
        let cases = [
            "light-add kind=point",
            "light-add id=sun",
            "light-add id=sun kind=area",
            "light-add id=sun kind=point colour=1,1,1",
            "light-add id=sun kind=point intensity=fast",
            "light-add id=sun kind=point enabled=yes",
            "light-add id=sun kind=point color=1,2",
            "light-add id=sun kind=point id=moon",
            "light-remove",
            "light-remove name=sun",
            "env-set hdri=",
            "env-set background=true,1",
            "env-set background=yes,1,0",
            "env-set exposure=zero",
            "env-set tonemap=filmic",
            "env-set sky=blue",
        ];
        for text in cases {
            assert!(parse_script(text).is_err(), "应拒绝：{text}");
        }
        assert!(
            parse_script("light-add id=a kind=spot inner_angle_deg=40 outer_angle_deg=20").is_err()
        );
    }

    #[test]
    fn script_verbs_execute_and_report_run_mode_rejections() {
        let mut session = EditorSession::new(Mode::Edit);
        let script = "\
light-add id=key kind=directional direction=0,-0.5,-1 intensity=2.0 color=1,0.9,0.8
light-set id=key kind=spot position=0,3,0 intensity=4
env-set hdri=env/studio.hdr background=true,1.0,0 lighting=true,0.5,90 exposure=1.2 tonemap=aces
light-remove id=key
!light-remove id=missing
mode run
!light-add id=sun kind=point
assert-history 4 0
";
        let lines = parse_script(script).unwrap();
        let mut loader = |_: &Path| -> anyhow::Result<Arc<AssetData>> {
            anyhow::bail!("灯光脚本不应加载资产")
        };
        let outcomes = run_script(&mut session, &lines, &mut loader, (800, 600));
        for outcome in &outcomes {
            assert!(outcome.ok, "第 {} 行失败：{}", outcome.line, outcome.detail);
        }
        assert!(
            outcomes[4].detail.contains("不存在"),
            "{}",
            outcomes[4].detail
        );
        assert!(
            outcomes[6].detail.contains("运行模式拒绝执行编辑命令"),
            "{}",
            outcomes[6].detail
        );
        assert!(session.author().lights.as_array().unwrap().is_empty());
        let environment = session.lighting_config().environment.expect("环境应可解释");
        assert_eq!(environment.hdri.as_deref(), Some("env/studio.hdr"));
        assert!(environment.background.enabled && environment.lighting.enabled);
        assert_eq!(environment.exposure, 1.2);
        assert_eq!(session.history().undo_len(), 4);
    }
}
