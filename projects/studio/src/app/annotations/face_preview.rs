//! Preview jobs never commit annotations or replace the mesh.
use super::{AnnotationJobEvent, StudioPrototype, mpsc};
use model_core::{
    annotation::{AnnotationPoint, AnnotationSet},
    face::{
        expression_set::ExpressionSet,
        jaw_package::{PreviewPose, preview_set},
        rig_fit::LocatorInputs,
    },
};
use std::sync::Arc;

#[path = "shape_batch.rs"]
mod shape_batch;

enum Output {
    Batch(shape_batch::Ready),
    Bones(
        ExpressionSet,
        Vec<PreviewPose>,
        Arc<model_core::face::control_rig::ControlLayout>,
    ),
    Mesh(
        ExpressionSet,
        model_core::face::morph::MorphRuntime,
        &'static str,
    ),
}

#[test]
fn empty_face_draft_is_invalid() {
    assert!(model_core::face::jaw_package::validate_face_draft(&[]).is_err());
}

pub(crate) struct PreviewResult {
    locators: Arc<LocatorInputs>,
    points: Vec<AnnotationPoint>,
    poses: Result<Output, String>,
}

impl PreviewResult {
    pub(super) fn publish(self, app: &mut StudioPrototype) -> String {
        let current = app.shared_rig.get().is_some_and(|r| {
            app.current_model().as_ref() == Some(&r.model_path)
                && Arc::ptr_eq(&r.face_locators, &self.locators)
        });
        if !current || !app.part_pending.is_empty() {
            return "模型或部件已更改，请重新预览".into();
        }
        let poses = match self.poses {
            Ok(Output::Batch(batch)) => {
                return batch
                    .publish(app, self.points)
                    .unwrap_or_else(|e| format!("形态键未更新 · {e:#}"));
            }
            Ok(poses) => poses,
            Err(message) => return message,
        };
        let config = if let Output::Bones(set, ..) = &poses {
            match app
                .current_model()
                .map(|model| super::control_editor::load_config(&model, *set))
            {
                Some(Ok(c)) => c,
                Some(Err(e)) => return format!("读取控制器失败 · {e:#}"),
                None => return "模型不可用".into(),
            }
        } else {
            Default::default()
        };
        let mesh_note = match &poses {
            Output::Mesh(_, _, note) => Some(*note),
            Output::Bones(..) | Output::Batch(_) => None,
        };
        if app
            .annotation_overlay
            .lock()
            .is_ok_and(|mut state| match poses {
                Output::Batch(_) => unreachable!(),
                Output::Bones(set, poses, layout) => {
                    let ok = state.publish_face_preview(self.points, poses);
                    if ok {
                        state.expression_set = set;
                        state.control_layout = Some(layout);
                        state.rig_config = config;
                    }
                    ok
                }
                Output::Mesh(set, runtime, _) => {
                    state.expression_set == set && state.publish_preview_mesh(&self.points, runtime)
                }
            })
        {
            if let Some(note) = mesh_note {
                format!("{note}未分侧眼球和未分上下的牙齿不参与预览，标注点保持静止。")
            } else {
                "仅预览变形骨，金点表示骨段起点。修改面部点后请重新预览。".into()
            }
        } else {
            "面部标注已更改或不可用，请重新预览".into()
        }
    }
}

// Use the same orthographic height as the renderer. Pan is measured in viewport heights.
fn face_frame(
    center: glam::Vec3,
    radius: f32,
    aspect: f32,
    visible: f32,
    points: impl Iterator<Item = glam::Vec3>,
) -> Option<crate::render::CameraState> {
    use glam::Vec2;
    if !(radius > 0. && aspect > 0. && visible > 0. && visible <= 1.) {
        return None;
    }
    let mut lo = Vec2::splat(f32::INFINITY);
    let mut hi = -lo;
    for point in points.filter(|p| p.is_finite()) {
        let pos = Vec2::new(point.x, point.z);
        lo = lo.min(pos);
        hi = hi.max(pos);
    }
    let size = hi - lo;
    if size.min_element() <= 0. {
        return None;
    }
    let height = (size.y.max(size.x / (aspect * visible))) * 1.65;
    let offset = ((lo + hi) * 0.5 - center.truncate()) / height;
    let view = crate::render::CameraState {
        orthographic: true,
        yaw: 0.,
        pitch: 0.,
        zoom: radius * 3.2 * 2. * std::f32::consts::FRAC_PI_8.tan() / height,
        pan_x: offset.x + (1. - visible) * aspect * 0.5,
        pan_y: offset.y,
    };
    (view.zoom.is_finite() && view.zoom > 0. && offset.is_finite()).then_some(view)
}

#[test]
fn face_frame_centers_uncovered_viewport() {
    use glam::Vec3;
    let center = Vec3::new(0.12, 0.8, -0.1);
    let points = [Vec3::new(-0.15, -0.16, 1.4), Vec3::new(0.25, -0.22, 1.8)];
    for (aspect, visible) in [(1.6, 0.7), (0.9, 0.4), (2., 1.)] {
        let camera = face_frame(center, 1., aspect, visible, points.into_iter()).unwrap();
        let proj = super::compute_view_projection_aspect(camera, center, 1., aspect);
        let [a, b] = points.map(|p| proj.project_point3(Vec3::new(p.x, p.z, -p.y)));
        let mid = (a + b) * 0.5;
        assert!((mid.x - (visible - 1.)).abs() < 1e-5 && mid.y.abs() < 1e-5);
        assert!(a.x > -1. && b.x < 2. * visible - 1. && a.y > -1. && b.y < 1.);
    }
    assert!(face_frame(center, 1., 1., 1., std::iter::empty()).is_none());
}

impl StudioPrototype {
    pub(crate) fn frame_face_controls(&self) {
        let (Some(rig), Some((_, _, width, _)), Some(visible)) = (
            self.shared_rig.get(),
            self.image_rect,
            self.face_view_width(),
        ) else {
            return;
        };
        let Ok(aspect) = self.viewport_aspect.lock().map(|v| *v) else {
            return;
        };
        let state = self.annotation_state();
        let points = state
            .points
            .iter()
            .filter(|p| p.valid && p.set == AnnotationSet::Face)
            .map(|p| p.position);
        if let Some(view) = face_frame(rig.center, rig.radius, aspect, visible / width, points)
            && let Ok(mut camera) = self.camera.lock()
        {
            *camera = view;
        }
    }

    pub(crate) fn adjust_face_control(&mut self, delta: Option<f32>, auto: bool) {
        self.face_player = None;
        let apply = || -> anyhow::Result<()> {
            let mut state = self
                .annotation_overlay
                .lock()
                .map_err(|_| anyhow::anyhow!("预览不可用"))?;
            anyhow::ensure!(state.preview_mesh.is_some(), "请先计算网格");
            let rig = model_core::face::control_rig::ControlRig::embedded()?;
            let mut c = state.preview_controls.clone().unwrap_or_else(|| {
                model_core::face::control_rig::Controls::for_set(
                    state.expression_set,
                    state.preview_names().unwrap_or_default(),
                )
            });
            let pose = state
                .preview_pose()
                .ok_or_else(|| anyhow::anyhow!("姿态不可用"))?
                .label
                .clone();
            if let Some(step) = delta {
                let target = state
                    .active_control_name()
                    .ok_or_else(|| anyhow::anyhow!("请先选择表情或控制器"))?;
                if auto {
                    let next = (rig.auto_close(&c)? + step).clamp(0., 1.);
                    rig.set_auto_close(&mut c, next)?;
                } else {
                    let next =
                        (rig.amount(&c, &target)? + step).clamp(rig.minimum(&c, &target), 1.);
                    rig.set(&mut c, &target, next)?;
                }
                state.preview_controls = Some(c);
                state.custom_slider = None;
                state.control_drag = None;
            } else if state.preview_controls.is_some() {
                state.preview_controls = None;
                state.control_selected = None;
                state.control_hover = None;
            } else {
                if state.preview_index != 0 {
                    rig.set(&mut c, &pose, 1.)?;
                }
                state.preview_controls = Some(c);
            }
            state.show_face = true;
            state.touch();
            Ok(())
        };
        if let Err(e) = apply() {
            self.annotation_note = e.to_string();
        }
    }

    pub(crate) fn step_face_preview(&mut self, delta: i32) {
        if let Ok(mut state) = self.annotation_overlay.lock() {
            state.step_preview(delta);
        }
    }

    pub(crate) fn toggle_face_preview(&mut self, mesh: bool) {
        self.request_face_preview(mesh, None);
    }
    pub(crate) fn request_face_preview(&mut self, mesh: bool, preset: Option<ExpressionSet>) {
        if self.annotation_busy() {
            return;
        }
        let snapshot = self.annotation_state();
        if mesh && snapshot.preview_mesh.is_some() {
            if let Ok(mut state) = self.annotation_overlay.lock() {
                state.saved_shape_sets.clear();
                state.set_shape_mix(Default::default(), None);
                state.preview_mesh = None;
                state.preview_controls = None;
                state.touch();
                self.annotation_note.clear();
            }
            return;
        }
        if preset.is_none() && !mesh && snapshot.face_preview.is_some() {
            if let Ok(mut state) = self.annotation_overlay.lock() {
                state.clear_face_preview();
                self.annotation_note.clear();
            }
            return;
        }
        if !self.part_pending.is_empty() {
            self.annotation_note = "请先保存部件指定".into();
            return;
        }
        let Some(rig) = self
            .shared_rig
            .get()
            .filter(|r| snapshot.loaded && self.current_model().as_ref() == Some(&r.model_path))
        else {
            self.annotation_note = "模型尚未就绪".into();
            return;
        };
        let geometry = if mesh {
            let Some(g) = rig
                .preview_geometry
                .clone()
                .filter(|_| snapshot.face_preview.is_some())
            else {
                self.annotation_note = "缺少有效头壳或面骨，请检查部件指定".into();
                return;
            };
            Some(g)
        } else {
            None
        };
        let locators = rig.face_locators.clone();
        let set = preset.unwrap_or(if mesh {
            snapshot.expression_set
        } else {
            ExpressionSet::Arkit
        });
        if set == ExpressionSet::Tongue && locators.tongue.is_none() {
            self.annotation_note = "未检测到可用舌头，已跳过舌部预览。".into();
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.annotation_job_rx = Some(rx);
        self.annotation_note = if mesh {
            "正在计算面部权重并烘焙表情…"
        } else {
            "正在生成候选面骨和表情姿态…"
        }
        .into();
        std::thread::spawn(move || {
            let mut points = snapshot.points;
            points.retain(|p| p.set == AnnotationSet::Face);
            let poses = std::panic::catch_unwind(|| match geometry {
                Some(g) => g.bake_set(&points, &locators, set)
                    .map(|mesh| Output::Mesh(set, mesh, "已计算临时预览，工程形态键未更改。")),
                None => preview_set(&points, &locators, set).and_then(|poses| {
                    let layout =
                        model_core::face::control_rig::ControlLayout::fit(&points, &locators)?;
                    Ok(Output::Bones(set, poses, Arc::new(layout)))
                }),
            })
            .map_err(|_| "表情预览线程异常终止，未写入工程".to_owned())
            .and_then(|r| r.map_err(|e| format!("表情预览失败 · {e:#}")));
            let _ = tx.send(AnnotationJobEvent::FacePreview(PreviewResult {
                locators,
                points,
                poses,
            }));
        });
    }
}
