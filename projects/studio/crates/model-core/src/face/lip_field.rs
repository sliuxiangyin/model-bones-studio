//! FaceIt 唇部控制骨的局部位移场。
//!
//! SHA 骨架没有 `DEF-lip.*` 骨名，因此唇部动作不能写入 `PoseState`。
//! 本模块把参考唇骨的矩阵差和顶点组权重折叠为模型空间位移，供
//! 独立 Rust 求值和迁移期对照使用。它不依赖 Blender、Python 或视口状态。

use std::collections::HashMap;

use anyhow::{Result, ensure};
use glam::{Mat4, Vec3};

/// 计算指定骨骼集合对每个顶点的加权位移。
///
/// `neutral` 与 `opened` 必须处于同一参考骨架空间，矩阵按
/// `opened - neutral` 作用于原始绑定点。权重行与 `rest` 一一对应，未选中的骨骼被忽略。
pub fn weighted_delta(
    rest: &[Vec3],
    influences: &[Vec<(String, f32)>],
    neutral: &HashMap<String, Mat4>,
    opened: &HashMap<String, Mat4>,
    selected: &[&str],
) -> Result<Vec<Vec3>> {
    ensure!(rest.len() == influences.len(), "唇部位移输入顶点数不一致");
    let selected: std::collections::HashSet<&str> = selected.iter().copied().collect();
    let mut deltas = Vec::with_capacity(rest.len());
    for (point, row) in rest.iter().zip(influences) {
        let mut delta = Vec3::ZERO;
        for (name, weight) in row {
            if !selected.contains(name.as_str()) || *weight <= 0.0 {
                continue;
            }
            ensure!(weight.is_finite(), "唇部权重不是有限值：{name}");
            let neutral = neutral
                .get(name)
                .ok_or_else(|| anyhow::anyhow!("缺少唇骨静止矩阵：{name}"))?;
            let opened = opened
                .get(name)
                .ok_or_else(|| anyhow::anyhow!("缺少唇骨张嘴矩阵：{name}"))?;
            let movement = ((*opened - *neutral) * point.extend(1.)).truncate();
            ensure!(movement.is_finite(), "唇骨矩阵产生非有限顶点：{name}");
            delta += movement * *weight;
        }
        deltas.push(delta);
    }
    Ok(deltas)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_selected_bones_by_weight() {
        let rest = vec![Vec3::ZERO];
        let influences = vec![vec![
            ("DEF-lip.B.L".to_string(), 0.25),
            ("DEF-jaw".to_string(), 0.75),
        ]];
        let neutral = HashMap::from([
            ("DEF-lip.B.L".to_string(), Mat4::IDENTITY),
            ("DEF-jaw".to_string(), Mat4::IDENTITY),
        ]);
        let opened = HashMap::from([
            (
                "DEF-lip.B.L".to_string(),
                Mat4::from_translation(Vec3::new(0.4, 0.0, 0.0)),
            ),
            (
                "DEF-jaw".to_string(),
                Mat4::from_translation(Vec3::new(0.0, 0.8, 0.0)),
            ),
        ]);
        let delta =
            weighted_delta(&rest, &influences, &neutral, &opened, &["DEF-lip.B.L"]).unwrap();
        assert!((delta[0].x - 0.1).abs() < 1e-6);
        assert!(delta[0].y.abs() < 1e-6);
    }

    #[test]
    fn ignores_unselected_missing_bone() {
        let rest = vec![Vec3::ZERO];
        let influences = vec![vec![("DEF-jaw".to_string(), 1.0)]];
        let delta = weighted_delta(
            &rest,
            &influences,
            &HashMap::new(),
            &HashMap::new(),
            &["DEF-lip.B.L"],
        )
        .unwrap();
        assert_eq!(delta, vec![Vec3::ZERO]);
    }
}
