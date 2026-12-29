//! Single source of truth for constants shared across modules.
//!
//! Keeping these here prevents the layout constants from drifting between the
//! panel builder and the click-to-image mapping, and keeps the joint count in
//! one place that the shader assertion test can check.

/// Viewport render target size (square). 1280² gives the model enough pixels
/// to avoid visible blockiness. The CPU round-trip that used to stall the UI
/// is fixed independently: frames use a bounded channel with backpressure and
/// the BGRA swap runs on the render thread, so the larger target is safe.
/// All overlay/picking helpers read these constants, so they stay in sync.
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 1280;

/// SHA Skeleton 1.2 joint count (60 bones: 55 deform + 5 control).
///
/// 1.2 相对 1.1 只做加法：每只手补 15 根指骨（5 指 × 3 节），骨名与层级冻结在
/// `BoneName` 里。运行时关节调色板容量见 [`RUNTIME_JOINT_CAPACITY`]，各 shader 的
/// `array<mat4x4<f32>, ...>` 单测会在漂移时报错。
pub const JOINT_COUNT: usize = 60;

/// 运行时视口骨架的关节容量：ARP 变形骨（68）+ 非身体部件旧骨闭包（如 9）上限 128。
///
/// 旧 60 骨 [`BoneName`] 名单只作为 FaceIt / legacy 闭包与导出的冻结契约保留，
/// 运行时视口骨架、姿态、控制器与权重刷都以 ARP 变形骨为准；`character.wgsl` 与
/// `bone_octa.wgsl` 的关节数组必须与常量一致。
pub const RUNTIME_JOINT_CAPACITY: usize = 128;

// Window layout, in logical pixels. `render` and the image-rect mapping must
// use the same values or clicks land on the wrong pixel.
pub const LEFT_PANEL_WIDTH: f32 = 220.0;
pub const RIGHT_PANEL_WIDTH: f32 = 280.0;
// Resizable side-panel limits, in logical pixels. The viewport keeps at least
// VIEWPORT_MIN_WIDTH, so dragging either divider only trades space between
// that side panel and the viewport (the opposite panel stays fixed).
pub const LEFT_PANEL_MIN_WIDTH: f32 = 160.0;
pub const LEFT_PANEL_MAX_WIDTH: f32 = 480.0;
pub const RIGHT_PANEL_MIN_WIDTH: f32 = 200.0;
pub const RIGHT_PANEL_MAX_WIDTH: f32 = 560.0;
pub const VIEWPORT_MIN_WIDTH: f32 = 320.0;
pub const TOP_BAR_HEIGHT: f32 = 36.0;
pub const VIEWPORT_TOOLBAR_HEIGHT: f32 = 32.0;
pub const STATUS_BAR_HEIGHT: f32 = 26.0;

/// Bone picking radius in logical screen pixels. Callers divide by the
/// image-rect scale so the hit area stays constant when WIDTH/HEIGHT change.
pub const BONE_PICK_RADIUS_PX: f32 = 14.0;

/// Dot-product threshold for switching world-up when the camera looks almost
/// straight down +/-Y (keeps pitch at 90 degrees free of gimbal lock).
pub const WORLD_UP_SWITCH_DOT: f32 = 0.98;

/// sin(10 degrees): projected reference axes shorter than this are treated as
/// parallel and fall back to the secondary reference (SHA skeleton rule 6).
pub const PARALLEL_SNAP: f32 = 0.1736;

/// Frozen SHA Skeleton 1.0 bone-name contract.
///
/// This enum is the single source of truth for bone names, hierarchy, and the
/// deform/control split. Downstream code (skinning, pose probes, overlay,
/// exporters) must call `BoneName::X.as_str()` instead of writing raw string
/// literals. Renaming a variant is a breaking change to the SHA skeleton
/// version and must not be done without a new frozen standard revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoneName {
    Root,
    Pelvis,
    Spine01,
    Spine02,
    Chest,
    Neck,
    Head,
    Jaw,
    EyeL,
    EyeR,
    /// 上睑（1.1 新增，parent = head）。
    LidUpperL,
    LidUpperR,
    /// 眉（1.1 新增，parent = head）。
    BrowL,
    BrowR,
    ClavicleL,
    ClavicleR,
    UpperArmL,
    UpperArmR,
    ForearmL,
    ForearmR,
    HandL,
    HandR,
    ThighL,
    ThighR,
    ShinL,
    ShinR,
    FootL,
    FootR,
    ToeL,
    ToeR,
    /// SHA 1.2 指骨：每只手 5 指 × 3 节（`01` 近节、`02` 中节、`03` 远节）。
    /// 拇指的 `01` 是掌骨段，其余手指的 `01` 是近节指骨。
    Thumb01L,
    Thumb02L,
    Thumb03L,
    Index01L,
    Index02L,
    Index03L,
    Middle01L,
    Middle02L,
    Middle03L,
    Ring01L,
    Ring02L,
    Ring03L,
    Pinky01L,
    Pinky02L,
    Pinky03L,
    Thumb01R,
    Thumb02R,
    Thumb03R,
    Index01R,
    Index02R,
    Index03R,
    Middle01R,
    Middle02R,
    Middle03R,
    Ring01R,
    Ring02R,
    Ring03R,
    Pinky01R,
    Pinky02R,
    Pinky03R,
}

impl BoneName {
    /// The 60 frozen bones in the canonical parent-first order.
    pub const ALL: [Self; 60] = [
        Self::Root,
        Self::Pelvis,
        Self::Spine01,
        Self::Spine02,
        Self::Chest,
        Self::Neck,
        Self::Head,
        Self::Jaw,
        Self::EyeL,
        Self::EyeR,
        Self::LidUpperL,
        Self::LidUpperR,
        Self::BrowL,
        Self::BrowR,
        Self::ClavicleL,
        Self::ClavicleR,
        Self::UpperArmL,
        Self::UpperArmR,
        Self::ForearmL,
        Self::ForearmR,
        Self::HandL,
        Self::HandR,
        Self::Thumb01L,
        Self::Thumb02L,
        Self::Thumb03L,
        Self::Index01L,
        Self::Index02L,
        Self::Index03L,
        Self::Middle01L,
        Self::Middle02L,
        Self::Middle03L,
        Self::Ring01L,
        Self::Ring02L,
        Self::Ring03L,
        Self::Pinky01L,
        Self::Pinky02L,
        Self::Pinky03L,
        Self::Thumb01R,
        Self::Thumb02R,
        Self::Thumb03R,
        Self::Index01R,
        Self::Index02R,
        Self::Index03R,
        Self::Middle01R,
        Self::Middle02R,
        Self::Middle03R,
        Self::Ring01R,
        Self::Ring02R,
        Self::Ring03R,
        Self::Pinky01R,
        Self::Pinky02R,
        Self::Pinky03R,
        Self::ThighL,
        Self::ThighR,
        Self::ShinL,
        Self::ShinR,
        Self::FootL,
        Self::FootR,
        Self::ToeL,
        Self::ToeR,
    ];

    /// Non-deforming control bones: the root, the two eye handles, and the
    /// two upper-lid handles. Brows moved to `DEFORM` in P2-6 so the forehead
    /// skin around them can follow a smooth weight band.
    pub const CONTROL: [Self; 5] = [
        Self::Root,
        Self::EyeL,
        Self::EyeR,
        Self::LidUpperL,
        Self::LidUpperR,
    ];

    /// The 55 bones that may appear in a weight palette.
    ///
    /// 1.1 新增的 `lid_upper_l/r` 仍是**控制骨**：它们驱动独立的睫毛网格，
    /// 上睑皮肤靠顶点权重带直接写，不进调色板——否则通用求解器会按"最近骨段"
    /// 把眼周皮肤抢走。
    ///
    /// P2-6 把 `brow_l/r` 升为 deform：眉毛仍刚性挂接，但眉周头壳需要同一根
    /// 骨权的平滑衰减带，否则皱眉时眉毛像贴纸滑动。求解器撒出的眉骨权重会被
    /// `apply_brow_weight_rules` 清掉，只保留规则带。
    ///
    /// 1.2 的 30 根指骨**进**调色板：手指网格就在身体网格里，指节屈伸只能靠
    /// 逐顶点权重（近节指骨权重带 = `hand` 到 `*_01` 的过渡），刚性挂接做不到。
    pub const DEFORM: [Self; 55] = [
        Self::Pelvis,
        Self::Spine01,
        Self::Spine02,
        Self::Chest,
        Self::Neck,
        Self::Head,
        Self::Jaw,
        Self::BrowL,
        Self::BrowR,
        Self::ClavicleL,
        Self::ClavicleR,
        Self::UpperArmL,
        Self::UpperArmR,
        Self::ForearmL,
        Self::ForearmR,
        Self::HandL,
        Self::HandR,
        Self::Thumb01L,
        Self::Thumb02L,
        Self::Thumb03L,
        Self::Index01L,
        Self::Index02L,
        Self::Index03L,
        Self::Middle01L,
        Self::Middle02L,
        Self::Middle03L,
        Self::Ring01L,
        Self::Ring02L,
        Self::Ring03L,
        Self::Pinky01L,
        Self::Pinky02L,
        Self::Pinky03L,
        Self::Thumb01R,
        Self::Thumb02R,
        Self::Thumb03R,
        Self::Index01R,
        Self::Index02R,
        Self::Index03R,
        Self::Middle01R,
        Self::Middle02R,
        Self::Middle03R,
        Self::Ring01R,
        Self::Ring02R,
        Self::Ring03R,
        Self::Pinky01R,
        Self::Pinky02R,
        Self::Pinky03R,
        Self::ThighL,
        Self::ThighR,
        Self::ShinL,
        Self::ShinR,
        Self::FootL,
        Self::FootR,
        Self::ToeL,
        Self::ToeR,
    ];

    /// Mirror bases in the frozen set (each has `_l` and `_r` variants).
    pub const MIRROR_BASE_NAMES: [&'static str; 26] = [
        "clavicle", "upper_arm", "forearm", "hand", "thigh", "shin", "foot", "toe", "eye",
        "lid_upper", "brow",
        "thumb_01", "thumb_02", "thumb_03",
        "index_01", "index_02", "index_03",
        "middle_01", "middle_02", "middle_03",
        "ring_01", "ring_02", "ring_03",
        "pinky_01", "pinky_02", "pinky_03",
    ];

    /// Stable ASCII `snake_case` name used by GLB, reports, and downstream runtimes.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::Pelvis => "pelvis",
            Self::Spine01 => "spine_01",
            Self::Spine02 => "spine_02",
            Self::Chest => "chest",
            Self::Neck => "neck",
            Self::Head => "head",
            Self::Jaw => "jaw",
            Self::EyeL => "eye_l",
            Self::EyeR => "eye_r",
            Self::LidUpperL => "lid_upper_l",
            Self::LidUpperR => "lid_upper_r",
            Self::BrowL => "brow_l",
            Self::BrowR => "brow_r",
            Self::ClavicleL => "clavicle_l",
            Self::ClavicleR => "clavicle_r",
            Self::UpperArmL => "upper_arm_l",
            Self::UpperArmR => "upper_arm_r",
            Self::ForearmL => "forearm_l",
            Self::ForearmR => "forearm_r",
            Self::HandL => "hand_l",
            Self::HandR => "hand_r",
            Self::ThighL => "thigh_l",
            Self::ThighR => "thigh_r",
            Self::ShinL => "shin_l",
            Self::ShinR => "shin_r",
            Self::FootL => "foot_l",
            Self::FootR => "foot_r",
            Self::ToeL => "toe_l",
            Self::ToeR => "toe_r",
            Self::Thumb01L => "thumb_01_l",
            Self::Thumb02L => "thumb_02_l",
            Self::Thumb03L => "thumb_03_l",
            Self::Index01L => "index_01_l",
            Self::Index02L => "index_02_l",
            Self::Index03L => "index_03_l",
            Self::Middle01L => "middle_01_l",
            Self::Middle02L => "middle_02_l",
            Self::Middle03L => "middle_03_l",
            Self::Ring01L => "ring_01_l",
            Self::Ring02L => "ring_02_l",
            Self::Ring03L => "ring_03_l",
            Self::Pinky01L => "pinky_01_l",
            Self::Pinky02L => "pinky_02_l",
            Self::Pinky03L => "pinky_03_l",
            Self::Thumb01R => "thumb_01_r",
            Self::Thumb02R => "thumb_02_r",
            Self::Thumb03R => "thumb_03_r",
            Self::Index01R => "index_01_r",
            Self::Index02R => "index_02_r",
            Self::Index03R => "index_03_r",
            Self::Middle01R => "middle_01_r",
            Self::Middle02R => "middle_02_r",
            Self::Middle03R => "middle_03_r",
            Self::Ring01R => "ring_01_r",
            Self::Ring02R => "ring_02_r",
            Self::Ring03R => "ring_03_r",
            Self::Pinky01R => "pinky_01_r",
            Self::Pinky02R => "pinky_02_r",
            Self::Pinky03R => "pinky_03_r",
        }
    }

    /// Frozen parent from SHA Skeleton 1.0; `root` is the only bone without one.
    pub const fn parent(self) -> Option<Self> {
        match self {
            Self::Root => None,
            Self::Pelvis => Some(Self::Root),
            Self::Spine01 => Some(Self::Pelvis),
            Self::Spine02 => Some(Self::Spine01),
            Self::Chest => Some(Self::Spine02),
            Self::Neck => Some(Self::Chest),
            Self::Head => Some(Self::Neck),
            Self::Jaw => Some(Self::Head),
            Self::EyeL | Self::EyeR => Some(Self::Head),
            Self::LidUpperL | Self::LidUpperR => Some(Self::Head),
            Self::BrowL | Self::BrowR => Some(Self::Head),
            Self::ClavicleL | Self::ClavicleR => Some(Self::Chest),
            Self::UpperArmL => Some(Self::ClavicleL),
            Self::UpperArmR => Some(Self::ClavicleR),
            Self::ForearmL => Some(Self::UpperArmL),
            Self::ForearmR => Some(Self::UpperArmR),
            Self::HandL => Some(Self::ForearmL),
            Self::HandR => Some(Self::ForearmR),
            Self::ThighL => Some(Self::Pelvis),
            Self::ThighR => Some(Self::Pelvis),
            Self::ShinL => Some(Self::ThighL),
            Self::ShinR => Some(Self::ThighR),
            Self::FootL => Some(Self::ShinL),
            Self::FootR => Some(Self::ShinR),
            Self::ToeL => Some(Self::FootL),
            Self::ToeR => Some(Self::FootR),
            // 指骨三条链：`hand` → 近节 → 中节 → 远节（拇指同构，但 01 是掌骨）。
            Self::Thumb01L => Some(Self::HandL),
            Self::Thumb02L => Some(Self::Thumb01L),
            Self::Thumb03L => Some(Self::Thumb02L),
            Self::Index01L => Some(Self::HandL),
            Self::Index02L => Some(Self::Index01L),
            Self::Index03L => Some(Self::Index02L),
            Self::Middle01L => Some(Self::HandL),
            Self::Middle02L => Some(Self::Middle01L),
            Self::Middle03L => Some(Self::Middle02L),
            Self::Ring01L => Some(Self::HandL),
            Self::Ring02L => Some(Self::Ring01L),
            Self::Ring03L => Some(Self::Ring02L),
            Self::Pinky01L => Some(Self::HandL),
            Self::Pinky02L => Some(Self::Pinky01L),
            Self::Pinky03L => Some(Self::Pinky02L),
            Self::Thumb01R => Some(Self::HandR),
            Self::Thumb02R => Some(Self::Thumb01R),
            Self::Thumb03R => Some(Self::Thumb02R),
            Self::Index01R => Some(Self::HandR),
            Self::Index02R => Some(Self::Index01R),
            Self::Index03R => Some(Self::Index02R),
            Self::Middle01R => Some(Self::HandR),
            Self::Middle02R => Some(Self::Middle01R),
            Self::Middle03R => Some(Self::Middle02R),
            Self::Ring01R => Some(Self::HandR),
            Self::Ring02R => Some(Self::Ring01R),
            Self::Ring03R => Some(Self::Ring02R),
            Self::Pinky01R => Some(Self::HandR),
            Self::Pinky02R => Some(Self::Pinky01R),
            Self::Pinky03R => Some(Self::Pinky02R),
        }
    }

    /// 指骨判定：`thumb_*` / `index_*` / `middle_*` / `ring_*` / `pinky_*`。
    pub const fn is_finger(self) -> bool {
        matches!(
            self,
            Self::Thumb01L | Self::Thumb02L | Self::Thumb03L
                | Self::Index01L | Self::Index02L | Self::Index03L
                | Self::Middle01L | Self::Middle02L | Self::Middle03L
                | Self::Ring01L | Self::Ring02L | Self::Ring03L
                | Self::Pinky01L | Self::Pinky02L | Self::Pinky03L
                | Self::Thumb01R | Self::Thumb02R | Self::Thumb03R
                | Self::Index01R | Self::Index02R | Self::Index03R
                | Self::Middle01R | Self::Middle02R | Self::Middle03R
                | Self::Ring01R | Self::Ring02R | Self::Ring03R
                | Self::Pinky01R | Self::Pinky02R | Self::Pinky03R
        )
    }

    /// Only `root`, `eye_l/r` and the two upper lids are non-deforming.
    /// Brows became deform bones in P2-6 for the forehead weight band.
    pub const fn deform(self) -> bool {
        !matches!(
            self,
            Self::Root
                | Self::EyeL
                | Self::EyeR
                | Self::LidUpperL
                | Self::LidUpperR
        )
    }

    pub const fn is_control(self) -> bool {
        !self.deform()
    }

    /// Parse a name coming from GLB/JSON/report data into the frozen set.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|bone| bone.as_str() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::{BoneName, JOINT_COUNT};

    #[test]
    fn joint_count_matches_shader_array() {
        let expected = format!("array<mat4x4<f32>, {}>", super::RUNTIME_JOINT_CAPACITY);
        for (label, shader) in [
            ("model-core/src/character.wgsl", include_str!("character.wgsl")),
            (
                "viewport-render/src/character.wgsl",
                include_str!("../../viewport-render/src/character.wgsl"),
            ),
            (
                "viewport-render/src/bone_octa.wgsl",
                include_str!("../../viewport-render/src/bone_octa.wgsl"),
            ),
        ] {
            assert!(
                shader.contains(&expected),
                "{label} must declare `{expected}` so the joint palette matches RUNTIME_JOINT_CAPACITY"
            );
        }
    }

    #[test]
    fn bone_names_are_a_frozen_unique_set() {
        assert_eq!(BoneName::ALL.len(), JOINT_COUNT);
        assert_eq!(BoneName::DEFORM.len(), 55);
        assert_eq!(BoneName::CONTROL.len(), 5);

        let mut names: Vec<&str> = BoneName::ALL.iter().map(|bone| bone.as_str()).collect();
        names.sort_unstable();
        let mut unique = names.clone();
        unique.dedup();
        assert_eq!(names.len(), unique.len(), "bone names must be unique");

        for bone in BoneName::ALL {
            assert_eq!(BoneName::parse(bone.as_str()), Some(bone));
            assert_eq!(bone.deform(), !BoneName::CONTROL.contains(&bone));
            assert!(bone
                .as_str()
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit()));
            if bone == BoneName::Root {
                assert!(bone.parent().is_none());
            } else {
                assert!(bone.parent().is_some());
            }
        }
    }

    #[test]
    fn every_bone_chain_reaches_root() {
        for bone in BoneName::ALL {
            let mut current = bone;
            let mut steps = 0;
            while current != BoneName::Root {
                current = current.parent().expect("non-root bone must have a parent");
                steps += 1;
                assert!(steps <= BoneName::ALL.len(), "{bone:?} has a cyclic parent chain");
            }
        }
    }
}
