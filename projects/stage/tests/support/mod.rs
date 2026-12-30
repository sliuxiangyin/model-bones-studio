//! 集成测试共用：合成 GLB 夹具与独占运行目录。
//!
//! 夹具在测试进程内生成，不联网、不依赖外部文件；运行目录按仓库约定
//! 落在 workspace/tests/stage/P1/unit 下，退出时只删除本轮登记的文件。

#![allow(dead_code)]

use std::{
    cell::RefCell,
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

/// 测试根：仓库 workspace/tests/stage/P1/unit，不使用系统临时目录。
fn test_root() -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root.join("workspace/tests/stage/P1/unit")
}

/// 独占创建的测试运行目录。
pub struct TestRunDir {
    path: PathBuf,
    created: RefCell<Vec<PathBuf>>,
}

impl TestRunDir {
    pub fn acquire(label: &str) -> Self {
        let root = test_root();
        fs::create_dir_all(&root)
            .unwrap_or_else(|error| panic!("创建测试根 {} 失败：{error}", root.display()));
        for attempt in 0..64 {
            let candidate = root.join(format!("{label}-{}-{attempt}", std::process::id()));
            match fs::create_dir(&candidate) {
                Ok(()) => {
                    return Self {
                        path: candidate,
                        created: RefCell::new(Vec::new()),
                    };
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    panic!("独占创建运行目录 {} 失败：{error}", candidate.display())
                }
            }
        }
        panic!("在 {} 下找不到可独占创建的运行目录", root.display());
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 登记本轮将创建的文件，退出时只删除这些文件。
    pub fn file(&self, name: &str) -> PathBuf {
        let path = self.path.join(name);
        self.created.borrow_mut().push(path.clone());
        path
    }
}

impl Drop for TestRunDir {
    fn drop(&mut self) {
        for file in self.created.borrow().iter() {
            let _ = fs::remove_file(file);
        }
        let _ = fs::remove_dir(&self.path);
    }
}

/// 逐段累积二进制缓冲与 bufferViews、accessors 的 JSON 片段。
#[derive(Default)]
pub struct BufferBuilder {
    pub bytes: Vec<u8>,
    pub views: Vec<String>,
    pub accessors: Vec<String>,
}

impl BufferBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    fn align4(&mut self) {
        while self.bytes.len() % 4 != 0 {
            self.bytes.push(0);
        }
    }

    /// 申请一个 bufferView 并返回下标；调用方随后写入对应字节。
    pub fn begin_view(&mut self, length: usize, target: Option<u32>) -> usize {
        self.align4();
        let offset = self.bytes.len();
        let target = target.map_or(String::new(), |value| format!(",\"target\":{value}"));
        self.views.push(format!(
            "{{\"buffer\":0,\"byteOffset\":{offset},\"byteLength\":{length}{target}}}"
        ));
        self.views.len() - 1
    }

    pub fn push_bytes(&mut self, data: &[u8]) {
        self.bytes.extend_from_slice(data);
    }

    /// 写入浮点属性并返回 accessor 下标。
    pub fn float_accessor(
        &mut self,
        values: &[f32],
        kind: &str,
        count: usize,
        min_max: Option<([f32; 3], [f32; 3])>,
    ) -> usize {
        let mut bytes = Vec::with_capacity(values.len() * 4);
        for value in values {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let view = self.begin_view(bytes.len(), Some(34962));
        self.push_bytes(&bytes);
        let mut json = format!(
            "{{\"bufferView\":{view},\"componentType\":5126,\"count\":{count},\"type\":\"{kind}\""
        );
        if let Some((min, max)) = min_max {
            json.push_str(&format!(
                ",\"min\":[{},{},{}],\"max\":[{},{},{}]",
                min[0], min[1], min[2], max[0], max[1], max[2]
            ));
        }
        json.push('}');
        self.accessors.push(json);
        self.accessors.len() - 1
    }

    /// 写入 16 位无符号索引并返回 accessor 下标。
    pub fn index_accessor(&mut self, values: &[u16]) -> usize {
        let mut bytes = Vec::with_capacity(values.len() * 2);
        for value in values {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let view = self.begin_view(bytes.len(), Some(34963));
        self.push_bytes(&bytes);
        self.accessors.push(format!(
            "{{\"bufferView\":{view},\"componentType\":5123,\"count\":{},\"type\":\"SCALAR\"}}",
            values.len()
        ));
        self.accessors.len() - 1
    }

    /// 写入一张内嵌图像并返回 bufferView 下标。
    pub fn image_view(&mut self, png: &[u8]) -> usize {
        let view = self.begin_view(png.len(), None);
        self.push_bytes(png);
        view
    }

    pub fn views_json(&self) -> String {
        self.views.join(",")
    }

    pub fn accessors_json(&self) -> String {
        self.accessors.join(",")
    }
}

/// 把 JSON 与二进制块写成 GLB 文件。
pub fn write_glb(path: &Path, json: &str, bin: &[u8]) -> io::Result<()> {
    let mut json_bytes = json.as_bytes().to_vec();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let mut bin_bytes = bin.to_vec();
    while bin_bytes.len() % 4 != 0 {
        bin_bytes.push(0);
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin_bytes.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&bin_bytes);
    let mut file = fs::File::create(path)?;
    file.write_all(&out)?;
    file.sync_all()
}

/// 写一个纯 JSON 的 .gltf 文件。
pub fn write_gltf(path: &Path, json: &str) -> io::Result<()> {
    fs::write(path, json)
}

/// 合成夹具的两种图元：带索引、带 UV 与法线的三角形，以及不带索引的三角形。
pub struct PairFixture {
    pub positions: [[f32; 3]; 6],
}

/// 生成双节点、双材质、索引与非索引图元并存的标准夹具。
///
/// 节点 0 是父节点（平移 [1,0,0]），节点 1 是子节点（平移 [0,0,2]、缩放 [2,1,0.5]），
/// 子节点引用一个含两个图元的网格：图元 0 带索引、UV、法线并使用带贴图的材质，
/// 图元 1 不带索引与 UV，使用只有基础色因子的材质。
pub fn write_pair_glb(path: &Path, png: &[u8]) -> io::Result<()> {
    let mut buffer = BufferBuilder::new();
    let positions0 = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let uvs0 = [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0];
    let normals0 = [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let positions1 = [0.0f32, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0];

    let position0 = buffer.float_accessor(
        &positions0,
        "VEC3",
        3,
        Some(([0.0, 0.0, 0.0], [1.0, 1.0, 0.0])),
    );
    let uv0 = buffer.float_accessor(&uvs0, "VEC2", 3, None);
    let normal0 = buffer.float_accessor(&normals0, "VEC3", 3, None);
    let index0 = buffer.index_accessor(&[0, 1, 2]);
    let position1 = buffer.float_accessor(
        &positions1,
        "VEC3",
        3,
        Some(([0.0, 0.0, 1.0], [1.0, 1.0, 1.0])),
    );
    let image = buffer.image_view(png);

    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\"nodes\":[{{\"name\":\"parent\",\"translation\":[1,0,0],\"children\":[1]}},{{\"name\":\"child\",\"mesh\":0,\"translation\":[0,0,2],\"scale\":[2,1,0.5]}}],\"meshes\":[{{\"name\":\"pair\",\"primitives\":[{{\"attributes\":{{\"POSITION\":{position0},\"TEXCOORD_0\":{uv0},\"NORMAL\":{normal0}}},\"indices\":{index0},\"material\":0}},{{\"attributes\":{{\"POSITION\":{position1}}},\"material\":1}}]}}],\"materials\":[{{\"name\":\"textured\",\"pbrMetallicRoughness\":{{\"baseColorFactor\":[1,1,1,1],\"baseColorTexture\":{{\"index\":0}}}}}},{{\"name\":\"plain\",\"pbrMetallicRoughness\":{{\"baseColorFactor\":[0.5,0.25,0.125,1]}}}}],\"textures\":[{{\"source\":0}}],\"images\":[{{\"bufferView\":{image},\"mimeType\":\"image/png\"}}],\"buffers\":[{{\"byteLength\":{}}}],\"bufferViews\":[{}],\"accessors\":[{}]}}",
        buffer.bytes.len(),
        buffer.views_json(),
        buffer.accessors_json()
    );
    write_glb(path, &json, &buffer.bytes)
}

/// 生成只含一个无网格节点的空模型。
pub fn write_empty_glb(path: &Path) -> io::Result<()> {
    let json = "{\"asset\":{\"version\":\"2.0\"},\"scene\":0,\"scenes\":[{\"nodes\":[0]}],\"nodes\":[{\"name\":\"empty\"}]}";
    write_glb(path, json, &[])
}

/// 生成缓冲声明长度大于实际数据的损坏 GLB。
pub fn write_short_buffer_glb(path: &Path) -> io::Result<()> {
    let mut buffer = BufferBuilder::new();
    let positions = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let position = buffer.float_accessor(
        &positions,
        "VEC3",
        3,
        Some(([0.0, 0.0, 0.0], [1.0, 1.0, 0.0])),
    );
    let declared = buffer.bytes.len() + 1024;
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\"nodes\":[{{\"name\":\"n\",\"mesh\":0}}],\"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":{position}}}}}]}}],\"buffers\":[{{\"byteLength\":{declared}}}],\"bufferViews\":[{}],\"accessors\":[{}]}}",
        buffer.views_json(),
        buffer.accessors_json()
    );
    write_glb(path, &json, &buffer.bytes)
}

/// 生成引用外部贴图文件的 glTF，贴图文件由调用方决定是否创建。
pub fn write_external_texture_gltf(path: &Path, image_uri: &str) -> io::Result<()> {
    let mut buffer = BufferBuilder::new();
    let positions = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let uvs = [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0];
    let position = buffer.float_accessor(
        &positions,
        "VEC3",
        3,
        Some(([0.0, 0.0, 0.0], [1.0, 1.0, 0.0])),
    );
    let uv = buffer.float_accessor(&uvs, "VEC2", 3, None);
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\"nodes\":[{{\"name\":\"n\",\"mesh\":0}}],\"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":{position},\"TEXCOORD_0\":{uv}}},\"material\":0}}]}}],\"materials\":[{{\"name\":\"m\",\"pbrMetallicRoughness\":{{\"baseColorTexture\":{{\"index\":0}}}}}}],\"textures\":[{{\"source\":0}}],\"images\":[{{\"uri\":\"{image_uri}\",\"mimeType\":\"image/png\"}}],\"buffers\":[{{\"uri\":\"data.bin\",\"byteLength\":{}}}],\"bufferViews\":[{}],\"accessors\":[{}]}}",
        buffer.bytes.len(),
        buffer.views_json(),
        buffer.accessors_json()
    );
    let bin_path = path.with_file_name("data.bin");
    fs::write(&bin_path, &buffer.bytes)?;
    write_gltf(path, &json)
}
