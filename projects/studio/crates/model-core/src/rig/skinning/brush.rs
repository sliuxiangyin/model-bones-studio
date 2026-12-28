//! 权重涂抹笔刷：把模型顶点投影到视口像素，按圆形衰减修改**单根骨骼**的影响槽。
//!
//! 作用对象是渲染层最终上传的四槽影响（joint ids + weights），所以这里不依赖
//! GUI，也不读取 `SkinWeights`：眼睑带等绑定后追加的槽位同样能刷。
//!
//! 约定：
//! * 每个顶点四槽权重之和恒为 1；改当前骨时其余槽按 `(1 - 新值) / (1 - 旧值)` 缩放。
//! * 只有当前一根骨有权重、没有别的骨可以接管时，清除会被保留并计入 `locked`。
//! * 目标骨不在四槽内时要占一个槽：优先空槽，其次顶掉最小的那根；顶不掉计入 `no_slot`。
//! * 只刷面朝镜头的一层：以笔刷范围内最近的顶点深度为锚，超出 `slab` 的顶点不动，
//!   避免一笔刷穿前后两层。光标下没有主体顶点时整笔不生效。

use super::Slots;
use glam::{Mat4, Vec3, Vec4};

/// 一次顶点改动：`(下标, 改动前槽位, 改动后槽位)`。
///
/// 撤销写回「改动前」，重做写回「改动后」。只记录真正变化的顶点，
/// 历史内存与改动量成正比，不随全模型顶点数膨胀。
pub type WeightChange = (usize, Slots, Slots);

/// 一次涂抹的画笔参数（像素为参考帧坐标）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    /// whole-skeleton 关节索引，与顶点槽里的 joint id 同一套编号。
    pub bone: u32,
    /// 笔刷圆心。
    pub center: [f32; 2],
    /// 半径，边缘衰减到 0。
    pub radius: f32,
    /// 力度 0..=1：一次事件内向目标权重推进的比例。
    pub strength: f32,
    /// 衰减 0..=1：0 = 平刷（整圈接近等量），1 = 只集中笔尖。
    pub falloff: f32,
    /// 面板宽高比：参考帧是正方形并被面板拉伸，横向距离要先按它还原，
    /// 刷到的范围在屏幕上才是圆而不是被拉扁的椭圆。1.0 = 不修正。
    pub aspect: f32,
}

/// 涂抹还是擦除。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrushMode {
    Paint,
    Clear,
}

/// 一次笔刷事件的统计结果。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BrushOutcome {
    /// 权重真正发生变化的顶点数。
    pub changed: usize,
    /// 只受当前骨影响、无法清零而被保留的顶点数。
    pub locked: usize,
    /// 四槽已被其他骨占满、挤不进去的顶点数。
    pub no_slot: usize,
    /// 落在笔刷范围内的顶点数（含被保留的）。
    pub covered: usize,
    /// 笔尖下是否有主体表面（没有则整笔不生效）。
    pub hit: bool,
}

impl Brush {
    /// 校验参数：半径/力度必须有界非负，圆心必须有限。
    fn normalized(&self) -> Option<Brush> {
        if !self.radius.is_finite()
            || !self.strength.is_finite()
            || !self.falloff.is_finite()
            || !self.center[0].is_finite()
            || !self.center[1].is_finite()
            || self.radius <= 0.0
            || self.strength <= 0.0
        {
            return None;
        }
        Some(Brush {
            radius: self.radius,
            strength: self.strength.clamp(0.0, 1.0),
            falloff: self.falloff.clamp(0.0, 1.0),
            aspect: if self.aspect.is_finite() && self.aspect > 0.0 {
                self.aspect
            } else {
                1.0
            },
            ..*self
        })
    }

    /// 顶点到笔刷圆心的距离（屏幕口径）。
    ///
    /// 参考帧被面板横向拉伸，横向距离按宽高比还原后再与纵向距离合成，
    /// 于是命中范围在面板上仍是圆。半径是参考帧的纵向半径。
    fn distance(&self, at: [f32; 2]) -> f32 {
        let dx = (at[0] - self.center[0]) * self.aspect;
        let dy = at[1] - self.center[1];
        (dx * dx + dy * dy).sqrt()
    }

    /// 距离圆心 `distance` 像素处的影响系数（0..=1）。
    fn shape(&self, distance: f32) -> f32 {
        let t = (distance / self.radius).clamp(0.0, 1.0);
        // falloff=0 → 0.5 次幂（边缘衰减慢，接近平刷）；falloff=1 → 4.5 次幂（笔尖集中）。
        (1.0 - t).powf(0.5 + 4.5 * self.falloff)
    }
}

/// SHA 角色空间 → GLB scene 空间（+Y up, +Z forward），与视口投影一致。
fn scene(p: Vec3) -> Vec3 {
    Vec3::new(p.x, p.z, -p.y)
}

/// 四槽按 LBS 混合后的 SHA 位置；权重和为 0 时退回静止位置（未绑定顶点）。
fn posed(rest: Vec3, slots: &Slots, joints: &[Mat4]) -> Vec3 {
    let (ids, weights) = *slots;
    let mut sum = Vec3::ZERO;
    let mut total = 0.0_f32;
    for i in 0..4 {
        let w = weights[i];
        if w <= 0.0 {
            continue;
        }
        let Some(matrix) = joints.get(ids[i] as usize) else {
            continue;
        };
        sum += matrix.transform_point3(rest) * w;
        total += w;
    }
    if total > 1e-6 { sum / total } else { rest }
}

/// 该顶点是否只有 `bone` 一根骨有影响（没有其他骨可以接管权重）。
fn only_bone(slots: &Slots, bone: u32) -> bool {
    let (ids, weights) = *slots;
    ids.iter()
        .zip(weights)
        .filter(|(id, w)| **id != bone && *w > 1e-6)
        .count()
        == 0
}

/// 目标骨在四槽内的下标（重复槽位一并返回）。
fn bone_slots(slots: &Slots, bone: u32) -> Vec<usize> {
    (0..4).filter(|&i| slots.0[i] == bone).collect()
}

/// 把四槽缩放到总和 1，余量补给最大槽，避免长序列涂抹累计漂移。
fn normalize(slots: &mut Slots) {
    let total: f32 = slots.1.iter().sum();
    if total <= 0.0 || !total.is_finite() {
        slots.1 = [0.0; 4];
        return;
    }
    for weight in slots.1.iter_mut() {
        *weight /= total;
    }
    let residue = 1.0 - slots.1.iter().sum::<f32>();
    let top = (0..4)
        .max_by(|a, b| slots.1[*a].total_cmp(&slots.1[*b]))
        .unwrap_or(0);
    slots.1[top] = (slots.1[top] + residue).clamp(0.0, 1.0);
}

/// 单顶点的一次笔刷写入；返回 `Some((改动前, 改动后))` 表示权重真的变了。
fn apply_vertex(
    slots: &mut Slots,
    bone: u32,
    factor: f32,
    mode: BrushMode,
    out: &mut BrushOutcome,
) -> Option<(Slots, Slots)> {
    let before = *slots;
    let mut mine = bone_slots(slots, bone);
    let current: f32 = mine.iter().map(|&i| slots.1[i]).sum();
    if mine.is_empty() {
        if mode == BrushMode::Clear {
            // 这根骨本来就不影响该顶点，清除是空操作。
            return None;
        }
        // 目标骨不在四槽里：先找空槽，再考虑顶掉最小的影响骨。
        let slot = (0..4)
            .find(|&i| slots.1[i] <= 1e-6)
            .or_else(|| {
                let smallest = (0..4)
                    .min_by(|a, b| slots.1[*a].total_cmp(&slots.1[*b]))
                    .unwrap_or(0);
                // 影响不超过既有最小槽时挤不进去，宁可不动数据。
                (factor > slots.1[smallest]).then_some(smallest)
            });
        let Some(slot) = slot else {
            out.no_slot += 1;
            return None;
        };
        slots.0[slot] = bone;
        slots.1[slot] = 0.0;
        mine.push(slot);
    }
    let others_total = 1.0 - current;
    match mode {
        BrushMode::Paint => {
            // 向 1.0 推进 factor 比例：factor=1 拉满，小值走一小步。
            let increase = (1.0 - current) * factor;
            if increase <= 0.0 {
                return None;
            }
            let keep = if others_total > 1e-6 {
                ((others_total - increase) / others_total).max(0.0)
            } else {
                0.0
            };
            for (i, weight) in slots.1.iter_mut().enumerate() {
                if !mine.contains(&i) {
                    *weight *= keep;
                }
            }
            let share = increase / mine.len() as f32;
            for &i in &mine {
                slots.1[i] += share;
            }
        }
        BrushMode::Clear => {
            if only_bone(slots, bone) {
                // 没有别的骨可以接管：保留权重，交给界面提示。
                out.locked += 1;
                return None;
            }
            let drop = current * factor;
            if drop <= 0.0 {
                return None;
            }
            let boost = drop / others_total.max(1e-6);
            for (i, weight) in slots.1.iter_mut().enumerate() {
                if mine.contains(&i) {
                    *weight = (current - drop) / mine.len() as f32;
                } else {
                    *weight += *weight * boost;
                }
            }
        }
    }
    normalize(slots);
    if *slots == before {
        return None;
    }
    out.changed += 1;
    Some((before, *slots))
}

/// 笔刷内核：在已投影的屏幕坐标上修改槽位。
///
/// `screen` 为参考帧像素，`depth` 为视线深度（越小越近）。`anchor` 是允许的最深
/// 边界，超出 `anchor + slab` 的顶点跳过；传 `f32::INFINITY` 表示不限深度。
pub fn apply_stroke(
    screen: &[[f32; 2]],
    depth: &[f32],
    slots: &mut [Slots],
    brush: &Brush,
    mode: BrushMode,
    anchor: f32,
    slab: f32,
    changed: &mut Vec<WeightChange>,
) -> BrushOutcome {
    let mut out = BrushOutcome::default();
    let Some(brush) = brush.normalized() else {
        return out;
    };
    if screen.len() != depth.len() || screen.len() != slots.len() {
        return out;
    }
    let limit = anchor + slab.abs();
    for (index, at) in screen.iter().enumerate() {
        if !depth[index].is_finite() {
            continue;
        }
        let distance = brush.distance(*at);
        if distance > brush.radius {
            continue;
        }
        // 笔尖必须落在主体表面上；超出锚点深度层的背面顶点跳过，避免刷穿两层。
        if depth[index] > limit {
            continue;
        }
        out.covered += 1;
        let factor = brush.shape(distance) * brush.strength;
        if factor <= 0.0 {
            continue;
        }
        if let Some((before, after)) = apply_vertex(&mut slots[index], brush.bone, factor, mode, &mut out) {
            changed.push((index, before, after));
        }
    }
    out
}

/// 静止位置 + 当前槽位 → 参考帧像素与视线深度。
///
/// `rest` 必须已经叠加形态键位移（渲染层用 morph runtime 提供），这样涂抹时看到的
/// 表面和刷到的顶点是同一层。相机背面的顶点投影出来会左右翻转，若直接参与命中
/// 就会「从脸前刷到后脑勺」，所以 `w <= 0` 的点深度记为无穷并整体跳过。
pub fn project(
    rest: &[Vec3],
    slots: &[Slots],
    joints: &[Mat4],
    view_projection: Mat4,
    size: [f32; 2],
) -> (Vec<[f32; 2]>, Vec<f32>) {
    let mut screen = Vec::with_capacity(rest.len());
    let mut depth = Vec::with_capacity(rest.len());
    for (position, row) in rest.iter().zip(slots) {
        let p = scene(posed(*position, row, joints));
        let clip = view_projection * Vec4::new(p.x, p.y, p.z, 1.0);
        if clip.w <= 0.0 || !clip.w.is_finite() {
            screen.push([f32::NEG_INFINITY, f32::NEG_INFINITY]);
            depth.push(f32::INFINITY);
            continue;
        }
        let ndc = clip.truncate() / clip.w;
        // 与 camera::project_to_screen_size 一致的 NDC→像素映射。
        screen.push([
            (ndc.x * 0.5 + 0.5) * size[0],
            (1.0 - (ndc.y * 0.5 + 0.5)) * size[1],
        ]);
        depth.push(ndc.z);
    }
    (screen, depth)
}

/// 投影 + 取最近表面锚点 + 涂抹，一步到位。返回统计与被修改顶点的 undo 增量。
pub fn stroke_on_surface(
    rest: &[Vec3],
    slots: &mut [Slots],
    joints: &[Mat4],
    view_projection: Mat4,
    size: [f32; 2],
    brush: &Brush,
    mode: BrushMode,
    slab: f32,
    changed: &mut Vec<WeightChange>,
) -> BrushOutcome {
    stroke_visible(rest, slots, joints, view_projection, size, brush, mode, slab, changed, |_| true)
}

/// Exclude hidden vertices before both depth anchoring and stroke application.
#[allow(clippy::too_many_arguments)]
pub fn stroke_visible(
    rest: &[Vec3], slots: &mut [Slots], joints: &[Mat4], view_projection: Mat4,
    size: [f32; 2], brush: &Brush, mode: BrushMode, slab: f32,
    changed: &mut Vec<WeightChange>, visible: impl Fn(usize) -> bool,
) -> BrushOutcome {
    let Some(brush) = brush.normalized() else { return BrushOutcome::default() };
    let (mut screen, mut depth) = project(rest, slots, joints, view_projection, size);
    for (i, point) in screen.iter_mut().enumerate() {
        if !visible(i) {
            *point = [f32::INFINITY; 2];
            depth[i] = f32::INFINITY;
        }
    }
    // 锚点 = 笔刷范围内最近的顶点深度；同时要求它在笔刷圆内（光标下确有表面）。
    let anchor = (0..screen.len())
        .filter(|&i| brush.distance(screen[i]) <= brush.radius && depth[i].is_finite())
        .fold(f32::INFINITY, |best, i| best.min(depth[i]));
    let mut out = apply_stroke(&screen, &depth, slots, &brush, mode, anchor, slab, changed);
    out.hit = anchor.is_finite();
    if !out.hit {
        // 光标下没有主体顶点：apply_stroke 的 anchor 为 INF 时已不会改任何槽位。
        return BrushOutcome::default();
    }
    out
}

/// 撤销/重做：按增量写回槽位，返回真正被改动的条目（用于 GPU 上传）。
///
/// `undo=true` 写回改动前的值，`undo=false` 写回改动后的值。
#[must_use]
pub fn restore(
    slots: &mut [Slots],
    changes: &[(usize, Slots, Slots)],
    undo: bool,
) -> Vec<(usize, Slots)> {
    let mut applied = Vec::new();
    for &(index, before, after) in changes {
        let wanted = if undo { before } else { after };
        if let Some(row) = slots.get_mut(index)
            && *row != wanted
        {
            *row = wanted;
            applied.push((index, wanted));
        }
    }
    applied
}

/// 清除当前骨骼在**整个模型**上的权重：其余影响按比例接管。
///
/// 只受当前骨骼控制的顶点按确认口径保留并计入 `locked`，不会产生总权重为 0 的点。
/// 改动以 undo 增量写入 `changes`。
pub fn clear_bone(slots: &mut [Slots], bone: u32, changes: &mut Vec<WeightChange>) -> BrushOutcome {
    let mut out = BrushOutcome::default();
    for (index, row) in slots.iter_mut().enumerate() {
        if bone_slots(row, bone).is_empty() {
            continue;
        }
        out.covered += 1;
        if let Some((before, after)) = apply_vertex(row, bone, 1.0, BrushMode::Clear, &mut out) {
            changes.push((index, before, after));
        }
    }
    out.hit = out.covered > 0;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots(ids: [u32; 4], weights: [f32; 4]) -> Slots {
        (ids, weights)
    }

    #[test]
    fn region_mask_excludes_hidden_vertices_from_paint_and_erase() {
        let original = slots([0, 1, 0, 0], [0.5, 0.5, 0., 0.]);
        for mode in [BrushMode::Paint, BrushMode::Clear] {
            let mut rows = [original; 2];
            let mut changes = Vec::new();
            let out = stroke_visible(
                &[Vec3::ZERO; 2], &mut rows, &[Mat4::IDENTITY; 2], Mat4::IDENTITY,
                [100., 100.], &brush(1, [50., 50.], 20., 0.5, 0.), mode,
                0.01, &mut changes, |i| i == 1,
            );
            assert!(out.hit);
            assert_eq!(rows[0], original);
            assert_ne!(rows[1], original);
            assert_eq!(changes.len(), 1);
        }
    }

    fn total(row: &Slots) -> f32 {
        row.1.iter().sum::<f32>()
    }

    fn brush(bone: u32, center: [f32; 2], radius: f32, strength: f32, falloff: f32) -> Brush {
        Brush {
            bone,
            center,
            radius,
            strength,
            falloff,
            aspect: 1.0,
        }
    }

    #[test]
    fn paint_pushes_target_bone_and_rescales_the_rest() {
        let screen = vec![[0., 0.]];
        let depth = vec![0.5];
        let mut rows = vec![slots([2, 5, 0, 0], [0.7, 0.3, 0., 0.])];
        let mut changed = Vec::<WeightChange>::new();
        let out = apply_stroke(
            &screen,
            &depth,
            &mut rows,
            &brush(2, [0., 0.], 20., 1., 0.),
            BrushMode::Paint,
            0.5,
            1e9,
            &mut changed,
        );
        assert_eq!((out.changed, out.covered, changed.len()), (1usize, 1usize, 1));
        assert_eq!(changed[0].0, 0);
        assert_eq!(changed[0].1, slots([2, 5, 0, 0], [0.7, 0.3, 0., 0.]));
        assert!(total(&rows[0]) - 1.0 < 1e-5, "{:?}", rows[0]);
        assert!(rows[0].1[0] > 0.99 && rows[0].1[1] < 0.01, "{:?}", rows[0]);
    }

    #[test]
    fn strength_and_falloff_scale_the_step() {
        let rows = vec![slots([2, 5, 0, 0], [0.5, 0.5, 0., 0.])];
        let screen = vec![[0., 0.]];
        let depth = vec![0.];
        let flat = brush(2, [0., 0.], 40., 0.5, 0.);
        assert!(flat.shape(0.) > flat.shape(39.), "中心必须比边缘强");
        let mut weak_only = rows.clone();
        let mut strong_only = rows.clone();
        apply_stroke(&screen, &depth, &mut weak_only, &Brush { strength: 0.1, ..flat }, BrushMode::Paint, 0., 1e9, &mut Vec::<WeightChange>::new());
        apply_stroke(&screen, &depth, &mut strong_only, &Brush { strength: 0.9, ..flat }, BrushMode::Paint, 0., 1e9, &mut Vec::<WeightChange>::new());
        assert!(weak_only[0].1[0] < strong_only[0].1[0], "{weak_only:?} {strong_only:?}");
        assert!(total(&weak_only[0]) - 1.0 < 1e-5 && total(&strong_only[0]) - 1.0 < 1e-5);
        // 衰减拉到 1 之后，同一点必须比平刷更集中在笔尖。
        let sharp = Brush { falloff: 1., ..flat };
        assert!(sharp.shape(20.) < flat.shape(20.));
    }

    #[test]
    fn clear_hands_weight_over_to_the_other_bones() {
        let screen = vec![[0., 0.]];
        let depth = vec![0.];
        let mut rows = vec![slots([2, 5, 7, 0], [0.6, 0.3, 0.1, 0.])];
        let out = apply_stroke(&screen, &depth, &mut rows, &brush(2, [0., 0.], 10., 1., 0.), BrushMode::Clear, 0., 1e9, &mut Vec::<WeightChange>::new());
        assert_eq!((out.changed, out.locked), (1, 0));
        assert!(rows[0].1[0] < 1e-5, "{:?}", rows[0]);
        assert!((rows[0].1[1] - 0.75).abs() < 1e-5, "0.3 与 0.1 应按比例接管: {:?}", rows[0]);
        assert!(total(&rows[0]) - 1.0 < 1e-5);
    }

    #[test]
    fn clear_keeps_a_vertex_the_bone_alone_controls() {
        let screen = vec![[0., 0.]];
        let depth = vec![0.];
        let mut rows = vec![slots([2, 0, 0, 0], [1., 0., 0., 0.])];
        let out = apply_stroke(&screen, &depth, &mut rows, &brush(2, [0., 0.], 10., 1., 0.), BrushMode::Clear, 0., 1e9, &mut Vec::<WeightChange>::new());
        assert_eq!((out.changed, out.locked), (0, 1));
        assert_eq!(rows[0].1[0], 1.0);
        assert!(total(&rows[0]) - 1.0 < 1e-5);
    }

    #[test]
    fn painting_a_new_bone_evicts_the_smallest_influence() {
        let screen = vec![[0., 0.]];
        let depth = vec![0.];
        let mut rows = vec![slots([1, 2, 3, 4], [0.4, 0.35, 0.2, 0.05])];
        let out = apply_stroke(&screen, &depth, &mut rows, &brush(9, [0., 0.], 10., 1., 0.), BrushMode::Paint, 0., 1e9, &mut Vec::<WeightChange>::new());
        assert_eq!(out.changed, 1);
        assert!(rows[0].0.contains(&9), "新骨要拿到最小的那个槽: {:?}", rows[0]);
        assert!(total(&rows[0]) - 1.0 < 1e-5);

        // 空槽优先：有权重为 0 的槽时不动已有影响骨。
        let mut rows = vec![slots([1, 2, 3, 0], [0.4, 0.35, 0.25, 0.])];
        apply_stroke(&screen, &depth, &mut rows, &brush(9, [0., 0.], 10., 1., 0.), BrushMode::Paint, 0., 1e9, &mut Vec::<WeightChange>::new());
        assert_eq!(rows[0].0, [1, 2, 3, 9], "应复用空槽: {:?}", rows[0]);

        // 影响太小时挤不进去，宁可不动数据。
        let mut rows = vec![slots([1, 2, 3, 4], [0.25, 0.25, 0.25, 0.25])];
        let out = apply_stroke(&screen, &depth, &mut rows, &brush(9, [0., 0.], 10., 0.05, 0.), BrushMode::Paint, 0., 1e9, &mut Vec::<WeightChange>::new());
        assert_eq!((out.changed, out.no_slot), (0, 1), "挤不进四槽时不改权重: {rows:?}");
        assert_eq!(rows[0], slots([1, 2, 3, 4], [0.25, 0.25, 0.25, 0.25]));
    }

    #[test]
    fn depth_gate_keeps_the_back_layer_untouched() {
        let screen = vec![[0., 0.], [0., 0.]];
        let depth = vec![0.30, 0.80];
        let mut rows = vec![
            slots([2, 5, 0, 0], [0.2, 0.8, 0., 0.]),
            slots([2, 5, 0, 0], [0.2, 0.8, 0., 0.]),
        ];
        let out = apply_stroke(&screen, &depth, &mut rows, &brush(2, [0., 0.], 10., 1., 0.), BrushMode::Paint, 0.30, 0.1, &mut Vec::<WeightChange>::new());
        assert_eq!(out.changed, 1, "只刷前层: {rows:?}");
        assert!(rows[0].1[0] > rows[1].1[0]);
    }

    #[test]
    fn nothing_happens_outside_the_radius_or_with_bad_parameters() {
        let screen = vec![[100., 0.]];
        let depth = vec![0.];
        let base = slots([2, 5, 0, 0], [0.5, 0.5, 0., 0.]);
        let mut rows = vec![base];
        let mut changed = Vec::<WeightChange>::new();
        let out = apply_stroke(&screen, &depth, &mut rows, &brush(2, [0., 0.], 10., 1., 0.), BrushMode::Paint, 0., 1e9, &mut changed);
        assert_eq!((out.changed, out.covered, changed.len()), (0, 0, 0));
        assert_eq!(rows[0], base);
        // 非法参数一律拒绝，且不改数据。
        for bad in [
            brush(2, [0., 0.], 0., 1., 0.),
            brush(2, [0., 0.], f32::NAN, 1., 0.),
            brush(2, [0., 0.], 10., 0., 0.),
            brush(2, [0., 0.], 10., f32::NAN, 0.),
            brush(2, [f32::INFINITY, 0.], 10., 1., 0.),
        ] {
            let out = apply_stroke(&screen, &depth, &mut rows, &bad, BrushMode::Paint, 0., 1e9, &mut changed);
            assert_eq!(out, BrushOutcome::default(), "{bad:?}");
            assert_eq!(rows[0], base);
        }
        // 长度不一致时不动数据。
        let out = apply_stroke(&screen, &depth[..0], &mut rows, &brush(2, [0., 0.], 10., 1., 0.), BrushMode::Paint, 0., 1e9, &mut changed);
        assert_eq!(out.changed, 0);
    }

    #[test]
    fn aspect_keeps_the_hit_region_a_screen_circle() {
        // 面板比参考帧宽：横向距离按宽高比还原后，命中边界在参考帧里是
        // 半轴 (radius / aspect, radius) 的椭圆，落到面板上仍是圆。
        let radius = 30.0_f32;
        let brush = Brush {
            bone: 2,
            center: [100., 100.],
            radius,
            strength: 1.,
            falloff: 0.,
            aspect: 2.,
        };
        let edge = brush.distance([100. + radius / 2.0, 100.]);
        assert!((edge - radius).abs() < 1e-4, "横向边界: {edge}");
        let outside = brush.distance([100. + radius / 2.0 * 1.01, 100.]);
        assert!(outside > radius, "横向出界: {outside}");
        let vertical = brush.distance([100., 100. + radius]);
        assert!(
            (vertical - radius).abs() < 1e-4,
            "纵向边界不受宽高比影响: {vertical}"
        );
        // 宽高比为 1（正方形面板）时与旧的各向同性判定一致。
        let square = Brush {
            aspect: 1.0,
            ..brush
        };
        assert!((square.distance([130., 100.]) - 30.0).abs() < 1e-4);
    }

    #[test]
    fn clear_bone_covers_every_vertex_and_keeps_solo_control() {
        let mut rows = vec![
            slots([2, 5, 7, 0], [0.6, 0.3, 0.1, 0.]),
            slots([2, 0, 0, 0], [1., 0., 0., 0.]),
            slots([5, 7, 0, 0], [0.5, 0.5, 0., 0.]),
        ];
        let mut changes = Vec::new();
        let out = clear_bone(&mut rows, 2, &mut changes);
        assert_eq!((out.covered, out.changed, out.locked, out.hit), (2, 1, 1, true));
        assert!(rows[0].1[0] < 1e-5);
        assert_eq!(rows[1].1[0], 1.0);
        assert_eq!(rows[2], slots([5, 7, 0, 0], [0.5, 0.5, 0., 0.]));
        for row in &rows {
            assert!(total(row) - 1.0 < 1e-5);
        }
        // 再清一次不再产生新变化，撤销历史不会越积越多。
        assert_eq!(clear_bone(&mut rows, 2, &mut Vec::new()).changed, 0);
    }

    /// 一个面向 +Z 的单位正方形网格，中心在原点。
    fn plane(size: u32) -> (Vec<Vec3>, Vec<Slots>) {
        let mut rest = Vec::new();
        let mut rows = Vec::new();
        for y in 0..=size {
            for x in 0..=size {
                let u = x as f32 / size as f32 - 0.5;
                let v = y as f32 / size as f32 - 0.5;
                rest.push(Vec3::new(u, v, 0.));
                rows.push(slots([2, 5, 0, 0], [0.2, 0.8, 0., 0.]));
            }
        }
        (rest, rows)
    }

    #[test]
    fn stroke_on_surface_hits_only_the_visible_layer() {
        let (rest, mut rows) = plane(4);
        let joints = vec![Mat4::IDENTITY; 6];
        let camera = Mat4::IDENTITY;
        let brush_def = brush(2, [320., 320.], 120., 1., 0.);
        let mut changed = Vec::<WeightChange>::new();
        let out = stroke_on_surface(
            &rest,
            &mut rows,
            &joints,
            camera,
            [640., 640.],
            &brush_def,
            BrushMode::Paint,
            1e9,
            &mut changed,
        );
        assert!(out.hit, "正对平面应命中表面");
        assert!(out.changed > 0 && out.covered > 0, "{out:?}");
        for row in &rows {
            assert!(total(row) - 1.0 < 1e-4, "{row:?}");
        }
        // 圆心落在投影范围之外：没有表面可命中，整笔不生效。
        let (rest, mut rows) = plane(4);
        let before = rows.clone();
        let out = stroke_on_surface(
            &rest,
            &mut rows,
            &joints,
            camera,
            [640., 640.],
            &brush(2, [4000., 4000.], 10., 1., 0.),
            BrushMode::Paint,
            1e9,
            &mut Vec::<WeightChange>::new(),
        );
        assert_eq!(out, BrushOutcome::default(), "光标悬空不涂抹");
        assert_eq!(rows, before);
    }

    #[test]
    fn project_maps_center_to_screen_center() {
        let rest = vec![Vec3::ZERO];
        let rows = vec![slots([2, 0, 0, 0], [1., 0., 0., 0.])];
        let joints = vec![Mat4::IDENTITY];
        // 正交相机：视锥 [-1,1]，原点在屏幕正中。
        let vp = Mat4::orthographic_rh(-1., 1., -1., 1., 0.01, 10.);
        let (screen, depth) = project(&rest, &rows, &joints, vp, [640., 640.]);
        assert!((screen[0][0] - 320.).abs() < 1.0 && (screen[0][1] - 320.).abs() < 1.0, "{screen:?}");
        assert!(depth[0].is_finite(), "{depth:?}");
    }

    #[test]
    fn vertices_behind_the_camera_never_get_painted() {
        // 透视相机在原点朝 -Z 看：z=+2 的点在相机背后，投影会翻转，必须整体跳过。
        let vp = Mat4::perspective_rh(std::f32::consts::FRAC_PI_4, 1.0, 0.01, 100.);
        // SHA 空间里 -Y 是前方（scene z = -SHA y）：y=+2 → 相机前，y=-2 → 相机后。
        let front = vec![Vec3::new(0., 2., 0.), Vec3::new(0., -2., 0.)];
        let mut rows = vec![
            slots([2, 5, 0, 0], [0.2, 0.8, 0., 0.]),
            slots([2, 5, 0, 0], [0.2, 0.8, 0., 0.]),
        ];
        let joints = vec![Mat4::IDENTITY; 6];
        let (screen, depth) = project(&front, &rows, &joints, vp, [640., 640.]);
        assert!(depth[0].is_finite() && depth[1] == f32::INFINITY, "{depth:?}");
        assert!(screen[1][0].is_infinite(), "背面顶点不得参与命中");
        let out = stroke_on_surface(
            &front,
            &mut rows,
            &joints,
            vp,
            [640., 640.],
            &brush(2, [320., 320.], 300., 1., 0.),
            BrushMode::Paint,
            1e9,
            &mut Vec::<WeightChange>::new(),
        );
        assert!(out.hit && out.changed >= 1);
        assert!(rows[1].1[0] < 0.21, "相机背后的顶点不应被刷: {:?}", rows[1]);
    }

    #[test]
    fn posed_uses_lbs_and_falls_back_on_unweighted_rows() {
        let joints = vec![
            Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2),
            Mat4::IDENTITY,
        ];
        // 全 0 权重（异常数据）时退回静止位置，不产生 NaN。
        let p = posed(Vec3::X, &slots([0, 1, 0, 0], [0., 0., 0., 0.]), &joints);
        assert_eq!(p, Vec3::X);
        let p = posed(Vec3::X, &slots([0, 0, 0, 0], [1., 0., 0., 0.]), &joints);
        assert!((p - Vec3::Y).length() < 1e-5, "{p}");
        // 越界关节索引被忽略，不会 panic。
        let p = posed(Vec3::X, &slots([9, 1, 0, 0], [0.5, 0.5, 0., 0.]), &joints);
        assert!(p.is_finite(), "{p}");
    }

    #[test]
    fn totals_stay_one_across_a_long_stroke() {
        let (rest, mut rows) = plane(6);
        let joints = vec![Mat4::IDENTITY; 6];
        let vp = Mat4::orthographic_rh(-0.6, 0.6, -0.6, 0.6, 0.01, 10.);
        let brush_def = brush(2, [320., 320.], 200., 0.35, 0.4);
        for _ in 0..40 {
            stroke_on_surface(&rest, &mut rows, &joints, vp, [640., 640.], &brush_def, BrushMode::Paint, 1e9, &mut Vec::<WeightChange>::new());
            for row in &rows {
                assert!(total(row) - 1.0 < 1e-4, "{row:?}");
                assert!(row.1.iter().all(|w| *w >= 0.0 && w.is_finite()));
            }
            stroke_on_surface(&rest, &mut rows, &joints, vp, [640., 640.], &brush_def, BrushMode::Clear, 1e9, &mut Vec::<WeightChange>::new());
            for row in &rows {
                assert!(total(row) - 1.0 < 1e-4, "{row:?}");
            }
        }
    }
}
