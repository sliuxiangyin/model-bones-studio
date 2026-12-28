//! Versioned little-endian CSR deltas. Bind them to the exact source geometry and draft.
use super::*;
use crate::face::expression_set::ExpressionSet;
use sha2::{Digest, Sha256};

#[test]
fn faceit_secondary_defaults_and_explicit_modes() -> Result<()> {
    use crate::loader::FaceOptions;
    assert!(FaceOptions::default().auto_weights);
    assert!(serde_json::from_str::<FaceOptions>("{}")?.auto_weights);
    for auto_weights in [false, true] {
        let options = FaceOptions {
            auto_weights,
            ..Default::default()
        };
        let saved = serde_json::to_vec(&options)?;
        assert_eq!(serde_json::from_slice::<FaceOptions>(&saved)?, options);
    }
    Ok(())
}

#[test]
fn eyelash_geometry_routes_and_invalidates_asset() -> Result<()> {
    let mut g =
        PreviewGeometry::sample(vec![Vec3::ZERO, Vec3::X, Vec3::Y], vec![[0, 1, 2]], vec![]);
    let loc = LocatorInputs::default();
    let header = |g: &PreviewGeometry| g.asset_header(&[], &loc, &[]);
    let original = header(&g)?;
    let base = g.total;
    for (i, kind) in [
        PartKind::EyeLeft,
        PartKind::EyeRight,
        PartKind::Lash,
        PartKind::Lash,
    ]
    .into_iter()
    .enumerate()
    {
        g.eyes.push(EyePart {
            base: base + i * 3,
            sides: Vec::new(),
            kind,
            positions: g.positions.clone(),
            triangles: vec![[0, 1, 2]],
        });
        g.total += 3;
    }
    assert!(matches!(g.eyes[0].classic_mesh()?, ClassicMesh::LeftEye(_)));
    assert!(matches!(
        g.eyes[1].classic_mesh()?,
        ClassicMesh::RightEye(_)
    ));
    assert!(matches!(
        g.eyes[2].classic_mesh()?,
        ClassicMesh::Eyelashes(_, _)
    ));
    let saved = header(&g)?;
    g.options.auto_weights = !g.options.auto_weights;
    assert_ne!(saved, header(&g)?);
    g.options.auto_weights = !g.options.auto_weights;
    assert_eq!(saved, header(&g)?);
    assert_ne!(saved, original);
    g.eyes[3].triangles[0].swap(1, 2);
    assert_ne!(saved, header(&g)?);
    g.eyes[3].base -= 1;
    assert!(header(&g).is_err());
    g.eyes[3].base += 1;
    g.eyes[3].triangles.clear();
    assert!(header(&g).is_err());
    g.eyes.clear();
    g.missing_oral = true;
    assert!(header(&g).is_err());
    Ok(())
}

impl PreviewGeometry {
    fn asset_header(
        &self,
        points: &[Vec3],
        loc: &LocatorInputs,
        names: &[String],
    ) -> Result<Vec<u8>> {
        self.validate_parts()?;
        let mut hash = Sha256::new();
        let mut add = |bytes: &[u8]| {
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        };
        add(&serde_json::to_vec(&(self.total, self.base, names))?);
        if self.options.jaw_enhanced && names.iter().any(|s| s == "jawOpen") {
            add(b"studio-jaw-line-90-lip-arc-v2");
            add(&serde_json::to_vec(&self.options.neck_anchor)?);
        }
        add(bytemuck::cast_slice(points));
        add(bytemuck::cast_slice(&self.map));
        if !self.order.is_empty() {
            add(bytemuck::cast_slice(&self.order));
        }
        add(bytemuck::cast_slice(&self.positions));
        add(bytemuck::cast_slice(&self.triangles));
        // Preserve existing automatic-mode signatures. Manual empties are independent inputs.
        for (tag, position) in [
            (102u8, loc.jaw_pivot),
            (106, loc.upper_locator),
            (107, loc.lower_locator),
        ] {
            if let Some(p) = position {
                add(&[tag]);
                add(bytemuck::bytes_of(&p));
            }
        }
        for positions in [
            loc.eye_pivot_l.as_slice(),
            loc.eye_pivot_r.as_slice(),
            loc.upper_teeth.as_deref().unwrap_or_default(),
            loc.lower_teeth.as_deref().unwrap_or_default(),
            loc.tongue.as_deref().unwrap_or_default(),
        ] {
            add(bytemuck::cast_slice(positions));
        }
        for p in &self.oral {
            add(format!("{:?}", p.kind).as_bytes());
            add(&serde_json::to_vec(&(
                &p.node,
                p.primitive,
                p.gpu_base,
                p.vertex_count,
            ))?);
            add(bytemuck::cast_slice(&p.positions));
            add(bytemuck::cast_slice(&p.triangles));
        }
        for p in &self.eyes {
            add(format!("{:?}:{}", p.kind, p.base).as_bytes());
            if !p.sides.is_empty() {
                add(&p.sides.iter().copied().map(u8::from).collect::<Vec<_>>());
            }
            add(bytemuck::cast_slice(&p.positions));
            if matches!(
                p.kind,
                PartKind::Lash | PartKind::Brow | PartKind::FacialHair
            ) {
                // Older secondary meshes lack mode provenance. Require a fresh bake.
                add(if self.options.auto_weights {
                    b"AUTO"
                } else {
                    b"TRANSFER"
                });
                add(bytemuck::cast_slice(&p.triangles));
            }
        }
        // Relative keys with FaceIt's mouthClose correction. Reject raw pose caches.
        let mut out = b"FCSHAPE4".to_vec(); // Stretch To calibration in inherited Y space
        out.extend(hash.finalize());
        Ok(out)
    }

    pub fn encode_shapes(
        &self,
        rows: &[AnnotationPoint],
        loc: &LocatorInputs,
        m: &MorphRuntime,
    ) -> Result<Vec<u8>> {
        ensure!(cfg!(target_endian = "little"), "形态键格式需要小端平台");
        let mut bytes = self.asset_header(&draft_points(rows)?, loc, &m.names)?;
        validate(self.total, &m.names, &m.offsets, &m.entries)?;
        bytes.extend_from_slice(bytemuck::cast_slice(&m.offsets));
        bytes.extend_from_slice(bytemuck::cast_slice(&m.entries));
        bytes.extend(Sha256::digest(&bytes));
        Ok(bytes)
    }
    pub fn decode_shapes(
        &self,
        rows: &[AnnotationPoint],
        loc: &LocatorInputs,
        set: ExpressionSet,
        bytes: &[u8],
    ) -> Result<MorphRuntime> {
        let names: Vec<String> = std::iter::once("neutral".into())
            .chain(set.file()?.timeline().map(|(_, n, _)| n.to_owned()))
            .collect();
        let header = self.asset_header(&draft_points(rows)?, loc, &names)?;
        decode(self.total, names, &header, bytes)
    }
}
fn validate(
    total: usize,
    names: &[String],
    offsets: &[u32],
    entries: &[[f32; 4]],
) -> Result<(u32, usize)> {
    ensure!(
        offsets.len() == total + 1 && offsets[0] == 0 && offsets[total] as usize == entries.len(),
        "形态键顶点数量错误"
    );
    let mut max = 0;
    let mut touched = 0;
    for pair in offsets.windows(2) {
        let count = pair[1].checked_sub(pair[0]).context("顶点偏移倒序")?;
        ensure!(count as usize <= names.len(), "顶点形态键过多");
        max = max.max(count);
        touched += usize::from(count > 0);
    }
    for e in entries {
        ensure!(
            e.iter().all(|x| x.is_finite())
                && e[3].fract() == 0.
                && e[3] >= 0.
                && (e[3] as usize) < names.len(),
            "无效顶点位移或通道"
        );
    }
    Ok((max, touched))
}
fn decode(total: usize, names: Vec<String>, header: &[u8], bytes: &[u8]) -> Result<MorphRuntime> {
    ensure!(
        cfg!(target_endian = "little") && bytes.starts_with(header),
        "模型、标注、部件、表情集或烘焙版本已改变，请重新生成形态键"
    );
    let (data, sum) = bytes
        .split_at_checked(bytes.len().saturating_sub(32))
        .context("文件截断")?;
    ensure!(Sha256::digest(data).as_slice() == sum, "形态键文件校验失败");
    let payload = data.get(header.len()..).context("缺少形态键数据")?;
    let (indices, deltas) = payload
        .split_at_checked((total + 1) * 4)
        .context("顶点表截断")?;
    ensure!(
        deltas.len() % 16 == 0 && deltas.len() / 16 <= total.saturating_mul(names.len()),
        "位移数据长度错误"
    );
    let offsets = indices
        .chunks_exact(4)
        .map(bytemuck::pod_read_unaligned)
        .collect::<Vec<u32>>();
    let entries = deltas
        .chunks_exact(16)
        .map(bytemuck::pod_read_unaligned)
        .collect::<Vec<[f32; 4]>>();
    let (max_entries_per_vertex, touched_vertices) = validate(total, &names, &offsets, &entries)?;
    Ok(MorphRuntime {
        names,
        offsets,
        entries,
        max_entries_per_vertex,
        touched_vertices,
    })
}
#[test]
fn shape_asset_validation() -> Result<()> {
    let names = vec!["neutral".to_string()];
    let mut buf = b"FCSHAPE1".to_vec();
    buf.extend_from_slice(bytemuck::cast_slice(&[0u32, 1, 1]));
    buf.extend_from_slice(bytemuck::cast_slice(&[1f32, 2., 3., 0.]));
    buf.extend(Sha256::digest(&buf));
    assert_eq!(
        decode(2, names.clone(), b"FCSHAPE1", &buf)?.entries,
        vec![[1., 2., 3., 0.]]
    );
    assert!(decode(2, names.clone(), b"FCSHAPE2", &buf).is_err());
    buf[10] ^= 1;
    assert!(decode(2, names.clone(), b"FCSHAPE1", &buf).is_err());
    assert!(validate(2, &names, &[0, 1, 0], &[]).is_err());
    Ok(())
}

// Each page is the existing checksummed shape asset. Keep the ordered, resolved names with it.
pub fn pack(pages: Vec<(ExpressionBatch, Vec<u8>)>) -> Result<Vec<u8>> {
    let index: Vec<_> = pages
        .iter()
        .map(|(b, data)| (b.set, &b.names, data.len()))
        .collect();
    let mut bytes = b"FSET1\n".to_vec();
    serde_json::to_writer(&mut bytes, &index)?;
    bytes.push(b'\n');
    for (_, data) in pages {
        bytes.extend(data);
    }
    Ok(bytes)
}
pub fn unpack(bytes: &[u8]) -> Result<Vec<(ExpressionSet, &[u8])>> {
    let body = bytes.strip_prefix(b"FSET1\n").context("形态键包格式错误")?;
    let end = body
        .iter()
        .take(65536)
        .position(|&b| b == b'\n')
        .context("形态键目录缺失")?;
    let index: Vec<(ExpressionSet, Vec<String>, usize)> = serde_json::from_slice(&body[..end])?;
    let sets: Vec<_> = index.iter().map(|i| i.0).collect();
    let plan = ExpressionBatch::plan(&sets)?;
    let mut rest = &body[end + 1..];
    let mut pages = Vec::new();
    for ((set, names, len), expected) in index.into_iter().zip(plan) {
        ensure!(
            names == expected.names && len > 0 && len <= rest.len(),
            "形态键目录不匹配"
        );
        let (page, tail) = rest.split_at(len);
        pages.push((set, page));
        rest = tail;
    }
    ensure!(rest.is_empty(), "形态键包存在多余数据");
    Ok(pages)
}
