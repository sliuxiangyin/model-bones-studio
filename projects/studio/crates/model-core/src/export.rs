//! Write the evaluated rest mesh and ARP body skin as a self-contained GLB.

use crate::face::morph::MorphRuntime;
use crate::loader;
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec3};
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path};

mod glb;
mod skin;
mod source_targets;

pub fn export_glb(input: &Path, output: &Path) -> Result<Value> {
    export_checked(input, output, None)
}

pub fn export_checked(input: &Path, output: &Path, expected: Option<&[String]>) -> Result<Value> {
    ensure!(!output.try_exists()?, "输出文件已存在，请指定新路径");
    let (report, file) = build_glb(input)?;
    if let Some(names) = expected {
        ensure!(
            !names.is_empty() && report["targetNames"] == json!(names),
            "工程形态键与选择不一致，请重新生成"
        );
        ensure!(
            report["missingBones"] == json!([])
                && report["arpBoneCount"].as_u64().unwrap_or(0) > 0,
            "ARP 身体骨架不完整，缺失 {}，未导出",
            report["missingBones"]
        );
    }
    let mut output_file = fs::File::create_new(output)?;
    if let Err(error) = output_file
        .write_all(&file)
        .and_then(|_| output_file.sync_all())
    {
        drop(output_file);
        fs::remove_file(output)?;
        return Err(error.into());
    }
    Ok(report)
}

fn build_glb(input: &Path) -> Result<(Value, Vec<u8>)> {
    let character = loader::load_glb(input)?;
    let pages = project_pages(input, &character)?;
    build_with_pages(input, character, pages)
}

fn project_pages(input: &Path, character: &loader::LoadedCharacter) -> Result<Vec<MorphRuntime>> {
    use crate::{
        annotation::{face_annotation_points, lip_sides},
        face::{expression_set::ExpressionBatch, faceit::load_document},
        loader::expression_preview::{PreviewGeometry, unpack},
        project::{Group, paths_for},
    };
    let path = paths_for(input)?.file(Group::Morphs, "face-shapes-selected.bin");
    if !path.try_exists()? {
        return Ok(Vec::new());
    }
    let bytes = fs::read(path)?;
    let pages = unpack(&bytes)?;
    let plan = ExpressionBatch::plan(&pages.iter().map(|p| p.0).collect::<Vec<_>>())?;
    let mut rows = face_annotation_points(&load_document(input)?.context("缺少已保存的面部标注")?);
    lip_sides::append(input, &mut rows)?;
    let loc = loader::mouth::build_faceit_locators(character);
    let shell = loader::welded_head_shell(character).context("缺少形态键头壳")?;
    let geometry = PreviewGeometry::capture(character, shell).context("面部部件不完整")?;
    pages
        .into_iter()
        .zip(plan)
        .map(|((set, page), batch)| {
            let mut rt = geometry.decode_shapes(&rows, &loc, set, page)?;
            ensure!(
                rt.names.len() == batch.names.len() + 1 && rt.names[0] == "neutral",
                "形态键目录异常"
            );
            rt.names[1..].clone_from_slice(&batch.names);
            Ok(rt)
        })
        .collect()
}

/// 头壳睫毛法线端点修正（形态键导出准备，与骨架无关）。
fn prepare_blink(character: &loader::LoadedCharacter, pages: &mut [MorphRuntime]) -> Result<()> {
    if pages.is_empty() {
        return Ok(());
    }
    let (base, map) = loader::head_shell_morph_map(character).context("缺少头壳")?;
    let head = character
        .parts
        .iter()
        .find(|p| p.vertex_start == base && p.vertex_count == map.len())
        .context("头壳图元不匹配")?;
    for rt in pages {
        ensure!(
            rt.offsets.len() == character.vertices.len() + 1,
            "导出顶点数不匹配"
        );
        rt.add_blink_normals(
            &character.vertices[base..base + map.len()],
            &character.indices[head.index_start..head.index_start + head.index_count],
            base,
        );
    }
    Ok(())
}

fn build_with_pages(
    input: &Path,
    character: loader::LoadedCharacter,
    mut pages: Vec<MorphRuntime>,
) -> Result<(Value, Vec<u8>)> {
    let source = fs::read(input)?;
    let glb = gltf::binary::Glb::from_slice(&source)?;
    let original: Value = serde_json::from_slice(&glb.json)?;
    ensure!(
        original["buffers"]
            .as_array()
            .is_some_and(|b| b.len() == 1 && b[0].get("uri").is_none()),
        "导出要求单个内嵌二进制缓冲"
    );
    ensure!(
        !original["images"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|image| image.get("uri").is_some()),
        "导出要求内嵌贴图"
    );
    let preserved = source_targets::SourceTargets::load(&source, &original)?;
    let bin = glb.bin.context("缺少二进制数据")?.into_owned();
    let buffers = glb::Buffers::from_source(&original, bin)?;
    let body = crate::arp::body_source::export_body(input, &character)
        .context("ARP 身体导出准备失败")?;
    prepare_blink(&character, &mut pages)?;
    let pending: Vec<_> = character
        .classifications
        .iter()
        .filter(|p| !p.confirmed)
        .map(|p| format!("{}#{}", p.node, p.primitive))
        .collect();
    glb::write(glb::GlbScene {
        original,
        buffers,
        preserved,
        parts: character.parts,
        vertices: character.vertices,
        pages,
        body,
        legacy: Some(character.skeleton),
        pending,
    })
}

/// 测试辅助：绕过源 GLB 加载，直接用已构造的契约/顶点/形态键页写出 GLB。
#[cfg(test)]
pub(crate) fn write_scene_for_test(
    original: Value,
    parts: Vec<loader::MeshPart>,
    vertices: Vec<loader::Vertex>,
    pages: Vec<MorphRuntime>,
    body: crate::arp::body_export::BodyExport,
    legacy: Option<std::sync::Arc<crate::skeleton::DraftSkeleton>>,
) -> Result<(Value, Vec<u8>)> {
    let buffers = glb::Buffers::from_source(&original, Vec::new())?;
    glb::write(glb::GlbScene {
        original,
        buffers,
        preserved: None,
        parts,
        vertices,
        pages,
        body,
        legacy,
        pending: Vec::new(),
    })
}

#[cfg(test)]
mod verify;

#[cfg(test)]
mod head_joint_tests;

#[cfg(test)]
mod arp_faceit_joint;

#[cfg(test)]
mod tests;
