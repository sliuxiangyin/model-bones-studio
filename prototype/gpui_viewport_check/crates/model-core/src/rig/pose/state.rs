//! Pose state, bind matrices, joint evaluation and CPU skinning.
//!
//! All math happens in character-local SHA space. See `super` docs for conventions.

use glam::{Mat3, Mat4, Quat, Vec3};

use crate::skeleton::DraftSkeleton;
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
}

impl PoseState {
    pub fn rest(bone_count: usize) -> Self {
        Self {
            angles: vec![[0.0; 3]; bone_count],
            translations: vec![Vec3::ZERO; bone_count],
            scales: vec![1.0; bone_count],
        }
    }

    pub fn reset_bone(&mut self, index: usize) {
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
            *slot = if scale.is_finite() { scale.max(0.05) } else { 1.0 };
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
pub struct RigBind {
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

/// Rest-space eye transforms: SHA forward is -Y, up is +Z, character left is +X.
pub fn gaze(bind: &RigBind, names: &[String], weights: &[f32]) -> Vec<(usize, Mat4)> {
    let mut angles = [[0.0f32; 2]; 2];
    for (name, &w) in names.iter().zip(weights) {
        if w == 0.0 || !w.is_finite() {
            continue;
        }
        let Some(key) = name.strip_prefix("eyeLook") else {
            continue;
        };
        let (side, dir) = if let Some(k) = key.strip_suffix("Left") {
            (0, k)
        } else if let Some(k) = key.strip_suffix("Right") {
            (1, k)
        } else {
            continue;
        };
        let [yaw, pitch] = &mut angles[side];
        match dir {
            "Out" => *yaw += 28.0 * w,
            "In" => *yaw -= 28.0 * w,
            "Up" => *pitch -= 20.0 * w,
            "Down" => *pitch += 25.0 * w,
            _ => (),
        }
    }
    angles
        .into_iter()
        .enumerate()
        .filter_map(|(side, [yaw, pitch])| {
            if yaw == 0.0 && pitch == 0.0 {
                return None;
            }
            let i = bind.bone_index(["eye_l", "eye_r"][side])?;
            let c = bind.bone_head(i);
            let r = Mat4::from_rotation_z(yaw.to_radians() * [1., -1.][side])
                * Mat4::from_rotation_x(pitch.to_radians());
            Some((
                i,
                Mat4::from_translation(c) * r * Mat4::from_translation(-c),
            ))
        })
        .collect()
}

pub fn facial_joints(
    bind: &RigBind,
    pose: &PoseState,
    names: &[String],
    weights: &[f32],
) -> Vec<Mat4> {
    let mut joints = compute_joint_matrices(bind, pose);
    for (i, rotation) in gaze(bind, names, weights) {
        joints[i] *= rotation;
    }
    joints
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
        let local = bind.bind_local[index] * Mat4::from_quat(rotation);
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
        joints.push(world[index] * bind.bind_inverse[index]);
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
