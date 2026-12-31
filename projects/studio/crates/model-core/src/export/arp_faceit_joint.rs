use super::project_pages;
use crate::{
    face_bones::glb_point_to_sha,
    loader::{self, Vertex},
    pose::{PoseState, RigBind, compute_joint_matrices},
};
use anyhow::{Context, Result, ensure};
use glam::{Mat3, Mat4, Vec3};
use std::path::Path;

#[test]
#[ignore = "requires an isolated annotated ARP project with saved FaceIt expression pages"]
fn arp_faceit_body_pose_with_expressions() -> Result<()> {
    let path = crate::runtime::test_model_path()?;
    let mut loaded = loader::load_glb(&path)?;
    let pages = if std::env::var_os("ARP_FACEIT_REBAKE").is_some() {
        vec![bake_arkit(&path, &loaded)?]
    } else {
        project_pages(&path, &loaded)?
    };
    let (page, jaw, blink) = pages
        .iter()
        .find_map(|page| {
            Some((
                page,
                page.index_of("jawOpen")?,
                page.index_of("eyeBlinkLeft")?,
            ))
        })
        .context("missing FaceIt jawOpen and eyeBlinkLeft page")?;
    crate::arp::runtime::attach_runtime_rig(&path, &mut loaded)?;
    let bind = RigBind::build(&loaded.skeleton);
    let head = bind.bone_index("head.x").context("missing ARP head.x")?;
    let mut head_subtree = vec![false; bind.bone_count()];
    for (i, parent) in bind.parent_index.iter().enumerate() {
        head_subtree[i] = i == head || parent.is_some_and(|parent| head_subtree[parent]);
    }
    let rest = PoseState::rest(bind.bone_count());
    let neutral = compute_joint_matrices(&bind, &rest);
    let mut pose = rest;
    pose.apply_arp_cog(
        &bind,
        Vec3::new(0.03, -0.02, -0.09),
        Mat3::from_rotation_z(0.17),
    );
    for (name, rotation) in [
        ("spine_03.x", Mat3::from_rotation_y(0.18)),
        ("neck.x", Mat3::from_rotation_z(-0.15)),
        ("head.x", Mat3::from_rotation_x(0.31)),
    ] {
        let bone = bind
            .bone_index(name)
            .with_context(|| format!("missing {name}"))?;
        let before = pose.clone();
        pose.rotate_arp_local(&bind, bone, rotation);
        pose.update_arp_rotation(&bind, &before, bone);
    }
    let posed = compute_joint_matrices(&bind, &pose);
    let carry = posed[head] * neutral[head].inverse();
    let mut peaks = [0.0_f32; 3];
    let mut covered = [0_usize; 3];
    let count = loaded.vertices.len();
    ensure!(page.offsets.len() == count + 1);
    for (index, v) in loaded.vertices.iter().enumerate() {
        let entries = &page.entries[page.offsets[index] as usize..page.offsets[index + 1] as usize];
        let delta = |channel: usize| {
            entries
                .iter()
                .filter(|e| e[3] as usize == channel)
                .map(|e| Vec3::new(e[0], e[1], e[2]))
                .sum::<Vec3>()
        };
        let baseline = delta(0);
        let jaw_motion = 0.75 * (delta(jaw) - baseline);
        let blink_motion = 0.65 * (delta(blink) - baseline);
        let motions = [jaw_motion, blink_motion, jaw_motion + blink_motion];
        let point = glb_point_to_sha(Vec3::from_array(v.position)) + baseline;
        let row: Vec<_> = loaded
            .full_skin
            .get(&index)
            .cloned()
            .unwrap_or_else(|| slots(v));
        if row.is_empty()
            || !row
                .iter()
                .all(|&(bone, weight)| weight == 0.0 || head_subtree[bone])
        {
            continue;
        }
        for (i, motion) in motions
            .into_iter()
            .enumerate()
            .filter(|(_, motion)| motion.length() > 1e-5)
        {
            let expression_point = point + motion;
            let expected = carry.transform_point3(skin(expression_point, &row, &neutral));
            let actual = skin(expression_point, &row, &posed);
            let error = expected.distance(actual);
            ensure!(error.is_finite());
            covered[i] += 1;
            peaks[i] = peaks[i].max(error);
        }
    }
    eprintln!(
        "jawOpen/eyeBlinkLeft/combined head-subtree vertices {covered:?}; max error {peaks:?} m"
    );
    ensure!(covered.iter().all(|&count| count > 0) && peaks.iter().all(|&error| error < 1e-5));
    Ok(())
}

fn bake_arkit(
    path: &Path,
    loaded: &loader::LoadedCharacter,
) -> Result<crate::face::morph::MorphRuntime> {
    let document = crate::face::faceit::load_document(path)?.context("missing face landmarks")?;
    let mut annotations = crate::annotation::face_annotation_points(&document);
    crate::annotation::lip_sides::append(path, &mut annotations)?;
    let shell = loader::welded_head_shell(loaded).context("missing FaceIt head shell")?;
    let geometry = loader::expression_preview::PreviewGeometry::capture(loaded, shell)
        .context("missing FaceIt geometry")?;
    geometry.bake(&annotations, &loader::mouth::build_faceit_locators(loaded))
}

fn slots(v: &Vertex) -> Vec<(usize, f32)> {
    v.joints
        .into_iter()
        .zip(v.weights)
        .filter(|&(_, w)| w > 0.0)
        .map(|(j, w)| (j as usize, w))
        .collect()
}

fn skin(point: Vec3, row: &[(usize, f32)], joints: &[Mat4]) -> Vec3 {
    row.iter()
        .map(|&(i, w)| joints[i].transform_point3(point) * w)
        .sum()
}
