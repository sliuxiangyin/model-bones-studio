//! Rebuild the rest pose from active SHA skin nodes, independent of sidecars.
use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, ensure};
use glam::{Mat3, Mat4, Vec4};

use super::Transform;
use crate::{
    config::BoneName,
    skeleton::{DraftSkeleton, SkeletonBone},
};

pub(super) fn reconstruct(file: &gltf::Gltf, draft: &DraftSkeleton) -> Result<DraftSkeleton> {
    let transforms = super::transforms(file)?;
    let joints = active_joints(file, &transforms)?;
    let mut bones = Vec::with_capacity(joints.len());
    for id in BoneName::ALL {
        let Some(&index) = joints.get(&id) else {
            ensure!(
                id.is_finger()
                    || matches!(
                        id,
                        BoneName::LidUpperL
                            | BoneName::LidUpperR
                            | BoneName::BrowL
                            | BoneName::BrowR
                    ),
                "原始绑定缺少 SHA 基础骨 {}",
                id.as_str()
            );
            continue;
        };
        let name = id.as_str();
        let (parent, world) =
            transforms[index].with_context(|| format!("骨骼 {name} 不在当前场景中"))?;
        let expected = id
            .parent()
            .map(|p| {
                joints
                    .get(&p)
                    .copied()
                    .with_context(|| format!("骨骼 {name} 缺少父骨 {}", p.as_str()))
            })
            .transpose()?;
        ensure!(parent == expected, "骨骼 {name} 的父级不符合 SHA 契约");
        let rest = Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2) * world;
        let axes = Mat3::from_mat4(rest);
        ensure!(
            rest.is_finite()
                && rest.row(3).abs_diff_eq(Vec4::W, 1e-5)
                && (axes.transpose() * axes).abs_diff_eq(Mat3::IDENTITY, 1e-4)
                && axes.determinant() > 0.,
            "骨骼 {name} 的静止矩阵含缩放、反射或无效轴向"
        );
        let head = rest.w_axis.truncate();
        // glTF omits bone tails. Preserve the source +Y direction for display.
        let length = draft
            .bone(name)
            .map(|b| b.tail.distance(b.head))
            .filter(|v| v.is_finite() && *v > 0.)
            .unwrap_or(draft.character_height * if id.is_finger() { 0.015 } else { 0.03 });
        bones.push(SkeletonBone {
            name: name.into(),
            parent: id.parent().map(|p| p.as_str().into()),
            head,
            tail: head + axes.y_axis * length,
            axes,
            deform: id.deform(),
        });
    }
    Ok(DraftSkeleton {
        status: draft.status.clone(),
        bones,
        character_height: draft.character_height,
    })
}

fn active_joints(file: &gltf::Gltf, transforms: &[Transform]) -> Result<HashMap<BoneName, usize>> {
    let mut skins = HashSet::new();
    let mut joints = HashMap::new();
    for node in file
        .nodes()
        .filter(|n| transforms[n.index()].is_some() && n.mesh().is_some())
    {
        let Some(skin) = node.skin() else { continue };
        if !skins.insert(skin.index()) {
            continue;
        }
        let mut seen = HashSet::new();
        for joint in skin.joints() {
            let name = joint.name().context("原始绑定关节缺少骨名")?;
            let id =
                BoneName::parse(name).with_context(|| format!("原始绑定含未知 SHA 骨名 {name}"))?;
            ensure!(
                seen.insert(id)
                    && joints
                        .insert(id, joint.index())
                        .is_none_or(|old| old == joint.index()),
                "原始绑定骨名重复或指向不同节点：{name}"
            );
        }
        if let Some(root) = skin.skeleton() {
            ensure!(
                joints.get(&BoneName::Root) == Some(&root.index()),
                "skin 根节点与 SHA root 不一致"
            );
        }
    }
    ensure!(!joints.is_empty(), "当前场景缺少已绑定的 SHA 网格");
    Ok(joints)
}
