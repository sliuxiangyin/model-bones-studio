# -*- coding: utf-8 -*-
"""Export a Blender character for the Model Bones Studio viewport.

Run headless, so the .blend on disk stays the source of truth and the artist's
own session is never touched:

    blender --background <file.blend> --python tools/export_viewport_glb.py -- \
        --out D:/path/to/model.glb [--bake 2048] [--normal]

What it does, and why:

* Only meshes that actually have faces are exported. A HumGen scene also
  holds a hundred empty "WGT-RIG-*" helper meshes; exporting those gives a
  file with nodes but no geometry, which is what a 44 KB "GLB" usually is.
* The geometry is the *evaluated* (posed, modifiers applied) mesh, so the eyes,
  the teeth and the body stay where they are in the viewport.
* Materials whose base colour is a procedural mix (HumGen node groups) cannot
  be expressed in glTF, so the base colour is baked to a texture first. A mesh
  can carry several materials, and each one is baked on its own.
* Transparent shells (a cornea, a refraction layer) are dropped: the viewport
  cannot show glass, and left in place they would cover the eye with a flat
  white ball.
* No skeleton, no animation, no morph targets: the studio rebuilds the rig
  from the geometry itself.

Arguments after "--":
    --out <path>      where to write the .glb (required)
    --bake <res>      base colour bake resolution, default 2048
    --normal          also bake a tangent space normal map (off by default;
                      the studio viewport only samples the base colour)
    --bake-dir <dir>  where the baked textures are written for inspection
"""

import bmesh
import json
import os
import struct
import sys
import time

import bpy


# --- arguments -------------------------------------------------------------
def script_args():
    argv = sys.argv
    argv = argv[argv.index("--") + 1:] if "--" in argv else []
    out = None
    bake_res = 2048
    want_normal = False
    bake_dir = None
    i = 0
    while i < len(argv):
        key = argv[i]
        if key == "--out" and i + 1 < len(argv):
            out = argv[i + 1]
            i += 1
        elif key == "--bake" and i + 1 < len(argv):
            bake_res = int(argv[i + 1])
            i += 1
        elif key == "--normal":
            want_normal = True
        elif key == "--bake-dir" and i + 1 < len(argv):
            bake_dir = argv[i + 1]
            i += 1
        i += 1
    if not out:
        raise SystemExit("usage: --out <path.glb> [--bake <res>] [--normal]")
    if bake_dir is None:
        bake_dir = os.path.join(os.path.dirname(os.path.abspath(out)), "_bake")
    return out, bake_res, want_normal, bake_dir


# --- material helpers ------------------------------------------------------
def principled(mat):
    for node in mat.node_tree.nodes:
        if node.type == "BSDF_PRINCIPLED":
            return node
    return None


def simple_base_color(mat):
    """True when the base colour is a plain image on the default UV."""
    bsdf = principled(mat)
    if bsdf is None or not mat.use_nodes:
        return True
    socket = bsdf.inputs["Base Color"]
    if not socket.is_linked:
        return True
    return socket.links[0].from_node.type == "TEX_IMAGE"


def transparent_shell(mat):
    """True for a cornea or a refraction layer: glass the viewport cannot show."""
    if not mat.use_nodes:
        return False
    if principled(mat) is not None:
        return False
    for node in mat.node_tree.nodes:
        if node.type in ("BSDF_GLASS", "BSDF_TRANSPARENT"):
            return True
    return False


def clean_material(name, base_image, normal_image=None):
    """A plain Principled material: one base colour image, nothing else."""
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    tree = mat.node_tree
    for node in list(tree.nodes):
        tree.nodes.remove(node)
    output = tree.nodes.new("ShaderNodeOutputMaterial")
    output.location = (400, 0)
    bsdf = tree.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.location = (100, 0)
    tex = tree.nodes.new("ShaderNodeTexImage")
    tex.image = base_image
    tex.location = (-400, 200)
    tex.extension = "EXTEND"
    tree.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    if normal_image is not None:
        ntex = tree.nodes.new("ShaderNodeTexImage")
        ntex.image = normal_image
        ntex.location = (-400, -250)
        ntex.extension = "EXTEND"
        nmap = tree.nodes.new("ShaderNodeNormalMap")
        nmap.location = (-150, -250)
        tree.links.new(ntex.outputs["Color"], nmap.inputs["Color"])
        tree.links.new(nmap.outputs["Normal"], bsdf.inputs["Normal"])
    tree.links.new(bsdf.outputs["BSDF"], output.inputs["Surface"])
    return mat


def set_single_material(obj, material):
    """Put one material on the whole object, so a bake cannot mix shaders."""
    for slot in obj.material_slots:
        slot.link = "DATA"
    obj.data.materials.clear()
    obj.data.materials.append(material)
    obj.active_material_index = 0


def restore_materials(obj, materials, face_indices):
    """Undo set_single_material, including the per face material indices."""
    for slot in obj.material_slots:
        slot.link = "DATA"
    obj.data.materials.clear()
    for material in materials:
        obj.data.materials.append(material)
    for poly, index in zip(obj.data.polygons, face_indices):
        poly.material_index = index


# --- baking ----------------------------------------------------------------
def hide_others(scene, keep):
    """Hide every mesh but one from camera rays."""
    hidden = []
    for other in scene.objects:
        if other is keep or other.type != "MESH":
            continue
        if hasattr(other, "visible_camera"):
            other.visible_camera = False
            hidden.append(other)
    return hidden


def bake_to_image(scene, obj, material, resolution, kind, image_name):
    """Bake the material of one object into a fresh image.

    The object keeps its own modifiers, so the bake happens on the posed
    surface and the UV layout stays untouched.

    Everything else is hidden from camera rays while the bake runs: the eyes
    live inside the head, and a bake that the body blocks stays black.
    """
    hidden = hide_others(scene, obj)
    image = bpy.data.images.new(image_name, width=resolution, height=resolution,
                                alpha=False, float_buffer=True)
    if kind == "NORMAL":
        image.colorspace_settings.name = "Non-Color"
    tree = material.node_tree
    target = tree.nodes.new("ShaderNodeTexImage")
    target.image = image
    target.location = (-800, -500)
    for node in tree.nodes:
        node.select = False
    target.select = True
    tree.nodes.active = target
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    started = time.time()
    bpy.ops.object.bake(type=kind, margin=8, use_clear=True)
    print("  bake %s %s %dx%d in %.1fs" % (obj.name, kind, resolution, resolution,
                                           time.time() - started))
    bpy.ops.object.select_all(action="DESELECT")
    for other in hidden:
        other.visible_camera = True
    return image


def isolated_bake(scene, source, slot_index, material, resolution, kind, image_name):
    """Bake one material slot of a mesh that carries several materials.

    The eyes have a cornea right in front of the eyeball, and a bake of the
    whole object only ever sees the cornea. The slot is therefore baked on a
    copy that holds nothing but that slot's faces.
    """
    working = material.copy()
    working.name = "%s_slot%d_bake_src" % (source.name, slot_index)
    temp = source.copy()
    temp.data = source.data.copy()
    scene.collection.objects.link(temp)
    mesh = temp.data
    bm = bmesh.new()
    bm.from_mesh(mesh)
    doomed = [f for f in bm.faces if f.material_index != slot_index]
    if doomed:
        bmesh.ops.delete(bm, geom=doomed, context="FACES")
    bm.to_mesh(mesh)
    bm.free()
    hidden = hide_others(scene, temp)
    try:
        set_single_material(temp, working)
        image = bake_to_image(scene, temp, working, resolution, kind, image_name)
    finally:
        for other in hidden:
            other.visible_camera = True
        bpy.data.objects.remove(temp, do_unlink=True)
        bpy.data.meshes.remove(mesh)
    return image


def save_image(image, path):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    image.filepath_raw = path
    image.file_format = "PNG"
    image.save()
    print("  baked texture -> %s" % path)


# --- geometry --------------------------------------------------------------
def posed_mesh(source):
    """The evaluated mesh: modifiers applied, so eyes and teeth stay aligned."""
    depsgraph = bpy.context.evaluated_depsgraph_get()
    evaluated = source.evaluated_get(depsgraph)
    mesh = bpy.data.meshes.new_from_object(evaluated,
                                           preserve_all_data_layers=True,
                                           depsgraph=depsgraph)
    if len(mesh.uv_layers) == 0 and len(source.data.uv_layers) > 0:
        # A modifier dropped the UVs: copy them back loop by loop.
        target = mesh.uv_layers.new(name=source.data.uv_layers[0].name)
        source_uv = source.data.uv_layers[0].data
        for index, loop in enumerate(mesh.loops):
            if index < len(source_uv):
                target.data[index].uv = source_uv[index].uv
    mesh.name = source.name
    return mesh


def drop_faces(mesh, doomed_slots):
    """Remove the faces of the given material slots and their loose vertices."""
    bm = bmesh.new()
    bm.from_mesh(mesh)
    faces = [f for f in bm.faces if f.material_index in doomed_slots]
    if faces:
        bmesh.ops.delete(bm, geom=faces, context="FACES")
        loose = [v for v in bm.verts if not v.link_faces]
        if loose:
            bmesh.ops.delete(bm, geom=loose, context="VERTS")
    bm.to_mesh(mesh)
    bm.free()


def export_glb(out_path, objects):
    bpy.ops.object.select_all(action="DESELECT")
    for obj in objects:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = objects[0]
    kwargs = dict(
        filepath=out_path,
        check_existing=False,
        export_format="GLB",
        use_selection=True,
        use_visible=False,
        export_apply=False,
        export_skins=False,
        export_animations=False,
        export_morph=False,
        export_morph_normal=False,
        export_morph_tangent=False,
        export_morph_animation=False,
        export_cameras=False,
        export_lights=False,
        export_yup=True,
        export_texcoords=True,
        export_normals=True,
        export_materials="EXPORT",
        export_extras=False,
    )
    try:
        bpy.ops.export_scene.gltf(**kwargs)
    except TypeError as error:
        print("  export with the full option set failed (%s), retrying lean" % error)
        bpy.ops.export_scene.gltf(
            filepath=out_path,
            check_existing=False,
            export_format="GLB",
            use_selection=True,
            export_apply=False,
            export_skins=False,
            export_animations=False,
            export_morph=False,
            export_yup=True,
            export_texcoords=True,
            export_normals=True,
            export_materials="EXPORT",
        )


def report(out_path):
    with open(out_path, "rb") as handle:
        data = handle.read()
    offset = 12
    document = None
    while offset + 8 <= len(data):
        length, kind = struct.unpack_from("<I4s", data, offset)
        if kind == b"JSON":
            document = json.loads(data[offset + 8:offset + 8 + length].decode("utf-8"))
        offset += 8 + length
    for key in ("nodes", "meshes", "skins", "accessors", "materials", "images", "textures"):
        print("  %-10s %d" % (key, len(document.get(key, []))))
    for mesh in document.get("meshes", []):
        for primitive in mesh.get("primitives", []):
            attributes = primitive.get("attributes", {})
            position = attributes.get("POSITION")
            accessor = document["accessors"][position] if position is not None else None
            material = document.get("materials", [])[primitive["material"]] \
                if "material" in primitive else None
            base = None
            if material and "pbrMetallicRoughness" in material:
                base = material["pbrMetallicRoughness"].get("baseColorTexture")
            bounds = ""
            if accessor and accessor.get("min") and accessor.get("max"):
                low = accessor["min"]
                high = accessor["max"]
                bounds = "bbox x[%.3f %.3f] y[%.3f %.3f] z[%.3f %.3f]" % (
                    low[0], high[0], low[1], high[1], low[2], high[2])
            print("  mesh %-16s verts=%-7s uv=%-5s baseColorTexture=%s %s" % (
                mesh.get("name"),
                accessor.get("count") if accessor else None,
                "TEXCOORD_0" in attributes,
                base.get("index") if base else None,
                bounds))


# --- main ------------------------------------------------------------------
def main():
    out_path, bake_res, want_normal, bake_dir = script_args()
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.samples = 16
    scene.cycles.use_denoising = False
    scene.cycles.max_bounces = 1
    scene.render.bake.use_pass_direct = True
    scene.render.bake.use_pass_indirect = False

    meshes = [obj for obj in bpy.data.objects
              if obj.type == "MESH" and len(obj.data.polygons) > 0]
    print("scene file: %s" % bpy.data.filepath)
    print("meshes with geometry: %s" % [obj.name for obj in meshes])
    print("empty helper meshes skipped: %d" % len(
        [obj for obj in bpy.data.objects
         if obj.type == "MESH" and len(obj.data.polygons) == 0]))

    export_objects = []
    for source in meshes:
        slots = list(source.data.materials)
        if not slots:
            print("skip %s: no material" % source.name)
            continue
        original_slots = list(slots)
        face_indices = [poly.material_index for poly in source.data.polygons]
        used_slots = sorted(set(face_indices))
        baked = {}
        dropped = set()
        for index in used_slots:
            material = slots[index]
            if transparent_shell(material):
                print("%s[%d] %s: transparent shell, dropped from the export"
                      % (source.name, index, material.name))
                dropped.add(index)
                continue
            if simple_base_color(material):
                print("%s[%d] %s: plain base colour, kept as is"
                      % (source.name, index, material.name))
                baked[index] = material
                continue
            print("%s[%d] %s: baking the procedural base colour"
                  % (source.name, index, material.name))
            if len(used_slots) > 1:
                base = isolated_bake(scene, source, index, material, bake_res, "DIFFUSE",
                                     "%s_slot%d_baked_base" % (source.name, index))
            else:
                working = material.copy()
                working.name = "%s_slot%d_bake_src" % (source.name, index)
                set_single_material(source, working)
                base = bake_to_image(scene, source, working, bake_res, "DIFFUSE",
                                     "%s_slot%d_baked_base" % (source.name, index))
                restore_materials(source, original_slots, face_indices)
            save_image(base, os.path.join(
                bake_dir, "%s_slot%d_baked_base.png" % (source.name, index)))
            normal = None
            if want_normal:
                normal = isolated_bake(scene, source, index, material, bake_res, "NORMAL",
                                       "%s_slot%d_baked_normal" % (source.name, index))
                save_image(normal, os.path.join(
                    bake_dir, "%s_slot%d_baked_normal.png" % (source.name, index)))
            baked[index] = clean_material("%s_baked" % material.name.lstrip("."), base, normal)

        keep_slots = [index for index in used_slots if index not in dropped]
        if not keep_slots:
            print("skip %s: every material is a transparent shell" % source.name)
            continue

        mesh = posed_mesh(source)
        mesh_indices = [poly.material_index for poly in mesh.polygons]
        if dropped:
            drop_faces(mesh, dropped)
        slot_map = {old: new for new, old in enumerate(keep_slots)}
        mesh.materials.clear()
        for index in keep_slots:
            mesh.materials.append(baked[index])
        # Clearing the slots resets the faces to slot 0, so put them back.
        for poly, index in zip(mesh.polygons, mesh_indices):
            poly.material_index = slot_map.get(index, 0)
        obj = bpy.data.objects.new(source.name, mesh)
        obj.matrix_world = source.matrix_world.copy()
        scene.collection.objects.link(obj)
        export_objects.append(obj)

    export_glb(out_path, export_objects)
    print("EXPORT OK -> %s (%d bytes)" % (out_path, os.path.getsize(out_path)))
    report(out_path)


main()
sys.stdout.flush()
sys.stderr.flush()
# Blender 5.2 crashes while the HumGen addon tears itself down at exit. The
# file is already written and verified, so leave before that happens.
os._exit(0)
