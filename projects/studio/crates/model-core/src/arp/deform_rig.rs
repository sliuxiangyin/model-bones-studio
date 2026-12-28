//! 首期变形骨输出契约（阶段 2.10）：只保留 `use_deform` 骨与 ARP 骨名，rest
//! （head/tail/roll 与朝向矩阵）与全链路结果一致；首期不建控制器，父级按**解剖链**
//! 重挂（用户 2026-12-27 确认）：脊柱→颈→头、肩→上臂各段→手→手指、髋→大腿各段→
//! 小腿各段→脚→脚趾、胸→乳腺各段；扭曲骨按沿肢体的连续分段依次串联。
//! 无法命中原版特定骨名的 `use_deform` 骨回退为原父链上最近的变形骨祖先。

use super::edit_rig::EditRig;
use super::math::{mat3_col, vec_roll_to_mat3, BoneMat3};
use glam::Vec3;
use std::collections::{HashMap, HashSet};

/// 输出骨架中的一根变形骨（rest 数据来自全链路 `_set_skeleton`+`_align_*` 结果）。
#[derive(Clone, Debug)]
pub struct DeformBone {
    pub name: String,
    pub parent: Option<usize>,
    pub head: Vec3,
    pub tail: Vec3,
    pub roll: f32,
}

impl DeformBone {
    /// Blender EditBone 朝向矩阵（列为 X/Y/Z 轴）。
    pub fn matrix(&self) -> BoneMat3 {
        vec_roll_to_mat3(self.tail - self.head, self.roll)
    }

    pub fn x_axis(&self) -> Vec3 {
        mat3_col(&self.matrix(), 0)
    }

    pub fn z_axis(&self) -> Vec3 {
        mat3_col(&self.matrix(), 2)
    }
}

#[derive(Clone, Debug)]
pub struct DeformRig {
    bones: Vec<DeformBone>,
    lookup: HashMap<String, usize>,
}

impl DeformRig {
    /// 由全链路 `EditRig` 产出仅变形骨骨架，父级按解剖链重挂。
    pub fn from_edit(rig: &EditRig) -> Self {
        let deform: Vec<usize> =
            (0..rig.len()).filter(|&i| rig.bone(i).deform).collect();
        let present: HashSet<&str> =
            deform.iter().map(|&i| rig.bone(i).name.as_str()).collect();
        let mut lookup = HashMap::new();
        for &i in &deform {
            let n = lookup.len();
            lookup.insert(rig.bone(i).name.clone(), n);
        }
        let mut bones = Vec::with_capacity(deform.len());
        for &i in &deform {
            let b = rig.bone(i);
            let want = anatomical_parent(&b.name, &present)
                .filter(|p| lookup.contains_key(p))
                .or_else(|| nearest_deform_ancestor(rig, i, &present));
            let parent = want.and_then(|p| lookup.get(&p).copied());
            bones.push(DeformBone {
                name: b.name.clone(),
                parent,
                head: b.head,
                tail: b.tail,
                roll: b.roll,
            });
        }
        Self { bones, lookup }
    }

    pub fn bones(&self) -> &[DeformBone] {
        &self.bones
    }

    pub fn len(&self) -> usize {
        self.bones.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bones.is_empty()
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.lookup.get(name).copied()
    }

    pub fn parent_name(&self, name: &str) -> Option<&str> {
        let i = self.index_of(name)?;
        let p = self.bones[i].parent?;
        Some(self.bones[p].name.as_str())
    }
}

/// 解剖链父级规则；返回 `None` 表示根或需要回退。
fn anatomical_parent(name: &str, present: &HashSet<&str>) -> Option<String> {
    if name == "root.x" {
        return None;
    }
    if let Some(parent) = spine_parent(name) {
        return Some(parent);
    }
    if let Some(parent) = neck_parent(name, present) {
        return Some(parent);
    }
    if name.starts_with("c_breast_01.") {
        return top_spine(present);
    }
    if let Some(side) = name.strip_prefix("c_breast_02.") {
        return Some(format!("c_breast_01.{side}"));
    }
    let (base, side) = split_side(name)?;
    limb_parent(base, side, present)
}

fn spine_parent(name: &str) -> Option<String> {
    let rest = name.strip_prefix("spine_")?.strip_suffix(".x")?;
    let k: usize = rest.parse().ok()?;
    if k <= 1 {
        Some("root.x".to_string())
    } else {
        Some(format!("spine_{:02}.x", k - 1))
    }
}

fn neck_parent(name: &str, present: &HashSet<&str>) -> Option<String> {
    if name == "head.x" {
        return Some("neck.x".to_string());
    }
    if name == "neck.x" {
        let max = largest_indexed(present, "subneck_twist", ".x");
        return if max > 0 {
            Some(format!("subneck_twist_{max}.x"))
        } else {
            top_spine(present)
        };
    }
    let rest = name.strip_prefix("subneck_twist_")?.strip_suffix(".x")?;
    let k: usize = rest.parse().ok()?;
    if k <= 1 {
        top_spine(present)
    } else {
        Some(format!("subneck_twist_{}.x", k - 1))
    }
}

/// 解剖链顶端脊柱变形骨（`spine_{spine_count-1:02}.x`，至少有 spine_01.x）。
fn top_spine(present: &HashSet<&str>) -> Option<String> {
    let mut top: Option<(usize, String)> = None;
    for name in present.iter() {
        let Some(rest) = name.strip_prefix("spine_") else {
            continue;
        };
        let Some(rest) = rest.strip_suffix(".x") else {
            continue;
        };
        let Ok(k) = rest.parse::<usize>() else {
            continue;
        };
        let replace = match &top {
            Some((best, _)) => k > *best,
            None => true,
        };
        if replace {
            top = Some((k, (*name).to_string()));
        }
    }
    top.map(|(_, name)| name)
}

/// 最大的带编号后缀骨骼序号（`{base}_{k}{suffix}`，k≥1；不存在为 0）。
fn largest_indexed(present: &HashSet<&str>, base: &str, suffix: &str) -> usize {
    let mut max = 0;
    for k in 1..=64usize {
        let candidate = format!("{base}_{k}{suffix}");
        if present.contains(candidate.as_str()) {
            max = k;
        }
    }
    max
}

fn split_side(name: &str) -> Option<(&str, &str)> {
    if let Some(base) = name.strip_suffix(".l") {
        Some((base, ".l"))
    } else {
        name.strip_suffix(".r").map(|base| (base, ".r"))
    }
}

fn limb_parent(base: &str, side: &str, present: &HashSet<&str>) -> Option<String> {
    match base {
        "shoulder" => top_spine(present),
        "c_arm_twist_offset" => Some(format!("shoulder{side}")),
        "arm_stretch" => {
            let max = largest_indexed(present, "arm_twist", side);
            Some(if max >= 2 {
                format!("arm_twist_{max}{side}")
            } else {
                format!("c_arm_twist_offset{side}")
            })
        }
        "forearm_stretch" => Some(format!("arm_stretch{side}")),
        "forearm_twist" => {
            let max = largest_indexed(present, "forearm_twist", side);
            Some(if max >= 2 {
                format!("forearm_twist_2{side}")
            } else {
                format!("forearm_stretch{side}")
            })
        }
        "hand" => Some(format!("forearm_twist{side}")),
        "thigh_twist" => Some("root.x".to_string()),
        "thigh_stretch" => {
            let max = largest_indexed(present, "thigh_twist", side);
            Some(if max >= 2 {
                format!("thigh_twist_{max}{side}")
            } else {
                format!("thigh_twist{side}")
            })
        }
        "leg_stretch" => Some(format!("thigh_stretch{side}")),
        "leg_twist" => {
            let max = largest_indexed(present, "leg_twist", side);
            Some(if max >= 2 {
                format!("leg_twist_2{side}")
            } else {
                format!("leg_stretch{side}")
            })
        }
        "foot" => Some(format!("leg_twist{side}")),
        "toes_01" => Some(format!("foot{side}")),
        other => numbered_twist_parent(other, side, present).or_else(|| finger_parent(other, side)),
    }
}

/// 带编号扭转骨的串联：`arm_twist_k`/`thigh_twist_k` 从近端向远端递增，
/// `forearm_twist_k`/`leg_twist_k` 从近端向远端递减（末段接 stretch）。
fn numbered_twist_parent(base: &str, side: &str, present: &HashSet<&str>) -> Option<String> {
    for (prefix, ascending) in [
        ("arm_twist_", true),
        ("thigh_twist_", true),
        ("forearm_twist_", false),
        ("leg_twist_", false),
    ] {
        let Some(rest) = base.strip_prefix(prefix) else {
            continue;
        };
        let Ok(k) = rest.parse::<usize>() else {
            continue;
        };
        if k < 2 {
            return None;
        }
        let parent = if ascending {
            if k == 2 {
                match prefix {
                    "arm_twist_" => format!("c_arm_twist_offset{side}"),
                    _ => format!("thigh_twist{side}"),
                }
            } else {
                format!("{prefix}{}{side}", k - 1)
            }
        } else {
            let max = largest_indexed(present, prefix.trim_end_matches('_'), side);
            if k == max {
                match prefix {
                    "forearm_twist_" => format!("forearm_stretch{side}"),
                    _ => format!("leg_stretch{side}"),
                }
            } else {
                format!("{prefix}{}{side}", k + 1)
            }
        };
        return Some(parent);
    }
    None
}

fn finger_parent(base: &str, side: &str) -> Option<String> {
    let prefixed = base.starts_with("c_");
    let stripped = base.strip_prefix("c_").unwrap_or(base);
    let (finger, rest) = ["thumb", "index", "middle", "ring", "pinky"]
        .iter()
        .find_map(|f| stripped.strip_prefix(f).map(|rest| (*f, rest)))?;
    if prefixed {
        match rest {
            "1_base" if finger != "thumb" => Some(format!("hand{side}")),
            "2" => Some(format!("{finger}1{side}")),
            "3" => Some(format!("c_{finger}2{side}")),
            _ => None,
        }
    } else {
        match rest {
            "1" => Some(if finger == "thumb" {
                format!("hand{side}")
            } else {
                format!("c_{finger}1_base{side}")
            }),
            _ => None,
        }
    }
}

/// 未命中规则时的回退：原父链上最近的变形骨祖先（不含自身）。
fn nearest_deform_ancestor(
    rig: &EditRig,
    i: usize,
    present: &HashSet<&str>,
) -> Option<String> {
    let mut parent = rig.bone(i).parent;
    let mut guard = 0;
    while let Some(p) = parent {
        guard += 1;
        if guard > rig.len() {
            break;
        }
        if rig.bone(p).deform && present.contains(rig.bone(p).name.as_str()) {
            return Some(rig.bone(p).name.clone());
        }
        parent = rig.bone(p).parent;
    }
    None
}
