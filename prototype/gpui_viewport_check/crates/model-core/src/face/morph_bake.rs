//! S4：逐形烘焙面部 BlendShape delta（稀疏顶点位移）。
//!
//! 输入：
//! * 重锚定后的姿态表（`--faceit-reanchor` 产物，52 形 × 90 骨 delta，新骨架空间）
//! * 权重 sidecar（`--faceit-weights` 产物，`per_vertex` 每顶点 ≤4 个骨影响）
//! * 头壳焊接顶点（SHA 空间，和权重/摆骨同空间）
//!
//! 输出：每形的稀疏 delta：`{vertex, dx, dy, dz}`，只保留 |Δv| 超过阈值的顶点。
//! 静止态位移为 0，不写。
//!
//! ## 数学
//!
//! 逐顶点 LBS：`v' = Σ w_i · (D_i · v)`，其中 `D_i` 是骨 i 的重锚定 delta
//! （4×4 仿射，作用在骨架空间顶点上）。相对静止态的位移：
//!
//! ```text
//! Δv = v' − v = Σ w_i · ((D_i − I) · v)
//!            = Σ w_i · ((rot3_i − I)·v + loc_i)
//! ```
//!
//! 权重已归一化（Σw=1），所以静止 delta（rot3=I, loc=0）精确给 Δv=0。

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context as _, Result};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

use super::pose_bake::PoseTable;

/// 一个顶点在一个表情下的位移。
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct VertexDelta {
    pub vertex: u32,
    pub delta: [f32; 3],
}

/// 一个表情的稀疏 delta 集合。
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MorphDelta {
    pub name: String,
    /// 有位移的顶点数（稀疏）。
    pub count: usize,
    /// 最大位移（模型空间）和受影响顶点位移中位，用于复核。
    pub max_displacement: f32,
    /// 受影响顶点的质心（模型空间）。用来人工复核「这个形有没有落在该落的地方」，
    /// 比如 eyeBlinkLeft 的质心必须落在左眼、jawOpen 的质心必须在下半脸。
    pub centroid: [f32; 3],
    /// 受影响顶点的平均位移向量（模型空间）。方向即这个形的主运动方向。
    pub mean_delta: [f32; 3],
    pub deltas: Vec<VertexDelta>,
}

/// 整张烘焙表。
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MorphSet {
    pub source_pose: String,
    pub source_weights: String,
    pub vertex_count: usize,
    pub bone_count: usize,
    /// 稀疏阈值：|Δv| 小于它的顶点不写。
    pub threshold: f32,
    pub shapes: Vec<MorphDelta>,
}

#[path = "classic_binding.rs"]
mod classic_binding;
pub use classic_binding::{BakedPart, ClassicBinding, ClassicMesh, ClassicPart};

#[path = "oral_bake.rs"]
mod oral;
pub use oral::{BindSegments, bind_oral};

/// 权重 sidecar（只取需要的字段）。
#[derive(Clone, Debug, Deserialize)]
pub struct WeightRow {
    bone: usize,
    weight: f32,
}

#[derive(Clone, Debug, Deserialize)]
struct WeightFile {
    palette: Vec<String>,
    per_vertex: Vec<Vec<WeightRow>>,
}

/// 真正可用的烘焙：带 palette（骨名 ↔ 权重索引）映射。
pub fn bake_with_palette(
    positions: &[Vec3],
    influences: &[Vec<WeightRow>],
    palette: &[String],
    table: &PoseTable,
    threshold: f32,
    only: &[&str],
) -> Result<MorphSet> {
    if influences.len() != positions.len() {
        anyhow::bail!(
            "顶点数 {} != 权重行数 {}",
            positions.len(),
            influences.len()
        );
    }
    let by_name: HashMap<&str, &super::pose_bake::ExpressionPose> = table
        .expressions
        .iter()
        .map(|expr| (expr.name.as_str(), expr))
        .collect();
    // palette 索引 → 该形下每根骨的形变矩阵 (D - I)。每次形切换时重建。
    let mut shapes = Vec::new();
    for expr in &table.expressions {
        if !only.is_empty() && !only.contains(&expr.name.as_str()) {
            continue;
        }
        // `subtract`：烘焙成「本形 − 基准形」的位移场（见 ExpressionPose::subtract）。
        let base =
            match expr.subtract.as_deref() {
                None => None,
                Some(name) => Some(*by_name.get(name).with_context(|| {
                    format!("{} 的 subtract 基准 {name} 不在姿态表里", expr.name)
                })?),
            };
        // 每根 palette 骨的形变矩阵，缺省为零矩阵（= 无位移）。
        // 普通形：D − I；带 subtract 的形：D − D_base。
        let per_bone: Vec<Mat4> = palette
            .iter()
            .map(|name| {
                let own = expr
                    .bones
                    .get(name)
                    .map(|d| d.to_mat4())
                    .unwrap_or(Mat4::IDENTITY);
                let sub = base
                    .and_then(|base| base.bones.get(name))
                    .map(|d| d.to_mat4())
                    .unwrap_or(Mat4::IDENTITY);
                own - sub
            })
            .collect();

        let mut out: Vec<VertexDelta> = Vec::new();
        let mut max_disp = 0.0_f32;
        let mut centroid = Vec3::ZERO;
        let mut mean_delta = Vec3::ZERO;
        for (vertex, point) in positions.iter().enumerate() {
            let mut delta = Vec3::ZERO;
            for inf in &influences[vertex] {
                // Δv = Σ w_i · (D_i − I)·v，线性部分与平移列**整体**乘权重。
                // 曾写成 `(m - I)·v + loc * w`：线性部分漏了权重，
                // 多骨影响的顶点位移被放大到 Σw=1 之外的量级。
                delta += (per_bone[inf.bone] * point.extend(1.0)).truncate() * inf.weight;
            }
            let length = delta.length();
            if length > threshold {
                max_disp = max_disp.max(length);
                centroid += *point;
                mean_delta += delta;
                out.push(VertexDelta {
                    vertex: vertex as u32,
                    delta: delta.to_array(),
                });
            }
        }
        let count = out.len();
        let (centroid, mean_delta) = if count == 0 {
            (Vec3::ZERO, Vec3::ZERO)
        } else {
            (centroid / count as f32, mean_delta / count as f32)
        };
        shapes.push(MorphDelta {
            name: expr.name.clone(),
            count,
            max_displacement: max_disp,
            centroid: centroid.to_array(),
            mean_delta: mean_delta.to_array(),
            deltas: out,
        });
    }
    Ok(MorphSet {
        source_pose: String::new(),
        source_weights: String::new(),
        vertex_count: positions.len(),
        bone_count: palette.len(),
        threshold,
        shapes,
    })
}

/// 从权重 sidecar 文件读取 palette / per_vertex。
pub fn load_weights(path: &Path) -> Result<(Vec<String>, Vec<Vec<(usize, f32)>>)> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("读取权重失败：{}", path.display()))?;
    let file: WeightFile =
        serde_json::from_str(&text).with_context(|| format!("解析权重失败：{}", path.display()))?;
    let rows = file
        .per_vertex
        .iter()
        .map(|row| row.iter().map(|r| (r.bone, r.weight)).collect())
        .collect();
    Ok((file.palette, rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_pose_gives_zero_delta() {
        let positions = vec![Vec3::new(0.1, 0.2, 5.5), Vec3::new(-0.1, 0.0, 5.6)];
        let influences = vec![
            vec![WeightRow {
                bone: 0,
                weight: 1.0,
            }],
            vec![
                WeightRow {
                    bone: 0,
                    weight: 0.5,
                },
                WeightRow {
                    bone: 1,
                    weight: 0.5,
                },
            ],
        ];
        let palette = vec!["B0".to_string(), "B1".to_string()];
        let table: PoseTable = serde_json::from_str(
            r#"{"deform_bones":["B0","B1"],"expressions":[{"name":"rest","frame":0,"bones":{}}]}"#,
        )
        .unwrap();
        let out = bake_with_palette(&positions, &influences, &palette, &table, 1e-5, &[]).unwrap();
        assert_eq!(out.shapes.len(), 1);
        assert_eq!(out.shapes[0].count, 0, "静止形不应产生位移");
    }

    #[test]
    fn pure_translation_scales_by_weight() {
        let positions = vec![Vec3::ZERO];
        let influences = vec![vec![
            WeightRow {
                bone: 0,
                weight: 0.25,
            },
            WeightRow {
                bone: 1,
                weight: 0.75,
            },
        ]];
        let palette = vec!["B0".to_string(), "B1".to_string()];
        let table: PoseTable = serde_json::from_str(
            r#"{"deform_bones":["B0","B1"],"expressions":[{"name":"move","frame":10,"bones":{
              "B0":{"loc":[0.4,0.0,0.0],"rot3":[[1,0,0],[0,1,0],[0,0,1]],"scale":[1,1,1]},
              "B1":{"loc":[0.0,0.8,0.0],"rot3":[[1,0,0],[0,1,0],[0,0,1]],"scale":[1,1,1]}
            }}]}"#,
        )
        .unwrap();
        let out = bake_with_palette(&positions, &influences, &palette, &table, 1e-5, &[]).unwrap();
        let d = &out.shapes[0].deltas[0].delta;
        // 0.25*0.4 = 0.1 (x), 0.75*0.8 = 0.6 (y)
        assert!(
            (d[0] - 0.1).abs() < 1e-5 && (d[1] - 0.6).abs() < 1e-5,
            "位移应按权重加权：{d:?}"
        );
    }

    #[test]
    fn sparse_threshold_filters_small_deltas() {
        let positions = vec![Vec3::ZERO, Vec3::ZERO];
        let influences = vec![
            vec![WeightRow {
                bone: 0,
                weight: 1.0,
            }],
            vec![WeightRow {
                bone: 0,
                weight: 1.0,
            }],
        ];
        let palette = vec!["B0".to_string()];
        let table: PoseTable = serde_json::from_str(
            r#"{"deform_bones":["B0"],"expressions":[{"name":"move","frame":10,"bones":{
              "B0":{"loc":[0.001,0.0,0.0],"rot3":[[1,0,0],[0,1,0],[0,0,1]],"scale":[1,1,1]}
            }}]}"#,
        )
        .unwrap();
        let out = bake_with_palette(&positions, &influences, &palette, &table, 0.01, &[]).unwrap();
        assert_eq!(out.shapes[0].count, 0, "低于阈值的位移应被过滤");
    }

    #[test]
    fn only_filters_shape_names() {
        let positions = vec![Vec3::ZERO];
        let influences = vec![vec![]];
        let palette = vec!["B0".to_string()];
        let table: PoseTable = serde_json::from_str(
            r#"{"deform_bones":["B0"],"expressions":[
              {"name":"a","frame":10,"bones":{}},
              {"name":"b","frame":20,"bones":{}}
            ]}"#,
        )
        .unwrap();
        let out =
            bake_with_palette(&positions, &influences, &palette, &table, 1e-5, &["b"]).unwrap();
        assert_eq!(out.shapes.len(), 1);
        assert_eq!(out.shapes[0].name, "b");
    }

    /// `subtract`：烘焙出来的必须是「本形 − 基准形」的位移场。
    /// 这是 mouthClose 去掉 jawOpen 下颌分量的机制。
    #[test]
    fn subtract_removes_base_expression() {
        let positions = vec![Vec3::ZERO];
        let influences = vec![vec![WeightRow {
            bone: 0,
            weight: 1.0,
        }]];
        let palette = vec!["B0".to_string()];
        let table: PoseTable = serde_json::from_str(
            r#"{"deform_bones":["B0"],"expressions":[
              {"name":"jawOpen","frame":10,"bones":{
                "B0":{"loc":[0.0,0.0,-0.5],"rot3":[[1,0,0],[0,1,0],[0,0,1]],"scale":[1,1,1]}
              }},
              {"name":"mouthClose","frame":20,"subtract":"jawOpen","bones":{
                "B0":{"loc":[0.0,0.2,-0.5],"rot3":[[1,0,0],[0,1,0],[0,0,1]],"scale":[1,1,1]}
              }}
            ]}"#,
        )
        .unwrap();
        let out = bake_with_palette(
            &positions,
            &influences,
            &palette,
            &table,
            1e-5,
            &["mouthClose"],
        )
        .unwrap();
        assert_eq!(out.shapes.len(), 1);
        // 0.2 - 0.5 - (-0.5) = 0.2：下颌分量被减掉，只剩嘴唇闭合的 0.2
        let d = &out.shapes[0].deltas[0].delta;
        assert!((d[1] - 0.2).abs() < 1e-5, "应只剩嘴唇分量：{d:?}");
        assert!(d[2].abs() < 1e-5, "下颌分量应被减掉：{d:?}");
    }

    /// subtract 的基准不存在时必须报错，不能静默烘焙出错误结果。
    #[test]
    fn missing_subtract_base_is_an_error() {
        let positions = vec![Vec3::ZERO];
        let influences = vec![vec![WeightRow {
            bone: 0,
            weight: 1.0,
        }]];
        let palette = vec!["B0".to_string()];
        let table: PoseTable = serde_json::from_str(
            r#"{"deform_bones":["B0"],"expressions":[
              {"name":"mouthClose","frame":20,"subtract":"jawOpen","bones":{}}
            ]}"#,
        )
        .unwrap();
        assert!(bake_with_palette(&positions, &influences, &palette, &table, 1e-5, &[]).is_err());
    }
}
