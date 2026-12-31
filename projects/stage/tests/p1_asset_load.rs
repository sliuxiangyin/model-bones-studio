//! P1.2 集成测试：静态 GLB 与外部资源 glTF 的读取、错误定位与缓存隔离。
//!
//! 夹具全部在测试进程内合成，不联网、不依赖仓库外的文件；运行目录落在
//! workspace/tests/stage/P1/unit 下，退出时只删除本轮登记的文件。

mod support;

use std::{io, path::Path, sync::Arc};

use glam::Vec3;
use stage::{
    asset::{AlphaMode, AssetCache, AssetStats, load_asset, normalize_path},
    image_io,
};
use support::{
    BufferBuilder, TestRunDir, write_empty_glb, write_external_texture_gltf, write_glb,
    write_pair_glb, write_short_buffer_glb,
};

/// 2x2 贴图夹具的期望像素；保留非 255 的 alpha，确保解码结果仍是 RGBA8。
fn expected_rgba() -> Vec<u8> {
    vec![
        255, 0, 0, 255, //
        0, 255, 0, 128, //
        0, 0, 255, 64, //
        255, 255, 0, 255,
    ]
}

fn png_fixture() -> Vec<u8> {
    image_io::encode_png(2, 2, &expected_rgba()).expect("编码夹具 PNG 失败")
}

/// 实测与手算的最大分量差不超过 1e-5。
fn assert_close(actual: Vec3, expected: Vec3, label: &str) {
    let delta = (actual - expected).abs().max_element();
    assert!(
        delta <= 1e-5,
        "{label}：实测 {actual:?}，手算 {expected:?}，最大分量差 {delta}"
    );
}

/// 错误文本必须带资产路径定位；直接读取用给定写法，缓存读取用规范化写法。
fn assert_locates_asset(message: &str, path: &Path) {
    let raw = path.display().to_string();
    let normalized = normalize_path(path)
        .map(|canonical| canonical.display().to_string())
        .unwrap_or_else(|error| panic!("无法规范化 {}：{error:#}", path.display()));
    assert!(
        message.contains(&raw) || message.contains(&normalized),
        "错误缺少资产路径 {raw}（或 {normalized}）：{message}"
    );
}

fn assert_has(list: &[String], needle: &str) {
    assert!(
        list.iter().any(|item| item.contains(needle)),
        "说明列表缺少「{needle}」，实际 {list:?}"
    );
}

/// 缓冲长度如实、但 bufferView 越界的损坏 GLB：读取层应定位到网格与图元。
fn write_out_of_range_glb(path: &Path) -> io::Result<()> {
    let positions = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let mut bytes = Vec::new();
    for value in positions {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\"nodes\":[{{\"name\":\"n\",\"mesh\":0}}],\"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":0}}}}]}}],\"buffers\":[{{\"byteLength\":{}}}],\"bufferViews\":[{{\"buffer\":0,\"byteOffset\":0,\"byteLength\":{}}}],\"accessors\":[{{\"bufferView\":0,\"componentType\":5126,\"count\":3,\"type\":\"VEC3\",\"min\":[0,0,0],\"max\":[1,1,0]}}]}}",
        bytes.len(),
        bytes.len() + 4096
    );
    write_glb(path, &json, &bytes)
}

/// 两个场景但没有声明默认场景的 GLB：应回退到第一个场景。
fn write_two_scene_glb(path: &Path) -> io::Result<()> {
    let mut buffer = BufferBuilder::new();
    let small = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let large = [0.0f32, 0.0, 0.0, 4.0, 0.0, 0.0, 0.0, 4.0, 0.0];
    let first = buffer.float_accessor(&small, "VEC3", 3, Some(([0.0, 0.0, 0.0], [1.0, 1.0, 0.0])));
    let second = buffer.float_accessor(&large, "VEC3", 3, Some(([0.0, 0.0, 0.0], [4.0, 4.0, 0.0])));
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scenes\":[{{\"name\":\"first\",\"nodes\":[0]}},{{\"name\":\"second\",\"nodes\":[1]}}],\"nodes\":[{{\"name\":\"a\",\"mesh\":0}},{{\"name\":\"b\",\"mesh\":1}}],\"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":{first}}}}}]}},{{\"primitives\":[{{\"attributes\":{{\"POSITION\":{second}}}}}]}}],\"buffers\":[{{\"byteLength\":{}}}],\"bufferViews\":[{}],\"accessors\":[{}]}}",
        buffer.bytes.len(),
        buffer.views_json(),
        buffer.accessors_json()
    );
    write_glb(path, &json, &buffer.bytes)
}

/// 带动画、非 OPAQUE 材质、顶点色与第二套 UV 的 GLB：应逐条记录未实现特性。
fn write_unsupported_glb(path: &Path) -> io::Result<()> {
    let mut buffer = BufferBuilder::new();
    let positions = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let uvs = [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0];
    let colors = [1.0f32, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let times = [0.0f32, 1.0];
    let values = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0];
    let position = buffer.float_accessor(
        &positions,
        "VEC3",
        3,
        Some(([0.0, 0.0, 0.0], [1.0, 1.0, 0.0])),
    );
    let uv0 = buffer.float_accessor(&uvs, "VEC2", 3, None);
    let uv1 = buffer.float_accessor(&uvs, "VEC2", 3, None);
    let color = buffer.float_accessor(&colors, "VEC3", 3, None);
    let time = buffer.float_accessor(&times, "SCALAR", 2, None);
    let value = buffer.float_accessor(&values, "VEC3", 2, None);
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"extensionsUsed\":[\"KHR_materials_emissive_strength\"],\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\"nodes\":[{{\"name\":\"n\",\"mesh\":0}}],\"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":{position},\"TEXCOORD_0\":{uv0},\"TEXCOORD_1\":{uv1},\"COLOR_0\":{color}}},\"material\":0}}]}}],\"materials\":[{{\"name\":\"m\",\"alphaMode\":\"BLEND\",\"pbrMetallicRoughness\":{{\"baseColorFactor\":[1,1,1,1]}}}}],\"animations\":[{{\"channels\":[{{\"sampler\":0,\"target\":{{\"node\":0,\"path\":\"translation\"}}}}],\"samplers\":[{{\"input\":{time},\"output\":{value},\"interpolation\":\"LINEAR\"}}]}}],\"buffers\":[{{\"byteLength\":{}}}],\"bufferViews\":[{}],\"accessors\":[{}]}}",
        buffer.bytes.len(),
        buffer.views_json(),
        buffer.accessors_json()
    );
    write_glb(path, &json, &buffer.bytes)
}

/// 含未被引用网格与未被任何材质贴图引用图像的 GLB：应记入 skipped。
fn write_unreferenced_glb(path: &Path, png: &[u8]) -> io::Result<()> {
    let mut buffer = BufferBuilder::new();
    let positions = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let used = buffer.float_accessor(
        &positions,
        "VEC3",
        3,
        Some(([0.0, 0.0, 0.0], [1.0, 1.0, 0.0])),
    );
    let unused = buffer.float_accessor(
        &positions,
        "VEC3",
        3,
        Some(([0.0, 0.0, 0.0], [1.0, 1.0, 0.0])),
    );
    let image = buffer.image_view(png);
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\"nodes\":[{{\"name\":\"n\",\"mesh\":0}}],\"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":{used}}}}}]}},{{\"primitives\":[{{\"attributes\":{{\"POSITION\":{unused}}}}}]}}],\"materials\":[{{\"name\":\"m\",\"pbrMetallicRoughness\":{{\"baseColorFactor\":[1,1,1,1]}}}}],\"images\":[{{\"bufferView\":{image},\"mimeType\":\"image/png\"}}],\"buffers\":[{{\"byteLength\":{}}}],\"bufferViews\":[{}],\"accessors\":[{}]}}",
        buffer.bytes.len(),
        buffer.views_json(),
        buffer.accessors_json()
    );
    write_glb(path, &json, &buffer.bytes)
}

/// 声明必需扩展的 GLB：未实现时必须拒绝加载。
///
/// gltf 1.4.1 的文档校验会先拒绝未实现的必需扩展，读取层的同名校验是第二道防线。
fn write_required_extension_glb(path: &Path) -> io::Result<()> {
    let mut buffer = BufferBuilder::new();
    let positions = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let position = buffer.float_accessor(
        &positions,
        "VEC3",
        3,
        Some(([0.0, 0.0, 0.0], [1.0, 1.0, 0.0])),
    );
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"extensionsRequired\":[\"KHR_materials_emissive_strength\"],\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\"nodes\":[{{\"name\":\"n\",\"mesh\":0}}],\"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":{position}}}}}]}}],\"buffers\":[{{\"byteLength\":{}}}],\"bufferViews\":[{}],\"accessors\":[{}]}}",
        buffer.bytes.len(),
        buffer.views_json(),
        buffer.accessors_json()
    );
    write_glb(path, &json, &buffer.bytes)
}

#[test]
fn pair_asset_keeps_nodes_primitives_uvs_and_materials() {
    let run = TestRunDir::acquire("pair");
    let path = run.file("pair.glb");
    write_pair_glb(&path, &png_fixture()).unwrap();

    let data = load_asset(&path).unwrap();

    assert!(data.used_default_scene, "文档声明了默认场景");
    assert_eq!(data.scene_index, 0);
    assert_eq!(data.roots, vec![0]);
    assert_eq!(data.nodes.len(), 2);
    assert_eq!(data.nodes[0].name.as_deref(), Some("parent"));
    assert_eq!(data.nodes[0].parent, None);
    assert_eq!(data.nodes[0].mesh, None);
    assert_eq!(data.nodes[1].name.as_deref(), Some("child"));
    assert_eq!(data.nodes[1].parent, Some(0));
    assert_eq!(data.nodes[1].mesh, Some(0));

    assert_eq!(data.meshes.len(), 1);
    let primitives = &data.meshes[0].primitives;
    assert_eq!(primitives.len(), 2, "同一网格的两个图元都要保留");

    let textured = &primitives[0];
    assert_eq!(textured.material, Some(0));
    assert_eq!(
        textured.positions,
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    );
    assert_eq!(textured.uvs, Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]));
    assert_eq!(textured.normals, Some(vec![[0.0, 0.0, 1.0]; 3]));
    assert_eq!(textured.indices, Some(vec![0u32, 1, 2]));

    let plain = &primitives[1];
    assert_eq!(plain.material, Some(1));
    assert_eq!(
        plain.positions,
        vec![[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0]]
    );
    assert!(plain.uvs.is_none(), "图元没有 UV 时保持 None");
    assert!(plain.normals.is_none());
    assert!(plain.indices.is_none(), "非索引图元保持 None");

    assert_eq!(data.materials.len(), 2);
    assert_eq!(data.materials[0].name.as_deref(), Some("textured"));
    assert_eq!(data.materials[0].base_color_texture, Some(0));
    assert_eq!(data.materials[0].alpha_mode, AlphaMode::Opaque);
    assert_eq!(data.materials[1].name.as_deref(), Some("plain"));
    assert_eq!(data.materials[1].base_color_texture, None);
    assert_eq!(data.materials[1].base_color_factor, [0.5, 0.25, 0.125, 1.0]);

    assert_eq!(data.images.len(), 1);
    assert_eq!(data.images[0].width, 2);
    assert_eq!(data.images[0].height, 2);
    assert_eq!(data.images[0].rgba, expected_rgba());

    assert!(data.unsupported.is_empty(), "夹具不含未实现特性");
    assert!(data.skipped.is_empty(), "夹具不含被跳过的内容");
}

#[test]
fn bounds_and_stats_follow_node_world_matrices() {
    let run = TestRunDir::acquire("bounds");
    let path = run.file("pair.glb");
    write_pair_glb(&path, &png_fixture()).unwrap();

    let data = load_asset(&path).unwrap();

    // 手算：子节点世界矩阵 = T(1,0,0) · T(0,0,2) · S(2,1,0.5)，
    // 图元 0 的顶点落在 x∈[1,3]、y∈[0,1]、z=2；图元 1 落在 z=2.5。
    assert_close(data.bounds.min, Vec3::new(1.0, 0.0, 2.0), "资产包围盒下界");
    assert_close(data.bounds.max, Vec3::new(3.0, 1.0, 2.5), "资产包围盒上界");

    assert_eq!(
        data.stats,
        AssetStats {
            nodes: 2,
            meshes: 1,
            primitives: 2,
            materials: 2,
            images: 1,
            vertices: 6,
            indices: 3,
            triangles: 2,
            texture_bytes: 16,
        }
    );
}

#[test]
fn missing_external_texture_reports_asset_and_image() {
    let run = TestRunDir::acquire("missing-texture");
    let path = run.file("model.gltf");
    let _bin = run.file("data.bin");
    write_external_texture_gltf(&path, "albedo.png").unwrap();

    let error = load_asset(&path).unwrap_err();
    let message = format!("{error:#}");
    assert_locates_asset(&message, &path);
    assert!(message.contains("图像 #0"), "缺少图像下标：{message}");
    assert!(message.contains("外部贴图缺失"), "缺少原因说明：{message}");
}

#[test]
fn short_buffer_reports_asset_path() {
    let run = TestRunDir::acquire("short-buffer");
    let path = run.file("short.glb");
    write_short_buffer_glb(&path).unwrap();

    let error = load_asset(&path).unwrap_err();
    let message = format!("{error:#}");
    assert_locates_asset(&message, &path);
    assert!(
        message.contains("缓冲数据读取失败"),
        "缺少原因说明：{message}"
    );
}

#[test]
fn out_of_range_accessor_reports_mesh_and_primitive() {
    let run = TestRunDir::acquire("out-of-range");
    let path = run.file("out-of-range.glb");
    write_out_of_range_glb(&path).unwrap();

    let error = load_asset(&path).unwrap_err();
    let message = format!("{error:#}");
    assert_locates_asset(&message, &path);
    assert!(message.contains("网格 #0"), "缺少网格下标：{message}");
    assert!(message.contains("图元 #0"), "缺少图元下标：{message}");
    assert!(message.contains("缓冲已损坏"), "缺少原因说明：{message}");
}

#[test]
fn empty_model_is_rejected_with_asset_path() {
    let run = TestRunDir::acquire("empty");
    let path = run.file("empty.glb");
    write_empty_glb(&path).unwrap();

    let error = load_asset(&path).unwrap_err();
    let message = format!("{error:#}");
    assert_locates_asset(&message, &path);
    assert!(message.contains("空模型"), "缺少原因说明：{message}");
}

#[test]
fn required_extension_is_refused_with_asset_path() {
    let run = TestRunDir::acquire("required-extension");
    let path = run.file("required.glb");
    write_required_extension_glb(&path).unwrap();

    let error = load_asset(&path).unwrap_err();
    let message = format!("{error:#}");
    assert_locates_asset(&message, &path);
    assert!(
        message.contains("KHR_materials_emissive_strength"),
        "缺少扩展名：{message}"
    );
    // 拒绝发生在文档校验阶段；读取层的「要求扩展 … 拒绝加载」在当前 gltf 版本下不会先触发。
    assert!(
        message.contains("Unsupported extension") || message.contains("要求扩展"),
        "缺少拒绝原因：{message}"
    );
}

#[test]
fn falls_back_to_the_first_scene_without_a_default() {
    let run = TestRunDir::acquire("scene-fallback");
    let path = run.file("two-scenes.glb");
    write_two_scene_glb(&path).unwrap();

    let data = load_asset(&path).unwrap();

    assert!(!data.used_default_scene, "文档没有声明默认场景");
    assert_eq!(data.scene_index, 0);
    assert_eq!(data.nodes.len(), 1, "只遍历被选中场景的节点");
    assert_eq!(data.nodes[0].name.as_deref(), Some("a"));
    assert_close(
        data.bounds.max,
        Vec3::new(1.0, 1.0, 0.0),
        "回退场景的包围盒",
    );
}

#[test]
fn reports_unsupported_features() {
    let run = TestRunDir::acquire("unsupported");
    let path = run.file("unsupported.glb");
    write_unsupported_glb(&path).unwrap();

    let data = load_asset(&path).unwrap();

    assert_has(&data.unsupported, "KHR_materials_emissive_strength");
    assert_has(&data.unsupported, "动画未实现");
    assert_has(&data.unsupported, "顶点色");
    assert_has(&data.unsupported, "第二套及以后的 UV");
    // P4 起 MASK 与 BLEND 已实现：非 OPAQUE 不再记入未实现特性，而是解释成 alpha 模式。
    assert!(
        !data
            .unsupported
            .iter()
            .any(|item| item.contains("alphaMode")),
        "alpha 模式已实现，不应再记入未实现特性：{:?}",
        data.unsupported
    );
    assert_eq!(data.materials[0].alpha_mode, AlphaMode::Blend);
    // 未实现特性只做记录，资产本身仍按静态姿态成功读取。
    assert_eq!(data.stats.primitives, 1);
    assert_eq!(data.stats.triangles, 1);
}

#[test]
fn records_unreferenced_mesh_and_image_as_skipped() {
    let run = TestRunDir::acquire("unreferenced");
    let path = run.file("unreferenced.glb");
    write_unreferenced_glb(&path, &png_fixture()).unwrap();

    let data = load_asset(&path).unwrap();

    assert_eq!(data.meshes.len(), 2, "未引用网格保留空位以对齐下标");
    assert!(data.meshes[1].primitives.is_empty());
    assert_eq!(data.stats.meshes, 1, "统计只计被引用网格");
    assert_eq!(data.stats.primitives, 1);
    // P4 起五个材质槽位（基础色、金属粗糙度、法线、遮蔽、自发光）都参与引用判定：
    // 仍未被任何槽位引用的图像不解码，说明文字随之改为「没有被任何材质贴图引用」。
    assert!(data.images.is_empty(), "未被任何材质贴图引用的图像不解码");
    assert_has(&data.skipped, "网格 #1 未被场景节点引用");
    assert_has(&data.skipped, "图像 #0 没有被任何材质贴图引用");
}

#[test]
fn cache_decodes_each_source_once() {
    let run = TestRunDir::acquire("cache-once");
    let path = run.file("pair.glb");
    write_pair_glb(&path, &png_fixture()).unwrap();

    let mut cache = AssetCache::new();
    let first = cache.load(&path).unwrap();
    let second = cache.load(&path).unwrap();

    assert!(Arc::ptr_eq(&first, &second), "同一来源必须复用同一个对象");
    assert_eq!(cache.request_count(&path), 2);
    assert_eq!(cache.decode_count(&path), 1, "两个实例只解码一次");
    assert_eq!(cache.len(), 1);
}

#[test]
fn failed_first_load_leaves_the_cache_empty() {
    let run = TestRunDir::acquire("cache-first-failure");
    let path = run.file("short.glb");
    write_short_buffer_glb(&path).unwrap();

    let mut cache = AssetCache::new();
    assert!(cache.load(&path).is_err());

    assert!(cache.is_empty(), "失败不得留下半成品条目");
    assert_eq!(cache.failure_count(&path), 1);
    assert_eq!(cache.decode_count(&path), 0);
}

#[test]
fn failed_reload_keeps_the_loaded_asset() {
    let run = TestRunDir::acquire("cache-reload");
    let path = run.file("pair.glb");
    write_pair_glb(&path, &png_fixture()).unwrap();

    let mut cache = AssetCache::new();
    let loaded = cache.load(&path).unwrap();
    let loaded_stats = loaded.stats;
    let loaded_bounds = loaded.bounds;

    // 同一个路径被覆盖成损坏内容后强制重载。
    write_short_buffer_glb(&path).unwrap();
    let error = cache.reload(&path).unwrap_err();
    let message = format!("{error:#}");
    assert_locates_asset(&message, &path);

    let kept = cache.get(&path).expect("重载失败后原条目必须保留");
    assert!(Arc::ptr_eq(&loaded, &kept), "保留的必须是同一个对象");
    assert_eq!(kept.stats, loaded_stats);
    assert_eq!(kept.bounds, loaded_bounds);
    assert_eq!(cache.decode_count(&path), 1, "失败的强制重载不计入解码");
    assert_eq!(cache.failure_count(&path), 1);
    assert_eq!(cache.request_count(&path), 2);
}
