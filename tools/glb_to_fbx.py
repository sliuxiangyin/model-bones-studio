# GLB → FBX（Unity / 团结引擎用），保留骨架、蒙皮权重、形态键（BlendShape）。
#
# 用法：
#   blender -b --python tools/glb_to_fbx.py -- <in.glb> <out.fbx>
#
# 关键点：
# - 不应用修改器（`use_mesh_modifiers=False`），否则骨架修改器会被烘焙掉、蒙皮丢失。
# - `add_leaf_bones=False`：否则末端会多出 Unity 里没用的空骨骼。
# - `bake_anim=False`：源文件没有动画时不必生成。
# - `FBX_SCALE_NONE` + 默认 Y-up/-Z forward：Unity 侧导入缩放为 1、朝向不翻转。
import json
import sys

import bpy

argv = sys.argv[sys.argv.index("--") + 1 :]
src, dst = argv[0], argv[1]

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=src)

# glTF 的 morph target 名在 `targetNames`；没有名字时 Blender 会给 Key 1..N，
# Unity 侧就只能按下标访问，这里先报出来。
report = {"meshes": [], "armatures": [], "shape_names": {}}
for obj in bpy.data.objects:
    if obj.type == "MESH":
        blocks = obj.data.shape_keys.key_blocks if obj.data.shape_keys else []
        names = [block.name for block in blocks[1:]]
        report["meshes"].append(
            {
                "name": obj.name,
                "verts": len(obj.data.vertices),
                "loose_verts": len(obj.data.vertices) - sum(len(p.vertices) for p in obj.data.polygons),
                "shape_keys": len(names),
                "modifiers": [m.type for m in obj.modifiers],
            }
        )
        if names:
            report["shape_names"][obj.name] = names
    elif obj.type == "ARMATURE":
        report["armatures"].append(
            {"name": obj.name, "bones": len(obj.data.bones), "scale": list(obj.scale)}
        )

bpy.ops.export_scene.fbx(
    filepath=dst,
    object_types={"ARMATURE", "MESH"},
    use_mesh_modifiers=False,
    mesh_smooth_type="FACE",
    add_leaf_bones=False,
    bake_anim=False,
    apply_scale_options="FBX_SCALE_NONE",
    path_mode="COPY",
    embed_textures=True,
    use_selection=False,
)

print("CONVERT_REPORT " + json.dumps(report, ensure_ascii=False))
