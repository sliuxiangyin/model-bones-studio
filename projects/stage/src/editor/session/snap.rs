//! 摆放贴合会话逻辑（A62）：只改局部平移，不改变父子关系也不自动绑定。

use std::{collections::BTreeSet, sync::Arc};

use anyhow::{Result, ensure};
use glam::Mat4;

use crate::{
    scene::{AssetId, InstanceId},
    spatial::{SnapReport, SpatialIndex, plan_support},
};

use super::{CommandEffect, EditorSession, UNCHANGED};

impl EditorSession {
    pub(super) fn snap_to_support(&mut self, id: InstanceId) -> Result<CommandEffect> {
        self.ensure_unlocked(&id)?;
        let instance = self
            .scene
            .instance(&id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("实例 {} 不存在", id.as_str()))?;
        let snapshot = self.scene.snapshot()?;
        let geometry =
            |asset: &AssetId| self.assets.get(asset).map(|entry| Arc::clone(&entry.data));
        let index = SpatialIndex::build(&snapshot, self.spatial_revision, &geometry);
        let subtree: BTreeSet<InstanceId> = self.scene.subtree(&id).into_iter().collect();
        let parent_world = match &instance.parent {
            Some(parent) => self.scene.world_matrix(parent)?,
            None => Mat4::IDENTITY,
        };
        let world_before = self.scene.world_matrix(&id)?;
        let origin_before = world_before.w_axis.truncate();
        let local_before = instance.transform.translation;
        let plan = plan_support(&snapshot, &index, &subtree, parent_world, &geometry)?;

        let mut report = SnapReport {
            instance: id.clone(),
            supported: plan.supported,
            reason: plan.reason.clone(),
            bottom_sample_count: plan.bottom_sample_count,
            supported_sample_count: plan.supported_sample_count,
            unsupported_sample_count: plan.unsupported_sample_count,
            support: plan.support.clone(),
            bottom_min_y_before: plan.bottom_min_y_before,
            bottom_min_y_after: plan.bottom_min_y_after,
            support_y: plan.support_y,
            signed_distance_before: plan.signed_distance_before,
            signed_distance_after: plan.signed_distance_after,
            local_translation_before: local_before,
            local_translation_after: local_before,
            world_origin_before: origin_before,
            world_origin_after: origin_before,
            local_delta: if plan.supported {
                plan.local_delta
            } else {
                glam::Vec3::ZERO
            },
            world_delta: if plan.supported {
                plan.world_delta
            } else {
                glam::Vec3::ZERO
            },
        };

        if !plan.supported {
            self.last_snap = Some(report);
            return Ok(UNCHANGED);
        }
        // 接触面重建的 f32 浮点残差（真实餐桌上约 5 微米）不再生成历史，避免重复贴合产生空操作。
        const SNAP_CONTACT_TOLERANCE: f32 = 1e-5;
        if plan.world_delta.length() <= SNAP_CONTACT_TOLERANCE {
            report.local_delta = glam::Vec3::ZERO;
            report.world_delta = glam::Vec3::ZERO;
            report.local_translation_after = local_before;
            report.world_origin_after = origin_before;
            self.last_snap = Some(report);
            return Ok(UNCHANGED);
        }

        let mut transform = instance.transform;
        transform.translation += plan.local_delta;
        transform.validate()?;
        let before = self.scene.clone();
        self.scene.set_transform(&id, transform)?;
        let world_after = self.scene.world_matrix(&id)?;
        ensure!(
            world_after
                .to_cols_array()
                .iter()
                .all(|value| value.is_finite()),
            "贴合后的世界矩阵含非有限值"
        );
        report.local_translation_after = transform.translation;
        report.world_origin_after = world_after.w_axis.truncate();
        self.last_snap = Some(report);
        Ok(self.commit("贴合支撑", before))
    }
}
