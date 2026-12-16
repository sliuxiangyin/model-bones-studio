//! Render thread: owns the WGPU backend off the UI thread, publishes immutable
//! rig data for bone picking and streams rendered frames over a channel.

use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex, OnceLock,
        mpsc::{Receiver, SyncSender, TryRecvError},
    },
};

use glam::Vec3;

use crate::loader::Component;
use crate::pipeline::{emit_report, evaluate_draft_rig, evaluate_skinning};
use crate::pose::{PoseState, RigBind};
use crate::backend::{GpuContext, GpuRenderer, MAX_PICK_POINTS, PickAnswer};
use crate::camera::CameraState;
use crate::report::ArtifactReportSink;
use crate::skeleton::DraftSkeleton;

/// Point-pick request shared from the UI thread to the render thread.
///
/// The UI writes framebuffer pixels it wants sampled; the renderer answers
/// with the component id under each one. The mask itself never crosses the
/// GPU→CPU boundary, so a hover costs a 16-byte map instead of a ~6.5 MB
/// texture readback.
#[derive(Default)]
pub struct PickRequest {
    points: Vec<(u32, u32)>,
    sequence: u64,
}

impl PickRequest {
    /// Ask for the component under one framebuffer pixel. The returned
    /// sequence is echoed back in [`PickAnswer`] so the UI can tell whether
    /// an answer belongs to the request it is waiting for.
    pub fn ask(&mut self, point: (u32, u32)) -> u64 {
        self.points.clear();
        self.points.push(point);
        self.sequence += 1;
        self.sequence
    }

    /// Take the pending request, if any. Returns `None` when nothing was
    /// asked for since the last call.
    pub fn take(&mut self) -> Option<PickRequestData> {
        if self.points.is_empty() {
            return None;
        }
        Some(PickRequestData { sequence: self.sequence, points: std::mem::take(&mut self.points) })
    }
}

/// One taken pick request: the pixels to sample and the sequence to echo.
pub struct PickRequestData {
    pub sequence: u64,
    pub points: Vec<(u32, u32)>,
}

/// Immutable rig data shared from the render thread to the UI thread for
/// bone picking, component labels and pose buttons.
pub struct SharedRig {
    pub skeleton: Arc<DraftSkeleton>,
    pub bind: RigBind,
    pub center: Vec3,
    pub radius: f32,
    /// Component inventory indexed by id (index 0 = background).
    pub components: Vec<Component>,
}

pub type SharedRigHandle = Arc<OnceLock<SharedRig>>;

/// (BGRA bytes for GPUI, optional point-pick answer, frame ms, adapter name).
///
/// In stage-C surface mode `color` is empty: the renderer drew into the
/// swapchain and presented it, so only the on-demand pick answer and
/// timing/status travel back over this channel.
pub type FrameMessage = Result<(Vec<u8>, Option<PickAnswer>, f32, String), String>;

/// Cross-thread handoff for the GUI-owned wgpu surface.
///
/// The GUI thread keeps `SurfaceHost` (and therefore the HWND/Surface) and
/// sends each acquired `SurfaceTexture` here. The renderer thread publishes
/// its `GpuContext` once so the GUI can create/configure that surface.
pub struct SurfaceBridge {
    pub context_tx: SyncSender<GpuContext>,
    pub texture_rx: Receiver<wgpu::SurfaceTexture>,
}

pub fn spawn_renderer(
    camera: Arc<Mutex<CameraState>>,
    // A frame is streamed whenever the picture changes; a point-pick answer is
    // only included when the UI has requested a fresh hover/click sample.
    frame_tx: SyncSender<FrameMessage>,
    pick_request: Arc<Mutex<PickRequest>>,
    rig_summary: Arc<Mutex<Vec<String>>>,
    skin_summary: Arc<Mutex<Vec<String>>>,
    pose: Arc<Mutex<PoseState>>,
    selected_bone: Arc<Mutex<Option<usize>>>,
    selected_part: Arc<Mutex<Option<u32>>>,
    shared_rig: SharedRigHandle,
    hidden_parts: Arc<Mutex<HashSet<String>>>,
    // P2-5 S5: per-shape BlendShape weights, written by the UI sliders. An
    // empty vec means "no morph sidecar"; the renderer then has no shapes and
    // the weights stay irrelevant.
    morph_weights: Arc<Mutex<Vec<f32>>>,
    // Shape names in sidecar order, published back to the UI once the renderer
    // has loaded the sidecar.
    morph_names: Arc<Mutex<Vec<String>>>,
    surface_bridge: Option<SurfaceBridge>,
) {
    std::thread::spawn(move || {        let model_path = match crate::runtime::model_path() {
            Ok(path) => path,
            Err(error) => { let _ = frame_tx.send(Err(format!("Model asset not found: {error:#}"))); return; }
        };
        let mut renderer = match pollster::block_on(GpuRenderer::new(&model_path)) {
            Ok(renderer) => renderer,
            Err(error) => { let _ = frame_tx.send(Err(format!("Model/WGPU initialization failed: {error:#}"))); return; }
        };
        if let Some(bridge) = &surface_bridge {
            let _ = bridge.context_tx.send(renderer.context());
        }
        // Publish the shape names so the UI can build one slider per shape.
        // Reached only after a successful renderer init, so the list is final.
        if let Ok(mut guard) = morph_names.lock() {
            *guard = renderer.morph_names().to_vec();
        }
        // Publish the rig for UI-side picking and pose buttons.
        let _ = shared_rig.set(SharedRig {
            skeleton: renderer.skeleton.clone(),
            bind: RigBind::build(&renderer.skeleton),
            center: renderer.center,
            radius: renderer.radius,
            components: renderer.components().to_vec(),
        });
        // One-shot P1-1 evaluation: structure checks + Blender reference
        // comparison, printed to stdout and surfaced in the inspector panel.
        let reference_path = match crate::runtime::resource("assets/characters/nren-12_p1_rig_v1_sha_axes.json") {
            Ok(path) => path,
            Err(error) => { let _ = frame_tx.send(Err(format!("Rig reference not found: {error:#}"))); return; }
        };
        let sink = ArtifactReportSink::new();
        let (summary, full_report, _passed) = evaluate_draft_rig(&renderer.skeleton, &renderer.landmarks, &reference_path);
        println!("{full_report}");
        emit_report(&sink, &full_report, "p1-1-draft-rig-report.txt");
        if let Ok(mut guard) = rig_summary.lock() {
            *guard = summary;
        }
        // One-shot P1-2 evaluation: weight structure + region checks.
        let (skin_panel, skin_report, _skin_passed) =
            evaluate_skinning(&renderer.weights, &renderer.body_mesh, &renderer.skeleton);
        println!("{skin_report}");
        emit_report(&sink, &skin_report, "p1-2-weights-report.txt");
        if let Ok(mut guard) = skin_summary.lock() {
            *guard = skin_panel;
        }
        let adapter_name = renderer.adapter_name.clone();
        let mut surface_bridge = surface_bridge;
        // Legacy mode renders on demand: only camera/pose/selection/visibility
        // changes or an explicit mask request produce a frame. Stage-C mode is
        // driven by GUI-acquired swapchain textures; each arrival is rendered
        // and presented immediately, with no colour readback in the common case.
        let mut last_hidden: HashSet<String> = HashSet::new();
        let mut last_camera: Option<CameraState> = None;
        let mut last_pose: Option<PoseState> = None;
        let mut last_selected: Option<Option<usize>> = None;
        let mut last_selected_part: Option<Option<u32>> = None;
        let mut last_morph: Vec<f32> = Vec::new();
        loop {
            let mut bridge_disconnected = false;
            let surface_texture = if let Some(bridge) = &surface_bridge {
                match bridge.texture_rx.try_recv() {
                    Ok(texture) => Some(texture),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => {
                        bridge_disconnected = true;
                        None
                    }
                }
            } else {
                None
            };
            if bridge_disconnected {
                // The GUI dropped its surface (failed creation, or legacy
                // fallback). Resume the readback path instead of spinning.
                surface_bridge = None;
                last_camera = None;
                last_pose = None;
                last_selected = None;
                last_selected_part = None;
                last_morph.clear();
                last_hidden.clear();
            }
            if surface_bridge.is_some() && surface_texture.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            }
            let hidden = hidden_parts.lock().map(|guard| guard.clone()).unwrap_or_default();
            let camera = match camera.lock() {
                Ok(camera) => *camera,
                Err(_) => { let _ = frame_tx.send(Err("camera state lock was poisoned".into())); return; }
            };
            let pose_snapshot = match pose.lock() {
                Ok(pose) => pose.clone(),
                Err(_) => { let _ = frame_tx.send(Err("pose state lock was poisoned".into())); return; }
            };
            let selected_snapshot = selected_bone.lock().ok().and_then(|guard| *guard);
            let selected_part_snapshot = selected_part.lock().ok().and_then(|guard| *guard);
            // BlendShape weights: applied by name so the UI never has to know
            // the sidecar ordering.
            let morph_snapshot = morph_weights.lock().map(|guard| guard.clone()).unwrap_or_default();
            if morph_snapshot != last_morph {
                renderer.clear_morph_weights();
                for (index, weight) in morph_snapshot.iter().enumerate() {
                    if *weight > 0.0 {
                        if let Some(name) = renderer.morph_names().get(index).cloned() {
                            renderer.set_morph_weight(&name, *weight);
                        }
                    }
                }
            }
            // The UI asks for specific pixels; the mask itself stays on the GPU.
            let pick = pick_request.lock().ok().and_then(|mut guard| guard.take());
            let dirty = surface_texture.is_some()
                || hidden != last_hidden
                || last_camera != Some(camera)
                || last_pose.as_ref() != Some(&pose_snapshot)
                || last_selected != Some(selected_snapshot)
                || last_selected_part != Some(selected_part_snapshot)
                || last_morph != morph_snapshot
                || pick.is_some();
            if !dirty {
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            }
            if hidden != last_hidden {
                // The scene collection toggles whole GLB nodes. Rebuild the index
                // buffer only when the set actually changes.
                renderer.set_visible_parts(&|node, _| !hidden.contains(node));
            }
            let pick_points = pick.as_ref().map(|request| {
                request
                    .points
                    .iter()
                    .copied()
                    .take(MAX_PICK_POINTS)
                    .collect::<Vec<_>>()
            });
            let frame_result = if let Some(texture) = surface_texture {
                if let Err(error) = renderer.prepare_surface_format(texture.texture.format()) {
                    renderer.present_surface(texture);
                    let _ = frame_tx.send(Err(format!("Unsupported swapchain format: {error:#}")));
                    return;
                }
                let result = {
                    let view = texture.texture.create_view(&wgpu::TextureViewDescriptor::default());
                    renderer.render_interactive(camera, &pose_snapshot, selected_snapshot, selected_part_snapshot, pick_points.as_deref(), Some(&view))
                };
                // Present even if render_interactive returned an error after
                // submitting its command buffer; otherwise the swapchain slot
                // would be discarded and the child window would stay blank.
                renderer.present_surface(texture);
                result
            } else {
                renderer.render_interactive(camera, &pose_snapshot, selected_snapshot, selected_part_snapshot, pick_points.as_deref(), None)
            };
            match frame_result {
                Ok(frame) => {
                    last_hidden = hidden;
                    last_camera = Some(camera);
                    last_pose = Some(pose_snapshot);
                    last_selected = Some(selected_snapshot);
                    last_selected_part = Some(selected_part_snapshot);
                    last_morph = morph_snapshot;
                    let pick_answer = match (pick, frame.pick_ids) {
                        (Some(request), Some(part_ids)) => Some(PickAnswer { sequence: request.sequence, part_ids }),
                        _ => None,
                    };
                    // Blocking send on a capacity-1 channel: a frame carrying a
                    // requested pick must never be dropped, and a slow UI paces
                    // the renderer instead of letting frames pile up. In
                    // surface mode `color` is empty (no readback).
                    if frame_tx.send(Ok((frame.color, pick_answer, frame.elapsed_ms, adapter_name.clone()))).is_err() {
                        return;
                    }
                }
                Err(error) => { let _ = frame_tx.send(Err(format!("WGPU frame failed: {error:#}"))); return; }
            }
        }
    });
}
