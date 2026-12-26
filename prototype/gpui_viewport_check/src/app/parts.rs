//! 部件改派与标注共用保存边界，编辑时不写 sidecar、不触发重载。
use super::*;
use model_core::face::parts::{PartClassification, PartKind};
use std::{collections::HashMap, path::PathBuf};

type Key = (String, usize);
type Manual = Vec<(String, usize, PartKind)>;

pub(crate) struct PartSavePlan {
    path: PathBuf,
    signature: String,
    body: Option<Vec<Key>>,
    after: Manual,
}

impl PartSavePlan {
    /// The renderer can hold the original picker path, while the UI holds a
    /// canonical Windows path. Fail closed if either file cannot be resolved.
    pub(crate) fn validate_model(&self, model: &std::path::Path) -> anyhow::Result<()> {
        use anyhow::Context as _;
        let original = self.path.canonicalize().context("无法定位标注对应的模型")?;
        let current = model.canonicalize().context("无法定位当前模型")?;
        anyhow::ensure!(original == current, "模型已切换，取消写入");
        Ok(())
    }

    pub(crate) fn write(&self, model: &std::path::Path, old: &str) -> anyhow::Result<String> {
        let mut signature = old.to_owned();
        if let Some(keys) = &self.body {
            let loaded = crate::loader::load_glb(model)?;
            anyhow::ensure!(loaded.part_signature == self.signature, "部件几何已变化");
            let mut points = Vec::new();
            for part in &loaded.parts {
                if keys
                    .iter()
                    .any(|k| k.0 == part.node && k.1 == part.primitive)
                {
                    for v in
                        &loaded.vertices[part.vertex_start..part.vertex_start + part.vertex_count]
                    {
                        let [x, z, ny] = v.position;
                        points.push(glam::Vec3::new(x, -ny, z));
                    }
                }
            }
            anyhow::ensure!(!points.is_empty(), "请至少保留一个主体网格");
            signature = crate::loader::body_annotation_signature(&points);
        }
        crate::loader::write_part_classifications(model, &self.signature, &self.after)?;
        Ok(signature)
    }
}

fn manual_list(entries: &[PartClassification], pending: &HashMap<Key, PartKind>) -> Manual {
    entries
        .iter()
        .filter_map(|c| {
            let key = (c.node.clone(), c.primitive);
            let kind = pending
                .get(&key)
                .copied()
                .or_else(|| c.manual.then_some(c.kind))?;
            Some((key.0, key.1, kind))
        })
        .collect()
}

pub(crate) struct PartEntry {
    pub(crate) node_id: usize,
    pub(crate) name: String,
    segments: Vec<Key>,
    kinds: Vec<PartKind>,
    pub(crate) kind: PartKind,
    pub(crate) confirmed: bool,
    pub(crate) manual: bool,
    pub(crate) shared: bool,
}

impl PartEntry {
    fn from_class(
        node_id: usize,
        c: &PartClassification,
        pending: &HashMap<Key, PartKind>,
    ) -> Self {
        let key = (c.node.clone(), c.primitive);
        let choice = pending.get(&key).copied();
        let kind = choice.unwrap_or_else(|| match (c.kind, c.bone.as_deref()) {
            (PartKind::Eyeball, Some("eye_l")) => PartKind::EyeLeft,
            (PartKind::Eyeball, Some("eye_r")) => PartKind::EyeRight,
            _ => c.kind,
        });
        Self {
            segments: vec![key],
            kinds: vec![kind],
            node_id,
            name: c.node.clone(),
            kind,
            confirmed: choice.is_some() || c.confirmed,
            manual: choice.is_some() || c.manual,
            shared: c.kind.is_eye() && c.bone.is_none(),
        }
    }

    pub(crate) fn matches(&self, target: PartKind) -> bool {
        self.kinds.iter().any(|&kind| {
            kind == target
                || (kind == PartKind::Eyeball && target.is_eye())
                || (kind == PartKind::Teeth
                    && matches!(target, PartKind::TeethUpper | PartKind::TeethLower))
        })
    }

    fn assign(&self, pending: &mut HashMap<Key, PartKind>, kind: PartKind) {
        pending.extend(self.segments.iter().cloned().map(|key| (key, kind)));
    }

    fn include(&mut self, next: Self) {
        self.confirmed &= next.confirmed;
        self.manual |= next.manual;
        self.shared |= next.shared;
        self.segments.extend(next.segments);
        if !self.kinds.contains(&next.kind) {
            self.kinds.push(next.kind);
            if self.kinds.iter().all(|k| k.is_eye()) {
                self.kind = PartKind::Eyeball;
                self.shared = true;
            } else {
                // Preserve mixed legacy assignments until the user explicitly resolves them.
                self.confirmed = false;
            }
        }
    }

    fn without(&self, target: PartKind) -> PartKind {
        match (self.kind, target) {
            (PartKind::Eyeball, PartKind::EyeLeft) if self.confirmed => PartKind::EyeRight,
            (PartKind::Eyeball, PartKind::EyeRight) if self.confirmed => PartKind::EyeLeft,
            _ => PartKind::Unknown,
        }
    }
}

/// Input and persistence stay primitive-based. Only the panel groups by GLB node.
pub(crate) fn object_entries(
    classes: &[PartClassification],
    nodes: &[usize],
    pending: &HashMap<Key, PartKind>,
) -> Vec<PartEntry> {
    assert_eq!(
        classes.len(),
        nodes.len(),
        "part classification and source node counts differ"
    );
    let mut positions = HashMap::new();
    let mut rows: Vec<PartEntry> = Vec::new();
    for (class, &node) in classes.iter().zip(nodes) {
        let row = PartEntry::from_class(node, class, pending);
        let index = *positions.entry(node).or_insert(rows.len());
        if index == rows.len() {
            rows.push(row);
        } else {
            rows[index].include(row);
        }
    }
    rows
}

/// 对象级操作同时更新所有分段；双眼共用网格时保留未改派的一侧。
fn stage(
    entries: &[PartEntry],
    pending: &mut HashMap<Key, PartKind>,
    target: PartKind,
    node_id: usize,
    remove: bool,
) {
    let Some(source) = entries.iter().find(|e| e.node_id == node_id) else {
        return;
    };
    if remove {
        source.assign(pending, source.without(target));
        return;
    }
    if target != PartKind::Body {
        for old in entries.iter().filter(|e| {
            e.node_id != node_id && e.matches(target) && (e.confirmed || e.kind == target)
        }) {
            old.assign(pending, old.without(target));
        }
    }
    let join = source.shared
        && source.confirmed
        && target.is_eye()
        && source.kind.is_eye()
        && source.kind != target;
    source.assign(pending, if join { PartKind::Eyeball } else { target });
}

impl StudioPrototype {
    pub(crate) fn part_entries(&self) -> Vec<PartEntry> {
        let Some(rig) = self.shared_rig.get() else {
            return Vec::new();
        };
        object_entries(
            &rig.part_classifications,
            &rig.part_nodes,
            &self.part_pending,
        )
    }

    pub(crate) fn toggle_part_group(&mut self, kind: PartKind, cx: &mut Context<Self>) {
        if !self.part_groups_open.remove(&kind) {
            self.part_groups_open.insert(kind);
        }
        cx.notify();
    }

    pub(crate) fn part_picker_open(&self, target: PartKind) -> bool {
        self.part_menu_open
            .as_ref()
            .is_some_and(|(id, _)| id == target.label())
    }

    pub(crate) fn toggle_part_picker(&mut self, target: PartKind, cx: &mut Context<Self>) {
        self.part_menu_open =
            (!self.part_picker_open(target)).then(|| (target.label().to_owned(), 0));
        cx.notify();
    }

    pub(crate) fn edit_part(
        &mut self,
        target: PartKind,
        node_id: usize,
        remove: bool,
        cx: &mut Context<Self>,
    ) {
        if self.annotation_busy() || self.model_open_rx.is_some() {
            return;
        }
        self.record_annotations();
        stage(
            &self.part_entries(),
            &mut self.part_pending,
            target,
            node_id,
            remove,
        );
        if !self.part_pending.is_empty()
            && let Ok(mut state) = self.annotation_overlay.lock()
            && state.face_preview.is_some()
        {
            state.clear_face_preview();
        }
        self.part_menu_open = None;
        self.record_annotations();
        self.refresh_diagnostics();
        self.annotation_note = "部件改派待保存".into();
        cx.notify();
    }

    pub(crate) fn discard_part_draft(&mut self) {
        self.part_pending.clear();
        self.part_menu_open = None;
    }

    pub(crate) fn part_save_plan(&self) -> Option<PartSavePlan> {
        if self.part_pending.is_empty() {
            return None;
        }
        let rig = self.shared_rig.get()?;
        Some(PartSavePlan {
            path: rig.model_path.clone(),
            signature: rig.part_signature.clone(),
            body: rig
                .part_classifications
                .iter()
                .any(|c| {
                    self.part_pending
                        .get(&(c.node.clone(), c.primitive))
                        .is_some_and(|k| (*k == PartKind::Body) != (c.kind == PartKind::Body))
                })
                .then(|| {
                    rig.part_classifications
                        .iter()
                        .filter_map(|c| {
                            let key = (c.node.clone(), c.primitive);
                            let kind = self.part_pending.get(&key).copied().unwrap_or(c.kind);
                            (kind == PartKind::Body).then_some(key)
                        })
                        .collect()
                }),
            after: manual_list(&rig.part_classifications, &self.part_pending),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{HashMap, PartClassification, PartKind, manual_list, stage};

    #[test]
    fn save_accepts_alias_but_rejects_another_model_before_writing() -> anyhow::Result<()> {
        use std::{fs, sync::mpsc};
        let root = std::env::current_dir()?.join(format!(
            "target/part-save-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir_all(root.join("other"))?;
        let model = root.join("character.glb");
        let other = root.join("other/character.glb");
        fs::write(&model, b"fixture")?;
        fs::write(&other, b"fixture")?;
        let plan = || super::PartSavePlan {
            path: root.join("other/../character.glb"),
            signature: "test".into(),
            body: None,
            after: vec![("Eyes".into(), 0, PartKind::EyeLeft)],
        };
        let (tx, rx) = mpsc::channel();
        let save = |path: &std::path::Path| {
            let draft = crate::regen::Draft {
                parts: Some(plan()),
                ..Default::default()
            };
            crate::regen::save_and_rebuild(
                path,
                &[],
                "test",
                false,
                false,
                draft,
                None,
                &tx,
                |_| {},
            )
        };
        let err = save(&other).unwrap_err();
        assert!(err.to_string().contains("模型已切换"));
        assert!(!other.with_extension("part-classification.json").exists());
        assert!(rx.try_recv().is_err());
        assert!(plan().validate_model(&root.join("missing.glb")).is_err());
        std::thread::scope(|scope| -> anyhow::Result<()> {
            let worker = scope.spawn(|| save(&model.canonicalize()?));
            let cmd = rx.recv_timeout(std::time::Duration::from_secs(5))?;
            let crate::render::RenderCommand::ReloadBody { reply } = cmd else {
                panic!("expected body reload");
            };
            reply.send(Ok("reloaded".into())).unwrap();
            worker.join().unwrap()?;
            Ok(())
        })?;
        let json = fs::read_to_string(crate::project::data_path(
            &model,
            crate::project::Group::Annotations,
            crate::project::files::PART_CLASSIFICATION,
        )?)?;
        assert!(json.contains("eye-left"));
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn object_binding_updates_all_segments_and_not_its_namesake() {
        let class = |name: &str, primitive| PartClassification {
            node: name.into(),
            primitive,
            kind: PartKind::Body,
            bone: None,
            confirmed: true,
            confidence: 1.,
            manual: false,
            note: String::new(),
        };
        let classes = [
            class("Body [#7]", 0),
            class("Body [#8]", 0),
            class("Body [#7]", 2),
        ];
        let mut pending = HashMap::new();
        let objects = super::object_entries(&classes, &[7, 8, 7], &pending);
        assert_eq!(objects.len(), 2);
        assert_eq!(objects[0].segments.len(), 2);
        for (target, remove, expected) in [
            (PartKind::Body, true, PartKind::Unknown),
            (PartKind::Tongue, false, PartKind::Tongue),
            (PartKind::Body, false, PartKind::Body),
        ] {
            let rows = super::object_entries(&classes, &[7, 8, 7], &pending);
            stage(&rows, &mut pending, target, rows[0].node_id, remove);
            let saved = manual_list(&classes, &pending);
            assert_eq!(
                saved,
                vec![
                    ("Body [#7]".into(), 0, expected),
                    ("Body [#7]".into(), 2, expected)
                ]
            );
        }
        let same = [class("Body", 0), class("Body", 0)];
        assert_eq!(super::object_entries(&same, &[7, 8], &pending).len(), 2);
    }

    #[test]
    fn replacing_shared_left_preserves_right_and_cancel_restores_baseline() {
        let mut pending = HashMap::new();
        let class = |name: &str, kind| PartClassification {
            node: name.into(),
            primitive: 0,
            kind,
            bone: None,
            confidence: 1.,
            confirmed: true,
            manual: true,
            note: String::new(),
        };
        let classes = [
            class("eyes", PartKind::Eyeball),
            class("source", PartKind::Unknown),
            class("hair", PartKind::Hair),
        ];
        let entries = super::object_entries(&classes, &[0, 1, 2], &pending);
        assert!(entries[0].matches(PartKind::EyeLeft) && entries[0].matches(PartKind::EyeRight));
        assert!(entries.iter().all(|e| !e.matches(PartKind::Tongue)));
        stage(
            &entries,
            &mut pending,
            PartKind::EyeLeft,
            entries[1].node_id,
            false,
        );
        let saved = manual_list(&classes, &pending);
        assert_eq!(saved[0].2, PartKind::EyeRight);
        assert_eq!(saved[1].2, PartKind::EyeLeft);
        assert_eq!(saved[2].2, PartKind::Hair);
        pending.clear();
        assert_eq!(manual_list(&classes, &pending)[0].2, PartKind::Eyeball);
        stage(
            &entries,
            &mut pending,
            PartKind::EyeRight,
            entries[0].node_id,
            true,
        );
        assert_eq!(pending[&entries[0].segments[0]], PartKind::EyeLeft);
    }
}
