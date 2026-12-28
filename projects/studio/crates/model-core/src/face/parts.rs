//! 面部部件分类与刚性挂接（P2-0）。
//!
//! 依据 SHA-V1-骨架约定 §5 末句：「眼球、牙齿、舌头、衣服和头发是否绑定，
//! 按部件处理规则另行决定，**不因此增加必需骨骼**」——所以这一层完全在
//! SHA Skeleton 1.0 之内，不需要版本升级。
//!
//! **名称只作先验，判定靠几何**：两者一致 → 高置信度直接采纳；矛盾 → 置信度
//! 不足，标记待确认（基线硬要求：识别置信度不足时必须让用户确认类别）。
//!
//! **刚性挂接**的含义：整块部件的每个顶点 100% 权重给同一根骨，不混合、
//! 不做渐变带。眼球因此转动时不会变形，牙齿也不会被下颌权重拉扁。代价是
//! 部件自身不会变形、且与父级之间是硬边——所以真正需要柔性的眼睑要走
//! SHA 1.1 的上睑骨 + 权重带，不属于这一层。

mod bindings;
use bindings::resolve_teeth;
pub(crate) use bindings::{apply_body_selection, bind_shared_eyes, refine_bindings};

use glam::Vec3;

use crate::loader::BODY_NODE_NAME;
use crate::skeleton::DraftSkeleton;

/// 部件类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PartKind {
    /// 主体壳体，交给通用求解器做柔性蒙皮。
    Body,
    Eyeball,
    /// 人工单侧分配；合网格也只使用该侧分区。
    EyeLeft,
    EyeRight,
    TeethUpper,
    TeethLower,
    Tongue,
    EyeOtherLeft,
    EyeOtherRight,
    FacialHair,
    Rigid,
    Brow,
    Lash,
    Hair,
    Cloth,
    Shoe,
    /// 几何给出「牙」但分不出上下；由高度差解析。
    Teeth,
    /// 无法判定，保持既有绑定。
    Unknown,
}

impl PartKind {
    pub fn label(self) -> &'static str {
        match self {
            PartKind::Body => "body",
            PartKind::Eyeball => "eyeball",
            PartKind::EyeLeft => "eye-left",
            PartKind::EyeRight => "eye-right",
            PartKind::TeethUpper => "teeth-upper",
            PartKind::TeethLower => "teeth-lower",
            PartKind::Tongue => "tongue",
            PartKind::EyeOtherLeft => "eye-other-left",
            PartKind::EyeOtherRight => "eye-other-right",
            PartKind::FacialHair => "facial-hair",
            PartKind::Rigid => "rigid",
            PartKind::Brow => "brow",
            PartKind::Lash => "lash",
            PartKind::Hair => "hair",
            PartKind::Cloth => "cloth",
            PartKind::Shoe => "shoe",
            PartKind::Teeth => "teeth",
            PartKind::Unknown => "unknown",
        }
    }

    /// `label()` 的逆映射；未知标签返回 `None`（sidecar 里的类别写错了）。
    pub fn from_label(label: &str) -> Option<Self> {
        Some(match label {
            "body" => PartKind::Body,
            "eyeball" => PartKind::Eyeball,
            "eye-left" => PartKind::EyeLeft,
            "eye-right" => PartKind::EyeRight,
            "teeth-upper" => PartKind::TeethUpper,
            "teeth-lower" => PartKind::TeethLower,
            "tongue" => PartKind::Tongue,
            "eye-other-left" => Self::EyeOtherLeft,
            "eye-other-right" => Self::EyeOtherRight,
            "facial-hair" => Self::FacialHair,
            "rigid" => Self::Rigid,
            "brow" => PartKind::Brow,
            "lash" => PartKind::Lash,
            "hair" => PartKind::Hair,
            "cloth" => PartKind::Cloth,
            "shoe" => PartKind::Shoe,
            "teeth" => PartKind::Teeth,
            "unknown" => PartKind::Unknown,
            _ => return None,
        })
    }
}

/// 一个部件的几何摘要，SHA 字符空间。
#[derive(Clone, Debug)]
pub struct PartGeometry {
    pub node: String,
    pub primitive: usize,
    pub triangles: usize,
    pub min: Vec3,
    pub max: Vec3,
}

impl PartGeometry {
    pub fn extent(&self) -> Vec3 {
        self.max - self.min
    }
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
    /// GLB 场景空间包围盒 -> SHA 包围盒。
    pub fn from_scene_bounds(
        node: String,
        primitive: usize,
        triangles: usize,
        min: Vec3,
        max: Vec3,
    ) -> Self {
        Self {
            node,
            primitive,
            triangles,
            min: Vec3::new(min.x, -max.z, min.y),
            max: Vec3::new(max.x, -min.z, max.y),
        }
    }
}

/// 分类结果。
#[derive(Clone, Debug)]
pub struct PartClassification {
    pub node: String,
    pub primitive: usize,
    pub kind: PartKind,
    /// 刚性挂接的目标骨骼；None 表示保持既有绑定。
    pub bone: Option<String>,
    pub confidence: f32,
    /// 置信度不足时为 false，必须让用户确认类别后才能进入最终绑定。
    pub confirmed: bool,
    pub note: String,
    /// 人工确认过。写进 `<stem>.part-classification.json`，重开时覆盖自动分类；
    /// 自动分类永远不会把它置真。
    pub manual: bool,
}

/// 规范化节点名：只保留 ASCII 字母数字并转小写。
///
/// "HG_TeethUpper" 与 "teeth upper" 归一到同一个形状，中文名会被整个滤掉
/// （所以这个结果只用于英文关键词）。
fn flatten_name(node: &str) -> String {
    node.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// 名称先验。名称本身不能作为判据，只用来提高或降低置信度。
///
/// SHA 资产集用中文命名（"上牙齿"、"舌"），导出的模型通常用英文
/// （"HG_Eyes"、"HG_TeethUpper"）。两种拼写都要认：英文命名的导出模型若一律
/// 判成"未知"，面部骨网就拿不到牙齿与眼球的定位器，重锚定时会缺变形骨。
pub fn name_prior(node: &str) -> Option<PartKind> {
    if node == BODY_NODE_NAME {
        return Some(PartKind::Body);
    }
    let flat = flatten_name(node);
    if ["beard", "moustache", "mustache", "sideburn", "facialhair"]
        .iter()
        .any(|s| flat.contains(s))
        || node.contains(['须', '鬓'])
    {
        return Some(PartKind::FacialHair);
    }
    if ["cornea", "iris", "pupil", "角膜", "虹膜", "瞳孔"]
        .iter()
        .any(|s| node.to_lowercase().contains(s))
    {
        return match (
            flat.contains("left") || node.contains('左'),
            flat.contains("right") || node.contains('右'),
        ) {
            (true, false) => Some(PartKind::EyeOtherLeft),
            (false, true) => Some(PartKind::EyeOtherRight),
            _ => None,
        };
    }
    if node.contains("眉") {
        return Some(PartKind::Brow);
    }
    if node.contains("睫") {
        return Some(PartKind::Lash);
    }
    if node.contains("眼") {
        return Some(PartKind::Eyeball);
    }
    if node.contains("上牙") {
        return Some(PartKind::TeethUpper);
    }
    if node.contains("下牙") {
        return Some(PartKind::TeethLower);
    }
    if node.contains("牙") {
        return Some(PartKind::Teeth);
    }
    if node.contains("舌") {
        return Some(PartKind::Tongue);
    }
    if node.contains("发") {
        return Some(PartKind::Hair);
    }
    if node.contains("衣") || node.contains("袖口") {
        return Some(PartKind::Cloth);
    }
    if node.contains("鞋") {
        return Some(PartKind::Shoe);
    }
    // 英文命名：顺序要紧，"eyebrow" 含 "eye"、"teethupper" 含 "teeth"，
    // 所以更具体的先判。
    let flat = flatten_name(node);
    if flat.contains("brow") {
        return Some(PartKind::Brow);
    }
    if flat.contains("lash") {
        return Some(PartKind::Lash);
    }
    if flat.contains("eyeball") || flat.contains("eye") {
        return Some(PartKind::Eyeball);
    }
    if flat.contains("teethupper") || flat.contains("upperteeth") {
        return Some(PartKind::TeethUpper);
    }
    if flat.contains("teethlower") || flat.contains("lowerteeth") {
        return Some(PartKind::TeethLower);
    }
    if flat.contains("teeth") || flat.contains("tooth") {
        return Some(PartKind::Teeth);
    }
    if flat.contains("tongue") {
        return Some(PartKind::Tongue);
    }
    if flat.contains("hair") {
        return Some(PartKind::Hair);
    }
    if flat.contains("cloth") {
        return Some(PartKind::Cloth);
    }
    if flat.contains("shoe") {
        return Some(PartKind::Shoe);
    }
    None
}

/// 目标骨骼。side 为 true 表示 SHA +X（角色左）。
///
/// Brow 在 SHA 1.1 之前挂 head；上睑骨 / 眉骨存在时改挂眉骨，这样皱眉才能
/// 独立驱动眉毛。
pub fn target_bone(kind: PartKind, side: bool, skeleton: &DraftSkeleton) -> Option<String> {
    let name = match kind {
        PartKind::Body => return None,
        PartKind::EyeLeft => "eye_l",
        PartKind::EyeRight => "eye_r",
        PartKind::Eyeball => {
            if side {
                "eye_l"
            } else {
                "eye_r"
            }
        }
        PartKind::TeethUpper => "head",
        PartKind::TeethLower | PartKind::Tongue => "jaw",
        PartKind::Brow => {
            let brow = if side { "brow_l" } else { "brow_r" };
            if skeleton.bone(brow).is_some() {
                brow
            } else {
                "head"
            }
        }
        // 睫毛在 SHA 1.1 里随上睑骨走：睑皮动，睫毛必须跟着动，否则
        // 会出现"眼皮合上了睫毛还翘着"的破绽。
        PartKind::Lash => {
            let lid = if side { "lid_upper_l" } else { "lid_upper_r" };
            if skeleton.bone(lid).is_some() {
                lid
            } else {
                "head"
            }
        }
        PartKind::Rigid | PartKind::FacialHair | PartKind::Hair => "head",
        PartKind::EyeOtherLeft | PartKind::EyeOtherRight => return None,
        // 衣服与鞋子跨躯干，本来就该是权重而不是刚性挂接，硬绑反而做坏。
        PartKind::Cloth | PartKind::Shoe => return None,
        PartKind::Teeth | PartKind::Unknown => return None,
    };
    if skeleton.bone(name).is_some() {
        Some(name.to_string())
    } else {
        None
    }
}

/// 按几何给候选类别。只用包围盒与三角形数：够用，且不引入新的假设。
///
/// 阈值全部按头壳高度归一化，不写死绝对值。
fn geometry_kind(part: &PartGeometry, head: &PartGeometry) -> Option<PartKind> {
    let head_h = head.extent().z.max(1e-6);
    let extent = part.extent();
    let longest = extent.x.max(extent.y).max(extent.z);
    let shortest = extent.x.min(extent.y).min(extent.z);

    // 眼球：近似立方且小——球体是唯一这么紧凑的面部部件。
    if shortest > 0.0 && longest / shortest <= 1.4 && longest <= 0.30 * head_h {
        return Some(PartKind::Eyeball);
    }
    // 牙与舌：竖向薄、进深大。舌比牙窄、比牙深。
    if extent.z <= 0.16 * head_h && extent.y >= 0.15 * head_h && extent.x <= 0.40 * head_h {
        if extent.x <= 0.15 * head_h && extent.y >= 0.27 * head_h {
            return Some(PartKind::Tongue);
        }
        return Some(PartKind::Teeth);
    }
    // 睫毛：沿进深方向摊平的一层。
    if extent.y <= 0.16 * head_h && extent.z >= 0.07 * head_h && extent.x >= 0.14 * head_h {
        return Some(PartKind::Lash);
    }
    // 眉毛：沿高度方向摊平的一层。
    if extent.z <= 0.10 * head_h && extent.x >= 0.14 * head_h && extent.y <= 0.20 * head_h {
        return Some(PartKind::Brow);
    }
    // 头发：体量大，且伸到头顶之上。
    if longest > 0.60 * head_h && part.max.z > head.max.z - 0.05 * head_h {
        return Some(PartKind::Hair);
    }
    None
}

/// 判定每个部件的类别（**不需要骨架**）。
///
/// 拆成两步是为了解掉循环依赖：面部骨（`brow_l/r`）的位置要靠部件几何
/// 推导，而部件几何的判定又不该依赖"骨架里有没有这根骨"。
pub fn classify(parts: &[PartGeometry]) -> Vec<PartClassification> {
    classify_body(parts, BODY_NODE_NAME)
}

pub fn classify_body(parts: &[PartGeometry], body: &str) -> Vec<PartClassification> {
    // 主体壳体给出「头高」这把尺子；没有它几何判据无法定标，所有部件
    // 一律标为未知待人工确认，绝不猜。
    let Some(head) = parts
        .iter()
        .filter(|candidate| candidate.node == body)
        .max_by(|a, b| a.min.z.total_cmp(&b.min.z))
        .cloned()
    else {
        return parts
            .iter()
            .map(|part| PartClassification {
                node: part.node.clone(),
                primitive: part.primitive,
                kind: PartKind::Unknown,
                bone: None,
                confidence: 0.20,
                confirmed: false,
                note: "未找到主体壳体，无法建立头高尺度，保持既有绑定".to_string(),
                manual: false,
            })
            .collect();
    };

    let mut kinds: Vec<Option<PartKind>> = parts
        .iter()
        .map(|part| {
            // 空 primitive 没有面，几何判据对它没有意义。
            if part.triangles == 0 {
                return None;
            }
            geometry_kind(part, &head)
        })
        .collect();
    resolve_teeth(&mut kinds, parts);

    let mut out = Vec::with_capacity(parts.len());
    for (index, part) in parts.iter().enumerate() {
        let prior = if part.node == body {
            Some(PartKind::Body)
        } else {
            name_prior(&part.node)
        };
        let geometric = kinds[index];
        let (kind, confidence, confirmed, note) = match (prior, geometric) {
            (Some(PartKind::Body), _) => (
                PartKind::Body,
                1.0,
                true,
                "主体壳体，交给通用求解器".to_string(),
            ),
            (Some(PartKind::Teeth), Some(geo @ (PartKind::TeethUpper | PartKind::TeethLower))) => {
                (geo, 0.9, true, "牙齿按两排高度分侧".to_string())
            }
            (Some(prior), Some(geo)) if prior == geo && geo != PartKind::Teeth => (
                prior,
                0.95,
                true,
                format!("名称先验与几何一致（{}）", geo.label()),
            ),
            (Some(prior), Some(geo)) => (
                prior,
                0.35,
                false,
                format!(
                    "名称先验 {} 与几何判定 {} 矛盾，待人工确认",
                    prior.label(),
                    geo.label()
                ),
            ),
            (Some(prior), None) => (
                prior,
                0.60,
                false,
                format!("名称先验 {} 未被几何证实，待人工确认", prior.label()),
            ),
            (None, Some(geo)) => (
                geo,
                0.60,
                false,
                format!("仅几何判定为 {}，无名称线索，待人工确认", geo.label()),
            ),
            (None, None) => (
                PartKind::Unknown,
                0.20,
                false,
                "名称与几何都无法判定，保持既有绑定".to_string(),
            ),
        };

        // 牙齿上下由几何定，名称只用来校验。
        let kind = match (prior, kind) {
            (Some(PartKind::TeethUpper), PartKind::TeethLower) => PartKind::TeethUpper,
            (Some(PartKind::TeethLower), PartKind::TeethUpper) => PartKind::TeethLower,
            _ => kind,
        };

        out.push(PartClassification {
            node: part.node.clone(),
            primitive: part.primitive,
            kind,
            // 骨骼在这里还定不下来：目标骨要等骨架生成完才知道存不存在。
            bone: None,
            confidence,
            confirmed,
            note,
            manual: false,
        });
    }
    out
}

/// 给已分类的部件派目标骨骼。
///
/// 骨架此刻已经包含 SHA 1.1 的面部骨，所以眉能派到 `brow_l/r` 而不是
/// 退而求其次挂 `head`。
pub fn assign_bones(
    classifications: &mut [PartClassification],
    parts: &[PartGeometry],
    skeleton: &DraftSkeleton,
) {
    for (entry, part) in classifications.iter_mut().zip(parts.iter()) {
        let center = part.center();
        // 一个部件横跨两只眼时（导出模型常见的 "HG_Eyes"），把它刚性挂到
        // 任何一只眼都会让另一只跟着转；这种部件保持既有绑定。
        if entry.kind.is_eye() && part.shared_eyes() {
            entry.bone = None;
            continue;
        }
        let side = center.x > 0.0;
        entry.bone = target_bone(entry.kind, side, skeleton);
    }
}

/// 分类结果的短报告。
pub fn format_report(classifications: &[PartClassification]) -> String {
    let mut out = String::from("PART CLASSIFICATION (P2-0)\n");
    for entry in classifications {
        out.push_str(&format!(
            "  {:<22} #{:<2} {:<12} bone={:<8} conf={:.2} {:<9} {}\n",
            entry.node,
            entry.primitive,
            entry.kind.label(),
            entry.bone.as_deref().unwrap_or("-"),
            entry.confidence,
            if entry.confirmed {
                "confirmed"
            } else {
                "PENDING"
            },
            entry.note
        ));
    }
    out
}

// --- PENDING 上报（C4）--------------------------------------------------------
//
// PENDING 部件保持既有绑定（多为 root）：它们不会跟四肢走，动作时就是穿模。
// 旧版 `--check` 对此完全不提，报告一片绿，没人会去看分类表——问题被"静默"
// 掉了。这里把 PENDING 变成一条正式检查项：
// * 未确认且**未被人接受**的部件 → block（`--check` 退出码 1）；
// * 已在 `ACCEPTED_PENDING_PARTS` 里登记过的部件 → 打印为 accepted，不 block。
//
// 登记表就是"当前已知、且已经决定先不管"的清单。新资产多出一个 PENDING、
// 或这里删掉某一项，下一次 `--check` 立刻变红——这正是要的强制力。

/// 已被接受（暂缓处理）的 PENDING 部件，按节点名登记。
///
/// 删掉某一项 = 让 `--check` 对那个部件报 block。当前登记的衣/鞋仍是 root
/// 绑定，四肢动作时会穿模，属于"待人工确认类别后改权重方案"的已知缺口。
pub const ACCEPTED_PENDING_PARTS: &[&str] = &[
    "衣服-主",
    "衣服-左边袖口",
    "衣服-右边袖口",
    "左-鞋子",
    "右-鞋",
];

/// 一条 PENDING 部件的处置结果。
#[derive(Clone, Debug, Default)]
pub struct PendingReport {
    /// 已登记、暂缓处理的部件名。
    pub accepted: Vec<String>,
    /// 未登记、必须拦截的部件名。
    pub blocking: Vec<String>,
}

impl PendingReport {
    pub fn passed(&self) -> bool {
        self.blocking.is_empty()
    }

    pub fn total(&self) -> usize {
        self.accepted.len() + self.blocking.len()
    }
}

/// 把分类里的 PENDING 部件分成「已接受」与「必须拦截」两类。
pub fn check_pending(classifications: &[PartClassification]) -> PendingReport {
    let mut report = PendingReport::default();
    for entry in classifications.iter().filter(|entry| !entry.confirmed) {
        let name = format!("{}#{}", entry.node, entry.primitive);
        if ACCEPTED_PENDING_PARTS.contains(&entry.node.as_str()) {
            report.accepted.push(name);
        } else {
            report.blocking.push(name);
        }
    }
    report
}

/// PENDING 检查的报告段：逐条列出部件、类别、置信度、处置与后果。
pub fn format_pending(report: &PendingReport, classifications: &[PartClassification]) -> String {
    let mut out = String::new();
    let status = if report.passed() { "pass" } else { "block" };
    out.push_str(&format!(
        "=== P2-0 PENDING parts (unconfirmed → keeps its existing binding) [{status}] ===\n"
    ));
    if report.total() == 0 {
        out.push_str("  every part is confirmed; nothing is silently bound to root\n");
        return out;
    }
    for entry in classifications.iter().filter(|entry| !entry.confirmed) {
        let accepted = ACCEPTED_PENDING_PARTS.contains(&entry.node.as_str());
        out.push_str(&format!(
            "  {:<20} #{:<2} {:<12} conf={:.2} {:<9} {}\n",
            entry.node,
            entry.primitive,
            entry.kind.label(),
            entry.confidence,
            if accepted { "accepted" } else { "BLOCK" },
            entry.note
        ));
    }
    out.push_str(&format!(
        "  {} pending · {} accepted · {} blocking\n",
        report.total(),
        report.accepted.len(),
        report.blocking.len()
    ));
    out.push_str(
        "  consequence: a pending part keeps its existing binding (root for these parts), so it\n  \
         will not follow the limbs and will interpenetrate once the character animates.\n",
    );
    if !report.passed() {
        out.push_str(
            "  action: confirm the category, or register the part in\n  \
             face::parts::ACCEPTED_PENDING_PARTS if it is a known gap you are deferring.\n",
        );
    }
    out
}

#[cfg(test)]
mod tests;
