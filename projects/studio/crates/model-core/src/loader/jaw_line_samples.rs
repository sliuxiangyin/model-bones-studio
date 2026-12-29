use crate::{
    annotation::{face_annotation_points, lip_sides},
    face::{expression_set::ExpressionSet, faceit::snapshot_document, morph::MorphRuntime},
    loader::{self, expression_preview::PreviewGeometry},
};
use glam::Vec3;
fn delta(rt: &MorphRuntime, i: usize, slot: usize) -> Vec3 {
    rt.entries[rt.offsets[i] as usize..rt.offsets[i + 1] as usize]
        .iter()
        .find(|e| e[3] as usize == slot)
        .map(|e| Vec3::new(e[0], e[1], e[2]))
        .unwrap_or_default()
}
#[test]
#[ignore = "isolated GLB and offline R + 0.90 reference"]
fn enhanced_jaw_roundtrip() -> anyhow::Result<()> {
    let root = super::isolated_snapshot()?;
    for name in super::snapshot_models(&root) {
        let model = loader::load_glb(&root.join(format!("workspace/characters/{name}.glb")))?;
        let dir = root.join("scratch").join(format!("{name}.jaw90-input"));
        let mut rows = face_annotation_points(&snapshot_document(&std::fs::read(
            dir.join("faceit-landmarks.json"),
        )?)?);
        rows.extend(lip_sides::snapshot_pair(&dir.join("lip-sides.json"))?);
        let mut loc = loader::mouth::build_faceit_locators(&model);
        let opts: loader::FaceOptions =
            serde_json::from_slice(&std::fs::read(dir.join("options.json"))?)?;
        loc.jaw_pivot = opts.jaw_pivot.map(Vec3::from);
        loc.upper_locator = opts.upper_locator.map(Vec3::from);
        loc.lower_locator = opts.lower_locator.map(Vec3::from);
        let mut geo =
            PreviewGeometry::capture(&model, loader::welded_head_shell(&model).unwrap()).unwrap();
        geo.options.auto_weights = opts.auto_weights;
        geo.options.neck_anchor = opts.neck_anchor;
        geo.options.jaw_enhanced = false;
        let base = geo.bake(&rows, &loc)?;
        geo.options.jaw_enhanced = true;
        let marker = geo.neck_marker(&rows);
        println!("{name} {marker:?}");
        let rt = geo.bake(&rows, &loc)?;
        let bytes = geo.encode_shapes(&rows, &loc, &rt)?;
        let set = ExpressionSet::Arkit;
        let saved = geo.decode_shapes(&rows, &loc, set, &bytes)?;
        assert_eq!(saved.entries, rt.entries);
        assert_eq!(saved.offsets, rt.offsets);
        geo.options.jaw_enhanced = false;
        assert!(geo.decode_shapes(&rows, &loc, set, &bytes).is_err());
        geo.options.jaw_enhanced = true;
        geo.options.neck_anchor = Some([0.; 3]);
        assert!(geo.decode_shapes(&rows, &loc, set, &bytes).is_err());
        let open = rt.index_of("jawOpen").unwrap();
        let close = rt.index_of("mouthClose").unwrap();
        assert_eq!(rt.names, base.names);
        let other = |e: &&[f32; 4]| ![open, close].contains(&(e[3] as usize));
        for i in 0..rt.offsets.len() - 1 {
            let a = &rt.entries[rt.offsets[i] as usize..rt.offsets[i + 1] as usize];
            let b = &base.entries[base.offsets[i] as usize..base.offsets[i + 1] as usize];
            assert!(a.iter().filter(other).eq(b.iter().filter(other)));
            let combined = |m: &MorphRuntime| delta(m, i, open) + delta(m, i, close);
            assert!(combined(&rt).distance(combined(&base)) < 1e-6);
        }
        if name == "Petite-01-game" {
            let samples: Vec<_> = (0..rt.offsets.len() - 1)
                .map(|i| delta(&rt, i, open).to_array())
                .collect();
            std::fs::write(
                root.join("scratch/arc-game.f32"),
                bytemuck::cast_slice(&samples),
            )?;
            assert!(marker.is_some());
            continue;
        }
        let path = root.join("scratch").join(format!("{name}.jaw90.f32"));
        if !path.exists() {
            assert!(marker.is_none());
            continue;
        }
        let mut expected = std::fs::read(path)?;
        if name == "Petite-01" {
            // Independent lip_arc_reference.py adds only the horizontal lip correction.
            let corrected = std::fs::read(root.join("scratch/Petite-01.jaw-arc.f32"))?;
            assert_eq!(expected.len(), corrected.len());
            assert_ne!(expected, corrected);
            for (a, b) in expected.chunks_exact(12).zip(corrected.chunks_exact(12)) {
                assert_eq!(&a[4..], &b[4..]);
            }
            expected = corrected;
        }
        assert!(marker.is_some());
        let split = loader::face_regions::split(&model);
        let view = split.as_ref().map_or(&model, |(v, _)| v);
        let gpu = |i: usize| split.as_ref().map_or(i, |(_, order)| order[i] as usize);
        let head = loader::head_shell_part(&view.parts).unwrap();
        let shell = loader::welded_head_shell(view).unwrap();
        let mut max = 0f32;
        let mut check = |i: usize, j: usize| {
            let value = Vec3::from_array(std::array::from_fn(|k| {
                let offset = j * 12 + k * 4;
                f32::from_le_bytes(expected[offset..offset + 4].try_into().unwrap())
            }));
            max = max.max((delta(&rt, gpu(i), open) * 1000.).distance(value));
        };
        for (i, &j) in shell.raw_to_welded.iter().enumerate() {
            check(head.vertex_start + i, j as usize);
        }
        let mut offset = shell.mesh.positions.len();
        for p in loader::mouth_parts(view) {
            for i in 0..p.vertex_count {
                check(p.gpu_base + i, offset + i);
            }
            offset += p.vertex_count;
        }
        assert_eq!(expected.len(), offset * 12);
        println!("{name} jaw90 max {max} mm");
        assert!(max < 0.01);
    }
    Ok(())
}
