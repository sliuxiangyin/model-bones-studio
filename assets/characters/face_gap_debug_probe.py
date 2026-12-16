"""Debug the anchor-walk rule on single slices."""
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
margin = 0.03
cand = np.array([t for t in Fw if any(
    (LOW_MIN[0] - margin <= W[i, 0] <= LOW_MAX[0] + margin)
    and (WIN_Y[0] - margin <= W[i, 1] <= WIN_Y[1] + margin)
    and (WIN_Z[0] - margin <= W[i, 2] <= WIN_Z[1] + margin) for i in t)])


def slice_graph(x0):
    P = W[cand]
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


def in_window(p):
    return WIN_Y[0] < p[0] < WIN_Y[1] and WIN_Z[0] < p[1] < WIN_Z[1]


def build_chains(pts, nb):
    seen = set(); chains = []
    for i in range(len(pts)):
        if i in seen: continue
        comp = []; stack = [i]; seen.add(i)
        while stack:
            v = stack.pop(); comp.append(v)
            for n in nb[v]:
                if n not in seen:
                    seen.add(n); stack.append(n)
        cset = set(comp)
        ends = [v for v in comp if len([n for n in nb[v] if n in cset]) == 1]
        start = ends[0] if ends else comp[0]
        order = [start]; visited = {start}; cur = start
        while True:
            nxts = [n for n in nb[cur] if n not in visited and n in cset]
            if not nxts: break
            cur = nxts[0]; order.append(cur); visited.add(cur)
        chains.append(order)
    return chains


for x0 in (0.021, 0.017, 0.0):
    pts, nb = slice_graph(x0 + 1.3e-6)
    chains = build_chains(pts, nb)
    print("=== x=%.3f chains=%d" % (x0, len(chains)))
    for ci, order in enumerate(chains):
        win = [k for k, idx in enumerate(order) if in_window(pts[idx])]
        if not win:
            print("  chain %d: no points in window" % ci); continue
        anchor = min(win, key=lambda k: pts[order[k]][0])
        print("  chain %d: n=%d in_window=%d anchor idx=%d (y=%+.4f z=%.4f)" % (ci, len(order), len(win), anchor, pts[order[anchor]][0], pts[order[anchor]][1]))
        lo = max(0, anchor - 8); hi = min(len(order), anchor + 9)
        for k in range(lo, hi):
            p = pts[order[k]]
            print("     %s%2d y=%+.4f z=%.4f %s" % ("->" if k == anchor else "  ", k, p[0], p[1], "in" if in_window(p) else "out"))
