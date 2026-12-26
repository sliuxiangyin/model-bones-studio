//! Read-only geometry and GPU morph assembly for the annotation drawer.
use super::{LoadedCharacter, WeldedShell, head_shell_part, mouth};
use crate::{
    annotation::AnnotationPoint,
    face::{
        jaw_package::draft_points,
        morph::MorphRuntime,
        morph_bake::{ClassicBinding, ClassicMesh, ClassicPart},
        parts::PartKind,
        rig_fit::{ClassicConstraints, FaceItAssets, LocatorInputs},
    },
};
use anyhow::{Context, Result, ensure};
use glam::Vec3;

#[path = "expression_asset.rs"]
mod asset;

#[derive(Debug)]
pub struct PreviewGeometry {
    total: usize,
    base: usize,
    map: Vec<u32>,
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    oral: Vec<mouth::MouthPart>,
    eyes: Vec<EyePart>,
}

#[derive(Debug)]
struct EyePart {
    base: usize,
    kind: PartKind,
    positions: Vec<Vec3>,
}

impl PreviewGeometry {
    pub fn control_targets(&self) -> Vec<(String, std::ops::Range<usize>)> {
        let mut parts = vec![("主体".into(), self.base..self.base + self.map.len())];
        parts.extend(self.oral.iter().map(|p| {
            (
                format!("{:?} · {}", p.kind, p.gpu_base),
                p.gpu_base..p.end(),
            )
        }));
        parts.extend(self.eyes.iter().map(|p| {
            (
                format!("{:?} · {}", p.kind, p.base),
                p.base..p.base + p.positions.len(),
            )
        }));
        parts
    }
    pub fn mask_controls(
        &self,
        src: &MorphRuntime,
        excluded: &std::collections::BTreeSet<String>,
    ) -> Result<MorphRuntime> {
        let mut masked = src.clone();
        for (name, range) in self.control_targets() {
            if excluded.contains(&name) {
                let a = *src.offsets.get(range.start).context("目标起点越界")? as usize;
                let b = *src.offsets.get(range.end).context("目标终点越界")? as usize;
                for e in masked.entries.get_mut(a..b).context("目标数据越界")? {
                    e[..3].fill(0.);
                }
            }
        }
        Ok(masked)
    }
    #[cfg(test)]
    pub(crate) fn sample(
        positions: Vec<Vec3>,
        triangles: Vec<[u32; 3]>,
        mut oral: Vec<mouth::MouthPart>,
    ) -> Self {
        let mut map: Vec<_> = (0..positions.len() as u32).collect();
        map.push(0);
        let mut total = 2 + map.len();
        for p in &mut oral {
            p.gpu_base = total + 1;
            total = p.end();
        }
        Self {
            total: total + 1,
            base: 2,
            map,
            positions,
            triangles,
            oral,
            eyes: vec![],
        }
    }

    pub fn capture(loaded: &LoadedCharacter, shell: WeldedShell) -> Option<Self> {
        let base = head_shell_part(&loaded.parts)?.vertex_start;
        let mut eyes = Vec::new();
        for c in &loaded.classifications {
            if !matches!(c.kind, PartKind::EyeLeft | PartKind::EyeRight) {
                continue;
            }
            let p = loaded
                .parts
                .iter()
                .find(|p| p.node == c.node && p.primitive == c.primitive)?;
            if p.vertex_count == 0
                || p.vertex_start.checked_add(p.vertex_count)? > loaded.vertices.len()
            {
                return None;
            }
            eyes.push(EyePart {
                base: p.vertex_start,
                kind: c.kind,
                positions: mouth::positions(p, loaded).collect(),
            });
        }
        Some(Self {
            total: loaded.vertices.len(),
            base,
            map: shell.raw_to_welded,
            positions: shell.mesh.positions,
            triangles: shell.mesh.triangles,
            oral: mouth::mouth_parts(loaded),
            eyes,
        })
    }

    pub fn bake(&self, rows: &[AnnotationPoint], locators: &LocatorInputs) -> Result<MorphRuntime> {
        self.bake_set(
            rows,
            locators,
            crate::face::expression_set::ExpressionSet::Arkit,
        )
    }
    pub fn bake_set(
        &self,
        rows: &[AnnotationPoint],
        locators: &LocatorInputs,
        set: crate::face::expression_set::ExpressionSet,
    ) -> Result<MorphRuntime> {
        let assets = FaceItAssets::load()?;
        let template = ClassicConstraints::embedded(&assets)?;
        let binding = ClassicBinding::fit(&assets, &template, &draft_points(rows)?, locators)?;
        let file = set.file()?;
        let frames = binding.graph().classic_local_peaks(&file)?;
        // GPU bases are unique primitive identifiers within this in-memory snapshot.
        let part = |node, mesh| ClassicPart {
            node,
            primitive: 0,
            mesh,
        };
        let mut parts = vec![part(
            self.base,
            ClassicMesh::Head(&self.positions, &self.triangles),
        )];
        parts.extend(
            self.oral
                .iter()
                .map(|p| part(p.gpu_base, ClassicMesh::Mouth(p))),
        );
        for p in &self.eyes {
            let mesh = match p.kind {
                PartKind::EyeLeft => ClassicMesh::LeftEye(&p.positions),
                PartKind::EyeRight => ClassicMesh::RightEye(&p.positions),
                _ => anyhow::bail!("眼部图元类型异常"),
            };
            parts.push(part(p.base, mesh));
        }
        let mut baked = binding.bake_parts(&parts, &frames, 0.)?;
        baked.sort_by_key(|p| p.node);
        let mut chunks = Vec::new();
        for p in baked {
            let identity;
            let map = if p.node == self.base {
                &self.map
            } else {
                identity = (0..p.morphs.vertex_count as u32).collect::<Vec<_>>();
                &identity
            };
            let chunk = MorphRuntime::build(&p.morphs, map, 0, map.len())?;
            ensure!(
                chunk.names.iter().eq(frames.iter().map(|f| &f.label)),
                "表情顺序不匹配"
            );
            chunks.push((p.node, chunk));
        }
        merge(self.total, chunks)
    }
}

fn merge(total: usize, chunks: Vec<(usize, MorphRuntime)>) -> Result<MorphRuntime> {
    let names = chunks.first().context("缺少表情图元")?.1.names.clone();
    let mut out = MorphRuntime {
        names,
        offsets: vec![0],
        entries: vec![],
        touched_vertices: 0,
        max_entries_per_vertex: 0,
    };
    for (base, chunk) in chunks {
        ensure!(
            chunk.names == out.names && !chunk.offsets.is_empty(),
            "图元表情表不一致"
        );
        ensure!(
            base >= out.offsets.len() - 1
                && base
                    .checked_add(chunk.offsets.len() - 1)
                    .is_some_and(|end| end <= total),
            "预览图元重叠或越界"
        );
        ensure!(
            chunk.entries.iter().flatten().all(|x| x.is_finite()),
            "无效表情位移"
        );
        let start = u32::try_from(out.entries.len())?;
        out.offsets.resize(base + 1, start);
        for offset in chunk.offsets.into_iter().skip(1) {
            out.offsets
                .push(start.checked_add(offset).context("形态键偏移溢出")?);
        }
        out.entries.extend(chunk.entries);
        out.touched_vertices += chunk.touched_vertices;
        out.max_entries_per_vertex = out.max_entries_per_vertex.max(chunk.max_entries_per_vertex);
    }
    out.offsets
        .resize(total + 1, u32::try_from(out.entries.len())?);
    Ok(out)
}
