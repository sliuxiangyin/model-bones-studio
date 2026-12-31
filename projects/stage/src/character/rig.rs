//! 人形角色骨架角色映射：把任意命名的人形骨架识别成一组标准角色。
//!
//! 这套角色名就是 Stage 与 Studio 人物之间的替换接口：
//! 1. 默认按常见命名自动识别（Rigify `DEF-thigh.L`、Mixamo `mixamorig:LeftUpLeg`、
//!    Studio/ARP `thigh_l`、`pelvis`、`upper_arm_r` 等）；
//! 2. 自动识别不全时，可用 JSON 角色表显式覆盖（角色名 → 骨骼节点名或下标）；
//! 3. 动画片段按 glTF 通道直接驱动骨架节点，不依赖具体骨骼名；
//!    只有特写脸部锚点、挥手叠加这类人形语义才使用角色表。
//!
//! 约定：角色面向 +Z、+Y 向上、单位米（资产不是米时由 `CharacterAsset::scale` 归一）。

use std::collections::BTreeMap;

use anyhow::{Result, bail};

use super::asset::NodeRest;

/// 标准人形角色。左右以角色自身为准：Left 在角色左侧（面向 +Z 时为 +X）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HumanoidRole {
    Hips,
    Spine,
    Chest,
    Neck,
    Head,
    Jaw,
    LeftShoulder,
    LeftUpperArm,
    LeftForeArm,
    LeftHand,
    RightShoulder,
    RightUpperArm,
    RightForeArm,
    RightHand,
    LeftThigh,
    LeftShin,
    LeftFoot,
    LeftToe,
    RightThigh,
    RightShin,
    RightFoot,
    RightToe,
}

impl HumanoidRole {
    /// 全部角色，顺序固定。
    pub const ALL: [HumanoidRole; 22] = [
        HumanoidRole::Hips,
        HumanoidRole::Spine,
        HumanoidRole::Chest,
        HumanoidRole::Neck,
        HumanoidRole::Head,
        HumanoidRole::Jaw,
        HumanoidRole::LeftShoulder,
        HumanoidRole::LeftUpperArm,
        HumanoidRole::LeftForeArm,
        HumanoidRole::LeftHand,
        HumanoidRole::RightShoulder,
        HumanoidRole::RightUpperArm,
        HumanoidRole::RightForeArm,
        HumanoidRole::RightHand,
        HumanoidRole::LeftThigh,
        HumanoidRole::LeftShin,
        HumanoidRole::LeftFoot,
        HumanoidRole::LeftToe,
        HumanoidRole::RightThigh,
        HumanoidRole::RightShin,
        HumanoidRole::RightFoot,
        HumanoidRole::RightToe,
    ];

    /// 动作与取景必需的躯干、四肢角色（手指、下颌可选）。
    pub const CORE: [HumanoidRole; 14] = [
        HumanoidRole::Hips,
        HumanoidRole::Head,
        HumanoidRole::LeftUpperArm,
        HumanoidRole::RightUpperArm,
        HumanoidRole::LeftForeArm,
        HumanoidRole::RightForeArm,
        HumanoidRole::LeftThigh,
        HumanoidRole::RightThigh,
        HumanoidRole::LeftShin,
        HumanoidRole::RightShin,
        HumanoidRole::LeftFoot,
        HumanoidRole::RightFoot,
        HumanoidRole::Chest,
        HumanoidRole::Neck,
    ];

    /// 角色的规范名（用于 JSON 角色表与报告）。
    pub fn name(self) -> &'static str {
        match self {
            HumanoidRole::Hips => "hips",
            HumanoidRole::Spine => "spine",
            HumanoidRole::Chest => "chest",
            HumanoidRole::Neck => "neck",
            HumanoidRole::Head => "head",
            HumanoidRole::Jaw => "jaw",
            HumanoidRole::LeftShoulder => "left_shoulder",
            HumanoidRole::LeftUpperArm => "left_upper_arm",
            HumanoidRole::LeftForeArm => "left_fore_arm",
            HumanoidRole::LeftHand => "left_hand",
            HumanoidRole::RightShoulder => "right_shoulder",
            HumanoidRole::RightUpperArm => "right_upper_arm",
            HumanoidRole::RightForeArm => "right_fore_arm",
            HumanoidRole::RightHand => "right_hand",
            HumanoidRole::LeftThigh => "left_thigh",
            HumanoidRole::LeftShin => "left_shin",
            HumanoidRole::LeftFoot => "left_foot",
            HumanoidRole::LeftToe => "left_toe",
            HumanoidRole::RightThigh => "right_thigh",
            HumanoidRole::RightShin => "right_shin",
            HumanoidRole::RightFoot => "right_foot",
            HumanoidRole::RightToe => "right_toe",
        }
    }

    /// 解析角色名（接受 `left_upper_arm` / `LeftUpperArm` / `upper_arm_l` 等写法）。
    pub fn parse(text: &str) -> Option<Self> {
        let key: String = text
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .flat_map(|c| c.to_lowercase())
            .collect();
        let lookup = |role: HumanoidRole| {
            let name: String = role
                .name()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect();
            if key == name { Some(role) } else { None }
        };
        HumanoidRole::ALL.into_iter().find_map(lookup)
    }

    /// 是否为左侧角色。
    pub fn is_left(self) -> bool {
        matches!(
            self,
            HumanoidRole::LeftShoulder
                | HumanoidRole::LeftUpperArm
                | HumanoidRole::LeftForeArm
                | HumanoidRole::LeftHand
                | HumanoidRole::LeftThigh
                | HumanoidRole::LeftShin
                | HumanoidRole::LeftFoot
                | HumanoidRole::LeftToe
        )
    }
}

/// 角色表覆盖项：角色名 → 骨骼节点名（也接受节点下标字符串）。
pub type RigOverrides = BTreeMap<String, String>;

/// 一个骨架的人形角色映射结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HumanoidRig {
    roles: BTreeMap<HumanoidRole, usize>,
}

impl HumanoidRig {
    /// 自动识别；`joint_nodes` 是骨架关节的节点下标（只在这些节点里识别）。
    pub fn detect(nodes: &[NodeRest], joint_nodes: &[usize]) -> Self {
        Self::detect_with_overrides(nodes, joint_nodes, &RigOverrides::new())
            .expect("无覆盖项的自动识别不会失败")
    }

    /// 自动识别后再应用显式覆盖项（覆盖项里的节点名必须存在）。
    pub fn detect_with_overrides(
        nodes: &[NodeRest],
        joint_nodes: &[usize],
        overrides: &RigOverrides,
    ) -> Result<Self> {
        let mut rig = Self::default();
        let mut spine_candidates: Vec<(usize, usize)> = Vec::new();
        for &node in joint_nodes {
            let Some(info) = nodes.get(node) else {
                continue;
            };
            let Some(parsed) = parse_bone_name(&info.name) else {
                continue;
            };
            match parsed {
                BoneKind::SpineLike(level) => {
                    if rig.roles.contains_key(&HumanoidRole::Spine) {
                        spine_candidates.push((level, node));
                    } else {
                        rig.roles.insert(HumanoidRole::Spine, node);
                        spine_candidates.push((level, node));
                    }
                }
                BoneKind::Role(role) => {
                    // 同名角色只取第一个（视角节点在树上更靠上，优先保留）。
                    rig.roles.entry(role).or_insert(node);
                }
            }
        }
        // 没有显式 chest 时，把编号最高的脊柱节点提升为 chest（Mixamo Spine2 / Rigify spine.003）。
        if !rig.roles.contains_key(&HumanoidRole::Chest) {
            spine_candidates.sort_by_key(|(level, _)| *level);
            if let Some((_, node)) = spine_candidates.last().copied() {
                rig.roles.insert(HumanoidRole::Chest, node);
            }
        }
        for (role_text, target) in overrides {
            let role = HumanoidRole::parse(role_text)
                .ok_or_else(|| anyhow::anyhow!("角色表包含未知角色名 \"{role_text}\""))?;
            let node = resolve_node(nodes, target).ok_or_else(|| {
                anyhow::anyhow!("角色表把 {role_text} 指向不存在的骨骼 \"{target}\"")
            })?;
            if !joint_nodes.contains(&node) {
                bail!("角色表指向的骨骼 \"{target}\" 不在骨架关节列表中");
            }
            rig.roles.insert(role, node);
        }
        rig.validate()?;
        Ok(rig)
    }

    /// 校验动作与取景所需的核心角色齐全。
    pub fn validate(&self) -> Result<()> {
        let missing: Vec<&'static str> = HumanoidRole::CORE
            .into_iter()
            .filter(|role| !self.roles.contains_key(role))
            .map(|role| role.name())
            .collect();
        if !missing.is_empty() {
            bail!(
                "骨架缺少核心人形角色：{}。请使用带标准骨骼命名的角色，或通过 rig_overrides 角色表指定节点名",
                missing.join(", ")
            );
        }
        Ok(())
    }

    /// 角色对应的节点下标。
    pub fn node(&self, role: HumanoidRole) -> Option<usize> {
        self.roles.get(&role).copied()
    }

    /// 角色对应的节点下标；缺失时返回错误。
    pub fn require(&self, role: HumanoidRole) -> Result<usize> {
        self.node(role)
            .ok_or_else(|| anyhow::anyhow!("骨架缺少角色 {}", role.name()))
    }

    /// 已识别的角色总数。
    pub fn len(&self) -> usize {
        self.roles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.roles.is_empty()
    }

    /// 全部（角色，节点下标）对，按角色排序。
    pub fn entries(&self) -> impl Iterator<Item = (HumanoidRole, usize)> + '_ {
        self.roles.iter().map(|(role, node)| (*role, *node))
    }

    /// 是否有指定角色。
    pub fn has(&self, role: HumanoidRole) -> bool {
        self.roles.contains_key(&role)
    }
}

/// 关节在骨架中的解析类别。
enum BoneKind {
    /// 明确的角色。
    Role(HumanoidRole),
    /// spine / spine_01 / spine.002 这类脊柱节点，带层级编号。
    SpineLike(usize),
}

/// 把节点名解析成人形骨骼类别；手指、费解节点返回 None。
fn parse_bone_name(raw: &str) -> Option<BoneKind> {
    let lowered = raw.to_ascii_lowercase();
    // 去掉 Blender/Mixamo 命名空间前缀（"Armature|..."、"mixamorig:"）。
    let tail = lowered.rsplit('|').next().unwrap_or(&lowered);
    let tail = tail.rsplit(':').next().unwrap_or(tail);
    let tokens: Vec<&str> = tail
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.is_empty() {
        return None;
    }
    // 去掉引擎/绑定前缀。
    let mut tokens: Vec<&str> = tokens
        .into_iter()
        .filter(|token| !matches!(*token, "mixamorig" | "def" | "org" | "mch" | "armature"))
        .collect();
    if tokens.is_empty() {
        return None;
    }
    // 左侧：尾部单独的 l / 前缀 left（含 leftupleg 这种连写）。
    let mut side: Option<bool> = None; // true = left
    if tokens.len() > 1 {
        match tokens.last().copied() {
            Some("l") | Some("lf") | Some("left") => {
                side = Some(true);
                tokens.pop();
            }
            Some("r") | Some("rt") | Some("right") => {
                side = Some(false);
                tokens.pop();
            }
            _ => {}
        }
    }
    let mut compact: String = tokens.concat();
    if compact.starts_with("left") {
        side = Some(true);
        compact = compact[4..].to_string();
    } else if compact.starts_with("right") {
        side = Some(false);
        compact = compact[5..].to_string();
    }
    if compact.is_empty() {
        return None;
    }
    // 手指与面部细骨不参与角色映射；下颌单独保留。
    const FINGERS: [&str; 8] = [
        "thumb",
        "index",
        "middle",
        "ring",
        "pinky",
        "finger",
        "findex",
        "handindex",
    ];
    if FINGERS.iter().any(|needle| compact.contains(needle)) {
        return None;
    }
    let with_side = |role: fn(bool) -> Option<HumanoidRole>| side.and_then(role);
    let left_or_right = |left: HumanoidRole, right: HumanoidRole| -> Option<HumanoidRole> {
        side.map(|is_left| if is_left { left } else { right })
    };

    if compact.contains("jaw") {
        return Some(BoneKind::Role(HumanoidRole::Jaw));
    }
    if compact.contains("toe") {
        return with_side(|l| {
            Some(if l {
                HumanoidRole::LeftToe
            } else {
                HumanoidRole::RightToe
            })
        })
        .map(BoneKind::Role);
    }
    if compact.contains("foot") || compact.contains("ankle") {
        return with_side(|l| {
            Some(if l {
                HumanoidRole::LeftFoot
            } else {
                HumanoidRole::RightFoot
            })
        })
        .map(BoneKind::Role);
    }
    if compact.contains("shin") || compact.contains("calf") || compact.contains("lowerleg") {
        return with_side(|l| {
            Some(if l {
                HumanoidRole::LeftShin
            } else {
                HumanoidRole::RightShin
            })
        })
        .map(BoneKind::Role);
    }
    if compact == "leg"
        || compact.contains("shin")
        || compact.contains("calf")
        || compact.contains("lowerleg")
    {
        return with_side(|l| {
            Some(if l {
                HumanoidRole::LeftShin
            } else {
                HumanoidRole::RightShin
            })
        })
        .map(BoneKind::Role);
    }
    if compact.contains("thigh") || compact.contains("upleg") || compact.contains("upperleg") {
        return with_side(|l| {
            Some(if l {
                HumanoidRole::LeftThigh
            } else {
                HumanoidRole::RightThigh
            })
        })
        .map(BoneKind::Role);
    }
    if compact.contains("clavicle") || compact.contains("shoulder") {
        return with_side(|l| {
            Some(if l {
                HumanoidRole::LeftShoulder
            } else {
                HumanoidRole::RightShoulder
            })
        })
        .map(BoneKind::Role);
    }
    if compact.contains("forearm") || compact.contains("lowerarm") || compact.contains("elbow") {
        return with_side(|l| {
            Some(if l {
                HumanoidRole::LeftForeArm
            } else {
                HumanoidRole::RightForeArm
            })
        })
        .map(BoneKind::Role);
    }
    if compact.contains("upperarm") {
        return with_side(|l| {
            Some(if l {
                HumanoidRole::LeftUpperArm
            } else {
                HumanoidRole::RightUpperArm
            })
        })
        .map(BoneKind::Role);
    }
    if compact.contains("hand") || compact.contains("wrist") {
        return with_side(|l| {
            Some(if l {
                HumanoidRole::LeftHand
            } else {
                HumanoidRole::RightHand
            })
        })
        .map(BoneKind::Role);
    }
    if compact == "arm" || compact == "upperarm" {
        return with_side(|l| {
            Some(if l {
                HumanoidRole::LeftUpperArm
            } else {
                HumanoidRole::RightUpperArm
            })
        })
        .map(BoneKind::Role);
    }
    if compact.contains("head") && !compact.contains("end") && !compact.contains("top") {
        return Some(BoneKind::Role(HumanoidRole::Head));
    }
    if compact.contains("neck") {
        return Some(BoneKind::Role(HumanoidRole::Neck));
    }
    if compact.contains("chest") {
        return Some(BoneKind::Role(HumanoidRole::Chest));
    }
    if compact.contains("pelvis") || compact.contains("hips") || compact == "hip" {
        return Some(BoneKind::Role(HumanoidRole::Hips));
    }
    if let Some(rest) = compact.strip_prefix("spine") {
        let level = rest
            .chars()
            .filter(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<usize>()
            .ok();
        return match level {
            Some(level) if level >= 2 => Some(BoneKind::SpineLike(level)),
            _ => Some(BoneKind::SpineLike(1)),
        };
    }
    // "arm" / "leg" 等单 Token 无侧别时交给后续别名，不误判。
    let _ = left_or_right;
    None
}

/// 角色表里按节点名（精确或忽略大小写）或十进制下标定位节点。
pub fn resolve_node(nodes: &[NodeRest], target: &str) -> Option<usize> {
    if let Ok(index) = target.parse::<usize>() {
        if index < nodes.len() {
            return Some(index);
        }
    }
    if let Some(index) = nodes.iter().position(|node| node.name == target) {
        return Some(index);
    }
    let lowered = target.to_ascii_lowercase();
    nodes
        .iter()
        .position(|node| node.name.to_ascii_lowercase() == lowered)
}

/// 解析可选的 JSON 角色表：`{"right_upper_arm": "DEF-upper_arm.R", ...}`。
pub fn parse_rig_overrides(value: &serde_json::Value) -> Result<RigOverrides> {
    let object = value
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("rig_overrides 必须是 JSON 对象（角色名 → 骨骼名）"))?;
    let mut overrides = RigOverrides::new();
    for (key, entry) in object {
        if HumanoidRole::parse(key).is_none() {
            bail!("rig_overrides 包含未知角色名 \"{key}\"");
        }
        let target = match entry {
            serde_json::Value::String(name) => name.clone(),
            serde_json::Value::Number(number) => number.to_string(),
            _ => bail!("rig_overrides 的 {key} 必须是骨骼名字符串或节点下标"),
        };
        overrides.insert(key.clone(), target);
    }
    Ok(overrides)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str) -> NodeRest {
        NodeRest {
            name: name.to_string(),
            parent: None,
            translation: glam::Vec3::ZERO,
            rotation: glam::Quat::IDENTITY,
            scale: glam::Vec3::ONE,
            world: glam::Mat4::IDENTITY,
        }
    }

    #[test]
    fn detects_rigify_names() {
        let names = [
            "DEF-hips",
            "DEF-spine.001",
            "DEF-spine.003",
            "DEF-neck",
            "DEF-head",
            "DEF-shoulder.L",
            "DEF-upper_arm.L",
            "DEF-forearm.L",
            "DEF-hand.L",
            "DEF-shoulder.R",
            "DEF-upper_arm.R",
            "DEF-forearm.R",
            "DEF-hand.R",
            "DEF-thigh.L",
            "DEF-shin.L",
            "DEF-foot.L",
            "DEF-toe.L",
            "DEF-thigh.R",
            "DEF-shin.R",
            "DEF-foot.R",
            "DEF-toe.R",
            "DEF-f_index.01.L",
        ];
        let nodes: Vec<NodeRest> = names.iter().map(|name| node(name)).collect();
        let joints: Vec<usize> = (0..nodes.len()).collect();
        let rig = HumanoidRig::detect(&nodes, &joints);
        assert_eq!(rig.node(HumanoidRole::Hips), Some(0));
        assert_eq!(rig.node(HumanoidRole::Chest), Some(2));
        assert_eq!(rig.node(HumanoidRole::LeftUpperArm), Some(6));
        assert_eq!(rig.node(HumanoidRole::RightFoot), Some(19));
        assert!(!rig.has(HumanoidRole::Jaw));
    }

    #[test]
    fn detects_mixamo_and_arp_names() {
        let mixamo = [
            "mixamorig:Hips",
            "mixamorig:Spine",
            "mixamorig:Spine2",
            "mixamorig:Neck",
            "mixamorig:Head",
            "mixamorig:LeftShoulder",
            "mixamorig:LeftArm",
            "mixamorig:LeftForeArm",
            "mixamorig:LeftHand",
            "mixamorig:RightArm",
            "mixamorig:RightForeArm",
            "mixamorig:RightHand",
            "mixamorig:LeftUpLeg",
            "mixamorig:LeftLeg",
            "mixamorig:LeftFoot",
            "mixamorig:RightUpLeg",
            "mixamorig:RightLeg",
            "mixamorig:RightFoot",
        ];
        let nodes: Vec<NodeRest> = mixamo.iter().map(|name| node(name)).collect();
        let joints: Vec<usize> = (0..nodes.len()).collect();
        let rig = HumanoidRig::detect(&nodes, &joints);
        assert_eq!(rig.node(HumanoidRole::LeftUpperArm), Some(6));
        assert_eq!(rig.node(HumanoidRole::RightThigh), Some(15));
        assert_eq!(rig.node(HumanoidRole::Chest), Some(2));

        let arp = [
            "pelvis",
            "spine_01",
            "chest",
            "neck",
            "head",
            "clavicle_l",
            "upper_arm_l",
            "forearm_l",
            "hand_l",
            "upper_arm_r",
            "forearm_r",
            "hand_r",
            "thigh_l",
            "shin_l",
            "foot_l",
            "thigh_r",
            "shin_r",
            "foot_r",
        ];
        let nodes: Vec<NodeRest> = arp.iter().map(|name| node(name)).collect();
        let rig = HumanoidRig::detect(&nodes, &(0..nodes.len()).collect::<Vec<_>>());
        assert_eq!(rig.node(HumanoidRole::Hips), Some(0));
        assert_eq!(rig.node(HumanoidRole::LeftForeArm), Some(7));
        assert_eq!(rig.node(HumanoidRole::RightFoot), Some(17));
    }

    #[test]
    fn explicit_overrides_fix_odd_names() {
        let names = ["root", "b0", "b1", "b2", "b3", "b4", "b5"];
        let nodes: Vec<NodeRest> = names.iter().map(|name| node(name)).collect();
        let mut overrides = RigOverrides::new();
        for (role, target) in [
            ("hips", "b0"),
            ("chest", "b1"),
            ("neck", "b2"),
            ("head", "b3"),
            ("left_upper_arm", "b4"),
            ("right_upper_arm", "b4"),
            ("left_fore_arm", "b5"),
            ("right_fore_arm", "b5"),
            ("left_thigh", "b4"),
            ("right_thigh", "b4"),
            ("left_shin", "b5"),
            ("right_shin", "b5"),
            ("left_foot", "b5"),
            ("right_foot", "b5"),
        ] {
            overrides.insert(role.to_string(), target.to_string());
        }
        let rig =
            HumanoidRig::detect_with_overrides(&nodes, &[1, 2, 3, 4, 5, 6], &overrides).unwrap();
        assert_eq!(rig.node(HumanoidRole::Hips), Some(1));
        assert_eq!(rig.node(HumanoidRole::Head), Some(4));
        let parsed = parse_rig_overrides(&serde_json::json!({"head": "b3"})).unwrap();
        assert_eq!(parsed.get("head").map(String::as_str), Some("b3"));
    }
}
