use super::StudioPrototype;
use std::collections::HashSet;

pub(super) struct Solo {
    target: String,
    before: HashSet<String>,
}

fn change_visibility<'a>(
    hidden: &mut HashSet<String>,
    solo: &mut Option<Solo>,
    objects: impl Iterator<Item = &'a str>,
    name: &str,
    isolate: bool,
) {
    if !isolate {
        *solo = None;
        if !hidden.remove(name) {
            hidden.insert(name.to_owned());
        }
        return;
    }
    match solo.take() {
        Some(previous) if previous.target == name => {
            *hidden = previous.before;
            return;
        }
        previous => {
            let before = previous
                .map(|s| s.before)
                .unwrap_or_else(|| std::mem::take(hidden));
            *solo = Some(Solo {
                target: name.into(),
                before,
            });
        }
    }
    *hidden = objects
        .filter(|&node| node != name)
        .map(str::to_owned)
        .collect();
}

impl StudioPrototype {
    pub(crate) fn scene_objects(&self) -> Vec<(u32, String)> {
        let Some(rig) = self.shared_rig.get() else {
            return Vec::new();
        };
        rig.components
            .iter()
            .enumerate()
            .skip(1)
            .map(|(id, c)| (id as u32, c.name.clone()))
            .collect()
    }

    pub(crate) fn object_eye(&mut self, name: &str, isolate: bool) {
        let Some(rig) = self.shared_rig.get() else {
            return;
        };
        if let Ok(mut hidden) = self.hidden_parts.lock() {
            let objects = rig.components.iter().skip(1).map(|c| c.name.as_str());
            change_visibility(&mut hidden, &mut self.solo, objects, name, isolate);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switching_solo_restores_first_snapshot_and_left_click_forgets_it() {
        let mut hidden = HashSet::from([String::from("hair")]);
        let mut solo = None;
        let objects = ["body", "hair", "eyes"];
        for name in ["hair", "eyes"] {
            change_visibility(&mut hidden, &mut solo, objects.into_iter(), name, true);
            assert_eq!(hidden.len(), 2);
            assert!(!hidden.contains(name));
        }
        change_visibility(&mut hidden, &mut solo, objects.into_iter(), "eyes", true);
        assert_eq!(hidden, HashSet::from([String::from("hair")]));
        change_visibility(&mut hidden, &mut solo, objects.into_iter(), "hair", true);
        change_visibility(&mut hidden, &mut solo, objects.into_iter(), "body", false);
        assert!(solo.is_none());
        assert_eq!(hidden, HashSet::from([String::from("eyes")]));
    }
}
