//! 灯光与环境编辑命令：只改被选中的条目，其余条目（含未解释条目）原样保留。

use anyhow::{Result, anyhow, bail, ensure};
use serde_json::Value;

use crate::scene::{
    EnvironmentDesc, LightDesc, find_editable_light, interpret_environment, interpret_light,
};

use super::{CommandEffect, EditorSession};

impl EditorSession {
    /// 新增一盏灯：入口校验、ID 不与已有已解释灯重复，追加到 lights 末尾。
    pub(super) fn add_light(&mut self, light: LightDesc) -> Result<CommandEffect> {
        light.validate()?;
        ensure!(
            !self
                .lighting_config()
                .lights
                .iter()
                .any(|existing| existing.id == light.id),
            "灯光 {} 已存在，不能重复新增",
            light.id
        );
        let entries = self
            .author
            .lights
            .as_array()
            .ok_or_else(|| anyhow!("lights 不是数组，无法新增灯光 {}", light.id))?;
        let mut next = entries.clone();
        next.push(light.to_json());
        let before = self.scene.clone();
        self.author.lights = Value::Array(next);
        Ok(self.commit("新增灯光", before))
    }

    /// 整体改写一盏灯：目标条目必须完全可解释，命令 ID 与描述 ID 必须一致。
    pub(super) fn set_light(&mut self, id: String, light: LightDesc) -> Result<CommandEffect> {
        light.validate()?;
        ensure!(
            light.id == id,
            "设置灯光时命令 ID「{id}」与灯光描述 ID「{}」不一致",
            light.id
        );
        let (index, _) = find_editable_light(&self.author.lights, &id)?;
        let replacement = light.to_json();
        interpret_light(&replacement)
            .map_err(|reason| anyhow!("灯光 {id} 改写后仍无法解释：{reason}"))?;
        let mut entries = self
            .author
            .lights
            .as_array()
            .cloned()
            .ok_or_else(|| anyhow!("lights 不是数组，无法改写灯光 {id}"))?;
        entries[index] = replacement;
        let before = self.scene.clone();
        self.author.lights = Value::Array(entries);
        Ok(self.commit("设置灯光", before))
    }

    /// 删除一盏完全可解释的灯；未解释条目原样保留，不参与定位。
    pub(super) fn remove_light(&mut self, id: String) -> Result<CommandEffect> {
        let (index, _) = find_editable_light(&self.author.lights, &id)?;
        let mut entries = self
            .author
            .lights
            .as_array()
            .cloned()
            .ok_or_else(|| anyhow!("lights 不是数组，无法删除灯光 {id}"))?;
        entries.remove(index);
        let before = self.scene.clone();
        self.author.lights = Value::Array(entries);
        Ok(self.commit("删除灯光", before))
    }

    /// 整体替换环境：仅当前环境可解释（含空对象）时允许，未解释时拒绝改写。
    pub(super) fn set_environment(
        &mut self,
        environment: EnvironmentDesc,
    ) -> Result<CommandEffect> {
        environment.validate()?;
        if let Err(reason) = interpret_environment(&self.author.environment) {
            bail!("当前 environment 含未解释内容（{reason}），拒绝改写：未解释配置必须原样保留");
        }
        let before = self.scene.clone();
        self.author.environment = environment.to_json();
        Ok(self.commit("设置环境", before))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;

    use super::*;
    use crate::{
        editor::{AuthorConfig, Command, Mode, SceneContents},
        scene::{LightKind, Scene},
    };

    fn author(lights: Value, environment: Value) -> AuthorConfig {
        AuthorConfig {
            lights,
            environment,
            cameras: Value::Array(Vec::new()),
            default_camera: Value::Null,
        }
    }

    fn session_with(author: AuthorConfig) -> EditorSession {
        let mut session = EditorSession::new(Mode::Edit);
        let contents = SceneContents {
            document_path: PathBuf::from("lighting-test.json"),
            scene: Scene::new(),
            assets: Vec::new(),
            author,
            default_camera: None,
        };
        session
            .apply(Command::OpenScene {
                contents: Box::new(contents),
            })
            .unwrap();
        session
    }

    fn light(id: &str, kind: LightKind) -> LightDesc {
        LightDesc::new(id, kind).unwrap()
    }

    #[test]
    fn add_light_appends_preserving_uninterpreted_and_undoes() {
        let raw = json!([
            {"id": "key", "type": "directional", "intensity": 1.5},
            {"id": "fill", "kind": "point"}
        ]);
        let original = raw.clone();
        let mut session = session_with(author(raw, json!({})));
        let sun = light("sun", LightKind::Directional);
        let effect = session
            .apply(Command::AddLight { light: sun.clone() })
            .unwrap();
        assert!(effect.model_changed && effect.history_pushed);
        let entries = session.author().lights.as_array().unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0], original[0], "未解释条目必须原样保留");
        assert_eq!(entries[1], original[1], "已解释条目也不得被规范化改写");
        assert_eq!(entries[2], sun.to_json());
        let config = session.lighting_config();
        assert_eq!(
            config
                .lights
                .iter()
                .map(|l| l.id.as_str())
                .collect::<Vec<_>>(),
            vec!["fill", "sun"]
        );
        assert_eq!(config.ignored.len(), 1);

        session.apply(Command::Undo).unwrap();
        assert_eq!(session.author().lights, original);
        session.apply(Command::Redo).unwrap();
        assert_eq!(
            session.author().lights.as_array().unwrap()[2],
            sun.to_json()
        );
    }

    #[test]
    fn add_light_rejects_duplicate_interpreted_id_and_invalid_light() {
        let raw = json!([
            {"id": "key", "type": "directional"},
            {"id": "fill", "kind": "point"}
        ]);
        let mut session = session_with(author(raw.clone(), json!({})));
        let error = session
            .apply(Command::AddLight {
                light: light("fill", LightKind::Spot),
            })
            .unwrap_err();
        assert!(format!("{error:#}").contains("已存在"), "{error:#}");
        assert_eq!(session.author().lights, raw);
        assert_eq!(session.history().undo_len(), 0);

        let mut invalid = light("bad", LightKind::Point);
        invalid.range = 0.0;
        let error = session
            .apply(Command::AddLight { light: invalid })
            .unwrap_err();
        assert!(format!("{error:#}").contains("范围"), "{error:#}");
        assert_eq!(session.author().lights, raw);
        assert_eq!(session.history().undo_len(), 0);
    }

    #[test]
    fn add_light_accepts_id_of_uninterpreted_entry_without_rewriting_it() {
        let raw = json!([{"id": "key", "type": "directional"}]);
        let mut session = session_with(author(raw.clone(), json!({})));
        let key = light("key", LightKind::Point);
        session
            .apply(Command::AddLight { light: key.clone() })
            .unwrap();
        let entries = session.author().lights.as_array().unwrap();
        assert_eq!(entries[0], raw[0]);
        assert_eq!(entries[1], key.to_json());
    }

    #[test]
    fn set_light_rejects_uninterpreted_mismatch_and_rewrites_only_target() {
        let raw = json!([
            {"id": "key", "type": "directional"},
            {"id": "fill", "kind": "point"},
            {"id": "sun", "kind": "directional"}
        ]);
        let original = raw.clone();
        let mut session = session_with(author(raw.clone(), json!({})));

        let error = session
            .apply(Command::SetLight {
                id: "key".to_string(),
                light: light("key", LightKind::Point),
            })
            .unwrap_err();
        assert!(format!("{error:#}").contains("未解释"), "{error:#}");

        let error = session
            .apply(Command::SetLight {
                id: "fill".to_string(),
                light: light("other", LightKind::Point),
            })
            .unwrap_err();
        assert!(format!("{error:#}").contains("不一致"), "{error:#}");
        assert_eq!(session.author().lights, original);
        assert_eq!(session.history().undo_len(), 0);

        let mut updated = light("fill", LightKind::Spot);
        updated.intensity = 2.5;
        session
            .apply(Command::SetLight {
                id: "fill".to_string(),
                light: updated.clone(),
            })
            .unwrap();
        let entries = session.author().lights.as_array().unwrap();
        assert_eq!(entries[0], original[0]);
        assert_eq!(entries[1], updated.to_json());
        assert_eq!(entries[2], original[2]);

        session.apply(Command::Undo).unwrap();
        assert_eq!(session.author().lights, original);
        session.apply(Command::Redo).unwrap();
        assert_eq!(
            session.author().lights.as_array().unwrap()[1],
            updated.to_json()
        );
    }

    #[test]
    fn remove_light_preserves_others_and_rejects_uninterpreted() {
        let raw = json!([
            {"id": "key", "type": "directional"},
            {"id": "fill", "kind": "point"},
            {"id": "sun", "kind": "directional"}
        ]);
        let original = raw.clone();
        let mut session = session_with(author(raw.clone(), json!({})));

        let error = session
            .apply(Command::RemoveLight {
                id: "key".to_string(),
            })
            .unwrap_err();
        assert!(format!("{error:#}").contains("未解释"), "{error:#}");
        let error = session
            .apply(Command::RemoveLight {
                id: "missing".to_string(),
            })
            .unwrap_err();
        assert!(format!("{error:#}").contains("不存在"), "{error:#}");
        assert_eq!(session.author().lights, original);
        assert_eq!(session.history().undo_len(), 0);

        session
            .apply(Command::RemoveLight {
                id: "fill".to_string(),
            })
            .unwrap();
        let entries = session.author().lights.as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0], original[0]);
        assert_eq!(entries[1], original[2]);

        session.apply(Command::Undo).unwrap();
        assert_eq!(session.author().lights, original);
        session.apply(Command::Redo).unwrap();
        assert_eq!(session.author().lights.as_array().unwrap().len(), 2);
    }

    #[test]
    fn set_environment_rejects_uninterpreted_and_accepts_empty_object() {
        let old_env = json!({"ambient": 0.25, "sky": "dusk"});
        let mut session = session_with(author(json!([]), old_env.clone()));
        let mut next = EnvironmentDesc::default();
        next.hdri = Some("env/studio.hdr".to_string());
        next.background.enabled = true;
        let error = session
            .apply(Command::SetEnvironment {
                environment: next.clone(),
            })
            .unwrap_err();
        assert!(format!("{error:#}").contains("未解释"), "{error:#}");
        assert_eq!(session.author().environment, old_env);
        assert_eq!(session.history().undo_len(), 0);

        let mut session = session_with(author(json!([]), json!({})));
        let mut invalid = EnvironmentDesc::default();
        invalid.exposure = 0.0;
        let error = session
            .apply(Command::SetEnvironment {
                environment: invalid,
            })
            .unwrap_err();
        assert!(format!("{error:#}").contains("曝光"), "{error:#}");

        session
            .apply(Command::SetEnvironment {
                environment: next.clone(),
            })
            .unwrap();
        assert_eq!(session.author().environment, next.to_json());
        assert_eq!(session.lighting_config().environment, Some(next.clone()));

        session.apply(Command::Undo).unwrap();
        assert_eq!(session.author().environment, json!({}));
        session.apply(Command::Redo).unwrap();
        assert_eq!(session.author().environment, next.to_json());
    }

    #[test]
    fn lighting_edits_are_rejected_in_run_mode_with_readable_reason() {
        let raw = json!([{"id": "fill", "kind": "point"}]);
        let mut session = session_with(author(raw.clone(), json!({})));
        session.set_mode(Mode::Run);
        let error = session
            .apply(Command::AddLight {
                light: light("sun", LightKind::Directional),
            })
            .unwrap_err();
        let text = format!("{error:#}");
        assert!(text.contains("运行模式拒绝执行编辑命令"), "{text}");
        assert!(text.contains("新增灯光"), "{text}");
        let error = session
            .apply(Command::SetEnvironment {
                environment: EnvironmentDesc::default(),
            })
            .unwrap_err();
        assert!(format!("{error:#}").contains("设置环境"));
        assert_eq!(session.author().lights, raw);
        assert_eq!(session.history().undo_len(), 0);
    }
}
