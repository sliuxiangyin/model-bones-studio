"""Slice the welded head shell at x=0 and x=0.03: is the lip gap an open slit or a closed fold?"""
import json, struct
from collections import defaultdict
from pathlib import Path
import numpy as np

GLB = Path(r"D:\code\model-bones-studio\assets\characters\nren-12_preview.glb")
BODY = "3d人物头部模型"


def read_glb(path):
    with open(path, "rb") as fh:
        fh.read(12); doc = bin_data = None
        while True:
            head = fh.read(8)
            if len(head) < 8: break
            clen, ctype = struct.unpack("<II", head)
            data = fh.read(clen)
            if ctype == 0x4E4F534A: doc = json.loads(data.decode("utf-8"))
            elif ctype == 0x004E4942: bin_data = data
    return doc, bin_data


DOC, BIN = read_glb(GLB)
ACC, MESH, NODE = DOC["accessors"], DOC["meshes"], DOC["nodes"]


def rf(a):
    bv = DOC["bufferViews"][a["bufferView"]]
    off = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
    nc = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}[a["type"]]
    dt = {5126: "<f4", 5125: "<u4", 5123: "<u2", 5121: "<u1"}[a["componentType"]]
    return np.frombuffer(BIN, dtype=dt, count=a["count"] * nc, offset=off).astype(np.float64).reshape(a["count"], nc)


def ri(a):
    bv = DOC["bufferViews"][a["bufferView"]]
    off = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
    dt = {5125: "<u4", 5123: "<u2", 5121: "<u1"}[a["componentType"]]
    return np.frombuffer(BIN, dtype=dt, count=a["count"], offset=off).astype(np.int64)


def mat(n):
    if "matrix" in n: return np.array(n["matrix"], dtype=np.float64).reshape(4, 4).T
    t = n.get("translation", [0, 0, 0]); r = n.get("rotation", [0, 0, 0, 1]); s = n.get("scale", [1, 1, 1])
    x, y, z, w = r
    R = np.array([[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
                  [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
                  [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]])
    M = np.eye(4); M[:3, :3] = R * np.array(s); M[:3, 3] = t
    return M


PARTS = {}
def walk(i, parent):
    n = NODE[i]; Wd = parent @ mat(n)
    if "mesh" in n: PARTS.setdefault(n.get("name", "?"), []).append((n["mesh"], Wd))
    for c in n.get("children", []): walk(c, Wd)
for r0 in DOC["scenes"][DOC.get("scene", 0)]["nodes"]: walk(r0, np.eye(4))


def get(name, pi=0):
    mi, Wd = PARTS[name][0]
    pr = MESH[mi]["primitives"][pi]
    P = rf(ACC[pr["attributes"]["POSITION"]])
    Pw = (Wd[:3, :3] @ P.T).T + Wd[:3, 3]
    Vv = np.stack([Pw[:, 0], -Pw[:, 2], Pw[:, 1]], axis=1)
    Ff = ri(ACC[pr["indices"]]).reshape(-1, 3) if "indices" in pr else None
    return Vv, Ff


def weld(Vv, Ff, tol=1e-5):
    key = {}; remap = np.empty(len(Vv), dtype=np.int64)
    for i in range(len(Vv)):
        k = (round(Vv[i, 0] / tol), round(Vv[i, 1] / tol), round(Vv[i, 2] / tol))
        remap[i] = key.setdefault(k, len(key))
    Ww = np.zeros((len(key), 3))
    for i in range(len(Vv)): Ww[remap[i]] = Vv[i]
    Fw = remap[Ff]
    Fw = Fw[(Fw[:, 0] != Fw[:, 1]) & (Fw[:, 1] != Fw[:, 2]) & (Fw[:, 0] != Fw[:, 2])]
    return Ww, Fw


V, F = get(BODY, 0)
W, Fw = weld(V, F)
LOW, _ = get("下牙齿", 0)
LOW_MIN, LOW_MAX = LOW.min(axis=0), LOW.max(axis=0)
WIN_Y = (LOW_MIN[1] - 0.068, LOW_MIN[1] + 0.045)
WIN_Z = (LOW_MAX[2] - 0.041, LOW_MAX[2] + 0.004)

# boundary edges
ec = defaultdict(int)
for a, b, c in Fw:
    for u, v in ((a, b), (b, c), (c, a)):
        ec[(min(u, v), max(u, v))] += 1
bedges = [e for e, n in ec.items() if n == 1]
bverts = set()
for a, b in bedges:
    bverts.add(a); bverts.add(b)
print("boundary edges:", len(bedges), "boundary verts:", len(bverts))


def slice_chains(x0, tris):
    P = W[tris]
    d = P[:, :, 0] - x0
    pts = []; tri_of = []
    for i in range(3):
        j = (i + 1) % 3
        cross = (d[:, i] < 0) != (d[:, j] < 0)
        t = np.where(cross, d[:, i] / np.where(cross, d[:, i] - d[:, j], 1.0), 0.0)
        q = P[:, i, :] + t[:, None] * (P[:, j, :] - P[:, i, :])
        idx = np.nonzero(cross)[0]
        pts.append(np.stack([q[idx, 1], q[idx, 2]], axis=1)); tri_of.append(idx)
    pts = np.concatenate(pts, axis=0); tri_of = np.concatenate(tri_of, axis=0)
    key = {}; kid = np.empty(len(pts), dtype=np.int64)
    for i in range(len(pts)):
        k = (round(pts[i, 0] * 1e6), round(pts[i, 1] * 1e6))
        kid[i] = key.setdefault(k, len(key))
    uniq = np.zeros((len(key), 2))
    for i in range(len(pts)): uniq[kid[i]] = pts[i]
    nb = defaultdict(set)
    for t in np.unique(tri_of):
        ids = kid[tri_of == t]
        for a in ids:
            for b in ids:
                if a != b: nb[int(a)].add(int(b))
    return uniq, nb


for x0 in (0.0, 0.03, -0.03):
    pts, nb = slice_chains(x0 + 1.3e-6, Fw)
    inwin = [(y > WIN_Y[0] and y < WIN_Y[1] and z > WIN_Z[0] and z < WIN_Z[1]) for y, z in pts]
    sel = [i for i in range(len(pts)) if inwin[i]]
    print("=== x=%.3f  slice points=%d  in lip window=%d" % (x0, len(pts), len(sel)))
    # walk chains restricted to window points
    seen = set()
    for start in sorted(sel):
        if start in seen: continue
        chain = []; prev = None; cur = start
        while cur is not None and cur not in seen:
            seen.add(cur); chain.append(cur)
            nxt = None
            for c in sorted(nb[cur]):
                if c != prev and c not in seen and inwin[c]:
                    nxt = c; break
            prev, cur = cur, nxt
        print("  chain n=%d" % len(chain))
        for i in chain:
            y, z = pts[i]
            print("    y=%+.4f z=%.4f  deg=%d" % (y, z, len(nb[i])))
    # boundary edges crossing this plane inside the window
    cross = 0
    for a, b in bedges:
        pa, pb = W[a], W[b]
        if (pa[0] - x0) * (pb[0] - x0) < 0:
            y = pa[1] + (pb[1] - pa[1]) * (x0 - pa[0]) / (pb[0] - pa[0])
            z = pa[2] + (pb[2] - pa[2]) * (x0 - pa[0]) / (pb[0] - pa[0])
            if WIN_Y[0] < y < WIN_Y[1] and WIN_Z[0] < z < WIN_Z[1]:
                cross += 1
                print("    boundary edge crossing at y=%+.4f z=%.4f" % (y, z))
    print("  boundary edges crossing the plane in the window:", cross)
