//! P2-5 S2：MediaPipe Face Landmarker 478 点 → FaceIt 72 个语义地标。
//!
//! FaceIt 的 `facial_landmarks_asymmetric` 网格有 72 个顶点，`rig_data.py`
//! 用「顶点索引 → 哪些骨的 head/tail 落在这里」把骨网摆到脸上。本模块给这 72 个
//! 点各配一个 MediaPipe 来源，跑完 `--faceit-landmarks` 就得到一份可直接和
//! FaceIt 地标对照的点云（SHA 空间），后期人工标注只需要拖偏的点。
//!
//! **来源分三档**（写在每条记录上，报表里按档统计）：
//! * A `direct`：MediaPipe 有同语义的点，直接取（嘴角、鼻尖、下巴、眼角…）。
//! * B `ring`：点落在一条 MediaPipe 已有的轮廓弧上（上下睑弧、眉弓、下颌线），
//!   按弧长比例取，不额外编造位置。
//! * C `derived`：MediaPipe 没有对应表面点（额头、太阳穴、脸颊中部），用相邻
//!   点外推/混合估一个起点，**人工标注时优先复核这一档**。
//!
//! **左右约定沿用 `face_annotate` 的实测结论**：MediaPipe 的 263/362/466 这组
//! 落在被摄者的**左**眼（SHA +X）。本模块按这个口径建表，并在运行时用两组
//! 眼环的质心 x 做一次自检；若检出结果相反，整体对调并在报表里写明，不静默。
//!
//! **不在这 72 个点里的东西**：眼球中心（用虹膜中心 474/469 给参考值，真正
//! 枢轴仍以眼球包围盒为准，见 C3）、上下牙定位器、舌头——FaceIt 自己也是用
//! 单独的 locator 物体或纯几何推导放的。

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// FaceIt 非对称地标网格的顶点数。
pub const LANDMARK_COUNT: usize = 72;

/// MediaPipe Face Landmarker 输出点数（含虹膜）。
pub const MP_POINT_COUNT: usize = 478;

/// sidecar 布局版本。
pub const SIDECAR_VERSION: u32 = 1;

// ---- MediaPipe 轮廓弧（按实测左右：`_L` = 被摄者左 = SHA +X） ---------------

/// 左上睑，内眦 → 外眦。
const UPPER_LID_L: [u16; 8] = [362, 398, 384, 385, 386, 387, 388, 466];
/// 左下睑，内眦 → 外眦。
const LOWER_LID_L: [u16; 9] = [362, 382, 381, 380, 374, 373, 390, 249, 263];
/// 右上睑，内眦 → 外眦。
const UPPER_LID_R: [u16; 8] = [133, 173, 157, 158, 159, 160, 161, 246];
/// 右下睑，内眦 → 外眦。
const LOWER_LID_R: [u16; 9] = [133, 155, 154, 153, 145, 144, 163, 7, 33];
/// 左眉上缘（眉弓最高一排），内侧 → 外侧。
const BROW_L: [u16; 5] = [336, 296, 334, 293, 300];
/// 右眉上缘，内侧 → 外侧。
const BROW_R: [u16; 5] = [107, 66, 105, 63, 70];
/// 左眉下缘（靠眼一侧），内侧 → 外侧。
const BROW_LOWER_L: [u16; 5] = [285, 295, 282, 283, 276];
/// 右眉下缘，内侧 → 外侧。
const BROW_LOWER_R: [u16; 5] = [55, 65, 52, 53, 46];
/// 左下颌线，下巴底 → 耳前。
const JAW_L: [u16; 11] = [152, 377, 400, 378, 379, 365, 397, 288, 361, 323, 454];
/// 右下颌线，下巴底 → 耳前。
const JAW_R: [u16; 11] = [152, 148, 176, 149, 150, 136, 172, 58, 132, 93, 234];

// ---- 表结构 -------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Mid,
    /// 被摄者左（SHA +X），对应 FaceIt 的 `.L` 骨。
    Left,
    /// 被摄者右（SHA -X），对应 FaceIt 的 `.R` 骨。
    Right,
}

/// 来源档位：A 直接取点 / B 轮廓弧取点 / C 外推估值。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Direct,
    Ring,
    Derived,
}

impl Tier {
    pub fn label(self) -> &'static str {
        match self {
            Tier::Direct => "A direct",
            Tier::Ring => "B ring",
            Tier::Derived => "C derived",
        }
    }
}

/// 一条轮廓弧。
#[derive(Clone, Copy, Debug)]
pub enum Ring {
    UpperLid,
    LowerLid,
    Brow,
    BrowLower,
    Jaw,
}

/// 取点操作数。
#[derive(Clone, Copy, Debug)]
pub enum Operand {
    /// 单个 MediaPipe 点（中线点或左右无歧义的点）。
    Mp(u16),
    /// 一对镜像点 `(a, b)`；运行时按 SHA x 正负决定谁在左，不依赖索引名。
    Pair(u16, u16),
    /// 另一个 FaceIt 地标（同侧，必须索引更小，保证已求值）。
    FaceIt(u8),
}

#[derive(Clone, Copy, Debug)]
pub enum Source {
    Direct(Operand),
    /// 轮廓弧上按比例 `t∈[0,1]` 取点（0 = 内侧/下巴，1 = 外侧/耳前）。
    OnRing { ring: Ring, t: f32 },
    /// `a + t·(b − a)`；`widen` 在保持 z/y 不变的前提下把 x 相对脸中线放大。
    Blend { a: Operand, b: Operand, t: f32, widen: f32 },
    /// 保留 `a` 的横向位置，只沿 `a→b` 方向移动 `t` 倍（`t>1` 为外推）。
    Lift { a: Operand, b: Operand, t: f32 },
}

pub struct LandmarkSpec {
    pub index: u8,
    pub name: &'static str,
    pub side: Side,
    pub tier: Tier,
    pub source: Source,
    /// `rig_data.py` 里挂在这点上的骨（head/tail），只做报表对照。
    pub bones: &'static str,
}

use Operand::{FaceIt as Fi, Mp, Pair};
use Ring::{Brow, LowerLid, UpperLid};
use Side::{Left, Mid, Right};
use Source::{Blend, Direct, Lift, OnRing};
use Tier::{Derived, Direct as TA, Ring as TB};

macro_rules! spec {
    ($idx:expr, $name:expr, $side:expr, $tier:expr, $src:expr, $bones:expr) => {
        LandmarkSpec { index: $idx, name: $name, side: $side, tier: $tier, source: $src, bones: $bones }
    };
}

/// 72 个 FaceIt 地标 → MediaPipe 来源。**索引号与 side 都和 FaceIt 的
/// `facial_landmarks_asymmetric` 顶点严格一致**（S3 摆骨按索引号直查
/// `assets/faceit/faceit_bone_placement.json`，不一致会把骨摆到另一侧）。
pub const TABLE: [LandmarkSpec; LANDMARK_COUNT] = [
    // ---- 中线（10 个，FaceIt `LANDMAKRS_MID_VERTICES_DICT`） ----
    // 下巴三点（0/1/2）不能都用 MediaPipe 的正面点：mp:152（下巴底）和 mp:175
    // 在正投影图上只差 1–2 px，反投影又都吸附到同一个壳缘像素，
    // 导致 0 与 2 完全重合；地标 1 是 lift(fi:2, fi:0)，两个操作数一并塌缩，
    // 于是 DEF-jaw（0↔1）和 DEF-chin（0↔2）都变成零长骨。
    // FaceIt 参考遮罩里这三点沿纵深展开（jaw_pivot 在 chin_bottom 之下 0.079、
    // chin_center 在其上 0.095），这是正面 MediaPipe 点给不出的信息。
    // 修法：chin_center 改用两个可靠点的连线外推——按参考遮罩比例
    //   t = (z[2] - z[0]) / (z[6] - z[0]) = (0.09545 - 0.00025)/(0.33812 - 0.00025) = 0.2818
    // 即 chin_bottom(mp:152) → lip_lower_center(mp:17) 之间 28.18% 处。两点都不塌，
    // 且随模型自适应；jaw_pivot 的 lift 有两个不同操作数，自然跟着分开。
    spec!(0, "chin_bottom", Mid, TA, Direct(Mp(152)), ""),
    spec!(1, "jaw_pivot", Mid, TB, Lift { a: Fi(2), b: Fi(0), t: 1.85 }, "DEF-jaw"),
    spec!(2, "chin_center", Mid, Derived, Blend { a: Mp(152), b: Mp(17), t: 0.2818, widen: 1.0 }, "DEF-chin.001 / DEF-chin"),
    spec!(3, "lip_lower_bottom", Mid, TB, Blend { a: Mp(175), b: Mp(17), t: 0.42, widen: 1.0 }, "DEF-chin.001"),
    spec!(4, "chin_side", Right, TB, OnRing { ring: Ring::Jaw, t: 0.25 }, "DEF-chin.R / DEF-jaw.R.001"),
    spec!(5, "chin_side", Left, TB, OnRing { ring: Ring::Jaw, t: 0.25 }, "DEF-chin.L / DEF-jaw.L.001"),
    spec!(6, "lip_lower_center", Mid, TA, Direct(Mp(17)), "DEF-lip.B.L / DEF-lip.B.R"),
    spec!(7, "mouth_corner", Right, TA, Direct(Pair(61, 291)), "DEF-lip.B.R.001"),
    spec!(8, "mouth_corner", Left, TA, Direct(Pair(61, 291)), "DEF-lip.B.L.001"),
    spec!(9, "lip_upper_center", Mid, TA, Direct(Mp(0)), "DEF-lip.T.L / DEF-lip.T.R"),
    // ---- 下巴/嘴唇/脸颊（12–20） ----
    spec!(10, "lip_upper_corner", Right, TB, Direct(Pair(40, 270)), "DEF-lip.T.R.001"),
    spec!(11, "lip_upper_corner", Left, TB, Direct(Pair(40, 270)), "DEF-lip.T.L.001"),
    spec!(12, "mouth_side", Left, Derived, Blend { a: Pair(61, 291), b: Pair(50, 280), t: 0.4, widen: 1.0 }, "DEF-cheek.B.L"),
    spec!(13, "mouth_side", Right, Derived, Blend { a: Pair(61, 291), b: Pair(50, 280), t: 0.4, widen: 1.0 }, "DEF-cheek.B.R"),
    spec!(14, "philtrum", Mid, TA, Direct(Mp(2)), "DEF-nose.003"),
    spec!(15, "cheek_lower", Right, Derived, Blend { a: Pair(50, 280), b: Fi(20), t: 0.5, widen: 1.0 }, "DEF-cheek.B.R.001"),
    spec!(16, "cheek_lower", Left, Derived, Blend { a: Pair(50, 280), b: Fi(19), t: 0.5, widen: 1.0 }, "DEF-cheek.B.L.001"),
    spec!(17, "nose_ala", Left, TB, Direct(Pair(48, 278)), "DEF-nose.L.001"),
    spec!(18, "nose_ala", Right, TB, Direct(Pair(48, 278)), "DEF-nose.R.001"),
    spec!(19, "jaw_mid", Left, TB, OnRing { ring: Ring::Jaw, t: 0.52 }, "DEF-jaw.L.001"),
    spec!(20, "jaw_mid", Right, TB, OnRing { ring: Ring::Jaw, t: 0.52 }, "DEF-jaw.R.001"),
    spec!(21, "nose_tip", Mid, TA, Direct(Mp(4)), "DEF-nose.002"),
    // 22/23 这对在 FaceIt 里是「22 在 x 负挂 R 骨、23 在 x 正挂 L 骨」，与本表
    // 其余点的「奇数索引在 x 负」相反。已按 FaceIt 原始顶点 x 符号 + 摆骨表骨名
    // 双重核对后对齐（2026-12-16，见 蓝图/P2-形态键方案.md §5.1.1），下同。
    spec!(22, "cheek_upper", Right, TB, Blend { a: Pair(50, 280), b: Pair(205, 425), t: 0.5, widen: 1.0 }, "DEF-cheek.T.R.001"),
    spec!(23, "cheek_upper", Left, TB, Blend { a: Pair(50, 280), b: Pair(205, 425), t: 0.5, widen: 1.0 }, "DEF-cheek.T.L.001"),
    // jaw_hinge 要落在耳前下颌角。MediaPipe 的下颌环按点序等分并不等于按弧长等分：
    // t=0.62 落在颊中（x≈0.23，z≈5.75），t=0.88 才到下颌角（x≈0.30，z≈5.85）。
    spec!(24, "jaw_hinge", Right, TB, OnRing { ring: Ring::Jaw, t: 0.88 }, "DEF-jaw.R / DEF-temple.R"),
    spec!(25, "jaw_hinge", Left, TB, OnRing { ring: Ring::Jaw, t: 0.88 }, "DEF-jaw.L / DEF-temple.L"),
    // ---- 鼻梁 / 眼睑（26–38） ----
    spec!(26, "nose_bridge_side", Left, Derived, Blend { a: Pair(362, 133), b: Mp(168), t: 0.45, widen: 1.0 }, "DEF-nose.L"),
    spec!(27, "nose_bridge_side", Right, Derived, Blend { a: Pair(362, 133), b: Mp(168), t: 0.45, widen: 1.0 }, "DEF-nose.R"),
    spec!(28, "lid_lower_inner", Right, TB, OnRing { ring: LowerLid, t: 0.177 }, "DEF-lid.B.R.001"),
    spec!(29, "lid_lower_inner", Left, TB, OnRing { ring: LowerLid, t: 0.177 }, "DEF-lid.B.L.001"),
    spec!(30, "lid_lower_mid", Left, TB, OnRing { ring: LowerLid, t: 0.5 }, "DEF-lid.B.L.002"),
    spec!(31, "lid_lower_mid", Right, TB, OnRing { ring: LowerLid, t: 0.5 }, "DEF-lid.B.R.002"),
    spec!(32, "canthus_inner", Left, TA, Direct(Pair(362, 133)), "DEF-lid.B.L"),
    spec!(33, "canthus_inner", Right, TA, Direct(Pair(362, 133)), "DEF-lid.B.R"),
    spec!(34, "lid_lower_outer", Left, TB, OnRing { ring: LowerLid, t: 0.8 }, "DEF-lid.B.L.003"),
    spec!(35, "lid_lower_outer", Right, TB, OnRing { ring: LowerLid, t: 0.8 }, "DEF-lid.B.R.003"),
    spec!(36, "nose_bridge_top", Mid, TA, Direct(Mp(168)), "DEF-nose"),
    spec!(37, "lid_upper_inner", Left, TB, OnRing { ring: UpperLid, t: 0.174 }, "DEF-lid.T.L.003"),
    spec!(38, "lid_upper_inner", Right, TB, OnRing { ring: UpperLid, t: 0.174 }, "DEF-lid.T.R.003"),
    // ---- 眉 / 眼睑（39–46）：brow.B 用 MediaPipe 眉下缘那一排，不做人为下移 ----
    spec!(39, "brow_inner_bottom", Right, TB, OnRing { ring: Ring::BrowLower, t: 0.0 }, "DEF-brow.B.R.003"),
    spec!(40, "brow_inner_bottom", Left, TB, OnRing { ring: Ring::BrowLower, t: 0.0 }, "DEF-brow.B.L.003"),
    spec!(41, "canthus_outer", Left, TA, Direct(Pair(263, 33)), "DEF-lid.T.L"),
    spec!(42, "canthus_outer", Right, TA, Direct(Pair(263, 33)), "DEF-lid.T.R"),
    spec!(43, "lid_upper_mid", Right, TB, OnRing { ring: UpperLid, t: 0.488 }, "DEF-lid.T.R.002"),
    spec!(44, "lid_upper_mid", Left, TB, OnRing { ring: UpperLid, t: 0.488 }, "DEF-lid.T.L.002"),
    spec!(45, "lid_upper_outer", Left, TB, OnRing { ring: UpperLid, t: 0.817 }, "DEF-lid.T.L.001"),
    spec!(46, "lid_upper_outer", Right, TB, OnRing { ring: UpperLid, t: 0.817 }, "DEF-lid.T.R.001"),
    // ---- 眉（47–58） ----
    spec!(47, "brow_inner", Left, TB, OnRing { ring: Ring::BrowLower, t: 0.25 }, "DEF-brow.B.L.003"),
    spec!(48, "brow_inner", Right, TB, OnRing { ring: Ring::BrowLower, t: 0.25 }, "DEF-brow.B.R.003"),
    spec!(49, "brow_outer_root", Left, TA, OnRing { ring: Brow, t: 1.0 }, "DEF-brow.T.L / DEF-cheek.T.L"),
    spec!(50, "brow_outer_root", Right, TA, OnRing { ring: Brow, t: 1.0 }, "DEF-brow.T.R / DEF-cheek.T.R"),
    spec!(51, "brow_outer_bottom", Right, TB, OnRing { ring: Ring::BrowLower, t: 1.0 }, "DEF-brow.B.R"),
    spec!(52, "brow_outer_bottom", Left, TB, OnRing { ring: Ring::BrowLower, t: 1.0 }, "DEF-brow.B.L"),
    spec!(53, "brow_mid_bottom", Right, TB, OnRing { ring: Ring::BrowLower, t: 0.5 }, "DEF-brow.B.R.002"),
    spec!(54, "brow_mid_bottom", Left, TB, OnRing { ring: Ring::BrowLower, t: 0.5 }, "DEF-brow.B.L.002"),
    spec!(55, "brow_bottom", Right, TB, OnRing { ring: Ring::BrowLower, t: 0.75 }, "DEF-brow.B.R.001"),
    spec!(56, "brow_bottom", Left, TB, OnRing { ring: Ring::BrowLower, t: 0.75 }, "DEF-brow.B.L.001"),
    spec!(57, "brow_inner_top", Left, TA, OnRing { ring: Brow, t: 0.0 }, "DEF-brow.T.L.003"),
    spec!(58, "brow_inner_top", Right, TA, OnRing { ring: Brow, t: 0.0 }, "DEF-brow.T.R.003"),
    // ---- 太阳穴 / 额头（59–71）：MediaPipe 没有额头的表面点（10/151 在发际线上方，
    // 实测带发渲染会落到刘海），全部靠眉弓 + 下颌侧点外推，C 档人工优先复核 ----
    spec!(59, "temple", Left, Derived, Lift { a: Fi(25), b: Fi(49), t: 0.5 }, "DEF_forhead_01.L / DEF-temple.L"),
    spec!(60, "temple", Right, Derived, Lift { a: Fi(24), b: Fi(50), t: 0.5 }, "DEF_forhead_01.R / DEF-temple.R"),
    spec!(61, "brow_outer", Right, TB, OnRing { ring: Brow, t: 0.75 }, "DEF-brow.T.R.001"),
    spec!(62, "brow_outer", Left, TB, OnRing { ring: Brow, t: 0.75 }, "DEF-brow.T.L.001"),
    spec!(63, "brow_mid", Left, TB, OnRing { ring: Brow, t: 0.43 }, "DEF-brow.T.L.002"),
    spec!(64, "brow_mid", Right, TB, OnRing { ring: Brow, t: 0.43 }, "DEF-brow.T.R.002"),
    spec!(65, "forehead_top", Mid, Derived, Direct(Mp(10)), ""),
    spec!(66, "forehead_root", Right, Derived, Lift { a: Fi(58), b: Mp(10), t: 1.1 }, "DEF-forehead.R / DEF_forhead_04.R"),
    spec!(67, "forehead_root", Left, Derived, Lift { a: Fi(57), b: Mp(10), t: 1.1 }, "DEF-forehead.L / DEF_forhead_04.L"),
    // 68/69 引用 brow_outer：61/62 已按 FaceIt 对调（61=R、62=L），所以 R 点引 Fi(61)。
    spec!(68, "forehead_outer", Right, Derived, Lift { a: Fi(61), b: Mp(10), t: 0.6 }, "DEF_forhead_02.R / DEF-forehead.R.002"),
    spec!(69, "forehead_outer", Left, Derived, Lift { a: Fi(62), b: Mp(10), t: 0.6 }, "DEF_forhead_02.L / DEF-forehead.L.002"),
    spec!(70, "forehead_high", Right, Derived, Lift { a: Fi(64), b: Mp(10), t: 1.25 }, "DEF_forhead_03.R / DEF-forehead.R.001"),
    spec!(71, "forehead_high", Left, Derived, Lift { a: Fi(63), b: Mp(10), t: 1.25 }, "DEF_forhead_03.L / DEF-forehead.L.001"),
];

/// 72 个地标的左右镜像对 `(左索引, 右索引)`，按 `name` 配对。
///
/// 摆骨（`rig_fit`）用它做镜像修复：某一侧地标深度不可用时，用对侧实测点关于脸
/// 中线镜像补位，而不是退回参考骨网的参考位置——后者是「另一张脸」的位置。
///
/// **不要按索引大小配对**：FaceIt 里 `7/8` 嘴角、`22/23` 上颊这类是「右在左前」，
/// 按索引序配会把左右弄反。
pub fn mirror_pairs() -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for spec in TABLE.iter().filter(|spec| spec.side == Side::Left) {
        if seen.contains(&spec.name) {
            continue;
        }
        let Some(right) = TABLE.iter().find(|other| other.side == Side::Right && other.name == spec.name) else {
            continue;
        };
        seen.push(spec.name);
        pairs.push((spec.index as usize, right.index as usize));
    }
    pairs
}

// ---- 求值 ---------------------------------------------------------------------

/// 一个地标求值后的结果。
#[derive(Clone, Debug, PartialEq)]
pub struct MappedLandmark {
    pub index: u8,
    pub name: &'static str,
    pub side: Side,
    pub tier: Tier,
    /// 可读的来源说明（如 `mp:152`、`jaw@0.36`、`blend(61/291, 50/280)@0.4`）。
    pub source: String,
    pub position: Option<Vec3>,
    /// 自动标注的原始位置（未被手动调整前的位置），用于「恢复自动值」。
    pub auto_position: Option<Vec3>,
    /// 用户手动调整并保存过该点。
    pub edited: bool,
    pub confirmed: bool,
    /// 缺失原因（MediaPipe 该点无深度等）。
    pub note: Option<String>,
}

/// 整套地标 + 自检信息。
#[derive(Clone, Debug, PartialEq)]
pub struct FaceItLandmarks {
    pub landmarks: Vec<MappedLandmark>,
    /// 运行时左右自检是否触发了整体对调。
    pub sides_flipped: bool,
    /// 虹膜中心（左 474 / 右 469，按自检结果对调）。
    pub iris_left: Option<Vec3>,
    pub iris_right: Option<Vec3>,
    /// 脸中线 x（中线点均值），供 widen / 报表用。
    pub center_x: f32,
    /// 表里引用到的 MediaPipe 原始点（索引 + SHA 坐标），报表核对用。
    pub mp_points: Vec<(u16, Option<Vec3>)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Unvisited,
    InProgress,
    Done,
}

struct Resolver<'a> {
    mp: &'a [Option<Vec3>],
    flip: bool,
    results: Vec<Option<Vec3>>,
    notes: Vec<Option<String>>,
    sources: Vec<String>,
    state: Vec<State>,
}

impl Resolver<'_> {
    /// 求值一个地标并记忆化；被引用的地标按需递归（表里有环时返回 `None`）。
    fn resolve(&mut self, index: u8) -> Option<Vec3> {
        let slot = index as usize;
        if slot >= LANDMARK_COUNT {
            return None;
        }
        match self.state[slot] {
            State::Done => return self.results[slot],
            State::InProgress => return None, // 环：正在求值的点又被引用
            State::Unvisited => {}
        }
        self.state[slot] = State::InProgress;
        let spec = &TABLE[slot];
        let (position, source) = self.evaluate(spec.source, spec.side);
        let note = if position.is_none() {
            Some(format!("{} has no usable source point", source))
        } else {
            None
        };
        self.results[slot] = position;
        self.notes[slot] = note;
        self.sources[slot] = source;
        self.state[slot] = State::Done;
        position
    }

    fn operand(&mut self, op: Operand, side: Side) -> Option<Vec3> {
        match op {
            Mp(i) => self.mp.get(i as usize).copied().flatten(),
            Pair(a, b) => {
                let (pa, pb) = (self.mp.get(a as usize).copied().flatten(), self.mp.get(b as usize).copied().flatten());
                let (pa, pb) = (pa?, pb?);
                let (left, right) = if pa.x >= pb.x { (pa, pb) } else { (pb, pa) };
                // 镜像对已经按 x 正负分好左右，不再套 `flip`。
                match side {
                    Mid => Some((left + right) * 0.5),
                    Left => Some(left),
                    Right => Some(right),
                }
            }
            Fi(i) => self.resolve(i),
        }
    }

    fn ring(&self, ring: Ring, side: Side, t: f32) -> Option<Vec3> {
        let (left, right) = ring_sides(ring);
        let idx = match side {
            Mid => return None,
            Left if self.flip => right,
            Left => left,
            Right if self.flip => left,
            Right => right,
        };
        let points: Vec<Vec3> = idx.iter().filter_map(|i| self.mp.get(*i as usize).copied().flatten()).collect();
        if points.len() < 2 {
            return None;
        }
        let t = t.clamp(0.0, 1.0) * (points.len() - 1) as f32;
        let low = t.floor() as usize;
        let high = (low + 1).min(points.len() - 1);
        Some(points[low].lerp(points[high], t - low as f32))
    }

    fn evaluate(&mut self, src: Source, side: Side) -> (Option<Vec3>, String) {
        match src {
            Direct(op) => {
                let text = describe(op);
                (self.operand(op, side), text)
            }
            OnRing { ring, t } => {
                let text = format!("{}@{t:.2}", ring_name(ring));
                (self.ring(ring, side, t), text)
            }
            Blend { a, b, t, widen } => {
                let text = format!("blend({}, {})@{t:.2}", describe(a), describe(b));
                match (self.operand(a, side), self.operand(b, side)) {
                    (Some(pa), Some(pb)) => {
                        let mut p = pa.lerp(pb, t);
                        p.x = self.center_x() + (p.x - self.center_x()) * widen;
                        (Some(p), text)
                    }
                    _ => (None, text),
                }
            }
            Lift { a, b, t } => {
                let text = format!("lift({}, {})@{t:.2}", describe(a), describe(b));
                match (self.operand(a, side), self.operand(b, side)) {
                    (Some(pa), Some(pb)) => {
                        let mut p = pa + (pb - pa) * t;
                        p.x = pa.x;
                        (Some(p), text)
                    }
                    _ => (None, text),
                }
            }
        }
    }

    fn center_x(&self) -> f32 {
        let mids = [152_u16, 199, 175, 17, 0, 2, 4, 168, 10];
        let values: Vec<f32> = mids.iter().filter_map(|i| self.mp.get(*i as usize).copied().flatten()).map(|p| p.x).collect();
        if values.is_empty() { 0.0 } else { values.iter().sum::<f32>() / values.len() as f32 }
    }
}

fn describe(op: Operand) -> String {
    match op {
        Mp(i) => format!("mp:{i}"),
        Pair(a, b) => format!("{a}/{b}"),
        Fi(i) => format!("fi:{i}"),
    }
}

fn ring_name(ring: Ring) -> &'static str {
    match ring {
        Ring::UpperLid => "upper_lid",
        Ring::LowerLid => "lower_lid",
        Ring::Brow => "brow",
        Ring::BrowLower => "brow_lower",
        Ring::Jaw => "jaw",
    }
}

/// 用左右眼环的质心 x 做一次自检：MediaPipe 若报的是镜像结果，整体对调。
fn detect_flip(mp: &[Option<Vec3>]) -> bool {
    let mean = |idx: &[u16]| -> Option<f32> {
        let xs: Vec<f32> = idx.iter().filter_map(|i| mp.get(*i as usize).copied().flatten()).map(|p| p.x).collect();
        (!xs.is_empty()).then(|| xs.iter().sum::<f32>() / xs.len() as f32)
    };
    match (mean(&UPPER_LID_L), mean(&UPPER_LID_R)) {
        (Some(l), Some(r)) => l < r,
        _ => false,
    }
}

/// 把 MediaPipe 478 点（按索引，缺深度的点为 `None`）映射成 FaceIt 72 地标。
///
/// 派生点可以引用另一个 FaceIt 地标（`Operand::FaceIt`），引用按需递归求值并
/// 记忆化，所以表本身不要求按依赖顺序排列。
pub fn map(mp: &[Option<Vec3>]) -> FaceItLandmarks {
    let flip = detect_flip(mp);
    let mut resolver = Resolver {
        mp,
        flip,
        results: vec![None; LANDMARK_COUNT],
        notes: vec![None; LANDMARK_COUNT],
        sources: vec![String::new(); LANDMARK_COUNT],
        state: vec![State::Unvisited; LANDMARK_COUNT],
    };
    let center_x = resolver.center_x();
    for spec in TABLE.iter() {
        resolver.resolve(spec.index);
    }
    // 唇角收口：收口前的自动值留档（写进 sidecar 的 auto_position），收口后的
    // 值写进 position——人工标注仍可覆盖 position，原始检测值可回溯。
    let auto = resolver.results.clone();
    apply_lip_corner_convergence(&mut resolver.results, &mut resolver.sources, center_x);
    let landmarks = TABLE
        .iter()
        .enumerate()
        .map(|(i, spec)| MappedLandmark {
            index: spec.index,
            name: spec.name,
            side: spec.side,
            tier: spec.tier,
            source: resolver.sources[i].clone(),
            position: resolver.results[i],
            auto_position: auto[i],
            edited: false,
            confirmed: false,
            note: resolver.notes[i].clone(),
        })
        .collect();
    let (iris_left, iris_right) = if flip { (469, 474) } else { (474, 469) };
    let mut used: Vec<u16> = TABLE
        .iter()
        .flat_map(|spec| operands_of(spec.source))
        .flat_map(|op| match op {
            Operand::Mp(i) => vec![i],
            Operand::Pair(a, b) => vec![a, b],
            Operand::FaceIt(_) => Vec::new(),
        })
        .collect();
    used.extend([474, 469]);
    used.sort();
    used.dedup();
    let mp_points = used
        .into_iter()
        .map(|i| (i, mp.get(i as usize).copied().flatten()))
        .collect();
    FaceItLandmarks {
        landmarks,
        sides_flipped: flip,
        iris_left: mp.get(iris_left as usize).copied().flatten(),
        iris_right: mp.get(iris_right as usize).copied().flatten(),
        center_x,
        mp_points,
    }
}

/// 唇角收口：嘴角外侧汇合点相对嘴宽的外推比例。
///
/// 汇合点原来按「嘴角 → 脸颊轮廓点」混出来，落在脸颊高处：上下唇链在汇合点
/// 处方向相反，唇线在角点折成尖角（实测两段夹角 13°），张嘴时角点被撕开。
/// 改成沿下唇缘方向从嘴角外推一小段，轮廓回到模型自己的唇形，角点处两段
/// 夹角接近原始唇缘的圆角（实测 43°）。长度按嘴宽的比例走，换资产自动跟着
/// 脸型走。
const LIP_CORNER_REACH: f32 = 0.08;

/// 唇角收口：把嘴角外侧的汇合点沿下唇缘方向外推一小段。
///
/// 只动汇合点（`mouth_side`）：嘴角、下唇中心、上唇角点保持 MediaPipe 的
/// 原始检测值。算不出（缺深度、嘴宽为 0）就保留原值。
fn apply_lip_corner_convergence(
    results: &mut [Option<Vec3>],
    sources: &mut [String],
    center_x: f32,
) {
    // TABLE 下标：下唇中心、左右嘴角、左右汇合点。
    const LOWER_CENTER: usize = 6;
    const CORNER_RIGHT: usize = 7;
    const CORNER_LEFT: usize = 8;
    const SIDE_LEFT: usize = 12;
    const SIDE_RIGHT: usize = 13;
    for (side, corner) in [(SIDE_LEFT, CORNER_LEFT), (SIDE_RIGHT, CORNER_RIGHT)] {
        let Some(corner_point) = results[corner] else { continue };
        let Some(lower) = results[LOWER_CENTER] else { continue };
        let Some(pushed) = lip_corner_push(corner_point, lower, center_x) else { continue };
        results[side] = Some(pushed);
        sources[side] = format!("lip-corner(reach {LIP_CORNER_REACH:.2})");
    }
}

/// 唇角收口的计算：汇合点沿下唇缘方向从嘴角外推一小段。
///
/// 只依赖嘴角与下唇中心两点，所以对已经收口过的值再算一次结果不变（幂等）——
/// 旧 sidecar 直接读也能拿到同一个几何。
fn lip_corner_push(corner: Vec3, lower: Vec3, center_x: f32) -> Option<Vec3> {
    let direction = corner - lower;
    let length = direction.length();
    let width = (corner.x - center_x).abs();
    if length <= 1e-6 || width <= 1e-6 {
        return None;
    }
    Some(corner + direction * (LIP_CORNER_REACH * width / length))
}

/// 唇角收口（读档路径）：未人工改过的汇合点按规则重算。
///
/// 旧 sidecar 存的是收口前的脸颊混合点，这里重算成收口后的值；人工改过的
/// 点（`edited`）保持原样。
fn apply_lip_corner_convergence_to_landmarks(landmarks: &mut [MappedLandmark], center_x: f32) {
    const LOWER_CENTER: usize = 6;
    const CORNER_RIGHT: usize = 7;
    const CORNER_LEFT: usize = 8;
    const SIDE_LEFT: usize = 12;
    const SIDE_RIGHT: usize = 13;
    for (side, corner) in [(SIDE_LEFT, CORNER_LEFT), (SIDE_RIGHT, CORNER_RIGHT)] {
        let Some(corner_point) = landmarks.get(corner).and_then(|lm| lm.position) else { continue };
        let Some(lower) = landmarks.get(LOWER_CENTER).and_then(|lm| lm.position) else { continue };
        let Some(pushed) = lip_corner_push(corner_point, lower, center_x) else { continue };
        let Some(entry) = landmarks.get_mut(side) else { continue };
        if entry.edited || entry.confirmed {
            continue;
        }
        entry.position = Some(pushed);
        entry.source = format!("lip-corner(reach {LIP_CORNER_REACH:.2})");
    }
}

// ---- 报表 / sidecar -----------------------------------------------------------

fn side_label(side: Side) -> &'static str {
    match side {
        Side::Mid => "mid",
        Side::Left => "L",
        Side::Right => "R",
    }
}

pub fn format_report(set: &FaceItLandmarks) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "FaceIt landmarks: {LANDMARK_COUNT} points  sides_flipped={}  center_x={:+.4}\n",
        set.sides_flipped, set.center_x
    ));
    for (label, iris) in [("iris_left ", &set.iris_left), ("iris_right", &set.iris_right)] {
        match iris {
            Some(p) => out.push_str(&format!("  {label} = ({:+.4},{:+.4},{:+.4})\n", p.x, p.y, p.z)),
            None => out.push_str(&format!("  {label} = MISSING\n")),
        }
    }
    out.push_str("  idx  name                 side tier      source                           position\n");
    for lm in &set.landmarks {
        let pos = match lm.position {
            Some(p) => format!("({:+.4},{:+.4},{:+.4})", p.x, p.y, p.z),
            None => format!("MISSING  {}", lm.note.clone().unwrap_or_default()),
        };
        out.push_str(&format!(
            "  {:>3}  {:<20} {:<4} {:<9} {:<32} {}\n",
            lm.index, lm.name, side_label(lm.side), lm.tier.label(), lm.source, pos
        ));
    }
    let mut direct = 0;
    let mut ring = 0;
    let mut derived = 0;
    let mut missing = Vec::new();
    for lm in &set.landmarks {
        match lm.tier {
            Tier::Direct => direct += 1,
            Tier::Ring => ring += 1,
            Tier::Derived => derived += 1,
        }
        if lm.position.is_none() {
            missing.push(lm.index);
        }
    }
    out.push_str(&format!(
        "\ncoverage: {direct} direct · {ring} ring · {derived} derived · {} missing\n",
        missing.len()
    ));
    if !missing.is_empty() {
        out.push_str(&format!("  missing indices: {missing:?}\n"));
    }
    let review: Vec<u8> = set.landmarks.iter().filter(|lm| lm.tier == Tier::Derived).map(|lm| lm.index).collect();
    out.push_str(&format!("manual review (C derived): {review:?}\n"));
    // 原始 MediaPipe 点抽样：表里用到的每个索引都列出来，便于核对左右和深度异常
    //（y > 0 的点说明深度缓冲穿到了后脑，应视为该点不可用）。
    out.push_str("\nmediapipe source points (SHA):\n");
    let used: Vec<u16> = set.mp_points.iter().map(|(i, _)| *i).collect();
    for i in used {
        match set.mp_points.iter().find(|(idx, _)| *idx == i).and_then(|(_, p)| *p) {
            Some(p) => out.push_str(&format!("  mp:{i:<4} ({:+.4},{:+.4},{:+.4}){}\n", p.x, p.y, p.z, if p.y > 0.0 { "  <-- BEHIND head plane" } else { "" })),
            None => out.push_str(&format!("  mp:{i:<4} MISSING\n")),
        }
    }
    out
}

/// 列出一条来源规则引用的全部操作数（不含 FaceIt 引用）。
fn operands_of(src: Source) -> Vec<Operand> {
    match src {
        Direct(op) => vec![op],
        OnRing { ring, .. } => ring_all_indices(ring).iter().map(|i| Operand::Mp(*i)).collect(),
        Blend { a, b, .. } | Lift { a, b, .. } => vec![a, b],
    }
}

/// 两侧的弧都列出来（报表用）。
fn ring_all_indices(ring: Ring) -> Vec<u16> {
    let (left, right) = ring_sides(ring);
    left.iter().chain(right.iter()).copied().collect()
}

fn ring_sides(ring: Ring) -> (&'static [u16], &'static [u16]) {
    match ring {
        Ring::UpperLid => (&UPPER_LID_L, &UPPER_LID_R),
        Ring::LowerLid => (&LOWER_LID_L, &LOWER_LID_R),
        Ring::Brow => (&BROW_L, &BROW_R),
        Ring::BrowLower => (&BROW_LOWER_L, &BROW_LOWER_R),
        Ring::Jaw => (&JAW_L, &JAW_R),
    }
}

#[derive(Serialize, Deserialize)]
struct SidecarFile {
    version: u32,
    source_glb: String,
    /// `"mediapipe-face-landmarker"`。
    source: String,
    sides_flipped: bool,
    center_x: f32,
    iris_left: Option<[f32; 3]>,
    iris_right: Option<[f32; 3]>,
    // New files already store the final surface projection, not the pre-convergence blend.
    #[serde(default)]
    final_positions: bool,
    landmarks: Vec<SidecarLandmark>,
}

#[derive(Serialize, Deserialize)]
struct SidecarLandmark {
    index: u8,
    name: String,
    side: String,
    tier: String,
    source: String,
    /// `None` 表示 MediaPipe 该点没有可用深度，需要人工补。
    position: Option<[f32; 3]>,
    /// 自动标注原值；旧 sidecar 没有该字段时以加载时的 position 为基线。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    auto_position: Option<[f32; 3]>,
    /// 是否被手动微调并保存过。
    #[serde(default)]
    edited: bool,
    #[serde(default)]
    confirmed: bool,
}

impl FaceItLandmarks {
    /// Re-detection refreshes the automatic candidate independently of the user's final point.
    pub fn preserve_adjustments(&mut self, previous: &Self) {
        for old in previous.landmarks.iter().filter(|p| p.edited || p.confirmed) {
            let Some(position) = old.position.filter(|p| p.is_finite()) else { continue };
            let Some(new) = self.landmarks.iter_mut().find(|p| p.index == old.index) else { continue };
            new.auto_position = new.auto_position.or(new.position)
                .filter(|p| p.is_finite()).or(old.auto_position);
            new.position = Some(position);
            new.edited = old.edited;
            new.confirmed = old.confirmed;
        }
    }
}

/// 工作目录里的面部特征点数据文件。
pub fn sidecar_path(glb: &Path) -> Result<PathBuf> {
    crate::project::data_path(
        glb,
        crate::project::Group::Annotations,
        crate::project::files::FACEIT_LANDMARKS,
    )
}

pub fn save(glb: &Path, set: &FaceItLandmarks) -> Result<PathBuf> {
    let file = SidecarFile {
        version: SIDECAR_VERSION,
        final_positions: true,
        source_glb: glb.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        source: "mediapipe-face-landmarker".to_string(),
        sides_flipped: set.sides_flipped,
        center_x: set.center_x,
        iris_left: set.iris_left.map(|p| p.to_array()),
        iris_right: set.iris_right.map(|p| p.to_array()),
        landmarks: set
            .landmarks
            .iter()
            .map(|lm| SidecarLandmark {
                index: lm.index,
                name: lm.name.to_string(),
                side: side_label(lm.side).to_string(),
                tier: lm.tier.label().to_string(),
                source: lm.source.clone(),
                position: lm.position.map(|p| p.to_array()),
                auto_position: lm
                    .auto_position
                    .or(lm.position)
                    .filter(|p| p.is_finite())
                    .map(|p| p.to_array()),
                edited: lm.edited,
                confirmed: lm.confirmed,
            })
            .collect(),
    };
    let path = sidecar_path(glb)?;
    if path.try_exists()? {
        let backup = path.with_extension("json.bak");
        std::fs::copy(&path, &backup).with_context(|| format!("failed to back up {}", path.display()))?;
    }
    let temp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&temp, serde_json::to_string_pretty(&file)?)
        .with_context(|| format!("failed to write {}", temp.display()))?;
    std::fs::rename(&temp, &path).with_context(|| format!("failed to replace {}", path.display()))?;
    Ok(path)
}

fn read_sidecar(glb: &Path) -> Result<Option<SidecarFile>> {
    let path = sidecar_path(glb)?;
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(None);
    };
    let file: SidecarFile = serde_json::from_str(&text).with_context(|| format!("invalid {}", path.display()))?;
    if file.version != SIDECAR_VERSION {
        anyhow::bail!("faceit landmark sidecar version {} != {SIDECAR_VERSION} (re-run --faceit-landmarks)", file.version);
    }
    Ok(Some(file))
}

/// 读完整 sidecar（含名称/档位/自动值/是否手动改过），供 Studio 标注显示与微调用。
/// 旧 sidecar 没有 `auto_position`/`edited` 字段时：自动值取当前位置，未编辑。
pub fn load_document(glb: &Path) -> Result<Option<FaceItLandmarks>> {
    Ok(read_sidecar(glb)?.map(document_points))
}

#[cfg(test)]
pub(crate) fn snapshot_document(bytes: &[u8]) -> Result<FaceItLandmarks> {
    let file: SidecarFile = serde_json::from_slice(bytes)?;
    anyhow::ensure!(file.version == SIDECAR_VERSION);
    Ok(document_points(file))
}

fn document_points(file: SidecarFile) -> FaceItLandmarks {
    let mut landmarks: Vec<MappedLandmark> = TABLE
        .iter()
        .map(|spec| {
            let saved = file.landmarks.iter().find(|lm| lm.index == spec.index);
            let position = saved
                .and_then(|lm| lm.position)
                .map(Vec3::from_array)
                .filter(|p| p.is_finite());
            let auto_position = saved
                .and_then(|lm| lm.auto_position)
                .map(Vec3::from_array)
                .filter(|p| p.is_finite())
                .or(position);
            MappedLandmark {
                index: spec.index,
                name: spec.name,
                side: spec.side,
                tier: spec.tier,
                source: saved.map(|lm| lm.source.clone()).unwrap_or_default(),
                position,
                auto_position,
                edited: saved.is_some_and(|lm| lm.edited),
                confirmed: saved.is_some_and(|lm| lm.confirmed),
                note: None,
            }
        })
        .collect();
    // 只迁移旧文件。校正后的口角已投影回皮肤，不能在重开时用收口公式覆盖。
    if !file.final_positions {
        apply_lip_corner_convergence_to_landmarks(&mut landmarks, file.center_x);
    }
    let finite = |value: Option<[f32; 3]>| value.map(Vec3::from_array).filter(|p| p.is_finite());
    FaceItLandmarks {
        landmarks,
        sides_flipped: file.sides_flipped,
        iris_left: finite(file.iris_left),
        iris_right: finite(file.iris_right),
        center_x: file.center_x,
        mp_points: Vec::new(),
    }
}

/// 读 sidecar（给后续 S3 骨网放置用）。版本不符返回 `None`。
pub fn load(glb: &Path) -> Result<Option<Vec<Option<Vec3>>>> {
    Ok(load_document(glb)?.map(|set| {
        let mut points = vec![None; LANDMARK_COUNT];
        for lm in set.landmarks {
            if (lm.index as usize) < LANDMARK_COUNT {
                points[lm.index as usize] = lm.position;
            }
        }
        points
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 合成点云的 x：左弧/左侧点 +0.5、右弧/右侧点 −0.5、中线点 0。
    ///
    /// 早期版本只给少数几个索引赋 ±0.5，眉弓弧上大部分点都是 0，`Lift` 引用
    /// 另一侧地标（68/69 引 brow_outer）这类错误测不出来，所以改成按侧整体赋值。
    fn synthetic_x(i: u16) -> f32 {
        const MID: [u16; 9] = [152, 199, 175, 17, 0, 2, 4, 168, 10];
        // 表里用到的镜像对 / 虹膜点（按实测 x 符号：左 = +X）。
        const EXTRA_L: [u16; 8] = [291, 270, 280, 278, 362, 263, 425, 474];
        const EXTRA_R: [u16; 8] = [61, 40, 50, 48, 133, 33, 205, 469];
        if MID.contains(&i) {
            return 0.0;
        }
        let left = [UPPER_LID_L.as_slice(), LOWER_LID_L.as_slice(), BROW_L.as_slice(), BROW_LOWER_L.as_slice(), JAW_L.as_slice(), EXTRA_L.as_slice()].concat();
        let right = [UPPER_LID_R.as_slice(), LOWER_LID_R.as_slice(), BROW_R.as_slice(), BROW_LOWER_R.as_slice(), JAW_R.as_slice(), EXTRA_R.as_slice()].concat();
        if left.contains(&i) { 0.5 } else if right.contains(&i) { -0.5 } else { 0.0 }
    }

    /// 用一份合成的 478 点验证：每个地标都能求出位置、左右不串、镜像对按 x 正负分边。
    #[test]
    fn every_landmark_resolves_on_synthetic_cloud() {
        let mut mp = vec![None; MP_POINT_COUNT];
        for (i, slot) in mp.iter_mut().enumerate() {
            let x = synthetic_x(i as u16);
            let z = match i {
                152 => 0.0,
                10 | 151 => 1.5,
                4 => 0.72,
                168 => 1.1,
                0 => 0.47,
                17 => 0.34,
                175 => 0.2,
                199 => 0.095,
                2 => 0.63,
                _ => 1.0,
            };
            *slot = Some(Vec3::new(x, 0.0, z + i as f32 * 1e-4));
        }
        let set = map(&mp);
        assert!(!set.sides_flipped);
        let missing: Vec<String> = set.landmarks.iter().filter(|lm| lm.position.is_none()).map(|lm| format!("{}:{}:{}", lm.index, lm.name, lm.source)).collect();
        assert!(missing.is_empty(), "unresolved landmarks: {missing:?}");
        for lm in &set.landmarks {
            let p = lm.position.unwrap();
            match lm.side {
                Side::Left => assert!(p.x > 0.0, "{} ({} {}) should be on +X, got {:+.4}", lm.index, lm.name, lm.source, p.x),
                Side::Right => assert!(p.x < 0.0, "{} ({} {}) should be on -X, got {:+.4}", lm.index, lm.name, lm.source, p.x),
                Side::Mid => assert!(p.x.abs() < 1e-3, "{} ({} {}) should be on the midline", lm.index, lm.name, lm.source),
            }
        }
        // 下巴底 → 额头顶必须单调向上；下颌枢轴在下巴底之下。
        let z = |i: u8| set.landmarks[i as usize].position.unwrap().z;
        assert!(z(1) < z(0));
        assert!(z(0) < z(2) && z(2) < z(3) && z(3) < z(6) && z(6) < z(9) && z(9) < z(14) && z(14) < z(21));
        assert!(z(65) > z(36));
    }

    /// 镜像输入必须触发整体对调，且对调后左右仍然正确。
    #[test]
    fn flipped_input_swaps_sides() {
        let mut mp = vec![None; MP_POINT_COUNT];
        for (i, slot) in mp.iter_mut().enumerate() {
            *slot = Some(Vec3::new(-synthetic_x(i as u16), 0.0, i as f32 * 1e-3));
        }
        let set = map(&mp);
        assert!(set.sides_flipped);
        for lm in &set.landmarks {
            let p = lm.position.unwrap();
            match lm.side {
                // 输入镜像后，FaceIt 左侧点应取到落在 +X 的那组 MediaPipe 点。
                Side::Left => assert!(p.x > 0.0, "{} ({}) x={:+.4}", lm.index, lm.source, p.x),
                Side::Right => assert!(p.x < 0.0, "{} ({}) x={:+.4}", lm.index, lm.source, p.x),
                Side::Mid => {}
            }
        }
    }

    /// 镜像对必须覆盖全部 62 个侧点（31 对），且每对的两端侧别正确。
    ///
    /// 回归用：早期按「右索引 > 左索引」配对，漏掉了 `7/8`、`22/23` 这类右在左前的对。
    #[test]
    fn mirror_pairs_cover_every_lateral_landmark() {
        let pairs = mirror_pairs();
        assert_eq!(pairs.len(), 31, "pairs: {pairs:?}");
        let mut covered = std::collections::HashSet::new();
        for (left, right) in &pairs {
            assert_eq!(TABLE[*left].side, Side::Left, "{left} 应为左侧");
            assert_eq!(TABLE[*right].side, Side::Right, "{right} 应为右侧");
            assert_eq!(TABLE[*left].name, TABLE[*right].name);
            assert!(covered.insert(*left) && covered.insert(*right), "重复覆盖");
        }
        let lateral = TABLE.iter().filter(|spec| spec.side != Side::Mid).count();
        assert_eq!(covered.len(), lateral, "侧点 {lateral} 个，应全部配对");
    }

    /// S3 摆骨前置回归：TABLE 的 `side` 必须与 FaceIt 原始地标顶点的 x 符号一致。
    ///
    /// 依据 `assets/faceit/faceit_landmarks_dump.json`（直读 `FaceitLandmarks.blend`
    /// 导出的 `facial_landmarks_asymmetric` 72 顶点）。曾有 9 对（22/23、43/44、
    /// 51/52、53/54、55/56、61/62、66/67、68/69、70/71）写反，导致眉/额/上睑/上颊
    /// 左右对调，见 `蓝图/P2-形态键方案.md` §5.1.1。
    #[test]
    fn table_sides_match_faceit_vertex_x() {
        #[derive(Deserialize)]
        struct DumpMesh { object: String, verts: Vec<[f32; 3]> }
        #[derive(Deserialize)]
        struct Dump { meshes: Vec<DumpMesh> }

        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../assets/faceit/faceit_landmarks_dump.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("missing {}: {e}", path.display()));
        let dump: Dump = serde_json::from_str(&text).expect("valid landmarks dump");
        let mesh = dump
            .meshes
            .iter()
            .find(|m| m.object == "facial_landmarks_asymmetric")
            .expect("asymmetric landmark mesh");
        assert_eq!(mesh.verts.len(), LANDMARK_COUNT, "FaceIt 资产应为 72 个顶点");

        let mut wrong = Vec::new();
        for spec in TABLE.iter() {
            let x = mesh.verts[spec.index as usize][0];
            let ok = match spec.side {
                Side::Mid => x.abs() < 1e-4,
                Side::Left => x > 0.0,
                Side::Right => x < 0.0,
            };
            if !ok {
                wrong.push(format!("{} {} side={:?} faceit_x={x:+.4}", spec.index, spec.name, spec.side));
            }
        }
        assert!(wrong.is_empty(), "TABLE 侧别与 FaceIt 顶点不一致：\n{}", wrong.join("\n"));
    }

    /// 唇角收口：汇合点必须贴到嘴角附近，不能留在脸颊高处。
    ///
    /// 回归用：收口前汇合点按「嘴角 → 脸颊轮廓点」混出来，落在脸颊上
    ///（比嘴角外 0.11、高 0.13），上下唇链在汇合点处方向相反，唇线在角点
    /// 折成 13° 的尖角；收口后应沿下唇缘方向贴到嘴角，轮廓回到模型自己的唇形。
    #[test]
    fn lip_corner_convergence_pulls_the_convergence_to_the_corner() {
        let mut results: Vec<Option<Vec3>> = vec![None; LANDMARK_COUNT];
        let mut sources: Vec<String> = vec![String::new(); LANDMARK_COUNT];
        // 下唇中心在原点；左侧嘴角 (0.09, 0, 0.05)；汇合点原本落在脸颊高处。
        results[6] = Some(Vec3::new(0.0, 0.0, 0.0));
        results[8] = Some(Vec3::new(0.09, 0.0, 0.05));
        results[12] = Some(Vec3::new(0.20, 0.02, 0.18));
        apply_lip_corner_convergence(&mut results, &mut sources, 0.0);
        let moved = results[12].expect("汇合点");
        let corner = results[8].expect("嘴角");
        let lower = results[6].expect("下唇中心");
        // 收口后离嘴角 0.08×嘴宽 = 0.08×0.09 ≈ 0.0072。
        let offset = (moved - corner).length();
        assert!(offset < 0.01, "收口后离嘴角 {offset:.4}，应贴着嘴角");
        // 方向沿下唇缘（从下唇中心指向嘴角）向外。
        assert!(
            (moved - corner).dot(corner - lower) > 0.0,
            "收口方向必须沿下唇缘向外"
        );
    }

    /// 下巴三点不能塌成同一点，否则摆骨后 DEF-jaw / DEF-chin 变零长骨
    /// （S4 烘焙的重锚定依赖骨方向，见 蓝图/P2-形态键方案.md §4.7）。
    /// 刻意让 mp:152 与 mp:175 重合（模拟两者吸附到同一壳缘像素），
    /// 断言 landmark 2 由 mp:17 外推、landmark 1 由 Lift 外推，三点仍分开。
    #[test]
    fn chin_triplet_never_collapses_when_mp152_equals_mp175() {
        let mut mp = vec![None; MP_POINT_COUNT];
        let chin = Vec3::new(0.0, 0.0, 5.55);
        mp[152] = Some(chin);
        mp[175] = Some(chin); // 故意与 152 重合
        mp[17] = Some(Vec3::new(0.0, 0.0, 5.63)); // 下唇中心，明显高于下巴

        let set = map(&mp);
        let p = |i: usize| set.landmarks[i].position.expect("下巴点应有位置");
        let (p0, p1, p2) = (p(0), p(1), p(2));

        // 修复后 chin_center 走 mp:152→mp:17 外推，不再等于塌陷的 mp:175。
        assert!(p2.z > p0.z + 0.01, "chin_center 应高于 chin_bottom：{} vs {}", p2.z, p0.z);
        // jaw_pivot = lift(chin_center, chin_bottom, 1.85)，越过后者继续向下。
        assert!(p1.z < p0.z - 0.01, "jaw_pivot 应低于 chin_bottom：{} vs {}", p1.z, p0.z);
        let jaw_len = p0.distance(p1);
        let chin_len = p0.distance(p2);
        assert!(jaw_len > 0.01, "DEF-jaw 骨长不能退化：{jaw_len}");
        assert!(chin_len > 0.01, "DEF-chin 骨长不能退化：{chin_len}");
        // 范式和注释里记的比例：chin_center 在 152→17 的 28.18% 处。
        let expected = chin.z + (5.63 - chin.z) * 0.2818;
        assert!((p2.z - expected).abs() < 1e-4, "chin_center 未按遮罩比例外推：{} vs {}", p2.z, expected);
    }

    #[test]
    fn redetection_keeps_final_points_and_refreshes_candidates() {
        let mut previous = map(&vec![None; MP_POINT_COUNT]);
        let mut detected = map(&vec![None; MP_POINT_COUNT]);
        for i in [6, 7, 8] {
            previous.landmarks[i].position = Some(Vec3::X);
            previous.landmarks[i].auto_position = Some(Vec3::Y);
            detected.landmarks[i].position = Some(Vec3::Z);
            detected.landmarks[i].auto_position = Some(Vec3::Z);
        }
        previous.landmarks[7].edited = true;
        previous.landmarks[8].confirmed = true;
        previous.landmarks.reverse();
        detected.preserve_adjustments(&previous);
        assert_eq!(detected.landmarks[6].position, Some(Vec3::Z));
        for i in [7, 8] {
            assert_eq!(detected.landmarks[i].position, Some(Vec3::X));
            assert_eq!(detected.landmarks[i].auto_position, Some(Vec3::Z));
        }
        assert!(detected.landmarks[7].edited && detected.landmarks[8].confirmed);
    }

    #[test]
    fn sidecar_roundtrip_preserves_auto_position_and_edited() {
        let mut mp = vec![None; MP_POINT_COUNT];
        for (i, slot) in mp.iter_mut().enumerate() {
            *slot = Some(Vec3::new(synthetic_x(i as u16), 0.0, i as f32 * 1e-3));
        }
        let mut set = map(&mp);
        let auto = set.landmarks[0].position.unwrap();
        let moved = auto + Vec3::new(0.02, -0.01, 0.03);
        set.landmarks[0].position = Some(moved);
        set.landmarks[0].auto_position = Some(auto);
        set.landmarks[0].edited = true;
        set.landmarks[0].confirmed = true;
        let projected = Vec3::new(0.034, -0.012, 0.9);
        set.landmarks[12].position = Some(projected);

        let dir = std::env::temp_dir().join(format!("model-core-faceit-annot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let glb = dir.join("sample.glb");
        std::fs::write(&glb, b"fixture").unwrap();
        let path = save(&glb, &set).expect("save sidecar");
        let loaded = load_document(&glb).expect("load document").expect("document");
        let lm = loaded.landmarks.iter().find(|lm| lm.index == 0).unwrap();
        assert!(lm.edited && lm.confirmed);
        assert_eq!(loaded.landmarks[12].position, Some(projected));
        assert!((lm.position.unwrap() - moved).length() < 1e-5);
        assert!((lm.auto_position.unwrap() - auto).length() < 1e-5);

        // Legacy sidecar without auto_position/edited: auto falls back to position.
        let text = std::fs::read_to_string(&path).unwrap();
        let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
        json.as_object_mut().unwrap().remove("final_positions");
        for landmark in json["landmarks"].as_array_mut().unwrap() {
            let object = landmark.as_object_mut().unwrap();
            object.remove("auto_position");
            object.remove("edited");
            object.remove("confirmed");
        }
        std::fs::write(&path, serde_json::to_string(&json).unwrap()).unwrap();
        let legacy = load_document(&glb).unwrap().unwrap();
        let legacy_lm = legacy.landmarks.iter().find(|lm| lm.index == 0).unwrap();
        assert!(!legacy_lm.edited && !legacy_lm.confirmed);
        assert_ne!(legacy.landmarks[12].position, Some(projected));
        assert!((legacy_lm.position.unwrap() - moved).length() < 1e-5);
        assert!((legacy_lm.auto_position.unwrap() - moved).length() < 1e-5);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
