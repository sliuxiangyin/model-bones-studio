//! Isolated preview binding. No writes to the sculpt buffers or model vertices.
use super::*;
use crate::service::FaceSnapMesh;
use model_core::loader::expression_preview::PreviewGeometry;
use std::sync::Arc;

pub(super) fn capture(
    loaded: &LoadedCharacter,
) -> (Option<Arc<FaceSnapMesh>>, Option<Arc<PreviewGeometry>>) {
    let Some(shell) = crate::loader::welded_head_shell(loaded) else {
        return (None, None);
    };
    let snap = FaceSnapMesh {
        positions: shell
            .mesh
            .positions
            .iter()
            .map(|p| Vec3::new(p.x, p.z, -p.y))
            .collect(),
        triangles: shell.mesh.triangles.clone(),
    };
    (
        Some(Arc::new(snap)),
        PreviewGeometry::capture(loaded, shell).map(Arc::new),
    )
}

#[test]
#[ignore = "requires GPU and annotated project model"]
fn expression_gpu_restore() -> Result<()> {
    use model_core::{
        annotation::{face_annotation_points, lip_sides},
        face::{faceit::load_document, jaw_package::preview_deform_bones},
    };
    let path = crate::runtime::test_model_path()?;
    if let Some(root) = std::env::var_os("FACEIT_SNAPSHOT") {
        use std::{fs, path::PathBuf};
        let root = PathBuf::from(root).canonicalize()?;
        let work = PathBuf::from(std::env::var("MODEL_BONES_STUDIO_WORKDIR")?).canonicalize()?;
        anyhow::ensure!(
            work.parent() == Some(root.join("scratch").as_path()) && !work.join("models").exists()
        );
        let marks = model_core::face::faceit::sidecar_path(&path)?;
        let dest = marks
            .parent()
            .context("missing annotation folder")?
            .canonicalize()?;
        anyhow::ensure!(dest.starts_with(&work));
        let source = root.join("workspace/models/nren-12_preview/annotations");
        for name in ["faceit-landmarks.json", "lip-sides.json"] {
            let mut file = fs::File::create_new(dest.join(name))?;
            std::io::copy(&mut fs::File::open(source.join(name))?, &mut file)?;
        }
    }
    let mut r = pollster::block_on(GpuRenderer::new_with_size(&path, 1024, 1024))?;
    let mut rows =
        face_annotation_points(&load_document(&path)?.context("missing face annotations")?);
    lip_sides::append(&path, &mut rows)?;
    let mut poses = preview_deform_bones(&rows, &r.face_locators)?;
    // Isolate actual mesh pixels from the animated overlay.
    for p in &mut poses {
        p.lines.clear();
    }
    let runtime = r
        .preview_geometry
        .as_ref()
        .context("missing geometry")?
        .bake(&rows, &r.face_locators)?;
    let jaw = runtime.index_of("jawOpen").context("missing jawOpen")?;
    let point = |index| rows.iter().find(|p| p.index == index).unwrap().position;
    let focus = point(6);
    let offset = Vec3::new(focus.x, focus.z, -focus.y) - r.center;
    let dist = offset.z + point(7).distance(point(8)) * 4.;
    let camera = CameraState {
        orthographic: false,
        yaw: 0.,
        pitch: 0.,
        zoom: r.radius * 3.2 / dist,
        pan_x: offset.x / (dist * 0.8284271),
        pan_y: offset.y / (dist * 0.8284271),
    };
    let pose = PoseState::rest(RUNTIME_JOINT_CAPACITY);
    let draw = |r: &mut GpuRenderer| {
        r.render_interactive(camera, &pose, None, None, None, None)
            .map(|f| f.color)
    };
    r.annotation_overlay.loaded = true;
    r.annotation_overlay.visible = true;
    r.annotation_overlay.points = rows.clone();
    assert!(
        r.annotation_overlay
            .publish_face_preview(rows.clone(), poses)
    );
    let before = draw(&mut r)?;
    assert!(r.annotation_overlay.publish_preview_mesh(&rows, runtime));
    let neutral = draw(&mut r)?;
    r.annotation_overlay.step_preview(jaw as i32);
    let open = draw(&mut r)?;
    let changed = neutral
        .chunks_exact(4)
        .zip(open.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    eprintln!("jawOpen changed pixels: {changed}");
    assert!(changed > 0);
    let rig = model_core::face::control_rig::ControlRig::embedded()?;
    let mut controls = model_core::face::control_rig::Controls::default();
    let mut signed = |t| -> Result<_> {
        rig.set_fraction(&mut controls, "mouthPucker", t)?;
        r.annotation_overlay.preview_controls = Some(controls.clone());
        r.annotation_overlay.touch();
        draw(&mut r)
    };
    let negative = signed(0.)?;
    let positive = signed(1.)?;
    assert!(negative != neutral && positive != neutral && negative != positive);
    assert!(signed(0.5)? == neutral);
    rig.set(&mut controls, "jawOpen", 0.5)?;
    r.annotation_overlay.preview_controls = Some(controls.clone());
    r.annotation_overlay.touch();
    let half = draw(&mut r)?;
    rig.set(&mut controls, "mouthSmileLeft", 0.75)?;
    r.annotation_overlay.preview_controls = Some(controls);
    r.annotation_overlay.touch();
    let combined = draw(&mut r)?;
    assert!(combined != half, "combination did not change pixels");
    assert!(draw(&mut r)? == combined);
    r.annotation_overlay.rig_config.connected = false;
    r.annotation_overlay.touch();
    assert!(draw(&mut r)? == neutral);
    r.annotation_overlay.rig_config.connected = true;
    r.annotation_overlay
        .rig_config
        .excluded
        .insert("主体".into());
    r.annotation_overlay.touch();
    let masked = draw(&mut r)?;
    assert!(masked != combined);
    r.annotation_overlay.rig_config.excluded.clear();
    r.annotation_overlay
        .preview_controls
        .as_mut()
        .unwrap()
        .target_mask = Some(std::collections::BTreeSet::from(["主体".into()]));
    r.annotation_overlay.touch();
    assert!(draw(&mut r)? == masked);
    r.annotation_overlay
        .preview_controls
        .as_mut()
        .unwrap()
        .target_mask = Some(Default::default());
    r.annotation_overlay.touch();
    assert!(draw(&mut r)? == combined);
    for reflected in [true, false] {
        let next = r
            .annotation_overlay
            .preview_controls
            .as_ref()
            .unwrap()
            .mirrored()?;
        r.annotation_overlay.preview_controls = Some(next);
        r.annotation_overlay.touch();
        assert_eq!(draw(&mut r)? != combined, reflected);
    }
    for t in [0., 0.25, 0.5, 0.75, 1., 0.] {
        r.annotation_overlay
            .preview_controls
            .as_mut()
            .unwrap()
            .set_look_at([0.7, 0.1, 0.6, t])?;
        r.annotation_overlay.touch();
        assert_eq!(draw(&mut r)? != combined, t != 0., "tracking {t}");
    }
    let layout = model_core::face::control_rig::ControlLayout::fit(&rows, &r.face_locators)?;
    r.annotation_overlay.control_layout = Some(Arc::new(layout));
    r.annotation_overlay.touch();
    let axes = r.annotation_overlay.control_axes();
    assert_eq!(axes.len(), 52);
    assert_eq!(axes.last().unwrap().0, "jawOpen");
    let shown = draw(&mut r)?;
    assert!(shown != combined, "control axes not visible");
    if std::env::var_os("FACEIT_SNAPSHOT").is_some() {
        let work = std::path::PathBuf::from(std::env::var("MODEL_BONES_STUDIO_WORKDIR")?);
        std::io::Write::write_all(
            &mut std::fs::File::create_new(work.join("control-axes.raw"))?,
            &shown,
        )?;
    }
    r.annotation_overlay.control_selected = Some("mouthSmileLeft".into());
    r.annotation_overlay.touch();
    assert_eq!(
        r.annotation_overlay.control_axes().last().unwrap().0,
        "mouthSmileLeft"
    );
    assert!(draw(&mut r)? != shown);
    r.annotation_overlay.control_selected = None;
    r.annotation_overlay.control_layout = None;
    r.annotation_overlay.touch();
    assert!(draw(&mut r)? == combined);
    r.annotation_overlay.step_preview(0);
    assert!(r.annotation_overlay.preview_controls.is_none());
    assert!(draw(&mut r)? == neutral);
    r.annotation_overlay.clear_face_preview();
    assert!(draw(&mut r)? == before);
    assert!(r.expression_gpu.is_none());
    Ok(())
}

pub(super) struct PreviewGpu {
    runtime: Arc<MorphRuntime>,
    group: wgpu::BindGroup,
    weights: wgpu::Buffer,
    excluded: std::collections::BTreeSet<String>,
    last: Option<[[f32; 4]; MORPH_WEIGHT_SLOTS / 4]>,
}

impl GpuRenderer {
    pub(super) fn sync_expression_mesh(&mut self) -> Result<()> {
        let state = &self.annotation_overlay;
        let Some(mesh) = state.preview_mesh.as_ref().filter(|_| {
            state.visible
                && state.show_face
                && state.preview_pose().is_some()
                && !self.sculpt_active
        }) else {
            self.expression_gpu = None;
            return Ok(());
        };
        let direct = !state.saved_shape_sets.is_empty()
            && state.preview_controls.is_none()
            && state.preview_index == 0;
        let runtime = if direct {
            &state.mixed_preview.as_ref().unwrap_or(mesh).0
        } else {
            &mesh.0
        };
        let excluded = if let Some(c) = &state.preview_controls {
            c.target_mask
                .as_ref()
                .unwrap_or(&state.rig_config.excluded)
                .clone()
        } else {
            Default::default()
        };
        if !self
            .expression_gpu
            .as_ref()
            .is_some_and(|gpu| Arc::ptr_eq(&gpu.runtime, runtime) && gpu.excluded == excluded)
        {
            let total = runtime.offsets.len() - 1;
            anyhow::ensure!(
                total * std::mem::size_of::<Vertex>() <= self.vertex_buffer.size() as usize,
                "表情预览顶点越界"
            );
            anyhow::ensure!(
                runtime.entries.len() * 16
                    <= self.device.limits().max_storage_buffer_binding_size as usize,
                "预览超出 GPU 存储限制"
            );
            let weights = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("FaceIt preview weights"),
                size: std::mem::size_of::<MorphWeightsUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let masked = if excluded.is_empty() {
                None
            } else {
                Some(
                    self.preview_geometry
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("缺少控制目标"))?
                        .mask_controls(runtime, &excluded)?,
                )
            };
            let (_, _, group) = resources::create_morph_resources(
                &self.device,
                &self.queue,
                &self.morph_layout,
                Some(masked.as_ref().unwrap_or(runtime)),
                total,
                &weights,
                &self.weight_heat_buffer,
            )?;
            self.expression_gpu = Some(PreviewGpu {
                excluded,
                runtime: runtime.clone(),
                group,
                weights,
                last: None,
            });
        }
        if let Some(gpu) = &mut self.expression_gpu {
            let i = state.preview_index;
            anyhow::ensure!(
                i < runtime.names.len() && runtime.names.len() <= MORPH_WEIGHT_SLOTS,
                "预览通道越界"
            );
            let mut uniform = MorphWeightsUniform {
                weights: [[0.; 4]; MORPH_WEIGHT_SLOTS / 4],
            };
            if direct {
                let mut base = 1.;
                for (slot, name) in mesh.0.names.iter().enumerate().skip(1) {
                    let w = state.shape_weights.get(name).copied().unwrap_or_default();
                    uniform.weights[slot / 4][slot % 4] = w;
                    base -= w;
                }
                uniform.weights[0][0] = base;
                if state.mixed_preview.is_some() {
                    let slot = mesh.0.names.len();
                    uniform.weights[slot / 4][slot % 4] = 1.;
                }
            } else if state.preview_controls.is_some() && !state.rig_config.connected {
                uniform.weights[0][0] = 1.;
            } else if let Some(c) = &state.preview_controls {
                let rig = model_core::face::control_rig::ControlRig::embedded()?;
                // Each baked sample includes neutral. Accumulate neutral + sum(w*(sample-neutral)).
                let mut base = 1.;
                for (slot, name) in runtime.names.iter().enumerate().skip(1) {
                    let w = rig.weight(c, name)?;
                    uniform.weights[slot / 4][slot % 4] = w;
                    base -= w;
                }
                uniform.weights[0][0] = base;
            } else {
                uniform.weights[i / 4][i % 4] = 1.;
            }
            if gpu.last.as_ref() != Some(&uniform.weights) {
                self.queue
                    .write_buffer(&gpu.weights, 0, bytemuck::bytes_of(&uniform));
                gpu.last = Some(uniform.weights);
            }
        }
        Ok(())
    }

    pub(super) fn interactive_morph_group(&self) -> &wgpu::BindGroup {
        self.expression_gpu
            .as_ref()
            .map_or(&self.morph_group, |gpu| &gpu.group)
    }
}
