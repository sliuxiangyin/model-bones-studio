use super::*;

impl StudioPrototype {
    /// Lazily create one slider entity per published shape. The names arrive
    /// from the render thread after the morph sidecar finishes loading, so the
    /// count can change from 0 to N once; after that it is stable. Each slider
    /// writes its value into the shared `morph_weights` vec (by index), which
    /// the render thread polls every 2ms. Detached subscriptions live for the
    /// lifetime of the entities.
    pub(crate) fn sync_morph_sliders(&mut self, cx: &mut Context<Self>) {
        let names: Vec<String> = self
            .morph_names
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        if names.is_empty() {
            self.morph_sliders.clear();
            return;
        }
        if names.len() == self.morph_sliders.len() {
            return;
        }
        self.morph_sliders.clear();
        for (index, _name) in names.iter().enumerate() {
            let slider = cx.new(|_| SliderState::new().min(0.0).max(1.0).step(0.01));
            let weights = self.morph_weights.clone();
            cx.subscribe(&slider, move |_this, _entity, event: &SliderEvent, cx| {
                if let SliderEvent::Change(SliderValue::Single(value)) = event {
                    if let Ok(mut guard) = weights.lock() {
                        if let Some(slot) = guard.get_mut(index) {
                            *slot = *value;
                        }
                    }
                    cx.notify();
                }
            })
            .detach();
            self.morph_sliders.push(slider);
        }
        // Ensure the shared weight vec matches the sidecar shape count before
        // any slider writes to it.
        if let Ok(mut guard) = self.morph_weights.lock() {
            guard.resize(names.len(), 0.0);
        }
    }
    pub(crate) fn shapes_owner(&self) -> Option<u32> {
        self.shared_rig.get()?.morph_owner
    }

    /// Number of GLB components shown in the object tree / object tab count.
    /// Component 0 is the pick-mask sentinel, not an object.
    pub(crate) fn object_count(&self) -> usize {
        self.shared_rig
            .get()
            .map(|rig| rig.components.len().saturating_sub(1))
            .unwrap_or(0)
    }

    pub(crate) fn morph_weight(&self, index: usize) -> f32 {
        self.morph_weights
            .lock()
            .ok()
            .and_then(|guard| guard.get(index).copied())
            .unwrap_or(0.0)
    }

    /// The "对象" tree in paint order.
    ///
    /// Pure data: the renderer draws these slots, and the pick-reveal looks a
    /// component's row up in the same list, so expansion, filtering and the
    /// inline editor can never shift the two out of step.
    pub(crate) fn tree_slots(&self) -> Vec<TreeSlot> {
        let hidden = self
            .hidden_parts
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        let names = self
            .morph_names
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        let components = self.scene_objects();
        let owner = self.shapes_owner();
        let query = self.morph_query.trim().to_lowercase();
        let mut slots = Vec::with_capacity(4 + components.len() + names.len());
        slots.push(TreeSlot::Root {
            open: self.tree_root_open,
            count: components.len(),
        });
        if !self.tree_root_open {
            return slots;
        }
        for (id, name) in components {
            let shapes = if Some(id) == owner { names.len() } else { 0 };
            let open = self.ui_preview || self.tree_expanded.contains(&id);
            slots.push(TreeSlot::Object {
                id,
                hidden: hidden.contains(&name),
                name,
                open,
                shapes,
            });
            if !open || shapes == 0 {
                continue;
            }
            slots.push(TreeSlot::Shapes {
                open: self.shapes_open || self.ui_preview,
                count: shapes,
            });
            if !self.shapes_open && !self.ui_preview {
                continue;
            }
            let matched: Vec<usize> = names
                .iter()
                .enumerate()
                .filter(|(_, name)| query.is_empty() || name.to_lowercase().contains(&query))
                .map(|(index, _)| index)
                .collect();
            slots.push(TreeSlot::Search {
                matched: matched.len(),
                total: names.len(),
            });
            if matched.is_empty() {
                slots.push(TreeSlot::Empty);
            }
            // Preview mode also opens the first row's slider (nothing was
            // clicked), so the editor's own layout is visible in a screenshot.
            let preview_edit = (self.ui_preview && self.morph_edit.is_none())
                .then(|| matched.first().copied())
                .flatten();
            for index in matched {
                let editing = self.morph_edit == Some(index) || preview_edit == Some(index);
                slots.push(TreeSlot::Shape {
                    index,
                    name: names[index].clone(),
                    value: self.morph_weight(index),
                    editing,
                });
                if editing {
                    slots.push(TreeSlot::Editor {
                        index,
                        name: names[index].clone(),
                    });
                }
            }
        }
        slots
    }

    /// Open the slider for one shape and scroll its editor into view. Both the
    /// row's left click and the context menu's 编辑 go through here, so the
    /// panel never opens off the bottom of the tree's own scroll area.
    pub(crate) fn open_morph_editor(&mut self, index: usize) {
        self.morph_edit = Some(index);
        let row = self.tree_slots().iter().position(
            |slot| matches!(slot, TreeSlot::Editor { index: edited, .. } if *edited == index),
        );
        if let Some(row) = row {
            self.scene_scroll.scroll_to_item(row);
        }
    }

    /// Apply a `归零` requested from the editor panel. Kept out of the click
    /// handler because `SliderState::set_value` needs a window: the render pass
    /// has one, and re-rendering is exactly when the thumb must move too.
    pub(crate) fn apply_pending_morph_reset(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.morph_reset.take() else {
            return;
        };
        if let Ok(mut guard) = self.morph_weights.lock() {
            if let Some(slot) = guard.get_mut(index) {
                *slot = 0.0;
            }
        }
        if let Some(slider) = self.morph_sliders.get(index).cloned() {
            slider.update(cx, |state, cx| state.set_value(0.0, window, cx));
        }
        cx.notify();
    }

    pub(crate) fn selected(&self) -> Option<usize> {
        self.selected_bone.lock().ok().and_then(|guard| *guard)
    }

    pub(crate) fn set_selected(&mut self, index: Option<usize>) {
        if self.weight_brush.open && self.selected() != index {
            self.end_weight_drag();
        }
        if let Ok(mut guard) = self.selected_bone.lock() {
            *guard = index;
        }
        // A viewport click (or a pose controller pick) must land on the row in
        // the "骨骼" tab: open every collapsed ancestor so the row is rendered,
        // then scroll it into view. `scroll_to_item` only records a pending
        // target; the list consumes it on its next prepaint, so this is safe
        // even while the "对象" tab is active (nothing happens until the user
        // switches back). Rows are in depth-first order, so the row number is
        // the position in `bone_rows()`, not the skeleton array index.
        let Some(index) = index else { return };
        // Search flattens the tree, so the depth-first row number no longer
        // matches what is on screen; skip the reveal rather than scroll to a
        // wrong row.
        if !self.bone_query.trim().is_empty() {
            return;
        }
        let Some(rig) = self.shared_rig.get() else {
            return;
        };
        let bones = &rig.skeleton.bones;
        let index_of: std::collections::HashMap<&str, usize> = bones
            .iter()
            .enumerate()
            .map(|(i, bone)| (bone.name.as_str(), i))
            .collect();
        let mut cursor = bones.get(index).and_then(|bone| bone.parent.as_deref());
        while let Some(parent) = cursor {
            self.bone_collapsed.remove(parent);
            cursor = index_of
                .get(parent)
                .and_then(|&i| bones[i].parent.as_deref());
        }
        let row = bone_tree_order(
            bones.len(),
            |i| bones[i].parent.clone(),
            |i| bones[i].name.clone(),
        )
        .iter()
        .position(|&i| i == index);
        if let Some(row) = row {
            self.bone_scroll.scroll_to_item(row);
        }
    }

    /// Bone rows in depth-first tree order, with hierarchy depth resolved
    /// from the frozen `parent` links. The render thread publishes the skeleton
    /// once; `index` stays the skeleton array offset the vertex weights and the
    /// selection/highlight/heat overlays all use.
    ///
    /// `BoneName::ALL` is parent-first but not contiguous: the 30 finger bones
    /// sit after `toe_r` while their parent `hand_l/r` sits much earlier. Listing
    /// in array order and indenting by depth made `thumb_01_l` look like a
    /// sibling of `toe_l`. Rows are therefore emitted by walking the parent
    /// links (`bone_tree_order`), children keeping their relative array order.
    pub(crate) fn bone_rows(&self) -> Vec<BoneRow> {
        let hidden = self
            .hidden_bones
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        let Some(rig) = self.shared_rig.get() else {
            return Vec::new();
        };
        let bones = &rig.skeleton.bones;
        let mut rows = Vec::with_capacity(bones.len());
        for index in bone_tree_order(
            bones.len(),
            |i| bones[i].parent.clone(),
            |i| bones[i].name.clone(),
        ) {
            let bone = &bones[index];
            rows.push(BoneRow {
                index,
                name: bone.name.clone(),
                depth: bone_depth(bones, index),
                deform: bone.deform,
                hidden: hidden.contains(&bone.name),
                parent: bone.parent.clone(),
                has_children: bones
                    .iter()
                    .any(|other| other.parent.as_deref() == Some(bone.name.as_str())),
            });
        }
        rows
    }

    pub(crate) fn set_selected_part(&mut self, id: Option<u32>) {
        let id = id.filter(|value| *value != 0);
        if let Ok(mut guard) = self.selected_part.lock() {
            *guard = id;
        }
        // A click pick reveals the matching tree row and flashes it once.
        // Points that hit empty space clear the selection without a flash.
        self.scene_flash = id.map(|part| (part, Instant::now()));
        if let Some(part) = id {
            // The picked node may sit under a collapsed root; opening it keeps
            // "click in the viewport → see the row" true.
            self.tree_root_open = true;
            let row = self
                .tree_slots()
                .iter()
                .position(|slot| matches!(slot, TreeSlot::Object { id, .. } if *id == part));
            if let Some(row) = row {
                self.scene_scroll.scroll_to_item(row);
            }
        }
    }
}
