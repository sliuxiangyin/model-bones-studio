# UI 样式规范（gpui-kit 1.0）— 项目固定标注

**规范版本：1.4（2026-12-21）**。为检查身体分界，光照下拉右侧增加图层图标与「分区」开关，和固定视角共用按钮样式。默认关闭，换模型重置。仅对主体网格显示精分区，左右对应区域同色，15 区共 9 色。色块优先于权重着色，保留区域隐藏和短时高亮。关闭恢复原有显示，不修改光照偏好、标注或权重。

**1.3（2026-12-21）**。区域眼睛增加与对象列表一致的右键独显操作。检查器增加身体区域显隐入口，复用对象树样式，保留 1.1 的字号与颜色规范。文件名和 gpui-kit 依赖版本不变。

**状态：** 冻结。后续所有界面改动以此为准，不得回退到散落的手写 `rgb()` 魔法数。

## 1. 版本与技术栈

- 依赖：`prototype/gpui_viewport_check/Cargo.toml` 固定 `gpui-kit = "1.0.0"`（2026-12-14 发布）。
- 语言/工具链：Rust 1.100.0（`rust-toolchain.toml`），edition 2024。
- `gpui-kit` 是门面 crate：`gpui_kit::*` 是 GPUI 核心，`gpui_kit::component::*` 是带样式组件库与主题，`gpui_kit::assets::Assets` 是图标资源。
- 入口写法（已固定）：`application().with_assets(assets::Assets).run(|cx| { init(cx); ... })`。

## 2. 主题模式（必须固定）

- Studio 整个界面是**暗色工作区**，入口在 `init(cx)` 后显式切 Dark：

  ```rust
  use gpui_kit::component::{Theme, ThemeMode};
  init(cx);
  Theme::change(ThemeMode::Dark, None, cx);
  ```

- `init(cx)` 默认是 Light，若不切换，下面的语义色 mismatch 会让面板跟视窗明暗不一致。

## 3. 颜色：只用语义 token，不写死 `rgb()`

访问方式：`cx.theme().colors.<token>`（trait `ActiveTheme` 由 `gpui_kit::*` 引入）。`theme()` 也可取 `.font_size`、`.radius`、`.mono_font_family` 等。

| 用途 | token | 说明 |
| --- | --- | --- |
| 页面/面板底色 | `background` | 最底层背景 |
| 卡片/分组底 | `popover`（`Theme` 解引用到 `ThemeColor`，无 `surface` 字段） | 比背景高一级的表面；`group_box` 也可 |
| 主文字 | `foreground` | 正文、标题 |
| 次要文字 | `muted_foreground` | 说明、单位、提示 |
| 边框/分隔线 | `border` | 卡片描边、分割线 |
| 强调/选中 | `accent` / `accent_foreground` | 选中态、焦点 |
| 主按钮/主状态 | `primary` / `primary_foreground` | 主操作、通过态 |
| 成功 | `success` / `success_foreground` | pass、完成 |
| 警告 | `warning` / `warning_foreground` | warning、draft 提醒 |
| 危险 | `danger` / `danger_foreground` | error、失败 |
| 输入/控件底 | `input` | 输入控件背景 |

**例外（不算违规、需注释说明）：** 3D 视窗里 CPU 叠加的地标/骨骼颜色（琥珀/蓝/粉/银）是数据语义色，与 UI 主题无关，保留 `rgb()`；SVG 罗盘单色遮罩的 `text_color` 同理。

## 4. 间距（spacing）

统一用 gpui 的 4px 阶梯，不用任意 `px()`：
- `gap_1` / `p_1` = 4px（紧凑行内）
- `gap_2` / `p_2` = 8px（控件内）
- `gap_3` / `p_3` = 12px（卡片内边距）
- `gap_4` / `p_4` = 16px（区块之间）

面板左右外边距用 `p_3`，卡片间距 `gap_2`，标题与内容 `gap_1`。

## 5. 圆角（radius）

- 卡片/分组：`rounded_lg`（跟随 `theme.radius_lg`）。
- 徽章/小标签：`rounded_md`。
- 药丸/圆点：`rounded_full`（用 `theme.radius_full()`，主题为 0 时自动方化）。
- 不写死 `rounded(px(8.))`。

## 6. 字体与用色（1.1）

以下为暗色工作区的**逻辑像素**。系统 DPI 由 GPUI 统一处理，不对字号额外乘缩放因子。检查器和标注面板共用 [palette::text](../prototype/gpui_viewport_check/src/ui/palette.rs) 和 [panel_title / panel_heading](../prototype/gpui_viewport_check/src/ui/widgets.rs)。正文用主题字体，计数和对齐数值用主题等宽字体。颜色值只用于设计核对，业务代码使用对应语义函数。

| 固定位置 / 示例 | 字号 | 字重 | 前景色（palette） |
| --- | ---: | --- | --- |
| 面板标题：检查器、标注、左手·局部标注 | 13 / TITLE | Bold 700 | fg · #E6E8EC |
| 区块标题：视角、自动识别、自动绑定；折叠组标题：主体、眼球等 | 12 / ROW | Semibold 600 | muted · #9AA1AD |
| 树根、选中 Tab | 12 / ROW | Semibold 600 | fg |
| 对象名、选择器条目、普通树行 | 12 / ROW | Regular 400 | fg，隐藏或禁用用 muted |
| 面板底栏取消 / 保存 | 12 / ROW | 400 / 600 | 取消用 fg；保存用 fg 浅底、panel 深色字 |
| 识别按钮、框选、特写工具、行内确认 | 11 / DETAIL | Regular 400 | fg；禁用用 muted |
| 说明、单位、次级标签、识别状态、手部提示、次级骨骼行 | 11 / DETAIL | Regular 400 | muted；可操作正文用 fg |
| 对象数、形态数、组计数与未找到 | 10 / COUNT | Regular 400 | muted，数字等宽 |
| 状态异常（不改变所在位置字号） | 随行 | 随行 | 待调整 / 待确认用 warning #E0A640；失败用 danger #E06A6A；通过徽章用 success #4FB67A |

- 面板底色 panel #252830，卡片 card #2A2D35，边框 border #3A3E48。选中用 accent #4F8FF7；强调底上的文字用 accent_fg。常态「已识别」仅作辅助信息，不整行染绿。异常同时写明原因，不能只依赖颜色。
- 正文行高为字号的 1.5 倍，说明行高 1.4 倍。计数靠右，长对象名截断，不通过放大字号区分层次。按钮需明确指定组件尺寸和字号，图标大小与文字字号独立。
- 标注收起按钮放在视口右边缘、罗盘下方，距视口上沿 152 逻辑像素，26 × 28。高度不足时向上限位，绘制与原生窗口命中区共用同一矩形。× 只收起面板，切换模式不弹二次确认，保存与取消固定在底部。

> 1.0 历史口径：16px 为主题正文基准，次级文字用 text_sm / text_xs。1.1 起密集面板以本表为准，不使用相对字号覆盖固定层级。其他界面沿用主题基准。

## 7. 信息层级（INSPECTOR 面板固定结构）

从上到下固定为（每段独立卡片：surface 底 + border 描边 + p_3 + gap_2）：

1. **检查器** — 面板标题（加粗 foreground）
2. **视角** — 罗盘、固定视角开关、轴向按钮
3. **对象｜骨骼｜区域** — 三个列表共用同一张卡片，单行显示，不加宽检查器，顶部胶囊（Pill）Tab 切换；卡片顺序固定为 视角 → Tab → 关节点候选 → 骨架 → 蒙皮 → 姿态
   - TabBar：胶囊风格——选中项描边（`border`）+ 深底（card2 `#22252c`）+ 前景色加粗；未选中透明、悬停浅色底。计数放 Tab 上（10px 等宽 + 15% muted 圆角底）：对象 Tab 显示对象数，骨骼 Tab 显示「骨数·控制数」，随数据实时刷新。
   - **对象** 内容：对象树：GLB 根（`nren-12 角色 GLB`，带对象数）→ 各部件（行尾眼睛开关显隐）→ 「形态键」节点（仅含形态键的部件出现，行尾显示键数）→ 全部形态键 + 顶部搜索框
     - 层级缩进 16px / 层，行高 24；折叠/展开用 ChevronRight/ChevronDown 图标，叶子行留等宽占位，避免文字跳动。
     - 形态键行尾只显示数值（`font_family(mono)`，非 0 用 `primary`）；滑块非常驻，右键「编辑」或左键点行才在行下方内联展开滑动框（范围 0–1、步进 0.01、可归零）。
     - 旧「场景集合」列表与底部常驻「形态键 · BlendShape」卡片已并入本卡，不再单独存在。
   - **骨骼** 内容：提示行 + 搜索框（匹配/总数）+ 骨骼树（选择高亮 + 权重热力图、眼睛切换显隐、折叠/展开）+ 变形/控制图例。
   - **区域** 内容沿用对象树行高、层级、悬停、眼睛按钮及隐藏文字样式。Tab 与可折叠根节点均显示实际区域数。根眼睛全显或全隐，区域眼睛左键单独切换，右键或 Shift + 左键独显，再次对同一区域操作恢复。点击可见区域名称临时高亮 1 秒。独立对象显隐继续生效。
   - 三个列表各自保留滚动句柄（`scene_scroll` / `bone_scroll` / `region_scroll`），切换 Tab 不重置滚动位置；当前 Tab 存 `StudioPrototype.inspector_tab`，切换 编辑/姿态 模式后保持上次选择。
   - 姿态模式右面板只显示「视角 + 姿态 + 探针状态」，不渲染该 Tab 卡片。
4. **关节点候选** — 候选点数量、颜色图例、确认提示
5. **骨架 / 蒙皮 / 姿态** — 检查结果，pass/warning/draft 用语义色徽章区分

规则：
- 区块标题统一采用第 6 节的 12px 半粗次要色；标题与内容 `gap_1`。
- 状态徽章：pass=`success`，warning/draft=`warning`，error=`danger`，用 `accent`/`primary` 表示选中。
- 数值列用等宽字体右对齐；正负/偏差用 `muted_foreground`，超标值用 `warning`。
- 图例色块保留数据语义色（琥珀/蓝/粉/银），旁边文字用 `foreground`。

## 8. 禁止事项

- 新增 UI 元素不得写 `rgb(0xHHHHHH)` 硬编码颜色（视窗叠加数据与 SVG 遮罩除外，需注释）。
- 不得绕过语义 token 直接设 `bg`/`text_color` 为字面值。
- 不得使用 1px/3px/7px 等非阶梯间距。
- 变更本规范需同步更新本文档与 workspace `MEMORY.md`，并按语义色重新截图验证。

## 9. 验证

- 改动后必须：`cargo check --locked` + `cargo test --locked` + `cargo run --locked -- --check`（33/33）+ 三份 artifacts SHA256 不变。
- GUI 截图确认：面板底色/文字/徽章与主题一致，无低对比度文字，信息未溢出。
