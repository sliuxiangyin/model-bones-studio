//! Structural summary of a GLB / glTF file.
//!
//! The viewport only accepts binary GLB (a JSON chunk plus a BIN chunk).
//! This module answers "what is actually inside this file" without loading
//! it, so a wrong export can be diagnosed before it is opened.

use std::path::Path;

/// The container the file uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Container {
    /// Binary GLB: a JSON chunk and a BIN chunk.
    BinaryGlb,
    /// glTF JSON: a .gltf, or a .glb that was really written as JSON.
    Json,
}

/// What the file contains.
pub(crate) struct GlbInfo {
    pub container: Container,
    pub file_bytes: u64,
    pub json_bytes: u64,
    pub bin_bytes: u64,
    pub nodes: usize,
    pub meshes: usize,
    pub primitives: usize,
    pub skins: usize,
    pub accessors: usize,
    pub buffers: usize,
    pub materials: usize,
    pub textures: usize,
    pub images: usize,
    pub animations: usize,
    /// Vertices summed over every POSITION accessor.
    pub vertices: usize,
    /// The first few node names, to show what the file really holds.
    pub sample_nodes: Vec<String>,
}

/// Read the container header and the JSON chunk of the given path.
pub(crate) fn inspect(path: &Path) -> Result<GlbInfo, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("无法读取 {}：{error}", path.display()))?;
    let file_bytes = bytes.len() as u64;
    if bytes.len() < 12 {
        return Err(format!("文件太小（{file_bytes} 字节），不是 glTF 容器"));
    }
    let magic = &bytes[0..4];
    if magic != b"glTF" {
        return Err(format!(
            "文件头不是 glTF（读到 {:?}），可能不是 glTF/GLB",
            String::from_utf8_lossy(magic)
        ));
    }
    // GLB: a header, then chunks of [length u32][type 4 bytes].
    let mut json_bytes = 0u64;
    let mut bin_bytes = 0u64;
    let mut json_start = 0usize;
    let mut offset = 12usize;
    while offset + 8 <= bytes.len() {
        let length = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        let kind = &bytes[offset + 4..offset + 8];
        let start = offset + 8;
        let end = start.saturating_add(length).min(bytes.len());
        if kind == b"JSON" {
            json_bytes = (end - start) as u64;
            json_start = start;
        } else if kind == b"BIN\0" {
            bin_bytes = (end - start) as u64;
        }
        offset = start + length;
    }
    // A plain .gltf starts with an object and has no chunks at all.
    let (start, length) = if json_bytes > 0 {
        (json_start, json_bytes as usize)
    } else if bytes[0] == b'{' {
        (0usize, bytes.len())
    } else {
        return Err("GLB 里没有 JSON 数据块".to_string());
    };
    let document: serde_json::Value = serde_json::from_slice(&bytes[start..start + length])
        .map_err(|error| format!("JSON 数据块解析失败：{error}"))?;
    let array_len = |key: &str| {
        document
            .get(key)
            .and_then(|value| value.as_array())
            .map_or(0, |items| items.len())
    };
    let accessors = array_len("accessors");
    let meshes = array_len("meshes");
    let mut primitives = 0usize;
    let mut vertices = 0usize;
    if let Some(items) = document.get("meshes").and_then(|value| value.as_array()) {
        for mesh in items {
            let Some(list) = mesh.get("primitives").and_then(|value| value.as_array()) else {
                continue;
            };
            primitives += list.len();
            for primitive in list {
                let Some(index) = primitive
                    .get("attributes")
                    .and_then(|attributes| attributes.get("POSITION"))
                    .and_then(|value| value.as_u64())
                else {
                    continue;
                };
                if let Some(count) = document
                    .get("accessors")
                    .and_then(|value| value.as_array())
                    .and_then(|list| list.get(index as usize))
                    .and_then(|accessor| accessor.get("count"))
                    .and_then(|value| value.as_u64())
                {
                    vertices += count as usize;
                }
            }
        }
    }
    let sample_nodes = document
        .get("nodes")
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .take(5)
                .filter_map(|node| node.get("name").and_then(|name| name.as_str()))
                .map(|name| name.to_string())
                .collect()
        })
        .unwrap_or_default();
    Ok(GlbInfo {
        container: if bin_bytes > 0 {
            Container::BinaryGlb
        } else {
            Container::Json
        },
        file_bytes,
        json_bytes,
        bin_bytes,
        nodes: array_len("nodes"),
        meshes,
        primitives,
        skins: array_len("skins"),
        accessors,
        buffers: array_len("buffers"),
        materials: array_len("materials"),
        textures: array_len("textures"),
        images: array_len("images"),
        animations: array_len("animations"),
        vertices,
        sample_nodes,
    })
}

/// Human-readable report plus the verdict the viewport would give.
pub(crate) fn report(path: &Path) -> String {
    match inspect(path) {
        Err(error) => format!("{}\n结论：无法作为 glTF 读取 —— {error}", path.display()),
        Ok(info) => {
            let mut lines = vec![
                format!("文件      : {}", path.display()),
                format!("大小      : {} 字节", info.file_bytes),
                format!(
                    "容器      : {}",
                    match info.container {
                        Container::BinaryGlb => "二进制 GLB（JSON + BIN）",
                        Container::Json => "glTF JSON（.gltf，不是二进制 .glb）",
                    }
                ),
                format!(
                    "数据块    : JSON {} 字节 / BIN {} 字节",
                    info.json_bytes, info.bin_bytes
                ),
                format!("节点      : {}", info.nodes),
                format!("网格      : {}（图元 {}）", info.meshes, info.primitives),
                format!("顶点      : {}", info.vertices),
                format!("蒙皮      : {}", info.skins),
                format!("访问器    : {}", info.accessors),
                format!("缓冲区    : {}", info.buffers),
                format!(
                    "材质/贴图 : {} / {}（图片 {}）",
                    info.materials, info.textures, info.images
                ),
                format!("动画      : {}", info.animations),
            ];
            if !info.sample_nodes.is_empty() {
                lines.push(format!("节点名示例: {}", info.sample_nodes.join(", ")));
            }
            lines.push(format!("结论      : {}", verdict(&info)));
            lines.join("\n")
        }
    }
}

/// What the viewport would do with this file.
fn verdict(info: &GlbInfo) -> String {
    if info.container != Container::BinaryGlb {
        return "视口只接受二进制 GLB：Blender 导出时请把格式选成「glTF Binary (.glb)」".into();
    }
    if info.meshes == 0 {
        return "文件里没有任何网格：导出的是空的节点（多半是 Empty 或辅助骨架），请选中真正的网格对象再导出".into();
    }
    if info.vertices == 0 {
        return "网格存在但没有顶点数据，文件可能是坏的".into();
    }
    if info.accessors == 0 {
        return "没有访问器，网格没有顶点属性".into();
    }
    format!(
        "可以被视口加载：{} 个网格 / {} 个顶点",
        info.meshes, info.vertices
    )
}
