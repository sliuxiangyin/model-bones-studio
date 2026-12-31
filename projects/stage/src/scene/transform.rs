//! 局部变换：平移、旋转、缩放，列向量约定下 world = parent_world * T * R * S。

use anyhow::{Result, bail, ensure};
use glam::{Mat4, Quat, Vec3};

/// 局部变换。四元数按 [x, y, z, w] 存取，拒绝非有限值与零长度四元数。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    pub fn from_translation(translation: Vec3) -> Self {
        Self {
            translation,
            ..Self::IDENTITY
        }
    }

    /// 绕 +Y 轴旋转，参数用度。
    pub fn from_rotation_y(degrees: f32) -> Self {
        Self {
            rotation: Quat::from_rotation_y(degrees.to_radians()),
            ..Self::IDENTITY
        }
    }

    pub fn with_translation(mut self, translation: Vec3) -> Self {
        self.translation = translation;
        self
    }

    pub fn with_rotation(mut self, rotation: Quat) -> Self {
        self.rotation = rotation;
        self
    }

    pub fn with_scale(mut self, scale: Vec3) -> Self {
        self.scale = scale;
        self
    }

    /// 从数组构造并校验。数组顺序为平移、旋转 [x,y,z,w]、缩放。
    pub fn from_arrays(translation: [f32; 3], rotation: [f32; 4], scale: [f32; 3]) -> Result<Self> {
        let transform = Self {
            translation: Vec3::from_array(translation),
            rotation: Quat::from_xyzw(rotation[0], rotation[1], rotation[2], rotation[3]),
            scale: Vec3::from_array(scale),
        };
        transform.validate()?;
        Ok(transform.normalized())
    }

    /// 校验：非有限值、零长度四元数、零缩放（退化矩阵）都拒绝。
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.translation.is_finite() && self.scale.is_finite(),
            "变换含非有限值：平移 {:?}，缩放 {:?}",
            self.translation,
            self.scale
        );
        let length = self.rotation.length();
        ensure!(
            self.rotation.is_finite() && length.is_finite(),
            "旋转四元数含非有限值：{:?}",
            self.rotation
        );
        if length < 1e-6 {
            bail!("旋转四元数长度为零，无法表示旋转");
        }
        ensure!(
            self.scale.x != 0.0 && self.scale.y != 0.0 && self.scale.z != 0.0,
            "缩放含零分量，矩阵退化：{:?}",
            self.scale
        );
        Ok(())
    }

    /// 单位化旋转后的等价变换。
    pub fn normalized(&self) -> Self {
        Self {
            rotation: self.rotation.normalize(),
            ..*self
        }
    }

    /// 局部矩阵 T * R * S。
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }

    /// 从矩阵还原 TRS。
    ///
    /// 含剪切或无法用平移、旋转、缩放表达的矩阵一律拒绝，
    /// 避免父节点带变换时把世界结果换回局部后产生不可表达的变换。
    pub fn from_matrix(matrix: Mat4) -> Result<Self> {
        ensure!(
            matrix.to_cols_array().iter().all(|value| value.is_finite()),
            "矩阵含非有限值，无法还原变换"
        );
        let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
        let transform = Self {
            translation,
            rotation,
            scale,
        };
        transform.validate()?;
        let rebuilt = transform.matrix().to_cols_array();
        let original = matrix.to_cols_array();
        let delta = rebuilt
            .iter()
            .zip(original.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        ensure!(
            delta <= 1e-4,
            "矩阵无法表示为平移、旋转与缩放（最大分量差 {delta}），拒绝写入"
        );
        Ok(transform.normalized())
    }
}

/// 矩阵求逆：含非有限值或行列式过小时返回错误，避免把退化矩阵当成可逆。
pub fn try_inverse(matrix: Mat4) -> Result<Mat4> {
    ensure!(
        matrix.to_cols_array().iter().all(|value| value.is_finite()),
        "矩阵含非有限值，无法求逆"
    );
    let determinant = matrix.determinant();
    ensure!(
        determinant.is_finite() && determinant.abs() > 1e-12,
        "矩阵不可逆（行列式 {determinant}）"
    );
    Ok(matrix.inverse())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_matrix_is_identity() {
        assert_eq!(Transform::IDENTITY.matrix(), Mat4::IDENTITY);
    }

    #[test]
    fn rejects_non_finite_and_degenerate_values() {
        assert!(
            Transform::from_arrays([f32::NAN, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0], [1.0; 3]).is_err()
        );
        assert!(Transform::from_arrays([0.0; 3], [0.0, 0.0, 0.0, 0.0], [1.0; 3]).is_err());
        assert!(Transform::from_arrays([0.0; 3], [0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 1.0]).is_err());
        assert!(Transform::from_arrays([0.0; 3], [0.0, 0.0, 0.0, 1.0], [1.0; 3]).is_ok());
    }

    #[test]
    fn normalizes_rotation_length() {
        let transform = Transform::from_arrays([0.0; 3], [0.0, 0.0, 0.0, 2.0], [1.0; 3]).unwrap();
        assert!((transform.rotation.length() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn rotation_y_turns_x_axis_into_minus_z() {
        let point = Transform::from_rotation_y(90.0).matrix() * glam::Vec4::new(1.0, 0.0, 0.0, 1.0);
        assert!(point.x.abs() < 1e-5);
        assert!((point.z + 1.0).abs() < 1e-5);
    }
}
