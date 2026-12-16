"""Run SHA Skeleton 1.0 semantic action probes in Blender.

Requires the SHA Skeleton 1.0 armature and body mesh to be active in the scene.
The script restores the incoming pose and does not save the Blender file.
"""

import json
import math
import statistics

import bpy
from mathutils import Quaternion, Vector


rig = bpy.data.objects["SHA_Rig_v1"]
body = bpy.data.objects["3d人物头部模型"]


def reset_pose():
    for pose_bone in rig.pose.bones:
        pose_bone.rotation_mode = "QUATERNION"
        pose_bone.rotation_quaternion = Quaternion()
        pose_bone.location = (0.0, 0.0, 0.0)
        pose_bone.scale = (1.0, 1.0, 1.0)
    bpy.context.view_layer.update()


def rotate_local(bone_name, axis, degrees):
    pose_bone = rig.pose.bones[bone_name]
    pose_bone.rotation_mode = "QUATERNION"
    pose_bone.rotation_quaternion = Quaternion(
        Vector(axis), math.radians(degrees)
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
    rotate_local(bone_name, axis, degrees)
    posed = evaluate_vertices()
    indices = [i for i, point in enumerate(rest) if region(point)]
    deltas = [posed[i] - rest[i] for i in indices]
    distances = [delta.length for delta in deltas]
    return {
        "action": name,
        "bone": bone_name,
        "local_axis": axis,
        "degrees": degrees,
        "vertices": len(indices),
        "mean_displacement": round(statistics.mean(distances), 4),
        "max_displacement": round(max(distances), 4),
        "mean_delta_xyz": [
            round(statistics.mean(delta[axis_index] for delta in deltas), 4)
            for axis_index in range(3)
        ],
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
            "left_arm_raise", "upper_arm_l", (0, 0, 1), 25,
            lambda p: p.x > 1.25 and 4.85 < p.z < 5.35,
        ),
        measure_action(
            "right_arm_raise", "upper_arm_r", (0, 0, 1), -25,
            lambda p: p.x < -1.25 and 4.85 < p.z < 5.35,
        ),
        measure_action(
            "left_elbow_flex_forward", "forearm_l", (1, 0, 0), 35,
            lambda p: p.x > 1.25 and 4.85 < p.z < 5.35,
        ),
        measure_action(
            "right_elbow_flex_forward", "forearm_r", (1, 0, 0), 35,
            lambda p: p.x < -1.25 and 4.85 < p.z < 5.35,
        ),
        measure_action(
            "left_knee_flex_forward", "shin_l", (1, 0, 0), 28,
            lambda p: 0.12 < p.x < 0.7 and 0.4 < p.z < 2.3,
        ),
        measure_action(
            "right_knee_flex_forward", "shin_r", (1, 0, 0), 28,
            lambda p: -0.7 < p.x < -0.12 and 0.4 < p.z < 2.3,
        ),
        measure_action(
            "neck_turn", "neck", (0, 1, 0), 15,
            lambda p: 4.9 < p.z < 6.2,
        ),
        measure_action(
            "head_turn", "head", (0, 1, 0), 15,
            lambda p: p.z > 5.75,
        ),
        measure_action(
            "torso_twist", "chest", (0, 1, 0), 15,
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
