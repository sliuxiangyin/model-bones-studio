//! Pose state, bind matrices, joint evaluation and CPU skinning.
//!
//! All math happens in character-local SHA space. See `super` docs for conventions.

use glam::{Mat3, Mat4, Quat, Vec3};

use crate::skeleton::DraftSkeleton;
#[cfg(test)]
use crate::skinning::Influence;
use crate::skinning::{BodyMesh, SkinWeights};

#[derive(Clone, PartialEq)]
pub struct PoseState {
    /// Per-bone local rotation angles in degrees around the bone's
    /// bind-local X/Y/Z axes, applied in fixed XYZ Euler order. Identity
    /// (rest pose) is all zeros.
    pub angles: Vec<[f32; 3]>,
    /// Per-bone model-space translation (SHA space), applied **after** the
    /// rotation. Used by `jaw_open` for the condylar forward-down slide that a
    /// pure rotation cannot express. Identity is all zeros.
    pub translations: Vec<Vec3>,
    /// Per-bone uniform scale applied to the bone's local frame. Identity
    /// (rest pose) is all ones. Only the root scale controller writes it;
    /// children inherit it through the joint hierarchy.
    pub scales: Vec<f32>,
    // Control relative to the evaluated wrist/ankle. The control can move
    // beyond the limb even when auto_stretch is off. Keep this with undo.
    pub(super) ik_offsets: Vec<(usize, Vec3, Quat)>,
    pub(super) limb_lengths: Vec<f32>,
    pub(super) stretch_controls: Vec<(usize, f32, f32)>,
    // Local Y twist per side, retained across IK/FK evaluation.
    pub(super) arm_twist: [f32; 2],
    pub(super) arm_twist_offset: [f32; 2],
    pub(super) thigh_twist: [f32; 2],
    pub(super) foot_cursor: [Vec3; 2],
    pub(super) toe_euler: [Vec3; 2],
    pub(super) limb_modes: [super::controllers::LimbMode; 4],
    // c_root_master channel in c_traj space, separate from the global move.
    pub(super) cog: (Vec3, Quat),
}

impl PoseState {
    pub fn rest(bone_count: usize) -> Self {
        Self {
            angles: vec![[0.0; 3]; bone_count],
            translations: vec![Vec3::ZERO; bone_count],
            scales: vec![1.0; bone_count],
            ik_offsets: Vec::new(),
            limb_lengths: vec![1.0; bone_count],
            stretch_controls: Vec::new(),
            arm_twist: [0.0; 2],
            arm_twist_offset: [0.0; 2],
            thigh_twist: [0.0; 2],
            foot_cursor: [Vec3::ZERO; 2],
            toe_euler: [Vec3::ZERO; 2],
            limb_modes: Default::default(),
            cog: (Vec3::ZERO, Quat::IDENTITY),
        }
    }

    pub(super) fn ik_offset(&self, index: usize) -> (Vec3, Mat3) {
        self.ik_offsets.iter().find(|entry| entry.0 == index)
            .map_or((Vec3::ZERO, Mat3::IDENTITY), |&(_, p, q)| (p, Mat3::from_quat(q)))
    }

    pub(super) fn set_ik_offset(&mut self, index: usize, p: Vec3, r: Mat3) {
        self.ik_offsets.retain(|entry| entry.0 != index);
        self.ik_offsets.push((index, p, Quat::from_mat3(&r).normalize()));
    }

    pub fn reset_bone(&mut self, index: usize) {
        self.ik_offsets.retain(|entry| entry.0 != index);
        if let Some(angles) = self.angles.get_mut(index) {
            *angles = [0.0; 3];
        }
        if let Some(translation) = self.translations.get_mut(index) {
            *translation = Vec3::ZERO;
        }
        if let Some(scale) = self.scales.get_mut(index) {
            *scale = 1.0;
        }
    }

    pub fn reset_all(&mut self) {
        self.ik_offsets.clear();
        self.limb_lengths.fill(1.0);
        self.stretch_controls.clear();
        self.arm_twist = [0.0; 2];
        self.arm_twist_offset = [0.0; 2];
        self.thigh_twist = [0.0; 2];
        self.foot_cursor = [Vec3::ZERO; 2];
        self.toe_euler = [Vec3::ZERO; 2];
        self.limb_modes = Default::default();
        self.cog = (Vec3::ZERO, Quat::IDENTITY);
        for angles in &mut self.angles {
            *angles = [0.0; 3];
        }
        for translation in &mut self.translations {
            *translation = Vec3::ZERO;
        }
        for scale in &mut self.scales {
            *scale = 1.0;
        }
    }

    /// Replace the bone's rotation with a single-axis rotation, mirroring
    /// the Blender probe script's quaternion assignment semantics.
    pub fn set_axis_rotation(&mut self, index: usize, axis: usize, degrees: f32) {
        if let Some(angles) = self.angles.get_mut(index) {
            *angles = [0.0; 3];
            angles[axis.min(2)] = degrees;
        }
    }

    /// Set a bone's model-space translation (SHA space).
    pub fn set_translation(&mut self, index: usize, translation: Vec3) {
        if let Some(slot) = self.translations.get_mut(index) {
            *slot = translation;
        }
    }

    /// The bone's model-space translation, or zero.
    pub fn translation(&self, index: usize) -> Vec3 {
        self.translations.get(index).copied().unwrap_or(Vec3::ZERO)
    }

    /// Set a bone's uniform local scale (root scale controller).
    pub fn set_scale(&mut self, index: usize, scale: f32) {
        if let Some(slot) = self.scales.get_mut(index) {
            *slot = if scale.is_finite() {
                scale.max(0.05)
            } else {
                1.0
            };
        }
    }

    /// The bone's local uniform scale, or 1.
    pub fn scale(&self, index: usize) -> f32 {
        self.scales.get(index).copied().unwrap_or(1.0)
    }

    /// Rotate bone `index` by a world-space (SHA character space) delta matrix
    /// on top of its current pose, rewriting its local XYZ Euler angles.
    ///
    /// Used by Blender-style controller interactions whose natural axis is the
    /// screen/camera axis (default R), the IK solver and the eye gaze
    /// controller. The delta is applied to the *posed world orientation* of the
    /// bone, so parent rotations are respected:
    /// `world' = delta * world` ⇒ `R_local' = base⁻¹ · delta · base · R_local`.
    pub fn apply_world_delta(&mut self, bind: &RigBind, index: usize, delta: Mat3) {
        if index >= self.angles.len() {
            return;
        }
        let parent_world = bind.parent_world_rotation(index, self);
        let base = parent_world * bind.local_bind_rotation(index);
        let current = Mat3::from_quat(self.rotation_quat(index));
        let target = base.inverse() * delta * base * current;
        let (x, y, z) = target.to_euler(glam::EulerRot::XYZ);
        self.angles[index] = [
            normalize_degrees(x.to_degrees()),
            normalize_degrees(y.to_degrees()),
            normalize_degrees(z.to_degrees()),
        ];
    }

    /// Increment one axis angle; other axes are preserved. Used by the
    /// viewport drag interaction.
    pub fn add_axis_delta(&mut self, index: usize, axis: usize, delta: f32) {
        if let Some(angles) = self.angles.get_mut(index) {
            let slot = axis.min(2);
            angles[slot] = (angles[slot] + delta).clamp(-180.0, 180.0);
        }
    }

    pub fn rotation_quat(&self, index: usize) -> Quat {
        let [x, y, z] = self.angles.get(index).copied().unwrap_or([0.0; 3]);
        Quat::from_euler(
            glam::EulerRot::XYZ,
            x.to_radians(),
            y.to_radians(),
            z.to_radians(),
        )
    }

    pub fn axis_degrees(&self, index: usize) -> [f32; 3] {
        self.angles.get(index).copied().unwrap_or([0.0; 3])
    }
}

/// Precomputed bind data for one skeleton.
#[derive(Clone)]
pub struct RigBind {
    pub foot_rolls: [Option<super::ArpFootRoll>; 2],
    pub names: Vec<String>,
    pub parent_index: Vec<Option<usize>>,
    bind_inverse: Vec<Mat4>,
    bind_local: Vec<Mat4>,
    tails: Vec<Vec3>,
}

impl RigBind {
    pub fn build(skeleton: &DraftSkeleton) -> Self {
        let n = skeleton.bones.len();
        let mut bind_full = Vec::with_capacity(n);
        let mut bind_inverse = Vec::with_capacity(n);
        let mut bind_local = Vec::with_capacity(n);
        let mut parent_index = Vec::with_capacity(n);
        let mut tails = Vec::with_capacity(n);
        for bone in &skeleton.bones {
            // Column-vector convention: B_i maps bone-local v to model space
            // as R_i·v + head_i, i.e. translation must be applied LAST.
            // Writing R_i * T(head_i) would rotate the head offset itself and
            // move the joint pivot far from the mesh.
            let bind = Mat4::from_translation(bone.head) * Mat4::from_mat3(bone.axes);
            bind_full.push(bind);
            bind_inverse.push(bind.inverse());
            parent_index.push(None);
            tails.push(bone.tail);
        }
        // Resolve parents by name after all bind matrices exist.
        let name_to_index: std::collections::HashMap<&str, usize> = skeleton
            .bones
            .iter()
            .enumerate()
            .map(|(index, bone)| (bone.name.as_str(), index))
            .collect();
        for (index, bone) in skeleton.bones.iter().enumerate() {
            let parent = bone
                .parent
                .as_deref()
                .and_then(|name| name_to_index.get(name))
                .copied();
            parent_index[index] = parent;
            let local = match parent {
                Some(parent) => bind_inverse[parent] * bind_full[index],
                None => bind_full[index],
            };
            bind_local.push(local);
        }
        Self {
            foot_rolls: [None; 2],
            names: skeleton
                .bones
                .iter()
                .map(|bone| bone.name.clone())
                .collect(),
            parent_index,
            bind_inverse,
            bind_local,
            tails,
        }
    }

    pub fn bone_index(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|candidate| candidate == name)
    }

    /// 该骨在绑定姿态下的头点（模型空间）。
    pub fn bone_head(&self, index: usize) -> Vec3 {
        self.bind_inverse[index].inverse().w_axis.truncate()
    }

    /// 该骨在绑定姿态下的尾点（模型空间）。
    pub fn bone_tail(&self, index: usize) -> Vec3 {
        self.tails[index]
    }

    /// 该骨绑定姿态下的局部轴（列向量依次是 x/y/z）。
    pub fn bone_axes(&self, index: usize) -> Mat3 {
        Mat3::from_mat4(self.bind_inverse[index].inverse())
    }

    pub fn bone_count(&self) -> usize {
        self.names.len()
    }

    /// Rotation part of the bind-local transform (parent bind⁻¹ · bone bind).
    pub(crate) fn local_bind_rotation(&self, index: usize) -> Mat3 {
        Mat3::from_mat4(self.bind_local[index])
    }

    /// World-space (SHA) orientation of a bone in the current pose:
    /// `parent_world · bind_local · R_local`.
    pub fn world_rotation(&self, index: usize, pose: &PoseState) -> Mat3 {
        self.parent_world_rotation(index, pose)
            * self.local_bind_rotation(index)
            * Mat3::from_quat(pose.rotation_quat(index))
    }

    /// World-space (SHA) orientation of a bone's parent, identity at the root.
    pub fn parent_world_rotation(&self, index: usize, pose: &PoseState) -> Mat3 {
        match self.parent_index.get(index).copied().flatten() {
            Some(parent) => self.world_rotation(parent, pose),
            None => Mat3::IDENTITY,
        }
    }
}

/// Wrap an angle in degrees to (-180, 180].
fn normalize_degrees(degrees: f32) -> f32 {
    let mut value = degrees % 360.0;
    if value > 180.0 {
        value -= 360.0;
    } else if value <= -180.0 {
        value += 360.0;
    }
    if value == -0.0 { 0.0 } else { value }
}

/// Apply one FaceIt-style world-space bone delta to the matching SHA bone.
/// Rotation is converted through the existing parent-aware pose path, while
/// translation is evaluated at the placed bone head to keep spaces separate.
pub fn apply_faceit_delta(
    bind: &RigBind,
    pose: &mut PoseState,
    name: &str,
    delta: Mat4,
) -> anyhow::Result<()> {
    anyhow::ensure!(delta.is_finite(), "invalid FaceIt bone delta");
    let index = bind
        .bone_index(name)
        .ok_or_else(|| anyhow::anyhow!("bone missing: {name}"))?;
    pose.apply_world_delta(bind, index, Mat3::from_mat4(delta));
    pose.set_translation(
        index,
        delta.transform_point3(bind.bone_head(index)) - bind.bone_head(index),
    );
    Ok(())
}

/// Convert a reference jaw delta into a translation at the placed SHA jaw head.
/// The matrix itself stays in the reference space. Only its displacement at the
/// current head is transferred to the SHA pose.
pub fn jaw_translation_at_head(bind: &RigBind, delta: Mat4) -> anyhow::Result<Vec3> {
    anyhow::ensure!(delta.is_finite(), "invalid jaw delta");
    let index = bind
        .bone_index("jaw")
        .ok_or_else(|| anyhow::anyhow!("jaw bone missing"))?;
    let head = bind.bone_head(index);
    Ok(delta.transform_point3(head) - head)
}

/// Build the SHA jaw pose from an evaluated angle and condyle translation.
/// The caller owns the calibration that supplies these values. Keeping this
/// helper here lets the same pose reach CPU probes and the GPU upload path.
pub fn jaw_pose(
    bind: &RigBind,
    angle_radians: f32,
    translation: Vec3,
) -> anyhow::Result<PoseState> {
    anyhow::ensure!(
        angle_radians.is_finite() && translation.is_finite(),
        "invalid jaw pose"
    );
    let index = bind
        .bone_index("jaw")
        .ok_or_else(|| anyhow::anyhow!("jaw bone missing"))?;
    let mut pose = PoseState::rest(bind.bone_count());
    pose.set_axis_rotation(index, 0, -angle_radians.to_degrees());
    pose.set_translation(index, translation);
    Ok(pose)
}

/// Evaluate the posed body directly from the reusable CPU skinning path.
pub fn skin_jaw(
    mesh: &BodyMesh,
    weights: &SkinWeights,
    bind: &RigBind,
    angle_radians: f32,
    translation: Vec3,
) -> anyhow::Result<Vec<Vec3>> {
    anyhow::ensure!(
        mesh.positions.len() == weights.per_vertex.len(),
        "mesh and weights differ"
    );
    let pose = jaw_pose(bind, angle_radians, translation)?;
    let joints = compute_joint_matrices(bind, &pose);
    let palette = palette_to_bone_indices(bind, weights);
    Ok(cpu_skin(mesh, weights, &joints, &palette))
}

/// Evaluate joint matrices `J_i = W_i · B_i⁻¹` for the current pose.
pub fn compute_joint_matrices(bind: &RigBind, pose: &PoseState) -> Vec<Mat4> {
    let n = bind.bone_count();
    let mut world = vec![Mat4::IDENTITY; n];
    let mut joints = Vec::with_capacity(n);
    // Bones are listed parents-before-children in the frozen spec order.
    for index in 0..n {
        let rotation = pose.rotation_quat(index);
        let scale = pose.scale(index);
        let mut local = bind.bind_local[index] * Mat4::from_quat(rotation);
        // ARP STRETCH_TO (NO_VOLUME): advance child origins along parent Y,
        // without passing a nonuniform scale into child rotation bases.
        if let Some(parent) = bind.parent_index[index] {
            local.w_axis.y *= pose.limb_lengths.get(parent).copied().unwrap_or(1.0);
        }
        // Uniform root scale: applied inside the bone's local frame so
        // children inherit it through `parent_world`. Rest pose keeps 1.0 and
        // therefore produces the exact same matrices as before.
        let local = if (scale - 1.0).abs() > 1e-6 {
            local * Mat4::from_scale(Vec3::splat(scale))
        } else {
            local
        };
        let parent_world = bind
            .parent_index
            .get(index)
            .and_then(|parent| parent.map(|parent| world[parent]))
            .unwrap_or(Mat4::IDENTITY);
        // 模型空间平移（SHA）：先绕骨 head 旋转，再整体平移。`jaw_open` 的
        // 髁突前移就靠它——纯旋转会让下巴向后缩而不是向前下张开。
        let translation = Mat4::from_translation(pose.translation(index));
        world[index] = translation * parent_world * local;
        let mut deform = world[index];
        deform.y_axis *= pose.limb_lengths.get(index).copied().unwrap_or(1.0);
        joints.push(deform * bind.bind_inverse[index]);
    }
    joints
}

/// Map the weight palette (23 deform bones) to whole-skeleton indices.
pub fn palette_to_bone_indices(bind: &RigBind, weights: &SkinWeights) -> Vec<usize> {
    weights
        .palette
        .iter()
        .map(|name| bind.bone_index(name).unwrap_or(0))
        .collect()
}

/// Linear-blend skinning on the CPU, in SHA space. Used by the headless pose
/// probes; the GPU path mirrors the same math in the vertex shader.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::DraftSkeleton;

    fn bind() -> RigBind {
        let skeleton = DraftSkeleton {
            status: crate::skeleton::RigStatus::Draft,
            character_height: 1.,
            bones: vec![crate::skeleton::SkeletonBone {
                name: "jaw".into(),
                parent: None,
                head: Vec3::ZERO,
                tail: Vec3::Y,
                deform: true,
                axes: Mat3::IDENTITY,
            }],
        };
        RigBind::build(&skeleton)
    }

    #[test]
    fn jaw_pose_converts_angle_and_translation() {
        let bind = bind();
        let pose = jaw_pose(&bind, 0.5, Vec3::new(0., -0.1, -0.2)).unwrap();
        assert!((pose.axis_degrees(0)[0] + 0.5_f32.to_degrees()).abs() < 1e-5);
        assert_eq!(pose.translation(0), Vec3::new(0., -0.1, -0.2));
        assert!(jaw_pose(&bind, f32::NAN, Vec3::ZERO).is_err());
    }

    #[test]
    fn faceit_delta_applies_to_matching_bone() {
        let bind = bind();
        let mut pose = PoseState::rest(bind.bone_count());
        apply_faceit_delta(
            &bind,
            &mut pose,
            "jaw",
            Mat4::from_translation(Vec3::new(0.2, 0., 0.)),
        )
        .unwrap();
        assert!((pose.translation(0).x - 0.2).abs() < 1e-6);
    }

    #[test]
    fn jaw_translation_uses_placed_head() {
        let bind = bind();
        let delta = Mat4::from_translation(Vec3::new(0.2, -0.1, 0.3));
        assert_eq!(
            jaw_translation_at_head(&bind, delta).unwrap(),
            delta.w_axis.truncate()
        );
    }

    #[test]
    fn skin_jaw_uses_pose_and_weights() {
        let bind = bind();
        let mesh = BodyMesh {
            positions: vec![Vec3::new(0., 1., 1.)],
            triangles: vec![],
        };
        let weights = SkinWeights {
            solver: "test".into(),
            palette: vec!["jaw".into()],
            per_vertex: vec![[
                Influence {
                    bone: 0,
                    weight: 1.0,
                },
                Influence {
                    bone: 0,
                    weight: 0.0,
                },
                Influence {
                    bone: 0,
                    weight: 0.0,
                },
                Influence {
                    bone: 0,
                    weight: 0.0,
                },
            ]],
            jaw_region: None,
        };
        let rest = skin_jaw(&mesh, &weights, &bind, 0., Vec3::ZERO).unwrap()[0];
        let moved = skin_jaw(&mesh, &weights, &bind, 0.5, Vec3::new(0., -0.1, 0.)).unwrap()[0];
        assert_eq!(rest, mesh.positions[0]);
        assert!(moved.distance(rest) > 0.1);
    }

    #[test]
    fn jaw_pose_requires_jaw_bone() {
        let skeleton = DraftSkeleton {
            status: crate::skeleton::RigStatus::Draft,
            character_height: 1.,
            bones: vec![],
        };
        assert!(jaw_pose(&RigBind::build(&skeleton), 0.2, Vec3::ZERO).is_err());
    }
}

pub fn cpu_skin(
    mesh: &BodyMesh,
    weights: &SkinWeights,
    joints: &[Mat4],
    palette_to_bone: &[usize],
) -> Vec<Vec3> {
    let mut skinned = Vec::with_capacity(mesh.positions.len());
    for (vertex_index, position) in mesh.positions.iter().enumerate() {
        let mut accumulated = Vec3::ZERO;
        for influence in &weights.per_vertex[vertex_index] {
            if influence.weight <= 1e-6 {
                continue;
            }
            let joint = joints
                .get(
                    palette_to_bone
                        .get(influence.bone as usize)
                        .copied()
                        .unwrap_or(0),
                )
                .copied()
                .unwrap_or(Mat4::IDENTITY);
            accumulated += joint.transform_point3(*position) * influence.weight;
        }
        skinned.push(accumulated);
    }
    skinned
}
