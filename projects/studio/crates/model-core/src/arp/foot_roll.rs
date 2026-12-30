//! ARP 3.78.46 `_set_transform_constraints`（auto_rig.py 8619-8698）的逐行移植。
//! 从原版 `auto_rig_datas_export.py` 第 5 行参数表、模板约束与拟合后的 EditRig
//! 生成默认 IK 脚部四个支点的 `ArpFootRoll`，不从 Blender 采样复制数值。

use super::edit_rig::EditRig;
use super::template::HumanTemplate;
use crate::rig::pose::{ArpFootPivot, ArpFootRoll};
use serde_json::Value;

/// `auto_rig_datas_export.py` 第 5 行（dict_line=4）的脚部四项：
/// 骨名 -> (from_min_x, from_max_x, from_min_y, from_max_y, from_min_z, from_max_z, base_length)。
const TRANSFORM_SPECS: [(&str, [f32; 6], f32); 4] = [
    ("foot_bank_01", [0.0, 0.0, 0.0, 0.0, -37.836708068847656, 37.836708068847656], 4.100761890411377),
    ("foot_bank_02", [0.0, 0.0, 0.0, 0.0, -37.83671188354492, 37.83671188354492], 4.100762844085693),
    ("foot_heel", [-75.67342376708984, 75.67342376708984, 0.0, 0.0, 0.0, 0.0], 4.100762844085693),
    ("toes_end", [-50.0000114440918, 50.0000114440918, 0.0, 0.0, 0.0, 0.0], 2.68825364112854),
];

fn float(spec: &Value, key: &str) -> Option<f32> {
    spec.get(key)?.as_f64().map(|v| v as f32)
}

fn template_bone(name: &str) -> Option<&super::template::TemplateBone> {
    HumanTemplate::get()
        .armature
        .bones
        .iter()
        .find(|b| b.name == name)
}

fn pivot(rig: &EditRig, spec: usize, side: &str, is_heel: bool,
    roll_fac: f32, rig_scale: f32) -> Option<ArpFootPivot> {
    let (stem, from, base_length) = TRANSFORM_SPECS[spec];
    let name = format!("{stem}{side}");
    let i = rig.index_of(&name)?;
    let bone = rig.bone(i);
    // units_length 抵消：from = dict[1][k] * (1/u) * (pbone.length * u / base_length)。
    let scale = (bone.tail - bone.head).length() / base_length / roll_fac;
    let tpl = template_bone(&name)?;
    let transform = tpl.constraints.iter().find(|c| c["type"] == "TRANSFORM")?;
    let limit = tpl.constraints.iter().find(|c| c["type"] == "LIMIT_ROTATION")?;
    let (src, dst, axis) = if stem.starts_with("foot_bank") {
        ("z", "y", rig.y_axis(i))
    } else {
        ("x", "x", rig.x_axis(i))
    };
    let k = if src == "z" { 4 } else { 0 };
    let mut input = [from[k] * scale, from[k + 1] * scale];
    let mut output = [
        float(transform, &format!("to_min_{dst}_rot"))?,
        float(transform, &format!("to_max_{dst}_rot"))?,
    ];
    if is_heel {
        // auto_rig.py 8684-8691: foot_heel 只保留一侧，且禁止外推。
        if side.ends_with(".l") {
            input[0] = 0.0;
            output[0] = 0.0;
        } else {
            input[1] = 0.0;
            output[1] = 0.0;
        }
    }
    let limits = [float(limit, &format!("min_{dst}"))?, float(limit, &format!("max_{dst}"))?];
    Some(ArpFootPivot {
        center: bone.head * rig_scale,
        axis,
        input,
        output,
        limits,
        extrapolate: transform["use_motion_extrapolate"].as_bool().unwrap_or(false),
    })
}

/// `_set_transform_constraints` 单侧输出；`EditRig` 为 `build_rig` 的最终骨架。
/// `rig_scale` 把 armature 局部支点中心换算到与原版 `pbone.matrix` 一致的世界坐标。
pub fn from_rig(rig: &EditRig, rig_scale: f32, side: &str) -> Option<ArpFootRoll> {
    let dot = if side.starts_with('.') { side.to_string() } else { format!(".{side}") };
    let side = dot.as_str();
    let name = format!("foot_ref{side}");
    let roll_fac = template_bone(&name).and_then(|b| float(&b.props, "roll_cursor_fac")).unwrap_or(1.0);
    if roll_fac == 0.0 {
        return None;
    }
    Some(ArpFootRoll {
        banks: [pivot(rig, 0, side, false, roll_fac, rig_scale)?,
            pivot(rig, 1, side, false, roll_fac, rig_scale)?],
        heel: pivot(rig, 2, side, true, roll_fac, rig_scale)?,
        tip: pivot(rig, 3, side, false, roll_fac, rig_scale)?,
    })
}
