//! ARP set_fingers（auto_rig.py 27733-28417）首期骨集段 1:1 移植。
//!
//! 模板 human.blend 已包含五指骨链，因此开启手指时原版 create_finger 不会导入
//! limb_presets/modules.blend；关闭手指时 disable_finger 删除参考/控制/内部骨
//! （含变形指骨与 c_pinky1_auto）。自定义形状、约束、驱动、独立小指与手指 IK
//! 属延后的控制器层。

use super::edit_rig::EditRig;
use super::smart_skeleton::SkeletonError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FingersEnable {
    pub thumb: bool,
    pub index: bool,
    pub middle: bool,
    pub ring: bool,
    pub pinky: bool,
}

impl FingersEnable {
    pub const ALL: Self = Self { thumb: true, index: true, middle: true, ring: true, pinky: true };
    pub const NONE: Self = Self { thumb: false, index: false, middle: false, ring: false, pinky: false };

    /// Smart scn.arp_fingers_to_detect 1..=5 → set_fingers 参数。
    pub fn from_to_detect(n: u8) -> Option<Self> {
        match n {
            1 => Some(Self { thumb: false, index: true, middle: false, ring: false, pinky: false }),
            2 => Some(Self { thumb: true, index: true, middle: false, ring: false, pinky: false }),
            3 => Some(Self { thumb: true, index: false, middle: false, ring: true, pinky: true }),
            4 => Some(Self { thumb: true, index: false, middle: true, ring: true, pinky: true }),
            5 => Some(Self::ALL),
            _ => None,
        }
    }

    fn of(&self, finger: Finger) -> bool {
        match finger.name {
            "thumb" => self.thumb,
            "index" => self.index,
            "middle" => self.middle,
            "ring" => self.ring,
            _ => self.pinky,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    name: &'static str,
    has_base: bool,
}

const FINGERS: [Finger; 5] = [
    Finger { name: "thumb", has_base: false },
    Finger { name: "index", has_base: true },
    Finger { name: "middle", has_base: true },
    Finger { name: "ring", has_base: true },
    Finger { name: "pinky", has_base: true },
];

/// 对应原版 set_fingers(enable_thumb..enable_pinky, independent_pinky=False, fingers_ik=False)。
pub fn set_fingers(
    rig: &mut EditRig,
    side: &str,
    enable: FingersEnable,
) -> Result<(), SkeletonError> {
    for finger in FINGERS {
        if enable.of(finger) {
            let first_ref = format!("{}{}", finger_base_ref(finger), side);
            if rig.index_of(&first_ref).is_none() {
                return Err(SkeletonError::Unsupported("set_fingers: recreate from limb preset"));
            }
            if finger.name == "pinky" && rig.index_of(&format!("c_pinky1_auto{side}")).is_some() {
                rig.remove_bone(&format!("c_pinky1_auto{side}"));
            }
        } else {
            delete_finger(rig, finger, side);
        }
    }
    Ok(())
}

fn finger_base_ref(f: Finger) -> String {
    if f.has_base {
        format!("{}1_base_ref", f.name)
    } else {
        format!("{}1_ref", f.name)
    }
}

/// disable_finger：按参考骨 + 控制骨(含后附 IK 控制名) + 内部骨顺序删除。
fn delete_finger(rig: &mut EditRig, f: Finger, side: &str) {
    let mut names: Vec<String> = Vec::new();
    if f.has_base {
        for suffix in ["1_base_ref", "1_ref", "2_ref", "3_ref"] {
            names.push(format!("{}{suffix}", f.name));
        }
    } else {
        for suffix in ["1_ref", "2_ref", "3_ref"] {
            names.push(format!("{}{suffix}", f.name));
        }
    }
    for suffix in ["1_base", "1", "2", "3"] {
        names.push(format!("c_{}{suffix}", f.name));
    }
    for idx in 1..=3 {
        names.push(format!("c_{}{idx}_ik", f.name));
    }
    names.push(format!("c_{}_ik", f.name));
    names.push(format!("c_{}_ik2", f.name));
    names.push(format!("c_{}_pole", f.name));
    for suffix in ["1", "_bend_all", "1_rot", "2_rot", "3_rot"] {
        names.push(format!("{}{suffix}", f.name));
    }
    if f.name == "pinky" {
        names.push("c_pinky1_auto".to_string());
    }
    for base in names {
        let name = format!("{base}{side}");
        if rig.index_of(&name).is_some() {
            rig.remove_bone(&name);
        }
    }
}
