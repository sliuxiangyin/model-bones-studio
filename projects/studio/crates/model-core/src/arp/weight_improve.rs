//! ARP `bind_improve_weights`(auto_rig.py 13818) 身体段（首期 secondary=NONE）：
//! Improve Hips（`c_thigh_b.side`→`root.x`）、Improve Heels（`foot_heel_h`→`foot.side`）
//! 与 Smooth Twist Weights（`copy_twist_weights` + `smooth_twist_weights`）。
//! 面部/眼睑与 `arp_bind_chin` 下巴细化属 FaceIt 独占范围，不建模。

use super::twist_weights::{
    copy_twist_weights, get_transfer_twists_dict, smooth_twist_weights, TwistInputs,
    TwistWeightsError,
};
use super::weight_mesh::{transfer_weight_verts, CopyMethod, VGroupMesh};
use glam::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindImproveOptions {
    pub smooth_twists: bool,
    pub improve_hips: bool,
    pub improve_heels: bool,
}

impl Default for BindImproveOptions {
    fn default() -> Self {
        Self { smooth_twists: true, improve_hips: true, improve_heels: true }
    }
}

fn improve_hips_and_heels(mesh: &mut VGroupMesh, options: &BindImproveOptions) {
    if options.improve_hips {
        let targets: Vec<(String, Vec<String>)> = [".l", ".r"]
            .iter()
            .map(|side| (format!("c_thigh_b{side}"), vec!["root.x".to_owned()]))
            .collect();
        transfer_weight_verts(mesh, &targets, true);
    }
    if options.improve_heels {
        let targets = vec![("foot_heel_h".to_owned(), vec!["foot".to_owned()])];
        transfer_weight_verts(mesh, &targets, false);
    }
    if options.improve_hips {
        for side in [".l", ".r"] {
            mesh.remove_group(&format!("c_thigh_b{side}"));
        }
    }
    if options.improve_heels {
        for side in [".l", ".r"] {
            mesh.remove_group(&format!("foot_heel_h{side}"));
        }
    }
}

/// 原版 `bind_improve_weights` 身体路径：先 hips/heels 权重转移与临时组清理，
/// 再在 `smooth_twists` 开启时合并并渐变扭旋权重（原版此处 `use_previous=False`）。
pub fn improve_weights(
    mesh: &mut VGroupMesh,
    segments: &[(String, Vec3, Vec3)],
    twist_inputs: &TwistInputs,
    options: &BindImproveOptions,
) -> Result<(), TwistWeightsError> {
    if options.improve_hips || options.improve_heels {
        improve_hips_and_heels(mesh, options);
    }
    if options.smooth_twists {
        let mut inputs = twist_inputs.clone();
        inputs.use_previous = false;
        let result = get_transfer_twists_dict(&inputs)?;
        copy_twist_weights(mesh, &result.twists, CopyMethod::Operator);
        smooth_twist_weights(
            mesh,
            segments,
            &result.twists,
            &result.arm_amounts,
            &result.leg_amounts,
        )?;
    }
    Ok(())
}
