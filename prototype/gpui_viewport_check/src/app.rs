use std::{
    collections::HashSet,
    sync::{Arc, Mutex, OnceLock, mpsc},
    time::{Duration, Instant},
};

use glam::{Mat4, Vec3};
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::{Point, *};
use image::{Frame, RgbaImage};

use crate::{
    config::{self, BONE_PICK_RADIUS_PX, HEIGHT, LEFT_PANEL_WIDTH, RIGHT_PANEL_WIDTH,
        STATUS_BAR_HEIGHT, TOP_BAR_HEIGHT, VIEWPORT_TOOLBAR_HEIGHT, WIDTH},
    pose::{compute_joint_matrices, PoseState},
    render::{compute_view_projection, project_to_screen, spawn_renderer, CameraState, FrameMessage, PickRequest, SharedRigHandle, SurfaceBridge},
};

pub(crate) mod controls;
pub(crate) mod native_viewport;

#[derive(Clone, Copy)]
pub(crate) enum DragMode {
    Orbit,
    Pan,
    /// Rotate the selected bone around one bind-local axis
    /// (0 = +X flexion, 1 = +Y twist, 2 = +Z bend).
    BoneRotate { axis: usize },
}

/// A component pick waiting for the render thread's answer.
pub(crate) struct PendingPick {
    /// Sequence of the request this answer must carry.
    pub(crate) sequence: u64,
}

/// How long the scene-collection row of a freshly picked component stays
/// highlighted before the flash is cleared.
pub(crate) const SCENE_FLASH_DURATION: Duration = Duration::from_secs(1);

pub(crate) struct StudioPrototype {
    pub(crate) camera: Arc<Mutex<CameraState>>,
    pub(crate) focus: FocusHandle,
    pub(crate) focus_initialized: bool,
    pub(crate) drag_origin: Option<(Point<Pixels>, DragMode)>,
    pub(crate) fixed_views: bool,
    pub(crate) frame_rx: mpsc::Receiver<FrameMessage>,
    /// UI → render thread point-pick requests. The component-id mask never
    /// leaves the GPU; only the id under the asked pixel comes back.
    pub(crate) pick_request: Arc<Mutex<PickRequest>>,
    pub(crate) frame: Option<Arc<RenderImage>>,
    pub(crate) previous_frame: Option<Arc<RenderImage>>,
    pub(crate) status: String,
    pub(crate) last_render_ms: Option<f32>,
    /// One-shot P1-1 draft-rig summary from the renderer thread: structure
    /// check results and Blender reference deviations for the inspector.
    pub(crate) rig_summary: Arc<Mutex<Vec<String>>>,
    /// One-shot P1-2 skin-weight summary for the inspector.
    pub(crate) skin_summary: Arc<Mutex<Vec<String>>>,
    /// P1-3 pose state, shared with the render thread (per-frame LBS).
    pub(crate) pose: Arc<Mutex<PoseState>>,
    /// Selected bone index (whole-skeleton indexing), shared for overlay
    /// highlighting.
    pub(crate) selected_bone: Arc<Mutex<Option<usize>>>,
    /// Selected component id (0 = none), shared so the renderer can outline it.
    pub(crate) selected_part: Arc<Mutex<Option<u32>>>,
    /// Rig data published by the render thread for picking and probe buttons.
    pub(crate) shared_rig: SharedRigHandle,
    /// Last-known 640×640 image rect inside the window: (x0, y0, scale),
    /// updated every render so mouse clicks map onto image pixels.
    pub(crate) image_rect: Option<(f32, f32, f32)>,
    /// Window-space position of a click whose component selection is waiting
    /// for a fresh mask; resolved in the UI loop when that frame arrives.
    pub(crate) pending_pick: Option<PendingPick>,
    /// Scroll target for the inspector's scene collection: a fresh component
    /// pick scrolls its row into view.
    pub(crate) scene_scroll: ScrollHandle,
    /// Component id + timestamp of the last click pick. The matching scene row
    /// is highlighted until SCENE_FLASH_DURATION elapses.
    pub(crate) scene_flash: Option<(u32, Instant)>,
    /// GLB node names hidden by the inspector's scene collection. Shared with
    /// the render thread, which rebuilds the index buffer only on change.
    pub(crate) hidden_parts: Arc<Mutex<HashSet<String>>>,
    /// P2-5 S5: per-shape BlendShape weights (0..=1), indexed by shape order.
    /// Shared with the render thread, which uploads them to the GPU.
    pub(crate) morph_weights: Arc<Mutex<Vec<f32>>>,
    /// Shape names in sidecar order, published by the render thread once the
    /// morph sidecar is loaded. Empty until then, and empty when the model has
    /// no morph sidecar at all.
    pub(crate) morph_names: Arc<Mutex<Vec<String>>>,
    /// One GPUI slider entity per shape, created lazily once the render thread
    /// publishes `morph_names`. Kept here so GPUI retains the state across
    /// frames; each slider's `Change` event writes back into `morph_weights`.
    pub(crate) morph_sliders: Vec<Entity<SliderState>>,
    /// Windows child HWND + GUI-owned wgpu surface (stage C). Falls back to
    /// the readback path when disabled or when surface setup fails.
    pub(crate) native_viewport: native_viewport::NativeViewport,
}

impl StudioPrototype {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        // Start far enough back to keep the full character and floor/face markers visible.
        let camera = Arc::new(Mutex::new(CameraState {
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
        let pick_request = Arc::new(Mutex::new(PickRequest::default()));
        let rig_summary = Arc::new(Mutex::new(Vec::new()));
        let skin_summary = Arc::new(Mutex::new(Vec::new()));
        let pose = Arc::new(Mutex::new(PoseState::rest(config::JOINT_COUNT)));
        let selected_bone = Arc::new(Mutex::new(None::<usize>));
        let selected_part = Arc::new(Mutex::new(None::<u32>));
        let shared_rig: SharedRigHandle = Arc::new(OnceLock::new());
        let hidden_parts = Arc::new(Mutex::new(HashSet::new()));
        // P2-5 S5: BlendShape weights shared with the render thread, plus the
        // shape names it publishes once the sidecar is loaded.
        let morph_weights = Arc::new(Mutex::new(Vec::<f32>::new()));
        let morph_names = Arc::new(Mutex::new(Vec::<String>::new()));
        // Stage C: the GUI thread owns the HWND/Surface; the renderer thread
        // receives swapchain textures over a bounded channel. Dropping the
        // sender on failure disconnects that channel and resumes readback.
        let (context_tx, context_rx) = mpsc::sync_channel(1);
        let (texture_tx, texture_rx) = mpsc::sync_channel(1);
        let (event_tx, event_rx) = mpsc::channel();
        let native_viewport =
            native_viewport::NativeViewport::new(context_rx, texture_tx, event_tx, event_rx);
        spawn_renderer(
            camera.clone(),
            frame_tx,
            pick_request.clone(),
            rig_summary.clone(),
            skin_summary.clone(),
            pose.clone(),
            selected_bone.clone(),
            selected_part.clone(),
            shared_rig.clone(),
            hidden_parts.clone(),
            morph_weights.clone(),
            morph_names.clone(),
            Some(SurfaceBridge { context_tx, texture_rx }),
        );

        // Frames are produced on demand; this loop only drains what the render
        // thread sent. The blocking channel send paces the renderer to this
        // cadence, so 16 ms keeps interactive dragging at ~60 fps.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            if this
                .update(cx, |view, cx| {
                    let mut changed = false;
                    // Native child-window input and swapchain handoff are
                    // pumped on the GPUI UI thread, alongside frame messages.
                    while let Some(event) = view.native_viewport.next_event() {
                        use native_viewport::NativeViewportEvent as Event;
                        let Some(point) = (match event {
                            Event::MouseDown { x, y, .. }
                            | Event::MouseMove { x, y }
                            | Event::MouseUp { x, y } => view.native_viewport.window_point(x, y),
                            Event::Wheel { x, y, .. } => view.native_viewport.window_point(x, y),
                            Event::KeyDown { .. } => Some(Point::default()),
                        }) else { continue };
                        match event {
                            Event::MouseDown { shift, control, alt, .. } => {
                                view.viewport_mouse_down_at(
                                    point,
                                    controls::ViewportModifiers { shift, control, alt },
                                    cx,
                                );
                            }
                            Event::MouseMove { .. } => view.viewport_mouse_move_at(point, cx),
                            Event::MouseUp { .. } => view.viewport_mouse_up_at(point, cx),
                            Event::Wheel { delta_y, .. } => {
                                view.viewport_scroll_at(point, delta_y, cx)
                            }
                            Event::KeyDown { key, is_held, shift, control, alt } => {
                                let key_text = key.to_string();
                                view.handle_view_key_named(
                                    &key_text,
                                    is_held,
                                    shift || control || alt,
                                );
                                view.handle_pose_key_named(&key_text, is_held, shift);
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
                                } else if let Some(image) = RgbaImage::from_raw(WIDTH, HEIGHT, pixels) {
                                    // NOTE: RgbaImage is only used as a byte
                                    // container here; bytes are already BGRA.
                                    if let Some(previous) = view.frame.replace(Arc::new(
                                        RenderImage::new(vec![Frame::new(image)]),
                                    )) {
                                        view.previous_frame = Some(previous);
                                    }
                                    view.last_render_ms = Some(elapsed_ms);
                                    view.status = format!("WGPU adapter: {adapter}");
                                    changed = true;
                                }
                            }
                            Err(error) => {
                                view.native_viewport.note_frame_returned();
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
                    if changed {
                        cx.notify();
                    }
                })
                .is_err()
            {
                break;
            }
        })
        .detach();

        Self {
            camera,
            focus: cx.focus_handle(),
            focus_initialized: false,
            drag_origin: None,
            fixed_views: false,
            frame_rx,
            pick_request,
            frame: None,
            previous_frame: None,
            status: "Starting WGPU renderer…".to_string(),
            last_render_ms: None,
            rig_summary,
            skin_summary,
            pose,
            selected_bone,
            selected_part,
            shared_rig,
            image_rect: None,
            pending_pick: None,
            scene_scroll: ScrollHandle::new(),
            scene_flash: None,
            hidden_parts,
            morph_weights,
            morph_names,
            morph_sliders: Vec::new(),
            native_viewport,
        }
    }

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
        if names.is_empty() || names.len() == self.morph_sliders.len() {
            return;
        }
        self.morph_sliders.clear();
        for (index, _name) in names.iter().enumerate() {
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(0.0)
                    .max(1.0)
                    .step(0.01)
            });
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
    pub(crate) fn selected(&self) -> Option<usize> {
        self.selected_bone.lock().ok().and_then(|guard| *guard)
    }

    pub(crate) fn set_selected(&self, index: Option<usize>) {
        if let Ok(mut guard) = self.selected_bone.lock() {
            *guard = index;
        }
    }

    pub(crate) fn selected_part(&self) -> Option<u32> {
        self.selected_part.lock().ok().and_then(|guard| *guard).filter(|id| *id != 0)
    }

    pub(crate) fn set_selected_part(&mut self, id: Option<u32>) {
        let id = id.filter(|value| *value != 0);
        if let Ok(mut guard) = self.selected_part.lock() {
            *guard = id;
        }
        // A click pick reveals the matching scene row and flashes it once.
        // Points that hit empty space clear the selection without a flash.
        self.scene_flash = id.map(|part| (part, Instant::now()));
        if let Some(part) = id {
            self.scene_scroll.scroll_to_item(part.saturating_sub(1) as usize);
        }
    }

    /// Ask the render thread for the component under a window-space point.
    ///
    /// The component-id mask stays on the GPU: only the pixel under the
    /// cursor is sampled, and the answer arrives with the next frame. A point
    /// outside the viewport image resolves immediately, so empty space never
    /// selects anything.
    pub(crate) fn request_pick(&mut self, position: Point<Pixels>) {
        let Some((x, y)) = self.image_pixel(position) else {
            self.pending_pick = None;
            self.set_selected_part(None);
            return;
        };
        let Ok(mut request) = self.pick_request.lock() else { return };
        let sequence = request.ask((x as u32, y as u32));
        drop(request);
        self.pending_pick = Some(PendingPick { sequence });
    }

    /// Apply a pick answer, if it belongs to the request still outstanding.
    ///
    /// The id comes from the same frame the request was rendered with, so a
    /// click always selects what was on screen when it landed. Answers to
    /// superseded requests are dropped rather than applied late.
    pub(crate) fn resolve_pick(&mut self, answer: crate::render::PickAnswer) {
        let Some(_pending) = self.pending_pick.take_if(|pending| pending.sequence == answer.sequence) else {
            return;
        };
        let picked = answer.part_ids.first().copied().filter(|id| *id != 0);
        self.set_selected_part(picked);
    }

    /// Map a window-space click onto 640×640 image pixels.
    pub(crate) fn image_pixel(&self, click: Point<Pixels>) -> Option<(f32, f32)> {
        let (x0, y0, scale) = self.image_rect?;
        let x = (click.x.as_f32() - x0) / scale;
        let y = (click.y.as_f32() - y0) / scale;
        if x < 0.0 || y < 0.0 || x >= WIDTH as f32 || y >= HEIGHT as f32 {
            return None;
        }
        Some((x, y))
    }

    /// Pick the posed bone nearest to the click in screen space.
    pub(crate) fn pick_bone(&self, click: Point<Pixels>) -> Option<usize> {
        let (px, py) = self.image_pixel(click)?;
        let scale = self.image_rect.map(|(_, _, scale)| scale).unwrap_or(1.0);
        let pick_radius = BONE_PICK_RADIUS_PX / scale.max(0.05);
        let rig = self.shared_rig.get()?;
        let camera = *self.camera.lock().ok()?;
        let pose = self.pose.lock().ok()?.clone();
        let joints = compute_joint_matrices(&rig.bind, &pose);
        let view_projection = compute_view_projection(camera, rig.center, rig.radius);
        let mut best: Option<(usize, f32)> = None;
        for (index, bone) in rig.skeleton.bones.iter().enumerate() {
            let joint = joints.get(index).copied().unwrap_or(Mat4::IDENTITY);
            let posed_head = joint.transform_point3(bone.head);
            let posed_tail = joint.transform_point3(bone.tail);
            // SHA (X,Y,Z) -> GLB scene (X,Y-up,Z-forward).
            let head_scene = Vec3::new(posed_head.x, posed_head.z, -posed_head.y);
            let tail_scene = Vec3::new(posed_tail.x, posed_tail.z, -posed_tail.y);
            let Some((hx, hy, _)) = project_to_screen(head_scene, view_projection) else { continue };
            let Some((tx, ty, _)) = project_to_screen(tail_scene, view_projection) else { continue };
            let distance = point_segment_distance_2d(px, py, hx as f32, hy as f32, tx as f32, ty as f32);
            if distance < pick_radius && best.map(|(_, best_distance)| distance < best_distance).unwrap_or(true) {
                best = Some((index, distance));
            }
        }
        best.map(|(index, _)| index)
    }

    pub(crate) fn handle_pose_key(&mut self, event: &gpui_kit::KeyDownEvent) {
        let key = event.keystroke.key.to_ascii_lowercase();
        self.handle_pose_key_named(&key, event.is_held, event.keystroke.modifiers.shift);
    }

    /// Same reset shortcuts, without depending on a GPUI event so the native
    /// child window can forward its own `WM_KEYDOWN`.
    pub(crate) fn handle_pose_key_named(&mut self, key: &str, is_held: bool, shift: bool) {
        if is_held || key.to_ascii_lowercase() != "r" {
            return;
        }
        if shift {
            if let Ok(mut pose) = self.pose.lock() {
                pose.reset_all();
            }
        } else if let Some(index) = self.selected() {
            if let Ok(mut pose) = self.pose.lock() {
                pose.reset_bone(index);
            }
        }
    }

    pub(crate) fn orbit(&mut self, dx: f32, dy: f32) {
        if let Ok(mut camera) = self.camera.lock() {
            // Screen-space drag: dragging left (dx < 0) must turn the model left,
            // so yaw moves opposite to the pointer delta.
            camera.yaw -= dx * 0.012;
            camera.pitch = (camera.pitch + dy * 0.012).clamp(-1.2, 1.2);
        }
    }

    pub(crate) fn pan(&mut self, dx: f32, dy: f32) {
        if let Ok(mut camera) = self.camera.lock() {
            // Use the displayed image width, not the framebuffer width, so the
            // drag-to-pan feel stays the same after WIDTH/HEIGHT changed.
            let shown_w = self.image_rect.map(|(_, _, scale)| WIDTH as f32 * scale).unwrap_or(WIDTH as f32);
            let shown_h = self.image_rect.map(|(_, _, scale)| HEIGHT as f32 * scale).unwrap_or(HEIGHT as f32);
            camera.pan_x = (camera.pan_x - dx / shown_w.max(1.0) * 0.8284271).clamp(-2.0, 2.0);
            camera.pan_y = (camera.pan_y + dy / shown_h.max(1.0) * 0.8284271).clamp(-2.0, 2.0);
        }
    }

    /// Wheel zoom. With a cursor position (640×640 image pixels) the world
    /// point under the cursor stays put; without one it zooms about the
    /// current view target (screen center).
    pub(crate) fn zoom(&mut self, delta_y: f32, cursor: Option<(f32, f32)>) {
        if let Ok(mut camera) = self.camera.lock() {
            // Raise the zoom-in ceiling so the face / local detail can be inspected up close.
            let previous = camera.zoom;
            camera.zoom = (previous * (1.0 + delta_y * 0.004)).clamp(0.45, 6.0);
            let Some((px, py)) = cursor else { return };
            // Camera distance is proportional to 1/zoom, so d/d' = zoom'/zoom.
            let ratio = camera.zoom / previous;
            if (ratio - 1.0).abs() < f32::EPSILON {
                return;
            }
            // Same NDC convention as camera::project_to_screen.
            let ndc_x = (px / WIDTH as f32) * 2.0 - 1.0;
            let ndc_y = 1.0 - (py / HEIGHT as f32) * 2.0;
            // Pan is measured in view-plane widths (camera.rs scales it by
            // 2·tan(fov/2)·distance), so the target moves toward the cursor by
            // its NDC offset times the distance the zoom took away.
            let aspect = WIDTH as f32 / HEIGHT as f32;
            camera.pan_x = (camera.pan_x * ratio + ndc_x * aspect * (ratio - 1.0) * 0.5).clamp(-2.0, 2.0);
            camera.pan_y = (camera.pan_y * ratio + ndc_y * (ratio - 1.0) * 0.5).clamp(-2.0, 2.0);
        }
    }

    pub(crate) fn set_view(&mut self, yaw: f32, pitch: f32) {
        if let Ok(mut camera) = self.camera.lock() {
            camera.yaw = yaw;
            camera.pitch = pitch;
        }
    }

    pub(crate) fn toggle_fixed_views(&mut self) {
        self.fixed_views = !self.fixed_views;
        if self.fixed_views {
            if let Ok(mut camera) = self.camera.lock() {
                camera.yaw = (camera.yaw / std::f32::consts::FRAC_PI_2).round() * std::f32::consts::FRAC_PI_2;
                camera.pitch = 0.0;
            }
            self.drag_origin = None;
        }
    }

    pub(crate) fn handle_view_key(&mut self, event: &gpui_kit::KeyDownEvent) {
        let key = event.keystroke.key.to_ascii_lowercase();
        self.handle_view_key_named(&key, event.is_held, event.keystroke.modifiers.modified());
    }

    /// Fixed-view number shortcuts, decoupled from GPUI events so the native
    /// child window can reuse them while it has keyboard focus.
    pub(crate) fn handle_view_key_named(&mut self, key: &str, is_held: bool, modified: bool) {
        if !self.fixed_views || is_held || modified {
            return;
        }
        match key.to_ascii_lowercase().as_str() {
            "numpad8" | "kp_8" | "kp8" | "8" => self.set_view(0.0, 0.0),
            "numpad2" | "kp_2" | "kp2" | "2" => self.set_view(std::f32::consts::PI, 0.0),
            "numpad4" | "kp_4" | "kp4" | "4" => self.set_view(std::f32::consts::FRAC_PI_2, 0.0),
            "numpad6" | "kp_6" | "kp6" | "6" => self.set_view(-std::f32::consts::FRAC_PI_2, 0.0),
            "numpad7" | "kp_7" | "kp7" | "7" => self.set_view(0.0, std::f32::consts::FRAC_PI_2),
            "numpad9" | "kp_9" | "kp9" | "9" => self.set_view(0.0, -std::f32::consts::FRAC_PI_2),
            _ => {}
        }
    }
    /// Keep the viewport image rect in sync with the window layout so mouse
    /// clicks map onto image pixels.
    pub(crate) fn sync_image_rect(&mut self, window: &Window) {
        let window_size = window.bounds().size;
        let area_w = (window_size.width - px(LEFT_PANEL_WIDTH) - px(RIGHT_PANEL_WIDTH)).max(px(1.)).as_f32();
        let area_h = (window_size.height - px(TOP_BAR_HEIGHT) - px(VIEWPORT_TOOLBAR_HEIGHT) - px(STATUS_BAR_HEIGHT)).max(px(1.)).as_f32();
        let scale = (area_w / WIDTH as f32).min(area_h / HEIGHT as f32).max(0.05);
        let image_w = WIDTH as f32 * scale;
        let image_h = HEIGHT as f32 * scale;
        let x0 = LEFT_PANEL_WIDTH + (area_w - image_w) * 0.5;
        let y0 = TOP_BAR_HEIGHT + VIEWPORT_TOOLBAR_HEIGHT + (area_h - image_h) * 0.5;
        let rect = (x0, y0, scale);
        self.image_rect = Some(rect);
        if let Err(error) = self.native_viewport.sync(window, Some(rect)) {
            self.status = format!("Viewport surface: {error}");
        }
    }
    /// P1-3 pose panel: selected bone and its local axis angles.
    pub(crate) fn pose_panel_lines(&self) -> Vec<String> {
        let mut pose_panel_lines: Vec<String> = vec!["姿态 · P1-3 草稿".to_string()];
        // Component selection gets a persistent textual home next to the bone
        // state, complementing the floating label in the viewport.
        match self.selected_part().and_then(|id| {
            self.shared_rig
                .get()
                .and_then(|rig| rig.components.get(id as usize))
                .map(|component| component.name.clone())
        }) {
            Some(name) => pose_panel_lines.push(format!("已选组件：{name}")),
            None => pose_panel_lines.push("已选组件：无".to_string()),
        }
        match self.selected() {
            Some(index) => {
                let bone_name = self
                    .shared_rig
                    .get()
                    .and_then(|rig| rig.skeleton.bones.get(index))
                    .map(|bone| bone.name.clone())
                    .unwrap_or_else(|| "?".to_string());
                let angles = self.pose.lock().map(|pose| pose.axis_degrees(index)).unwrap_or([0.0; 3]);
                pose_panel_lines.push(format!("选中骨骼：{bone_name}"));
                pose_panel_lines.push(format!(
                    "局部 X {:+.1}° Y {:+.1}° Z {:+.1}°",
                    angles[0], angles[1], angles[2]
                ));
                pose_panel_lines.push("Alt+拖动：X · +Shift：Y · +Ctrl：Z".to_string());
                pose_panel_lines.push("R 复位骨骼 · Shift+R 全部复位".to_string());
            }
            None => {
                pose_panel_lines.push("未选中骨骼".to_string());
                pose_panel_lines.push("点击视口可选中骨骼与组件".to_string());
                pose_panel_lines.push("Alt+拖动旋转 · R 复位".to_string());
            }
        }
        pose_panel_lines
    }
}

fn point_segment_distance_2d(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let length_squared = dx * dx + dy * dy;
    if length_squared <= 1e-9 {
        return ((px - ax) * (px - ax) + (py - ay) * (py - ay)).sqrt();
    }
    let t = (((px - ax) * dx + (py - ay) * dy) / length_squared).clamp(0.0, 1.0);
    let closest_x = ax + t * dx;
    let closest_y = ay + t * dy;
    ((px - closest_x) * (px - closest_x) + (py - closest_y) * (py - closest_y)).sqrt()
}
