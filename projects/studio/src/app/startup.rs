use super::*;

impl StudioPrototype {
    fn search_input(
        window: &mut Window,
        cx: &mut Context<Self>,
        placeholder: &'static str,
        query: fn(&mut Self) -> &mut String,
    ) -> Entity<InputState> {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        cx.subscribe(&input, move |this, entity, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                *query(this) = entity.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();
        input
    }

    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Start far enough back to keep the full character and floor/face markers visible.
        let camera = Arc::new(Mutex::new(CameraState {
            orthographic: false,
            yaw: 0.0,
            pitch: 0.12,
            zoom: 0.70,
            pan_x: 0.0,
            pan_y: 0.0,
        }));
        // Bounded channel (capacity 1) gives the render thread backpressure:
        // at 1280x1280 a full RGBA frame is ~6.5 MB, so an unbounded queue
        // would grow without limit whenever the UI lags behind.
        let (frame_tx, frame_rx) = mpsc::sync_channel(1);
        let shading_mode = Arc::new(Mutex::new(load_shading_mode()));
        let pick_request = Arc::new(Mutex::new(PickRequest::default()));
        let rig_summary = Arc::new(Mutex::new(Vec::new()));
        let skin_summary = Arc::new(Mutex::new(Vec::new()));
        let pose = Arc::new(Mutex::new(PoseState::rest(config::RUNTIME_JOINT_CAPACITY)));
        let pose_overlay = Arc::new(Mutex::new(crate::pose::PoseOverlayState::default()));
        let selected_bone = Arc::new(Mutex::new(None::<usize>));
        let selected_part = Arc::new(Mutex::new(None::<u32>));
        let annotation_overlay =
            Arc::new(Mutex::new(crate::render::AnnotationOverlayState::default()));
        let (render_command_tx, render_command_rx) = mpsc::channel();
        // 权重涂抹通道：UI 提交笔刷请求，渲染线程应用后回传增量供撤销记账。
        let weight_brush_channel = crate::render::WeightBrush::new();
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() && this.interrupt_pose_drag() {
                cx.notify();
            }
            if !window.is_window_active()
                && let Some(w) = this.partition.as_mut()
            {
                w.partition_deactivated();
                cx.notify();
            }
            if !window.is_window_active() && this.annotation_adjust_active {
                this.annotation_cursor = None;
                this.cancel_annotation_drag();
                cx.notify();
            }
            if !window.is_window_active() && this.weight_brush.open {
                this.end_weight_drag();
                cx.notify();
            }
        })
        .detach();
        // With no --input the renderer waits for the first successful open.
        let model_path = crate::runtime::model_path().ok();
        let model_name = model_path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "打开 GLB 模型".to_string());
        // The picker starts in the directory of the current model.
        let model_picker_dir = model_path
            .as_ref()
            .and_then(|path| path.parent())
            .map(|dir| dir.to_path_buf())
            .unwrap_or_default();
        let shared_rig: SharedRigHandle = SharedRigHandle::new();
        let hidden_parts = Arc::new(Mutex::new(HashSet::new()));
        let hidden_bones = Arc::new(Mutex::new(HashSet::new()));
        // P2-5 S5: BlendShape weights shared with the render thread, plus the
        // shape names it publishes once the sidecar is loaded.
        let morph_weights = Arc::new(Mutex::new(Vec::<f32>::new()));
        let morph_names = Arc::new(Mutex::new(Vec::<String>::new()));
        // Each list owns an independent filter, including the two shape searches.
        let morph_search =
            Self::search_input(window, cx, "搜索形态键", |s| &mut s.morph_query);
        let bone_search = Self::search_input(window, cx, "搜索骨骼", |s| &mut s.bone_query);
        let expr_search = Self::search_input(window, cx, "搜索表情", |s| &mut s.expr_query);
        let shape_search =
            Self::search_input(window, cx, "搜索形态键", |s| &mut s.shape_query);
        // Path field of the in-app model picker: it takes a GLB file or the
        // directory to list. Enter applies the text.
        let model_picker_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("GLB 文件或目录"));
        cx.subscribe(
            &model_picker_input,
            |this, _entity, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    this.model_picker_query = this.model_picker_input.read(cx).value().to_string();
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.apply_model_picker_text(cx);
                }
                _ => {}
            },
        )
        .detach();
        // Stage C: the GUI thread owns the HWND/Surface; the renderer thread
        // receives swapchain textures over a bounded channel. Dropping the
        // sender on failure disconnects that channel and resumes readback.
        let (context_tx, context_rx) = mpsc::sync_channel(1);
        let (texture_tx, texture_rx) = mpsc::sync_channel(1);
        let (event_tx, event_rx) = mpsc::channel();
        let native_viewport =
            native_viewport::NativeViewport::new(context_rx, texture_tx, event_tx, event_rx);
        let viewport_aspect = Arc::new(Mutex::new(1.0_f32));
        let view_gizmo_state = Arc::new(Mutex::new(ViewGizmoState::default()));
        // Panel split state shared by the three columns. Every divider drag
        // (and the first layout pass) notifies it; observing re-renders the
        // studio so the native viewport rect and projection aspect follow the
        // new widths on the same frame as the layout.
        let panels_state = cx.new(|_| ResizableState::default());
        cx.observe(&panels_state, |_, _, cx| cx.notify()).detach();
        let measure_first = std::env::var_os("MBS_FIRST_FRAME_ONLY").is_some();
        let (initial, start) = mpsc::channel();
        spawn_renderer(
            start,
            camera.clone(),
            shading_mode.clone(),
            viewport_aspect.clone(),
            view_gizmo_state.clone(),
            frame_tx,
            pick_request.clone(),
            rig_summary.clone(),
            skin_summary.clone(),
            pose.clone(),
            pose_overlay.clone(),
            selected_bone.clone(),
            selected_part.clone(),
            shared_rig.clone(),
            hidden_parts.clone(),
            hidden_bones.clone(),
            morph_weights.clone(),
            morph_names.clone(),
            annotation_overlay.clone(),
            weight_brush_channel.clone(),
            render_command_rx,
            Some(SurfaceBridge {
                context_tx,
                texture_rx,
            }),
        );

        let mut spinner_tick = std::time::Instant::now();
        // Frames are produced on demand; this loop only drains what the render
        // thread sent. The blocking channel send paces the renderer to this
        // cadence, so 16 ms keeps interactive dragging at ~60 fps.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                if this
                    .update(cx, |view, cx| {
                        let mut changed = view.poll_bake();
                        // 权重涂抹：取回渲染线程应用的增量，合并进当前这一笔。
                        changed |= view.poll_weight_brush();
                        changed |= view.shared_rig.validation_changed();
                        if !view.annotation_expanded || !view.annotation_adjust_active || view.correction.open || view.preview_open || view.hand_editor_active() {
                            view.validator_open = false;
                        }
                        if !view.validator_open {
                            view.shared_rig.validation_preview(None);
                        }
                        changed |= view.native_viewport.poll_context();
                        changed |= view.tick_face_clip();
                        if view.poll_annotation_job() {
                            changed = true;
                        }
                        let opening = view.bottom.running;
                        if view.poll_model_open() {
                            changed = true;
                        }

                        #[cfg(windows)]
                        {
                            changed |= view.poll_model_dialog(cx);
                        }
                        changed |= view.poll_hand_editor();
                        // A marker flash keeps re-rendering until its ring has
                        // breathed four times; the overlay pulse alone makes the
                        // renderer redraw, so no camera or data change is needed.
                        changed |= view.tick_annotation_flash();
                        changed |= view.bottom.poll();
                        if view.bottom.running && spinner_tick.elapsed() >= Duration::from_millis(120) {
                            spinner_tick = std::time::Instant::now();
                            changed = true;
                        }
                        if view.poll_auto_detect() {
                            changed = true;
                        }
                        if view.partition.is_none()
                            && view.model_open_rx.is_none()
                            && view.initial.is_none()
                            && !measure_first
                            && view.maybe_start_auto_detect(cx)
                        {
                            changed = true;
                        }
                        if opening && !view.bottom.running
                            && std::env::var_os("MBS_LOAD_PROFILE").is_some()
                            && std::env::var("MBS_PROFILE_OPEN_ONCE").as_deref() == Ok("1")
                        {
                            cx.quit();
                        }
                        if let Some(view_kind) = view.pose_preview_pending {
                            if view.partition.is_none()
                                && view
                                    .shared_rig
                                    .get()
                                    .is_some_and(|r| !r.loading_shapes && !r.loading_textures)
                            {
                                view.enter_app_mode(AppMode::Pose);
                                view.pose_preview_pending = None;
                                view.set_pose_view(view_kind);
                                changed = true;
                            }
                        }
                        if view.weight_preview_pending && view.shared_rig.get().is_some() {
                            view.weight_preview_pending = false;
                            view.toggle_weight_brush(cx);
                            changed = true;
                        }
                        // Native child-window input and swapchain handoff are
                        // pumped on the GPUI UI thread, alongside frame messages.
                        while let Some(event) = view.native_viewport.next_event() {
                            use native_viewport::NativeViewportEvent as Event;
                            if let Some(w) = view.partition.as_mut() {
                                match &event {
                                    Event::KeyDown {
                                        key,
                                        is_held: false,
                                        ..
                                    } if key.eq_ignore_ascii_case(&'s') => {
                                        w.trace_input("native-s-down")
                                    }
                                    Event::MouseDown { .. } => w.trace_input("native-left-down"),
                                    Event::MouseMove { left: true, .. } => {
                                        w.trace_input("native-move-left")
                                    }
                                    Event::MouseUp { .. } => w.trace_input("native-left-up"),
                                    _ => {}
                                }
                            }

                            let Some(point) = (match event {
                                Event::MouseDown { x, y, .. }
                                | Event::RightMouseDown { x, y }
                                | Event::MouseMove { x, y, .. }
                                | Event::MouseUp { x, y } => {
                                    view.native_viewport.window_point(x, y)
                                }
                                Event::Wheel { x, y, .. } => {
                                    view.native_viewport.window_point(x, y)
                                }
                                Event::CaptureLost
                                | Event::KeyUp(_)
                                | Event::KeyDown { .. }
                                | Event::BrushModifier(_)
                                | Event::BrushInterrupted => Some(Point::default()),
                            }) else {
                                continue;
                            };
                            match event {
                                Event::MouseDown {
                                    shift,
                                    control,
                                    alt,
                                    ..
                                } => {
                                    view.viewport_mouse_down_at(
                                        point,
                                        controls::ViewportModifiers {
                                            shift,
                                            control,
                                            alt,
                                        },
                                        cx,
                                    );
                                }
                                Event::RightMouseDown { .. } => {
                                    view.viewport_right_mouse_down_at(point, cx);
                                }
                                Event::KeyUp(key) => {
                                    view.release_annotation_key(&key.to_string());
                                    crate::ui::partition::session::release_key(
                                        view,
                                        &key.to_string(),
                                    );
                                    cx.notify();
                                }
                                Event::BrushModifier(ready) => {
                                    if view.partition.is_none() {
                                        view.brush_modifier(ready)
                                    }
                                }
                                Event::BrushInterrupted | Event::CaptureLost => {
                                    if view.interrupt_pose_drag() {
                                        cx.notify();
                                    }
                                    if matches!(event, Event::BrushInterrupted)
                                        && view.annotation_drag.is_some()
                                    {
                                        view.cancel_annotation_drag();
                                        cx.notify();
                                    }
                                    if let Some(w) = view.partition.as_mut() {
                                        if w.drag_active()
                                            || matches!(event, Event::BrushInterrupted)
                                        {
                                            w.partition_deactivated();
                                        }
                                        view.drag_origin = None;
                                    } else {
                                        view.weight_brush_pointer_up();
                                    }
                                }
                                Event::MouseMove { ready, left, .. } => {
                                    view.viewport_mouse_move_at(point, ready, left, cx)
                                }
                                Event::MouseUp { .. } => view.viewport_mouse_up_at(point, cx),
                                Event::Wheel { delta_y, shift, .. } => {
                                    view.viewport_scroll_at(point, delta_y, shift, cx)
                                }
                                Event::KeyDown {
                                    key,
                                    is_held,
                                    shift,
                                    control,
                                    alt,
                                } => {
                                    let key_text = crate::app::pose_controls::normalize_pose_key(
                                        &key.to_string(),
                                    );
                                    if view.partition.is_some() {
                                        crate::ui::partition::session::press_key(
                                            view, &key_text, is_held, control, shift, alt, cx,
                                        );
                                        continue;
                                    }
                                    if view.mode_key(&key_text, shift || control || alt, is_held) {
                                        cx.notify();
                                        continue;
                                    }
                                    if view.history_key(&key_text, control, shift, alt, is_held) {
                                        cx.notify();
                                        continue;
                                    }
                                    if view.sculpt_camera.is_some() {
                                        view.sculpt_key(&key_text, control, is_held);
                                        cx.notify();
                                        continue;
                                    }
                                    if view.annotation_key(
                                        &key_text,
                                        shift || control || alt,
                                        is_held,
                                    ) {
                                        cx.notify();
                                        continue;
                                    }
                                    // Pose layer first (it consumes R/G/S/X/Y/Z/1/2
                                    // and modal keys); fixed-view shortcuts get the rest.
                                    if !view.handle_pose_key_named(
                                        &key_text, is_held, shift, control, alt,
                                    ) {
                                        view.handle_view_key_named(
                                            &key_text,
                                            is_held,
                                            shift || control || alt,
                                        );
                                    }
                                }
                            }
                            changed = true;
                        }
                        if let Err(error) = view.native_viewport.submit_frame() {
                            view.status = error;
                            changed = true;
                        }
                        while let Ok(message) = view.frame_rx.try_recv() {
                            match message {
                                Ok((pixels, pick_answer, elapsed_ms, adapter)) => {
                                    if measure_first {
                                        cx.quit();
                                        return;
                                    }
                                    // Bytes are already BGRA: the FXAA pass swizzles
                                    // them, so there is no CPU R/B pass any more.
                                    // Only frames that answered a pick request carry
                                    // ids; drop answers to requests already superseded.
                                    if let Some(answer) = pick_answer {
                                        view.resolve_pick(answer);
                                    }
                                    // Stage-C surface frames carry no colour bytes:
                                    // the swapchain was rendered and presented on
                                    // the renderer thread. Only timing/status travel
                                    // back; keep the GPUI image untouched.
                                    if pixels.is_empty() {
                                        view.native_viewport.note_frame_returned();
                                        view.last_render_ms = Some(elapsed_ms);
                                        view.status = format!("WGPU adapter: {adapter} (surface)");
                                        changed = true;
                                    } else if let Some(image) =
                                        RgbaImage::from_raw(WIDTH, HEIGHT, pixels)
                                    {
                                        // NOTE: RgbaImage is only used as a byte
                                        // container here; bytes are already BGRA.
                                        if let Some(previous) =
                                            view.frame.replace(Arc::new(RenderImage::new(vec![
                                                Frame::new(image),
                                            ])))
                                        {
                                            view.previous_frame = Some(previous);
                                        }
                                        view.last_render_ms = Some(elapsed_ms);
                                        view.status = format!("WGPU adapter: {adapter}");
                                        changed = true;
                                    }
                                }
                                Err(error) => {
                                    view.native_viewport.note_frame_returned();
                                    if error.starts_with("Model/WGPU initialization failed") {
                                        view.project_alert = Some(error.clone());
                                    }
                                    view.status = error;
                                    changed = true;
                                }
                            }
                        }
                        // A scene-row flash fades out over SCENE_FLASH_DURATION;
                        // keep re-rendering while it is active so the fade is
                        // visible, then clear it once more so the row returns to
                        // its normal styling.
                        if let Some((_, at)) = view.scene_flash {
                            if at.elapsed() >= SCENE_FLASH_DURATION {
                                view.scene_flash = None;
                            }
                            changed = true;
                        }
                        // Expire transient controller messages after 3 s.
                        if let Some((_, at)) = &view.pose_msg {
                            if at.elapsed().as_secs_f32() >= 3.0 {
                                view.pose_msg = None;
                                changed = true;
                            }
                        }
                        if changed {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        // Dev-only screenshot hook: STUDIO_UI_PREVIEW=bone opens the merged card
        // on the 骨骼 tab; any other value opens the 对象 tab.
        let preview = std::env::var_os("STUDIO_UI_PREVIEW");
        let preview_text = preview.as_deref().and_then(|value| value.to_str());
        let annotation_preview =
            preview_text.is_some_and(|value| value.eq_ignore_ascii_case("annotation"));
        let initial_inspector_tab = match preview_text {
            Some("region") => InspectorTab::Region,
            Some(value) if value.eq_ignore_ascii_case("bone") => InspectorTab::Bone,
            _ => InspectorTab::Object,
        };

        // Closing the host must not interrupt a write or lose a pending edit.
        let owner = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            owner
                .update(cx, |studio, cx| {
                    if !studio.annotation_session_open() {
                        return true;
                    }
                    let close = studio.request_annotation_close();

                    cx.notify();
                    close
                })
                .unwrap_or(true)
        });
        let mut view = Self {
            camera,
            focus: cx.focus_handle(),
            focus_initialized: false,
            drag_origin: None,
            gizmo_hover: None,
            fixed_views: false,
            app_mode: AppMode::Edit,
            mode_menu_open: false,
            mode_menu_rect: Arc::new(Mutex::new(None)),
            shading_mode,
            light_menu_open: false,
            light_menu_rect: Arc::new(Mutex::new(None)),
            frame_rx,
            pick_request,
            frame: None,
            previous_frame: None,
            status: if model_path.is_some() {
                "正在启动渲染器…".into()
            } else {
                "请从顶部打开 GLB 模型".into()
            },
            last_render_ms: None,
            rig_summary,
            skin_summary,
            pose,
            pose_overlay,
            pose_selected: None,
            ik_sliders: None,
            fk_segment: 0,
            fk_sliders: None,
            fk_length_sliders: [None, None],
            fk_toe_sliders: None,
            fk_blend_slider: None,
            foot_sliders: None,
            pose_hover: None,
            pose_show_bones: false,
            pose_panel_expanded: false,
            pose_values: crate::pose::ControllerValues::default(),
            pose_modal: None,
            pose_msg: None,
            pose_cursor: None,
            pose_hand_side: true,
            pose_preview_pending: None,
            weight_preview_pending: false,
            selected_bone,
            selected_part,
            shared_rig,
            image_rect: None,
            viewport_aspect,
            view_gizmo_state,
            panels_state,
            pending_pick: None,
            vertex_query: None,
            scene_scroll: ScrollHandle::new(),
            regions: RegionView::default(),
            initial: Some(initial),
            partition: None,
            region_scroll: ScrollHandle::new(),
            bone_scroll: ScrollHandle::new(),
            scene_flash: None,
            annotation_flash: None,
            hidden_parts,
            solo: None,
            hidden_bones,
            morph_weights,
            morph_names,
            morph_sliders: Vec::new(),
            inspector_tab: initial_inspector_tab,
            tree_root_open: true,
            tree_expanded: HashSet::new(),
            shapes_open: false,
            morph_query: String::new(),
            morph_edit: None,
            part_menu_open: None,
            part_pending: Default::default(),
            body_attachments: Default::default(),
            binding_face_tab: false,
            binding_search: Self::search_input(window, cx, "搜索部位或骨名", |s| &mut s.binding_query),
            binding_query: String::new(),
            binding_scroll: Default::default(),
            drawer_scroll: Default::default(),
            close_binding_prompt: false,
            binding_eyes: [true; 3],
            part_groups_open: [PartKind::Body].into_iter().collect(),

            sculpt_camera: None,
            bake_confirm: false,
            bake_note: String::new(),
            bake_rx: None,
            morph_reset: None,
            morph_search,
            bone_query: String::new(),
            bone_search,
            bone_collapsed: ["hand.l", "hand.r", "head.x"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            // 标注预览不展开对象树，避免形态键滑杆干扰面板截图。
            ui_preview: preview.is_some() && !annotation_preview,
            annotation_overlay,
            annotation_adjust_active: false,
            annotation_suspended: false,
            body_detected: false,
            history: Default::default(),
            weight_brush: weight_brush::WeightBrushState::with_channel(weight_brush_channel),
            weight_sliders: Vec::new(),
            annotation_expanded: false,
            validator_open: false,
            correction: Default::default(),
            preview_open: false,
            preview_tab: Default::default(),
            track_job: None,
            preview_mesh_pending: None,
            expr_query: String::new(),
            expr_search,
            expr_category: Default::default(),
            shape_query: String::new(),
            shape_search,
            shape_selected: None,
            ctrl_group: Default::default(),
            annotation_drag: None,
            annotation_cursor: None,
            annotation_symmetry: false,
            annotation_saved: None,
            face_player: None,
            annotation_job_rx: None,
            shape_restore_pending: true,
            shape_cancel: None,
            annotation_note: String::new(),
            render_command_tx,
            model_path,
            model_name,
            model_open_rx: None,
            model_note: String::new(),
            project_alert: None,
            auto_detect_rx: None,
            body_attempted: false,
            bottom: Default::default(),
            auto_detect_progress: None,
            auto_detect_checked: false,
            hand_editor: Default::default(),
            hand_notes: Default::default(),
            face_draft: None,
            detection_labels: Default::default(),
            #[cfg(windows)]
            dialog: Default::default(),
            model_picker_open: false,
            model_picker_dir,
            model_picker_files: Vec::new(),
            model_picker_input,
            model_picker_query: String::new(),
            model_picker_error: String::new(),
            native_viewport,
        };
        if let Some(path) = view.model_path.clone() {
            view.bottom.open = cfg!(debug_assertions)
                && std::env::var_os("STUDIO_UI_PREVIEW").is_some_and(|v| v == "console");
            view.prepare_partition(path, false, cx);
        }
        // Dev-only: STUDIO_UI_PREVIEW=pose / pose-bones / pose-face /
        // pose-hand / pose-hand-r opens the app directly in pose mode for
        // screenshots and manual checks.
        if let Some(value) = preview.as_deref().and_then(|value| value.to_str()) {
            let lower = value.to_ascii_lowercase();
            if lower.starts_with("pose") {
                view.enter_app_mode(AppMode::Pose);
                if lower == "pose-bones" {
                    view.pose_show_bones = true;
                }
                view.pose_preview_pending = Some(match lower.as_str() {
                    "pose-face" => PoseView::Face,
                    "pose-hand" => PoseView::Hand(true),
                    "pose-hand-r" => PoseView::Hand(false),
                    _ => PoseView::Body,
                });
            } else if lower == "annotation" || lower.starts_with("face-preview") {
                // Dev-only preview of the annotation workspace / face panel:
                // deferred to `maybe_start_auto_detect` because the startup
                // model load still owns `model_open_rx` at construction time.
            } else if lower == "model" {
                // Dev-only preview of the GLB picker.
                view.open_model_picker(window, cx);
            } else if lower == "weight" {
                // Dev-only preview of the weight brush drawer; opens once the
                // model is published (pairs with `--input`).
                view.weight_preview_pending = true;
            }
        }
        view
    }
}
