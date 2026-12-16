"""
A1: 导出 FaceIt 骨网（FaceitRig.blend）的完整静态结构。

与早期 ad-hoc dump 的差别（早期版缺 use_connect / matrix_local）：
  * use_connect —— S3 摆骨必须复刻 Blender 编辑骨语义：父骨 tail 改动会带动
    相连子骨的 head；相连子骨 head 改动会反过来改父骨 tail。
  * matrix_local —— 骨静止矩阵（含 roll），离线烘焙做 delta 重锚定时要用。

跑法：
  blender.exe -b --factory-startup --python tools/dump_faceit_rig.py

产物：
  assets/faceit/faceit_rig.json
"""
import bpy
import json
import os
import sys
import traceback

FACEIT_DIR = r"D:/blender/plugins/addons/FaceIt"
RIG_BLEND = os.path.join(FACEIT_DIR, "resources", "FaceitRig.blend")
OUT_JSON = r"D:/code/model-bones-studio/assets/faceit/faceit_rig.json"


def log(*a):
    print("[A1]", *a)
    sys.stdout.flush()


def main():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    with bpy.data.libraries.load(RIG_BLEND, link=False) as (src, dst):
        dst.objects = list(src.objects)
    rig = None
    for ob in dst.objects:
        if ob is None:
            continue
        bpy.context.scene.collection.objects.link(ob)
        if ob.type == 'ARMATURE' and rig is None:
            rig = ob
    if rig is None:
        raise RuntimeError("未拿到 ARMATURE 对象")

    arm = rig.data
    log("骨架:", rig.name, "骨数:", len(arm.bones))

    # 层级顺序（父在前），摆骨按这个顺序遍历才能保证父骨先于子骨
    ordered = []

    def walk(bone):
        ordered.append(bone)
        for child in bone.children:
            walk(child)

    for bone in arm.bones:
        if bone.parent is None:
            walk(bone)

    bones = []
    for bone in ordered:
        m = bone.matrix_local
        bones.append({
            "name": bone.name,
            "parent": bone.parent.name if bone.parent else None,
            "deform": bool(bone.use_deform),
            "use_connect": bool(bone.use_connect),
            "head": [bone.head_local.x, bone.head_local.y, bone.head_local.z],
            "tail": [bone.tail_local.x, bone.tail_local.y, bone.tail_local.z],
            "length": bone.length,
            "matrix_local": [[m[r][c] for c in range(4)] for r in range(4)],
        })

    out = {
        "source": "FaceitRig.blend",
        "blender_version": bpy.app.version_string,
        "armature": rig.name,
        "bone_count": len(bones),
        "deform_count": sum(1 for b in bones if b["deform"]),
        "connected_count": sum(1 for b in bones if b["use_connect"]),
        "note": (
            "head/tail/matrix_local 为骨架空间（Blender Z-up，角色朝 -Y）。"
            "use_connect 决定编辑骨联动：父骨 tail 变会带动相连子骨 head，"
            "相连子骨 head 变会改父骨 tail。S3 摆骨必须按 hierarchy 顺序 + 该语义复刻。"
        ),
        "bones": bones,
    }
    os.makedirs(os.path.dirname(OUT_JSON), exist_ok=True)
    with open(OUT_JSON, "w", encoding="utf-8") as f:
        json.dump(out, f, ensure_ascii=False, separators=(",", ":"))
    log(f"已写出 {OUT_JSON}  ({os.path.getsize(OUT_JSON)/1024:.0f} KB)")
    log(f"骨 {len(bones)} / deform {out['deform_count']} / connected {out['connected_count']}")


if __name__ == "__main__":
    try:
        main()
    except Exception:
        traceback.print_exc()
        sys.exit(1)
