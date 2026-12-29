//! P2-7 finger probes, finger poses and stretch diagnostics.

use glam::Vec3;

use crate::skeleton::StructureCheck;
use crate::skinning::{BodyMesh, SkinWeights};

use super::{PoseState, RigBind, compute_joint_matrices, cpu_skin, palette_to_bone_indices};

// --- P2-7 手指姿态探针 --------------------------------------------------------

/// 指节屈曲的符号：局部 `+X` 是铰链轴，`+Y` 沿指骨，`+Z = +X × +Y` 指向掌心，
/// 所以**正角度就是屈曲**。背侧法线在 `append_hand_bones` 里按每只手各自判定
/// （拇指在哪一侧定掌心），两侧用同一个符号。
pub(super) const CURL_SIGN: f32 = 1.0;

/// 握拳时三节的角度分配（近节最大，远节略小，符合真实握拳）。
pub(super) const FIST_DEGREES: [f32; 3] = [55.0, 65.0, 50.0];

/// 对掌：拇指根（掌骨段 `thumb_01`）绕掌心法线（局部 Z）横摆的角度。
///
/// 关节 FK 扫描（同一套 `compute_joint_matrices` 数学）实测：横摆 55° 能把拇指
/// 远节到小指远节的**掌平面内**距离收掉 45%（左）/ 58%（右）；旧值 40° 只收
/// 9%–16%。拇指 `02`/`03` 的铰链轴是按"和四指同一个掌心法线"建的，屈曲会把
/// 拇指往**手腕**方向带而不是往小指方向带（45°/35° 屈曲反而把收拢量从 0.18 压
/// 回 0.04），所以对掌以横摆为主，只留一点屈曲让拇指尖内扣。
///
/// 横摆超过 60° 会把拇指指间关节重新顶回掌面（65° 时右侧只有 −0.092），所以这里
/// 取 55°：收拢量和掌面余量都要。
pub(super) const OPPOSITION_SWING: f32 = 55.0;
/// 对掌：拇指根绕自身铰链轴（局部 X）向掌侧外展的角度，把拇指抬离掌面。
///
/// 只横摆会把拇指整根压进掌肉：这只手掌根处的掌面在背侧法线 −0.086，纯横摆后
/// 拇指指间关节在 −0.089，而拇指管半径约 0.014——管壁正好擦在掌面上，掌侧出图
/// 是一片锯齿状穿插。外展 30° 把它压到 −0.121（左）/ −0.106（右），留出管壁余量。
pub(super) const OPPOSITION_ABDUCT: f32 = 40.0;
const OPPOSITION_PROBE_ABDUCT: f32 = 50.0;
/// 对掌时拇指近节/远节的少量屈曲。
pub(super) const OPPOSITION_FLEX: [f32; 2] = [10.0, 10.0];
/// 对掌探针要求的收拢比例（掌平面内，静息时拇指远节到小指远节的距离）。
///
/// 旧阈值是绝对量 0.01：实际只缩 0.032，阈值低到拇指朝任何方向挪 1cm 都能过。
/// 按比例判定后，铰链轴建反（拇指摆向手背）会直接失败。
const OPPOSITION_MIN_CLOSURE: f32 = 0.25;

/// 非拇指的四根手指（握拳/点指都作用在它们身上）。
const FOUR_FINGERS: [&str; 4] = ["index", "middle", "ring", "pinky"];

/// 把一条「手指组 + 三节角度」写进姿态。
fn apply_curl(
    bind: &RigBind,
    pose: &mut PoseState,
    side: char,
    fingers: &[&str],
    degrees: [f32; 3],
) {
    for finger in fingers {
        for (segment, degree) in degrees.iter().enumerate() {
            let name = format!("{finger}_{:02}_{}", segment + 1, side);
            if let Some(index) = bind.bone_index(&name) {
                pose.set_axis_rotation(index, 0, degree * CURL_SIGN);
            }
        }
    }
}

/// 对掌横摆的符号：拇指根绕掌心法线（局部 Z）转 `OPPOSITION_SWING`，取让拇指尖
/// 更靠近小指尖的那个符号。
///
/// 两侧符号相反是**伪矢量**的结果：铰链轴取的是同一个语义方向（掌心法线），
/// 镜像手的旋转方向必须反号。旧实现把符号写死成"左 −1、右 +1"，换一只拇指朝向
/// 不同的资产就会静默摆反；这里按当前骨架实测，探针和出图用同一个符号。
pub(super) fn opposition_sign(bind: &RigBind, left: bool) -> f32 {
    let side = if left { 'l' } else { 'r' };
    let find = |arp: String, legacy: String| {
        bind.bone_index(&arp).or_else(|| bind.bone_index(&legacy))
    };
    let (Some(thumb_01), Some(thumb_03), Some(pinky_03)) = (
        find(format!("thumb1.{side}"), format!("thumb_01_{side}")),
        find(format!("c_thumb3.{side}"), format!("thumb_03_{side}")),
        find(format!("c_pinky3.{side}"), format!("pinky_03_{side}")),
    ) else {
        return if left { -1.0 } else { 1.0 };
    };
    let thumb_tip = bind.bone_tail(thumb_03);
    let pinky_tip = bind.bone_tail(pinky_03);
    let mut best = (f32::INFINITY, 1.0_f32);
    for sign in [1.0_f32, -1.0] {
        let mut pose = PoseState::rest(bind.bone_count());
        pose.set_axis_rotation(thumb_01, 2, OPPOSITION_SWING * sign);
        let joints = compute_joint_matrices(bind, &pose);
        let gap = joints[thumb_03]
            .transform_point3(thumb_tip)
            .distance(pinky_tip);
        if gap < best.0 {
            best = (gap, sign);
        }
    }
    best.1
}

/// 掌心参考系：`(平面上的锚点, 背侧法线)`。
///
/// 平面由 21 点里的腕点/食指根/小指根定，锚点取食指根（`index_01` 的头）；背侧
/// 法线直接从指骨局部轴反推（局部 `+Z` 指向掌心），所以不依赖 sidecar 点位。
/// 一点相对锚点沿背侧法线的有符号距离 ≤ 0 就在掌侧，> 0 就跑到手背那边去了。
fn palm_frame(bind: &RigBind, left: bool) -> Option<(Vec3, Vec3)> {
    let side = if left { 'l' } else { 'r' };
    let index_01 = bind.bone_index(&format!("index_01_{side}"))?;
    Some((bind.bone_head(index_01), -bind.bone_axes(index_01).z_axis))
}

/// 把对掌姿态写进 `pose`：拇指根同时绕掌心法线横摆、绕铰链轴向掌侧外展，
/// 两节指骨少量屈曲。
///
/// 横摆与外展是**两个轴**：Euler XYZ 先绕局部 Z 横摆，再绕局部 X 外展（和
/// `PoseState::rotation_quat` 的 `EulerRot::XYZ` 一致）。外展两侧同号（铰链轴
/// 是伪矢量，镜像后同号），横摆两侧反号（见 `opposition_sign`）。
fn apply_opposition(bind: &RigBind, pose: &mut PoseState, left: bool) {
    let side = if left { 'l' } else { 'r' };
    let sign = opposition_sign(bind, left);
    if let Some(index) = bind.bone_index(&format!("thumb_01_{side}")) {
        let abduct = OPPOSITION_PROBE_ABDUCT;
        let swing = OPPOSITION_SWING;
        pose.angles[index] = [abduct * CURL_SIGN, 0.0, swing * sign];
    }
    for (segment, degree) in OPPOSITION_FLEX.iter().enumerate() {
        if let Some(index) = bind.bone_index(&format!("thumb_{:02}_{side}", segment + 2)) {
            pose.set_axis_rotation(index, 0, degree * CURL_SIGN);
        }
    }
}

/// 掌根处的掌面深度（沿背侧法线，负数）：掌骨主导顶点里最深的那一批。
///
/// 只看掌骨中后段到掌指关节那一带（沿掌骨 0.4–1.3、离轴 ≤0.10）：拇指自己的
/// 大鱼际比掌面更深，混进来会把判据定得比实际掌面还低。取 5% 分位而不是最小值，
/// 避开个别离群顶点。
///
/// 这是**兜底**值：拇指摆到掌心的位置时，掌面在那一带可能比指根处浅，用
/// `local_palm_underside` 就地量更准。
fn palm_underside(
    bind: &RigBind,
    mesh: &BodyMesh,
    weights: &SkinWeights,
    left: bool,
    anchor: Vec3,
    dorsal: Vec3,
) -> Option<f32> {
    let side = if left { 'l' } else { 'r' };
    let hand = bind.bone_index(&format!("hand_{side}"))?;
    let middle_01 = bind.bone_index(&format!("middle_01_{side}"))?;
    let head = bind.bone_head(hand);
    let axis = bind.bone_head(middle_01) - head;
    let length_squared = axis.length_squared().max(1e-12);
    let mut depths: Vec<f32> = dominant_vertices(weights, &[format!("hand_{side}")])
        .into_iter()
        .filter_map(|index| {
            let offset = mesh.positions[index] - head;
            let along = offset.dot(axis) / length_squared;
            let perpendicular = (offset - axis * along).length();
            ((0.4..=1.3).contains(&along) && perpendicular <= 0.10)
                .then(|| (mesh.positions[index] - anchor).dot(dorsal))
        })
        .collect();
    if depths.is_empty() {
        return None;
    }
    depths.sort_by(f32::total_cmp);
    Some(depths[depths.len() / 20])
}

/// 一点正上方的掌面深度：掌骨主导顶点里，掌平面内离该点 ≤ `radius` 的那批中，
/// 沿背侧法线最深的一个。该处没有掌骨主导顶点（落在拇指自己的大鱼际上）时
/// 返回 `None`。
///
/// 为什么不能拿指根那一带的掌面深度去判掌心的拇指：掌平面是倾斜的，掌面本身
/// 也不平（掌心比指根浅），跨位置比较会凭空多出几毫米余量要求。
fn local_palm_underside(
    mesh: &BodyMesh,
    weights: &SkinWeights,
    left: bool,
    anchor: Vec3,
    dorsal: Vec3,
    point: Vec3,
    radius: f32,
) -> Option<f32> {
    let side = if left { 'l' } else { 'r' };
    let flat = |value: Vec3| value - dorsal * (value - anchor).dot(dorsal);
    let center = flat(point);
    dominant_vertices(weights, &[format!("hand_{side}")])
        .into_iter()
        .map(|index| mesh.positions[index])
        .filter(|position| flat(*position).distance(center) <= radius)
        .map(|position| (position - anchor).dot(dorsal))
        .min_by(f32::total_cmp)
}

/// 拇指远节管体穿进掌面多少（自相交审计）。
///
/// 判据只看**远节**（`thumb_02` / `thumb_03` 主导的顶点）：拇指根本来就连在手掌
/// 上，那一段与掌面必然相交，算进去等于把正常连接当失败。远节在对掌时应当整根
/// 留在掌面之前（掌侧），只要有一个顶点落到掌面之后，掌侧出图就会出现一条锯齿
/// 状的交线——旧判定只量了骨轴上的 IP / 指尖两点，管壁那一圈完全没管。
///
/// 掌面深度**就地量**：掌平面内离该点 `radius` 以内的掌骨主导顶点里最深的一个。
/// 半径内没有掌骨主导顶点（落在拇指自己的大鱼际上）就不计。
#[derive(Clone, Copy, Debug)]
struct Penetration {
    /// 落在掌面覆盖范围内、被检查的远节顶点数。
    tested: usize,
    /// 其中落到掌面之后（钻进掌肉）的顶点数。
    buried: usize,
    /// 最大穿入深度（沿背侧法线，正数=穿进掌面）。
    worst: f32,
}

fn thumb_penetration(
    mesh: &BodyMesh,
    weights: &SkinWeights,
    posed: &[Vec3],
    left: bool,
    anchor: Vec3,
    dorsal: Vec3,
) -> Penetration {
    let side = if left { 'l' } else { 'r' };
    const RADIUS: f32 = 0.03;
    let flat = |value: Vec3| value - dorsal * (value - anchor).dot(dorsal);
    let depth = |value: Vec3| (value - anchor).dot(dorsal);
    let palm: Vec<(Vec3, f32)> = dominant_vertices(weights, &[format!("hand_{side}")])
        .into_iter()
        .map(|index| (flat(mesh.positions[index]), depth(mesh.positions[index])))
        .collect();
    let names = [format!("thumb_02_{side}"), format!("thumb_03_{side}")];
    let mut report = Penetration {
        tested: 0,
        buried: 0,
        worst: 0.0,
    };
    for index in dominant_vertices(weights, &names) {
        let center = flat(posed[index]);
        let underside = palm
            .iter()
            .filter(|(position, _)| position.distance(center) <= RADIUS)
            .map(|(_, value)| *value)
            .min_by(f32::total_cmp);
        let Some(underside) = underside else { continue };
        report.tested += 1;
        let inside = depth(posed[index]) - underside;
        if inside > 0.0 {
            report.buried += 1;
            report.worst = report.worst.max(inside);
        }
    }
    report
}

/// 一根指骨在**背侧**方向超出骨轴多少：主导顶点里，沿背侧法线比骨轴（同一投影
/// 参数处的点）高得最多的那一个，取 95% 分位避开离群点。
///
/// 为什么不是"管半径"：21 点是回投影到**可见表面**的，烘焙机位在手背一侧，所以
/// 指骨的轴本来就落在背侧皮肤上，管体只往掌侧长——这个量接近 0。哪天关节改投到
/// 管心，它会自动变成一个管半径，判据不用跟着改。
fn dorsal_extent(
    bind: &RigBind,
    mesh: &BodyMesh,
    weights: &SkinWeights,
    bone: usize,
    name: &str,
    anchor: Vec3,
    dorsal: Vec3,
) -> f32 {
    let head = bind.bone_head(bone);
    let segment = bind.bone_tail(bone) - head;
    let length_squared = segment.length_squared().max(1e-12);
    let depth = |point: Vec3| (point - anchor).dot(dorsal);
    let mut offsets: Vec<f32> = dominant_vertices(weights, &[name.to_string()])
        .into_iter()
        .map(|index| {
            let point = mesh.positions[index];
            let t = ((point - head).dot(segment) / length_squared).clamp(0.0, 1.0);
            depth(point) - depth(head + segment * t)
        })
        .collect();
    if offsets.is_empty() {
        return 0.0;
    }
    offsets.sort_by(f32::total_cmp);
    offsets[(offsets.len() * 95 / 100).min(offsets.len() - 1)]
}

/// 主导骨落在 `names` 里的顶点。
fn dominant_vertices(weights: &SkinWeights, names: &[String]) -> Vec<usize> {
    let wanted: std::collections::HashSet<&str> = names.iter().map(String::as_str).collect();
    weights
        .per_vertex
        .iter()
        .enumerate()
        .filter(|(_, slot)| {
            slot[0].weight > 1e-6
                && weights
                    .palette
                    .get(slot[0].bone as usize)
                    .is_some_and(|name| wanted.contains(name.as_str()))
        })
        .map(|(index, _)| index)
        .collect()
}

/// 顶点到某点的平均距离（用绑定姿态与摆姿分别算，差值就是「收拢了多少」）。
fn mean_distance(points: &[Vec3], indices: &[usize], origin: Vec3) -> f32 {
    if indices.is_empty() {
        return 0.0;
    }
    indices
        .iter()
        .map(|&index| points[index].distance(origin))
        .sum::<f32>()
        / indices.len() as f32
}

/// 一组顶点的平均位移。
fn mean_displacement(before: &[Vec3], after: &[Vec3], indices: &[usize]) -> f32 {
    if indices.is_empty() {
        return 0.0;
    }
    indices
        .iter()
        .map(|&index| (after[index] - before[index]).length())
        .sum::<f32>()
        / indices.len() as f32
}

// Exercise the actual drag controller. A low average displacement can
// hide a single spike on the side of a stationary finger.
fn controller_checks(
    side: char,
    bind: &RigBind,
    mesh: &BodyMesh,
    weights: &SkinWeights,
    bind_positions: &[Vec3],
    palette_to_bone: &[usize],
) -> ([StructureCheck; 2], [String; 2]) {
    let side_index = usize::from(side == 'r');
    let palm_length = bind
        .bone_index(&format!("hand_{side}"))
        .map(|i| bind.bone_tail(i).distance(bind.bone_head(i)))
        .unwrap_or_default();
    let drag_limit = palm_length * 0.015;
    let owners: Vec<_> = weights
        .per_vertex
        .iter()
        .map(|slot| {
            let name = weights.palette.get(slot[0].bone as usize)?;
            super::FINGER_BONES[side_index]
                .iter()
                .position(|bones| bones.contains(&name.as_str()))
        })
        .collect();
    let mut edges = Vec::new();
    for triangle in &mesh.triangles {
        let [a, b, c] = triangle.map(|v| v as usize);
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if owners[u].is_none() && owners[v].is_none() {
                continue;
            }
            let length = bind_positions[u].distance(bind_positions[v]);
            // Discard coincident splits and near-zero edges only.
            if length > palm_length * 0.001 {
                edges.push((u, v, length));
            }
        }
    }
    let mut sampled = 0;
    let mut worst_drag = 0.0_f32;
    let mut worst_finger = "none";
    let mut worst_moving = 0.0_f32;
    let mut worst_stretch = 0.0_f32;
    let mut worst_pose = "none";
    let mut combined_stretch = 0.0_f32;
    for (digit, label) in [
        "thumb",
        "index",
        "middle",
        "ring",
        "pinky",
        "alternate",
        "opposition+curl",
        "staggered",
    ]
    .into_iter()
    .enumerate()
    {
        let mut values = super::ControllerValues::default();
        match digit {
            5 => values.finger_curl[side_index] = [0., 0., 1., 0., 1.],
            6 => {
                values.thumb_opposition[side_index] = 1.;
                values.finger_curl[side_index][0] = 1.;
            }
            7 => values.finger_curl[side_index] = [0.4, 0.85, 0.25, 1., 0.55],
            _ => values.finger_curl[side_index][digit] = 1.,
        }
        let mut pose = PoseState::rest(bind.bone_count());
        super::apply_finger_controllers(bind, &mut pose, &values);
        let joints = compute_joint_matrices(bind, &pose);
        let skinned = cpu_skin(mesh, weights, &joints, palette_to_bone);
        let mut stretch = 0.0_f32;
        for &(a, b, length) in &edges {
            let ratio = skinned[a].distance(skinned[b]) / length;
            stretch = if ratio.is_finite() {
                stretch.max(ratio)
            } else {
                f32::INFINITY
            };
        }
        if digit == 6 {
            combined_stretch = stretch;
            continue;
        }
        if stretch > worst_stretch {
            worst_stretch = stretch;
            worst_pose = label;
        }
        if !(1..=4).contains(&digit) {
            continue;
        }
        let mut total = 0_usize;
        let mut sum_displacement = 0.0_f32;
        let mut moving = 0_usize;
        for (vertex, &owner) in owners.iter().enumerate() {
            if !owner.is_some_and(|index| index != 0 && index != digit) {
                continue;
            }
            let displacement = skinned[vertex].distance(bind_positions[vertex]);
            sum_displacement += displacement;
            total += 1;
            moving += usize::from(displacement > drag_limit);
        }
        if total == 0 {
            continue;
        }
        sampled += 1;
        if sum_displacement / total as f32 > worst_drag {
            worst_drag = sum_displacement / total as f32;
            worst_finger = label;
            worst_moving = moving as f32 / total as f32;
        }
    }
    let isolation = StructureCheck {
        label: if side == 'l' {
            "finger isolation left"
        } else {
            "finger isolation right"
        },
        passed: sampled == 4 && palm_length > 0.0 && worst_drag <= drag_limit,
        detail: format!(
            "worst single-finger curl drag mean {worst_drag:.5} ({worst_finger} curls; need ≤ {drag_limit:.5} = 1.5% palm length); verts moving > limit {:.1}%",
            worst_moving * 100.0
        ),
        errors: Vec::new(),
    };
    let drag_line = format!(
        "  isolate_{side} worst {worst_finger} drag mean {worst_drag:.5} (verts > limit {:.1}%)",
        worst_moving * 100.0
    );
    let detail = format!(
        "max edge stretch {worst_stretch:.2}x ({worst_pose}, limit 2.5x), thumb opposition+curl {combined_stretch:.2}x (limit 3.0x)"
    );
    let stretch = StructureCheck {
        label: if side == 'l' {
            "finger stretch left"
        } else {
            "finger stretch right"
        },
        passed: !edges.is_empty() && worst_stretch <= 2.5 && combined_stretch <= 3.0,
        detail: detail.clone(),
        errors: Vec::new(),
    };
    (
        [isolation, stretch],
        [drag_line, format!("  stretch_{side} {detail}")],
    )
}

/// P2-7 手指语义探针：握拳、点指、对掌，外加"掌心不被指根拖走"的刚性检查。
///
/// 全部用**主导骨**选区，不用坐标盒子：指骨的位置来自 sidecar，盒子写死会把
/// 不同资产选错区。断言是位移/距离差，不是"看起来像"，所以能进回归。
pub(super) fn run_finger_probes(
    bind: &RigBind,
    mesh: &BodyMesh,
    weights: &SkinWeights,
) -> (Vec<StructureCheck>, Vec<String>) {
    let palette_to_bone = palette_to_bone_indices(bind, weights);
    let rest_joints = compute_joint_matrices(bind, &PoseState::rest(bind.bone_count()));
    let bind_positions = cpu_skin(mesh, weights, &rest_joints, &palette_to_bone);
    let mut checks = Vec::new();
    let mut lines = Vec::new();
    lines.push("--- P2-7 finger probes (dominant-bone regions, SHA space) ---".to_string());

    // 没有指骨就整组跳过，并在报告里明说，不留"假 pass"。
    if bind.bone_index("index_01_l").is_none() || bind.bone_index("index_01_r").is_none() {
        checks.push(crate::skeleton::StructureCheck {
            label: "finger probes",
            passed: false,
            detail: "no finger bones in the rig (hand landmark sidecar missing)".to_string(),
            errors: vec!["run --bake-hands, then --check".to_string()],
        });
        lines.push("  skipped: rig has no finger bones".to_string());
        return (checks, lines);
    }

    for side in ['l', 'r'] {
        let palm_name = format!("hand_{side}");
        let mut distal: Vec<String> = Vec::new();
        for finger in FOUR_FINGERS {
            distal.push(format!("{finger}_03_{side}"));
        }
        let distal_indices = dominant_vertices(weights, &distal);
        // 「掌心」只取掌骨中段周围那圈顶点。指根织带同样以 hand_* 为主导，
        // 但它本来就该跟着手指隆起，把它算进「掌心刚性」等于拿合理变形当失败。
        // 掌骨走向：腕点（hand_* 头）→ 中指掌指关节（middle_01 头）。
        let palm_anchor = bind
            .bone_index(&palm_name)
            .map(|index| bind.bone_head(index));
        let palm_seed: Vec<usize> = dominant_vertices(weights, &[palm_name.clone()]);
        if distal_indices.is_empty() || palm_seed.is_empty() {
            let missing = match (distal_indices.is_empty(), palm_seed.is_empty()) {
                (true, true) => "distal finger and palm",
                (true, false) => "distal finger",
                (false, true) => "palm",
                (false, false) => "none",
            };
            checks.push(StructureCheck {
                label: if side == 'l' {
                    "finger samples left"
                } else {
                    "finger samples right"
                },
                passed: false,
                detail: format!("no sample selection for {missing} dominant regions"),
                errors: vec![
                    "check weight palette or region selection before interpreting finger probes"
                        .to_string(),
                ],
            });
            lines.push(format!("  {side}: no sample selection for {missing} dominant regions; finger metrics unavailable"));
            continue;
        }
        let palm_indices: Vec<usize> = match palm_anchor {
            Some(head) => {
                let tail = bind
                    .bone_index(&format!("middle_01_{side}"))
                    .map(|index| bind.bone_head(index))
                    .unwrap_or(head);
                let axis = tail - head;
                let length_squared = axis.length_squared().max(1e-12);
                palm_seed
                    .iter()
                    .copied()
                    .filter(|&index| {
                        let offset = bind_positions[index] - head;
                        let along = offset.dot(axis) / length_squared;
                        let perpendicular = (offset - axis * along).length();
                        (0.2..=0.85).contains(&along) && perpendicular < 0.07
                    })
                    .collect()
            }
            None => palm_seed,
        };
        if distal_indices.is_empty() || palm_indices.is_empty() {
            checks.push(crate::skeleton::StructureCheck {
                label: if side == 'l' {
                    "finger fist left"
                } else {
                    "finger fist right"
                },
                passed: false,
                detail: "distal/palm region empty — weights do not isolate fingers".to_string(),
                errors: Vec::new(),
            });
            continue;
        }
        // 手掌中心：掌心顶点均值，掌骨屈曲时它必须基本不动。
        let palm_center = palm_indices
            .iter()
            .fold(Vec3::ZERO, |sum, &index| sum + bind_positions[index])
            / palm_indices.len() as f32;

        // 1. 握拳：四指三节同时屈曲，指尖到掌心距离必须显著缩小。
        let mut pose = PoseState::rest(bind.bone_count());
        apply_curl(bind, &mut pose, side, &FOUR_FINGERS, FIST_DEGREES);
        let joints = compute_joint_matrices(bind, &pose);
        let skinned = cpu_skin(mesh, weights, &joints, &palette_to_bone);
        let before = mean_distance(&bind_positions, &distal_indices, palm_center);
        let after = mean_distance(&skinned, &distal_indices, palm_center);
        let closed = before - after;
        let closed_ratio = if before > 1e-6 { closed / before } else { 0.0 };
        checks.push(crate::skeleton::StructureCheck {
            label: if side == 'l' {
                "finger fist left"
            } else {
                "finger fist right"
            },
            passed: closed_ratio >= 0.25,
            detail: format!(
                "{} distal verts; tip→palm {before:.4} → {after:.4} ({:+.1}%, need ≥ -25%)",
                distal_indices.len(),
                -closed_ratio * 100.0
            ),
            errors: Vec::new(),
        });
        // 屈曲方向写进报告：指尖应当往掌侧（背侧法线的负方向）走。旧报告只给
        // 距离缩放，铰链轴建反（往手背掰）时距离一样会缩，看不出方向错了。
        let fist_delta = distal_indices.iter().fold(Vec3::ZERO, |sum, &index| {
            sum + (skinned[index] - bind_positions[index])
        }) / distal_indices.len() as f32;
        lines.push(format!(
            "  fist_{side:<1}  distal {:>5} verts  tip→palm {before:.4} → {after:.4} ({:+.1}%)  mean Δ ({:+.4},{:+.4},{:+.4})",
            distal_indices.len(),
            -closed_ratio * 100.0,
            fist_delta.x,
            fist_delta.y,
            fist_delta.z
        ));

        // 2. 掌心刚性：握拳时掌心顶点平均位移必须很小。
        let palm_move = mean_displacement(&bind_positions, &skinned, &palm_indices);
        let palm_limit = 0.01;
        checks.push(crate::skeleton::StructureCheck {
            label: if side == 'l' {
                "palm stays rigid left"
            } else {
                "palm stays rigid right"
            },
            passed: palm_move <= palm_limit,
            detail: format!(
                "{} palm verts; mean displacement {palm_move:.5} (≤ {palm_limit})",
                palm_indices.len()
            ),
            errors: Vec::new(),
        });
        lines.push(format!(
            "  palm_{side:<1}  palm {:>5} verts  mean displacement {palm_move:.5}",
            palm_indices.len()
        ));

        // 3. 点指：只让食指伸直、其余三指屈曲；食指指尖几乎不动，无名指必须动。
        let mut pose = PoseState::rest(bind.bone_count());
        apply_curl(
            bind,
            &mut pose,
            side,
            &["middle", "ring", "pinky"],
            FIST_DEGREES,
        );
        let joints = compute_joint_matrices(bind, &pose);
        let skinned = cpu_skin(mesh, weights, &joints, &palette_to_bone);
        let index_indices = dominant_vertices(weights, &[format!("index_03_{side}")]);
        let ring_indices = dominant_vertices(weights, &[format!("ring_03_{side}")]);
        let index_move = mean_displacement(&bind_positions, &skinned, &index_indices);
        let ring_move = mean_displacement(&bind_positions, &skinned, &ring_indices);
        checks.push(crate::skeleton::StructureCheck {
            label: if side == 'l' { "finger point left" } else { "finger point right" },
            passed: index_move <= 0.005 && ring_move >= 0.02 && ring_move > index_move * 4.0,
            detail: format!(
                "index tip moves {index_move:.5}, ring tip moves {ring_move:.5} (isolated: index ≤ 0.005, ring ≥ 0.02)"
            ),
            errors: Vec::new(),
        });
        lines.push(format!(
            "  point_{side:<1} index tip {index_move:.5} vs ring tip {ring_move:.5}"
        ));

        let (curl_checks, curl_lines) =
            controller_checks(side, bind, mesh, weights, &bind_positions, &palette_to_bone);
        checks.extend(curl_checks);
        lines.extend(curl_lines);

        // 4. 对掌：拇指根横摆 + 掌侧外展，拇指远节必须在**掌平面内**明显靠近小指
        //    远节，并且整根拇指管留在掌面以下——穿进掌肉就是锯齿状穿插。
        //
        //    旧判定是"3D 距离缩小 ≥ 0.01"：实测只缩 0.032（9%），阈值低到拇指朝
        //    任何方向挪 1cm 都能过。纯 3D 距离还有两个毛病：看不出穿模；会惩罚
        //    "把拇指抬离掌面"这个必要动作（外展 30° 让 3D 收拢从 46% 掉到 33%，
        //    但正是它把拇指从掌肉里救出来）。所以改成掌平面内的距离 + 掌面余量。
        let left = side == 'l';
        let thumb_indices = dominant_vertices(weights, &[format!("thumb_03_{side}")]);
        let pinky_indices = dominant_vertices(weights, &[format!("pinky_03_{side}")]);
        let mut pose = PoseState::rest(bind.bone_count());
        apply_opposition(bind, &mut pose, left);
        let joints = compute_joint_matrices(bind, &pose);
        let skinned = cpu_skin(mesh, weights, &joints, &palette_to_bone);
        let palm = palm_frame(bind, left);
        let (closure, clearance) = match palm {
            Some((anchor, dorsal)) => {
                let flat = |point: Vec3| point - dorsal * (point - anchor).dot(dorsal);
                let gap_before = flat(mean_point(&bind_positions, &thumb_indices))
                    .distance(flat(mean_point(&bind_positions, &pinky_indices)));
                let gap_after = flat(mean_point(&skinned, &thumb_indices))
                    .distance(flat(mean_point(&skinned, &pinky_indices)));
                let closure = if gap_before > 1e-6 {
                    (gap_before - gap_after) / gap_before
                } else {
                    0.0
                };
                // 拇指指间关节与指尖（骨轴上的点）连同拇指在背侧多出来的那一层，
                // 必须整体在掌面以下。掌面深度就地量（`local_palm_underside`），
                // 量不到才退回指根那一带。
                let clearance = bind
                    .bone_index(&format!("thumb_03_{side}"))
                    .zip(palm_underside(bind, mesh, weights, left, anchor, dorsal))
                    .map(|(bone, fallback)| {
                        let extent = dorsal_extent(
                            bind,
                            mesh,
                            weights,
                            bone,
                            &format!("thumb_03_{side}"),
                            anchor,
                            dorsal,
                        );
                        let depth = |point: Vec3| (point - anchor).dot(dorsal);
                        let clearance_at = |point: Vec3| {
                            let underside = local_palm_underside(
                                mesh, weights, left, anchor, dorsal, point, 0.08,
                            )
                            .unwrap_or(fallback);
                            (depth(point), underside, extent)
                        };
                        (
                            clearance_at(joints[bone].transform_point3(bind.bone_head(bone))),
                            clearance_at(joints[bone].transform_point3(bind.bone_tail(bone))),
                        )
                    });
                (closure, clearance)
            }
            None => (0.0, None),
        };
        let penetration = palm.map(|(anchor, dorsal)| {
            thumb_penetration(mesh, weights, &skinned, left, anchor, dorsal)
        });
        let clear =
            clearance.is_some_and(|((ip, ip_underside, extent), (tip, tip_underside, _))| {
                ip + extent <= ip_underside && tip + extent <= tip_underside
            });
        checks.push(crate::skeleton::StructureCheck {
            label: if side == 'l' { "thumb opposition left" } else { "thumb opposition right" },
            passed: closure >= OPPOSITION_MIN_CLOSURE && clear,
            detail: match (clearance, penetration) {
                (Some(((ip, ip_underside, extent), (tip, tip_underside, _))), Some(report)) => format!(
                    "in-palm-plane closure {:+.1}% (need ≥ {:.0}%); thumb IP {ip:+.4} / tip {tip:+.4} (+{extent:.4} dorsal skin) vs palm underside above them {ip_underside:+.4} / {tip_underside:+.4}; distal tube buried {}/{} verts (worst {:+.4})",
                    closure * 100.0,
                    OPPOSITION_MIN_CLOSURE * 100.0,
                    report.buried,
                    report.tested,
                    report.worst
                ),
                _ => format!(
                    "in-palm-plane closure {:+.1}% (need ≥ {:.0}%); palm frame unavailable",
                    closure * 100.0,
                    OPPOSITION_MIN_CLOSURE * 100.0
                ),
            },
            errors: Vec::new(),
        });
        lines.push(match (clearance, penetration) {
            (Some(((ip, ip_underside, extent), (tip, tip_underside, _))), Some(report)) => format!(
                "  oppose_{side:<1} in-plane closure {:+.1}%  thumb IP {ip:+.4} (palm {ip_underside:+.4}) tip {tip:+.4} (palm {tip_underside:+.4})  dorsal skin +{extent:.4}  buried {}/{} worst {:+.4}",
                closure * 100.0,
                report.buried,
                report.tested,
                report.worst
            ),
            _ => format!(
                "  oppose_{side:<1} in-plane closure {:+.1}%  (palm frame unavailable)",
                closure * 100.0
            ),
        });
    }

    (checks, lines)
}

// --- P2-7 出图用的手指姿态 ----------------------------------------------------

/// 出图验收用的四种手指姿态（张开是静息，不需要旋转）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FingerPoseKind {
    Open,
    Fist,
    Point,
    Opposition,
}

impl FingerPoseKind {
    pub fn all() -> [Self; 4] {
        [Self::Open, Self::Fist, Self::Point, Self::Opposition]
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Fist => "fist",
            Self::Point => "point",
            Self::Opposition => "opposition",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "张开",
            Self::Fist => "握拳",
            Self::Point => "点指",
            Self::Opposition => "对掌",
        }
    }
}

/// 生成一只手的姿态，另一只手保持静息。角度与 `run_finger_probes` 完全相同，
/// 所以出图和探针判定看的是同一个姿态。
pub fn finger_pose(bind: &RigBind, kind: FingerPoseKind, left: bool) -> PoseState {
    let side = if left { 'l' } else { 'r' };
    let mut pose = PoseState::rest(bind.bone_count());
    match kind {
        FingerPoseKind::Open => {}
        FingerPoseKind::Fist => apply_curl(bind, &mut pose, side, &FOUR_FINGERS, FIST_DEGREES),
        FingerPoseKind::Point => apply_curl(
            bind,
            &mut pose,
            side,
            &["middle", "ring", "pinky"],
            FIST_DEGREES,
        ),
        // 横摆符号按当前骨架实测（`opposition_sign`），探针与出图共用同一个
        // `apply_opposition`：镜像手的旋转方向必须反号，写死成"左 −1、右 +1"在
        // 别的资产上会静默摆反，而探针当时是"两个符号都试、取好的那个"，两边会
        // 各说各话。
        FingerPoseKind::Opposition => apply_opposition(bind, &mut pose, left),
    }
    pose
}

/// 排查用：列出摆姿后拉伸最厉害的三角形（长宽比 / 面积比），附顶点主导骨。
///
/// 出图里出现"薄楔"这类拉伸伪影时，用它是哪几个顶点被扯开来定位，比盯着
/// 图猜快。进报告、不进 pass/fail。
pub fn debug_stretch(
    bind: &RigBind,
    mesh: &BodyMesh,
    weights: &SkinWeights,
    pose: &PoseState,
    top: usize,
) -> String {
    let palette_to_bone = palette_to_bone_indices(bind, weights);
    let rest_joints = compute_joint_matrices(bind, &PoseState::rest(bind.bone_count()));
    let rest = cpu_skin(mesh, weights, &rest_joints, &palette_to_bone);
    let joints = compute_joint_matrices(bind, pose);
    let posed = cpu_skin(mesh, weights, &joints, &palette_to_bone);
    let area = |a: Vec3, b: Vec3, c: Vec3| (b - a).cross(c - a).length() * 0.5;
    // 绑定面积小到比值没有意义的三角形单独计数、不进榜：低模指尖有一批零面积
    // 三角形，摆姿后比值能到上千倍（0/0 噪声），会把真正该看的拉伸挤出前 12 行。
    const MIN_BIND_AREA: f32 = 1e-6;
    let mut rows: Vec<(f32, usize, usize, usize, f32)> = Vec::new();
    let mut degenerate = 0_usize;
    for triangle in &mesh.triangles {
        let [a, b, c] = *triangle;
        let before = area(rest[a as usize], rest[b as usize], rest[c as usize]);
        let after = area(posed[a as usize], posed[b as usize], posed[c as usize]);
        if before < MIN_BIND_AREA {
            degenerate += 1;
            continue;
        }
        rows.push((after / before, a as usize, b as usize, c as usize, before));
    }
    rows.sort_by(|left, right| right.0.total_cmp(&left.0));
    let mut out = String::new();
    out.push_str("=== triangle stretch audit (posed / bind area) ===\n");
    out.push_str(&format!(
        "  {degenerate} triangles with bind area < {MIN_BIND_AREA:.0e} skipped (degenerate in the asset)\n"
    ));
    for (ratio, a, b, c, before) in rows.iter().take(top) {
        out.push_str(&format!("  x{ratio:8.2}  area {before:.6}\n"));
        for index in [a, b, c] {
            let slot = weights.per_vertex[*index];
            let names: Vec<String> = slot
                .iter()
                .filter(|influence| influence.weight > 1e-4)
                .map(|influence| {
                    format!(
                        "{} {:.2}",
                        weights
                            .palette
                            .get(influence.bone as usize)
                            .map(String::as_str)
                            .unwrap_or("?"),
                        influence.weight
                    )
                })
                .collect();
            let point = mesh.positions[*index];
            let moved = (posed[*index] - rest[*index]).length();
            out.push_str(&format!(
                "    v{index:<6} bind ({:+.4},{:+.4},{:+.4}) moved {moved:.4}  [{}]\n",
                point.x,
                point.y,
                point.z,
                names.join(", ")
            ));
        }
    }
    out
}

fn mean_point(points: &[Vec3], indices: &[usize]) -> Vec3 {
    if indices.is_empty() {
        return Vec3::ZERO;
    }
    indices
        .iter()
        .fold(Vec3::ZERO, |sum, &index| sum + points[index])
        / indices.len() as f32
}
