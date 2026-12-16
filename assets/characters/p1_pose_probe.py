"""Run repeatable, non-destructive SHA_Rig_v0 deformation probes in Blender."""

import json
import math
import statistics

import bpy
from mathutils import Quaternion, Vector


rig = bpy.data.objects["SHA_Rig_v0"]
body = bpy.data.objects["3d人物头部模型"]


def reset_pose():
    for pose_bone in rig.pose.bones:
        pose_bone.rotation_mode = "QUATERNION"
        pose_bone.rotation_quaternion = Quaternion()
        pose_bone.location = (0.0, 0.0, 0.0)
        pose_bone.scale = (1.0, 1.0, 1.0)
    bpy.context.view_layer.update()


def rotate_around_world_axis(bone_name, axis, degrees):
    pose_bone = rig.pose.bones[bone_name]
    pose_bone.rotation_mode = "QUATERNION"
    local_axis = pose_bone.bone.matrix_local.to_3x3().inverted() @ Vector(axis)
    pose_bone.rotation_quaternion = Quaternion(
        local_axis.normalized(), math.radians(degrees)
    )


def evaluate_vertices():
    depsgraph = bpy.context.evaluated_depsgraph_get()
    evaluated_body = body.evaluated_get(depsgraph)
    evaluated_mesh = evaluated_body.to_mesh()
    points = [evaluated_body.matrix_world @ vertex.co for vertex in evaluated_mesh.vertices]
    evaluated_body.to_mesh_clear()
    return points


def measure_action(name, bone_name, axis, degrees, region):
    reset_pose()
    rotate_around_world_axis(bone_name, axis, degrees)
    posed = evaluate_vertices()
    indices = [i for i, point in enumerate(rest) if region(point)]
    displacements = [(posed[i] - rest[i]).length for i in indices]
    return {
        "action": name,
        "bone": bone_name,
        "degrees": degrees,
        "vertices": len(indices),
        "mean_displacement": round(statistics.mean(displacements), 4),
        "max_displacement": round(max(displacements), 4),
    }


saved_pose = {
    bone.name: {
        "rotation_mode": bone.rotation_mode,
        "rotation_quaternion": tuple(bone.rotation_quaternion),
        "rotation_euler": tuple(bone.rotation_euler),
        "location": tuple(bone.location),
        "scale": tuple(bone.scale),
    }
    for bone in rig.pose.bones
}
rest = [body.matrix_world @ vertex.co for vertex in body.data.vertices]

try:
    results = [
        measure_action(
            "left_arm_raise", "upper_arm_l", (0, 1, 0), -25,
            lambda p: p.x > 1.25 and 4.85 < p.z < 5.35,
        ),
        measure_action(
            "left_elbow_bend", "forearm_l", (0, 1, 0), 35,
            lambda p: p.x > 1.25 and 4.85 < p.z < 5.35,
        ),
        measure_action(
            "right_arm_raise", "upper_arm_r", (0, 1, 0), 25,
            lambda p: p.x < -1.25 and 4.85 < p.z < 5.35,
        ),
        measure_action(
            "right_elbow_bend", "forearm_r", (0, 1, 0), -35,
            lambda p: p.x < -1.25 and 4.85 < p.z < 5.35,
        ),
        measure_action(
            "left_knee_flex", "shin_l", (1, 0, 0), -28,
            lambda p: 0.12 < p.x < 0.7 and 0.4 < p.z < 2.3,
        ),
        measure_action(
            "right_knee_flex", "shin_r", (1, 0, 0), 28,
            lambda p: -0.7 < p.x < -0.12 and 0.4 < p.z < 2.3,
        ),
        measure_action(
            "neck_turn", "neck", (0, 0, 1), 15,
            lambda p: 4.9 < p.z < 6.2,
        ),
        measure_action(
            "head_turn", "head", (0, 0, 1), 15,
            lambda p: p.z > 5.75,
        ),
        measure_action(
            "torso_twist", "chest", (0, 0, 1), 15,
            lambda p: -0.5 < p.z < 5.2,
        ),
    ]
    print(json.dumps(results, ensure_ascii=False, indent=2))
finally:
    for name, state in saved_pose.items():
        pose_bone = rig.pose.bones[name]
        pose_bone.rotation_mode = state["rotation_mode"]
        if state["rotation_mode"] == "QUATERNION":
            pose_bone.rotation_quaternion = state["rotation_quaternion"]
        else:
            pose_bone.rotation_euler = state["rotation_euler"]
        pose_bone.location = state["location"]
        pose_bone.scale = state["scale"]
    bpy.context.view_layer.update()
