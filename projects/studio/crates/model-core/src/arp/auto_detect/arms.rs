//! auto_detect 的手臂段（原版 auto_rig_smart.py 3434-3599、4444）。

use super::super::match_ref::Side;
use super::{
    angle_between, auto_name, project_point_onto_line, tolerance_check_2, AutoDetectError, Ctx,
    Result,
};
use glam::{Mat3, Vec3};

// ARP Smart computes marker depths in Python doubles before writing the empty.
fn interpolate_depth(back: f32, front: f32, factor: f64) -> f32 {
    let (back, front) = (f64::from(back), f64::from(front));
    (back + (front - back) * factor) as f32
}

/// 手臂段。返回循环最后一次（右侧）的 shoulder_loc 标记位置，供胸部标记沿用
/// （原版 3525 行的 shoulder_pos 在循环后保持右侧值，4964 行直接使用）。
pub(super) fn arms(ctx: &mut Ctx<'_>) -> Result<Vec3> {
    let mut shoulder_pos_last = Vec3::ZERO;
    for side in [Side::Left, Side::Right] {
        let side_idx = side.index();
        let suff = side.marker_suffix();
        let hand_name = format!("hand_loc{suff}");
        let hand_marker = ctx.marker(&hand_name)?;

        // 3444-3465 手腕前后边界（depth=true 时只做命中校验，不参与坐标）。
        let ray_origin = hand_marker + Vec3::new(0.0, -ctx.depth * 5.0, 0.0);
        let ray_dir = Vec3::new(0.0, ctx.depth * 50.0, 0.0);
        let (wrist_front_y, wrist_back_y) =
            match ctx.ray_cast(ray_origin, ray_dir, ray_dir.length()) {
                Some((hit, distance)) if distance >= 0.001 => {
                    let mut last_hit = hit;
                    while let Some((next, _)) = ctx.ray_cast(
                        last_hit + Vec3::new(0.0, 0.001, 0.0),
                        ray_dir,
                        ray_dir.length(),
                    ) {
                        last_hit = next;
                    }
                    (hit.y, last_hit.y)
                }
                _ => {
                    return Err(AutoDetectError::Aborted(
                        "Could not find the wrist,marker out of mesh?",
                    ));
                }
            };
        #[cfg(test)]
        if std::env::var_os("ARP_TRACE_DEPTH").is_some() {
            eprintln!("WRIST {ray_origin:?} {ray_dir:?} {wrist_front_y} {wrist_back_y}");
        }
        let hand_loc_y = if ctx.smart_depth {
            hand_marker.y
        } else {
            interpolate_depth(wrist_back_y, wrist_front_y, 0.5)
        };
        let hand_empty_loc = Vec3::new(hand_marker.x, hand_loc_y, hand_marker.z);

        // 3479-3512 肩部。
        let shoulder_name = format!("shoulder_loc{suff}");
        let shoulder_loc = ctx.marker(&shoulder_name)?;
        let ray_origin = shoulder_loc + Vec3::new(0.0, -ctx.depth * 2.0, 0.0);
        let ray_dir = Vec3::new(0.0, ctx.depth * 4.0, 0.0);
        let (shoulder_front_y, shoulder_back_y) =
            match ctx.ray_cast(ray_origin, ray_dir, ray_dir.length()) {
                Some((hit, distance)) if distance >= 0.001 => {
                    let mut last_hit = hit;
                    while let Some((next, _)) = ctx.ray_cast(
                        last_hit + Vec3::new(0.0, 0.001, 0.0),
                        ray_dir,
                        ray_dir.length(),
                    ) {
                        last_hit = next;
                    }
                    (hit.y, last_hit.y)
                }
                // 原版此处只打印“找不到肩部，标记外面网格?”，随后在 base_depth 抛 TypeError。
                _ => return Err(AutoDetectError::Aborted("找不到肩部，标记外面网格?")),
            };
        let shoulder_depth = if ctx.smart_depth {
            shoulder_loc.y
        } else {
            interpolate_depth(shoulder_back_y, shoulder_front_y, 0.4)
        };
        let shoulder_empty_loc = Vec3::new(shoulder_loc.x, shoulder_depth, shoulder_loc.z);
        let base_depth = if ctx.smart_depth {
            interpolate_depth(shoulder_empty_loc.y, shoulder_front_y, 0.5)
        } else {
            interpolate_depth(shoulder_back_y, shoulder_front_y, 0.8)
        };
        let shoulder_base_loc =
            Vec3::new(shoulder_empty_loc.x / 4.0, base_depth, shoulder_empty_loc.z);

        // 3513-3583 肘部。
        let mut elbow_empty_loc = Vec3::new(
            (shoulder_empty_loc.x + hand_empty_loc.x) / 2.0,
            0.0,
            (shoulder_empty_loc.z + hand_empty_loc.z) / 2.0,
        );
        let elbow_marker = ctx.marker_opt(&format!("elbow_loc{suff}"));
        if let Some(elbow) = elbow_marker {
            elbow_empty_loc.x = elbow.x;
            elbow_empty_loc.z = elbow.z;
            if ctx.smart_depth {
                elbow_empty_loc.y = elbow.y;
            }
        }
        // depth=true 且有肘标记时原版的网格细调结果会被标记完全覆盖（elbow_center
        // 只服务已剔除的 LEGACY 手指段），因此只在需要时进入。
        if !ctx.smart_depth || elbow_marker.is_none() {
            refine_elbow(
                ctx,
                side,
                side_idx,
                shoulder_loc,
                hand_marker,
                shoulder_empty_loc,
                hand_empty_loc,
                &mut elbow_empty_loc,
            );
        }

        // 3584-3587、4444。
        ctx.out.insert(auto_name("shoulder_loc", side), shoulder_empty_loc);
        ctx.out.insert(auto_name("shoulder_base_loc", side), shoulder_base_loc);
        ctx.out.insert(auto_name("elbow_loc", side), elbow_empty_loc);
        ctx.out.insert(auto_name("hand_loc", side), hand_empty_loc);
        shoulder_pos_last = shoulder_loc;
    }
    Ok(shoulder_pos_last)
}

/// 3522-3583 无肘标记（或 depth=false）时的肘部网格细调。
#[allow(clippy::too_many_arguments)]
fn refine_elbow(
    ctx: &Ctx<'_>,
    side: Side,
    side_idx: usize,
    shoulder_pos: Vec3,
    hand_marker: Vec3,
    shoulder_empty_loc: Vec3,
    hand_empty_loc: Vec3,
    elbow_empty_loc: &mut Vec3,
) {
    let fac = if side_idx == 0 { 1.0 } else { -1.0 };
    let hand_pos_plane_x = Vec3::new(hand_marker.x, 0.0, hand_marker.z);
    // 原版这里用的是未置零 y 的 shoulder_pos（3530 行）。
    let arm_angle_x = angle_between(hand_pos_plane_x - shoulder_pos, Vec3::new(fac, 0.0, 0.0));
    let mat_angle_x = Mat3::from_axis_angle(Vec3::Y, -arm_angle_x * fac);

    let mut elbow_selection: Vec<usize> = Vec::new();
    let mut has_selected_v = false;
    let mut sel_rad = ctx.width / 20.0;
    let mut guard = 0;
    while !has_selected_v && guard < 100 {
        for (i, v) in ctx.vertices.iter().enumerate() {
            if tolerance_check_2(*v, *elbow_empty_loc, 0, 2, sel_rad, side) {
                has_selected_v = true;
                elbow_selection.push(i);
            }
        }
        if !has_selected_v {
            sel_rad *= 2.0;
            guard += 1;
        }
    }
    if elbow_selection.is_empty() {
        return;
    }
    let mut elbow_back = -1000.0_f32;
    let mut elbow_front = 1000.0_f32;
    let mut vert_up: Option<usize> = None;
    let mut vert_low: Option<usize> = None;
    let mut elbow_up = -10000.0_f32;
    let mut elbow_low = 10000.0_f32;
    for &v_idx in &elbow_selection {
        let co = ctx.vertices[v_idx];
        if co.y < elbow_front {
            elbow_front = co.y;
        }
        if co.y > elbow_back {
            elbow_back = co.y;
        }
        let vert_z = (mat_angle_x * co).z;
        if vert_up.is_none() {
            vert_up = Some(v_idx);
        }
        if vert_low.is_none() {
            vert_low = Some(v_idx);
        }
        if vert_z > elbow_up {
            elbow_up = vert_z;
            vert_up = Some(v_idx);
        }
        if vert_z < elbow_low {
            elbow_low = vert_z;
            vert_low = Some(v_idx);
        }
    }
    let (Some(up), Some(low)) = (vert_up, vert_low) else {
        return;
    };
    let mut p = (ctx.vertices[up] + ctx.vertices[low]) * 0.5;
    p.y = 0.0;
    let mut line_a = shoulder_empty_loc;
    line_a.y = 0.0;
    let mut line_b = hand_empty_loc;
    line_b.y = 0.0;
    let p_proj = project_point_onto_line(line_a, line_b, p);
    let elbow_angle = angle_between(p - line_a, line_b - line_a).to_degrees();
    if elbow_angle > 3.6 {
        let vec = p - p_proj;
        *elbow_empty_loc += vec;
    }
    elbow_empty_loc.y = interpolate_depth(elbow_back, elbow_front, 0.3);
}
