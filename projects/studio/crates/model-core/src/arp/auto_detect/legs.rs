//! auto_detect 的根/腿段（原版 auto_rig_smart.py 4658-4852）。

use super::super::match_ref::Side;
use super::{auto_name, tolerance_check, tolerance_check_2, AutoDetectError, Ctx, Result};
use glam::Vec3;

/// 根、左右腿、膝盖、脚底弯折标记。写 root_loc_auto、leg_loc、knee_loc、bot_empty_loc。
pub(super) fn legs(ctx: &mut Ctx<'_>) -> Result<()> {
    let root_marker = ctx.marker("root_loc")?;
    // 4669-4690 臀部前后表面。
    let ray_origin = Vec3::new(root_marker.x, -ctx.width * 2.0, root_marker.z);
    let ray_dir = Vec3::new(0.0, ctx.width * 4.0, 0.0);
    let Some((hips_front, _)) = ctx.ray_cast(ray_origin, ray_dir, ray_dir.length()) else {
        return Err(AutoDetectError::Aborted(
            "Could not find the root pos,marker out of mesh?",
        ));
    };
    let unit_delta = ctx.depth / 100.0;
    let mut last_hit = hips_front;
    while let Some((hit, _)) = ctx.ray_cast(
        last_hit + Vec3::new(0.0, unit_delta, 0.0),
        ray_dir,
        ray_dir.length(),
    ) {
        last_hit = hit;
    }
    let hips_back = last_hit;

    // 4695-4721 臀部左右外沿种子顶点。
    let base_dist = ctx.width / 15.0;
    let mut r_dist = base_dist;
    let mut vert_sel: Vec<usize> = Vec::new();
    let mut hips_bound_right: Option<f32> = None;
    let mut hips_bound_left: Option<f32> = None;
    let mut guard = 0;
    let mut has_selected = false;
    while !has_selected {
        for (i, v) in ctx.vertices.iter().enumerate() {
            if tolerance_check_2(*v, root_marker, 0, 2, r_dist, Side::Left) {
                vert_sel.push(i);
                has_selected = true;
                if hips_bound_right.is_none_or(|bound| v.x > bound) {
                    hips_bound_right = Some(v.x);
                }
            }
        }
        r_dist += base_dist;
        guard += 1;
        if guard > 100 && !has_selected {
            return Err(AutoDetectError::Aborted("找不到臀部顶点"));
        }
    }
    has_selected = false;
    while !has_selected {
        for (i, v) in ctx.vertices.iter().enumerate() {
            if tolerance_check_2(*v, root_marker, 0, 2, r_dist, Side::Right) {
                vert_sel.push(i);
                has_selected = true;
                if hips_bound_left.is_none_or(|bound| v.x < bound) {
                    hips_bound_left = Some(v.x);
                }
            }
        }
        r_dist += base_dist;
        guard += 1;
        if guard > 200 && !has_selected {
            return Err(AutoDetectError::Aborted("找不到臀部顶点"));
        }
    }

    // 4724-4758 沿边扩展到臀部外沿（原版以 10 秒超时兜底，这里省略超时）。
    let z_tol = ctx.width / 15.0;
    let mut selected = vec![false; ctx.vertices.len()];
    for &vi in &vert_sel {
        selected[vi] = true;
    }
    let mut changed = true;
    while changed {
        changed = false;
        let mut i = 0;
        while i < vert_sel.len() {
            let vert = ctx.vertices[vert_sel[i]];
            for &ni in &ctx.neighbors[vert_sel[i]] {
                let v = ctx.vertices[ni];
                if !selected[ni]
                    && v.x > vert.x
                    && tolerance_check(v, root_marker.z, 2, z_tol, Side::Left)
                {
                    selected[ni] = true;
                    vert_sel.push(ni);
                    changed = true;
                    if hips_bound_right.is_none_or(|bound| v.x > bound) {
                        hips_bound_right = Some(v.x);
                    }
                }
            }
            i += 1;
        }
    }
    changed = true;
    while changed {
        changed = false;
        let mut i = 0;
        while i < vert_sel.len() {
            let vert = ctx.vertices[vert_sel[i]];
            for &ni in &ctx.neighbors[vert_sel[i]] {
                let v = ctx.vertices[ni];
                if !selected[ni]
                    && v.x < vert.x
                    && tolerance_check(v, root_marker.z, 2, z_tol, Side::Right)
                {
                    selected[ni] = true;
                    vert_sel.push(ni);
                    changed = true;
                    if hips_bound_left.is_none_or(|bound| v.x < bound) {
                        hips_bound_left = Some(v.x);
                    }
                }
            }
            i += 1;
        }
    }

    // 4759-4764 根与臀部两侧点（arp_smart_sym=False，左右各自取边界）。
    let hips_mid_y = (hips_back.y + hips_front.y) / 2.0;
    let root_depth = if ctx.smart_depth { root_marker.y } else { hips_mid_y };
    let hips_right = Vec3::new(hips_bound_right.unwrap_or(root_marker.x), hips_mid_y, root_marker.z);
    let hips_left = Vec3::new(hips_bound_left.unwrap_or(root_marker.x), hips_mid_y, root_marker.z);
    let root_empty_loc = Vec3::new(root_marker.x, root_depth, root_marker.z);

    for side in [Side::Left, Side::Right] {
        let hips_side = if side == Side::Left { hips_right } else { hips_left };
        let suff = side.marker_suffix();
        // 4772/4775 读取已生成的 ankle_loc.<side>_auto。
        let ankle_empty_loc = ctx
            .out
            .get(&auto_name("ankle_loc", side))
            .ok_or_else(|| AutoDetectError::MissingMarker(auto_name("ankle_loc", side)))?;
        let mut leg_empty_loc = Vec3::new(hips_side.x / 2.0, root_empty_loc.y, root_empty_loc.z);
        if let Some(thigh) = ctx.marker_opt(&format!("thigh_loc{suff}")) {
            leg_empty_loc.x = thigh.x;
            leg_empty_loc.z = thigh.z;
            if ctx.smart_depth {
                leg_empty_loc.y = thigh.y;
            }
        }
        let mut knee_empty_loc = Vec3::new(
            (leg_empty_loc.x + ankle_empty_loc.x) / 2.0,
            0.0,
            (leg_empty_loc.z + ankle_empty_loc.z) / 2.0,
        );
        let bot_empty_loc = Vec3::new(leg_empty_loc.x, -hips_front.y, leg_empty_loc.z);

        // 4793-4842 膝盖网格边界 + 前后射线。
        let mut sel_dist = ctx.height / 25.0;
        let mut knee_selection: Vec<usize> = Vec::new();
        let mut has_selected_knee = false;
        let mut knee_guard = 0;
        while !has_selected_knee && knee_guard < 100 {
            for (i, vb) in ctx.vertices.iter().enumerate() {
                if tolerance_check(*vb, knee_empty_loc.z, 2, sel_dist, side) {
                    knee_selection.push(i);
                    has_selected_knee = true;
                }
            }
            sel_dist *= 2.0;
            knee_guard += 1;
        }
        let mut knee_back = -10000.0_f32;
        let mut knee_front = 10000.0_f32;
        let mut knee_left = 10000.0_f32;
        let mut knee_right = -10000.0_f32;
        for &vk in &knee_selection {
            let co = ctx.vertices[vk];
            if co.y < knee_front {
                knee_front = co.y;
            }
            if co.y > knee_back {
                knee_back = co.y;
            }
            if co.x < knee_left {
                knee_left = co.x;
            }
            if co.x > knee_right {
                knee_right = co.x;
            }
        }
        knee_empty_loc.x = knee_left + (knee_right - knee_left) * 0.5;
        let ray_dir = Vec3::new(0.0, ctx.width * 4.0, 0.0);
        let ray_origin = Vec3::new(knee_empty_loc.x, -ctx.width * 2.0, knee_empty_loc.z);
        let knee_front_ray = ctx.ray_cast(ray_origin, ray_dir, ray_dir.length()).map(|(h, _)| h);
        let mut knee_back_ray: Option<f32> = None;
        if let Some(first) = knee_front_ray {
            let mut last = first;
            while let Some((next, _)) = ctx.ray_cast(
                last + Vec3::new(0.0, unit_delta, 0.0),
                ray_dir,
                ray_dir.length(),
            ) {
                last = next;
            }
            knee_back_ray = Some(last.y);
        }
        // auto_rig_smart.py 4839–4842 uses Python floats until create_empty_loc.
        let (front, back) = knee_front_ray.map(|h| h.y).zip(knee_back_ray)
            .filter(|&(front, back)| front != 0.0 && back != 0.0)
            .unwrap_or((knee_front, knee_back));
        let (front, back) = (f64::from(front), f64::from(back));
        knee_empty_loc.y = (back + (front - back) * 0.75) as f32;

        // 4844-4848 有膝盖标记时以标记为准。
        if let Some(knee_loc) = ctx.marker_opt(&format!("knee_loc{suff}")) {
            knee_empty_loc.x = knee_loc.x;
            knee_empty_loc.z = knee_loc.z;
            if ctx.smart_depth {
                knee_empty_loc.y = knee_loc.y;
            }
        }

        ctx.out.insert("root_loc_auto", root_empty_loc);
        ctx.out.insert(auto_name("leg_loc", side), leg_empty_loc);
        ctx.out.insert(auto_name("knee_loc", side), knee_empty_loc);
        ctx.out.insert(auto_name("bot_empty_loc", side), bot_empty_loc);
    }
    Ok(())
}
