//! Read-only geometry and GPU morph assembly for the annotation drawer.
use super::{LoadedCharacter, WeldedShell, head_shell_part, mouth};
use crate::{
    annotation::AnnotationPoint,
    face::{
        expression_set::{ExpressionBatch, ExpressionSet},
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
#[path = "jaw_line.rs"]
mod jaw_line;
pub use asset::{pack, unpack};

#[derive(Debug)]
pub struct PreviewGeometry {
    neck_cache: jaw_line::MarkerCache,
    pub picker: super::face_regions::PickMesh,
    order: Vec<u32>,
    layout_error: Option<String>,
    pub options: super::FaceOptions,
    total: usize,
    base: usize,
    map: Vec<u32>,
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    oral: Vec<mouth::MouthPart>,
    missing_oral: bool,
    eyes: Vec<EyePart>,
}

#[derive(Debug)]
struct EyePart {
    base: usize,
    kind: PartKind,
    sides: Vec<bool>,
    positions: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
}

fn layout_error(m: &LoadedCharacter) -> Option<String> {
    use super::MeshLayout;
    for (layout, a, b, pair, label) in [
        (
            m.face_options.eyes,
            PartKind::EyeLeft,
            PartKind::EyeRight,
            PartKind::Eyeball,
            "眼球",
        ),
        (
            m.face_options.teeth,
            PartKind::TeethUpper,
            PartKind::TeethLower,
            PartKind::Teeth,
            "牙齿",
        ),
    ] {
        if layout == MeshLayout::Auto {
            continue;
        }
        let mut nodes = std::collections::HashSet::new();
        let mut sides = [false; 2];
        let mut shared = false;
        for c in &m.classifications {
            let k = c.resolved_kind();
            if [a, b, pair].contains(&k) {
                nodes.insert(&c.node);
                sides[0] |= k == a;
                sides[1] |= k == b;
                shared |= k == pair;
            }
        }
        if nodes.is_empty() {
            continue;
        }
        if layout == MeshLayout::Separate && (shared || nodes.len() != 2 || sides != [true, true]) {
            return Some(format!("请分别指定两个独立的{label}网格"));
        }
        if layout == MeshLayout::Combined
            && (nodes.len() != 1 || (!shared && sides != [true, true]))
        {
            return Some(format!("请指定一个合并的{label}网格，并检查分组"));
        }
        if pair == PartKind::Teeth && shared {
            return Some("合并牙齿仍有未分组顶点，请用连通区域或局部选择指定上下牙".into());
        }
    }
    None
}
impl EyePart {
    fn classic_mesh(&self) -> Result<ClassicMesh<'_>> {
        Ok(match self.kind {
            PartKind::Eyeball => {
                ensure!(
                    self.sides.len() == self.positions.len()
                        && self.sides.contains(&true)
                        && self.sides.contains(&false),
                    "无法区分共用网格的左右眼，请检查眼部标注和部件指定"
                );
                ClassicMesh::SharedEyes(&self.positions, &self.sides)
            }
            PartKind::EyeOtherLeft | PartKind::EyeLeft => ClassicMesh::LeftEye(&self.positions),
            PartKind::EyeOtherRight | PartKind::EyeRight => ClassicMesh::RightEye(&self.positions),
            PartKind::FacialHair | PartKind::Brow => {
                ClassicMesh::FacialHair(&self.positions, &self.triangles)
            }
            PartKind::Lash => {
                ensure!(
                    !self.triangles.is_empty(),
                    "睫毛图元 {} 的三角形无效，请检查部件指定",
                    self.base
                );
                ClassicMesh::Eyelashes(&self.positions, &self.triangles)
            }
            _ => anyhow::bail!("眼部图元类型异常"),
        })
    }
}

impl PreviewGeometry {
    fn validate_parts(&self) -> Result<()> {
        ensure!(
            !self.missing_oral,
            "已指定的牙齿或舌头图元不完整，请检查部件和三角形索引"
        );
        if let Some(msg) = &self.layout_error {
            anyhow::bail!("{msg}")
        }
        for p in &self.eyes {
            p.classic_mesh()?;
        }
        let mut targets = self.control_targets();
        targets.sort_by_key(|(_, range)| range.start);
        let mut end = 0;
        for (name, range) in targets {
            ensure!(
                range.start >= end && !range.is_empty() && range.end <= self.total,
                "{name} 顶点区间重叠或越界"
            );
            end = range.end;
        }
        Ok(())
    }

    /// Report stationary secondary primitives in the saved page, including on reopen.
    pub fn stationary_attachments(&self, mesh: &MorphRuntime) -> Vec<String> {
        self.eyes
            .iter()
            .filter_map(|p| {
                let label = match p.kind {
                    PartKind::Lash => "睫毛",
                    PartKind::Brow => "眉毛",
                    PartKind::FacialHair => "面部毛发",
                    _ => return None,
                };
                (p.base..p.base + p.positions.len())
                    .all(|i| {
                        let i = self.order.get(i).map_or(i, |v| *v as usize);
                        mesh.entries[mesh.offsets[i] as usize..mesh.offsets[i + 1] as usize]
                            .iter()
                            .all(|e| e[..3].iter().all(|&x| x == 0.))
                    })
                    .then(|| format!("{label}（{} 顶点）", p.positions.len()))
            })
            .collect()
    }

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
            neck_cache: Default::default(),
            picker: Default::default(),
            order: vec![],
            layout_error: None,
            options: Default::default(),
            total: total + 1,
            base: 2,
            map,
            positions,
            triangles,
            oral,
            missing_oral: false,
            eyes: vec![],
        }
    }

    pub fn capture(loaded: &LoadedCharacter, shell: WeldedShell) -> Option<Self> {
        let picker = super::face_regions::PickMesh::new(loaded);
        if !loaded.face_options.regions.is_empty() {
            let (view, order) = super::face_regions::split(loaded)?;
            let shell = super::welded_head_shell(&view)?;
            let mut geo = Self::capture_view(&view, shell, picker)?;
            geo.order = order;
            geo.options = loaded.face_options.clone();
            return Some(geo);
        }
        Self::capture_view(loaded, shell, picker)
    }
    fn capture_view(
        loaded: &LoadedCharacter,
        shell: WeldedShell,
        picker: super::face_regions::PickMesh,
    ) -> Option<Self> {
        let base = head_shell_part(&loaded.parts)?.vertex_start;
        let mut eyes = Vec::new();
        for c in &loaded.classifications {
            let kind = c.resolved_kind();
            if !kind.is_eye()
                && !matches!(kind, PartKind::EyeOtherLeft | PartKind::EyeOtherRight)
                && !matches!(kind, PartKind::Lash | PartKind::Brow | PartKind::FacialHair)
            {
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
            let positions: Vec<_> = mouth::positions(p, loaded).collect();
            let sides = if kind == PartKind::Eyeball {
                mouth::eye_sides(loaded, kind, &positions)
            } else {
                Vec::new()
            };
            eyes.push(EyePart {
                base: p.vertex_start,
                kind,
                sides,
                positions,
                triangles: if matches!(kind, PartKind::Lash | PartKind::Brow | PartKind::FacialHair)
                {
                    mouth::local_triangles(p, loaded).unwrap_or_default()
                } else {
                    Vec::new()
                },
            });
        }
        let oral = mouth::mouth_parts(loaded);
        let assigned = loaded
            .classifications
            .iter()
            .filter(|c| {
                matches!(
                    c.kind,
                    PartKind::TeethUpper | PartKind::TeethLower | PartKind::Tongue
                )
            })
            .count();
        Some(Self {
            neck_cache: Default::default(),
            picker,
            order: Vec::new(),
            layout_error: layout_error(loaded),
            options: loaded.face_options.clone(),
            total: loaded.vertices.len(),
            base,
            map: shell.raw_to_welded,
            positions: shell.mesh.positions,
            triangles: shell.mesh.triangles,
            missing_oral: oral.len() != assigned,
            oral,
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
        let mut batches = self.bake_sets(rows, locators, &[set])?;
        Ok(batches.pop().context("缺少表情结果")?.1)
    }

    /// Fit once. Each GPU page keeps its local names for single-set asset recovery.
    /// Batch names correspond to runtime slots 1.., in FaceIt append order.
    pub fn bake_sets(
        &self,
        rows: &[AnnotationPoint],
        locators: &LocatorInputs,
        sets: &[ExpressionSet],
    ) -> Result<Vec<(ExpressionBatch, MorphRuntime)>> {
        self.map_baked_sets(
            rows,
            locators,
            sets,
            |_| {},
            |batch, mesh| Ok((batch, mesh)),
        )
    }

    /// Consume each page before computing the next, keeping only the encoded results.
    pub fn map_baked_sets<T>(
        &self,
        rows: &[AnnotationPoint],
        locators: &LocatorInputs,
        sets: &[ExpressionSet],
        mut progress: impl FnMut(ExpressionSet),
        mut consume: impl FnMut(ExpressionBatch, MorphRuntime) -> Result<T>,
    ) -> Result<Vec<T>> {
        let available = ExpressionSet::available(sets, locators.tongue.is_some());
        if !sets.is_empty() && available.is_empty() {
            return Ok(Vec::new());
        }
        self.validate_parts()?;
        let plan = ExpressionBatch::plan(&available)?;
        let assets = FaceItAssets::load()?;
        let template = ClassicConstraints::embedded(&assets)?;
        let binding = ClassicBinding::fit(&assets, &template, &draft_points(rows)?, locators)?;
        plan.into_iter()
            .map(|batch| {
                progress(batch.set);
                let runtime = self
                    .bake_bound(&binding, batch.set, !self.options.auto_weights)
                    .with_context(|| format!("烘焙 {} 失败", batch.set.label()))?;
                ensure!(
                    runtime.names.len() == batch.names.len() + 1
                        && runtime.names.len() <= crate::face::morph::MORPH_WEIGHT_SLOTS
                        && runtime.names[0] == "neutral",
                    "预览形态键槽位不匹配"
                );
                consume(batch, runtime)
            })
            .collect()
    }

    fn bake_bound(
        &self,
        binding: &ClassicBinding,
        set: ExpressionSet,
        transfer: bool,
    ) -> Result<MorphRuntime> {
        let file = set.file()?;
        let mut frames = binding.graph().classic_local_peaks(&file)?;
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
            parts.push(part(p.base, p.classic_mesh()?));
        }
        let mut baked = binding.bake_secondary(&parts, &frames, 0., transfer)?;
        if self.options.jaw_enhanced && set == ExpressionSet::Arkit {
            binding.enhance_jaw(&mut frames, &parts, &mut baked)?;
            let jaw = baked[0]
                .morphs
                .shapes
                .iter_mut()
                .find(|s| s.name == "jawOpen")
                .context("头壳缺少张嘴形态键")?;
            self.apply_jaw_line(binding.jaw_points(), jaw)?;
        }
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
        Ok(super::face_regions::scatter(
            relative_keys(merge(self.total, chunks)?)?,
            &self.order,
        ))
    }
}

// FaceIt bake/bake_shapekeys_operators.py: basis + expression - evaluated rest,
// followed by basis + mouthClose - jawOpen. Entries are displacements from basis.
fn relative_keys(mesh: MorphRuntime) -> Result<MorphRuntime> {
    ensure!(mesh.index_of("neutral") == Some(0), "缺少中性姿态");
    let pair = mesh.index_of("mouthClose").zip(mesh.index_of("jawOpen"));
    let mut values = vec![[0f32; 3]; mesh.names.len()];
    let mut offsets = Vec::with_capacity(mesh.offsets.len());
    let mut entries = Vec::with_capacity(mesh.entries.len());
    let mut max_entries_per_vertex = 0;
    let mut touched_vertices = 0;
    offsets.push(0u32);
    for span in mesh.offsets.windows(2) {
        if span[0] == span[1] {
            offsets.push(*offsets.last().unwrap());
            continue;
        }
        values.fill([0.; 3]);
        for &[x, y, z, id] in &mesh.entries[span[0] as usize..span[1] as usize] {
            ensure!(
                id >= 0. && id.fract() == 0. && (id as usize) < values.len(),
                "预设包含非表情通道"
            );
            values[id as usize] = [x, y, z];
        }
        let rest = values[0];
        for v in &mut values[1..] {
            for k in 0..3 {
                v[k] -= rest[k];
            }
        }
        if let Some((close, open)) = pair {
            for k in 0..3 {
                values[close][k] -= values[open][k];
            }
        }
        for (id, &v) in values.iter().enumerate().skip(1) {
            if v != [0.; 3] {
                entries.push([v[0], v[1], v[2], id as f32]);
            }
        }
        let end = u32::try_from(entries.len())?;
        let count = end - offsets.last().unwrap();
        max_entries_per_vertex = max_entries_per_vertex.max(count);
        touched_vertices += usize::from(count != 0);
        offsets.push(end);
    }
    Ok(MorphRuntime {
        names: mesh.names,
        offsets,
        entries,
        max_entries_per_vertex,
        touched_vertices,
    })
}

#[test]
fn faceit_relative_basis_and_mouth_close() -> Result<()> {
    let mesh = MorphRuntime {
        names: ["neutral", "mouthClose", "jawOpen", "blink"]
            .map(String::from)
            .to_vec(),
        offsets: vec![0, 3, 4, 4],
        entries: vec![
            [1., 0., 0., 0.],
            [6., 0., 0., 1.],
            [4., 0., 0., 2.],
            [0., 3., 0., 2.],
        ],
        max_entries_per_vertex: 3,
        touched_vertices: 2,
    };
    let keys = relative_keys(mesh)?;
    assert_eq!(keys.offsets, [0, 3, 5, 5]);
    assert_eq!(
        keys.entries,
        [
            [2., 0., 0., 1.],
            [3., 0., 0., 2.],
            [-1., 0., 0., 3.],
            [0., -3., 0., 1.],
            [0., 3., 0., 2.]
        ]
    );
    Ok(())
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
