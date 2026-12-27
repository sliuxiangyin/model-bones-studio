//! auto_detect 的颈/脊柱/胸/头段（原版 auto_rig_smart.py 4853-5057）。

use super::super::match_ref::Side;
use super::{auto_name, tolerance_check_2, AutoDetectError, Ctx, Result};
use glam::Vec3;

/// 颈、脊柱、胸、头标记。写 neck_loc_auto、spine_01/02_loc_auto、breast_01/02_loc_auto、
/// head_loc_auto、head_end_loc_auto。
pub(super) fn spine_and_head(ctx: &mut Ctx<'_>, shoulder_pos: Vec3) -> Result<()> {
    // 4853-4886 颈部。
    let neck_loc = ctx.marker("neck_loc")?;
    let neck_depth = if ctx.smart_depth {
        neck_loc.y
    } else {
        let ray_origin = Vec3::new(neck_loc.x, -ctx.depth * 2.0, neck_loc.z);
        let ray_dir = Vec3::new(0.0, ctx.depth * 4.0, 0.0);
        let Some((hit, distance)) = ctx.ray_cast(ray_origin, ray_dir, ray_dir.length()) else {
            return Err(AutoDetectError::Aborted(
                "Could not find the neck,marker out of mesh?",
            ));
        };
        if distance < 0.001 {
            return Err(AutoDetectError::Aborted(
                "Could not find the neck,marker out of mesh?",
            ));
        }
        let mut last_hit = hit;
        while let Some((next, _)) = ctx.ray_cast(
            last_hit + Vec3::new(0.0, 0.001, 0.0),
            ray_dir,
            ray_dir.length(),
        ) {
            last_hit = next;
        }
        let neck_front = hit;
        let neck_back = last_hit;
        neck_back.y + (neck_front.y - neck_back.y) * 0.45
    };
    let neck_empty_loc = Vec3::new(neck_loc.x, neck_depth, neck_loc.z);

    // 4887-4940 脊柱 01/02 前后表面中点（深度取 root_depth）。
    let root_marker = ctx.marker("root_loc")?;
    let root_depth = ctx
        .out
        .get("root_loc_auto")
        .map(|point| point.y)
        .ok_or_else(|| AutoDetectError::MissingMarker("root_loc_auto".to_string()))?;
    let spine_01_empty_loc =
        spine_point(ctx, root_marker, neck_loc, 1.0 / 3.0, root_depth, "Could not find spine 01,marker out of mesh")?;
    let spine_02_empty_loc =
        spine_point(ctx, root_marker, neck_loc, 2.0 / 3.0, root_depth, "Could not find spine 02,marker out of mesh")?;

    // 4941-4965 胸部标记（x 沿用循环最后的 shoulder_pos = 右肩标记）。
    let mut breast_selection: Vec<usize> = Vec::new();
    let mut sel_dist = ctx.height / 17.0;
    let mut has_selected = false;
    let mut guard = 0;
    while !has_selected && guard < 100 {
        for (i, vb) in ctx.vertices.iter().enumerate() {
            if tolerance_check_2(*vb, spine_02_empty_loc, 0, 2, sel_dist, Side::Left) {
                breast_selection.push(i);
                has_selected = true;
            }
        }
        sel_dist *= 2.0;
        guard += 1;
    }
    let mut breast_front = 1000.0_f32;
    let mut breast_back = -1000.0_f32;
    for &vs in &breast_selection {
        let vert_y = ctx.vertices[vs].y;
        if vert_y < breast_front {
            breast_front = vert_y;
        }
        if vert_y > breast_back {
            breast_back = vert_y;
        }
    }
    let breast_01_loc = Vec3::new(shoulder_pos.x / 2.0, breast_front, spine_02_empty_loc.z);
    let breast_02_loc = Vec3::new(
        shoulder_pos.x / 2.0,
        breast_01_loc.y + (shoulder_pos.y - breast_01_loc.y) * 0.4,
        spine_02_empty_loc.z + (shoulder_pos.z - spine_02_empty_loc.z) * 0.5,
    );

    // 4966-4989 头部基准高度（BODY）与下巴射线吸附。
    // 原版 chin_loc 缺失时会走 4970 的回退高度，但 4983 仍直接取 chin_loc.location 抛错，
    // 因此 BODY 分支实际必填 chin_loc。
    let chin = ctx.marker("chin_loc")?;
    let head_height = chin.z + (chin.z - neck_loc.z) * 0.2;
    let xpos = chin.x;
    let ray_dir = Vec3::new(0.0, ctx.depth * 4.0, 0.0);
    let ray_origin = chin + Vec3::new(0.0, -ctx.depth * 2.0, 0.0);
    let mut chin_loc = chin;
    if let Some((hit, _)) = ctx.ray_cast(ray_origin, ray_dir, ray_dir.length()) {
        chin_loc = hit + Vec3::new(0.0, -ctx.depth * 0.01, 0.0);
    }

    // 4990-5013 头部关节位置。
    let head_tip = ctx.marker_opt("head_tip_loc");
    let head_empty_loc = if let Some(tip) = head_tip
        && ctx.smart_depth
    {
        Vec3::new(tip.x, tip.y, chin_loc.z + (tip.z - chin_loc.z) * 0.15)
    } else {
        let ray_origin = Vec3::new(xpos, -ctx.depth * 2.0, head_height);
        let Some((hit, distance)) = ctx.ray_cast(ray_origin, ray_dir, ray_dir.length()) else {
            return Err(AutoDetectError::Aborted("找不到头部位置，标记外面网格中?"));
        };
        if distance < 0.001 {
            return Err(AutoDetectError::Aborted("找不到头部位置，标记外面网格中?"));
        }
        let head_front = hit;
        let mut last_hit = hit;
        while let Some((next, _)) = ctx.ray_cast(
            last_hit + Vec3::new(0.0, 0.001, 0.0),
            ray_dir,
            ray_dir.length(),
        ) {
            last_hit = next;
        }
        let head_back = last_hit;
        let mid_head_y = (head_front.y + head_back.y) * 0.5;
        let head_loc_y = (mid_head_y + neck_empty_loc.y) * 0.5;
        Vec3::new(chin_loc.x, head_loc_y, head_height)
    };

    // 5014-5048 头顶位置。
    let head_end_empty_loc = if let Some(tip) = head_tip {
        if ctx.smart_depth {
            tip
        } else {
            Vec3::new(tip.x, head_empty_loc.y, tip.z)
        }
    } else {
        let toes_end_l = ctx
            .out
            .get(&auto_name("toes_end", Side::Left))
            .ok_or_else(|| AutoDetectError::MissingMarker(auto_name("toes_end", Side::Left)))?;
        let body_top = ctx.height + toes_end_l.z;
        let ray_ori = Vec3::new(chin_loc.x, -ctx.depth * 2.0, body_top);
        let ray_offset = (body_top - head_height) / 100.0;
        let mut hit1: Option<Vec3> = None;
        let mut ray_count = 0;
        while hit1.is_none() && ray_count < 400 {
            ray_count += 1;
            hit1 = ctx
                .ray_cast(
                    ray_ori - Vec3::new(0.0, 0.0, ray_offset) * ray_count as f32,
                    ray_dir,
                    ray_dir.length(),
                )
                .map(|(hit, _)| hit);
        }
        let head_top_z = match hit1 {
            Some(hit) if hit.z >= head_height => hit.z,
            Some(_) => body_top,
            None => body_top,
        };
        Vec3::new(chin_loc.x, head_empty_loc.y, head_top_z)
    };

    ctx.out.insert("neck_loc_auto", neck_empty_loc);
    ctx.out.insert("spine_01_loc_auto", spine_01_empty_loc);
    ctx.out.insert("spine_02_loc_auto", spine_02_empty_loc);
    ctx.out.insert("breast_01_loc_auto", breast_01_loc);
    ctx.out.insert("breast_02_loc_auto", breast_02_loc);
    ctx.out.insert("head_end_loc_auto", head_end_empty_loc);
    ctx.out.insert("head_loc_auto", head_empty_loc);
    Ok(())
}

/// 4889-4940 脊柱标记：沿 root→neck 的 k 比例位置做前后射线，取 65% 处，depth 时 y 取 root_depth。
fn spine_point(
    ctx: &Ctx<'_>,
    root: Vec3,
    neck: Vec3,
    k: f32,
    root_depth: f32,
    missing: &'static str,
) -> Result<Vec3> {
    let vec = (neck - root) * k;
    let ray_dir = Vec3::new(0.0, ctx.depth * 4.0, 0.0);
    let mut ray_origin = root + vec + Vec3::new(0.0, -ctx.depth * 2.0, 0.0);
    let mut hit = ctx.ray_cast(ray_origin, ray_dir, ray_dir.length());
    // 原版 i 不自增，未命中时会死循环；这里按 5000 次上限保护。
    let mut i = 0;
    while hit.is_none() && i < 5000 {
        ray_origin += vec * 0.05;
        hit = ctx.ray_cast(ray_origin, ray_dir, ray_dir.length());
        i += 1;
    }
    let Some((front, distance)) = hit else {
        return Err(AutoDetectError::Aborted(missing));
    };
    if distance < 0.001 {
        return Err(AutoDetectError::Aborted(missing));
    }
    let mut last_hit = front;
    while let Some((next, _)) = ctx.ray_cast(
        last_hit + Vec3::new(0.0, 0.001, 0.0),
        ray_dir,
        ray_dir.length(),
    ) {
        last_hit = next;
    }
    let back = last_hit;
    let mut point = front + (back - front) * 0.65;
    if ctx.smart_depth {
        point.y = root_depth;
    }
    Ok(point)
}
