//! A42 拾取覆盖：玻璃前后、镂空叶片、单面薄板背面与斜边近景的拾取判定。
//!
//! 拾取只依赖几何：三角形求交双面、不做 alpha 测试，也不读材质与灯光。
//! 本文件把「渲染可见性」与「拾取覆盖」逐项对照，并如实记录两者的差异：
//! 混合透明面与镂空区域仍可被拾取，单面材质的背面不可见但可拾取，
//! 环境背景不参与拾取；锁定不阻止拾取，镜像实例与渲染一致，
//! 重叠的多层混合面全部可见但拾取只返回最近一层。
//! 夹具来自 workspace/tests/stage/P4/assets，只读不写盘。

use std::{path::PathBuf, sync::Arc};

use glam::{Quat, Vec3};
use serde_json::json;
use stage::{
    asset::{AlphaMode, AssetCache, AssetData, ImageData},
    camera::Camera,
    environment::{load_hdr, resolve_lighting},
    image_io::unorm8,
    render::{self, CLEAR_COLOR, Frame, RenderOptions, ScenePipeline, SceneResources},
    scene::{AssetId, InstanceId, Scene, SceneSnapshot, Transform, instance, interpret},
    spatial::{PickHit, pick_nearest, viewport_ray},
};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;

fn fixture(name: &str) -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root.join("workspace/tests/stage/P4/assets").join(name)
}

/// 一次测试用到的设备、管线、已上传资产与场景。
struct Rig {
    context: render::GpuContext,
    pipeline: ScenePipeline,
    resources: SceneResources,
    scene: Scene,
    assets: Vec<(AssetId, Arc<AssetData>)>,
}

/// 按 (实例 ID, 夹具名, 变换) 登记资产并放实例；同一夹具只上传一次。
fn setup(entries: &[(&str, &str, Transform)]) -> Rig {
    let context = render::create_context().expect("本测试需要可用的 wgpu 适配器");
    let pipeline = ScenePipeline::new(&context).expect("光照管线应能在本机建立");
    let mut resources = SceneResources::new();
    let mut scene = Scene::new();
    let mut cache = AssetCache::new();
    let mut assets: Vec<(AssetId, Arc<AssetData>)> = Vec::new();
    for (instance_id, fixture_name, transform) in entries {
        let asset_id =
            AssetId::new(fixture_name.trim_end_matches(".glb")).expect("夹具名可作资产 ID");
        if !assets.iter().any(|(id, _)| id == &asset_id) {
            let path = fixture(fixture_name);
            let data = cache
                .load(&path)
                .unwrap_or_else(|error| panic!("加载夹具 {} 失败：{error:#}", path.display()));
            scene
                .register_asset(asset_id.clone(), data.bounds)
                .expect("登记资产失败");
            resources
                .insert(&context, &pipeline, asset_id.clone(), Arc::clone(&data))
                .expect("上传资产失败");
            assets.push((asset_id.clone(), data));
        }
        scene
            .add_instance(
                instance(instance_id, asset_id.as_str(), *transform, None).expect("构造实例失败"),
            )
            .expect("加入实例失败");
    }
    Rig {
        context,
        pipeline,
        resources,
        scene,
        assets,
    }
}

/// 固定机位：正对 -Z，距离 4 米，垂直 FOV 45 度；全文件共用，保证可复现。
fn camera() -> Camera {
    Camera {
        position: Vec3::new(0.0, 0.0, 4.0),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_y_degrees: 45.0,
        aspect: WIDTH as f32 / HEIGHT as f32,
        near: 0.1,
        far: 50.0,
    }
}

/// A42 取证用的固定光照：单盏方向光，无环境、无背景。
fn lit_options() -> RenderOptions {
    let lights = json!([{
        "id": "sun",
        "kind": "directional",
        "intensity": 3.0,
        "direction": [0.3, -1.0, 0.4]
    }]);
    RenderOptions {
        lighting: Some(resolve_lighting(&interpret(&lights, &json!({})), None)),
        ..RenderOptions::default()
    }
}

fn draw(rig: &Rig, snapshot: &SceneSnapshot, options: &RenderOptions) -> Frame {
    render::render_scene(
        &rig.context,
        &rig.pipeline,
        &rig.resources,
        snapshot,
        &camera(),
        WIDTH,
        HEIGHT,
        options,
    )
    .expect("渲染失败")
    .0
}

/// 在视口像素坐标拾取最近可见表面。
fn pick(rig: &Rig, snapshot: &SceneSnapshot, x: f32, y: f32) -> Option<PickHit> {
    let ray = viewport_ray(&camera(), x, y, WIDTH as f32, HEIGHT as f32).expect("视口尺寸有效");
    let geometry = |id: &AssetId| {
        rig.assets
            .iter()
            .find(|(asset, _)| asset == id)
            .map(|(_, data)| Arc::clone(data))
    };
    pick_nearest(snapshot, &geometry, &ray)
}

fn clear() -> [u8; 4] {
    unorm8(CLEAR_COLOR)
}

fn is_clear(frame: &Frame, x: u32, y: u32) -> bool {
    let index = (y as usize * WIDTH as usize + x as usize) * 4;
    frame.rgba[index..index + 4] == clear()[..]
}

/// 世界坐标投影到视口像素坐标（原点左上，+Y 向下）。
fn project(point: Vec3) -> (f32, f32) {
    let clip = camera().view_projection() * point.extend(1.0);
    let ndc = clip.truncate() / clip.w;
    (
        (ndc.x * 0.5 + 0.5) * WIDTH as f32,
        (1.0 - (ndc.y * 0.5 + 0.5)) * HEIGHT as f32,
    )
}

/// 在图元里按 UV 求资产根空间的坐标（UV 重心坐标插值）。
fn asset_point_at_uv(data: &AssetData, uv: [f32; 2]) -> Option<Vec3> {
    for item in data.draw_items() {
        let primitive = data.meshes.get(item.mesh)?.primitives.get(item.primitive)?;
        let uvs = primitive.uvs.as_ref()?;
        let indices: Vec<usize> = match &primitive.indices {
            Some(list) => list.iter().map(|index| *index as usize).collect(),
            None => (0..primitive.positions.len()).collect(),
        };
        for triangle in indices.chunks_exact(3) {
            let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
            let (ua, ub, uc) = (uvs[a], uvs[b], uvs[c]);
            let denominator = (ub[1] - uc[1]) * (ua[0] - uc[0]) + (uc[0] - ub[0]) * (ua[1] - uc[1]);
            if denominator.abs() < 1e-12 {
                continue;
            }
            let w0 = ((ub[1] - uc[1]) * (uv[0] - uc[0]) + (uc[0] - ub[0]) * (uv[1] - uc[1]))
                / denominator;
            let w1 = ((uc[1] - ua[1]) * (uv[0] - uc[0]) + (ua[0] - uc[0]) * (uv[1] - uc[1]))
                / denominator;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let local = Vec3::from_array(primitive.positions[a]) * w0
                + Vec3::from_array(primitive.positions[b]) * w1
                + Vec3::from_array(primitive.positions[c]) * w2;
            return Some((item.world * local.extend(1.0)).truncate());
        }
    }
    None
}

/// 在贴图里找一个 5×5 邻域 alpha 全部满足条件的纹素，返回它的 UV。
///
/// glTF 的 UV 原点在图像左上，纹素 (x, y) 的 UV 是 ((x+0.5)/宽, (y+0.5)/高)。
/// 要求 5×5 邻域一致，是为了保证投影到屏幕后整个像素都落在同一类区域里。
fn find_texel_uv(image: &ImageData, cutoff: u8, opaque: bool) -> Option<[f32; 2]> {
    let alpha_at = |x: u32, y: u32| image.rgba[(y * image.width + x) as usize * 4 + 3];
    let uniform = |x: u32, y: u32| {
        for dy in 0..5 {
            for dx in 0..5 {
                if (alpha_at(x + dx - 2, y + dy - 2) >= cutoff) != opaque {
                    return false;
                }
            }
        }
        true
    };
    let (center_x, center_y) = (image.width as f32 / 2.0, image.height as f32 / 2.0);
    let mut best: Option<(u32, u32, f32)> = None;
    for y in 2..image.height.saturating_sub(2) {
        for x in 2..image.width.saturating_sub(2) {
            if !uniform(x, y) {
                continue;
            }
            let distance = (x as f32 - center_x).powi(2) + (y as f32 - center_y).powi(2);
            if best.is_none_or(|(_, _, best_distance)| distance < best_distance) {
                best = Some((x, y, distance));
            }
        }
    }
    let (x, y, _) = best?;
    Some([
        (x as f32 + 0.5) / image.width as f32,
        (y as f32 + 0.5) / image.height as f32,
    ])
}

#[test]
fn glass_pane_takes_the_pick_and_the_object_behind_is_reachable_once_the_pane_moves() {
    let mut rig = setup(&[
        (
            "glass",
            "glass_pane.glb",
            Transform::from_translation(Vec3::new(0.0, 0.0, 1.0)),
        ),
        ("box", "marker_box.glb", Transform::IDENTITY),
    ]);
    let center = (WIDTH as f32 / 2.0, HEIGHT as f32 / 2.0);
    let options = lit_options();

    let with_glass = rig.scene.snapshot().unwrap();
    let frame = draw(&rig, &with_glass, &options);
    let hit = pick(&rig, &with_glass, center.0, center.1).expect("屏幕中心应命中");
    assert_eq!(
        hit.instance.as_str(),
        "glass",
        "混合透明面同样参与拾取：拾取不做 alpha 测试"
    );
    assert!(
        (hit.distance - 3.0).abs() < 1e-3,
        "玻璃在 z=1、相机在 z=4，距离应为 3，实测 {}",
        hit.distance
    );
    assert!(
        !is_clear(&frame, WIDTH / 2, HEIGHT / 2),
        "玻璃覆盖处应画出混合结果"
    );

    // 移走玻璃后，同一像素命中后面的盒子；画面也随之变化。
    rig.scene
        .set_transform(
            &InstanceId::new("glass").unwrap(),
            Transform::from_translation(Vec3::new(6.0, 0.0, 1.0)),
        )
        .unwrap();
    let without_glass = rig.scene.snapshot().unwrap();
    let bare = draw(&rig, &without_glass, &options);
    let hit = pick(&rig, &without_glass, center.0, center.1).expect("屏幕中心应命中");
    assert_eq!(hit.instance.as_str(), "box", "玻璃移走后应命中盒子");
    assert!(
        (hit.distance - 3.85).abs() < 1e-3,
        "盒子前沿在 z=0.15，距离应为 3.85，实测 {}",
        hit.distance
    );
    assert!(!is_clear(&bare, WIDTH / 2, HEIGHT / 2));
    assert_ne!(
        frame.rgba, bare.rgba,
        "玻璃在前面时应改变画面：前后遮挡与混合都生效"
    );
}

#[test]
fn cutout_leaf_is_pickable_where_the_alpha_mask_leaves_a_hole() {
    let rig = setup(&[(
        "leaf",
        "leaf_cutout.glb",
        Transform::IDENTITY.with_scale(Vec3::splat(3.0)),
    )]);
    let snapshot = rig.scene.snapshot().unwrap();
    let data = &rig.assets[0].1;
    let material = data.material_of(0, 0);
    assert_eq!(material.alpha_mode, AlphaMode::Mask, "夹具应是镂空材质");
    let image = &data.images[material.base_color_texture.expect("叶片应有基础色贴图")];
    let cutoff = (material.alpha_cutoff * 255.0).round() as u8;
    let instance_world = snapshot.instances[0].world;
    let frame = draw(&rig, &snapshot, &lit_options());

    let sample = |opaque: bool| {
        let uv = find_texel_uv(image, cutoff, opaque).expect("贴图里应有两类纹素");
        let local = asset_point_at_uv(data, uv).expect("纹素应落在薄板上");
        let (x, y) = project((instance_world * local.extend(1.0)).truncate());
        (x, y, x.floor() as u32, y.floor() as u32)
    };

    let (hx, hy, hpx, hpy) = sample(false);
    assert!(
        is_clear(&frame, hpx, hpy),
        "镂空处渲染应透出背后的清屏色（像素 {hpx},{hpy}）"
    );
    let hit = pick(&rig, &snapshot, hx, hy).expect("镂空处仍应命中叶片");
    assert_eq!(
        hit.instance.as_str(),
        "leaf",
        "拾取不做 alpha 测试：镂空区域同样可拾取"
    );

    let (lx, ly, lpx, lpy) = sample(true);
    assert!(
        !is_clear(&frame, lpx, lpy),
        "叶片实心处应被画出（像素 {lpx},{lpy}）"
    );
    let hit = pick(&rig, &snapshot, lx, ly).expect("叶片实心处应命中");
    assert_eq!(hit.instance.as_str(), "leaf");
}

#[test]
fn single_sided_back_face_is_pickable_but_not_drawn_while_double_sided_is_both() {
    // 三块薄板沿 X 错开摆放，互不遮挡；绕 Y 转 180° 后法线朝向相机背面。
    let facing_away = Quat::from_rotation_y(std::f32::consts::PI);
    let at = |x: f32| Transform::from_translation(Vec3::new(x, 0.0, 0.0));
    let rig = setup(&[
        (
            "single-back",
            "sheet_single.glb",
            at(-1.5).with_rotation(facing_away),
        ),
        (
            "double-back",
            "sheet_double.glb",
            at(0.0).with_rotation(facing_away),
        ),
        ("single-front", "sheet_single.glb", at(1.5)),
    ]);
    let snapshot = rig.scene.snapshot().unwrap();
    let frame = draw(&rig, &snapshot, &lit_options());
    let project_center = |id: &str| {
        let entry = snapshot
            .instances
            .iter()
            .find(|item| item.id.as_str() == id)
            .unwrap_or_else(|| panic!("快照里没有实例 {id}"));
        project(entry.world.w_axis.truncate())
    };

    // 三块薄板都放在屏幕中心附近，按各自世界原点的投影取像素。
    let (sx, sy) = project_center("single-back");
    let (dx, dy) = project_center("double-back");
    let (fx, fy) = project_center("single-front");
    assert!(
        is_clear(&frame, sx.floor() as u32, sy.floor() as u32),
        "单面材质的背面不绘制"
    );
    assert!(
        !is_clear(&frame, dx.floor() as u32, dy.floor() as u32),
        "双面材质的背面照常绘制"
    );
    assert!(
        !is_clear(&frame, fx.floor() as u32, fy.floor() as u32),
        "单面材质的正面照常绘制"
    );

    for (id, x, y) in [
        ("single-back", sx, sy),
        ("double-back", dx, dy),
        ("single-front", fx, fy),
    ] {
        let hit = pick(&rig, &snapshot, x, y);
        let hit = hit.unwrap_or_else(|| panic!("{id} 应可拾取"));
        assert!(
            hit.instance.as_str() == id,
            "{id} 处应命中自身，实际命中 {}",
            hit.instance.as_str()
        );
    }
}

#[test]
fn picking_matches_the_rendered_coverage_of_a_slanted_edge() {
    let rig = setup(&[(
        "bar",
        "slanted_edge.glb",
        Transform::IDENTITY.with_rotation(Quat::from_rotation_z(0.2)),
    )]);
    let snapshot = rig.scene.snapshot().unwrap();
    let frame = draw(&rig, &snapshot, &lit_options());

    let mut covered = 0usize;
    let mut mismatches = 0usize;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let hit = pick(&rig, &snapshot, x as f32 + 0.5, y as f32 + 0.5).is_some();
            let drawn = !is_clear(&frame, x, y);
            if hit {
                covered += 1;
            }
            if hit != drawn {
                mismatches += 1;
            }
        }
    }
    let total = (WIDTH * HEIGHT) as usize;
    println!("斜边覆盖 {covered} / {total} 像素，拾取与渲染不一致 {mismatches} 像素");
    assert!(covered > 0, "斜边盒应覆盖一部分画面");
    assert!(
        mismatches * 200 <= total,
        "拾取覆盖与 1x 渲染覆盖应逐像素一致：不一致 {mismatches} / {total}，覆盖 {covered}"
    );
}

#[test]
fn picking_is_unaffected_by_lights_shadows_and_environment() {
    let rig = setup(&[("box", "marker_box.glb", Transform::IDENTITY)]);
    let snapshot = rig.scene.snapshot().unwrap();
    let unlit = draw(&rig, &snapshot, &RenderOptions::default());
    let lit = draw(&rig, &snapshot, &lit_options());
    assert_ne!(unlit.rgba, lit.rgba, "加灯后画面应变化");

    let center = (WIDTH as f32 / 2.0, HEIGHT as f32 / 2.0);
    let hit = pick(&rig, &snapshot, center.0, center.1).expect("屏幕中心应命中");
    assert_eq!(hit.instance.as_str(), "box");
    assert!(
        (hit.distance - 3.85).abs() < 1e-3,
        "灯光与阴影不改变几何：距离应仍为 3.85，实测 {}",
        hit.distance
    );
    assert!(!is_clear(&unlit, WIDTH / 2, HEIGHT / 2));
    assert!(!is_clear(&lit, WIDTH / 2, HEIGHT / 2));

    // 环境背景只画背景层，不产生可拾取的几何。
    let image = Arc::new(load_hdr(&fixture("env_studio.hdr")).expect("解码环境图失败"));
    let with_background = RenderOptions {
        lighting: Some(resolve_lighting(
            &interpret(
                &json!([]),
                &json!({"hdri": "env_studio.hdr", "background": {"enabled": true}}),
            ),
            Some(image),
        )),
        ..RenderOptions::default()
    };
    let backdrop = draw(&rig, &snapshot, &with_background);
    assert!(!is_clear(&backdrop, 2, 2), "背景启用时角落应画出环境图");
    assert!(
        pick(&rig, &snapshot, 2.5, 2.5).is_none(),
        "环境背景不参与拾取"
    );
}

/// 锁定只影响编辑命令：锁定实例照常绘制，也照常可拾取。
#[test]
fn locked_instance_is_still_drawn_and_pickable() {
    let mut rig = setup(&[("box", "marker_box.glb", Transform::IDENTITY)]);
    let id = InstanceId::new("box").expect("实例 ID");
    rig.scene.set_locked(&id, true).expect("锁定实例");
    let snapshot = rig.scene.snapshot().unwrap();
    let frame = draw(&rig, &snapshot, &lit_options());
    let center = (WIDTH as f32 / 2.0, HEIGHT as f32 / 2.0);
    assert!(
        !is_clear(&frame, WIDTH / 2, HEIGHT / 2),
        "锁定不改变可见性：对象照常绘制"
    );
    let hit = pick(&rig, &snapshot, center.0, center.1).expect("锁定实例仍可拾取");
    assert_eq!(hit.instance.as_str(), "box");
    assert!(
        (hit.distance - 3.85).abs() < 1e-3,
        "锁定不改变几何距离，实测 {}",
        hit.distance
    );
}

/// 负缩放实例翻转绕序：渲染仍画出朝向相机的面，拾取双面求交照常命中同一表面。
#[test]
fn mirrored_instance_draws_and_picks_the_same_surface() {
    let rig = setup(&[(
        "box",
        "marker_box.glb",
        Transform::IDENTITY.with_scale(Vec3::new(-1.0, 1.0, 1.0)),
    )]);
    let snapshot = rig.scene.snapshot().unwrap();
    let frame = draw(&rig, &snapshot, &lit_options());
    let center = (WIDTH as f32 / 2.0, HEIGHT as f32 / 2.0);
    assert!(
        !is_clear(&frame, WIDTH / 2, HEIGHT / 2),
        "镜像实例仍应画出朝向相机的面（绕序已翻转）"
    );
    let hit = pick(&rig, &snapshot, center.0, center.1).expect("镜像实例可拾取");
    assert_eq!(hit.instance.as_str(), "box");
    assert!(
        (hit.distance - 3.85).abs() < 1e-3,
        "镜像不改变几何距离，实测 {}",
        hit.distance
    );
}

/// 两层混合透明面重叠：画面上两层都参与混合（可见），拾取只返回最近的一层；
/// 隐藏后层后画面改变，说明它确实参与了混合，而拾取结果始终是前层。
#[test]
fn overlapping_blended_panes_draw_both_but_pick_returns_only_the_nearest() {
    let mut rig = setup(&[
        (
            "glass-front",
            "glass_pane.glb",
            Transform::from_translation(Vec3::new(0.0, 0.0, 1.0)),
        ),
        (
            "glass-back",
            "glass_pane.glb",
            Transform::from_translation(Vec3::new(0.0, 0.0, 0.4)),
        ),
        ("box", "marker_box.glb", Transform::IDENTITY),
    ]);
    let center = (WIDTH as f32 / 2.0, HEIGHT as f32 / 2.0);
    let options = lit_options();

    let both = rig.scene.snapshot().unwrap();
    let frame_both = draw(&rig, &both, &options);
    let hit = pick(&rig, &both, center.0, center.1).expect("屏幕中心应命中");
    assert_eq!(
        hit.instance.as_str(),
        "glass-front",
        "重叠处拾取只返回最近的一层玻璃"
    );
    assert!(
        (hit.distance - 3.0).abs() < 1e-3,
        "前层玻璃在 z=1，距离应为 3，实测 {}",
        hit.distance
    );

    rig.scene
        .set_visible(&InstanceId::new("glass-back").expect("实例 ID"), false)
        .expect("隐藏后层玻璃");
    let front_only = rig.scene.snapshot().unwrap();
    let frame_front = draw(&rig, &front_only, &options);
    assert_ne!(
        frame_both.rgba, frame_front.rgba,
        "后层玻璃参与混合：隐藏它应改变画面"
    );
    let hit = pick(&rig, &front_only, center.0, center.1).expect("仍应命中前层");
    assert_eq!(hit.instance.as_str(), "glass-front");
    assert!(
        !is_clear(&frame_both, WIDTH / 2, HEIGHT / 2),
        "两层玻璃覆盖处应画出混合结果"
    );
}
