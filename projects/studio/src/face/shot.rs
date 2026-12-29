//! Headless face snapshot rendered with the viewport's own WGPU pipeline.
//!
//! The interactive viewport already owns the real renderer: GLB upload,
//! texture array, skinning shader, depth buffer and GPU readback. This
//! module reuses exactly that pipeline to produce a face-sized frame plus the
//! depth buffer and camera matrix, so a consumer (the runtime face annotator,
//! a face landmark model) sees what the application sees -- no second,
//! simpler renderer that could disagree with the viewport.
//!
//! Three artifacts come out of one run:
//!   * out.png   -- the colour frame
//!   * out.depth -- one f32 per pixel, little endian, row major
//!   * out.json  -- size, camera matrix and the part list that was drawn

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use glam::Vec3;
use serde::Serialize;

use crate::config::RUNTIME_JOINT_CAPACITY;
use crate::loader::{MeshPart, load_glb};
use crate::pose::PoseState;
use crate::render::backend::GpuRenderer;
use crate::render::camera::CameraState;

/// Keywords that mark a node as a facial part.
///
/// The SHA asset set names its facial parts in Chinese ("左眼", "上牙齿",
/// "舌头", ...); exported models usually use English ("HG_Eyes",
/// "HG_TeethUpper"). Both spellings are accepted, so a renamed node does not
/// silently lose its face parts -- an exported body with no matching face
/// node would otherwise render a head with no eyes and no teeth.
pub(crate) const FACE_KEYWORDS: [&str; 19] = [
    "眼", "眉", "睫", "牙", "舌", "嘴", "唇", "鼻", "耳", "eye", "brow", "lash", "tooth", "teeth",
    "tongue", "mouth", "lip", "nose", "ear",
];

/// Keywords that mark the hair meshes.
pub(crate) const HAIR_KEYWORDS: [&str; 2] = ["发", "hair"];

/// Match a node name against one keyword. ASCII keywords fold case; Chinese
/// needs no folding.
pub(crate) fn node_matches(node: &str, keyword: &str) -> bool {
    if keyword.is_ascii() {
        node.to_ascii_lowercase().contains(keyword)
    } else {
        node.contains(keyword)
    }
}

/// Convert a wanted vertical half-height (metres) into the `frame_radius`
/// the renderer expects.
///
/// The renderer puts the camera at `radius * 3.2` and uses a 45 degree
/// vertical field of view, so the visible half-height is
/// `radius * 3.2 * tan(FOV / 2)`. Callers think in half-heights; this is the
/// one place that knows the camera convention.
pub(crate) fn radius_for_half_height(half_height: f32) -> f32 {
    half_height / (3.2 * (FOV_Y.to_radians() * 0.5).tan())
}

/// Vertical field of view of the viewport camera, in radians.
const FOV_Y: f32 = 45.0;

#[derive(Debug, Clone)]
pub struct FaceShotOptions {
    pub out_png: PathBuf,
    pub out_depth: Option<PathBuf>,
    pub out_meta: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    /// Explicit node names to draw. Empty means the default face set.
    pub include: Vec<String>,
    /// Add the hair meshes to the default face set.
    pub with_hair: bool,
    /// Draw every part in the file.
    pub all: bool,
    /// Print the primitive inventory.
    pub verbose: bool,
    pub yaw: f32,
    pub pitch: f32,
    /// Framing margin: 1.15 leaves about 15% of the frame around the head.
    pub margin: f32,
    /// Explicit scene-space framing: centre and framing radius. When both are
    /// given the automatic part-bounds framing is skipped, so a snapshot can
    /// frame a sub-region (a hand, a foot) instead of the whole selection.
    pub frame_center: Option<Vec3>,
    pub frame_radius: Option<f32>,
}

impl Default for FaceShotOptions {
    fn default() -> Self {
        Self {
            out_png: PathBuf::from("face_shot.png"),
            out_depth: None,
            out_meta: None,
            width: 1024,
            height: 1024,
            include: Vec::new(),
            with_hair: false,
            all: false,
            verbose: true,
            yaw: 0.0,
            pitch: 0.0,
            margin: 1.15,
            frame_center: None,
            frame_radius: None,
        }
    }
}

#[derive(Serialize)]
struct PartMeta {
    node: String,
    primitive: usize,
    triangles: usize,
}

/// One rendered frame plus everything needed to turn a screen pixel back into
/// a 3D point in the same space the mesh lives in.
///
/// The type lives in `model-core` so the domain layer's hand back-projection
/// can read it without depending on this GPU module. Re-exported here to keep
/// `crate::face_shot::FaceFrame` (used by face_annotate) resolving unchanged.
pub use model_core::face::frame::FaceFrame;

#[derive(Serialize)]
struct ShotMeta {
    width: u32,
    height: u32,
    center: [f32; 3],
    radius: f32,
    distance: f32,
    yaw: f32,
    pitch: f32,
    /// Column-major projection matrix, the same one the shader used.
    view_projection: [[f32; 4]; 4],
    parts: Vec<PartMeta>,
}

/// Print the primitive inventory of the asset.
pub fn list_parts(model_path: &Path) -> Result<()> {
    let loaded =
        load_glb(model_path).with_context(|| format!("failed to load {}", model_path.display()))?;
    println!("parts in {}", model_path.display());
    for part in &loaded.parts {
        println!(
            "  {:<22} prim={} tris={:<6} bbox x[{:+.3},{:+.3}] y[{:+.3},{:+.3}] z[{:+.3},{:+.3}]",
            part.node,
            part.primitive,
            part.index_count / 3,
            part.min.x,
            part.max.x,
            part.min.y,
            part.max.y,
            part.min.z,
            part.max.z
        );
    }
    println!("{} parts total", loaded.parts.len());
    Ok(())
}

/// The head shell is the primitive of the body node that sits above the neck.
fn head_shell(parts: &[MeshPart]) -> Option<&MeshPart> {
    parts
        .iter()
        .filter(|part| part.is_body)
        .max_by(|a, b| a.min.y.total_cmp(&b.min.y))
}

/// Default selection: head shell plus every facial part, hair excluded.
pub(crate) fn select_face_parts(parts: &[MeshPart], with_hair: bool) -> Vec<(String, usize)> {
    let mut selected: Vec<(String, usize)> = Vec::new();
    if let Some(shell) = head_shell(parts) {
        selected.push((shell.node.clone(), shell.primitive));
    }
    for part in parts {
        if part.is_body {
            continue;
        }
        let is_face = FACE_KEYWORDS
            .iter()
            .any(|keyword| node_matches(&part.node, keyword));
        let is_hair = with_hair
            && HAIR_KEYWORDS
                .iter()
                .any(|keyword| node_matches(&part.node, keyword));
        if is_face || is_hair {
            selected.push((part.node.clone(), part.primitive));
        }
    }
    selected
}

fn bounds_of(parts: &[MeshPart], selected: &[(String, usize)]) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for part in parts {
        let chosen = selected
            .iter()
            .any(|(node, primitive)| node == &part.node && primitive == &part.primitive);
        if chosen {
            min = min.min(part.min);
            max = max.max(part.max);
        }
    }
    (min, max)
}

fn write_parent_dir(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
    }
    Ok(())
}

/// Render one face frame and keep it in memory.
///
/// `pose` 为 `None` 时是静息姿态；给出姿态时用它驱动关节矩阵，这样面部
/// pose 验收出的图和视口里的姿态是同一套计算。
pub fn render_face_frame(
    model_path: &Path,
    options: &FaceShotOptions,
    pose: Option<&PoseState>,
) -> Result<FaceFrame> {
    let mut renderer = make_renderer(model_path, options.width, options.height)?;
    render_face_frame_with(&mut renderer, model_path, options, pose)
}

/// 建一个离屏出图用的渲染器。
///
/// 多个视角共用同一个渲染器：贴图解码与管线创建只付一次，切换视角只重画。
pub fn make_renderer(model_path: &Path, width: u32, height: u32) -> Result<GpuRenderer> {
    pollster::block_on(GpuRenderer::new_with_size(model_path, width, height))
        .context("failed to create the WGPU renderer for the face snapshot")
}

/// 用已有渲染器渲染一帧，逻辑与 `render_face_frame` 相同。
pub fn render_face_frame_with(
    renderer: &mut GpuRenderer,
    model_path: &Path,
    options: &FaceShotOptions,
    pose: Option<&PoseState>,
) -> Result<FaceFrame> {
    if options.verbose {
        println!("parts in {}:", model_path.display());
        for part in renderer.parts() {
            println!(
                "  {:<22} prim={} tris={:<6} bbox x[{:+.3},{:+.3}] y[{:+.3},{:+.3}] z[{:+.3},{:+.3}]",
                part.node,
                part.primitive,
                part.index_count / 3,
                part.min.x,
                part.max.x,
                part.min.y,
                part.max.y,
                part.min.z,
                part.max.z
            );
        }
    }

    let selected: Vec<(String, usize)> = if options.all {
        renderer
            .parts()
            .iter()
            .map(|part| (part.node.clone(), part.primitive))
            .collect()
    } else if !options.include.is_empty() {
        renderer
            .parts()
            .iter()
            .filter(|part| options.include.iter().any(|name| name == &part.node))
            .map(|part| (part.node.clone(), part.primitive))
            .collect()
    } else {
        select_face_parts(renderer.parts(), options.with_hair)
    };
    if selected.is_empty() {
        bail!("no parts matched the selection");
    }
    renderer.set_visible_parts(&|node, primitive| {
        selected
            .iter()
            .any(|(name, index)| name == node && *index == primitive)
    });

    // Frame the selected parts: fit their box into the vertical field of view
    // and back out the radius the shared projection expects. An explicit
    // centre/radius frames a sub-region instead (a hand, a foot).
    let auto = bounds_of(renderer.parts(), &selected);
    let aspect = options.width as f32 / options.height as f32;
    let (center, radius, distance) = match (options.frame_center, options.frame_radius) {
        (Some(center), Some(radius)) => (center, radius, radius * 3.2),
        _ => {
            let (min, max) = auto;
            let center = (min + max) * 0.5;
            let half_height = (max.y - min.y) * 0.5;
            let half_width = (max.x - min.x) * 0.5;
            let half_depth = (max.z - min.z) * 0.5;
            // The silhouette extremes (top of the skull, chin, ears) sit near the
            // middle of the head's depth, so the vertical extent decides the fit;
            // the depth only guards the minimum distance to the camera.
            let needed = half_height.max(half_width / aspect) * options.margin;
            let distance = (needed / (FOV_Y.to_radians() * 0.5).tan()).max(half_depth * 2.0);
            (center, distance / 3.2, distance)
        }
    };

    let camera = CameraState {
        orthographic: false,
        yaw: options.yaw,
        pitch: options.pitch,
        zoom: 1.0,
        pan_x: 0.0,
        pan_y: 0.0,
    };
    let rest = PoseState::rest(RUNTIME_JOINT_CAPACITY);
    let pose = pose.unwrap_or(&rest);
    let frame = renderer.render_raw(camera, pose, Some((center, radius)))?;

    let part_bounds = selected
        .iter()
        .filter_map(|(node, primitive)| {
            renderer
                .parts()
                .iter()
                .find(|part| &part.node == node && part.primitive == *primitive)
                .map(|part| {
                    (
                        part.node.clone(),
                        part.primitive,
                        part.index_count / 3,
                        part.min,
                        part.max,
                    )
                })
        })
        .collect();

    Ok(FaceFrame {
        color: frame.color,
        depth: frame.depth,
        view_projection: frame.view_projection,
        view_projection_inverse: frame.view_projection.inverse(),
        width: options.width,
        height: options.height,
        center,
        radius,
        distance,
        part_bounds,
    })
}

/// Render one face frame with named BlendShapes applied and write the PNG.
///
/// S5 验收专用：形态键走 GPU 顶点阶段的 CSR 通路，和视口里滑杆驱动的是同一
/// 套缓冲，所以出图即所见。`shapes` 是 `(形名, 权重)`。
pub fn run_with_morph(
    model_path: &Path,
    options: &FaceShotOptions,
    shapes: &[(String, f32)],
) -> Result<()> {
    let mut renderer = pollster::block_on(GpuRenderer::new_with_size(
        model_path,
        options.width,
        options.height,
    ))
    .context("failed to create the WGPU renderer for the morph snapshot")?;

    if std::env::var_os("MODEL_BONES_FACEIT_SERIES").is_some()
        && matches!(shapes, [(name, _)] if name == model_core::face::morph::jaw_preview::SLOT)
    {
        return jaw_series(&mut renderer, model_path, options);
    }
    let names = renderer.morph_names().to_vec();
    if names.is_empty() {
        bail!("模型没有形态键 sidecar");
    }
    for (name, weight) in shapes {
        if !renderer.set_morph_weight(name, *weight) {
            bail!("未知形名 {name}（可用形：{}）", names.join(", "));
        }
    }

    let selected = select_face_parts(renderer.parts(), options.with_hair);
    if selected.is_empty() {
        bail!("no parts matched the selection");
    }
    renderer.set_visible_parts(&|node, primitive| {
        selected
            .iter()
            .any(|(name, index)| name == node && *index == primitive)
    });

    let (min, max) = bounds_of(renderer.parts(), &selected);
    let aspect = options.width as f32 / options.height as f32;
    let center = (min + max) * 0.5;
    let half_height = (max.y - min.y) * 0.5;
    let half_width = (max.x - min.x) * 0.5;
    let half_depth = (max.z - min.z) * 0.5;
    let needed = half_height.max(half_width / aspect) * options.margin;
    let distance = (needed / (FOV_Y.to_radians() * 0.5).tan()).max(half_depth * 2.0);
    let radius = distance / 3.2;

    let camera = CameraState {
        orthographic: false,
        yaw: options.yaw,
        pitch: options.pitch,
        zoom: 1.0,
        pan_x: 0.0,
        pan_y: 0.0,
    };
    let rest = PoseState::rest(RUNTIME_JOINT_CAPACITY);
    let frame = renderer.render_raw(camera, &rest, Some((center, radius)))?;

    write_parent_dir(&options.out_png)?;
    let image = image::RgbaImage::from_raw(options.width, options.height, frame.color)
        .context("rendered frame does not match the requested target size")?;
    image
        .save(&options.out_png)
        .with_context(|| format!("failed to write {}", options.out_png.display()))?;
    println!("morph snapshot -> {}", options.out_png.display());
    Ok(())
}

/// Fixed framing for skin-only jaw comparisons, including combined head/body meshes.
fn jaw_series(renderer: &mut GpuRenderer, path: &Path, options: &FaceShotOptions) -> Result<()> {
    use model_core::face::morph::jaw_preview::SLOT;
    let marks = model_core::face::faceit::load(path)?.context("missing face landmarks")?;
    let point = |i: usize| marks.get(i).copied().flatten().context("missing mouth corner");
    let (a, b) = (point(7)?, point(8)?);
    let width = a.distance(b);
    let mid = (a + b) * 0.5;
    // Only the camera target uses scene axes. Morph deltas stay in SHA.
    let center = Vec3::new(mid.x, mid.z - 0.28 * width, -mid.y - 0.27 * width);
    let radius = width * 1.04 / (3.2 * (FOV_Y.to_radians() * 0.5).tan());
    let skin: Vec<_> = renderer.parts().iter().filter(|p| p.is_body)
        .map(|p| (p.node.clone(), p.primitive)).collect();
    renderer.set_visible_parts(&|n, i| skin.iter().any(|(name, id)| name == n && *id == i));
    write_parent_dir(&options.out_png)?;
    if std::env::var_os("MODEL_BONES_PIVOT_COMPARE").is_some() {
        let camera = CameraState { orthographic: false, yaw: std::f32::consts::FRAC_PI_2,
            pitch: 0., zoom: 1., pan_x: 0., pan_y: 0. };
        for index in 0..=9 {
            renderer.clear_morph_weights();
            let name = if index==0 { SLOT.to_string() } else { format!("__pivot{index}") };
            if !renderer.set_morph_weight(&name,1.) { bail!("missing {name}"); }
            let frame = renderer.render_raw(camera, &PoseState::rest(RUNTIME_JOINT_CAPACITY), Some((center, radius)))?;
            image::RgbaImage::from_raw(options.width,options.height,frame.color)
                .context("invalid pivot image")?.save(options.out_png.with_file_name(format!("pivot-{index}.png")))?;
        }
        return Ok(());
    }
    for angle in [0, 45, 90] {
        let camera = CameraState { orthographic: false, yaw: (angle as f32).to_radians(),
            pitch: 0., zoom: 1., pan_x: 0., pan_y: 0. };
        for step in 0..=4 {
            let amount = step as f32 / 4.;
            if std::env::var_os("MODEL_BONES_AUTO_JAW").is_some() {
                let slider = std::env::var_os("MODEL_BONES_JAW_SLIDER").is_some();
                if !renderer.set_auto_jaw_snapshot(amount, slider) { bail!("automatic jaw samples unavailable"); }
            } else if !renderer.set_morph_weight(SLOT, amount) { bail!("missing FaceIt preview"); }
            let frame = renderer.render_raw(camera, &PoseState::rest(RUNTIME_JOINT_CAPACITY), Some((center, radius)))?;
            image::RgbaImage::from_raw(options.width, options.height, frame.color)
                .context("invalid jaw frame size")?
                .save(options.out_png.with_file_name(format!("skin-{angle}-{step}.png")))?;
        }
    }
    Ok(())
}

/// Render one face snapshot with an explicit pose and write the PNG.
///
/// 姿态验收专用：图和测量用同一个姿态，出图与判定不会各说各话。
pub fn run_with_pose(model_path: &Path, options: &FaceShotOptions, pose: &PoseState) -> Result<()> {
    let frame = render_face_frame(model_path, options, Some(pose))?;
    write_parent_dir(&options.out_png)?;
    let image = image::RgbaImage::from_raw(options.width, options.height, frame.color)
        .context("rendered frame does not match the requested target size")?;
    image
        .save(&options.out_png)
        .with_context(|| format!("failed to write {}", options.out_png.display()))?;
    println!("face snapshot -> {}", options.out_png.display());
    Ok(())
}
/// Render one face snapshot and write the artifacts.
pub fn run(model_path: &Path, options: &FaceShotOptions) -> Result<()> {
    let frame = render_face_frame(model_path, options, None)?;

    write_parent_dir(&options.out_png)?;
    let image = image::RgbaImage::from_raw(options.width, options.height, frame.color)
        .context("rendered frame does not match the requested target size")?;
    image
        .save(&options.out_png)
        .with_context(|| format!("failed to write {}", options.out_png.display()))?;
    println!("face snapshot -> {}", options.out_png.display());

    if let Some(path) = &options.out_depth {
        write_parent_dir(path)?;
        let mut bytes = Vec::with_capacity(frame.depth.len() * 4);
        for value in &frame.depth {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        std::fs::write(path, bytes)
            .with_context(|| format!("failed to write {}", path.display()))?;
        println!("depth -> {}", path.display());
    }

    if let Some(path) = &options.out_meta {
        write_parent_dir(path)?;
        let meta = ShotMeta {
            width: options.width,
            height: options.height,
            center: frame.center.to_array(),
            radius: frame.radius,
            distance: frame.distance,
            yaw: options.yaw,
            pitch: options.pitch,
            view_projection: frame.view_projection.to_cols_array_2d(),
            parts: frame
                .part_bounds
                .iter()
                .map(|(node, primitive, triangles, _, _)| PartMeta {
                    node: node.clone(),
                    primitive: *primitive,
                    triangles: *triangles,
                })
                .collect(),
        };
        std::fs::write(path, serde_json::to_string_pretty(&meta)?)
            .with_context(|| format!("failed to write {}", path.display()))?;
        println!("meta -> {}", path.display());
    }
    Ok(())
}
