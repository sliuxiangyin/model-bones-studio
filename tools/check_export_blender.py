"""Blender background regression: pass original and exported baseline GLBs after --."""
import json
import struct
import sys

import bpy
import numpy as np
from mathutils import Matrix
from mathutils.kdtree import KDTree


def load(path):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=path)
    return list(bpy.context.scene.objects)


def coordinates(obj):
    positions = np.empty(len(obj.data.vertices) * 3, dtype=np.float32)
    obj.data.vertices.foreach_get('co', positions)
    return positions.reshape(-1, 3)


def world_points(objects):
    graph = bpy.context.evaluated_depsgraph_get()
    return [obj.matrix_world @ v.co for mesh in objects for obj in [mesh.evaluated_get(graph)] for v in obj.data.vertices]


def distance(source, target):
    tree = KDTree(len(source))
    for index, point in enumerate(source):
        tree.insert(point, index)
    tree.balance()
    return max(tree.find(point)[2] for point in target)


src, dst = sys.argv[sys.argv.index('--') + 1:]
original = world_points([o for o in load(src) if o.type == 'MESH'])
objects = load(dst)
arm, = [o for o in objects if o.type == 'ARMATURE']
# Blender can add a custom bone-display mesh to the scene on import.
meshes = [o for o in objects if o.type == 'MESH' and o.find_armature() == arm]
rest = world_points(meshes)
error = max(distance(original, rest), distance(rest, original))
assert error < 1e-4, error
with open(dst, 'rb') as stream:
    stream.seek(12)
    length, tag = struct.unpack('<II', stream.read(8))
    document = json.loads(stream.read(length))
nodes = document['nodes']
joints = document['skins'][0]['joints']
assert len(joints) == len(arm.data.bones) == 60
for index in joints:
    for child in nodes[index].get('children', []):
        assert arm.data.bones[nodes[child]['name']].parent.name == nodes[index]['name']
print('rest world vertex error', error)


def snapshot():
    bpy.context.view_layer.update()
    graph = bpy.context.evaluated_depsgraph_get()
    return [coordinates(o.evaluated_get(graph)) for o in meshes]


def movement():
    return max(float(np.linalg.norm(a-b, axis=1).max()) for a, b in zip(neutral, snapshot()))


neutral = snapshot()
for name in ['forearm_l', 'index_01_l']:
    bone = arm.pose.bones[name]
    bone.rotation_mode = 'XYZ'
    bone.rotation_euler.x = 0.4
    moved = movement()
    print(name, moved)
    assert moved > 1e-4
    bone.matrix_basis = Matrix.Identity(4)
head, = [o for o in meshes if o.data.shape_keys]
keys = head.data.shape_keys.key_blocks
assert len(keys) == 53
for name in ['eyeBlinkLeft', 'eyeBlinkRight', 'jawOpen', 'tongueOut']:
    keys[name].value = 1
    moved = movement()
    print(name, moved)
    assert (moved > 1e-4) == (name != 'tongueOut')
    keys[name].value = 0
print('verified bones, skinned primitives, morph targets:', len(joints), len(meshes), len(keys)-1)
