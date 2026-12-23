//! 下颌影响域闸门的回归测试。
//!
//! 闸门解决的是「通用求解器把下颌当成一条穿过颅骨的线段」这个缺陷：后脑勺、
//! 耳后、颈后、上胸口都被下颌抢走。测试用一份合成骨架与四个顶点把三条边界
//! 各钉一次：下巴留住、后脑勺与胸口收权。
//!
//! 口裂缝线那条边界需要实测的唇缘曲线（`MouthSheet`），合成不出来；它由
//! 资产级检查 `jaw stays inside the mandible region` 端到端复核。

use super::weights::apply_jaw_region_gate;
use crate::config::BoneName;
use crate::skeleton::{DraftSkeleton, RigStatus, SkeletonBone};
use crate::skinning::{BodyMesh, Influence, SkinWeights};
use glam::{Mat3, Vec3};

fn bone(name: BoneName, head: Vec3, tail: Vec3) -> SkeletonBone {
    SkeletonBone {
        name: name.as_str().to_string(),
        parent: None,
        head,
        tail,
        deform: true,
        axes: Mat3::IDENTITY,
    }
}

/// 与实测资产同比例的骨架：髁突在耳前（y≈+0.015），下巴在（y≈-0.27, z≈5.49）。
fn skeleton(height: f32) -> DraftSkeleton {
    let scale = height / 7.0;
    DraftSkeleton {
        status: RigStatus::Draft,
        bones: vec![
            bone(
                BoneName::Head,
                Vec3::new(0.0, -0.086, 5.563) * scale,
                Vec3::new(0.0, -0.562, 6.324) * scale,
            ),
            bone(
                BoneName::Jaw,
                Vec3::new(0.0, 0.015, 5.910) * scale,
                Vec3::new(0.0, -0.270, 5.493) * scale,
            ),
        ],
        character_height: height,
    }
}

/// 下巴 / 后脑勺 / 上胸口 / 脸颊（脸颊没有缝线约束时仍属下颌侧）。
fn probe_points(scale: f32) -> Vec<Vec3> {
    vec![
        Vec3::new(0.0, -0.300, 5.550) * scale,   // 下巴
        Vec3::new(0.0, 0.300, 6.200) * scale,    // 后脑勺
        Vec3::new(-0.23, -0.450, 5.000) * scale, // 上胸口
        Vec3::new(0.25, -0.050, 5.780) * scale,   // 脸颊
    ]
}

fn weights(mesh: &BodyMesh) -> SkinWeights {
    let palette = vec![
        BoneName::Head.as_str().to_string(),
        BoneName::Jaw.as_str().to_string(),
    ];
    // 每个顶点都带下颌权重——模拟通用求解器把下颌撒得到处都是。
    let per_vertex = (0..mesh.positions.len())
        .map(|_| {
            [
                Influence { bone: 1, weight: 0.6 },
                Influence { bone: 0, weight: 0.4 },
                Influence { bone: 0, weight: 0.0 },
                Influence { bone: 0, weight: 0.0 },
            ]
        })
        .collect();
    SkinWeights { solver: String::new(), palette, per_vertex, jaw_region: None }
}

fn jaw_weight(slot: &[Influence; 4]) -> f32 {
    slot.iter().filter(|influence| influence.bone == 1).map(|influence| influence.weight).sum()
}

#[test]
fn jaw_gate_preserves_head_and_blended_vertices_near_chin() {
    let mesh = BodyMesh {
        positions: vec![Vec3::new(0.0, -0.300, 5.550), Vec3::new(0.0, -0.30, 5.56)],
        triangles: Vec::new(),
    };
    let mut weights = weights(&mesh);
    weights.per_vertex[0][0] = Influence { bone: 0, weight: 1.0 };
    weights.per_vertex[0][1].weight = 0.0;
    let skeleton = skeleton(7.0);
    // The gate runs both before and after the face rules.
    for _ in 0..2 {
        apply_jaw_region_gate(&mut weights, &mesh, &skeleton, None);
        assert_eq!(jaw_weight(&weights.per_vertex[0]), 0.0);
        assert!((jaw_weight(&weights.per_vertex[1]) - 0.6).abs() < 1e-6);
    }
}

/// 下巴留住下颌权重；后脑勺与上胸口必须被收权。
#[test]
fn jaw_region_gate_keeps_the_chin_and_claims_the_skull() {
    let skeleton = skeleton(7.0);
    let points = probe_points(1.0);
    let mesh = BodyMesh { positions: points.clone(), triangles: Vec::new() };
    let mut weights = weights(&mesh);
    apply_jaw_region_gate(&mut weights, &mesh, &skeleton, None);
    assert!(jaw_weight(&weights.per_vertex[0]) > 0.59, "下巴必须留住下颌权重");
    assert!(jaw_weight(&weights.per_vertex[1]) < 1e-4, "后脑勺不该有下颌权重");
    assert!(jaw_weight(&weights.per_vertex[2]) < 1e-4, "上胸口不该有下颌权重");
    // 权重仍然合法：降序、和为 1、最多 4 个影响。
    for slot in &weights.per_vertex {
        let sum: f32 = slot.iter().map(|influence| influence.weight).sum();
        assert!((sum - 1.0).abs() < 1e-4, "权重和 {sum}");
        assert!(slot.windows(2).all(|pair| pair[0].weight >= pair[1].weight));
    }
    let region = weights.jaw_region.expect("闸门应记录影响域");
    assert!(region.gated > 0, "闸门应收过权");
}

/// 只有下颌一根骨的顶点被完全收权时，改判给颅骨而不是留下空权重。
#[test]
fn jaw_only_vertices_fall_back_to_the_cranium() {
    let skeleton = skeleton(7.0);
    let points = probe_points(1.0);
    let mesh = BodyMesh { positions: points.clone(), triangles: Vec::new() };
    let mut weights = weights(&mesh);
    for slot in weights.per_vertex.iter_mut() {
        *slot = [Influence { bone: 1, weight: 1.0 }, Influence { bone: 0, weight: 0.0 }, Influence { bone: 0, weight: 0.0 }, Influence { bone: 0, weight: 0.0 }];
    }
    apply_jaw_region_gate(&mut weights, &mesh, &skeleton, None);
    assert!(jaw_weight(&weights.per_vertex[1]) < 1e-4, "后脑勺不该留下下颌权重");
    let sum: f32 = weights.per_vertex[1].iter().map(|influence| influence.weight).sum();
    assert!((sum - 1.0).abs() < 1e-4, "收权后权重和必须是 1");
}

/// 过渡带宽度按角色身高定标：放大角色，边界跟着放大，行为不变。
#[test]
fn jaw_region_gate_scales_with_the_character() {
    let scale = 3.0;
    let skeleton = skeleton(7.0 * scale);
    let mesh = BodyMesh { positions: probe_points(scale), triangles: Vec::new() };
    let mut weights = weights(&mesh);
    apply_jaw_region_gate(&mut weights, &mesh, &skeleton, None);
    assert!(jaw_weight(&weights.per_vertex[0]) > 0.59, "下巴必须留住下颌权重");
    assert!(jaw_weight(&weights.per_vertex[1]) < 1e-4, "后脑勺不该有下颌权重");
    assert!(jaw_weight(&weights.per_vertex[2]) < 1e-4, "上胸口不该有下颌权重");
}

/// 头身合并成一张网格的导出模型：面部规则必须只管头部。
///
/// role-1 的 `HG_Body` 把头和身体并成一个 primitive。面部权重规则原来按
/// `body_ranges.first()` 遍历整具身体，头高也按全身算，于是 26575 个顶点里
/// 7499 个被 jaw 主导、其中 5467 个在下巴以下——整片躯干跟着下巴转。
/// 修好后颈部以下不该再出现 jaw 主导的顶点。
#[test]
fn merged_head_body_keeps_jaw_off_the_torso() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../assets/characters/role-1_export.glb");
    let Ok(loaded) = crate::loader::load_glb(&path) else {
        eprintln!("skip: 资产 {} 不在仓库里", path.display());
        return;
    };
    let jaw_index = loaded
        .weights
        .palette
        .iter()
        .position(|name| name == BoneName::Jaw.as_str())
        .expect("role-1 应当有 jaw 骨");
    let neck = loaded
        .landmarks
        .iter()
        .find(|item| item.id == "neck")
        .expect("role-1 应当有 neck 标注");
    let mut dominated_below = 0_usize;
    for (index, slot) in loaded.weights.per_vertex.iter().enumerate() {
        let jaw: f32 = slot
            .iter()
            .filter(|influence| influence.bone as usize == jaw_index)
            .map(|influence| influence.weight)
            .sum();
        if jaw > 0.5 && loaded.body_mesh.positions[index].z < neck.position.z {
            dominated_below += 1;
        }
    }
    assert_eq!(
        dominated_below, 0,
        "颈部以下不该有 jaw 主导的顶点（实测 {dominated_below} 个）"
    );
}

pub(super) fn trace_jaw(stage: &str, weights: &SkinWeights) {
    if std::env::var_os("MODEL_BONES_JAW_TRACE").is_none() {
        return;
    }
    let jaw = weights
        .palette
        .iter()
        .position(|b| b == BoneName::Jaw.as_str())
        .unwrap();
    let values: Vec<f32> = weights
        .per_vertex
        .iter()
        .map(|slot| {
            slot.iter()
                .filter(|i| i.bone as usize == jaw)
                .map(|i| i.weight)
                .sum()
        })
        .collect();
    let active = values.iter().filter(|&&w| w > 1e-6).count();
    let full = values.iter().filter(|&&w| w >= 0.999999).count();
    eprintln!(
        "{stage}: active={active} full={full} sum={:.3}",
        values.iter().sum::<f32>()
    );
}

#[test]
#[ignore = "requires local GLB fixtures and an isolated test workspace"]
fn jaw_asset_baseline() {
    let root = std::env::var_os(crate::project::WORKDIR_ENV).expect("set isolated workdir");
    let tests = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../workspace/tests")
        .canonicalize()
        .unwrap();
    assert!(
        std::path::Path::new(&root)
            .canonicalize()
            .unwrap()
            .starts_with(tests)
    );
    for name in ["nren-12_preview.glb", "role-1_export.glb"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../assets/characters")
            .join(name);
        eprintln!("jaw baseline {name}");
        let (loaded, _) = super::load_glb_profiled(&path).unwrap();
        trace_jaw("final", &loaded.weights);
        if std::env::var_os("MODEL_BONES_JAW_FRAMES").is_some() {
            dump_frames(&loaded, &std::path::Path::new(&root).join(format!("{name}.json")));
        }
        if let Some(sheet) = &loaded.mouth_sheet {
            eprintln!("{}", sheet.report());
        } else {
            eprintln!("no mouth sheet");
        }
        assert!(loaded.weights.per_vertex.iter().all(|slot| {
            slot.iter().all(|i| i.weight.is_finite() && i.weight >= 0.0)
                && (slot.iter().map(|i| i.weight).sum::<f32>() - 1.0).abs() < 1e-5
        }));
    }
}

#[path = "jaw_heat.rs"]
mod jaw_heat;

#[path = "jaw_frames.rs"]
mod jaw_frames;
use jaw_frames::dump_frames;
