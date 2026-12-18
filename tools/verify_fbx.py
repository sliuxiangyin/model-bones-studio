# 回读校验：把导出的 FBX 重新读进 Blender，核对骨架、蒙皮、形态键是否还在。
#
# 用法：
#   blender -b --factory-startup --python tools/verify_fbx.py -- <file.fbx>
import json
import sys

import bpy

argv = sys.argv[sys.argv.index("--") + 1 :]
src = argv[0]

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.fbx(filepath=src)

report = {"armatures": [], "meshes": []}
for obj in bpy.data.objects:
    if obj.type == "ARMATURE":
        report["armatures"].append({"name": obj.name, "bones": len(obj.data.bones)})
    elif obj.type == "MESH":
        blocks = obj.data.shape_keys.key_blocks if obj.data.shape_keys else []
        report["meshes"].append(
            {
                "name": obj.name,
                "verts": len(obj.data.vertices),
                "vertex_groups": len(obj.vertex_groups),
                "skin": any(m.type == "ARMATURE" for m in obj.modifiers),
                "shapes": len(blocks) - 1 if blocks else 0,
                "first_shapes": [b.name for b in blocks[1:6]] if blocks else [],
            }
        )

print("VERIFY_REPORT " + json.dumps(report, ensure_ascii=False))
