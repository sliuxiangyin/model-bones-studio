//! Versioned little-endian CSR deltas. Bind them to the exact source geometry and draft.
use super::*;
use crate::face::expression_set::ExpressionSet;
use sha2::{Digest, Sha256};

impl PreviewGeometry {
    fn asset_header(
        &self,
        points: &[Vec3],
        loc: &LocatorInputs,
        names: &[String],
    ) -> Result<Vec<u8>> {
        let mut hash = Sha256::new();
        let mut add = |bytes: &[u8]| {
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        };
        add(&serde_json::to_vec(&(self.total, self.base, names))?);
        add(bytemuck::cast_slice(points));
        add(bytemuck::cast_slice(&self.map));
        add(bytemuck::cast_slice(&self.positions));
        add(bytemuck::cast_slice(&self.triangles));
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
            add(bytemuck::cast_slice(&p.positions));
        }
        let mut out = b"FCSHAPE1".to_vec();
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
        "模型、标注、部件或动作集已改变，请重新烘焙"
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
