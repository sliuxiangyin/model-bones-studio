//! UI 步进脚本：界面专属动作自解析，命令类语法复用编辑层 `parse_script`。
//!
//! 行首加 `!` 表示这一步必须失败（非法输入、权限拒绝等负例），与编辑层脚本的
//! `!` 语义一致；实际成功反而算整份脚本失败。非界面动词的行原样交给编辑层解析，
//! 保留它自己的 `!` 语义。
//!
//! `focus` / `blur` / `type` / `keyevent` / `click` / `drag-real` 派发 GPUI 平台事件，
//! 走真实的命中测试与事件派发链路；`key` / `drag` / `field` 仍然直接调用界面处理函数，
//! 作为既有取证步骤的回归基线。

use std::path::PathBuf;

use stage::editor::{ScriptLine, TransformKind, TransformSpace, parse_script};

/// 一条界面脚本动作。
#[derive(Debug, Clone)]
pub enum UiVerb {
    Drag {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
    },
    /// 真实鼠标拖动：派发平台事件，不直接调用指针处理函数。
    ///
    /// `hold` 为真时只按下并移动、不抬起，用来在拖动途中插入取消（Esc）验证。
    DragReal {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        hold: bool,
    },
    /// 真实鼠标抬起：视口局部逻辑坐标，配合 `drag-real ... hold` 收尾。
    MouseUp {
        x: f32,
        y: f32,
    },
    Key(String),
    /// 真实键盘事件：派发平台事件，不直接调用 `handle_key`。
    KeyEvent(String),
    Tool(TransformKind),
    Space(TransformSpace),
    /// 写入检查器第 `index` 个数值输入框（1 起）并走 `commit_fields` 提交。
    Field {
        index: usize,
        value: String,
    },
    /// 真实焦点迁移：把焦点交给第 `index` 个输入框（1 起）。
    Focus {
        index: usize,
    },
    /// 真实焦点迁移：把焦点交回根视图，被聚焦的输入框因此发出 Blur。
    Blur,
    /// 真实键入：清空后逐字符派发键盘事件，再派发回车。
    Type {
        index: usize,
        value: String,
    },
    /// 真实鼠标点击：按实测矩形命中控件。
    Click(String),
    /// 真实滚轮事件：在控件实测矩形中心派发像素滚动（dy 为负向下滚）。
    Scroll {
        id: String,
        dy: f32,
    },
    /// 写入无文档场景的首次保存路径输入框。
    Path(String),
    /// 真实键入到机位表单输入框：`typecam <id|target|fov|near|far> [值]`。
    Typecam {
        key: String,
        value: String,
    },
    /// 最小化窗口（P5.3 最小化后恢复验证）。
    Minimize,
    /// 恢复并激活窗口。
    Restore,
    Resize {
        w: f32,
        h: f32,
    },
    Quit,
    /// 这一步必须失败。
    ExpectFail(Box<UiVerb>),
    /// 交给 `stage::editor::run_script` 执行的命令/断言行（pick/select/mode/note…）。
    Stage(ScriptLine),
}

/// 界面专属动词的表头；不在表里的行交给编辑层脚本解析。
const UI_HEADS: [&str; 19] = [
    "drag",
    "drag-real",
    "mouse-up",
    "key",
    "keyevent",
    "tool",
    "space",
    "field",
    "focus",
    "blur",
    "type",
    "click",
    "scroll",
    "path",
    "typecam",
    "minimize",
    "restore",
    "resize",
    "quit",
];

impl UiVerb {
    pub fn label(&self) -> String {
        match self {
            UiVerb::Drag { x0, y0, x1, y1 } => format!("drag {x0},{y0},{x1},{y1}"),
            UiVerb::DragReal {
                x0,
                y0,
                x1,
                y1,
                hold,
            } => {
                if *hold {
                    format!("drag-real {x0},{y0},{x1},{y1} hold")
                } else {
                    format!("drag-real {x0},{y0},{x1},{y1}")
                }
            }
            UiVerb::MouseUp { x, y } => format!("mouse-up {x},{y}"),
            UiVerb::Key(key) => format!("key {key}"),
            UiVerb::KeyEvent(key) => format!("keyevent {key}"),
            UiVerb::Tool(kind) => format!("tool {}", tool_name(*kind)),
            UiVerb::Space(space) => format!("space {}", space_name(*space)),
            UiVerb::Field { index, value } => format!("field {index} {value}"),
            UiVerb::Focus { index } => format!("focus {index}"),
            UiVerb::Blur => "blur".into(),
            UiVerb::Type { index, value } => format!("type {index} {value}"),
            UiVerb::Click(id) => format!("click {id}"),
            UiVerb::Scroll { id, dy } => format!("scroll {id} {dy}"),
            UiVerb::Path(path) => format!("path {path}"),
            UiVerb::Typecam { key, value } => {
                if value.is_empty() {
                    format!("typecam {key}")
                } else {
                    format!("typecam {key} {value}")
                }
            }
            UiVerb::Minimize => "minimize".into(),
            UiVerb::Restore => "restore".into(),
            UiVerb::Resize { w, h } => format!("resize {w}x{h}"),
            UiVerb::Quit => "quit".into(),
            UiVerb::ExpectFail(inner) => format!("!{}", inner.label()),
            UiVerb::Stage(line) => format!("stage[{}] {}", line.line, line.source),
        }
    }
}

pub fn tool_name(kind: TransformKind) -> &'static str {
    match kind {
        TransformKind::Translate => "translate",
        TransformKind::Rotate => "rotate",
        TransformKind::Scale => "scale",
    }
}

pub fn space_name(space: TransformSpace) -> &'static str {
    match space {
        TransformSpace::World => "world",
        TransformSpace::Local => "local",
    }
}

/// 步进执行状态：每步执行完写 ready，等到 go 才进入下一步。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    Idle,
    Ready,
    /// 这一步已排进窗口的延迟队列，等待在视图更新之外执行。
    Running(usize),
    WaitPaint(usize),
    WaitGo(usize),
    Done,
}

#[derive(Debug)]
pub struct ScriptRunner {
    pub actions: Vec<UiVerb>,
    pub dir: PathBuf,
    pub next: usize,
    pub state: RunState,
}

/// 解析整份 UI 脚本；空行与 `#` 注释忽略。
pub fn parse_ui_script(text: &str) -> Result<Vec<UiVerb>, String> {
    let mut out = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let (reject, body) = match trimmed.strip_prefix('!') {
            Some(rest) => (true, rest.trim()),
            None => (false, trimmed),
        };
        let (head, _) = split_head(body);
        if !UI_HEADS.contains(&head) {
            // 编辑层脚本行：连同原始 `!` 一起交给它解析。
            let mut lines =
                parse_script(trimmed).map_err(|error| format!("第 {line} 行：{error:#}"))?;
            if lines.len() != 1 {
                return Err(format!("第 {line} 行：一行只能写一条动作"));
            }
            out.push(UiVerb::Stage(lines.remove(0)));
            continue;
        }
        let verb = parse_ui_verb(body, line)?;
        if reject {
            if matches!(verb, UiVerb::Quit) {
                return Err(format!("第 {line} 行：quit 不能标记为必须失败"));
            }
            out.push(UiVerb::ExpectFail(Box::new(verb)));
        } else {
            out.push(verb);
        }
    }
    Ok(out)
}

/// 解析一条界面专属动词。
fn parse_ui_verb(body: &str, line: usize) -> Result<UiVerb, String> {
    let (head, rest) = split_head(body);
    let verb = match head {
        "drag" | "drag-real" => {
            let (values, tail) = split_head(rest);
            let v = numbers::<4>(values, line)?;
            let hold = match tail {
                "" => false,
                "hold" => true,
                other => {
                    return Err(format!(
                        "第 {line} 行：{head} 只接受可选的 hold，收到 {other:?}"
                    ));
                }
            };
            if head == "drag" {
                if hold {
                    return Err(format!("第 {line} 行：hold 只能用于 drag-real"));
                }
                UiVerb::Drag {
                    x0: v[0],
                    y0: v[1],
                    x1: v[2],
                    y1: v[3],
                }
            } else {
                UiVerb::DragReal {
                    x0: v[0],
                    y0: v[1],
                    x1: v[2],
                    y1: v[3],
                    hold,
                }
            }
        }
        "mouse-up" => {
            let v = numbers::<2>(rest, line)?;
            UiVerb::MouseUp { x: v[0], y: v[1] }
        }
        "key" | "keyevent" => {
            if rest.is_empty() {
                return Err(format!("第 {line} 行：{head} 缺少键名"));
            }
            if head == "key" {
                UiVerb::Key(rest.to_string())
            } else {
                UiVerb::KeyEvent(rest.to_string())
            }
        }
        "field" | "type" => {
            let (index, value) = parse_indexed_value(rest, line, head)?;
            if head == "field" {
                UiVerb::Field { index, value }
            } else {
                UiVerb::Type { index, value }
            }
        }
        "focus" => UiVerb::Focus {
            index: parse_field_index(rest, line, "focus")?,
        },
        "blur" => {
            if !rest.is_empty() {
                return Err(format!("第 {line} 行：blur 不接受参数"));
            }
            UiVerb::Blur
        }
        "click" => {
            if rest.is_empty() {
                return Err(format!("第 {line} 行：click 缺少控件 ID"));
            }
            UiVerb::Click(rest.to_string())
        }
        "scroll" => {
            let (id, dy_text) = split_head(rest);
            if id.is_empty() || dy_text.is_empty() {
                return Err(format!("第 {line} 行：scroll 需要 <控件 ID> <像素增量>"));
            }
            let value: f32 = dy_text
                .parse()
                .map_err(|_| format!("第 {line} 行：scroll 增量无法解析：{dy_text:?}"))?;
            if !value.is_finite() || value == 0.0 {
                return Err(format!("第 {line} 行：scroll 增量必须是非零有限数值"));
            }
            UiVerb::Scroll {
                id: id.to_string(),
                dy: value,
            }
        }
        "path" => {
            if rest.is_empty() {
                return Err(format!("第 {line} 行：path 缺少保存路径"));
            }
            UiVerb::Path(rest.to_string())
        }
        "tool" => UiVerb::Tool(match rest {
            "translate" => TransformKind::Translate,
            "rotate" => TransformKind::Rotate,
            "scale" => TransformKind::Scale,
            other => return Err(format!("第 {line} 行：未知工具 {other:?}")),
        }),
        "space" => UiVerb::Space(match rest {
            "world" => TransformSpace::World,
            "local" => TransformSpace::Local,
            other => return Err(format!("第 {line} 行：未知空间 {other:?}")),
        }),
        "typecam" => {
            let (key, value) = split_head(rest);
            if !matches!(key, "id" | "target" | "fov" | "near" | "far") {
                return Err(format!(
                    "第 {line} 行：typecam 只接受 id/target/fov/near/far，收到 {key:?}"
                ));
            }
            UiVerb::Typecam {
                key: key.to_string(),
                value: value.to_string(),
            }
        }
        "minimize" => {
            if !rest.is_empty() {
                return Err(format!("第 {line} 行：minimize 不接受参数"));
            }
            UiVerb::Minimize
        }
        "restore" => {
            if !rest.is_empty() {
                return Err(format!("第 {line} 行：restore 不接受参数"));
            }
            UiVerb::Restore
        }
        "resize" => {
            let v = numbers::<2>(rest, line)?;
            if v[0] < 320.0 || v[1] < 240.0 {
                return Err(format!("第 {line} 行：resize 尺寸过小"));
            }
            UiVerb::Resize { w: v[0], h: v[1] }
        }
        "quit" => {
            if !rest.is_empty() {
                return Err(format!("第 {line} 行：quit 不接受参数"));
            }
            UiVerb::Quit
        }
        other => return Err(format!("第 {line} 行：未知界面动词 {other:?}")),
    };
    Ok(verb)
}

fn parse_field_index(rest: &str, line: usize, head: &str) -> Result<usize, String> {
    let index: usize = rest
        .trim()
        .parse()
        .map_err(|_| format!("第 {line} 行：{head} 需要 1-9 的输入框序号，收到 {rest:?}"))?;
    if !(1..=9).contains(&index) {
        return Err(format!(
            "第 {line} 行：{head} 序号必须在 1-9 之间，收到 {index}"
        ));
    }
    Ok(index)
}

fn parse_indexed_value(rest: &str, line: usize, head: &str) -> Result<(usize, String), String> {
    let (index_text, value) = split_head(rest);
    let index = parse_field_index(index_text, line, head)?;
    if value.is_empty() {
        return Err(format!("第 {line} 行：{head} 缺少取值"));
    }
    Ok((index, value.to_string()))
}

fn split_head(body: &str) -> (&str, &str) {
    match body.split_once(char::is_whitespace) {
        Some((head, rest)) => (head, rest.trim()),
        None => (body, ""),
    }
}

fn numbers<const N: usize>(value: &str, line: usize) -> Result<[f32; N], String> {
    let parts: Vec<&str> = value.split(',').map(str::trim).collect();
    if parts.len() != N {
        return Err(format!(
            "第 {line} 行：需要 {N} 个逗号分隔数值，收到 {} 个：{value:?}",
            parts.len()
        ));
    }
    let mut out = [0.0f32; N];
    for (index, part) in parts.iter().enumerate() {
        out[index] = part
            .parse()
            .map_err(|_| format!("第 {line} 行：第 {} 个数值无法解析：{part:?}", index + 1))?;
    }
    Ok(out)
}
