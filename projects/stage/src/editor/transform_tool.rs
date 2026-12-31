//! 三轴变换事务：拖动开始记录初值，预览始终基于初值，确认只产生一条历史。

use anyhow::{Result, bail, ensure};
use glam::{Mat4, Quat, Vec3};

use crate::scene::{InstanceId, Scene, Transform, try_inverse};

/// 变换种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransformKind {
    Translate,
    Rotate,
    Scale,
}

/// 变换所在空间。缩放只在局部空间生效，传入世界空间会被拒绝。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransformSpace {
    World,
    Local,
}

/// 一次预览的增量，始终相对拖动开始时的初值。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransformDelta {
    /// 位移（米）。
    Translate(Vec3),
    /// 绕轴旋转，角度用度。
    Rotate { axis: Vec3, degrees: f32 },
    /// 各轴倍率。
    Scale(Vec3),
}

impl TransformDelta {
    pub fn kind(&self) -> TransformKind {
        match self {
            TransformDelta::Translate(_) => TransformKind::Translate,
            TransformDelta::Rotate { .. } => TransformKind::Rotate,
            TransformDelta::Scale(_) => TransformKind::Scale,
        }
    }
}

/// 一次进行中的拖动。
#[derive(Debug, Clone)]
pub struct DragState {
    pub id: InstanceId,
    pub kind: TransformKind,
    pub space: TransformSpace,
    /// 拖动开始时的局部变换。
    pub initial_local: Transform,
    /// 拖动开始时的世界矩阵。
    pub initial_world: Mat4,
    /// 拖动开始时父节点的世界矩阵。
    pub parent_world: Mat4,
    /// 拖动开始时的整场场景，用于取消与历史。
    pub before: Scene,
    /// 最近一次预览得到的局部变换。
    pub preview: Transform,
}

impl DragState {
    pub fn new(
        id: InstanceId,
        kind: TransformKind,
        space: TransformSpace,
        initial_local: Transform,
        initial_world: Mat4,
        parent_world: Mat4,
        before: Scene,
    ) -> Self {
        Self {
            id,
            kind,
            space,
            initial_local,
            initial_world,
            parent_world,
            before,
            preview: initial_local,
        }
    }

    /// 基于初值计算预览变换。
    ///
    /// 世界空间的平移与旋转先在世界矩阵上合成，再换回局部；
    /// 换回后无法用平移、旋转、缩放表达的矩阵直接拒绝。
    pub fn preview(&self, delta: &TransformDelta) -> Result<Transform> {
        ensure!(
            delta.kind() == self.kind,
            "预览增量与拖动种类不一致：拖动 {:?}，增量 {:?}",
            self.kind,
            delta.kind()
        );
        let local = match (delta, self.space) {
            (TransformDelta::Translate(offset), TransformSpace::World) => {
                let world = Mat4::from_translation(*offset) * self.initial_world;
                self.world_to_local(world)?
            }
            (TransformDelta::Translate(offset), TransformSpace::Local) => {
                // 局部空间的位移沿对象自身轴向：先按初值的缩放与旋转换算，再加到平移上。
                let local_offset =
                    self.initial_local.rotation * (self.initial_local.scale * *offset);
                self.initial_local
                    .with_translation(self.initial_local.translation + local_offset)
            }
            (TransformDelta::Rotate { axis, degrees }, TransformSpace::World) => {
                let pivot = self.initial_world.w_axis.truncate();
                let rotation = rotation_matrix(*axis, *degrees)?;
                let world = Mat4::from_translation(pivot)
                    * rotation
                    * Mat4::from_translation(-pivot)
                    * self.initial_world;
                self.world_to_local(world)?
            }
            (TransformDelta::Rotate { axis, degrees }, TransformSpace::Local) => {
                let rotation = Quat::from_axis_angle(normalized_axis(*axis)?, degrees.to_radians());
                self.initial_local
                    .with_rotation(self.initial_local.rotation * rotation)
            }
            (TransformDelta::Scale(factor), TransformSpace::Local) => self
                .initial_local
                .with_scale(self.initial_local.scale * *factor),
            (TransformDelta::Scale(_), TransformSpace::World) => {
                bail!("缩放只能在局部空间进行")
            }
        };
        local.validate()?;
        Ok(local.normalized())
    }

    fn world_to_local(&self, world: Mat4) -> Result<Transform> {
        let inverse = try_inverse(self.parent_world).map_err(|error| {
            anyhow::anyhow!("父节点世界矩阵不可逆，无法把世界结果换回局部：{error}")
        })?;
        Transform::from_matrix(inverse * world)
    }
}

fn normalized_axis(axis: Vec3) -> Result<Vec3> {
    ensure!(axis.is_finite(), "旋转轴含非有限值");
    let length = axis.length();
    ensure!(length > 1e-6, "旋转轴不能为零向量");
    Ok(axis / length)
}

fn rotation_matrix(axis: Vec3, degrees: f32) -> Result<Mat4> {
    ensure!(degrees.is_finite(), "旋转角度含非有限值");
    Ok(Mat4::from_quat(Quat::from_axis_angle(
        normalized_axis(axis)?,
        degrees.to_radians(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::instance;

    fn drag(space: TransformSpace) -> DragState {
        let initial = Transform::from_rotation_y(90.0).with_translation(Vec3::new(1.0, 0.0, 0.0));
        DragState::new(
            InstanceId::new("a").unwrap(),
            TransformKind::Translate,
            space,
            initial,
            initial.matrix(),
            Mat4::IDENTITY,
            Scene::new(),
        )
    }

    #[test]
    fn world_translation_converts_back_to_local() {
        let state = drag(TransformSpace::World);
        let preview = state
            .preview(&TransformDelta::Translate(Vec3::new(0.0, 0.0, 2.0)))
            .unwrap();
        assert!(
            (preview.translation - Vec3::new(1.0, 0.0, 2.0))
                .abs()
                .max_element()
                < 1e-5
        );
    }

    #[test]
    fn local_translation_follows_the_rotated_axes() {
        let state = drag(TransformSpace::Local);
        let preview = state
            .preview(&TransformDelta::Translate(Vec3::new(1.0, 0.0, 0.0)))
            .unwrap();
        // 绕 +Y 转 90° 后局部 +X 指向世界 -Z。
        let world = preview.matrix() * glam::Vec4::new(0.0, 0.0, 0.0, 1.0);
        assert!(
            (world.truncate() - Vec3::new(1.0, 0.0, -1.0))
                .abs()
                .max_element()
                < 1e-5
        );
    }

    #[test]
    fn mismatched_delta_and_world_scale_are_rejected() {
        let state = drag(TransformSpace::World);
        assert!(
            state
                .preview(&TransformDelta::Rotate {
                    axis: Vec3::Y,
                    degrees: 10.0
                })
                .is_err()
        );
        let mut scaling = drag(TransformSpace::World);
        scaling.kind = TransformKind::Scale;
        assert!(
            scaling
                .preview(&TransformDelta::Scale(Vec3::splat(2.0)))
                .is_err()
        );
    }

    #[test]
    fn world_rotation_keeps_the_pivot_fixed() {
        let mut state = drag(TransformSpace::World);
        state.kind = TransformKind::Rotate;
        let preview = state
            .preview(&TransformDelta::Rotate {
                axis: Vec3::Y,
                degrees: 90.0,
            })
            .unwrap();
        let pivot = (preview.matrix() * glam::Vec4::new(0.0, 0.0, 0.0, 1.0)).truncate();
        assert!((pivot - Vec3::new(1.0, 0.0, 0.0)).abs().max_element() < 1e-5);
    }

    #[test]
    fn unused_helper_stays_available_for_scene_fixtures() {
        let entry = instance("a", "chair", Transform::IDENTITY, None).unwrap();
        assert_eq!(entry.id.as_str(), "a");
    }
}
