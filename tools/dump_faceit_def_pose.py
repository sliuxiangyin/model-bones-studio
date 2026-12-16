"""
A4: 导出 FaceIt 90 根 DEF 骨的姿态表（消化约束链）

原理：
  FaceIt 姿势表驱动的是 68 根【控制骨】，真正拉皮肤的是 90 根【DEF 骨】，
  两者靠 Blender 约束链传导（36 根 DEF 骨与控制骨是兄弟关系，父子链推不出）。
  本脚本用 Blender 当 .blend 解析器：载入 FaceitRig.blend → 重建 52 形 Action
  → 逐帧 depsgraph 求值 → 读 90 根 DEF 骨相对静止姿态的变换增量 → 落 JSON。

跑法：
  blender.exe -b --python tools/dump_faceit_def_pose.py

产物：
  assets/faceit/faceit_def_pose.json

## 必须复刻 FaceIt 的 Action 加载语义（否则姿态表全是脏数据）

`.face` 里每条通道**只在用到它的表情帧上**打关键帧。FaceIt 加载
（`animate/animate_operators.py::FACEIT_OT_LoadExpressions`）时会：

1. 对每个表情帧 `N` 追加 **zero frames** `N-9` / `N+1`，值取该属性的**默认值**；
2. 全部关键帧设 **LINEAR** 插值。

这样在任意表情帧 `N` 上，没被这个表情用到的通道两侧都是默认值，线性插值回来
正好是默认值——每个表情互不串扰。**不补 zero frames 的话 Blender F-Curve 会
常量外推，前一个表情的值会残留到后一个表情里**（第一版就是这么翻车的：
`noseSneerLeft` 和 `tongueOut` 的眼睑/下颌/眼球 delta 完全相同）。

另外两点也照抄 FaceIt：
* 旋转通道按骨的实际 `rotation_mode` 转换（`.face` 里可能是 euler，骨可能是四元数）；
* 程序化眨眼是 `matrix.translation = ...` 之后 **keyframe_insert**，不是直接改矩阵。

脚本自带**残留自检**：每个表情帧上逐通道核对「该帧关键值 or 默认值」，
不符就写进产物并打印，杜绝脏数据静默通过。
"""
import bpy
import json
import os
import re
import sys
import traceback

from mathutils import Euler, Matrix, Quaternion, Vector

FACEIT_DIR = r"D:/blender/plugins/addons/FaceIt"
RIG_BLEND = os.path.join(FACEIT_DIR, "resources", "FaceitRig.blend")
EXPR_FACE = r"D:/code/model-bones-studio/assets/faceit/arkit_expressions.face"
OUT_JSON = r"D:/code/model-bones-studio/assets/faceit/faceit_def_pose.json"

# 与 FaceIt `animate/animate_utils.py` 一致
BONE_NAME_PATTERN = re.compile(r'^pose\.bones\["([^"]+)"\]')
CUSTOM_PROPERTY_PATTERN = re.compile(r'^\[["\']([^"^\']+?)["\']\]')
BONE_PROPERTY_PATTERN = re.compile(r'\A\.(\w+)(?:(?![.\[\]])\b)(?!\["?[^"]+"?\])')
CONSTRAINT_PATTERN = re.compile(r'^\.constraints\["([^"]+)"\]\.(\w+)')

RESIDUAL_TOLERANCE = 1e-5


def log(*a):
    print("[A4]", *a)
    sys.stdout.flush()


def reset_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def append_rig():
    """从 FaceitRig.blend 追加骨架对象。"""
    with bpy.data.libraries.load(RIG_BLEND, link=False) as (src, dst):
        log("blend 内对象数:", len(src.objects))
        dst.objects = list(src.objects)
    rig = None
    for ob in dst.objects:
        if ob is None:
            continue
        bpy.context.scene.collection.objects.link(ob)
        if ob.type == 'ARMATURE' and rig is None:
            rig = ob
    return rig


# ---- FaceIt 的数据路径 / 旋转模式工具（照抄 animate_utils.py） -----------------

def parse_pose_bone_data_path(data_path):
    result = {"bone_name": "", "prop_name": "", "custom_prop_name": ""}
    bone_match = BONE_NAME_PATTERN.match(data_path)
    if bone_match:
        result["bone_name"] = bone_match.group(1)
        remaining = data_path[bone_match.end():]
        custom_match = CUSTOM_PROPERTY_PATTERN.search(remaining)
        if custom_match:
            result["custom_prop_name"] = custom_match.group(1)
        elif CONSTRAINT_PATTERN.search(remaining):
            pass
        else:
            prop_match = BONE_PROPERTY_PATTERN.search(remaining)
            if prop_match:
                result["prop_name"] = prop_match.group(1)
    return result


def get_rotation_mode(target):
    rot_mode = target.rotation_mode
    if len(rot_mode) <= 3:
        rot_mode = 'EULER'
    return rot_mode


def get_data_path_from_rotation_mode(rot_mode):
    if rot_mode == 'EULER':
        return 'rotation_euler'
    return f'rotation_{rot_mode.lower()}'


def get_rotation_mode_from_data_path_val(dp):
    return dp[dp.find("rotation_") + 9:].upper()


def get_value_as_rotation(rot_mode, rotation_value):
    if rot_mode == 'EULER':
        return Euler(rotation_value)
    if rot_mode == 'QUATERNION':
        return Quaternion(rotation_value)
    angle = rotation_value.pop(0)
    axis = Vector(rotation_value)
    return Matrix.Rotation(angle, 4, axis)


def convert_rotation_values(rot, rot_mode_from, rot_mode_to):
    if rot_mode_from == rot_mode_to:
        return rot
    if rot_mode_from == 'EULER':
        rot = rot.to_quaternion()
        if rot_mode_to == 'AXIS_ANGLE':
            vec, angle = rot.to_axis_angle()
            return [angle] + [i for i in vec]
        return rot
    if rot_mode_from == 'QUATERNION':
        if rot_mode_to == 'EULER':
            return rot.to_euler()
        vec, angle = rot.to_axis_angle()
        return [angle] + [i for i in vec]
    if rot_mode_to == 'EULER':
        return rot.to_euler()
    return rot.to_quaternion()


# ---- F-Curve 兼容层（Blender 4.4+ 分层 Action） --------------------------------

def get_fcurves(rig):
    act = rig.animation_data.action
    try:
        slot = act.slots.new(id_type='OBJECT', name=rig.name)
        rig.animation_data.action_slot = slot
        layer = act.layers.new("Layer")
        strip = layer.strips.new(type='KEYFRAME')
        cbag = strip.channelbag(slot, ensure=True)
        log("使用分层 Action channelbag")
        return cbag.fcurves
    except Exception as e:  # noqa: BLE001
        log("分层 Action 不可用，回退 action.fcurves:", type(e).__name__, e)
        return act.fcurves


def new_fcurve(fcurves, dp, index, grp_name=""):
    try:
        return fcurves.new(data_path=dp, index=index, group_name=grp_name)
    except TypeError:
        return fcurves.new(dp, index=index)


# ---- Action 构建 --------------------------------------------------------------

def build_action(rig, data, expr_frames):
    """按 FaceIt 加载器的语义重建 Action。

    返回 `(expected, channels)`：
    * `expected[(frame, dp, index)] = 该帧上应有的值`（含 zero frames 的默认值）
    * `channels[(dp, index)] = (bone_name, prop_name, custom_prop_name, default)`
      供残留自检逐通道读取。
    """
    zero_frames = set()
    for frame in expr_frames:
        zero_frames.update((frame + 1, frame - 9))
    zero_frames = sorted(zero_frames)

    fcurves = get_fcurves(rig)
    expected = {}
    channels = {}
    missing_dps = []
    converted = []

    for dp, per_index in data["action"].items():
        parsed = parse_pose_bone_data_path(dp)
        bone_name = parsed["bone_name"]
        prop_name = parsed["prop_name"]
        custom_prop_name = parsed["custom_prop_name"]
        if bone_name not in rig.pose.bones:
            missing_dps.append((dp, "骨不存在"))
            continue
        try:
            rig.path_resolve(dp)
        except ValueError:
            missing_dps.append((dp, "路径无法解析"))
            continue
        if not custom_prop_name and not prop_name:
            missing_dps.append((dp, "不是支持的属性"))
            continue

        pb = rig.pose.bones[bone_name]
        if prop_name:
            prop = pb.bl_rna.properties.get(prop_name)
            if prop is None:
                missing_dps.append((dp, "属性不存在"))
                continue
            if getattr(prop, "is_array", False):
                default = [p for p in prop.default_array]
            else:
                default = [prop.default]
        else:
            try:
                custom_default = pb.id_properties_ui(custom_prop_name).as_dict().get("default")
            except Exception:  # noqa: BLE001
                custom_default = None
            if custom_default is None:
                custom_default = 0.0
            if hasattr(custom_default, "__iter__"):
                default = list(custom_default)
            else:
                default = [custom_default]
        n_channels = len(default)

        data_per_index = {str(k): [list(kv) for kv in v] for k, v in per_index.items()}

        # 旋转模式转换（FaceIt: `if "rotation" in prop_name`）
        if prop_name and "rotation" in prop_name:
            rot_mode_to = get_rotation_mode(pb)
            dp_to = get_data_path_from_rotation_mode(rot_mode_to)
            rot_mode_from = get_rotation_mode_from_data_path_val(prop_name)
            if dp_to != prop_name:
                frames_dict = {}
                for i_str, kvs in data_per_index.items():
                    for frame, value in kvs:
                        frames_dict.setdefault(frame, {})[int(i_str)] = value
                new_data = {}
                for frame, value_dict in frames_dict.items():
                    rot_value = []
                    for i in range(n_channels):
                        val = value_dict.get(i)
                        # FaceIt 原样：falsy 值（含 0）用默认值补
                        rot_value.append(val if val else default[i])
                    rot = get_value_as_rotation(rot_mode_from, list(rot_value))
                    new_rot = convert_rotation_values(rot, rot_mode_from, rot_mode_to)
                    for i, value in enumerate(new_rot):
                        new_data.setdefault(str(i), []).append([frame, value])
                data_per_index = new_data
                converted.append(f"{bone_name}: {prop_name} → {dp_to}")
                dp = dp.replace(prop_name, dp_to)
                prop_name = dp_to
                prop = pb.bl_rna.properties.get(prop_name)
                default = [p for p in prop.default_array]
                n_channels = len(default)

        for i in range(n_channels):
            fc = fcurves.find(dp, index=i)
            if fc is None:
                fc = new_fcurve(fcurves, dp, i, grp_name=bone_name)
            # 先数据关键帧，再 zero frames（同帧后写覆盖先写，与 FaceIt 的
            # `np.vstack((data, kf_zero_data))` + overwrite_range 一致）
            for frame, value in data_per_index.get(str(i), []):
                fc.keyframe_points.insert(float(frame), float(value), options={'FAST'})
                expected[(float(frame), dp, i)] = float(value)
            for frame in zero_frames:
                fc.keyframe_points.insert(float(frame), float(default[i]), options={'FAST'})
                expected[(float(frame), dp, i)] = float(default[i])
            for kf in fc.keyframe_points:
                kf.interpolation = 'LINEAR'
            fc.update()
            channels[(dp, i)] = (bone_name, prop_name, custom_prop_name, float(default[i]))

    log(f"F-Curve 写入完成：通道 {len(channels)} 条，zero frames {len(zero_frames)} 个")
    if converted:
        log(f"旋转模式转换 {len(converted)} 处（示例：{converted[:3]}）")
    if missing_dps:
        log(f"!! 跳过 {len(missing_dps)} 条数据路径：{missing_dps[:5]}")
    return expected, channels, missing_dps


def check_no_residual(rig_eval, expected, channels, frame):
    """核对：当前帧上每条通道必须是「该帧关键值」或「默认值」。"""
    violations = []
    for (dp, i), (bone_name, prop_name, custom_prop_name, default) in channels.items():
        want = expected.get((float(frame), dp, i), default)
        pb = rig_eval.pose.bones.get(bone_name)
        if pb is None:
            continue
        if prop_name:
            actual = getattr(pb, prop_name)[i]
        else:
            actual = pb[custom_prop_name]
        if abs(float(actual) - float(want)) > RESIDUAL_TOLERANCE:
            violations.append({
                "dp": dp,
                "index": i,
                "expected": float(want),
                "actual": float(actual),
            })
    return violations


# ---- 程序化眨眼（照抄 FACEIT_OT_ProceduralEyeBlinks） --------------------------

def apply_procedural_eyeblink(rig, side, frame):
    """眨眼是几何算出来的：读上下眼睑骨间距，把上眼睑往下推合上眼睛。

    与 FaceIt 源码一致：offset_multiplier=0.9；推完 **keyframe_insert**，
    否则下一帧动画求值会把直接改矩阵的结果覆盖掉。
    """
    pb = rig.pose.bones
    bot_inner = pb.get(f"lid.B.{side}.001")
    bot_mid = pb.get(f"lid.B.{side}.002")
    bot_outer = pb.get(f"lid.B.{side}.003")
    top_outer = pb.get(f"lid.T.{side}.001")
    top_mid = pb.get(f"lid.T.{side}.002")
    top_inner = pb.get(f"lid.T.{side}.003")
    if not all([bot_inner, bot_mid, bot_outer, top_outer, top_mid, top_inner]):
        log(f"  !! 眨眼骨缺失 side={side}，跳过")
        return False

    def bone_delta(b1, b2):
        return b1.matrix.translation - b2.matrix.translation

    def copy_loc_influence(p):
        c = p.constraints.get("Copy Location")
        return c.influence if c else 0.0

    def push(p, vec):
        p.matrix.translation = p.matrix.translation - vec
        p.keyframe_insert(data_path='location', frame=frame)

    mid_delta = bone_delta(top_mid, bot_mid)
    outer_delta = bone_delta(top_outer, bot_outer)
    inner_delta = bone_delta(top_inner, bot_inner)
    outer_delta -= mid_delta * copy_loc_influence(top_outer)
    inner_delta -= mid_delta * copy_loc_influence(top_inner)

    OFFSET = 0.9
    mid_delta *= OFFSET
    outer_delta *= OFFSET
    inner_delta *= OFFSET
    push(top_mid, mid_delta)
    push(top_outer, outer_delta)
    push(top_inner, inner_delta)
    bpy.context.view_layer.update()
    return True


# ---- 主流程 -------------------------------------------------------------------

def main():
    reset_scene()
    with open(EXPR_FACE, "r", encoding="utf-8") as f:
        data = json.load(f)
    expr_names = list(data["expressions"].keys())
    frames = [(i + 1) * 10 for i in range(len(expr_names))]
    log(f"表达式 {len(expr_names)} 个，帧 {frames[0]}..{frames[-1]}")

    rig = append_rig()
    if rig is None:
        raise RuntimeError("未拿到 ARMATURE 对象")
    log("骨架:", rig.name, "骨数:", len(rig.data.bones))

    deform_bones = [b.name for b in rig.data.bones if b.use_deform]
    log("deform 骨数:", len(deform_bones))

    # 记录静止姿态：必须取【Action 之前】的骨架状态。
    scene = bpy.context.scene
    bpy.context.view_layer.update()
    dg0 = bpy.context.evaluated_depsgraph_get()
    dg0.update()
    rig0 = rig.evaluated_get(dg0)
    rest = {n: rig0.pose.bones[n].matrix.copy() for n in deform_bones}
    log("已记录静止姿态（Action 之前，骨架空间 matrix）")

    if rig.animation_data is None:
        rig.animation_data_create()
    act = bpy.data.actions.new(name="faceit_shape_action")
    rig.animation_data.action = act
    expected, channels, missing_dps = build_action(rig, data, frames)

    # 程序化眨眼名单（.face 里帧上只有静止值，眨眼靠几何现算）
    proc_blinks = []
    for i, name in enumerate(expr_names):
        if data["expressions"][name].get("procedural") == "EYEBLINKS":
            proc_blinks.append({
                "name": name,
                "frame": frames[i],
                "side": data["expressions"][name].get("side") or "N",
            })

    out = {
        "source_rig": "FaceitRig.blend",
        "source_expressions": "arkit_expressions.face",
        "blender_version": bpy.app.version_string,
        "deform_bone_count": len(deform_bones),
        "deform_bones": deform_bones,
        "expression_count": len(expr_names),
        "frame_rule": "frame = (i+1)*10, i = expressions 键顺序（0 基）",
        "zero_frames_rule": "每个表情帧 N 追加 N-9 / N+1 的默认值关键帧，全部 LINEAR（复刻 FaceIt 加载器）",
        "missing_data_paths": [{"dp": dp, "reason": why} for dp, why in missing_dps],
        "procedural_eyeblinks": proc_blinks,
        "note": (
            "delta = M_pose · M_rest⁻¹，M 取骨架空间 pose_bone.matrix（含约束求值）。"
            "不能用 matrix_basis —— 它不含约束结果，DEF 骨恒为单位阵。"
            "FaceIt DEF 骨靠 COPY_ROTATION / DAMPED_TRACK / STRETCH_TO 驱动，故 scale 必须保留。"
            "eyeBlinkLeft/Right 是 procedural=EYEBLINKS，.face 帧上只有静止值，"
            "眨眼位移由本脚本按 FaceIt operator 的几何逻辑现算（offset_multiplier=0.9，"
            "推完写 location 关键帧）。"
        ),
        "expressions": [],
    }

    residual_report = []
    for i, name in enumerate(expr_names):
        fr = frames[i]
        scene.frame_set(fr)
        dg = bpy.context.evaluated_depsgraph_get()
        dg.update()

        # 残留自检（必须在程序化眨眼之前做，眨眼会合法地改写眼睑通道）
        violations = check_no_residual(rig.evaluated_get(dg), expected, channels, fr)
        if violations:
            residual_report.append({"expression": name, "frame": fr, "violations": violations[:20]})
            log(f"  !! {name}@{fr} 通道残留 {len(violations)} 条，例：{violations[0]}")

        blink = next((b for b in proc_blinks if b["frame"] == fr), None)
        if blink:
            blink["applied"] = apply_procedural_eyeblink(rig, blink["side"], fr)
            # 眨眼写了关键帧，重新求值这一帧
            scene.frame_set(fr)
            dg = bpy.context.evaluated_depsgraph_get()
            dg.update()
            log(f"  程序化眨眼 {name}@{fr} side={blink['side']} ok={blink['applied']}")

        rig_eval = rig.evaluated_get(dg)

        bones_data = {}
        for n in deform_bones:
            pb = rig_eval.pose.bones[n]
            m = pb.matrix              # 骨架空间（含约束求值）
            m0 = rest[n]
            d = m @ m0.inverted()
            loc = [d[0][3], d[1][3], d[2][3]]
            rot = [[d[r][c] for c in range(3)] for r in range(3)]
            # 缩放取三轴长度（STRETCH_TO 会改缩放，必须带上）
            sx = (rot[0][0] ** 2 + rot[1][0] ** 2 + rot[2][0] ** 2) ** 0.5
            sy = (rot[0][1] ** 2 + rot[1][1] ** 2 + rot[2][1] ** 2) ** 0.5
            sz = (rot[0][2] ** 2 + rot[1][2] ** 2 + rot[2][2] ** 2) ** 0.5
            bones_data[n] = {"loc": loc, "rot3": rot, "scale": [sx, sy, sz]}

        moved = sum(1 for d in bones_data.values() if max(abs(v) for v in d["loc"]) > 1e-6)
        out["expressions"].append({
            "name": name,
            "frame": fr,
            "side": data["expressions"][name].get("side") or "N",
            "mirror": data["expressions"][name].get("mirror_name") or None,
            "procedural": data["expressions"][name].get("procedural") or "NONE",
            "moved_bones": moved,
            "bones": bones_data,
        })
        if (i + 1) % 10 == 0:
            log(f"  进度 {i + 1}/{len(expr_names)}  ({name}@{fr})  动骨 {moved}")

    out["residual_violations"] = residual_report
    log(f"残留自检：{len(residual_report)} / {len(expr_names)} 个表情存在通道残留")

    os.makedirs(os.path.dirname(OUT_JSON), exist_ok=True)
    with open(OUT_JSON, "w", encoding="utf-8") as f:
        json.dump(out, f, ensure_ascii=False, separators=(",", ":"))
    size = os.path.getsize(OUT_JSON)
    log(f"已写出 {OUT_JSON}  ({size / 1024:.0f} KB)")
    log(f"形数 {len(out['expressions'])} / deform 骨 {len(deform_bones)}")


if __name__ == "__main__":
    try:
        main()
    except Exception:
        traceback.print_exc()
        sys.exit(1)
