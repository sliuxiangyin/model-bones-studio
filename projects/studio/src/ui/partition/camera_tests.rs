use super::{StudioPrototype, zoom_pan};
#[test]
#[ignore = "requires isolated workdir and WGPU"]
fn thigh_fence() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../workspace/characters/nren-12_preview.glb");
    let mut w = super::Workspace::open(&path, true).unwrap().unwrap();
    w.visible.fill(false);
    w.visible[1] = true;
    w.e.record.body.clone_from(&w.visible);
    w.select_body();
    w.e.record.labels.fill(0);
    w.e.suggest();
    w.label = 10;
    w.mirror = true;
    w.brushing = true;
    w.redraw().unwrap();
    let mut shin: Vec<_> = (0..w.e.points.len())
        .filter(|&i| {
            w.e.selected(i) && w.e.record.labels[i] == 11 && {
                let q = w.project(w.e.points[i]);
                w.pixel(q).is_some_and(|k| (w.depth[k] - q.z).abs() < 0.001)
            }
        })
        .collect();
    shin.sort_by(|&a, &b| w.e.points[a].z.total_cmp(&w.e.points[b].z));
    let i = shin[shin.len() / 2];
    let p = w.e.points[i];
    let xy = w.project(p).truncate().to_array();
    let old = w.e.record.labels.clone();
    let blank = [-0.75, 0.];
    assert!(w.hit(blank).is_none());
    w.gesture.held = true;
    w.down(blank, false, false);
    w.leave_hover();
    assert!(w.drag_at([-0.7, 0.], 915., true));
    w.redraw().unwrap();
    let small = w.controls.display.as_ref().unwrap().radii[0];
    w.pull_ring([-0.5, 0.]);
    w.redraw().unwrap();
    assert!(w.controls.display.as_ref().unwrap().radii[0] > small);
    w.finish(false);
    w.gesture.held = false;
    assert!(!w.controls.attached && w.ring.is_some());
    assert_eq!(w.controls.display.as_ref().unwrap().normal, [0., 0., -1.]);
    w.gesture.held = true;
    w.down([-0.5, 0.], false, false);
    assert!(w.gesture.resizing);
    w.pull_ring([-0.4, 0.]);
    w.redraw().unwrap();
    let large = w.controls.display.as_ref().unwrap().radii[0];
    w.pull_ring([-0.65, 0.]);
    w.redraw().unwrap();
    let reduced = w.controls.display.as_ref().unwrap().radii[0];
    assert!(large > reduced && reduced > small);
    w.finish(false);
    w.gesture.held = false;
    assert_eq!(w.ring.as_ref().unwrap().radii, [reduced; 2]);
    w.masks(i);
    assert!(w.gesture.mask.iter().all(|&ok| ok));
    w.controls.cursor = blank;
    w.controls.selected = false;
    w.ring_key("g");
    assert!(w.controls.edit.is_none());
    w.down(blank, false, false);
    w.leave_hover();
    assert!(w.drag_at(xy, 915., true));
    w.redraw().unwrap();
    assert!(w.motion.base);
    w.verify_motion_reply();
    for step in 0..180 {
        let t = step as f32 * 0.1;
        let target = [xy[0] + 0.012 * t.sin(), xy[1] + 0.05 * t.cos()];
        w.drag_at(blank, 915., true);
        w.drag_at(target, 915., true);
        w.motion_frame();
        assert_eq!(w.controls.cursor, target);
        assert!(w.motion.latest.is_none() && !w.dirty);
    }
    eprintln!("{}", w.motion.stats());
    w.release_drag(xy, 915., true);
    assert!(!w.motion.base);
    w.ring_key("r");
    assert!(w.controls.edit.is_none());
    let old_normal = w.ring.as_ref().unwrap().normal;
    w.down(blank, false, false);
    w.drag_at([blank[0], 0.2], 915., true);
    w.motion_frame();
    assert_ne!(old_normal, w.ring.as_ref().unwrap().normal);
    w.ring_key("escape");
    assert_eq!(old_normal, w.ring.as_ref().unwrap().normal);
    w.gesture.transform = None;
    for key in ["", "-"] {
        w.begin_edit(true, true);
        if !key.is_empty() {
            w.ring_key(key);
        }
        w.ring_key("enter");
        assert!(w.controls.edit.is_some());
        w.down(blank, false, true);
        assert!(w.controls.edit.is_none() && w.pan_origin.is_some());
        w.finish(true);
    }
    assert!(w.controls.attached);
    let center = w.ring.as_ref().unwrap().center;
    let original = w.ring.as_ref().unwrap().radii;
    w.redraw().unwrap();
    let c = w
        .project(glam::Vec3::from_array(
            w.controls.display.as_ref().unwrap().center,
        ))
        .truncate();
    w.ring_key("s");
    w.down(c.to_array(), false, false);
    assert!(w.gesture.resizing);
    w.pull_ring([c.x - 0.2, c.y]);
    assert!(w.ring.as_ref().unwrap().radii[0] < original[0]);
    w.pull_ring([c.x + 0.2, c.y]);
    w.finish(false);
    assert!(w.ring.as_ref().unwrap().radii[0] > original[0]);
    assert_eq!(w.ring.as_ref().unwrap().center, center);
    w.down(xy, false, true);
    w.dirty = false;
    w.leave_hover();
    assert!(w.drag_at([xy[0] + 0.1, xy[1] - 0.3], 915., true));
    w.pan_to([xy[0] + 0.2, xy[1] - 0.1]);
    assert!(!w.dirty && (w.pan[0] - 0.2).abs() < 1e-5 && (w.pan[1] + 0.1).abs() < 1e-5);
    w.finish(true);
    assert_eq!(w.pan, [0.; 2]);
    let before = w.ring.clone().unwrap();
    w.controls.selected = false;
    w.brushing = true;
    w.down(blank, false, false);
    assert!(w.gesture.resizing && w.stroke.is_none());
    w.pull_ring([-0.65, 0.]);
    let larger = w.ring.as_ref().unwrap().radii[0];
    assert!(larger > before.radii[0]);
    w.pull_ring([-0.55, 0.]);
    assert!(w.ring.as_ref().unwrap().radii[0] > larger);
    w.pull_ring([-0.85, 0.]);
    assert!(w.ring.as_ref().unwrap().radii[0] < before.radii[0]);
    w.finish(true);
    assert_eq!(w.ring.as_ref().unwrap().radii, before.radii);
    assert_eq!(w.ring.as_ref().unwrap().center, center);
    assert!(w.controls.attached);
    super::drag_ui::replay(&mut w);
    let mid = w.project(glam::Vec3::from_array(center));
    w.down([mid.x, mid.y - 0.2], false, false);
    w.pull_ring([mid.x, mid.y]);
    let crossing = w.ring.as_ref().unwrap().radii[0];
    w.pull_ring([mid.x, mid.y + 0.1]);
    w.finish(false);
    assert!(w.ring.as_ref().unwrap().radii[0] > crossing);
    assert_eq!(w.ring.as_ref().unwrap().center, center);
    assert_eq!(w.ring.as_ref().unwrap().normal, before.normal);
    w.gesture.held = false;
    assert!(w.controls.attached);
    assert_eq!(w.e.record.labels, old);
    w.ring_key("x");
    assert!(w.ring.is_none());
    w.down(xy, false, false);
    w.finish(false);
    assert_eq!(w.e.record.labels[i], 10);
    w.undo(false);
    assert_eq!(w.e.record.labels, old);
    w.redraw().unwrap();
    w.place(i);
    w.fit();
    let z = w.ring.as_ref().unwrap().center[2];
    w.down(xy, false, false);
    assert!(w.stroke.is_some());
    w.finish(false);
    let mut changes = [0; 2];
    for (j, (&before, &after)) in old.iter().zip(&w.e.record.labels).enumerate() {
        if before != after {
            assert!(w.e.points[j].z >= z);
            match after {
                10 => changes[0] += 1,
                13 => changes[1] += 1,
                _ => panic!("unexpected label"),
            }
        }
    }
    eprintln!("THIGH {changes:?}");
    w.undo(false);
    w.redraw().unwrap();
    w.resize_grid(1280);
    w.redraw().unwrap();
    let right = (0..old.len())
        .filter(|&j| {
            old[j] == 14 && w.e.points[j].z >= z && {
                let q = w.project(w.e.points[j]);
                w.pixel(q).is_some_and(|k| (w.depth[k] - q.z).abs() < 0.001)
            }
        })
        .min_by_key(|&j| (w.e.points[j].z - z).to_bits())
        .unwrap();
    let hit = w.project(w.e.points[right]).truncate().to_array();
    w.down(hit, false, false);
    assert!(w.stroke.is_some() && w.gesture.mask[right]);
    w.finish(false);
    assert_eq!(w.e.record.labels[right], 13);
    for (j, &id) in w.e.record.labels.iter().enumerate() {
        if id != old[j] {
            assert!(w.e.points[j].z >= z);
            assert_eq!(
                id,
                if w.e.points[j].x > w.e.record.symmetry {
                    10
                } else {
                    13
                }
            );
        }
    }
    w.undo(false);
    assert_eq!(old, w.e.record.labels);
    w.resize_grid(super::SIZE);
    w.redraw().unwrap();
    let waist = (0..old.len())
        .filter(|&j| {
            old[j] == 2 && w.e.selected(j) && {
                let q = w.project(w.e.points[j]);
                w.pixel(q).is_some_and(|k| (w.depth[k] - q.z).abs() < 0.001)
            }
        })
        .min_by_key(|&j| {
            w.project(w.e.points[j])
                .truncate()
                .distance_squared(glam::Vec2::new(0., 0.18))
                .to_bits()
        })
        .unwrap();
    let t = std::time::Instant::now();
    let mut widths = Vec::new();
    for &j in [i, waist].iter().cycle().take(30) {
        w.place(j);
        w.redraw().unwrap();
        widths.push(w.ring.as_ref().unwrap().radii[0]);
    }
    eprintln!(
        "DRAG {:.2} ms/frame radii {:?}",
        t.elapsed().as_secs_f32() * 1000. / 30.,
        &widths[..2]
    );
    assert!(widths[1] > widths[0]);
    w.fit();
    assert!(!w.ring.as_ref().unwrap().lateral(w.e.record.symmetry));
    let r = w.ring.as_mut().unwrap();
    r.normal = (glam::Quat::from_rotation_y(15f32.to_radians()) * -glam::Vec3::Z).to_array();
    w.fit();
    eprintln!("WAIST {}", w.e.note);
    assert!(w.e.note.contains("已贴合"));
    w.masks(i);
    let r = w.ring.as_ref().unwrap();
    assert!(!r.lateral(w.e.record.symmetry));
    let mut keep = None;
    for (j, &p) in w.e.points.iter().enumerate() {
        let positive =
            (p - glam::Vec3::from_array(r.center)).dot(glam::Vec3::from_array(r.normal)) >= 0.;
        let k = positive == w.gesture.mask[j];
        assert_eq!(*keep.get_or_insert(k), k);
    }
    assert!(changes.iter().all(|&n| n > 0));
}
#[test]
#[ignore = "requires isolated workdir and WGPU"]
fn brush_trace() {
    use std::{
        hash::{Hash, Hasher},
        time::Instant,
    };
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../workspace/characters/nren-12_preview.glb");
    let mut w = super::Workspace::open(&path, true).unwrap().unwrap();
    let body = 1; // nren fixture, body primitive
    w.visible.fill(false);
    w.visible[body] = true;
    w.e.record.body.clone_from(&w.visible);
    w.select_body();
    w.label = 2;
    w.brushing = true;
    w.e.record.labels.fill(0);
    w.redraw().unwrap();
    let pos = |i: i32, j: i32| {
        [
            ((i * 4 + j) as f32 * 0.19).sin() * 0.065,
            0.2 - i as f32 * 0.008,
        ]
    };
    w.legacy_visibility(true);
    w.begin_stroke([0., 0.2]);
    for i in 0..40 {
        for j in 0..4 {
            w.paint(pos(i, j));
        }
    }
    let legacy = w.e.record.labels.clone();
    assert_eq!(legacy.iter().filter(|&&id| id == 2).count(), 3521);
    w.finish(true);
    w.legacy_visibility(false);
    w.redraw().unwrap();
    let t = Instant::now();
    w.begin_stroke([0., 0.2]);
    assert!(w.stroke.is_some());
    let down = t.elapsed();
    let mut paint = 0.;
    let mut draw = 0.;
    for i in 0..40 {
        let t = Instant::now();
        for j in 0..4 {
            w.paint(pos(i, j));
        }
        paint += t.elapsed().as_secs_f64();
        let t = Instant::now();
        w.redraw().unwrap();
        draw += t.elapsed().as_secs_f64();
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    w.e.record.labels.hash(&mut h);
    eprintln!(
        "TRACE vertices={} down={down:?} paint_ms={} draw_ms={} labels={} hash={}",
        w.e.points.len(),
        paint * 25.,
        draw * 25.,
        w.counts()[2],
        h.finish()
    );
    let painted = w.e.record.labels.clone();
    assert!(legacy.iter().zip(&painted).all(|(&a, &b)| a == 0 || a == b));
    assert_eq!(w.counts()[2], painted.iter().filter(|&&id| id == 2).count());
    w.finish(false);
    w.redraw().unwrap();
    w.undo(false);
    assert!(w.e.record.labels.iter().all(|&x| x == 0));
    w.undo(true);
    assert_eq!(painted, w.e.record.labels);
    w.redraw().unwrap();
    w.reveal(2);
    w.controls.overlay_only = true;
    let base = w.overlay_base().unwrap();
    let mut flashed = base.clone();
    w.flash_pixels(&mut flashed);
    assert!(flashed != base);
    assert!(base == w.overlay_base().unwrap());
    let mut pair = Vec::new();
    let stride = super::SIZE as usize * 4;
    for (a, b) in flashed.chunks_exact(stride).zip(base.chunks_exact(stride)) {
        pair.extend_from_slice(a);
        pair.extend_from_slice(b);
    }
    for pixel in pair.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    image::save_buffer(
        model_core::project::workdir()
            .unwrap()
            .join("region-flash.png"),
        &pair,
        super::SIZE * 2,
        super::SIZE,
        image::ColorType::Rgba8,
    )
    .unwrap();
    w.brushing = true;
    w.down([0., 0.26], false, false);
    assert!(w.flash.is_none() && w.label == 2 && w.stroke.is_some());
    w.finish(true);
    assert_eq!(painted, w.e.record.labels);
    w.resize_grid(1280);
    assert!(!w.current_view());
    w.redraw().unwrap();
    assert_eq!(w.depth.len(), 1280 * 1280);
    w.controls.overlay_only = true;
    let mut hd = w.overlay_base().unwrap();
    assert!(hd.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
    for pixel in hd.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    image::save_buffer(
        model_core::project::workdir()
            .unwrap()
            .join("partition-hd.png"),
        &hd,
        1280,
        1280,
        image::ColorType::Rgba8,
    )
    .unwrap();
    w.mirror = false;
    w.label = 3;
    let y = 640usize;
    let x = w.depth[y * 1280..(y + 1) * 1280]
        .iter()
        .position(|&z| z > 0.)
        .unwrap();
    let outside = [(x as f32 - 1.5) / 640. - 1., -0.5 / 640.];
    assert!(w.hit(outside).is_none());
    w.begin_stroke(outside);
    assert!(w.stroke.is_some() && w.e.record.labels.contains(&3));
    w.redraw().unwrap();
    w.finish(true);
    assert_eq!(painted, w.e.record.labels);
    w.zoom_at(2., [0., 0.]);
    assert!(!w.current_view());
    w.redraw().unwrap();
    assert!(w.current_view());
}
#[test]
fn partition_camera_matches_edit_controls() {
    let next = StudioPrototype::view_zoom(1., 32.);
    let cursor = [0.36, -0.22];
    let pan = [-0.1, 0.2];
    let offset = zoom_pan(pan, cursor, next);
    for i in 0..2 {
        assert!(((cursor[i] - pan[i]) * next + offset[i] - cursor[i]).abs() < 1e-6);
    }
    assert_eq!(StudioPrototype::view_zoom(1., -1000.), 0.45);
    assert_eq!(StudioPrototype::view_zoom(15., 32.), 15.);
    let (yaw, pitch) = StudioPrototype::orbit_angles(0., 0., 10., 200.);
    assert!(yaw < 0.);
    assert_eq!(pitch, 1.2);
}
