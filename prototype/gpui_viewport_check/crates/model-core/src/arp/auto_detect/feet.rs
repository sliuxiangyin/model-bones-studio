//! auto_detect 的脚段（原版 auto_rig_smart.py 4445-4657）。
//!
//! 脚朝向角写入 scn.arp_foot_dir_l/r；原版 foot_dir_matrix 的行向量乘法在 Rust 里是
//! rot.transpose() * v，bank 三点的回旋则直接用 +angle_foot（不乘侧向符号）。

use super::super::match_ref::Side;
use super::{angle_between, auto_name, rotate_point, tolerance_check, AutoDetectError, Ctx, Result};
use glam::{Mat3, Vec3};

/// 脚段（4445-4657）：左右依次（sym=False）。
pub(super) fn feet(ctx: &mut Ctx<'_>) -> Result<()> {
    for side in [Side::Left, Side::Right] {
        foot(ctx, side)?;
    }
    Ok(())
}

fn foot(ctx: &mut Ctx<'_>, side: Side) -> Result<()> {
    let side_idx = side.index();
    let suff = side.marker_suffix();
    let foot_marker = ctx.marker(&format!("foot_loc{suff}"))?;

    // 4462-4468 该侧脚部顶点（z <= 脚标记高度）。
    let mut selected_index: Vec<usize> = Vec::new();
    for (i, v) in ctx.vertices.iter().enumerate() {
        let compare_x = if side_idx == 0 { v.x > 0.0 } else { v.x < 0.0 };
        if v.z <= foot_marker.z && compare_x {
            selected_index.push(i);
        }
    }

    // 4472-4484 踝后边界。
    let ray_origin = Vec3::new(foot_marker.x, -ctx.depth * 10.0, foot_marker.z);
    let ray_dir = Vec3::new(0.0, ctx.depth * 100.0, 0.0);
    let mut last_hit = ray_origin;
    while let Some((hit, _)) = ctx.ray_cast(
        last_hit + Vec3::new(0.0, 0.001, 0.0),
        ray_dir,
        ray_dir.length(),
    ) {
        last_hit = hit;
    }
    let ankle_bound_back = last_hit.y;

    // 4485-4489 前边界。
    let mut bound_front = 10000.0_f32;
    for &vi in &selected_index {
        let vert_y = ctx.vertices[vi].y;
        if vert_y < bound_front {
            bound_front = vert_y;
        }
    }

    // 4491-4502 脚趾上下边界。
    let mut bound_toes_top = -100000.0_f32;
    let mut bound_toes_bot = 1000000.0_f32;
    for &vi in &selected_index {
        let vert_co = ctx.vertices[vi];
        let vert_z = vert_co.z;
        if tolerance_check(vert_co, bound_front, 1, ctx.depth / 7.0, side) {
            if vert_z > bound_toes_top {
                bound_toes_top = vert_z;
            }
            if vert_z < bound_toes_bot {
                bound_toes_bot = vert_z;
            }
        }
    }

    // 4503-4554 侧向射线求脚前后。
    let side_fac = if side_idx == 0 { 1.0 } else { -1.0 };
    let mut ray_origin = Vec3::new(
        ctx.width * 2.0 * side_fac,
        ankle_bound_back + (bound_front - ankle_bound_back) * 0.8,
        (bound_toes_bot + bound_toes_top) * 0.5,
    );
    let ray_dir = Vec3::new(-ctx.width * 4.0 * side_fac, 0.0, 0.0);
    let hit_front;
    let mut last_hit;
    let mut iterate = 0;
    loop {
        let hit = ctx.ray_cast(ray_origin, ray_dir, ray_dir.length());
        let new_origin = Vec3::new(ray_origin.x, ray_origin.y, ray_origin.z * 0.5);
        match hit {
            Some((h, _)) => {
                let compare_x = if side_idx == 1 { h.x > 0.0 } else { h.x < 0.0 };
                if compare_x {
                    ray_origin = new_origin;
                    if iterate > 60 {
                        return Err(AutoDetectError::Aborted(
                            "Could not find the feet,are they on the ground?",
                        ));
                    }
                    iterate += 1;
                } else {
                    hit_front = h;
                    last_hit = h;
                    break;
                }
            }
            None => {
                ray_origin = new_origin;
                if iterate > 60 {
                    return Err(AutoDetectError::Aborted(
                        "Could not find the feet,are they on the ground?",
                    ));
                }
                iterate += 1;
            }
        }
    }
    loop {
        match ctx.ray_cast(
            last_hit + Vec3::new(-0.001 * side_fac, 0.0, 0.0),
            ray_dir,
            ray_dir.length(),
        ) {
            Some((h, _)) => {
                let compare_x = if side_idx == 1 { h.x < 0.0 } else { h.x > 0.0 };
                if compare_x {
                    last_hit = h;
                } else {
                    break;
                }
            }
            None => break,
        }
    }
    let hit_back = last_hit;
    let hit_center = (hit_back + hit_front) / 2.0;

    // 4555-4584 踝深度与位置。
    let mut ankle_depth = foot_marker.y;
    if !ctx.smart_depth {
        let ray_origin = Vec3::new(foot_marker.x, -ctx.width * 2.0, foot_marker.z);
        let ray_dir = Vec3::new(0.0, ctx.width * 4.0, 0.0);
        let Some((hit, _)) = ctx.ray_cast(ray_origin, ray_dir, ray_dir.length()) else {
            return Err(AutoDetectError::Aborted(
                "Could not find the ankle,marker out of mesh?",
            ));
        };
        let mut last_hit = hit;
        while let Some((next, _)) = ctx.ray_cast(
            last_hit + Vec3::new(0.0, 0.001, 0.0),
            ray_dir,
            ray_dir.length(),
        ) {
            last_hit = next;
        }
        ankle_depth = ((last_hit + hit) / 2.0).y;
    }
    let ankle_empty_loc = Vec3::new(foot_marker.x, ankle_depth, foot_marker.z);
    let ankle_endfoot_dist = (Vec3::new(ankle_empty_loc.x, bound_front, ankle_empty_loc.z)
        - ankle_empty_loc)
        .length();

    // 4589-4593 脚底顶点。
    let foot_bot_selection: Vec<usize> = ctx
        .vertices
        .iter()
        .enumerate()
        .filter(|(_, v)| tolerance_check(**v, bound_toes_bot, 2, ctx.height / 60.0, side))
        .map(|(i, _)| i)
        .collect();

    // 4595-4605 脚朝向角（写回 arp_foot_dir_l/r）。
    let foot_dir = Vec3::new(
        hit_center.x - ankle_empty_loc.x,
        hit_center.y - ankle_empty_loc.y,
        0.0,
    );
    ctx.foot_dir[side.index()] = foot_dir;
    let angle_foot = angle_between(Vec3::new(0.0, -1.0, 0.0), foot_dir);
    let angle = angle_foot * side_fac;
    let rot = Mat3::from_axis_angle(Vec3::Z, angle);

    // 4609-4619 脚跟（从脚后向前射）。
    let heel_bound_back = {
        let ray_origin = Vec3::new(
            foot_marker.x,
            ctx.depth * 10.0,
            bound_toes_bot + (foot_marker.z - bound_toes_bot) * 0.2,
        );
        let ray_dir = Vec3::new(0.0, -ctx.depth * 100.0, 0.0);
        match ctx.ray_cast(ray_origin, ray_dir, ray_dir.length()) {
            Some((hit, _)) => hit.y,
            None => ankle_bound_back,
        }
    };
    let heel_back = heel_bound_back;

    // 4621-4646 脚两侧/脚跟底点。
    let mut foot_left = if side_idx == 1 {
        Vec3::new(-10000.0, 0.0, 0.0)
    } else {
        Vec3::new(10000.0, 0.0, 0.0)
    };
    let mut foot_right = Vec3::ZERO;
    for &vi in &foot_bot_selection {
        // 原版：vert_co = vert.co @ foot_dir_matrix，行向量乘矩阵 = 旋转矩阵转置乘向量。
        let vert_co = rot.transpose() * ctx.vertices[vi];
        if vert_co.y < heel_back {
            let compare_x = if side_idx == 1 {
                vert_co.x > foot_left.x
            } else {
                vert_co.x < foot_left.x
            };
            if compare_x {
                foot_left = vert_co;
            }
            let compare_negx = if side_idx == 1 {
                vert_co.x < foot_right.x
            } else {
                vert_co.x > foot_right.x
            };
            if compare_negx {
                foot_right = vert_co;
            }
        }
    }
    let bank_right_loc = Vec3::new(foot_left.x, heel_bound_back, bound_toes_bot);
    let bank_left_loc = Vec3::new(foot_right.x, heel_bound_back, bound_toes_bot);
    let bank_mid_loc = Vec3::new(
        (foot_left.x + foot_right.x) / 2.0,
        heel_bound_back,
        bound_toes_bot,
    );
    let z_axis = Vec3::new(0.0, 0.0, 1.0);
    let bank_right_loc = rotate_point(bank_right_loc, angle_foot, z_axis, ankle_empty_loc);
    let bank_left_loc = rotate_point(bank_left_loc, angle_foot, z_axis, ankle_empty_loc);
    let bank_mid_loc = rotate_point(bank_mid_loc, angle_foot, z_axis, ankle_empty_loc);

    // 4648-4654 脚趾。
    let mut toes_end_loc = ankle_empty_loc + foot_dir.normalize() * ankle_endfoot_dist;
    toes_end_loc.z = bound_toes_bot;
    let mut toes_start_loc = ankle_empty_loc + (toes_end_loc - ankle_empty_loc) * 0.7;
    toes_start_loc.z = (bound_toes_top + bound_toes_bot) * 0.5;

    ctx.out.insert(auto_name("ankle_loc", side), ankle_empty_loc);
    ctx.out.insert(auto_name("bank_left_loc", side), bank_left_loc);
    ctx.out.insert(auto_name("bank_right_loc", side), bank_right_loc);
    ctx.out.insert(auto_name("bank_mid_loc", side), bank_mid_loc);
    ctx.out.insert(auto_name("toes_end", side), toes_end_loc);
    ctx.out.insert(auto_name("toes_start", side), toes_start_loc);
    Ok(())
}
