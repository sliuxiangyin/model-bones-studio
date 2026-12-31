//! 左栏灯光与环境面板：列出已解释的灯与环境层，按钮经编辑命令改写作者配置。
//!
//! 面板只读会话的解释结果（EditorSession::lighting_config），改动一律走
//! Command::AddLight / SetLight / RemoveLight / SetEnvironment；
//! 未解释的条目不生成可编辑控件，只在提示里列出原因，避免误改未知作者配置。

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use stage::editor::{Command, EditorSession, TimeSource};
use stage::environment::{DaylightEval, LocalTimeSample};
use stage::scene::{EnvironmentDesc, LightDesc, LightKind, Tonemap};

use super::{
    editor::{LEFT_W, Rect, StageEditor},
    widgets::{
        TEXT_COUNT, TEXT_DETAIL, TEXT_ROW, button, muted_text, rect_probe_into, section_title,
    },
};

/// 面板数据：已解释的灯、未解释原因与环境描述。
#[derive(Debug, Clone, PartialEq)]
pub struct LightingPanelModel {
    pub lights: Vec<LightDesc>,
    /// 未解释条目的原因；环境整段未解释时也在这里。
    pub ignored: Vec<String>,
    pub environment: Option<EnvironmentDesc>,
}

impl LightingPanelModel {
    /// 是否走光照渲染路径；与渲染层同一口径（含自动昼夜开启）。
    pub fn is_lit(&self) -> bool {
        !self.lights.is_empty()
            || self.environment.as_ref().is_some_and(|environment| {
                environment.background.enabled
                    || environment.lighting.enabled
                    || environment
                        .daylight
                        .is_some_and(|daylight| daylight.enabled)
            })
    }
}

/// 从会话读出面板数据。
pub fn model(session: &EditorSession) -> LightingPanelModel {
    let config = session.lighting_config();
    let ignored = config
        .ignored
        .iter()
        .map(|entry| match entry.index {
            Some(index) => format!("lights[{index}]：{}", entry.reason),
            None => entry.reason.clone(),
        })
        .collect();
    LightingPanelModel {
        lights: config.lights,
        ignored,
        environment: config.environment,
    }
}

/// 改写一盏灯的启用状态；其余字段原样保留。
pub fn set_light_enabled(light: &LightDesc, enabled: bool) -> Command {
    let mut next = light.clone();
    next.enabled = enabled;
    Command::SetLight {
        id: light.id.clone(),
        light: next,
    }
}

/// 改写一盏灯的阴影开关；其余字段原样保留。
pub fn set_light_shadow(light: &LightDesc, cast_shadow: bool) -> Command {
    let mut next = light.clone();
    next.cast_shadow = cast_shadow;
    Command::SetLight {
        id: light.id.clone(),
        light: next,
    }
}

/// 删除一盏已解释的灯。
pub fn remove_light(light: &LightDesc) -> Command {
    Command::RemoveLight {
        id: light.id.clone(),
    }
}

/// 新增一盏灯：ID 取灯型加序号中第一个未占用的，位置由调用方给出。
pub fn add_light(kind: LightKind, existing: &[LightDesc], position: [f32; 3]) -> Option<Command> {
    let id = next_light_id(kind, existing);
    let mut light = LightDesc::new(&id, kind).ok()?;
    light.position = position;
    Some(Command::AddLight { light })
}

/// 新灯的 ID：灯型加序号，避开已有 ID。
pub fn next_light_id(kind: LightKind, existing: &[LightDesc]) -> String {
    let base = kind.as_str();
    let mut index = 1usize;
    loop {
        let candidate = format!("{base}-{index}");
        if !existing.iter().any(|light| light.id == candidate) {
            return candidate;
        }
        index += 1;
    }
}

/// 新灯的默认位置：场景包围球中心上方一个半径加一米；空场景用固定高度。
pub fn new_light_position(session: &EditorSession) -> [f32; 3] {
    let bounds = session.scene().bounds();
    if bounds.is_empty() {
        return [0.0, 3.0, 0.0];
    }
    let center = bounds.center();
    let radius = bounds.radius().max(0.5);
    [center.x, center.y + radius + 1.0, center.z]
}

/// 改写环境的一处字段；其余字段（含 HDRI 路径、曝光与色调映射）原样保留。
pub fn edit_environment(
    environment: &EnvironmentDesc,
    edit: impl FnOnce(&mut EnvironmentDesc),
) -> Command {
    let mut next = environment.clone();
    edit(&mut next);
    Command::SetEnvironment { environment: next }
}

/// 色调映射按 none 到 reinhard 到 aces 再回到 none 轮换。
pub fn next_tonemap(current: Tonemap) -> Tonemap {
    match current {
        Tonemap::None => Tonemap::Reinhard,
        Tonemap::Reinhard => Tonemap::Aces,
        Tonemap::Aces => Tonemap::None,
    }
}

pub fn lighting_panel(editor: &StageEditor, cx: &mut Context<StageEditor>) -> AnyElement {
    let model = model(&editor.session);
    let edit_mode = editor.edit_mode();
    let background = cx.theme().colors.background;
    let border = cx.theme().colors.border;
    let muted = cx.theme().colors.muted_foreground;
    let rects = &editor.control_rects;

    let mut rows: Vec<AnyElement> = Vec::new();
    rows.push(add_row(&model, edit_mode, rects, cx));
    for light in &model.lights {
        rows.push(light_row(light, edit_mode, rects, cx));
    }
    if model.lights.is_empty() {
        rows.push(muted_text("没有已解释的灯", cx));
    }
    if !model.ignored.is_empty() {
        rows.push(
            div()
                .text_size(px(TEXT_COUNT))
                .text_color(muted)
                .child(format!("未解释 {} 条，已原样保留", model.ignored.len()))
                .into_any_element(),
        );
    }
    rows.push(section_title("环境", cx));
    match &model.environment {
        Some(environment) => {
            rows.extend(environment_rows(environment, edit_mode, rects, cx));
            rows.extend(daylight_rows(editor, environment, edit_mode, rects, cx));
        }
        None => rows.push(muted_text("环境配置未解释，按无环境渲染", cx)),
    }

    div()
        .flex()
        .flex_col()
        .w(px(LEFT_W))
        .flex_shrink_0()
        .max_h(px(320.))
        .gap_1()
        .p_2()
        .bg(background)
        .border_t_1()
        .border_r_1()
        .border_color(border)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(section_title("灯光", cx))
                .child(
                    div()
                        .text_size(px(TEXT_COUNT))
                        .text_color(muted)
                        .child(format!(
                            "{} 盏 · {}",
                            model.lights.len(),
                            if model.is_lit() {
                                "光照路径"
                            } else {
                                "无光照路径"
                            }
                        )),
                ),
        )
        .child(
            div()
                .id("lighting-list")
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap_1()
                .overflow_y_scroll()
                .child(rect_probe_into(
                    "lighting-list".to_string(),
                    Rc::clone(rects),
                ))
                .children(rows),
        )
        .into_any_element()
}

fn add_row(
    model: &LightingPanelModel,
    edit_mode: bool,
    rects: &Rc<RefCell<BTreeMap<String, Rect>>>,
    cx: &mut Context<StageEditor>,
) -> AnyElement {
    let existing = model.lights.clone();
    let for_directional = existing.clone();
    let for_point = existing.clone();
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(muted_text("新增", cx))
        .child(button(
            "light-add-directional",
            "方向",
            edit_mode,
            false,
            false,
            rects,
            cx,
            move |this, cx| {
                let position = new_light_position(&this.session);
                if let Some(command) = add_light(LightKind::Directional, &for_directional, position)
                {
                    this.apply_command(command, cx);
                }
            },
        ))
        .child(button(
            "light-add-point",
            "点光",
            edit_mode,
            false,
            false,
            rects,
            cx,
            move |this, cx| {
                let position = new_light_position(&this.session);
                if let Some(command) = add_light(LightKind::Point, &for_point, position) {
                    this.apply_command(command, cx);
                }
            },
        ))
        .child(button(
            "light-add-spot",
            "聚光",
            edit_mode,
            false,
            false,
            rects,
            cx,
            move |this, cx| {
                let position = new_light_position(&this.session);
                if let Some(command) = add_light(LightKind::Spot, &existing, position) {
                    this.apply_command(command, cx);
                }
            },
        ))
        .into_any_element()
}

fn light_row(
    light: &LightDesc,
    edit_mode: bool,
    rects: &Rc<RefCell<BTreeMap<String, Rect>>>,
    cx: &mut Context<StageEditor>,
) -> AnyElement {
    let muted = cx.theme().colors.muted_foreground;
    let foreground = cx.theme().colors.foreground;
    let enabled = light.enabled;
    let shadow = light.cast_shadow;
    let for_enabled = light.clone();
    let for_shadow = light.clone();
    let for_remove = light.clone();
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(TEXT_ROW))
                .text_color(if enabled { foreground } else { muted })
                .child(format!("{} · {}", light.id, light.kind.as_str())),
        )
        .child(button(
            format!("light-enabled:{}", light.id),
            if enabled { "开" } else { "关" },
            edit_mode,
            enabled,
            false,
            rects,
            cx,
            move |this, cx| {
                this.apply_command(set_light_enabled(&for_enabled, !enabled), cx);
            },
        ))
        .child(button(
            format!("light-shadow:{}", light.id),
            if shadow { "阴影" } else { "无影" },
            edit_mode,
            shadow,
            false,
            rects,
            cx,
            move |this, cx| {
                this.apply_command(set_light_shadow(&for_shadow, !shadow), cx);
            },
        ))
        .child(button(
            format!("light-remove:{}", light.id),
            "删除",
            edit_mode,
            false,
            true,
            rects,
            cx,
            move |this, cx| {
                this.apply_command(remove_light(&for_remove), cx);
            },
        ))
        .into_any_element()
}

fn environment_rows(
    environment: &EnvironmentDesc,
    edit_mode: bool,
    rects: &Rc<RefCell<BTreeMap<String, Rect>>>,
    cx: &mut Context<StageEditor>,
) -> Vec<AnyElement> {
    let muted = cx.theme().colors.muted_foreground;
    let background = environment.background.enabled;
    let lighting = environment.lighting.enabled;
    let tonemap = environment.tonemap;
    let for_background = environment.clone();
    let for_lighting = environment.clone();
    let for_tonemap = environment.clone();
    let mut rows = Vec::new();
    rows.push(
        div()
            .text_size(px(TEXT_DETAIL))
            .text_color(muted)
            .child(format!(
                "HDRI {}",
                environment.hdri.as_deref().unwrap_or("未配置")
            ))
            .into_any_element(),
    );
    rows.push(
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(muted_text("背景", cx))
            .child(button(
                "env-background",
                if background { "开" } else { "关" },
                edit_mode,
                background,
                false,
                rects,
                cx,
                move |this, cx| {
                    let command = edit_environment(&for_background, |next| {
                        next.background.enabled = !background;
                    });
                    this.apply_command(command, cx);
                },
            ))
            .child(muted_text("照明", cx))
            .child(button(
                "env-lighting",
                if lighting { "开" } else { "关" },
                edit_mode,
                lighting,
                false,
                rects,
                cx,
                move |this, cx| {
                    let command = edit_environment(&for_lighting, |next| {
                        next.lighting.enabled = !lighting;
                    });
                    this.apply_command(command, cx);
                },
            ))
            .into_any_element(),
    );
    rows.push(
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(muted_text(
                format!("曝光 {:.2} · 色调映射", environment.exposure),
                cx,
            ))
            .child(button(
                "env-tonemap",
                tonemap.as_str(),
                edit_mode,
                tonemap != Tonemap::None,
                false,
                rects,
                cx,
                move |this, cx| {
                    let command = edit_environment(&for_tonemap, |next| {
                        next.tonemap = next_tonemap(tonemap);
                    });
                    this.apply_command(command, cx);
                },
            ))
            .into_any_element(),
    );
    rows
}

fn quick_fixed_button(
    id: &str,
    label: &str,
    sample: LocalTimeSample,
    fixed: Option<LocalTimeSample>,
    edit_mode: bool,
    rects: &Rc<RefCell<BTreeMap<String, Rect>>>,
    cx: &mut Context<StageEditor>,
) -> AnyElement {
    let active = fixed == Some(sample);
    button(
        id.to_string(),
        label.to_string(),
        edit_mode,
        active,
        false,
        rects,
        cx,
        move |this, cx| {
            this.apply_command(Command::ViewSetFixedTime { time: Some(sample) }, cx);
        },
    )
}

/// 自动昼夜独立开关、时间来源快捷按钮与当前参数/宿主时钟错误展示。
fn daylight_rows(
    editor: &StageEditor,
    environment: &EnvironmentDesc,
    edit_mode: bool,
    rects: &Rc<RefCell<BTreeMap<String, Rect>>>,
    cx: &mut Context<StageEditor>,
) -> Vec<AnyElement> {
    let muted = cx.theme().colors.muted_foreground;
    let danger = cx.theme().colors.danger;
    let daylight = environment.daylight;
    let enabled = daylight.is_some_and(|daylight| daylight.enabled);
    let preset = daylight.map_or("demo_cycle", |daylight| daylight.preset.as_str());
    let fixed_time = editor.session.fixed_time_sample();
    let host_time = editor.session.host_time_sample();
    let effective = editor.session.effective_time_sample();
    let time_source = editor.session.effective_time_source();
    let base_sample = effective.or(host_time).or(fixed_time).unwrap_or_else(|| {
        LocalTimeSample::reference_clock(0, 0, 0, 0, 0).expect("参考时间样本必须有效")
    });
    let dawn = base_sample
        .with_time_of_day(6, 30, 0, 0)
        .expect("内置清晨时刻必须有效");
    let noon = base_sample
        .with_time_of_day(12, 0, 0, 0)
        .expect("内置正午时刻必须有效");
    let dusk = base_sample
        .with_time_of_day(18, 30, 0, 0)
        .expect("内置黄昏时刻必须有效");
    let night = base_sample
        .with_time_of_day(23, 0, 0, 0)
        .expect("内置夜间时刻必须有效");

    let mut rows = Vec::new();
    rows.push(section_title("自动昼夜", cx));
    let for_auto = environment.clone();
    rows.push(
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(muted_text("自动", cx))
            .child(button(
                "daylight-auto",
                if enabled { "开" } else { "关" },
                edit_mode,
                enabled,
                false,
                rects,
                cx,
                move |this, cx| {
                    let command = edit_environment(&for_auto, |next| {
                        let mut current = next.daylight.unwrap_or_default();
                        current.enabled = !enabled;
                        next.daylight = Some(current);
                    });
                    if this.apply_command(command, cx) && !enabled {
                        this.sample_host_clock();
                    }
                },
            ))
            .child(muted_text(format!("预设 {preset}"), cx))
            .into_any_element(),
    );
    rows.push(
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(muted_text("时源", cx))
            .child(button(
                "daylight-live",
                "实时",
                edit_mode,
                fixed_time.is_none(),
                false,
                rects,
                cx,
                move |this, cx| {
                    this.apply_command(Command::ViewSetFixedTime { time: None }, cx);
                    if this.edit_mode() {
                        this.sample_host_clock();
                    }
                },
            ))
            .child(quick_fixed_button(
                "daylight-fixed-0630",
                "清晨",
                dawn,
                fixed_time,
                edit_mode,
                rects,
                cx,
            ))
            .child(quick_fixed_button(
                "daylight-fixed-1200",
                "正午",
                noon,
                fixed_time,
                edit_mode,
                rects,
                cx,
            ))
            .into_any_element(),
    );
    rows.push(
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(muted_text("快捷", cx))
            .child(quick_fixed_button(
                "daylight-fixed-1830",
                "黄昏",
                dusk,
                fixed_time,
                edit_mode,
                rects,
                cx,
            ))
            .child(quick_fixed_button(
                "daylight-fixed-2300",
                "夜间",
                night,
                fixed_time,
                edit_mode,
                rects,
                cx,
            ))
            .into_any_element(),
    );
    let time_line = match (time_source, effective) {
        (TimeSource::Unset, _) => "时源 未采样（等待宿主时钟）".to_string(),
        (source, Some(time)) => format!("时源 {} · {}", source.label(), time.format()),
        (source, None) => format!("时源 {}", source.label()),
    };
    rows.push(muted_text(time_line, cx));
    if enabled {
        match effective {
            Some(time) => {
                let preset = daylight.unwrap_or_default().preset;
                let eval = DaylightEval::evaluate(preset, &time);
                rows.push(muted_text(
                    format!(
                        "强度 {:.3} · 色温 {:.0}K · 仰角 {:+.1}°",
                        eval.intensity, eval.kelvin, eval.elevation_deg
                    ),
                    cx,
                ));
                rows.push(muted_text(
                    format!(
                        "颜色 ({:.2},{:.2},{:.2}) · 方向 ({:+.2},{:+.2},{:+.2})",
                        eval.color[0],
                        eval.color[1],
                        eval.color[2],
                        eval.direction[0],
                        eval.direction[1],
                        eval.direction[2]
                    ),
                    cx,
                ));
            }
            None => rows.push(muted_text("等待宿主时间采样", cx)),
        }
    } else {
        rows.push(muted_text("手动光照有效；时间变化不影响手动灯", cx));
    }
    if let Some(error) = &editor.host_clock_error {
        rows.push(
            div()
                .text_size(px(TEXT_DETAIL))
                .text_color(danger)
                .child(format!("宿主时钟：{error}"))
                .into_any_element(),
        );
    } else if enabled {
        rows.push(
            div()
                .text_size(px(TEXT_DETAIL))
                .text_color(muted)
                .child("宿主时钟采样正常 · 间隔 1s")
                .into_any_element(),
        );
    }
    rows
}

// 这里不能用 `use super::*`：父模块的 `use gpui_kit::*` 会把 gpui_macros::test 带进来，
// 盖掉内置的 `#[test]` 并在展开时递归爆栈。
#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::{Value, json};
    use stage::editor::{AuthorConfig, Command, EditorSession, Mode, SceneContents};
    use stage::scene::{LightKind, Scene, Tonemap};

    use super::{
        add_light, edit_environment, model, next_light_id, next_tonemap, set_light_enabled,
        set_light_shadow,
    };

    fn session_with(lights: Value, environment: Value) -> EditorSession {
        let mut session = EditorSession::new(Mode::Edit);
        let contents = SceneContents {
            document_path: PathBuf::from("lighting-panel-test.json"),
            scene: Scene::new(),
            assets: Vec::new(),
            author: AuthorConfig {
                lights,
                environment,
                cameras: Value::Array(Vec::new()),
                default_camera: Value::Null,
            },
            default_camera: None,
        };
        session
            .apply(Command::OpenScene {
                contents: Box::new(contents),
            })
            .expect("打开合成场景应成功");
        session
    }

    #[test]
    fn model_lists_interpreted_lights_and_keeps_uninterpreted_reasons() {
        let session = session_with(
            json!([
                {"id": "key", "type": "directional", "intensity": 1.5},
                {"id": "sun", "kind": "directional", "intensity": 3.0}
            ]),
            json!({}),
        );
        let model = model(&session);
        assert_eq!(model.lights.len(), 1);
        assert_eq!(model.lights[0].id, "sun");
        assert_eq!(model.ignored.len(), 1);
        assert!(model.ignored[0].contains("lights[0]"));
        assert!(model.is_lit());
        assert!(model.environment.is_some());
    }

    #[test]
    fn uninterpreted_environment_is_not_editable_and_keeps_the_unlit_path() {
        let session = session_with(json!([]), json!({"ambient": 0.25, "sky": "dusk"}));
        let model = model(&session);
        assert!(model.environment.is_none());
        assert!(!model.is_lit());
        assert_eq!(model.ignored.len(), 1);
    }

    #[test]
    fn empty_author_config_keeps_the_unlit_path() {
        let session = session_with(json!([]), json!({}));
        let model = model(&session);
        assert!(model.lights.is_empty());
        assert!(!model.is_lit());
        assert!(model.ignored.is_empty());
    }

    #[test]
    fn toggles_only_change_the_target_field() {
        let session = session_with(
            json!([{"id": "sun", "kind": "directional", "intensity": 3.0, "cast_shadow": true}]),
            json!({}),
        );
        let light = model(&session).lights.remove(0);
        let Command::SetLight { id, light: off } = set_light_enabled(&light, false) else {
            panic!("应为 SetLight");
        };
        assert_eq!(id, "sun");
        assert!(!off.enabled);
        assert!(off.cast_shadow);
        assert_eq!(off.intensity, 3.0);

        let Command::SetLight {
            light: no_shadow, ..
        } = set_light_shadow(&light, false)
        else {
            panic!("应为 SetLight");
        };
        assert!(no_shadow.enabled);
        assert!(!no_shadow.cast_shadow);
    }

    #[test]
    fn new_light_ids_avoid_existing_ones() {
        let session = session_with(
            json!([
                {"id": "directional-1", "kind": "directional"},
                {"id": "directional-2", "kind": "directional"}
            ]),
            json!({}),
        );
        let lights = model(&session).lights;
        assert_eq!(
            next_light_id(LightKind::Directional, &lights),
            "directional-3"
        );
        assert_eq!(next_light_id(LightKind::Point, &lights), "point-1");

        let Some(Command::AddLight { light }) =
            add_light(LightKind::Spot, &lights, [0.0, 4.0, 0.0])
        else {
            panic!("应生成 AddLight");
        };
        assert_eq!(light.id, "spot-1");
        assert_eq!(light.position, [0.0, 4.0, 0.0]);
        assert_eq!(light.kind, LightKind::Spot);
    }

    #[test]
    fn environment_edit_keeps_other_fields() {
        let session = session_with(
            json!([]),
            json!({
                "hdri": "env/studio.hdr",
                "background": {"enabled": true, "intensity": 2.0, "rotation_deg": 30.0},
                "lighting": {"enabled": false},
                "exposure": 1.25,
                "tonemap": "reinhard"
            }),
        );
        let model = model(&session);
        let environment = model.environment.expect("环境应可解释");
        let Command::SetEnvironment { environment: next } =
            edit_environment(&environment, |next| next.lighting.enabled = true)
        else {
            panic!("应为 SetEnvironment");
        };
        assert!(next.lighting.enabled);
        assert_eq!(next.hdri.as_deref(), Some("env/studio.hdr"));
        assert_eq!(next.background.intensity, 2.0);
        assert_eq!(next.background.rotation_deg, 30.0);
        assert_eq!(next.exposure, 1.25);
        assert_eq!(next.tonemap, Tonemap::Reinhard);
    }

    #[test]
    fn tonemap_cycles_through_all_three_operators() {
        assert_eq!(next_tonemap(Tonemap::None), Tonemap::Reinhard);
        assert_eq!(next_tonemap(Tonemap::Reinhard), Tonemap::Aces);
        assert_eq!(next_tonemap(Tonemap::Aces), Tonemap::None);
    }
}
