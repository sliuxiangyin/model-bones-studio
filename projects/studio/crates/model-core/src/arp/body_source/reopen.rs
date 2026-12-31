//! Compare the reopened runtime hierarchy with a fresh fit from saved landmarks.
use super::{DeformRig, EditRig};
use anyhow::{Context, Result, ensure};
use std::{fs, path::Path};

pub(super) fn verify(input: &Path, rig: &EditRig, scale: f32, path: &Path) -> Result<()> {
    let mut loaded = crate::loader::load_glb(input)?;
    let summary = crate::arp::runtime::attach_runtime_rig(input, &mut loaded)?;
    ensure!(summary.attachment_error.is_none());
    let deform = DeformRig::from_edit(rig);
    ensure!(summary.arp_bones == deform.len());
    let mut rows = Vec::new();
    for bone in deform.bones() {
        let edit = rig.bone(rig.index_of(&bone.name).context("missing edit bone")?);
        let runtime = loaded
            .skeleton
            .bone(&bone.name)
            .context("missing runtime bone")?;
        let parent = bone.parent.map(|i| deform.bones()[i].name.as_str());
        ensure!(
            runtime.deform && runtime.parent.as_deref() == parent,
            "{} parent",
            bone.name
        );
        ensure!(
            runtime.head.distance(bone.head * scale) < 1e-5
                && runtime.tail.distance(bone.tail * scale) < 1e-5,
            "{} endpoints",
            bone.name
        );
        let axes = glam::Mat3::from_cols_array_2d(&bone.matrix());
        ensure!(runtime.axes.abs_diff_eq(axes, 1e-5), "{} axes", bone.name);
        rows.push(serde_json::json!({
            "name": bone.name, "parent": edit.parent.map(|i| &rig.bone(i).name),
            "connect": edit.connect, "runtime_parent": parent,
            "head": (runtime.head / scale).to_array(), "tail": (runtime.tail / scale).to_array(),
            "roll": bone.roll, "x_axis": runtime.axes.x_axis.to_array(),
            "z_axis": runtime.axes.z_axis.to_array(),
        }));
    }
    serde_json::to_writer(fs::File::create_new(path)?, &rows)?;
    Ok(())
}
