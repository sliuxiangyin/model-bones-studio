//! GLB 皮肤布局：ARP 身体骨为唯一身体骨架，非身体部件（面部/FaceIt）引用的
//! 旧 SHA 骨及祖先闭包作为附加 joints 保留（3.5），3.6 起旧 `head` 子树挂接在
//! ARP `head.x` 下（停止在 head，不再追加其上的旧躯干祖先），rest 世界矩阵不变，
//! 身体姿态下脸/眼/牙/舌随 `head.x` 单次跟随且不与 ARP 蒙皮重复变形。

use crate::arp::body_export::BodyExport;
use crate::loader::{MeshPart, Vertex};
use crate::skeleton::DraftSkeleton;
use anyhow::{Context, Result, ensure};
use glam::{Mat3, Mat4};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::f32::consts::FRAC_PI_2;

/// 旧 SHA 骨架（仅供非身体部件关节引用与祖先闭包）。
struct LegacyBones {
    names: Vec<String>,
    parents: Vec<Option<usize>>,
    worlds: Vec<Mat4>,
    deform: Vec<bool>,
}

impl LegacyBones {
    fn build(skeleton: &DraftSkeleton) -> Self {
        let basis = Mat4::from_rotation_x(-FRAC_PI_2);
        let names: Vec<String> = skeleton.bones.iter().map(|b| b.name.clone()).collect();
        let index: HashMap<&str, usize> = names
            .iter()
            .enumerate()
            .map(|(i, name)| (name.as_str(), i))
            .collect();
        let parents: Vec<Option<usize>> = skeleton
            .bones
            .iter()
            .map(|b| b.parent.as_deref().and_then(|name| index.get(name).copied()))
            .collect();
        let worlds: Vec<Mat4> = skeleton
            .bones
            .iter()
            .map(|b| basis * Mat4::from_translation(b.head) * Mat4::from_mat3(b.axes))
            .collect();
        let deform = skeleton.bones.iter().map(|b| b.deform).collect();
        Self {
            names,
            parents,
            worlds,
            deform,
        }
    }
}

/// 写出前的皮肤计划：骨节点、scene 根、skin 关节表与逆绑定矩阵。
pub(super) struct SkinPlan {
    pub nodes: Vec<Value>,
    pub roots: Vec<usize>,
    pub joints: Vec<usize>,
    pub skeleton: usize,
    pub inverse: Vec<[f32; 16]>,
    /// 旧 SHA 骨下标 → skin 关节下标；未纳入闭包为 `usize::MAX`。
    pub legacy_map: Vec<usize>,
    pub arp_count: usize,
    pub legacy_count: usize,
}

fn node_json(name: &str, local: Mat4, deform: bool, children: &[usize]) -> Result<Value> {
    let (_, rotation, translation) = local.to_scale_rotation_translation();
    ensure!(
        translation.is_finite() && rotation.is_finite(),
        "骨骼 {name} 局部变换无效"
    );
    let mut node = json!({
        "name": name,
        "translation": translation.to_array(),
        "rotation": rotation.normalize().to_array(),
        "extras": {"deform": deform}
    });
    if !children.is_empty() {
        node["children"] = json!(children);
    }
    Ok(node)
}

/// 旧 SHA 骨中被非身体部件顶点引用者及其祖先闭包（按旧下标升序）。
///
/// 3.6：头部子树在旧 `head` 处停止收集祖先——`head` 的父级改由 ARP `head.x`
/// 挂接，因此不再把旧 `neck/chest/spine_*/pelvis/root` 追加为独立 legacy 链。
/// 其它非身体部件（衣物等）若引用旧躯干骨，仍按原链收集。
fn legacy_closure(
    legacy: &LegacyBones,
    parts: &[MeshPart],
    vertices: &[Vertex],
    head: Option<usize>,
) -> Result<BTreeSet<usize>> {
    let mut used = BTreeSet::new();
    let mut stack = Vec::new();
    for part in parts.iter().filter(|p| !p.is_body && p.index_count > 0) {
        let end = part.vertex_start + part.vertex_count;
        ensure!(end <= vertices.len(), "部件 {} 顶点范围越界", part.node);
        for vertex in &vertices[part.vertex_start..end] {
            for (slot, &joint) in vertex.joints.iter().enumerate() {
                if vertex.weights[slot] == 0.0 {
                    // 零权重槽只是 4 槽填充，不构成对旧骨的引用。
                    continue;
                }
                let old = joint as usize;
                ensure!(
                    old < legacy.names.len(),
                    "部件 {} 引用越界关节 {old}",
                    part.node
                );
                if used.insert(old) {
                    stack.push(old);
                }
            }
        }
    }
    while let Some(old) = stack.pop() {
        if Some(old) == head {
            // 旧 head 子树挂接到 ARP head.x，不再向上追加旧躯干祖先。
            continue;
        }
        if let Some(parent) = legacy.parents[old] {
            if used.insert(parent) {
                stack.push(parent);
            }
        }
    }
    Ok(used)
}

pub(super) fn plan(
    body: &BodyExport,
    legacy: Option<&DraftSkeleton>,
    parts: &[MeshPart],
    vertices: &[Vertex],
) -> Result<SkinPlan> {
    ensure!(!body.bones.is_empty(), "ARP 变形骨为空");
    let basis = Mat4::from_rotation_x(-FRAC_PI_2);
    let arp_worlds: Vec<Mat4> = body
        .bones
        .iter()
        .map(|b| {
            basis
                * Mat4::from_translation(b.head)
                * Mat4::from_mat3(Mat3::from_cols_array_2d(&b.matrix()))
        })
        .collect();
    let arp_count = body.bones.len();
    let arp_root = body
        .bones
        .iter()
        .position(|b| b.name == "root.x")
        .or_else(|| body.bones.iter().position(|b| b.parent.is_none()))
        .context("ARP 骨架没有根骨")?;
    ensure!(body.bones[arp_root].parent.is_none(), "ARP 根骨不应有父级");

    let mut names: Vec<String> = body.bones.iter().map(|b| b.name.clone()).collect();
    let mut parents: Vec<Option<usize>> = body.bones.iter().map(|b| b.parent).collect();
    let mut worlds = arp_worlds;
    let mut deform: Vec<bool> = vec![true; arp_count];
    let mut legacy_map = Vec::new();
    for i in 0..names.len() {
        ensure!(
            !names[..i].contains(&names[i]),
            "ARP 骨名重复：{}",
            names[i]
        );
        if let Some(parent) = parents[i] {
            ensure!(parent < arp_count && parent != i, "ARP 骨父级无效：{}", names[i]);
        }
    }
    if let Some(skeleton) = legacy {
        let legacy_bones = LegacyBones::build(skeleton);
        let legacy_head = legacy_bones.names.iter().position(|name| name == "head");
        let arp_head = body.bones.iter().position(|bone| bone.name == "head.x");
        let closure = legacy_closure(&legacy_bones, parts, vertices, legacy_head)?;
        legacy_map = vec![usize::MAX; legacy_bones.names.len()];
        let mut old_to_new = HashMap::new();
        for &old in &closure {
            let new = worlds.len();
            old_to_new.insert(old, new);
            legacy_map[old] = new;
            let name = legacy_bones.names[old].clone();
            ensure!(!names.contains(&name), "ARP 与旧骨架骨名冲突：{name}");
            names.push(name);
            parents.push(None);
            worlds.push(legacy_bones.worlds[old]);
            deform.push(legacy_bones.deform[old]);
        }
        for &old in &closure {
            let new = old_to_new[&old];
            let parent = if Some(old) == legacy_head {
                // 旧 head 子树挂到 ARP head.x；缺 head.x 时明确报错，不回退旧链。
                let arp_head = arp_head.context("ARP 骨架缺少 head.x，无法挂接头部")?;
                ensure!(arp_head != new, "头部挂接回环：head → head.x");
                Some(arp_head)
            } else {
                legacy_bones.parents[old].and_then(|p| old_to_new.get(&p).copied())
            };
            if let Some(parent) = parent {
                ensure!(parent != new, "旧骨父级回环：{}", legacy_bones.names[old]);
            }
            parents[new] = parent;
        }
    }
    let total = names.len();
    let legacy_count = total - arp_count;
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); total];
    let mut roots = Vec::new();
    for (i, parent) in parents.iter().enumerate() {
        if let Some(p) = parent {
            ensure!(*p < total && *p != i, "骨骼 {i} 父级无效");
            children[*p].push(i);
        } else {
            roots.push(i);
        }
    }
    let mut nodes = Vec::with_capacity(total);
    for i in 0..total {
        let world = worlds[i];
        let local = match parents[i] {
            Some(p) => worlds[p].inverse() * world,
            None => world,
        };
        nodes.push(node_json(&names[i], local, deform[i], &children[i])?);
    }
    let inverse = worlds.iter().map(|m| m.inverse().to_cols_array()).collect();
    Ok(SkinPlan {
        nodes,
        roots,
        joints: (0..total).collect(),
        skeleton: arp_root,
        inverse,
        legacy_map,
        arp_count,
        legacy_count,
    })
}
