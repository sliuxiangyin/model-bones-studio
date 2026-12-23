use super::*;
impl StudioPrototype {
    pub(crate) fn begin_bake(&mut self, keep: bool) {
        if self.partition.is_some() {
            self.status = "请先关闭身体分区工具，确认或放弃草稿".into();
            self.mode_menu_open=false;
            return;
        }
        if self.model_open_rx.is_some() || self.bake_rx.is_some() || self.sculpt_camera.is_some() || !self.bake_confirm {
            return;
        }
        let Some(live) = self.shared_rig.get().and_then(|r| r.sculpt.clone()) else {
            self.bake_note = "未识别可生成形态键的头壳".into();
            self.bake_confirm = false;
            return;
        };
        // 生成的是视口里这个模型的形态键，不是命令行选中的默认模型。
        let Some(model_path) = self.current_model() else {
            self.bake_note = "无法确定当前模型".into();
            self.bake_confirm = false;
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        self.bake_rx = Some(rx);
        self.bake_confirm = false;
        self.bake_note = "准备生成…".into();
        std::thread::spawn(move || {
            let result = crate::cli::generate::run(&model_path, keep, Some(live), |msg| {
                let _ = tx.send((false, msg));
            });
            let msg = match result {
                Ok(msg) => msg,
                Err(e) => format!("生成失败：{e:#}"),
            };
            let _ = tx.send((true, msg));
        });
    }
    pub(super) fn poll_bake(&mut self) -> bool {
        let Some(rx) = &self.bake_rx else {
            return false;
        };
        match rx.try_recv() {
            Ok((done, msg)) => {
                self.bake_note = msg;
                if done {
                    self.bake_rx = None;
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(_) => {
                self.bake_note = "生成线程异常终止，请检查备份".into();
                self.bake_rx = None;
                true
            }
        }
    }
    pub(crate) fn start_sculpt(&mut self, index: usize) {
        if self.partition.is_some() {
            self.status = "请先关闭身体分区工具，确认或放弃草稿".into();
            self.mode_menu_open=false;
            return;
        }
        if self.annotation_session_open() || self.sculpt_camera.is_some() || self.bake_rx.is_some() || self.bake_confirm {
            return;
        }
        let Some(rig) = self.shared_rig.get() else {
            return;
        };
        let Some(shared) = &rig.sculpt else { return };
        let mut camera = self.camera.lock().unwrap();
        let mut s = shared.lock().unwrap();
        if self
            .hidden_parts
            .lock()
            .unwrap()
            .contains(&rig.components[s.owner() as usize].name)
        {
            self.status = "请先显示形态键所属对象".into();
            return;
        }
        self.sculpt_camera = Some(*camera);
        self.pending_pick = None;
        self.drag_origin = None;
        self.morph_edit = Some(index);
        s.start(index, &mut camera, *self.viewport_aspect.lock().unwrap());
        s.action("眼睑闭合校准");
        if s.blink.is_none() {
            self.status = s.note.clone();
            *camera = self.sculpt_camera.take().unwrap();
            s.edit = None;
        }
    }
    pub(crate) fn sculpt_pointer(
        &self,
        p: Point<Pixels>,
        press: Option<(bool, bool)>,
        release: bool,
    ) {
        let Some((x, y, w, h)) = self.image_rect else {
            return;
        };
        let Some(s) = self.shared_rig.get().and_then(|r| r.sculpt.clone()) else {
            return;
        };
        let camera = *self.camera.lock().unwrap();
        s.lock().unwrap().pointer(
            [p.x.as_f32() - x, p.y.as_f32() - y],
            [w.max(1.), h.max(1.)],
            camera,
            press,
            release,
            &self.hidden_parts.lock().unwrap(),
        );
    }
    pub(crate) fn sculpt_action(&mut self, action: &str) {
        let Some(s) = self.shared_rig.get().and_then(|r| r.sculpt.clone()) else {
            return;
        };
        let exit = s.lock().unwrap().action(action);
        if exit && let Some(old) = self.sculpt_camera.take() {
            *self.camera.lock().unwrap() = old;
            if let Some(i) = self.morph_edit {
                self.open_morph_editor(i);
            }
        }
    }
    pub(crate) fn sculpt_key(&mut self, key: &str, _control: bool, held: bool) {
        if held {
            return;
        }
        match key {
            "escape" | "\u{1b}" => self.sculpt_action("Esc"),
            _ => {}
        }
    }
}
