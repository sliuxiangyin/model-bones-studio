use super::*;
/// Editable inputs only: solved meshes are regenerated, not stored in history.
#[derive(Clone, PartialEq)]
pub struct BlinkSnapshot {
    anchors: [usize; 4],
    bend: Vec<f32>,
    ratio: i32,
    step: usize,
    both: bool,
    custom: bool,
}

impl Blink {
    pub fn snapshot(&self) -> BlinkSnapshot {
        BlinkSnapshot {
            anchors: self.rim.anchors,
            bend: self.bend.clone(),
            ratio: self.ratio,
            step: self.step,
            both: self.both,
            custom: self.custom,
        }
    }
}

impl StudioSculpt {
    pub fn restore_blink(&mut self, snapshot: &BlinkSnapshot) {
        let Some(b) = &mut self.blink else { return };
        b.rim.anchors = snapshot.anchors;
        b.bend.clone_from(&snapshot.bend);
        b.count = b.bend.len();
        b.selected = b.selected.min(b.count - 1);
        b.ratio = snapshot.ratio;
        b.step = snapshot.step;
        b.both = snapshot.both;
        b.custom = snapshot.custom;
        b.results.clear();
        self.blink_action("重新计算");
    }
}

pub struct Blink {
    custom: bool,
    other: Option<Rim>,
    partner: Option<usize>,
    pub count: usize,
    pub preview: i32,
    pub ratio: i32,
    pub both: bool,
    pub step: usize,
    pub selected: usize,
    pub show: bool,
    pub lashes_visible: bool,
    rim: Rim,
    bend: Vec<f32>,
    pub(super) results: Vec<(usize, Solution)>,
}
impl Blink {
    fn refresh(&mut self, p: &Project, index: usize) -> Result<()> {
        self.results.clear();
        let mut next = vec![];
        for side in 0..=self.both as usize {
            let mut r = self.rim.clone();
            let mut i = index;
            if side == 1 {
                r = self
                    .other
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("缺少另一眼边界"))?;
                i = self
                    .partner
                    .ok_or_else(|| anyhow::anyhow!("缺少另一眼形态键"))?;
                if self.custom {
                    for (target, &source) in r.anchors.iter_mut().zip(&self.rim.anchors) {
                        let mut v = p.positions[source];
                        v.x = -v.x;
                        *target = *r
                            .ids
                            .iter()
                            .min_by(|&&a, &&b| {
                                v.distance_squared(p.positions[a])
                                    .total_cmp(&v.distance_squared(p.positions[b]))
                            })
                            .unwrap();
                    }
                }
            }
            let sol = r.calibrate(p, i, self.ratio, &self.bend)?;
            next.push((i, sol));
        }
        self.results = next;
        Ok(())
    }
    pub fn audit(&self) -> String {
        let mut gaps = [0f32; 3];
        let mut hits = 0;
        if self.results.is_empty() {
            return String::new();
        }
        for (_, s) in &self.results {
            for (v, g) in gaps.iter_mut().zip(s.gaps) {
                *v = v.max(g * 100.);
            }
            hits += s.penetration;
        }
        format!(
            "{}占眼宽（%）\n眼头 {:.4} · 中段 {:.4} · 眼尾 {:.4}\n睑缘穿入眼球采样数 {hits}",
            if self.results[0].1.partial {
                "终态开口"
            } else {
                "全闭时的间隙"
            },
            gaps[0],
            gaps[1],
            gaps[2]
        )
    }
    fn display(&self, e: &mut Edit) {
        e.delta.fill(Vec3::ZERO);
        for (_, s) in &self.results {
            for (d, v) in e.delta.iter_mut().zip(&s.delta) {
                *d += *v * (self.preview as f32 / 100.);
            }
            for (&i, row) in &s.stages {
                e.delta[i] += model_core::face::sculpt::eyelid::contact::sample(
                    row,
                    self.preview as f32 / 100.,
                );
            }
        }
    }
    fn ready(&self) -> bool {
        self.step == 4
            && self.results.len() == 1 + self.both as usize
            && self.results.iter().all(|(_, s)| s.valid())
    }
}
impl StudioSculpt {
    pub fn blink_action(&mut self, action: &str) -> bool {
        self.dirty = true;
        self.note.clear();
        let e = self.edit.as_mut().unwrap();
        let p = &self.project;
        if action == "眼睑闭合校准" && self.blink.is_none() {
            let name = p.merged.shapes[e.index].name.as_str();
            let Some((stem, sign)) = kind(name) else {
                return false;
            };
            let partner = format!("{}{}", stem, if sign > 0. { "Right" } else { "Left" });
            let Some(mut rim) = self
                .rims
                .iter()
                .find(|r| p.positions[r.anchors[0]].x * sign > 0.)
                .cloned()
            else {
                self.note = "未识别到该眼的眼孔边界与眼球".into();
                return false;
            };
            let saved = p.manual.get(name);
            if let Some(cfg) = saved {
                rim.anchors = cfg.anchors;
            }
            let bend = saved.map(|v| v.bend.clone()).unwrap_or_else(|| vec![0.; 9]);
            let count = bend.len();
            self.blink = Some(Blink {
                count,
                ratio: saved.map_or_else(|| Rim::ratio(stem), |v| v.ratio),
                preview: 0,
                step: 4,
                selected: count / 2,
                show: true,
                lashes_visible: false,
                both: false,
                custom: saved.is_some(),
                rim,
                bend,
                results: vec![],
                other: self
                    .rims
                    .iter()
                    .find(|r| p.positions[r.anchors[0]].x * sign < 0.)
                    .cloned(),
                partner: p
                    .merged
                    .shapes
                    .iter()
                    .position(|s| s.name == partner)
                    .filter(|&i| {
                        stem != "cheekSquint"
                            || self.rims.iter().any(|r| {
                                p.positions[r.anchors[0]].x * sign < 0. && r.affected(p, i)
                            })
                    }),
            });
        }
        let Some(b) = &mut self.blink else {
            return false;
        };
        match action {
            "取消" | "Esc" => {
                self.blink = None;
                self.edit = None;
                return true;
            }
            "保存更新" => {
                if !b.ready() {
                    self.note = "检查未通过，请调整标记或闭合线".into();
                    return false;
                }
                let batch: Vec<_> = b
                    .results
                    .iter()
                    .map(|(i, s)| (*i, s.delta.as_slice()))
                    .collect();
                let previous = self.project.calibrated.clone();
                let old_manual = self.project.manual.clone();
                let old_stages = self.project.blink_stages.clone();
                for (slot, solution) in &b.results {
                    self.project.manual.insert(
                        self.project.merged.shapes[*slot].name.clone(),
                        Settings {
                            anchors: solution.anchors,
                            ratio: b.ratio,
                            bend: b.bend.clone(),
                        },
                    );
                    self.project
                        .blink_stages
                        .insert(*slot, solution.stages.clone());
                }
                for &(i, _) in &batch {
                    if !self.project.calibrated.contains(&i) {
                        self.project.calibrated.push(i);
                    }
                }
                if let Err(err) = self.project.save_batch(&batch) {
                    self.project.manual = old_manual;
                    self.project.calibrated = previous;
                    self.project.blink_stages = old_stages;
                    self.note = err.to_string();
                    return false;
                }
                self.blink = None;
                self.edit = None;
                self.rebuild = true;
                return true;
            }
            "自动识别" => {
                b.rim = self
                    .rims
                    .iter()
                    .find(|r| r.ids == b.rim.ids)
                    .unwrap()
                    .clone();
                b.custom = false;
                b.step = 4;
                b.preview = 0;
                b.bend.fill(0.);
                b.show = true;
            }
            "重标四点" => {
                b.step = 0;
                b.preview = 0;
                b.show = true;
                b.results.clear();
                b.custom = true;
            }
            "联动" => b.both = !b.both,
            "配对−" | "配对+" => {
                b.count = if action == "配对+" {
                    (b.count + 2).min(21)
                } else {
                    (b.count - 2).max(3)
                };
                b.selected = b.count / 2;
                let mut old = vec![0.];
                old.extend_from_slice(&b.bend);
                old.push(0.);
                b.bend = (1..=b.count)
                    .map(|j| {
                        let t = j as f32 * (old.len() - 1) as f32 / (b.count + 1) as f32;
                        let a = t as usize;
                        old[a] + (old[a + 1] - old[a]) * (t - a as f32)
                    })
                    .collect();
            }
            "上睑−" => b.ratio = (b.ratio - 5).max(5),
            "上睑+" => b.ratio = (b.ratio + 5).min(95),
            "上点" => b.selected = b.selected.saturating_sub(1),
            "下点" => b.selected = (b.selected + 1).min(b.count - 1),
            "抬高" | "压低" => {
                let v = &mut b.bend[b.selected];
                *v = (*v + if action == "抬高" { -0.03 } else { 0.03 }).clamp(-0.3, 0.3);
            }
            "预览−" => b.preview = (b.preview - 5).max(0),
            "预览+" => b.preview = (b.preview + 5).min(100),
            "睁眼" => b.preview = 0,
            "半闭" => b.preview = 50,
            "闭眼" => b.preview = 100,
            "睫毛" => b.lashes_visible = !b.lashes_visible,
            "标记" => b.show = !b.show,
            _ => {}
        }
        if b.step == 4
            && !matches!(
                action,
                "上点" | "下点" | "标记" | "睫毛" | "预览−" | "预览+" | "睁眼" | "半闭" | "闭眼"
            )
        {
            if let Err(err) = b.refresh(p, e.index) {
                self.note = err.to_string();
            }
        }
        b.display(e);
        false
    }
    pub(super) fn mark_blink(&mut self, pt: Vec2, screen: Vec2, camera: CameraState) {
        let b = self.blink.as_mut().unwrap();
        if !b.show {
            return;
        }
        let vp =
            compute_view_projection_aspect(camera, self.center, self.radius, screen.x / screen.y);
        let dist = |q: Vec3| {
            let v = vp.project_point3(scene(q)).truncate();
            ((v * Vec2::new(1., -1.) + Vec2::ONE) * screen * 0.5).distance(pt)
        };
        if b.step == 4 {
            if let Some((_, s)) = b.results.first() {
                let (k, d) = s.targets[1..=b.count]
                    .iter()
                    .map(|&q| dist(q))
                    .enumerate()
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap();
                if d < 20. {
                    b.selected = k;
                    self.dirty = true;
                }
            }
            return;
        }
        let p = &self.project;
        let (i, d) = b
            .rim
            .ids
            .iter()
            .map(|&i| (i, dist(p.positions[i])))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        if d > 24. || b.rim.anchors[..b.step].contains(&i) {
            self.note = "请靠近睑缘，选择不同的点".into();
            return;
        }
        self.note.clear();
        b.rim.anchors[b.step] = i;
        b.step += 1;
        self.dirty = true;
        if b.step == 4 {
            self.blink_action("重新计算");
        }
    }
    pub(super) fn blink_marks(&self) -> Vec<(Vec3, Vec3, usize)> {
        let mut out = vec![];
        let Some(b) = &self.blink else { return out };
        if !b.show {
            return out;
        }
        let p = &self.project.positions;
        if b.results.is_empty() {
            for &i in &b.rim.ids {
                out.push((p[i], p[i], 4));
            }
            for &i in &b.rim.anchors[..b.step] {
                out.push((p[i], p[i], 3));
            }
        }
        for (_, s) in &b.results {
            for w in s.targets.windows(2) {
                out.push((w[0], w[1], 1));
            }
            for (k, pair) in s.pairs.iter().enumerate() {
                let [a, c] = pair.map(|i| p[i] + self.edit.as_ref().unwrap().delta[i]);
                if a.distance(c) > 1e-5 {
                    out.push((a, c, 0));
                }
                out.push((a, a, 2));
                out.push((c, c, 2));
                if k == b.selected + 1 {
                    out.push((s.targets[k], s.targets[k], 3));
                }
            }
        }
        out
    }
}
#[test]
#[ignore = "project model and GPU"]
fn blink_gpu() -> Result<()> {
    let path = crate::runtime::test_model_path()?;
    let l = load_glb(&path)?;
    let mut renderer = pollster::block_on(GpuRenderer::new(&path))?;
    let shared = renderer.sculpt.clone().unwrap();
    let temp = std::env::temp_dir().join(format!("blink-{}", std::process::id()));
    std::fs::create_dir(&temp)?;
    let file = temp.join("source.json");
    std::fs::copy(
        path.with_file_name("nren-12_preview_faceit_morphs.json"),
        &file,
    )?;
    let mut camera = CameraState {
        orthographic: false,
        yaw: 0.,
        pitch: 0.,
        zoom: 1.,
        pan_x: 0.,
        pan_y: 0.,
    };
    {
        let mut s = shared.lock().unwrap();
        *s = StudioSculpt::load(&l, &file)?.unwrap();
        let idx = s
            .project
            .merged
            .shapes
            .iter()
            .position(|k| k.name == "eyeBlinkLeft")
            .unwrap();
        s.start(idx, &mut camera, 1.);
        s.action("眼睑闭合校准");
        assert!(s.blink.as_ref().unwrap().ready());
        s.action("重标四点");
        assert!(!s.action("保存更新"));
        let vp = compute_view_projection_aspect(camera, s.center, s.radius, 1.);
        for id in s.blink.as_ref().unwrap().rim.anchors {
            let q = vp.project_point3(scene(s.project.positions[id]));
            s.pointer(
                [(q.x + 1.) * 640., (1. - q.y) * 640.],
                [1280.; 2],
                camera,
                Some((false, false)),
                false,
                &HashSet::new(),
            );
        }
        assert!(s.blink.as_ref().unwrap().ready(), "{}", s.note);
        s.action("联动");
        println!(
            "manual mirror {} {}",
            s.note,
            s.blink.as_ref().unwrap().audit()
        );
        assert!(s.blink.as_ref().unwrap().ready());
        s.action("抬高");
        s.action("配对+");
        assert!((s.blink.as_ref().unwrap().bend[5] + 0.03).abs() < 1e-5);
        s.action("配对−");
        s.action("自动识别");
    }
    for (name, percent) in [
        ("open", 0),
        ("quarter", 25),
        ("half", 50),
        ("three", 75),
        ("close", 100),
        ("marks", 50),
    ] {
        let mut s = shared.lock().unwrap();
        let b = s.blink.as_mut().unwrap();
        b.preview = percent;
        b.show = name == "marks";
        s.action("刷新预览");
        drop(s);
        renderer.sync_sculpt();
        let f = renderer.render_interactive(
            camera,
            &PoseState::rest(RUNTIME_JOINT_CAPACITY),
            None,
            None,
            None,
            None,
        )?;
        if let Some(dir) = std::env::var_os("BLINK_FRAMES") {
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("{name}.bgra")),
                f.color,
            )?;
        }
    }
    let mut s = shared.lock().unwrap();
    let expected: Vec<_> = s
        .blink
        .as_ref()
        .unwrap()
        .results
        .iter()
        .map(|(i, o)| (*i, o.delta.clone()))
        .collect();
    assert_eq!(expected.len(), 2);
    println!("lashes {}", s.lashes.len());
    assert!(!s.action("睫毛")); // Toggle stays in the editor.
    assert!(s.blink.as_ref().unwrap().lashes_visible);
    drop(s);
    renderer.sync_sculpt();
    let mut s = shared.lock().unwrap();
    s.action("半闭");
    assert!(s.action("保存更新"), "{}", s.note);
    drop(s);
    renderer.sync_sculpt();
    let reopened = StudioSculpt::load(&l, &file)?.unwrap();
    for (i, v) in expected {
        assert!(reopened.project.edit(i).delta == v);
    }
    assert!(renderer.morph_runtime.as_ref().unwrap().entries == reopened.runtime()?.entries);
    assert_eq!(reopened.project.manual.len(), 2);
    for stem in ["eyeLookDown", "eyeSquint", "cheekSquint"] {
        let mut s = shared.lock().unwrap();
        let slot = s
            .project
            .merged
            .shapes
            .iter()
            .position(|k| k.name == format!("{stem}Left"))
            .unwrap();
        assert!(s.eligible(slot));
        s.start(slot, &mut camera, 1.);
        s.action("眼睑闭合校准");
        s.action("联动");
        s.action("标记");
        s.action("闭眼");
        let b = s.blink.as_ref().unwrap();
        assert!(b.ready(), "{stem} {} {}", s.note, b.audit());
        for (_, sol) in &b.results {
            assert!(sol.partial);
            for &[a, c] in &sol.pairs[1..sol.pairs.len() - 1] {
                for step in 0..=40 {
                    let w = step as f32 / 40.;
                    let z = |v: usize| {
                        (s.project.positions[v]
                            + sol.delta[v] * w
                            + sol.stages.get(&v).map_or(Vec3::ZERO, |row| {
                                model_core::face::sculpt::eyelid::contact::sample(row, w)
                            }))
                        .z
                    };
                    assert!(z(a) > z(c));
                }
            }
        }
        drop(s);
        renderer.sync_sculpt();
        let frame = renderer.render_interactive(
            camera,
            &PoseState::rest(RUNTIME_JOINT_CAPACITY),
            None,
            None,
            None,
            None,
        )?;
        if let Some(dir) = std::env::var_os("BLINK_FRAMES") {
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("{stem}.bgra")),
                frame.color,
            )?;
        }
        assert!(shared.lock().unwrap().action("取消"));
        renderer.sync_sculpt();
    }
    // Renaming a morph must never add or remove an eye-bone transform.
    let pose = PoseState::rest(RUNTIME_JOINT_CAPACITY);
    let draw = |r: &mut GpuRenderer| {
        r.render_interactive(camera, &pose, None, None, None, None)
            .map(|f| f.color)
    };
    let rest = draw(&mut renderer)?;
    let key = "eyeLookOutLeft";
    let slot = renderer
        .morph_runtime
        .as_ref()
        .unwrap()
        .index_of(key)
        .unwrap();
    renderer.set_morph_weight(key, 1.);
    renderer.set_morph_weight("eyeBlinkLeft", 0.25);
    let active = draw(&mut renderer)?;
    renderer.morph_runtime.as_mut().unwrap().names[slot] = "control".into();
    renderer.cached_pose = None;
    let control = draw(&mut renderer)?;
    let changed = active
        .chunks_exact(4)
        .zip(control.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(changed, 0);
    assert!(active != rest);
    renderer.morph_runtime.as_mut().unwrap().names[slot] = key.into();
    renderer.clear_morph_weights();
    assert!(rest == draw(&mut renderer)?);
    std::fs::remove_file(file.with_extension("sculpt.json"))?;
    std::fs::remove_file(file)?;
    std::fs::remove_dir(temp)?;
    Ok(())
}
#[cfg(test)]
#[path = "blink_compare.rs"]
mod compare;
#[test]
#[ignore = "project model and GPU"]
fn lash_preview() -> Result<()> {
    let path = crate::runtime::test_model_path()?;
    let mut r = pollster::block_on(GpuRenderer::new(&path))?;
    let mut cam = CameraState {
        orthographic: false,
        yaw: 0.,
        pitch: 0.,
        zoom: 1.,
        pan_x: 0.,
        pan_y: 0.,
    };
    let slot = r
        .morph_runtime
        .as_ref()
        .unwrap()
        .index_of("eyeLookDownLeft")
        .unwrap();
    let shared = r.sculpt.clone().unwrap();
    let mut s = shared.lock().unwrap();
    s.start(slot, &mut cam, 1.);
    s.edit = None;
    drop(s);
    r.sync_sculpt();
    for (label, key, w) in [
        ("rest", "eyeLookDownLeft", 0.),
        ("down", "eyeLookDownLeft", 0.69),
        ("full", "eyeLookDownLeft", 1.),
        ("blink", "eyeBlinkLeft", 1.),
        ("out", "eyeLookOutLeft", 1.),
    ] {
        r.clear_morph_weights();
        r.set_morph_weight(key, w);
        let f = r.render_interactive(
            cam,
            &PoseState::rest(RUNTIME_JOINT_CAPACITY),
            None,
            None,
            None,
            None,
        )?;
        assert!(!f.color.is_empty());
        if let Some(dir) = std::env::var_os("LASH_FRAMES") {
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("{label}.bgra")),
                f.color,
            )?;
        }
    }
    Ok(())
}
#[test]
#[ignore = "project model"]
fn blink_model() -> Result<()> {
    let path = crate::runtime::test_model_path()?;
    let l = load_glb(&path)?;
    let s = StudioSculpt::load(
        &l,
        &path.with_file_name("nren-12_preview_faceit_morphs.json"),
    )?
    .unwrap();
    println!("bands {} rims {}", l.lid_bands.len(), s.rims.len());
    assert_eq!(s.rims.len(), 2);
    let bind = RigBind::build(&l.skeleton);
    let mut rt = s.runtime()?;
    // Regression: card edges must stay continuous even at non-keyframe weights.
    for key in [
        "eyeLookDownLeft",
        "eyeLookDownRight",
        "eyeBlinkLeft",
        "eyeBlinkRight",
    ] {
        let slot = rt.index_of(key).unwrap();
        for t in [0.69f32, 1.] {
            let mut worst = 1f32;
            for lash in &s.lashes {
                let part = l
                    .parts
                    .iter()
                    .find(|part| part.vertex_start == lash.start)
                    .unwrap();
                let points: Vec<_> = lash
                    .rest
                    .iter()
                    .enumerate()
                    .map(|(k, v)| {
                        let [x, z, ny] = v.position;
                        let q = Vec3::new(x, -ny, z);
                        let j = lash.start + k;
                        let mut pos = q;
                        for &[a, b, c, id] in
                            &rt.entries[rt.offsets[j] as usize..rt.offsets[j + 1] as usize]
                        {
                            if id as usize % 64 == slot {
                                let stage = id as usize / 64;
                                pos += Vec3::new(a, b, c)
                                    * if stage == 0 {
                                        t
                                    } else {
                                        (1. - (4. * t - stage as f32).abs()).max(0.)
                                    };
                            }
                        }
                        (q, pos)
                    })
                    .collect();
                for tri in
                    l.indices[part.index_start..part.index_start + part.index_count].chunks_exact(3)
                {
                    for i in 0..3 {
                        let (a, b) = points[tri[i] as usize - lash.start];
                        let (c, d) = points[tri[(i + 1) % 3] as usize - lash.start];
                        if a.distance(c) > 1e-5 {
                            worst = worst.max(b.distance(d) / a.distance(c));
                        }
                    }
                }
            }
            println!("{key} {t}: max edge ratio {worst}");
            assert!(worst < 2.5);
        }
    }
    let old = rt.entries.clone();
    Lashes::extend(&mut rt, &s.project, &s.lashes);
    assert_eq!(old, rt.entries);
    for (side, bone, sign) in [("Left", "eye_l", 1.), ("Right", "eye_r", -1.)] {
        let i = bind.bone_index(bone).unwrap();
        let center = bind.bone_head(i);
        let count = l
            .vertices
            .iter()
            .filter(|v| v.joints[0] == i as u32 && v.weights[0] > 0.99)
            .count();
        assert!(count > 0);
        for (dir, axis) in [
            ("In", -sign * Vec3::X),
            ("Out", sign * Vec3::X),
            ("Up", Vec3::Z),
            ("Down", -Vec3::Z),
        ] {
            let key = format!("eyeLook{dir}{side}");
            let slot = rt.index_of(&key).unwrap();
            let joints = model_core::pose::compute_joint_matrices(
                &bind,
                &PoseState::rest(RUNTIME_JOINT_CAPACITY),
            );
            assert!(joints[i].transform_point3(center).distance(center) < 1e-5);
            assert!(joints[i].transform_vector3(-Vec3::Y).dot(axis).abs() < 1e-5);
            let moved = s
                .lashes
                .iter()
                .flat_map(|part| part.start..part.start + part.rest.len())
                .filter(|&j| {
                    rt.entries[rt.offsets[j] as usize..rt.offsets[j + 1] as usize]
                        .iter()
                        .any(|e| e[3] as usize == slot)
                })
                .count();
            println!("{key}: eye={count} lashes={moved}");
            if dir == "Out" {
                assert!(moved > 0);
            }
        }
    }
    let file = std::env::temp_dir().join(format!("gaze-{}.glb", std::process::id()));
    let report = model_core::export::export_glb(&path, &file)?;
    assert_eq!(report["targetCount"], 52);
    println!("export {report} {}", file.display());
    for r in &s.rims {
        let p = &s.project.positions;
        let arcs = r.arcs(p)?;
        println!(
            "anchors {:?} arcs {:?}",
            r.anchors.map(|i| p[i]),
            arcs.each_ref().map(|a| a.len())
        );
        let i = s
            .project
            .merged
            .shapes
            .iter()
            .position(|k| {
                k.name
                    == if p[r.anchors[0]].x > 0. {
                        "eyeBlinkLeft"
                    } else {
                        "eyeBlinkRight"
                    }
            })
            .unwrap();
        let out = r.calibrate(&s.project, i, Rim::ratio("eyeBlink"), &[0.; 9])?;
        for &corner in &out.anchors[..2] {
            assert_eq!(out.delta[corner], Vec3::ZERO);
            assert!(!out.stages.contains_key(&corner));
        }
        let mut early = 0;
        for &[a, b] in &out.pairs[1..out.pairs.len() - 1] {
            let mut last = f32::INFINITY;
            let mut locked = None;
            for step in 0..=40 {
                let w = step as f32 / 40.;
                let [u, v] = [a, b].map(|id| {
                    p[id]
                        + out.delta[id] * w
                        + out.stages.get(&id).map_or(Vec3::ZERO, |row| {
                            model_core::face::sculpt::eyelid::contact::sample(row, w)
                        })
                });
                assert!(u.z >= v.z - 2e-6 && u.distance(v) <= last + 2e-6);
                last = u.distance(v);
                if let Some(q) = locked {
                    assert!(u.distance(q) < 3e-6 && v.distance(q) < 3e-6);
                } else if last < 1e-6 && step < 40 {
                    early += 1;
                    locked = Some(u);
                }
            }
        }
        println!("pairs stopped early: {early}");
        assert!(early > 0);
        println!("gaps {:?} penetration {}", out.gaps, out.penetration);
        assert!(out.gaps.iter().all(|&v| v < 1e-5));
        assert_eq!(out.penetration, 0);
    }
    Ok(())
}
