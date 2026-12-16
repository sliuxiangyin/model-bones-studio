//! 面部 pose 验收（P2-3）：眨眼 / 张嘴 / 皱眉。
//!
//! 出图走工程自己的 WGPU 渲染器，不用外部工具，这样图和视口看到的是同一套
//! 管线。
//!
//! **旋转轴与方向由语义决定，不写死**：每个键声明它要什么方向，然后遍历
//! 三个局部轴 × 两个符号，取满足该语义的那一档。这样骨骼朝向一变，判定
//! 不用跟着改；报告里写明实际用的是哪一档。
//!
//! **诚实口径**：眼睑皮肤不是独立网格，它就在头壳里。所以眨眼靠的是头壳
//! 顶点的**上睑权重带**（上睑弧 1.0，向外衰减，内外眦衰减到 0）加上铰链轴
//! 过眼球球心的枢轴；实测绕该轴转 52° 时眼裂闭合。睑皮周围的皮肤会被拉伸，
//! 这是权重带衰减半径决定的，验收看眼裂是否闭合，不看皮肤是否光滑。

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use glam::{Mat4, Vec3};

use crate::config::BoneName;
use crate::face_shot::{FaceShotOptions, run_with_pose};
use crate::loader::{LoadedCharacter, load_glb};
use crate::pose::{PoseState, RigBind, compute_joint_matrices};

/// 键在位移上的语义要求。
#[derive(Clone, Copy)]
pub enum AxisIntent {
    /// 竖直方向要向下（眨眼合拢、皱眉下压、张嘴时下巴下沉）。
    Down,
    /// 竖直方向要向上（扬眉）。
    Up,
}

/// 一个面部 pose 键。
pub struct FacePose {
    /// 稳定标识，用于文件名与报告。
    pub name: &'static str,
    /// 中文标签。
    pub label: &'static str,
    /// 驱动的骨骼。
    pub bone: &'static str,
    /// 旋转角度（度）。
    pub degrees: f32,
    /// 位移方向要求。
    pub intent: AxisIntent,
    /// 铰链骨只绕骨长方向（局部 Y）转。
    ///
    /// 上睑骨是铰链骨：骨长方向就是过眼球球心的横轴。不锁轴的话，"向下位移
    /// 最大"这个语义评分会选到绕前后轴摆动——位移更大，但眼皮是横着甩下去
    /// 的，不是眨。
    pub hinge: bool,
    /// 额外的模型空间平移（SHA 空间），在旋转之后应用。`jaw_open` 用它表达
    /// 髁突的前下滑动；纯旋转会让下巴向后缩而不是向前下张开。
    pub translation: Option<Vec3>,
    /// 该键的判定说明。
    pub expectation: &'static str,
}

/// 面部 pose 键集合。
pub fn face_poses() -> Vec<FacePose> {
    vec![
        FacePose {
            name: "blink_l",
            label: "左眨眼",
            bone: BoneName::LidUpperL.as_str(),
            degrees: 52.0,
            intent: AxisIntent::Down,
            hinge: true,
            translation: None,
            expectation: "左上睑皮肤与上睫毛随上睑骨绕眼球横轴下转，眼裂闭合",
        },
        FacePose {
            name: "blink_r",
            label: "右眨眼",
            bone: BoneName::LidUpperR.as_str(),
            degrees: 52.0,
            intent: AxisIntent::Down,
            hinge: true,
            translation: None,
            expectation: "右上睑皮肤与上睫毛随上睑骨绕眼球横轴下转，眼裂闭合",
        },
        FacePose {
            name: "jaw_open",
            label: "张嘴",
            bone: BoneName::Jaw.as_str(),
            degrees: 20.0,
            intent: AxisIntent::Down,
            hinge: false,
            // 髁突前下滑动：向前（-Y）0.05、向下（-Z）0.01。纯旋转会把下巴
            // 向后缩（实测均值 +0.044Y），前移抵消后缩并让下巴真实向前下张开。
            translation: Some(Vec3::new(0.0, -0.05, -0.01)),
            expectation: "下唇、口腔底、下牙与舌头随下颌绕髁突轴下移，上下唇沿口裂线分开露出口腔",
        },
        FacePose {
            name: "brow_down",
            label: "皱眉",
            bone: BoneName::BrowL.as_str(),
            degrees: 25.0,
            intent: AxisIntent::Down,
            hinge: false,
            translation: None,
            expectation: "左眉随眉骨下压，眉部高度下降",
        },
        FacePose {
            name: "brow_up",
            label: "扬眉",
            bone: BoneName::BrowL.as_str(),
            degrees: 25.0,
            intent: AxisIntent::Up,
            hinge: false,
            translation: None,
            expectation: "左眉随眉骨上抬，眉周头壳皮肤同步上移",
        },
    ]
}

/// 一张出图与其实测结论。
pub struct FacePoseShot {
    pub pose: FacePose,
    /// 实际采用的旋转轴（0 = X, 1 = Y, 2 = Z）。
    pub axis: usize,
    pub png: PathBuf,
    /// 该键的实测描述。
    pub detail: String,
    /// 判定结果：pass / warning / block。
    pub status: &'static str,
}

/// 跑一个面部 pose：渲染正面图并测量被驱动部件的位移。
pub fn run_face_pose(
    model_path: &Path,
    pose: &FacePose,
    out_png: &Path,
    size: u32,
) -> Result<FacePoseShot> {
    let loaded = load_glb(model_path)
        .with_context(|| format!("failed to load {}", model_path.display()))?;
    let bind = RigBind::build(&loaded.skeleton);
    if bind.bone_index(pose.bone).is_none() {
        bail!("bone {} missing from rig", pose.bone);
    }

    // 遍历三个局部轴 × 两个符号，取满足语义方向的那一档。
    let mut best: Option<(f32, FacePoseShot)> = None;
    // 铰链骨只试骨长方向（局部 Y），其余键遍历三轴。
    let axes: Vec<usize> = if pose.hinge { vec![1] } else { vec![0, 1, 2] };
    let bone_index = bind.bone_index(pose.bone).unwrap();
    for axis in axes {
        for sign in [1.0_f32, -1.0] {
            let mut state = PoseState::rest(bind.bone_count());
            state.set_axis_rotation(bone_index, axis, pose.degrees * sign);
            if let Some(translation) = pose.translation {
                state.set_translation(bone_index, translation);
            }
            let joints = compute_joint_matrices(&bind, &state);
            let measure = measure_pose(&loaded, &bind, pose, &joints);
            // 语义评分：方向正确时取竖直位移的绝对值，越大越好。
            let score = match pose.intent {
                AxisIntent::Down => -measure.mean.z,
                AxisIntent::Up => measure.mean.z,
            };
            if score <= 0.0 {
                continue;
            }
            let better = best.as_ref().is_none_or(|(best_score, _)| score > *best_score);
            if !better {
                continue;
            }
            let options = FaceShotOptions {
                out_png: out_png.to_path_buf(),
                width: size,
                height: size,
                verbose: false,
                ..FaceShotOptions::default()
            };
            run_with_pose(model_path, &options, &state)
                .with_context(|| format!("failed to render face pose {}", pose.name))?;
            let shot = FacePoseShot {
                pose: FacePose {
                    name: pose.name,
                    label: pose.label,
                    bone: pose.bone,
                    degrees: pose.degrees * sign,
                    intent: pose.intent,
                    hinge: pose.hinge,
                    translation: pose.translation,
                    expectation: pose.expectation,
                },
                axis,
                png: out_png.to_path_buf(),
                detail: measure.detail,
                status: measure.status,
            };
            best = Some((score, shot));
        }
    }
    best.map(|(_, shot)| shot)
        .ok_or_else(|| anyhow::anyhow!("face pose {} found no rotation matching its direction intent", pose.name))
}

/// 一次测量的结果。
struct Measurement {
    /// 平均位移向量。
    mean: Vec3,
    detail: String,
    status: &'static str,
}

/// 一个头壳顶点在该 pose 下的行为。
struct ShellSample {
    rest: Vec3,
    moved: Vec3,
    /// 对被测骨骼的权重。
    weight: f32,
    /// 对 head 骨的权重（判唇缝上下缘用）。
    head_weight: f32,
}

impl ShellSample {
    fn delta(&self) -> Vec3 {
        self.moved - self.rest
    }
}

/// 混合权重蒙皮：Σ w · joints[j] · p。
///
/// 睑皮、唇缝过渡带都是多骨混权的，单骨变换会把它们算歪——这正是旧判据
/// 只敢数"部件顶点动没动"的原因。
fn skin_point(rest: Vec3, slots: &[u32; 4], weights: &[f32; 4], joints: &[Mat4]) -> Vec3 {
    let mut out = Vec3::ZERO;
    for slot in 0..4 {
        let w = weights[slot];
        if w <= 0.0 {
            continue;
        }
        if let Some(matrix) = joints.get(slots[slot] as usize) {
            out += w * matrix.transform_point3(rest);
        }
    }
    out
}

/// 逐个头壳顶点算蒙皮后位置，并记下它与被测骨 / head 骨的权重。
fn shell_samples(
    loaded: &LoadedCharacter,
    bone_index: usize,
    head_index: Option<usize>,
    joints: &[Mat4],
) -> Vec<ShellSample> {
    let Some(shell) = loaded.head_shell else {
        return Vec::new();
    };
    let head_index = head_index.map(|i| i as u32);
    let mut out = Vec::with_capacity(shell.count);
    for offset in 0..shell.count {
        let (Some(vertex), Some(&rest)) = (
            loaded.vertices.get(shell.gpu_base + offset),
            loaded.body_mesh.positions.get(shell.body_base + offset),
        ) else {
            continue;
        };
        let mut weight = 0.0_f32;
        let mut head_weight = 0.0_f32;
        for slot in 0..4 {
            let target = vertex.joints[slot];
            if target == bone_index as u32 {
                weight += vertex.weights[slot];
            }
            if Some(target) == head_index {
                head_weight += vertex.weights[slot];
            }
        }
        out.push(ShellSample {
            rest,
            moved: skin_point(rest, &vertex.joints, &vertex.weights, joints),
            weight,
            head_weight,
        });
    }
    out
}

fn config_head() -> &'static str {
    BoneName::Head.as_str()
}
/// 一次语义验收：若干结论行 + 判定。
struct Semantics {
    lines: Vec<String>,
    status: &'static str,
}

/// C1/C2 语义验收：不再问"动没动"，而是问"该发生的形变发生了没有"。
///
/// * 眨眼——上睑缘相对眦线（`median_z`）的高度还剩多少，即闭合率；
/// * 张嘴——唇缝上下缘之间的开口量增量（下唇下沉、上唇基本不动）；
/// * 眉——眉毛自身位移方向，加上眉周头壳皮肤是否同向跟随（C2）。
fn semantic_check(
    loaded: &LoadedCharacter,
    pose: &FacePose,
    driven_mean: Vec3,
    samples: &[ShellSample],
) -> Semantics {
    let mut lines: Vec<String> = Vec::new();
    let mut status = "pass";

    // C2 公共段：头壳上被这根骨"带一半"的顶点（0.15 ≤ w ≤ 0.95）。
    let followers: Vec<&ShellSample> = samples
        .iter()
        .filter(|s| s.weight >= 0.15 && s.weight <= 0.95)
        .collect();
    let follower_line = if followers.is_empty() {
        format!(
            "头壳无 {} 的混合权重顶点：该骨只驱动独立部件，周围皮肤不跟随",
            pose.bone
        )
    } else {
        let count = followers.len() as f32;
        let mean_delta = followers.iter().map(|s| s.delta()).sum::<Vec3>() / count;
        let reference = driven_mean.normalize_or_zero();
        let same = followers
            .iter()
            .filter(|s| {
                let d = s.delta();
                d.length() > 1e-5 && reference != Vec3::ZERO && d.normalize().dot(reference) > 0.7
            })
            .count();
        let magnitude = followers.iter().map(|s| s.delta().length()).sum::<f32>() / count;
        format!(
            "头壳跟随 {} 顶点（w 0.15–0.95）均值位移 ({:+.4},{:+.4},{:+.4}) 平均 {:.4}，与驱动部件同向 {}/{}",
            followers.len(),
            mean_delta.x,
            mean_delta.y,
            mean_delta.z,
            magnitude,
            same,
            followers.len()
        )
    };

    match pose.name {
        "blink_l" | "blink_r" => {
            let band = loaded.lid_bands.iter().find(|b| b.bone.as_str() == pose.bone);
            let Some(band) = band else {
                lines.push(format!("骨 {} 没有睑带几何，闭合率无法计算", pose.bone));
                status = "block";
                lines.push(follower_line);
                return Semantics { lines, status };
            };
            // 睑缘 = 权重 ≥ 0.9 的头壳顶点（带内权重 1.0 落在睑缘弧上）。
            let margin: Vec<&ShellSample> = samples.iter().filter(|s| s.weight >= 0.9).collect();
            if margin.len() < 4 {
                lines.push(format!(
                    "睑缘顶点只有 {} 个（w≥0.9）：睑带权重没落到头壳上",
                    margin.len()
                ));
                status = "block";
            } else {
                let n = margin.len() as f32;
                let rest_gap = margin.iter().map(|s| s.rest.z - band.median_z).sum::<f32>() / n;
                let posed_gap = margin.iter().map(|s| s.moved.z - band.median_z).sum::<f32>() / n;
                if rest_gap.abs() > 1e-4 {
                    let closure = (1.0 - posed_gap / rest_gap).clamp(-1.0, 2.0);
                    lines.push(format!(
                        "睑缘相对眦线 z {:+.4} → {:+.4}（{} 顶点），闭合率 {:.0}%",
                        rest_gap,
                        posed_gap,
                        margin.len(),
                        closure * 100.0
                    ));
                    status = if closure >= 0.75 {
                        "pass"
                    } else if closure >= 0.4 {
                        "warning"
                    } else {
                        "block"
                    };
                } else {
                    lines.push(format!(
                        "睑缘在静止时几乎落在眦线上（gap {:+.5}），闭合率不可用：睑带中位数可能偏了",
                        rest_gap
                    ));
                    status = "warning";
                }
            }
            lines.push(follower_line);
        }
        "jaw_open" => {
            // 只取口部窗口，避免脸颊 / 后脑的顶点混进上下缘。
            let window: Vec<&ShellSample> = samples
                .iter()
                .filter(|s| s.rest.x.abs() <= 0.12)
                .collect();
            let jaw_edge: Vec<&ShellSample> =
                window.iter().copied().filter(|s| s.weight >= 0.9).collect();
            if jaw_edge.len() < 4 {
                lines.push(format!(
                    "口部窗口内下颌权重顶点只有 {} 个，开口量无法计算",
                    jaw_edge.len()
                ));
                status = "block";
                lines.push(follower_line);
                return Semantics { lines, status };
            }
            let jaw_top = jaw_edge
                .iter()
                .map(|s| s.rest.z)
                .fold(f32::MIN, f32::max);
            // 下唇上缘：下颌区顶边那一条。
            let lower: Vec<&&ShellSample> = jaw_edge
                .iter()
                .filter(|s| s.rest.z >= jaw_top - 0.004)
                .collect();
            // 上唇下缘：头壳上紧贴唇缝上方、仍归 head 的顶点。
            let upper: Vec<&ShellSample> = window
                .iter()
                .copied()
                .filter(|s| {
                    s.head_weight >= 0.95 && s.rest.z > jaw_top - 0.002 && s.rest.z < jaw_top + 0.02
                })
                .collect();
            if upper.len() < 4 || lower.is_empty() {
                lines.push(format!(
                    "唇缝上下缘取不到（上唇 {} / 下唇 {} 顶点），开口量无法计算",
                    upper.len(),
                    lower.len()
                ));
                status = "warning";
            } else {
                let lower_rest = lower.iter().map(|s| s.rest.z).sum::<f32>() / lower.len() as f32;
                let lower_posed = lower.iter().map(|s| s.moved.z).sum::<f32>() / lower.len() as f32;
                let upper_rest = upper.iter().map(|s| s.rest.z).sum::<f32>() / upper.len() as f32;
                let upper_posed = upper.iter().map(|s| s.moved.z).sum::<f32>() / upper.len() as f32;
                let gap_rest = upper_rest - lower_rest;
                let gap_posed = upper_posed - lower_posed;
                let opening = gap_posed - gap_rest;
                let upper_drift = upper_posed - upper_rest;
                lines.push(format!(
                    "唇缝开口 {:.4} → {:.4}（+{:.4}），下唇下沉 {:+.4}，上唇移动 {:+.4}",
                    gap_rest,
                    gap_posed,
                    opening,
                    lower_posed - lower_rest,
                    upper_drift
                ));
                status = if opening >= 0.01 {
                    "pass"
                } else if opening >= 0.004 {
                    "warning"
                } else {
                    "block"
                };
                if upper_drift.abs() > 0.004 {
                    lines.push(format!(
                        "上唇跟着走了 {:.4}：嘴是整块在动，不是沿唇缝张开",
                        upper_drift
                    ));
                    if status == "pass" {
                        status = "warning";
                    }
                }
            }
            lines.push(follower_line);
        }
        _ => {
            // 眉：方向语义 + 眉周皮肤连带。
            let (direction_ok, want) = match pose.intent {
                AxisIntent::Down => (driven_mean.z < -0.002, "向下"),
                AxisIntent::Up => (driven_mean.z > 0.002, "向上"),
            };
            if !direction_ok {
                lines.push(format!(
                    "眉毛竖直位移 {:+.4}，方向不是{}：实际是反着动",
                    driven_mean.z, want
                ));
                status = "block";
            }
            if followers.len() < 20 {
                lines.push(follower_line);
                lines.push(
                    "眉周头壳没有足够的混合权重：眉毛在动、旁边皮肤不动（A1 现象）".to_string(),
                );
                if status == "pass" {
                    status = "warning";
                }
            } else {
                let count = followers.len() as f32;
                let reference = driven_mean.normalize_or_zero();
                let same = followers
                    .iter()
                    .filter(|s| {
                        let d = s.delta();
                        d.length() > 1e-5
                            && reference != Vec3::ZERO
                            && d.normalize().dot(reference) > 0.7
                    })
                    .count();
                let ratio = same as f32 / count;
                lines.push(follower_line);
                if ratio < 0.7 {
                    lines.push(format!("眉周皮肤只有 {:.0}% 同向跟随", ratio * 100.0));
                    if status == "pass" {
                        status = "warning";
                    }
                }
            }
        }
    }

    Semantics { lines, status }
}

/// 测量某个 pose 实际带动了哪些部件、移动了多少，并做语义验收。
fn measure_pose(
    loaded: &LoadedCharacter,
    bind: &RigBind,
    pose: &FacePose,
    joints: &[Mat4],
) -> Measurement {
    let Some(bone_index) = bind.bone_index(pose.bone) else {
        return Measurement {
            mean: Vec3::ZERO,
            detail: format!("骨 {} 不在骨架里", pose.bone),
            status: "block",
        };
    };
    let mut moved: Vec<Vec3> = Vec::new();
    let mut hit_parts: Vec<String> = Vec::new();
    for part in &loaded.parts {
        let start = part.vertex_start;
        let end = start + part.vertex_count;
        if end > loaded.vertices.len() {
            continue;
        }
        let mut part_moved: Vec<Vec3> = Vec::new();
        for vertex in &loaded.vertices[start..end] {
            if !vertex.joints.contains(&(bone_index as u32)) {
                continue;
            }
            let bind_position = crate::face_bones::glb_point_to_sha(Vec3::from_array(vertex.position));
            let skinned = joints[bone_index].transform_point3(bind_position);
            let delta = skinned - bind_position;
            if delta.length() > 1e-5 {
                part_moved.push(delta);
            }
        }
        if !part_moved.is_empty() {
            hit_parts.push(part.node.clone());
            moved.extend(part_moved);
        }
    }
    if moved.is_empty() {
        return Measurement {
            mean: Vec3::ZERO,
            detail: format!("骨 {} 没有绑定任何部件，键不可用", pose.bone),
            status: "block",
        };
    }
    let mean = moved.iter().sum::<Vec3>() / moved.len() as f32;
    let magnitude = moved.iter().map(|d| d.length()).sum::<f32>() / moved.len() as f32;
    let max = moved.iter().map(|d| d.length()).fold(0.0_f32, f32::max);

    let samples = shell_samples(loaded, bone_index, bind.bone_index(config_head()), joints);
    let semantics = semantic_check(loaded, pose, mean, &samples);

    let mut detail = format!(
        "带动 {}（{} 顶点）均值位移 ({:+.4},{:+.4},{:+.4})，平均 {:.4} / 最大 {:.4}",
        hit_parts.join(", "),
        moved.len(),
        mean.x,
        mean.y,
        mean.z,
        magnitude,
        max
    );
    for line in &semantics.lines {
        detail.push_str("；");
        detail.push_str(line);
    }
    Measurement {
        mean,
        detail,
        status: semantics.status,
    }
}

/// 跑全部面部 pose 键，逐个出图。
#[allow(dead_code)]
pub fn run_all(
    model_path: &Path,
    out_dir: &Path,
    size: u32,
) -> Result<Vec<FacePoseShot>> {
    std::fs::create_dir_all(out_dir)
        .with_context(|| format!("failed to create {}", out_dir.display()))?;
    let mut shots = Vec::new();
    for pose in face_poses() {
        let out_png = out_dir.join(format!("{}.png", pose.name));
        shots.push(run_face_pose(model_path, &pose, &out_png, size)?);
    }
    Ok(shots)
}

/// 报告文本。接口可用与生成能力可用分开说。
pub fn format_report(shots: &[FacePoseShot]) -> String {
    let mut out = String::from("FACE POSE ACCEPTANCE (P2-3)\n");
    for shot in shots {
        out.push_str(&format!(
            "  [{:<7}] {:<10} {:<14} 轴{} {:+6.1}°  {}\n",
            shot.status,
            shot.pose.name,
            shot.pose.bone,
            ['X', 'Y', 'Z'][shot.axis],
            shot.pose.degrees,
            shot.detail
        ));
        out.push_str(&format!("           期望：{}\n", shot.pose.expectation));
        out.push_str(&format!("           出图：{}\n", shot.png.display()));
    }
    out.push_str("[note ] 眨眼键：睑皮在头壳里，靠上睑权重带驱动（上睑弧 1.0，向外衰减，");
    out.push_str("        内外眦 0）；枢轴是过眼球球心的横轴，全闭约 50–56°。\n");
    out.push_str("[note ] 判据（C1/C2）：眨眼看上睑缘相对眦线的闭合率（≥75% 算闭上，>120% 是压过头）；");
    out.push_str("        张嘴看唇缝上下缘的开口增量（≥0.01 约 2.5 mm）且上唇基本不动；");
    out.push_str("        眉看眉毛位移方向 + 眉周头壳皮肤同向跟随率（≥70%）。躯干部位一律用混权 LBS 算，\n");
    out.push_str("        所以睑皮、唇缝过渡带这些没有独立网格的皮肤也在统计里。\n");
    out
}
