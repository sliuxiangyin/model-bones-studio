//! ARP 3.78.46 `armature_presets/human.blend` 模板（339 骨）的只读快照。
//!
//! 由 `tools/arp_reference.py -- template` 在后台 Blender 5.2.3 中直接读取原版预设生成；
//! 含参考骨、匹配后骨、自定义形状对象清单。阶段 1 只用参考骨与身体相关骨。

use super::bbone_spline::BboneProps;
use serde::Deserialize;
use serde_json::Value;
use std::sync::OnceLock;

fn default_bbone_segments() -> i32 {
    1
}

const SOURCE: &[u8] = include_bytes!("../../../../../../assets/arp/human_template.json");

#[derive(Debug, Deserialize)]
pub struct HumanTemplate {
    pub source: String,
    pub addon_sha256: String,
    pub blender: String,
    pub armature: TemplateArmature,
    pub objects: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct TemplateArmature {
    pub name: String,
    pub scale: [f32; 3],
    pub location: [f32; 3],
    pub rotation_euler: [f32; 3],
    /// human.blend 打开时（未缩放、未进编辑模式）的 `dimensions`，用于 `_match_ref` 初始缩放。
    pub initial_dimensions: [f32; 3],
    pub data_props: Value,
    pub object_props: Value,
    pub collections: Vec<BoneCollection>,
    pub bones: Vec<TemplateBone>,
}

#[derive(Debug, Deserialize)]
pub struct BoneCollection {
    pub name: String,
    pub visible: bool,
    pub parent: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TemplateBone {
    pub name: String,
    pub parent: Option<String>,
    pub head: [f32; 3],
    pub tail: [f32; 3],
    pub roll: Option<f32>,
    pub connect: bool,
    pub deform: bool,
    /// Blender `Bone.bbone_segments`：>1 时 ARMATURE_AUTO 把变形骨展开为多段热源。
    #[serde(default = "default_bbone_segments")]
    pub bbone_segments: i32,
    /// Blender \`Bone\` 其余 B-Bone 属性（rest 姿态段端点由它们决定）。
    /// Blender B-Bone 其余属性（rest 姿态段端点由它们决定）。
    #[serde(default)]
    pub bbone: BboneProps,
    pub inherit_scale: String,
    pub local_location: bool,
    pub collections: Vec<String>,
    pub props: Value,
    pub pose_props: Value,
    pub constraints: Vec<Value>,
    pub custom_shape: Option<String>,
}

impl TemplateBone {
    /// ARP 参考骨命名：根与脊柱用 `*_ref.x`，四肢和手指用 `*_ref.l/.r`。
    pub fn is_reference(&self) -> bool {
        self.name.ends_with("_ref.x") || self.name.contains("_ref.")
    }
}

impl HumanTemplate {
    pub fn get() -> &'static Self {
        static INSTANCE: OnceLock<HumanTemplate> = OnceLock::new();
        INSTANCE.get_or_init(|| {
            serde_json::from_slice(SOURCE).expect("ARP human 模板 JSON 解析失败")
        })
    }

    pub fn bone(&self, name: &str) -> Option<&TemplateBone> {
        self.armature.bones.iter().find(|bone| bone.name == name)
    }

    pub fn deform_bones(&self) -> impl Iterator<Item = &TemplateBone> {
        self.armature.bones.iter().filter(|bone| bone.deform)
    }

    pub fn reference_bones(&self) -> impl Iterator<Item = &TemplateBone> {
        self.armature.bones.iter().filter(|bone| bone.is_reference())
    }

    pub fn collection(&self, name: &str) -> Option<&BoneCollection> {
        self.armature.collections.iter().find(|c| c.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_template_keeps_the_original_armature_shape() {
        let tpl = HumanTemplate::get();
        assert!(tpl.source.contains("auto_rig_pro_master 3.78.46"));
        assert_eq!(tpl.addon_sha256.len(), 64);
        assert_eq!(tpl.armature.name, "rig");
        assert_eq!(tpl.armature.bones.len(), 339);
        assert_eq!(tpl.armature.collections.len(), 23);
        assert_eq!(tpl.deform_bones().count(), 67);
        assert_eq!(tpl.reference_bones().count(), 65);
        assert_eq!(tpl.armature.initial_dimensions[2], 1.8392913);
    }

    #[test]
    fn reference_chain_and_body_head_are_present() {
        let tpl = HumanTemplate::get();
        let root = tpl.bone("root_ref.x").expect("root_ref.x");
        assert!(root.parent.is_none());
        assert!(!root.deform);
        let spine = tpl.bone("spine_01_ref.x").expect("spine_01_ref.x");
        assert_eq!(spine.parent.as_deref(), Some("root_ref.x"));
        assert!(spine.connect);
        let head = tpl.bone("head.x").expect("head.x");
        assert!(head.deform);
        assert_eq!(head.parent.as_deref(), Some("c_head.x"));
        assert!(tpl.bone("head_ref.x").is_some());
        assert!(tpl.bone("neck_ref.x").is_some());
    }

    #[test]
    fn no_facial_bones_in_the_body_template() {
        let tpl = HumanTemplate::get();
        let forbidden = [
            "c_jaw", "c_eye", "c_lips", "c_tongue", "c_teeth", "c_eyebrow", "c_skull", "ear_ref",
        ];
        for bone in &tpl.armature.bones {
            for marker in forbidden {
                assert!(
                    !bone.name.starts_with(marker) && !bone.name.contains(marker),
                    "human 模板不应含面部骨 {}（命中 {}）",
                    bone.name,
                    marker
                );
            }
        }
    }

    #[test]
    fn rig_metadata_and_custom_shapes_are_recorded() {
        let tpl = HumanTemplate::get();
        assert!(tpl.armature.data_props.get("rig_id").is_some());
        assert!(tpl.objects.iter().any(|name| name.starts_with("cs_")));
        assert!(tpl.collection("Layer 1").is_some());
    }
}
