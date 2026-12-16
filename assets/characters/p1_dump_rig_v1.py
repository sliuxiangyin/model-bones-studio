"""Dump the SHA Skeleton 1.0 reference rig to JSON for Studio-side comparison.

Read-only: loads the blend file in background mode, walks the armature
edit-bone rest data, and prints one JSON document to stdout. The file is
never saved. Run with:

  blender --background <blend> --python p1_dump_rig_v1.py
"""

import json

import bpy

rig = bpy.data.objects["SHA_Rig_v1"]
world = rig.matrix_world

bones = []
for bone in sorted(rig.data.bones, key=lambda b: b.name):
    matrix = world @ bone.matrix_local
    bones.append({
        "name": bone.name,
        "parent": bone.parent.name if bone.parent else None,
        "use_deform": bool(bone.use_deform),
        "head": [round(v, 6) for v in (world @ bone.head_local)],
        "tail": [round(v, 6) for v in (world @ bone.tail_local)],
        "length": round(bone.length, 6),
        "local_axes": [
            [round(matrix[r][c], 6) for r in range(3)]
            for c in range(3)
        ],
    })

# Write directly to a file: Blender addon logs contaminate stdout, so the JSON
# must not be scraped from console output.
output_path = r"D:\code\model-bones-studio\assets\characters\nren-12_p1_rig_v1_sha_axes.json"
with open(output_path, "w", encoding="utf-8") as handle:
    json.dump({"armature": rig.name, "bone_count": len(bones), "bones": bones}, handle, ensure_ascii=False, indent=1)
print("RIG_JSON_WRITTEN", len(bones))
