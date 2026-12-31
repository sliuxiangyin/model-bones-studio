//! 数值变换输入框：创建、与模型同步、解析回局部变换。
//!
//! 输入框按四位小数显示，整框回读再写回会把没被碰过的分量从 1.23456 改成 1.2346，
//! 于是「什么都没改的失焦」也会压进一条历史。因此提交时不整框回读：
//! 只有文本相对上次同步变了的分量才算被用户改过，其余分量一律保持模型值。

use glam::{EulerRot, Quat, Vec3};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use stage::scene::Transform;

use super::editor::StageEditor;

const FIELD_PLACEHOLDERS: [&str; 9] = ["0", "0", "0", "0", "0", "0", "1", "1", "1"];

/// 平移与缩放分量「算不算被改」的阈值。
///
/// 必须大于四位小数显示的舍入（5e-5）：否则把输入框里显示的值原样敲回去，
/// 会因为与模型差 4e-5 而被当成改动，凭空压进一条历史。
const VALUE_EPSILON: f32 = 1e-4;
/// 旋转分量（度）的阈值：四位小数显示的舍入是 5e-5 度，0.1 度必须算改动。
const DEGREE_EPSILON: f32 = 1e-4;

impl StageEditor {
    /// 把选中对象的局部变换写进 9 个输入框；没有选中时清空。
    pub fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.fields_dirty {
            return;
        }
        self.fields_dirty = false;
        let selected = self.selected_id().and_then(|id| {
            self.session
                .scene()
                .instance(&id)
                .map(|instance| (id, instance.transform))
        });
        let disabled = !self.selected_editable();
        let texts = match selected {
            Some((id, transform)) => {
                self.fields_owner = Some(id);
                transform_to_texts(&transform)
            }
            None => {
                self.fields_owner = None;
                std::array::from_fn(|_| String::new())
            }
        };
        // 记下这次同步写下的文本：提交时只有文本变了的分量才算被用户改过。
        self.fields_synced = texts.clone();
        for (index, text) in texts.into_iter().enumerate() {
            let Some(input) = self.fields.get(index) else {
                continue;
            };
            input.update(cx, |state, cx| {
                state.set_disabled(disabled, cx);
                state.set_value(text, window, cx);
            });
        }
    }

    /// 读出 9 个输入框当前的文本。
    pub fn field_texts(&self, cx: &App) -> Result<[String; 9], String> {
        let mut texts: [String; 9] = std::array::from_fn(|_| String::new());
        for (index, slot) in texts.iter_mut().enumerate() {
            let input = self
                .fields
                .get(index)
                .ok_or_else(|| "输入框未初始化".to_string())?;
            *slot = input.read(cx).value().to_string();
        }
        Ok(texts)
    }
}

/// 新建无文档场景的首次保存路径输入框，默认 scene.json；回车触发保存。
pub fn build_save_path_input(
    window: &mut Window,
    cx: &mut Context<StageEditor>,
) -> Entity<InputState> {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder("scene.json"));
    input.update(cx, |state, cx| state.set_value("scene.json", window, cx));
    cx.subscribe(
        &input,
        |this: &mut StageEditor, _entity, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.save_scene(cx);
            }
        },
    )
    .detach();
    input
}

/// 创建 9 个输入框；回车或失焦时提交变换。
pub fn build_fields(window: &mut Window, cx: &mut Context<StageEditor>) -> Vec<Entity<InputState>> {
    let mut fields = Vec::with_capacity(9);
    for placeholder in FIELD_PLACEHOLDERS {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        cx.subscribe(
            &input,
            |this: &mut StageEditor, _entity, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit_fields(cx);
                }
            },
        )
        .detach();
        fields.push(input);
    }
    fields
}

/// 局部变换 → 9 个输入框文本：平移、绕 XYZ 欧拉角（度）、缩放。
pub fn transform_to_texts(transform: &Transform) -> [String; 9] {
    let (rx, ry, rz) = transform.rotation.to_euler(EulerRot::XYZ);
    [
        fmt_num(transform.translation.x),
        fmt_num(transform.translation.y),
        fmt_num(transform.translation.z),
        fmt_num(rx.to_degrees()),
        fmt_num(ry.to_degrees()),
        fmt_num(rz.to_degrees()),
        fmt_num(transform.scale.x),
        fmt_num(transform.scale.y),
        fmt_num(transform.scale.z),
    ]
}

/// 最多四位小数，去掉尾零；接近零归零避免 "-0"。
pub fn fmt_num(value: f32) -> String {
    let value = if value.abs() < 5e-5 { 0.0 } else { value };
    let text = format!("{value:.4}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

/// 解析 9 个输入框，只替换用户真正改过的分量。
///
/// `synced` 是上一次同步进输入框的文本：文本没变的分量一律保持模型值，
/// 不参与解析，也不受显示舍入影响；旋转三个分量都没改时四元数原样保留，
/// 不经过欧拉角往返。文本改了但数值没超出阈值的分量同样不算改动。
/// 没有任何分量真正变化时返回 Ok(None)，调用方据此不产生命令与历史。
pub fn resolve_field_change(
    current: &Transform,
    texts: &[String; 9],
    synced: &[String; 9],
) -> Result<Option<Transform>, String> {
    let (rx, ry, rz) = current.rotation.to_euler(EulerRot::XYZ);
    let model = [
        current.translation.x,
        current.translation.y,
        current.translation.z,
        rx.to_degrees(),
        ry.to_degrees(),
        rz.to_degrees(),
        current.scale.x,
        current.scale.y,
        current.scale.z,
    ];
    let mut next = model;
    let mut changed = false;
    let mut rotation_changed = false;
    for index in 0..9 {
        if texts[index] == synced[index] {
            continue;
        }
        let text = texts[index].trim();
        let value: f32 = text
            .parse()
            .map_err(|_| format!("第 {} 个数值无法解析：{text:?}", index + 1))?;
        if !value.is_finite() {
            return Err(format!("第 {} 个数值不是有限值", index + 1));
        }
        let is_rotation = (3..6).contains(&index);
        let epsilon = if is_rotation {
            DEGREE_EPSILON
        } else {
            VALUE_EPSILON
        };
        if (value - model[index]).abs() <= epsilon {
            continue;
        }
        next[index] = value;
        changed = true;
        rotation_changed |= is_rotation;
    }
    if !changed {
        return Ok(None);
    }
    let transform = Transform {
        translation: Vec3::new(next[0], next[1], next[2]),
        rotation: if rotation_changed {
            Quat::from_euler(
                EulerRot::XYZ,
                next[3].to_radians(),
                next[4].to_radians(),
                next[5].to_radians(),
            )
        } else {
            current.rotation
        },
        scale: Vec3::new(next[6], next[7], next[8]),
    };
    transform.validate().map_err(|error| format!("{error:#}"))?;
    Ok(Some(transform.normalized()))
}

// 这里不能用 `use super::*`：父模块的 `use gpui_kit::*` 会把 gpui_macros::test 带进来，
// 盖掉内置的 `#[test]` 并在展开时递归爆栈。
#[cfg(test)]
mod tests {
    use glam::{EulerRot, Quat, Vec3};
    use stage::scene::Transform;

    use super::{resolve_field_change, transform_to_texts};

    fn chair() -> Transform {
        Transform {
            translation: Vec3::new(-1.5, 0.0, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::new(1.23456, 1.23456, 1.23456),
        }
    }

    fn texts_of(transform: &Transform) -> [String; 9] {
        transform_to_texts(transform)
    }

    #[test]
    fn an_untouched_blur_changes_nothing() {
        let current = chair();
        let texts = texts_of(&current);
        assert_eq!(resolve_field_change(&current, &texts, &texts), Ok(None));
    }

    #[test]
    fn a_tenth_of_a_degree_is_a_real_change() {
        let current = chair();
        let synced = texts_of(&current);
        let mut texts = synced.clone();
        texts[3] = "0.1".to_string();
        let next = resolve_field_change(&current, &texts, &synced)
            .expect("解析应成功")
            .expect("0.1 度必须算改动");
        let expected = Quat::from_euler(EulerRot::XYZ, 0.1f32.to_radians(), 0.0, 0.0);
        assert!((next.rotation.dot(expected).abs() - 1.0).abs() <= 1e-6);
        assert_eq!(next.translation, current.translation);
        assert_eq!(next.scale, current.scale);
    }

    #[test]
    fn untouched_components_keep_their_model_values() {
        let current = chair();
        let synced = texts_of(&current);
        assert_eq!(synced[6], "1.2346", "显示按四位小数舍入");
        let mut texts = synced.clone();
        texts[0] = "-2.5".to_string();
        let next = resolve_field_change(&current, &texts, &synced)
            .expect("解析应成功")
            .expect("平移改动必须提交");
        assert_eq!(next.translation, Vec3::new(-2.5, 0.0, 0.0));
        assert_eq!(
            next.scale, current.scale,
            "未改的缩放不得被四位小数回写覆盖"
        );
        assert_eq!(
            next.rotation, current.rotation,
            "未改的旋转不得经过欧拉角往返"
        );
    }

    #[test]
    fn retyping_the_displayed_rounding_is_not_a_change() {
        let current = chair();
        let synced = texts_of(&current);
        let mut texts = synced.clone();
        texts[6] = "1.23460".to_string();
        assert_eq!(resolve_field_change(&current, &texts, &synced), Ok(None));
    }

    #[test]
    fn an_invalid_component_is_reported() {
        let current = chair();
        let synced = texts_of(&current);
        let mut texts = synced.clone();
        texts[1] = "abc".to_string();
        assert!(resolve_field_change(&current, &texts, &synced).is_err());
    }

    #[test]
    fn a_zero_scale_is_rejected() {
        let current = chair();
        let synced = texts_of(&current);
        let mut texts = synced.clone();
        texts[7] = "0".to_string();
        assert!(resolve_field_change(&current, &texts, &synced).is_err());
    }
}
