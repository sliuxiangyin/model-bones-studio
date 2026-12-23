//! P2-7 指骨数据：MediaPipe 手部 21 点 → SHA 空间关节，并缓存成 GLB 旁的
//! sidecar JSON。
//!
//! **为什么是 sidecar 而不是在 `load_glb` 里直接检测**：`load_glb` 是纯 CPU、
//! 同步、可重入的（GUI 线程和 headless 检查都调它），而 21 点检测要先离屏渲染
//! 一只手，再跑 MediaPipe，需要 WGPU 设备。把渲染锁进 `load_glb` 会让加载路径
//! 依赖 GPU 初始化顺序。所以拆成两段：
//!   * `--bake-hands`：渲染两只手的掌侧图 → MediaPipe 21 点 → 深度回投影 →
//!     写 `<模型名>_hand_joints.json`；
//!   * `load_glb`：读同名 sidecar（校验顶点签名），拿不到就**不加指骨**并在
//!     报告里明说，绝不编造关节。
//!
//! **左右不翻转**：实测 `handedness` 与模型侧别一致（左手报 `Left`）。这点和
//! 面部 landmark 相反（见 `face_annotate`），不要"修正"回去。
//!
//! 深度回投影得到皮肤表面的位置。加载时 loader::hand_fit 从局部截面估算
//! 指骨旋转中心，测厚不可靠时保留原链。磁盘上的检测点和签名保持不变。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use glam::{Vec3, Vec4};
use serde::{Deserialize, Serialize};

use crate::face_frame::FaceFrame;
use crate::hand_landmark::HandLandmark;

/// MediaPipe 手部关键点数量（0 腕点、1–4 拇指、5–8 食指、9–12 中指、
/// 13–16 无名指、17–20 小指）。
pub const POINT_COUNT: usize = 21;

/// sidecar 布局版本：字段语义变化时必须加一，旧文件会被判为过期。
pub const SIDECAR_VERSION: u32 = 1;

/// 一只手在 SHA 空间的 21 个关节。
#[derive(Clone, Debug)]
pub struct HandPoints {
    pub points: [Vec3; POINT_COUNT],
}

impl HandPoints {
    pub fn point(&self, index: usize) -> Vec3 {
        self.points[index.min(POINT_COUNT - 1)]
    }

    /// 腕点（MediaPipe 0 号点）。
    pub fn wrist(&self) -> Vec3 {
        self.points[0]
    }

    /// 中指掌指关节（9 号点）：掌骨（`hand_l/r`）的末端就是它。
    pub fn middle_mcp(&self) -> Vec3 {
        self.points[9]
    }

    /// 掌平面法线：由腕点、食指根、小指根三点定平面。
    ///
    /// **符号是任意的**：叉乘只给出平面，给不出哪一侧是掌心。左右手用同一个
    /// 右手定则，但叉乘是伪矢量，镜像手的法线会反号，所以不能直接把它当
    /// "掌心方向"用——要判掌心在哪一侧，用 `dorsal_normal`。
    pub fn plane_normal(&self) -> Vec3 {
        let across = (self.points[5] - self.points[0]).cross(self.points[17] - self.points[0]);
        if across.length() < 1e-6 {
            Vec3::Z
        } else {
            across.normalize()
        }
    }

    /// 拇指尖相对掌平面的有符号距离（按 `plane_normal` 的符号）。
    /// 放松的手拇指落在**掌侧**，所以这个符号直接告诉我们哪一侧是掌心。
    pub fn thumb_offset(&self) -> f32 {
        (self.points[4] - self.points[0]).dot(self.plane_normal())
    }

    /// 手背法线（背侧方向）。
    ///
    /// 指骨局部 `+Z = +X × +Y` 指向掌心，铰链轴 `+X` 是 `背侧法线 × 指骨方向`，
    /// 所以建骨要的是**背侧**法线，不是掌心法线。判据是拇指：拇指尖在掌侧，
    /// 背侧就是它的反面。
    ///
    /// 拇指几乎贴在掌平面里（|偏移| < 掌长的 5%）时符号不可靠，返回 `None`，
    /// 由调用方退回另一只手的镜像。
    pub fn dorsal_normal(&self) -> Option<Vec3> {
        let normal = self.plane_normal();
        let offset = self.thumb_offset();
        let palm_length = (self.points[5] - self.points[0]).length().max(1e-6);
        if offset.abs() < 0.05 * palm_length {
            return None;
        }
        Some(if offset > 0.0 { -normal } else { normal })
    }

    pub fn to_vec(&self) -> Vec<[f32; 3]> {
        self.points.iter().map(|p| p.to_array()).collect()
    }

    pub fn from_vec(values: &[[f32; 3]]) -> Option<Self> {
        if values.len() != POINT_COUNT {
            return None;
        }
        let mut points = [Vec3::ZERO; POINT_COUNT];
        for (slot, value) in points.iter_mut().zip(values.iter()) {
            *slot = Vec3::from_array(*value);
        }
        Some(HandPoints { points })
    }
}

/// 两只手的关节集合。缺一只手也允许（媒体检测失败时如实缺一根链，不伪造）。
#[derive(Clone, Debug, Default)]
pub struct HandJointSet {
    pub left: Option<HandPoints>,
    pub right: Option<HandPoints>,
    /// `mediapipe`（sidecar）等来源标识，写进报告。
    pub source: String,
    /// 备注（缺手原因、缓存是否过期等）。
    pub note: String,
}

impl HandJointSet {
    pub fn side_count(&self) -> usize {
        usize::from(self.left.is_some()) + usize::from(self.right.is_some())
    }

    /// 这次能提供的指骨数量（每手 15 根）。
    pub fn bone_count(&self) -> usize {
        self.side_count() * 15
    }

    pub fn is_empty(&self) -> bool {
        self.side_count() == 0
    }

    pub fn get(&self, left: bool) -> Option<&HandPoints> {
        if left { self.left.as_ref() } else { self.right.as_ref() }
    }
}

// ---- sidecar 读写 -----------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct SidecarFile {
    version: u32,
    source_glb: String,
    /// 手部区域顶点位置的量化哈希；与当前网格不符时整份缓存作废。
    vertex_signature: String,
    /// `"left"` / `"right"` → 21 个 SHA 点。
    hands: BTreeMap<String, Vec<[f32; 3]>>,
    #[serde(default)]
    detections: Vec<DetectionRecord>,
}

#[derive(Serialize, Deserialize)]
struct DetectionRecord {
    side: String,
    handedness: Option<String>,
    handedness_score: Option<f32>,
    yaw: f32,
    pitch: f32,
}

/// 工作目录里的手部关节数据文件。
pub fn sidecar_path(glb: &Path) -> Result<PathBuf> {
    crate::project::data_path(
        glb,
        crate::project::Group::Annotations,
        crate::project::files::HAND_JOINTS,
    )
}

/// 顶点集合的量化 FNV-1a 哈希：位置在 1e-4 量级上一致就认为缓存仍然有效。
pub fn vertex_signature(positions: &[Vec3]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for position in positions {
        for value in position.to_array() {
            let quantized = (value * 10_000.0).round() as i64;
            for byte in quantized.to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    hash
}

/// 读取 GLB 旁的 sidecar；缺失、版本不符或签名不符都返回 `None`（附原因）。
pub fn load_sidecar(glb: &Path, signature: u64) -> (Option<HandJointSet>, String) {
    let path = match sidecar_path(glb) {
        Ok(path) => path,
        Err(error) => return (None, format!("无法定位手部数据目录：{error}")),
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return (None, format!("no hand sidecar at {} (run --bake-hands)", path.display()));
    };
    let Ok(file) = serde_json::from_str::<SidecarFile>(&text) else {
        return (None, format!("hand sidecar {} is not valid JSON", path.display()));
    };
    if file.version != SIDECAR_VERSION {
        return (
            None,
            format!(
                "hand sidecar version {} != {SIDECAR_VERSION} (re-run --bake-hands)",
                file.version
            ),
        );
    }
    let expected = format!("{signature:016x}");
    if file.vertex_signature != expected {
        return (
            None,
            format!(
                "hand sidecar is stale: mesh signature {} != {expected} (re-run --bake-hands)",
                file.vertex_signature
            ),
        );
    }
    let left = file.hands.get("left").and_then(|values| HandPoints::from_vec(values));
    let right = file.hands.get("right").and_then(|values| HandPoints::from_vec(values));
    if left.is_none() && right.is_none() {
        return (None, format!("hand sidecar {} holds no usable hand", path.display()));
    }
    let set = HandJointSet {
        left,
        right,
        source: "mediapipe-sidecar".to_string(),
        note: path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    (Some(set), format!("hand sidecar {} loaded", path.display()))
}

/// 写出 sidecar。
pub fn save_sidecar(
    glb: &Path,
    signature: u64,
    set: &HandJointSet,
    detections: Vec<(String, Option<String>, Option<f32>, f32, f32)>,
) -> Result<PathBuf> {
    let mut hands: BTreeMap<String, Vec<[f32; 3]>> = BTreeMap::new();
    if let Some(left) = &set.left {
        hands.insert("left".to_string(), left.to_vec());
    }
    if let Some(right) = &set.right {
        hands.insert("right".to_string(), right.to_vec());
    }
    let file = SidecarFile {
        version: SIDECAR_VERSION,
        source_glb: glb
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        vertex_signature: format!("{signature:016x}"),
        hands,
        detections: detections
            .into_iter()
            .map(|(side, handedness, handedness_score, yaw, pitch)| DetectionRecord {
                side,
                handedness,
                handedness_score,
                yaw,
                pitch,
            })
            .collect(),
    };
    let path = sidecar_path(glb)?;
    let temp = path.with_extension(format!("json.{}.tmp",std::process::id()));
    std::fs::write(&temp, serde_json::to_string_pretty(&file)?)
        .with_context(|| format!("写入手部草稿 {} 失败",temp.display()))?;
    std::fs::rename(&temp,&path)
        .with_context(|| format!("failed to write {}", path.display()))?;
    Ok(path)
}

// ---- 深度回投影 -------------------------------------------------------------

/// 归一化 2D + 深度缓冲 → SHA 空间点；背景/越界返回 `None`。
///
/// 与 `face_annotate::backproject` 同一套数学（GLB Y-up → SHA Z-up），只是入参
/// 用本工程的 `HandLandmark`，免得为了复用而引入 mediapipe crate 的类型。
pub fn backproject(frame: &FaceFrame, landmark: &HandLandmark) -> Option<Vec3> {
    let column = (landmark.x * frame.width as f32).floor() as i64;
    let row = (landmark.y * frame.height as f32).floor() as i64;
    if column < 0 || row < 0 || column >= frame.width as i64 || row >= frame.height as i64 {
        return None;
    }
    let depth = sample_depth(frame, column, row)?;
    let ndc = Vec4::new(
        (column as f32 + 0.5) / frame.width as f32 * 2.0 - 1.0,
        1.0 - (row as f32 + 0.5) / frame.height as f32 * 2.0,
        depth,
        1.0,
    );
    let world = frame.view_projection_inverse * ndc;
    let world = world.truncate() / world.w;
    Some(Vec3::new(world.x, -world.z, world.y))
}

/// 取一个像素的深度；中心像素落在背景上时退回 5×5 邻域的有效深度中位数。
///
/// 为什么要有退回：MediaPipe 的指尖点会落在轮廓外一两个像素上，单像素采样一旦
/// 命中背景，`backproject_hand` 就会把**整只手**判废（21 点缺一不可），白白
/// 丢掉一次有效检测。中心像素有效时仍然只用中心像素——不改变已经烘焙过的点位，
/// 也不把邻指表面误当成自己的深度。
fn sample_depth(frame: &FaceFrame, column: i64, row: i64) -> Option<f32> {
    let at = |column: i64, row: i64| -> Option<f32> {
        if column < 0 || row < 0 || column >= frame.width as i64 || row >= frame.height as i64 {
            return None;
        }
        let depth = frame.depth[row as usize * frame.width as usize + column as usize];
        (depth.is_finite() && depth < 0.99999).then_some(depth)
    };
    if let Some(depth) = at(column, row) {
        return Some(depth);
    }
    let mut valid: Vec<f32> = Vec::with_capacity(25);
    for dy in -2..=2 {
        for dx in -2..=2 {
            if let Some(depth) = at(column + dx, row + dy) {
                valid.push(depth);
            }
        }
    }
    if valid.is_empty() {
        return None;
    }
    valid.sort_by(f32::total_cmp);
    Some(valid[valid.len() / 2])
}

/// 把一帧里的 21 个像素点整体回投影；缺任何一个点就返回 `None`。
pub fn backproject_hand(frame: &FaceFrame, landmarks: &[HandLandmark]) -> Option<HandPoints> {
    if landmarks.len() < POINT_COUNT {
        return None;
    }
    let mut points = [Vec3::ZERO; POINT_COUNT];
    for (slot, landmark) in points.iter_mut().zip(landmarks.iter()) {
        *slot = backproject(frame, landmark)?;
    }
    Some(HandPoints { points })
}

/// 21 点报告：关节位置 + 每根指骨的长度，用来和几何实测对表。
pub fn format_points(side: &str, points: &HandPoints) -> String {
    let mut out = format!("--- {side} hand joints (SHA space) ---\n");
    out.push_str("  idx  name        x        y        z\n");
    const NAMES: [&str; POINT_COUNT] = [
        "wrist", "thumb_cmc", "thumb_mcp", "thumb_ip", "thumb_tip", "index_mcp", "index_pip",
        "index_dip", "index_tip", "middle_mcp", "middle_pip", "middle_dip", "middle_tip",
        "ring_mcp", "ring_pip", "ring_dip", "ring_tip", "pinky_mcp", "pinky_pip", "pinky_dip",
        "pinky_tip",
    ];
    for (index, point) in points.points.iter().enumerate() {
        out.push_str(&format!(
            "  {index:>3}  {:<10} {:>8.4} {:>8.4} {:>8.4}\n",
            NAMES[index], point.x, point.y, point.z
        ));
    }
    out.push_str("  bone segments (length):\n");
    for (bone, head, tail) in crate::skeleton::finger_bone_segments() {
        let side_suffix = if bone.ends_with("_l") { "left" } else { "right" };
        if side_suffix != side {
            continue;
        }
        let length = (points.point(tail) - points.point(head)).length();
        out.push_str(&format!("    {bone:<14} {length:.4}\n"));
    }
    out
}