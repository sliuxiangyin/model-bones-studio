//! 只产生候选，不改相机、草稿或伴随文件。左右手共享一次加载和全身定位。
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc,
};

use anyhow::{Context, Result, ensure};
use glam::{Vec2, Vec3};
use image::{RgbaImage, imageops};

use super::bake::{self, HandPlacement, SHOT_SIZE, glb_to_sha, sha_to_glb};
use super::{geometry, landmarker};
use crate::config::BoneName;
use crate::face_shot::{FaceFrame, FaceShotOptions, render_face_frame_with};
use crate::hand_bones;
use crate::loader::{BodyRegion, LoadedCharacter};
use crate::pose_detect::shot::{BodyShotOptions, render_body_frame_with};
use crate::render::backend::GpuRenderer;
use crate::runtime;

pub struct Frame {
    pub image: RgbaImage,
    raw: FaceFrame,
    // 从显示图（左上原点）转回同帧深度图的单位复数。
    rotation: Vec2,
    left: bool,
    wrist: Vec3,
    region: Vec<Vec3>,
    dorsal: Option<Vec3>,
    scale: f32,
    ordered: bool,
}

struct Session<'a> {
    model: &'a Path,
    loaded: LoadedCharacter,
    renderer: GpuRenderer,
    placements: HashMap<bool, HandPlacement>,
}

/// One close-up request. The worker keeps one loaded renderer across requests,
/// so opening, flipping, rotating and re-framing never reload the model.
#[derive(Clone, Copy)]
pub struct ShotRequest {
    pub left: bool,
    pub overview: bool,
    pub flip: bool,
    pub turn: i32,
    pub focus: Option<Vec3>,
}

pub struct Worker {
    commands: mpsc::Sender<ShotRequest>,
    replies: mpsc::Receiver<Result<Frame>>,
}

impl Worker {
    pub fn spawn(model: PathBuf) -> Self {
        let (commands, requests) = mpsc::channel::<ShotRequest>();
        let (replies_tx, replies) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("hand-preview".into())
            .spawn(move || {
                // Close-up framing comes from body labels; never run pose placement here.
                let mut session: Option<Result<Session>> = None;
                while let Ok(request) = requests.recv() {
                    let result = (|| {
                        let session = session
                            .get_or_insert_with(|| Session::new(&model, Some(HashMap::new())));
                        let session = session
                            .as_mut()
                            .map_err(|err| anyhow::anyhow!("{err:#}"))?;
                        if request.overview {
                            session.overview(request.left)
                        } else {
                            session.shoot(
                                request.left,
                                request.flip,
                                request.turn,
                                false,
                                request.focus,
                            )
                        }
                    })();
                    if replies_tx.send(result).is_err() {
                        break;
                    }
                }
            });
        Self { commands, replies }
    }

    pub fn request(&self, request: ShotRequest) -> bool {
        self.commands.send(request).is_ok()
    }

    pub fn try_recv(&self) -> std::result::Result<Result<Frame>, mpsc::TryRecvError> {
        self.replies.try_recv()
    }
}

#[cfg(test)]
pub fn frame(
    model: &Path,
    left: bool,
    flip: bool,
    turn: i32,
    focus: Option<Vec3>,
) -> Result<Frame> {
    let mut session = Session::new(model, Some(HashMap::new()))?;
    session.shoot(left, flip, turn, false, focus)
}

pub(crate) fn automatic(
    model: &Path,
    sides: [bool; 2],
    anchors: Option<bake::Placements>,
) -> [Result<[Vec3; 21]>; 2] {
    // Body labels frame and crop the hand first. Pose placement is a second
    // opinion only when that attempt fails and the caller supplied no anchor.
    let had_anchors = anchors.is_some();
    let supplied: bake::Placements = anchors.unwrap_or_default();
    let mut session = sides
        .contains(&true)
        .then(|| Session::new(model, Some(supplied)));
    std::array::from_fn(|i| {
        ensure!(sides[i], "未请求该侧");
        let session = session
            .as_mut()
            .context("未请求手部检测")?
            .as_mut()
            .map_err(|err| anyhow::anyhow!("{err:#}"))?;
        let first = session.detect_side(i == 0);
        if first.is_ok() || had_anchors || session.placements.contains_key(&(i == 0)) {
            return first;
        }
        session.placements = bake::detect_hand_placement(&session.loaded, &mut session.renderer);
        if !session.placements.contains_key(&(i == 0)) {
            return first;
        }
        session
            .detect_side(i == 0)
            .map_err(|e| anyhow::anyhow!("{}；全身复核：{e}", first.unwrap_err()))
    })
}

/// 与 `automatic` 同一判定，但复用调用方已有的渲染器与角色快照，避免在同一
/// 进程里第二次创建 wgpu instance（`--arp-e2e` 全链路只建一个离屏渲染器）。
pub(crate) fn automatic_with_renderer(
    model: &Path,
    renderer: GpuRenderer,
    loaded: LoadedCharacter,
    sides: [bool; 2],
    anchors: Option<bake::Placements>,
) -> ([Result<[Vec3; 21]>; 2], GpuRenderer, LoadedCharacter) {
    let had_anchors = anchors.is_some();
    let supplied: bake::Placements = anchors.unwrap_or_default();
    let mut session = Session::with_renderer(model, renderer, loaded, Some(supplied));
    let results = std::array::from_fn(|i| {
        ensure!(sides[i], "未请求该侧");
        let first = session.detect_side(i == 0);
        if first.is_ok() || had_anchors || session.placements.contains_key(&(i == 0)) {
            return first;
        }
        session.placements = bake::detect_hand_placement(&session.loaded, &mut session.renderer);
        if !session.placements.contains_key(&(i == 0)) {
            return first;
        }
        session
            .detect_side(i == 0)
            .map_err(|e| anyhow::anyhow!("{}；全身复核：{e}", first.unwrap_err()))
    });
    (results, session.renderer, session.loaded)
}

impl Session<'_> {
    fn detect_side(&mut self, left: bool) -> Result<[Vec3; 21]> {
        let frame = self.shoot(left, false, 0, true, None)?;
        let first = frame.detect_dorsal();
        if first.is_ok() || frame.ordered {
            return first;
        }
        // A flat palm fixes only the plane. Confirm its sign from the ordered
        // 21-point chain. Never accept a palm view or an arbitrary oblique angle.
        let second = self.shoot(left, true, 0, true, None)?.detect_dorsal();
        second.map_err(|e| anyhow::anyhow!("{}；反向复核：{e}", first.unwrap_err()))
    }
}

/// SHA 是右手系；手背朝向观察者、指尖向上时，左手食指在小指右侧。
fn dorsal_axis(left: bool, forward: Vec3, across: Vec3, axes: [(Vec3, f32); 3]) -> Option<Vec3> {
    let (normal, thickness) = axes[2];
    let ordered = across.cross(forward) * if left { 1. } else { -1. };
    let alignment = normal.dot(ordered.try_normalize()?);
    (thickness < axes[1].1 * 0.8
        && alignment.abs() > 0.65
        && forward.length() > 0.025
        && ordered.length() > 0.012 * forward.length()
        && normal.dot(forward.normalize()).abs() < 0.45)
        .then_some(normal * alignment.signum())
}

impl<'a> Session<'a> {
    fn new(model: &'a Path, anchors: Option<bake::Placements>) -> Result<Self> {
        let (renderer, loaded) =
            pollster::block_on(GpuRenderer::for_capture(model, SHOT_SIZE))?;
        Ok(Self::with_renderer(model, renderer, loaded, anchors))
    }

    /// 用调用方已有的渲染器与角色快照建立会话（单 GPU instance 复用）。
    fn with_renderer(
        model: &'a Path,
        mut renderer: GpuRenderer,
        loaded: LoadedCharacter,
        anchors: Option<bake::Placements>,
    ) -> Self {
        // 缺少检测运行库时仍允许手动取点。
        let placements = anchors.unwrap_or_else(|| {
            runtime::configure_mediapipe()
                .map(|()| bake::detect_hand_placement(&loaded, &mut renderer))
                .unwrap_or_default()
        });
        Self {
            model,
            loaded,
            renderer,
            placements,
        }
    }

    fn overview(&mut self, left: bool) -> Result<Frame> {
        let options = BodyShotOptions {
            width: SHOT_SIZE,
            height: SHOT_SIZE,
            ..BodyShotOptions::default()
        };
        let mut raw = render_body_frame_with(&mut self.renderer, &self.loaded, &options)?;
        let image = RgbaImage::from_raw(raw.width, raw.height, std::mem::take(&mut raw.color))
            .context("全身图尺寸无效")?;
        Ok(Frame {
            image,
            raw,
            rotation: Vec2::X,
            left,
            wrist: Vec3::ZERO,
            region: vec![],
            dorsal: None,
            scale: 1.,
            ordered: false,
        })
    }

    fn shoot(
        &mut self,
        left: bool,
        flip: bool,
        turn: i32,
        strict: bool,
        focus: Option<Vec3>,
    ) -> Result<Frame> {
        let name = if left {
            BoneName::HandL
        } else {
            BoneName::HandR
        };
        let coarse = &self.loaded.coarse_regions;
        let positions = &self.loaded.body_mesh.positions;
        let labels = &self.loaded.display_regions.labels;
        let hand = coarse.hand_region(&self.loaded.body_mesh, left);
        let estimate = coarse.hand(left);
        let wrist_id = if left { "wrist_l" } else { "wrist_r" };
        let manual = self
            .loaded
            .landmarks
            .iter()
            .find(|p| p.id == wrist_id && p.edited);
        let (low, high) = positions
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), v| {
                (a.min(v.z), b.max(v.z))
            });
        let scale = ((high - low) / 1.70).max(0.01);
        let pose = self.placements.get(&left).filter(|p| {
            p.reliable
                && manual.is_none()
                && estimate.is_none_or(|[w, _]| p.wrist.distance(w) < 0.10 * scale)
        });
        // Effective body labels own framing when they carry a hand; pose
        // placement and geometry only frame unlabelled hands.
        let (wrist, center) = if let Some(hand) = &hand {
            let wrist = manual.map_or(hand.wrist, |p| p.position);
            (wrist, wrist.lerp(hand.tip, 0.45))
        } else if let Some(p) = pose {
            (p.wrist, glb_to_sha(p.center))
        } else if let Some([w, tip]) = estimate {
            let w = manual.map_or(w, |p| p.position);
            (w, w.lerp(tip, 0.45))
        } else {
            let bone = self
                .loaded
                .skeleton
                .bone(name.as_str())
                .context("缺少腕锚点")?;
            (
                manual.map_or(bone.head, |p| p.position),
                (bone.head + bone.tail) * 0.5,
            )
        };
        let (wrist, center) = if let Some(focus) = focus {
            let elbow = if left { "elbow_l" } else { "elbow_r" };
            let origin = self
                .loaded
                .landmarks
                .iter()
                .find(|p| p.id == elbow)
                .map_or(wrist, |p| p.position);
            let direction = (focus - origin).try_normalize().context("请只框选目标手")?;
            (focus - direction * scale * 0.085, focus)
        } else {
            (wrist, center)
        };
        let forward = center - wrist;
        let axis = forward.try_normalize().context("手腕与掌心重合")?;
        let region: Vec<_> = positions
            .iter()
            .enumerate()
            .filter_map(|(i, &p)| {
                let in_hand = match &hand {
                    Some(_) => labels.get(i) == Some(&BodyRegion::Hand(left)),
                    None => true,
                };
                let v = p - wrist;
                (in_hand && v.dot(axis) > -0.025 * scale && v.length() < 0.225 * scale)
                    .then_some(p)
            })
            .collect();
        ensure!(!region.is_empty(), "腕部附近没有网格");
        let reach = region
            .iter()
            .map(|p| (*p - wrist).dot(axis))
            .fold(0.0_f32, f32::max);
        let center = focus.unwrap_or(wrist + axis * reach * 0.47);
        let palm = geometry::palm_region(&region, center, 0.065 * scale);
        let axes = geometry::principal_axes(&palm);
        let dorsal = pose
            .and_then(|p| dorsal_axis(left, forward / scale, (p.index - p.pinky) / scale, axes?));
        ensure!(
            !strict
                || dorsal.is_some()
                || axes.is_some_and(|a| a[2].1 < a[1].1 * 0.8 && a[2].0.dot(axis).abs() < 0.45),
            "无法确认手背方向，请翻面核对并框选"
        );
        let direction = dorsal.or_else(|| axes.map(|a| a[2].0)).unwrap_or(-Vec3::Y)
            * if flip { -1. } else { 1. };
        let (yaw, pitch) = geometry::camera_angles(sha_to_glb(direction));
        let include: Vec<_> = self
            .loaded
            .parts
            .iter()
            .filter(|p| p.is_body)
            .map(|p| p.node.clone())
            .collect();
        ensure!(!include.is_empty(), "缺少主体");
        let options = FaceShotOptions {
            include,
            all: false,
            with_hair: false,
            verbose: false,
            width: SHOT_SIZE,
            height: SHOT_SIZE,
            yaw: yaw.to_radians(),
            pitch: pitch.to_radians(),
            frame_center: Some(sha_to_glb(center)),
            frame_radius: Some(reach.max(0.1 * scale) * 0.56),
            ..FaceShotOptions::default()
        };
        let shot = |renderer: &mut GpuRenderer| {
            render_face_frame_with(renderer, self.model, &options, None)
        };
        // The close-up always crops to the target hand and its wrist cuff so no
        // other body part can appear behind it. Unlabelled hands keep the old
        // strict-only geometry mask.
        let labelled = hand.is_some();
        let mut keep = hand.map(|hand| hand.keep);
        if keep.is_none() {
            keep = strict
                .then(|| coarse.hand_mask(&self.loaded.body_mesh, left, wrist, center))
                .flatten();
        }
        let mut raw = match keep {
            Some(mut keep) => {
                if !labelled {
                    // Only extend the depth/render mask. Keep the palm PCA, camera and fit tests unchanged.
                    let boundary = estimate.map_or(wrist, |[w, _]| w);
                    let radius = reach * 0.55;
                    let arm = BodyRegion::Forearm(left);
                    for ((visible, &p), &label) in keep.iter_mut().zip(positions).zip(labels) {
                        *visible |=
                            label == arm && p.distance_squared(boundary) <= radius * radius;
                    }
                }
                self.renderer.with_body_crop(
                    &self.loaded.parts,
                    self.loaded.vertices.len(),
                    &keep,
                    shot,
                )?
            }
            None => shot(&mut self.renderer)?,
        };
        let up = raw
            .view_projection
            .project_point3(sha_to_glb(center + forward))
            .truncate();
        let rotation = Vec2::from_angle(
            up.x.atan2(up.y) - turn.rem_euclid(4) as f32 * std::f32::consts::FRAC_PI_2,
        );
        let source = RgbaImage::from_raw(raw.width, raw.height, std::mem::take(&mut raw.color))
            .context("手部离屏图尺寸不符")?;
        let image = RgbaImage::from_fn(raw.width, raw.height, |x, y| {
            let uv = (Vec2::new(x as f32, y as f32) + 0.5) / SHOT_SIZE as f32;
            let xy = source_uv(uv, rotation) * SHOT_SIZE as f32;
            if xy.min_element() < 0. {
                return *source.get_pixel(0, 0);
            }
            *source
                .get_pixel_checked(xy.x as u32, xy.y as u32)
                .unwrap_or_else(|| source.get_pixel(0, 0))
        });
        Ok(Frame {
            image,
            raw,
            rotation,
            left,
            wrist,
            region,
            dorsal: strict.then_some(direction),
            ordered: dorsal.is_some(),
            scale,
        })
    }
}

fn source_uv(uv: Vec2, rotation: Vec2) -> Vec2 {
    rotation.rotate(uv - 0.5) + 0.5
}

fn crop_rect(roi: [f32; 4], size: Vec2) -> Result<(u32, u32, u32, u32)> {
    ensure!(roi.iter().all(|v| (0.0..=1.0).contains(v)), "框选超出画面");
    let [x, y, r, b] = roi;
    let start = (Vec2::new(x, y) * size).floor();
    let extent = (Vec2::new(r, b) * size).ceil() - start;
    ensure!(extent.min_element() >= 32., "请框住手腕、手掌和全部指尖");
    Ok((
        start.x as u32,
        start.y as u32,
        extent.x as u32,
        extent.y as u32,
    ))
}

impl Frame {
    pub fn same_wrist(&self, point: Vec3) -> bool {
        point.distance(self.wrist) < 0.10 * self.scale
    }

    pub fn focus_at(&self, [l, t, r, b]: [f32; 4]) -> Result<Vec3> {
        let mut center = Vec3::ZERO;
        let mut n = 0;
        for x in 0..32 {
            for y in 0..32 {
                let uv = [
                    l + (r - l) * (x as f32 + 0.5) / 32.,
                    t + (b - t) * (y as f32 + 0.5) / 32.,
                ];
                if let Some(p) = self.point(uv) {
                    center += p;
                    n += 1;
                }
            }
        }
        ensure!(n >= 8, "选框未覆盖手部网格");
        Ok(center / n as f32)
    }

    pub fn project(&self, point: Vec3) -> [f32; 2] {
        let ndc = self.raw.view_projection.project_point3(sha_to_glb(point));
        let centered = Vec2::new(ndc.x, -ndc.y) * 0.5;
        (Vec2::new(self.rotation.x, -self.rotation.y).rotate(centered) + 0.5).into()
    }

    pub fn point(&self, uv: [f32; 2]) -> Option<Vec3> {
        if !uv.iter().all(|v| (0.0..1.0).contains(v)) {
            return None;
        }
        let p = source_uv(uv.into(), self.rotation);
        let landmark = landmarker::HandLandmark {
            x: p.x,
            y: p.y,
            z: 0.,
            visibility: None,
            presence: None,
        };
        hand_bones::backproject(&self.raw, &landmark).filter(|v| v.is_finite())
    }

    // Reframe only within the same orthogonal view. Every candidate must
    // independently pass handedness, depth, ordering and surface checks.
    fn detect_dorsal(&self) -> Result<[Vec3; 21]> {
        let mut last = self.detect([0., 0., 1., 1.]);
        for margin in [0.05, 0.10] {
            if last.is_ok() {
                break;
            }
            last = self.detect([margin, margin, 1. - margin, 1. - margin]);
        }
        if last.is_err() {
            for turn in [1, 3, 2] {
                if let Ok(points) = self.detect_rotated([0., 0., 1., 1.], turn) {
                    return Ok(points);
                }
            }
        }
        last
    }
    pub fn detect(&self, roi: [f32; 4]) -> Result<[Vec3; 21]> {
        self.detect_rotated(roi, 0)
    }
    fn detect_rotated(&self, roi: [f32; 4], turn: u8) -> Result<[Vec3; 21]> {
        let size = Vec2::new(self.raw.width as f32, self.raw.height as f32);
        let (x, y, w, h) = crop_rect(roi, size)?;
        // The bundled task reports anatomical sides for these unmirrored dorsal views.
        let crop = imageops::crop_imm(&self.image, x, y, w, h).to_image();
        let crop = match turn {
            1 => imageops::rotate90(&crop),
            2 => imageops::rotate180(&crop),
            3 => imageops::rotate270(&crop),
            _ => crop,
        };
        let task = runtime::resource("runtime/models/hand_landmarker.task")?;
        let detection = landmarker::detect_single(&crop, &task)?;
        ensure!(
            detection.landmarks.len() == 21,
            "未检出完整手部，请重新框选"
        );
        let expected = if self.left { "Left" } else { "Right" };
        ensure!(
            detection.handedness.as_deref() == Some(expected),
            "左右手冲突，请重新框选"
        );
        let mut points = [Vec3::ZERO; 21];
        let mut previous = Vec2::ZERO;
        for (i, (slot, landmark)) in points.iter_mut().zip(detection.landmarks).enumerate() {
            let mut local = Vec2::new(landmark.x, landmark.y);
            for _ in 0..turn {
                local = Vec2::new(local.y, 1. - local.x);
            }
            ensure!(
                local.is_finite() && local.min_element() > 0.01 && local.max_element() < 0.99,
                "手部被裁断，请扩大框选"
            );
            let uv = (Vec2::new(x as f32, y as f32) + local * Vec2::new(w as f32, h as f32)) / size;
            // A fingertip can land just beyond the silhouette. Search only toward
            // its own preceding joint, never sideways into an adjacent finger.
            *slot = self
                .point(uv.into())
                .or_else(|| {
                    if i == 0 || i % 4 != 0 {
                        return None;
                    }
                    let step = previous - uv;
                    let limit = (step.length() * 0.2).min(0.012);
                    (1..=12).find_map(|k| {
                        self.point((uv + step.normalize_or_zero() * limit * k as f32 / 12.).into())
                    })
                })
                .with_context(|| {
                    if i == 0 {
                        "手腕回投缺少深度，请框入一段前臂".to_string()
                    } else {
                        format!("第 {i} 点回投缺少深度，请重新框选")
                    }
                })?;
            previous = uv;
        }
        ensure!(self.same_wrist(points[0]), "腕点与目标手不符");
        let normalized = points.map(|p| (p - self.wrist) / self.scale);
        let region: Vec<_> = self
            .region
            .iter()
            .map(|p| (*p - self.wrist) / self.scale)
            .collect();
        validate(&normalized, self.left, self.dorsal)?;
        ensure!(
            geometry::chain_fit(&normalized, &region) < 0.015
                && geometry::chain_coverage(&normalized, &region) > 0.65,
            "指链与手部网格不贴合"
        );
        Ok(points)
    }
}

fn validate(points: &[Vec3; 21], left: bool, dorsal: Option<Vec3>) -> Result<()> {
    let across = (points[5] - points[17])
        .try_normalize()
        .context("食指与小指重合")?;
    let forward = points[9] - points[0];
    if let Some(axis) = dorsal {
        let back = across.cross(forward).normalize_or_zero() * if left { 1. } else { -1. };
        ensure!(back.dot(axis) > 0.8, "检测结果与手背方向冲突");
    }
    for finger in points[1..].chunks_exact(4) {
        ensure!(
            finger.windows(2).all(|p| p[0].distance(p[1]) > 0.002),
            "指节重合"
        );
    }
    for start in [5, 9, 13] {
        for joint in start..start + 4 {
            ensure!(
                (points[joint] - points[joint + 4]).dot(across) > 0.002,
                "指链重叠或顺序异常"
            );
        }
    }
    ensure!(
        (points[4] - points[20]).dot(across) > 0. && points[4].distance(points[8]) > 0.005,
        "拇指位置异常"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotated_hands_require_ordered_evidence() {
        let axes = [(Vec3::Z, 0.15), (Vec3::X, 0.08), (Vec3::Y, 0.02)];
        let forward = -Vec3::Z * 0.08;
        let across = Vec3::X * 0.05;
        assert_eq!(dorsal_axis(true, forward, across, axes), Some(Vec3::Y));
        assert_eq!(dorsal_axis(false, forward, across, axes), Some(-Vec3::Y));
        assert_eq!(dorsal_axis(true, forward, forward, axes), None);
        assert_eq!(dorsal_axis(true, forward, Vec3::Y, axes), None);
        let mut thick = axes;
        thick[2].1 = 0.08;
        assert_eq!(dorsal_axis(true, forward, across, thick), None);
    }

    #[test]
    fn palm_view_and_crossed_fingers_are_rejected() {
        let mut points = [Vec3::ZERO; 21];
        for (i, p) in points[1..].iter_mut().enumerate() {
            *p = Vec3::new(
                0.06 - (i / 4) as f32 * 0.02,
                0.08 + (i % 4) as f32 * 0.02,
                0.,
            );
        }
        assert!(validate(&points, true, Some(Vec3::Z)).is_ok());
        assert!(validate(&points, true, Some(-Vec3::Z)).is_err());
        points.swap(8, 12);
        assert!(validate(&points, true, None).is_err());
    }

    #[test]
    fn crop_uses_actual_pixel_edges() {
        let size = Vec2::splat(100.);
        assert_eq!(
            crop_rect([0.105, 0.201, 0.704, 0.89], size).unwrap(),
            (10, 20, 61, 69)
        );
        assert!(crop_rect([0.7, 0., 0.2, 1.], size).is_err());
        assert!(crop_rect([0., 0., f32::NAN, 1.], size).is_err());
        assert!(crop_rect([0., 0., 0.9, 0.1], size).is_err());
    }

    #[test]
    fn rotated_click_uses_original_depth_and_sha_axes() {
        fn shareable<T: Send + Sync>() {}
        shareable::<Frame>();
        let mut depth = vec![1.; 100];
        depth[52] = 0.25;
        let frame = Frame {
            image: RgbaImage::new(10, 10),
            rotation: -Vec2::Y,
            left: true,
            wrist: Vec3::ZERO,
            region: vec![],
            dorsal: None,
            scale: 1.,
            ordered: false,
            raw: FaceFrame {
                color: vec![],
                depth,
                view_projection: glam::Mat4::IDENTITY,
                view_projection_inverse: glam::Mat4::IDENTITY,
                width: 10,
                height: 10,
                center: Vec3::ZERO,
                radius: 1.,
                distance: 1.,
                part_bounds: vec![],
            },
        };
        assert!(
            frame
                .point([0.45, 0.25])
                .unwrap()
                .distance(Vec3::new(-0.5, -0.25, -0.1))
                < 1e-5
        );
        let projected = frame.project(frame.point([0.45, 0.25]).unwrap());
        assert!((Vec2::from(projected) - Vec2::new(0.45, 0.25)).length() < 1e-5);
        assert!(frame.point([0.9, 0.9]).is_none());
        assert!(frame.point([f32::NAN, 0.5]).is_none());
    }

    #[test]
    #[ignore = "需要内置 GLB、GPU 和 MediaPipe"]
    fn two_stage_hands() -> Result<()> {
        runtime::configure_mediapipe()?;
        let source = runtime::test_model_path()?;
        for name in ["nren-12_preview.glb", "role-1_export.glb"] {
            let model = source.with_file_name(name);
            let (_, _, _, anchors, _) = crate::pose_detect::auto::preview(&model, |_| {})?;
            let results = automatic(&model, [true, true], Some(anchors));
            let mut accepted = 0;
            for (side, result) in ["left", "right"].into_iter().zip(results) {
                match result {
                    Ok(points) => {
                        ensure!(points.iter().all(|p| p.is_finite()));
                        accepted += 1;
                    }
                    Err(e) => eprintln!("{name} {side}: {e:#}"),
                }
            }
            ensure!(accepted == 2, "{name} 手部检测不足");
            for left in [true, false] {
                let started = std::time::Instant::now();
                let mut result = automatic(&model, [left, !left], None);
                eprintln!("{name} single left={left} elapsed={:?}", started.elapsed());
                ensure!(result[usize::from(left)].is_err());
                let points = result[usize::from(!left)]
                    .as_mut()
                    .map_err(|e| anyhow::anyhow!("{name} left={left}: {e}"))?;
                ensure!(points.iter().all(|p| p.is_finite()));
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "需要 GLB、GPU 和 MediaPipe"]
    fn closeup_keeps_only_labelled_hand() -> Result<()> {
        runtime::configure_mediapipe()?;
        let model = std::env::var_os("MODEL_BONES_HAND_MODEL")
            .map(PathBuf::from)
            .map(Ok).unwrap_or_else(runtime::test_model_path)?;
        let mut session = Session::new(&model, Some(HashMap::new()))?;
        for left in [true, false] {
            let started = std::time::Instant::now();
            let frame = session.shoot(left, false, 0, false, None)?;
            eprintln!("left={left} shoot={:?}", started.elapsed());
            ensure!(frame.region.len() > 32, "hand region too small");
            let (mut visible, mut far) = (0usize, 0usize);
            for y in (0..SHOT_SIZE).step_by(4) {
                for x in (0..SHOT_SIZE).step_by(4) {
                    let uv = [
                        (x as f32 + 0.5) / SHOT_SIZE as f32,
                        (y as f32 + 0.5) / SHOT_SIZE as f32,
                    ];
                    let Some(p) = frame.point(uv) else {
                        continue;
                    };
                    visible += 1;
                    if !frame
                        .region
                        .iter()
                        .any(|q| q.distance(p) < 0.05 * frame.scale)
                    {
                        far += 1;
                    }
                }
            }
            eprintln!(
                "left={left} visible={visible} far={far} region={}",
                frame.region.len()
            );
            ensure!(visible > 0, "no hand pixels rendered");
            ensure!(far == 0, "close-up draws non-hand geometry: {far}/{visible}");
            if let Ok(dir) = std::env::var("MODEL_BONES_HAND_SHOT_OUT") {
                let dir = PathBuf::from(dir);
                std::fs::create_dir_all(&dir)?;
                let file = if left { "hand-left.png" } else { "hand-right.png" };
                frame.image.save(dir.join(file))?;
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "需要内置 GLB、GPU 和 MediaPipe"]
    fn bundled_model() -> Result<()> {
        let model = runtime::test_model_path()?;
        let [left, right] = automatic(&model, [true, true], None);
        eprintln!("left: {left:?}, right: {right:?}");
        for (is_left, result) in [(true, left), (false, right)] {
            match result {
                Err(error) if error.to_string().contains("无法确认手背方向") => {
                    let preview = frame(&model, is_left, false, 0, None)?;
                    assert_eq!(preview.image.dimensions(), (SHOT_SIZE, SHOT_SIZE));
                    ensure!(preview.raw.depth.iter().any(|z| *z < 0.99999));
                }
                other => {
                    ensure!(other?.iter().all(|v| v.is_finite()));
                }
            }
        }
        Ok(())
    }
}
