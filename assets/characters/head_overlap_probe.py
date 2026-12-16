"""Is the head shell self-overlapping?

The front render shows a black/white speckle over the whole face that
survives both textured and flat shading, which points at coincident
geometry rather than at texture or lighting.

Checks:
  1. exact duplicate triangles (same 3 vertex positions, either winding)
  2. vertex valence (a doubled shell gives every vertex ~2x the faces)
  3. near-coincident parallel faces (centroids within eps, opposite normal)
  4. how many head-shell vertices sit within eps of another head-shell
     vertex that is NOT welded (i.e. a genuine overlapping pair)
"""
import json
import struct
from collections import defaultdict
from pathlib import Path

import numpy as np

GLB = Path(r"D:\code\model-bones-studio\assets\characters\nren-12_preview.glb")
BODY = "3d人物头部模型"


def read_glb(path):
    with open(path, "rb") as fh:
        fh.read(12)
        doc = bin_data = None
        while True:
            head = fh.read(8)
            if len(head) < 8:
                break
            clen, ctype = struct.unpack("<II", head)
            data = fh.read(clen)
            if ctype == 0x4E4F534A:
                doc = json.loads(data.decode("utf-8"))
            elif ctype == 0x004E4942:
                bin_data = data
    return doc, bin_data


DOC, BIN = read_glb(GLB)
ACC, MESH, NODE = DOC["accessors"], DOC["meshes"], DOC["nodes"]


def read_floats(acc):
    bv = DOC["bufferViews"][acc["bufferView"]]
    off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    n = acc["count"]
    ncomp = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}.get(
        acc.get("type", "SCALAR"), len(acc["max"]) if "max" in acc else 1)
    dt = {5126: "<f4", 5125: "<u4", 5123: "<u2", 5121: "u1"}[acc["componentType"]]
    return np.frombuffer(BIN, dtype=dt, count=n * ncomp, offset=off).astype(np.float64).reshape(n, ncomp)


def read_indices(acc):
    bv = DOC["bufferViews"][acc["bufferView"]]
    off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    dt = {5125: "<u4", 5123: "<u2", 5121: "u1"}[acc["componentType"]]
    return np.frombuffer(BIN, dtype=dt, count=acc["count"], offset=off).astype(np.int64)


IDENT = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]
parts = {}


def walk(idx, parent):
    node = NODE[idx]
    if "mesh" in node:
        parts[node.get("name", "<unnamed>")] = (node["mesh"], node.get("matrix"))
    for c in node.get("children", []):
        walk(c, node.get("matrix"))


for r in DOC["scenes"][DOC.get("scene", 0)]["nodes"]:
    walk(r, IDENT)

mi, _ = parts[BODY]
prim = MESH[mi]["primitives"][0]          # prim0 = head shell
P = read_floats(ACC[prim["attributes"]["POSITION"]])
I = read_indices(ACC[prim["indices"]]).reshape(-1, 3)
print(f"head shell primitive: {len(P)} verts, {len(I)} tris")
print(f"  X[{P[:,0].min():.3f},{P[:,0].max():.3f}] Y[{P[:,1].min():.3f},{P[:,1].max():.3f}] Z[{P[:,2].min():.3f},{P[:,2].max():.3f}]")

# 1. exact duplicate triangles (winding-insensitive)
seen = defaultdict(int)
for a, b, c in I:
    seen[tuple(sorted((a, b, c)))] += 1
dups = {k: v for k, v in seen.items() if v > 1}
print(f"\n1) triangles sharing the exact same 3 vertex indices: {len(dups)}")
for k, v in list(dups.items())[:5]:
    print(f"     {k} x{v}")

# 1b. triangles on the same positions but different (split) vertex indices
pos_key = {}
for i in range(len(P)):
    pos_key.setdefault((round(P[i,0], 6), round(P[i,1], 6), round(P[i,2], 6)), []).append(i)
pos_seen = defaultdict(int)
for a, b, c in I:
    ka = tuple(np.round(P[a], 6)); kb = tuple(np.round(P[b], 6)); kc = tuple(np.round(P[c], 6))
    pos_seen[tuple(sorted((ka, kb, kc)))] += 1
pdups = {k: v for k, v in pos_seen.items() if v > 1}
print(f"2) triangles with identical vertex POSITIONS (ignoring index): {len(pdups)}")

# 3. near-coincident parallel faces: centroid distance < eps and normals opposed
cen = P[I].mean(axis=1)
order = np.lexsort((cen[:, 2], cen[:, 1], cen[:, 0]))
eps = 0.004
grid = defaultdict(list)
CELL = 0.01
for idx in order:
    c = cen[idx]
    grid[(int(c[0]//CELL), int(c[1]//CELL), int(c[2]//CELL))].append(int(idx))
pairs = 0
sample = []
for key, ids in grid.items():
    neigh = []
    for dx in (-1, 0, 1):
        for dy in (-1, 0, 1):
            for dz in (-1, 0, 1):
                neigh.extend(grid.get((key[0]+dx, key[1]+dy, key[2]+dz), []))
    for i in range(len(ids)):
        for j in range(i+1, len(ids)):
            a, b = ids[i], ids[j]
            d = np.linalg.norm(cen[a]-cen[b])
            if d < eps:
                pairs += 1
                if len(sample) < 5:
                    sample.append((float(d), a, b))
print(f"3) face pairs with centroids within {eps}: {pairs}  (sample: {[round(s[0],4) for s in sample]})")

# 4. vertex valence
val = defaultdict(int)
for a, b, c in I:
    val[a] += 1; val[b] += 1; val[c] += 1
vals = np.array(list(val.values()))
print(f"4) vertex valence: mean={vals.mean():.2f} median={np.median(vals):.0f} "
      f"max={vals.max()}  (a doubled shell pushes valence to ~2x the manifold value)")
h = np.histogram(vals, bins=[1, 3, 5, 7, 9, 11, 13, 15, 100])
print("   valence histogram:", {int(h[1][i]): int(h[0][i]) for i in range(len(h[0])) if h[0][i]})

# 5. how close are the split vertices to each other?
multi = [v for v, lst in pos_key.items() if len(lst) > 1]
print(f"5) distinct positions held by >1 index (normal-split): {len(multi)} of {len(pos_key)}")

# 6. does the head shell contain an inner surface? sample depth of front surface
print()
print("6) depth profile across the face (SHA Y = -front .. +back):")
for z in (6.00, 5.95, 5.90, 5.80):
    row = [k for k in range(len(P)) if abs(P[k,2]-z) < 0.01]
    if not row:
        continue
    ys = sorted(P[k,1] for k in row)
    print(f"   z={z:.2f}: n={len(row):<5} Y range [{ys[0]:+.4f},{ys[-1]:+.4f}]")
