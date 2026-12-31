//! 视口权重涂抹的渲染侧：按当前投影计算笔刷，只回写顶点的 joints/weights。
//!
//! 涂抹不改几何、UV、贴图与形态键：GPU 顶点缓冲里只重写 `[52, 84)` 这 32 字节
//! （`loader::Vertex` 的 `joints` + `weights`，`repr(C)` 下连续，stride 92）。
//!
//! 热图不需要额外上传：`character.wgsl` 的 `weight_heat` 直接读顶点自带的
//! `joint_weights`，所以一次槽位回写同时驱动常规着色、权重热图与 Ctrl 点选。
//! 投影/衰减/归一化的纯数学在 `model_core::skinning::brush`，与 UI 共用同一实现。

use super::*;
use crate::service::Slots;
use model_core::skinning::brush::{self, BrushMode};

/// `Vertex::joints` 的字节起点（`weights` 紧随其后，两者连续）。
const SLOTS_OFFSET: usize = std::mem::offset_of!(Vertex, joints);
/// joints([u32; 4]) + weights([f32; 4]) = 32 字节。
const SLOTS_BYTES: usize = 32;
/// 笔刷圆圈的线段段数。
const RING_SEGMENTS: usize = 48;

/// 笔刷圆圈在 NDC 里的半径（横、纵）。
///
/// 参考帧（1280×1280）会被面板拉伸，横向半径除以面板宽高比后，落到面板上
/// 才是圆。传入的半径是参考帧的纵向半径。
fn ring_ndc_radius(radius: f32, aspect: f32) -> [f32; 2] {
    let aspect = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        1.0
    };
    [
        radius * 2.0 / WIDTH as f32 / aspect,
        radius * 2.0 / HEIGHT as f32,
    ]
}

/// 暂存区紧密排列，目标区必须按完整 Vertex 跨步，不能覆盖 part_id 或下一顶点的位置。
fn slot_copy(row: usize, gpu: usize) -> (u64, u64, u64) {
    (
        (row * SLOTS_BYTES) as u64,
        (gpu * std::mem::size_of::<Vertex>() + SLOTS_OFFSET) as u64,
        SLOTS_BYTES as u64,
    )
}

fn pack_slots(slots: Slots) -> [u8; SLOTS_BYTES] {
    let mut block = [0; SLOTS_BYTES];
    block[..16].copy_from_slice(bytemuck::cast_slice(&slots.0));
    block[16..].copy_from_slice(bytemuck::cast_slice(&slots.1));
    block
}

impl GpuRenderer {
    /// body 顶点序号 → GPU 顶点缓冲下标。
    ///
    /// `body_slots` 按 `parts` 里的 body 部件顺序拼接，而形态键 CSR 与顶点缓冲都按
    /// GPU 下标索引，两者在多 body 部件时必须显式换算，不能假设相等。
    fn body_gpu_index(&self, body: usize) -> Option<usize> {
        let mut base = 0;
        for part in self.parts().iter().filter(|part| part.is_body) {
            if body < base + part.vertex_count {
                return Some(part.vertex_start + (body - base));
            }
            base += part.vertex_count;
        }
        None
    }

    /// 主体顶点的静止位置（已叠加形态键位移），涂抹的投影与命中都以此为准。
    ///
    /// 直接用 `body_mesh.positions` 会忽略形态键：闭眼等状态下看到的表面和刷到的
    /// 顶点不是同一层。这里复用 `inspection::position` 的 CSR 位置通道，与 Ctrl 点选同源。
    fn body_rest_positions(&self) -> Vec<Vec3> {
        let joints = self.morph_weights().to_vec();
        (0..self.body_slots.len())
            .map(|body| {
                let gpu = self.body_gpu_index(body).unwrap_or(body);
                let mut p = self
                    .body_mesh
                    .positions
                    .get(body)
                    .copied()
                    .unwrap_or(Vec3::ZERO);
                if let Some(m) = self.morph_runtime.as_ref()
                    && let Some(span) = m.offsets.get(gpu..=gpu + 1)
                {
                    for &[x, y, z, id] in &m.entries[span[0] as usize..span[1] as usize] {
                        if id < 256.
                            && let Some(&w) = joints.get(id as usize)
                        {
                            p += Vec3::new(x, y, z) * w;
                        }
                    }
                }
                p
            })
            .collect()
    }

    /// 把修改过的槽位写回 GPU，并让姿态/热图缓存失效以便下一帧重传。
    ///
    /// `touched` 为按 body 下标（升序去重后）真正变化的顶点。
    fn upload_brush_slots(&mut self, touched: &[usize]) {
        if touched.is_empty() {
            return;
        }
        use wgpu::util::DeviceExt;
        let mut indices = Vec::with_capacity(touched.len());
        let mut blocks = Vec::with_capacity(touched.len());
        for &body in touched {
            if let Some(gpu) = self.body_gpu_index(body) {
                self.full_skin
                    .sync(&self.queue, body, gpu, self.body_slots[body]);
                indices.push(gpu);
                blocks.push(pack_slots(self.body_slots[body]));
            }
        }
        if blocks.is_empty() {
            return;
        }
        let staging = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("weight brush slots"),
                contents: bytemuck::cast_slice(&blocks),
                usage: wgpu::BufferUsages::COPY_SRC,
            });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        for (row, gpu) in indices.into_iter().enumerate() {
            let (src, dst, len) = slot_copy(row, gpu);
            encoder.copy_buffer_to_buffer(&staging, src, &self.vertex_buffer, dst, len);
        }
        self.queue.submit([encoder.finish()]);
        // 顶点上的权重变了：关节矩阵、热图 uniform 都要重传，缓存必须作废。
        self.cached_pose = None;
        self.cached_weight_heat = None;
    }

    /// 一次笔刷事件（涂抹或擦除）：投影 → 命中表面 → 改槽位 → 回写 GPU。
    ///
    /// 同时返回统计与变更明细，UI 用明细建撤销增量。
    pub(crate) fn apply_weight_brush(
        &mut self,
        bone: u32,
        center: [f32; 2],
        radius: f32,
        strength: f32,
        falloff: f32,
        erase: bool,
        camera: CameraState,
        pose: &PoseState,
        aspect: f32,
    ) -> (brush::BrushOutcome, Vec<brush::WeightChange>) {
        if self.body_slots.is_empty() {
            return (brush::BrushOutcome::default(), Vec::new());
        }
        let view_projection =
            compute_view_projection_aspect(camera, self.center, self.radius, aspect);
        let joints = model_core::pose::compute_joint_matrices(&self.rig_bind, pose);
        let palette = JointsUniform::for_pose(&self.rig_bind, &joints);
        let mut posed = self.body_rest_positions();
        for (body, (p, &row)) in posed.iter_mut().zip(&self.body_slots).enumerate() {
            *p = if let Some(full) = self.full_skin.row(body, row) {
                palette.position(*p, full.iter().copied())
            } else {
                palette.position(
                    *p,
                    row.0.into_iter().zip(row.1).map(|(i, w)| (i as usize, w)),
                )
            };
        }
        let brush_def = brush::Brush {
            bone,
            center,
            radius,
            strength,
            falloff,
            // 面板宽高比：命中判定按屏幕圆做，横向距离先按它还原。
            aspect,
        };
        let mode = if erase {
            BrushMode::Clear
        } else {
            BrushMode::Paint
        };
        let mut changes = Vec::new();
        let hidden = self.region_masks[0];
        let bits = &self.region_bits;
        let outcome = brush::stroke_visible(
            &posed,
            &mut self.body_slots,
            &[], // Positions already include morphs and skinning.
            view_projection,
            [self.width as f32, self.height as f32],
            &brush_def,
            mode,
            // 深度容差：模型半径的 6%，只刷面朝镜头的一层，避免一笔刷穿前后两层。
            (self.radius * 0.06).max(1e-4),
            &mut changes,
            |i| bits.get(i).is_none_or(|bit| bit & hidden == 0),
        );
        let touched: Vec<usize> = changes.iter().map(|&(index, _, _)| index).collect();
        self.upload_brush_slots(&touched);
        (outcome, changes)
    }

    /// 清除当前骨骼在整副模型上的权重（作用范围已由 UI 确认）。
    pub(crate) fn clear_bone_weights(
        &mut self,
        bone: u32,
    ) -> (brush::BrushOutcome, Vec<brush::WeightChange>) {
        let mut changes = Vec::new();
        let outcome = brush::clear_bone(&mut self.body_slots, bone, &mut changes);
        let touched: Vec<usize> = changes.iter().map(|&(index, _, _)| index).collect();
        self.upload_brush_slots(&touched);
        (outcome, changes)
    }

    /// 撤销/重做：按增量写回槽位。`undo=true` 回到改动前，`false` 前进到改动后。
    ///
    /// 越界下标由 `brush::restore` 忽略（换过模型时 UI 已清空历史）。
    pub(crate) fn restore_weight_changes(&mut self, changes: &[brush::WeightChange], undo: bool) {
        let applied = brush::restore(&mut self.body_slots, changes, undo);
        let touched: Vec<usize> = applied.iter().map(|&(index, _)| index).collect();
        self.upload_brush_slots(&touched);
    }

    /// 笔刷圆圈：参考帧圆 → NDC，复用骨架叠加的 line 实例与 `gizmo_buffer`。
    ///
    /// 圆心与半径都按参考帧像素换算（与 `image_pixel`、笔刷命中同一口径），
    /// 映射沿用控制器叠加层的 `px_to_ndc` 约定（不额外加半像素），所以圆圈画在
    /// 哪里的顶点被刷到哪里。参考帧是正方形而面板按宽高比拉伸，横向半径要除以
    /// 宽高比，屏幕上的圆圈才是圆（与姿态控制器的 `push_ellipse` 同一口径）。
    fn brush_ring_instances(&self, cursor: crate::BrushCursor) -> Vec<OverlayInstance> {
        let crate::BrushCursor {
            center,
            radius,
            erase,
            valid,
            ready,
            active,
        } = cursor;
        let [radius_ndc_x, radius_ndc_y] = ring_ndc_radius(radius, self.aspect);
        let ndc_center = [
            center[0] / WIDTH as f32 * 2.0 - 1.0,
            1.0 - center[1] / HEIGHT as f32 * 2.0,
        ];
        // 视口数据语义色（UI 规范第 3 节例外，与主题无关）：涂抹蓝白、擦除暖橙。
        let color = if !valid || !ready {
            [0.62, 0.62, 0.62, 0.85]
        } else if erase {
            [1.0, 0.62, 0.28, 0.95]
        } else {
            [0.45, 0.86, 1.0, 0.98]
        };
        let mut out = Vec::with_capacity(RING_SEGMENTS);
        for i in 0..RING_SEGMENTS {
            if !valid && i % 2 == 1 {
                continue;
            }
            let a0 = (i as f32 / RING_SEGMENTS as f32) * std::f32::consts::TAU;
            let a1 = ((i + 1) as f32 / RING_SEGMENTS as f32) * std::f32::consts::TAU;
            out.push(OverlayInstance {
                p0: [
                    ndc_center[0] + a0.cos() * radius_ndc_x,
                    ndc_center[1] + a0.sin() * radius_ndc_y,
                ],
                p1: [
                    ndc_center[0] + a1.cos() * radius_ndc_x,
                    ndc_center[1] + a1.sin() * radius_ndc_y,
                ],
                color,
                occluded_color: color,
                // 形状 0 = 线段；depth = -1 让圆圈始终叠在模型上；线宽 1.2 参考像素。
                meta: [-1.0, if active { 2.6 } else { 1.2 }, 0.0, 0.0],
            });
        }
        out
    }

    /// 把笔刷圆圈写进 `gizmo_buffer`，返回要绘制的实例数（0 = 不画）。
    ///
    /// `brush_cursor` 由渲染循环按 UI 光标状态维护；圆圈复用 `gizmo_buffer`（与雕刻
    /// 标记同一条叠加通路，互斥：雕刻时不涂抹）。
    pub(crate) fn sync_brush_ring(&mut self) -> u32 {
        let Some(cursor) = self.brush_cursor.filter(|c| c.radius > 0.0) else {
            return 0;
        };
        let instances = self.brush_ring_instances(cursor);
        let capacity = crate::gizmo::GIZMO_INSTANCE_COUNT.max(RING_SEGMENTS);
        let count = instances.len().min(capacity);
        if count > 0 {
            self.queue.write_buffer(
                &self.gizmo_buffer,
                0,
                bytemuck::cast_slice(&instances[..count]),
            );
        }
        count as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertex_slot_block_layout_is_stable() {
        // joints(16) + weights(16) 必须连续落在 52..84，否则按段上传会越界改到别的字段。
        assert_eq!(SLOTS_OFFSET, 52);
        assert_eq!(SLOTS_BYTES, 32);
        assert_eq!(std::mem::size_of::<Vertex>(), 92);
    }

    #[test]
    fn adjacent_and_sparse_writes_preserve_all_non_weight_bytes() {
        let rows = vec![
            (0usize, ([1u32, 2, 3, 4], [0.1f32, 0.2, 0.3, 0.4])),
            (1, ([5, 6, 7, 8], [0.25, 0.25, 0.25, 0.25])),
            (4, ([9, 10, 11, 12], [1., 0., 0., 0.])),
        ];
        let packed: Vec<u8> = rows.iter().flat_map(|r| pack_slots(r.1)).collect();
        let mut vertices = [0xab; 5 * 92];
        for (i, &(gpu, _)) in rows.iter().enumerate() {
            let (src, dst, len) = slot_copy(i, gpu);
            vertices[dst as usize..(dst + len) as usize]
                .copy_from_slice(&packed[src as usize..(src + len) as usize]);
        }
        for (i, vertex) in vertices.chunks_exact(92).enumerate() {
            assert_eq!(&vertex[..52], &[0xab; 52]);
            assert_eq!(&vertex[84..], &[0xab; 8]);
            if let Some((_, slots)) = rows.iter().find(|r| r.0 == i) {
                assert_eq!(&vertex[52..68], bytemuck::cast_slice::<u32, u8>(&slots.0));
                assert_eq!(&vertex[68..84], bytemuck::cast_slice::<f32, u8>(&slots.1));
            } else {
                assert_eq!(vertex, &[0xab; 92]);
            }
        }
    }

    #[test]
    fn ring_is_a_circle_on_screen_after_the_panel_stretch() {
        // 参考帧是正方形并被面板拉伸：横向半径除以宽高比后，落到面板上才是圆，
        // 半径就是界面上的屏幕像素。
        let panel = [1400.0_f32, 700.0_f32];
        let aspect = panel[0] / panel[1];
        let screen_radius = 60.0_f32;
        let radius = screen_radius * WIDTH as f32 / panel[1];
        let center = [640.0_f32, 300.0_f32];
        let [r_x, r_y] = ring_ndc_radius(radius, aspect);
        let ndc = [
            center[0] / WIDTH as f32 * 2.0 - 1.0,
            1.0 - center[1] / HEIGHT as f32 * 2.0,
        ];
        let panel_center = [
            center[0] / WIDTH as f32 * panel[0],
            center[1] / HEIGHT as f32 * panel[1],
        ];
        for i in 0..RING_SEGMENTS {
            let a = (i as f32 / RING_SEGMENTS as f32) * std::f32::consts::TAU;
            let p = [ndc[0] + a.cos() * r_x, ndc[1] + a.sin() * r_y];
            let frame = [
                (p[0] + 1.0) * 0.5 * WIDTH as f32,
                (1.0 - p[1]) * 0.5 * HEIGHT as f32,
            ];
            let on_panel = [
                frame[0] / WIDTH as f32 * panel[0],
                frame[1] / HEIGHT as f32 * panel[1],
            ];
            let dx = on_panel[0] - panel_center[0];
            let dy = on_panel[1] - panel_center[1];
            let d = (dx * dx + dy * dy).sqrt();
            assert!(
                (d - screen_radius).abs() < 0.5,
                "seg {i}: {d} vs {screen_radius}"
            );
        }
    }
}
