"""Lip seal probe: are the lip edges open boundaries, and is there a separate inner mouth island?"""
import json, struct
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
    if "matrix" in n:
        return np.array(n["matrix"], dtype=np.float64).reshape(4, 4).T
    t = n.get("translation", [0, 0, 0]); r = n.get("rotation", [0, 0, 0, 1]); s = n.get("scale", [1, 1, 1])
    x, y, z, w = r
    R = np.array([
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]])
    M = np.eye(4); M[:3, :3] = R * np.array(s); M[:3, 3] = t
    return M


PARTS = {}


def walk(i, parent):
    n = NODE[i]; Wd = parent @ mat(n)
    if "mesh" in n:
        PARTS.setdefault(n.get("name", "?"), []).append((n["mesh"], Wd))
    for c in n.get("children", []):
        walk(c, Wd)


for r0 in DOC["scenes"][DOC.get("scene", 0)]["nodes"]:
    walk(r0, np.eye(4))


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
    for i in range(len(Vv)):
        Ww[remap[i]] = Vv[i]
    Fw = remap[Ff]
    Fw = Fw[(Fw[:, 0] != Fw[:, 1]) & (Fw[:, 1] != Fw[:, 2]) & (Fw[:, 0] != Fw[:, 2])]
    return Ww, Fw


V, F = get(BODY, 0)
W, Fw = weld(V, F)
LOW, _ = get("下牙齿", 0)
LOW_MIN, LOW_MAX = LOW.min(axis=0), LOW.max(axis=0)
WIN_Y = (LOW_MIN[1] - 0.068, LOW_MIN[1] + 0.045)
WIN_Z = (LOW_MAX[2] - 0.041, LOW_MAX[2] + 0.004)
print("welded verts", len(W), "tris", len(Fw))
print("lip window y[%.4f,%.4f] z[%.4f,%.4f] teeth x[%.4f,%.4f]" % (WIN_Y[0], WIN_Y[1], WIN_Z[0], WIN_Z[1], LOW_MIN[0], LOW_MAX[0]))

# connected components
parent = list(range(len(W)))


def find(a):
    while parent[a] != a:
        parent[a] = parent[parent[a]]
        a = parent[a]
    return a


for a, b, c in Fw:
    ra, rb, rc = find(a), find(b), find(c)
    parent[rb] = ra; parent[rc] = ra
comp = defaultdict(list)
for i in range(len(W)):
    comp[find(i)].append(i)
print("components:", len(comp))
inwin_mask = (W[:, 1] > WIN_Y[0]) & (W[:, 1] < WIN_Y[1]) & (W[:, 2] > WIN_Z[0]) & (W[:, 2] < WIN_Z[1])
for k, idx in sorted(comp.items(), key=lambda kv: -len(kv[1])):
    P = W[idx]
    inwin = int(inwin_mask[idx].sum())
    print("  comp verts=%d x[%.4f,%.4f] y[%.4f,%.4f] z[%.4f,%.4f] in_lip_window=%d"
          % (len(idx), P[:, 0].min(), P[:, 0].max(), P[:, 1].min(), P[:, 1].max(), P[:, 2].min(), P[:, 2].max(), inwin))

# boundary edges / loops
ec = defaultdict(int)
for a, b, c in Fw:
    for u, v in ((a, b), (b, c), (c, a)):
        ec[(min(u, v), max(u, v))] += 1
adj = defaultdict(list)
for (a, b), n in ec.items():
    if n == 1:
        adj[a].append(b); adj[b].append(a)
print("boundary edges:", sum(1 for n in ec.values() if n == 1))
visited = set(); loops = []
for start in sorted(adj):
    if start in visited:
        continue
    ring = []; prev = start; cur = start
    while True:
        ring.append(cur); visited.add(cur)
        nxt = next((c for c in adj[cur] if c != prev and c not in visited), None)
        if nxt is None:
            break
        prev, cur = cur, nxt
    closed = start in adj[cur]
    loops.append((ring, closed))
print("boundary loops:", len(loops))
for ring, closed in sorted(loops, key=lambda rc: -len(rc[0])):
    P = W[ring]
    inwin = int(inwin_mask[ring].sum())
    print("  loop n=%d closed=%s x[%.4f,%.4f] y[%.4f,%.4f] z[%.4f,%.4f] in_lip_window=%d"
          % (len(ring), closed, P[:, 0].min(), P[:, 0].max(), P[:, 1].min(), P[:, 1].max(), P[:, 2].min(), P[:, 2].max(), inwin))

# mouth loop vs other components: how far is the nearest non-skin geometry?
mouth = [ring for ring, closed in loops if inwin_mask[ring].sum() > 0]
print("loops touching the lip window:", len(mouth))
if mouth:
    mpts = W[mouth[0]]
    main_root = max(comp.items(), key=lambda kv: len(kv[1]))[0]
    other = np.array([i for k, idx in comp.items() if k != main_root for i in idx])
    if len(other):
        d = np.sqrt(((mpts[:, None, :] - W[other][None, :, :]) ** 2).sum(axis=2))
        print("nearest non-skin vertex to the mouth loop: min %.4f median %.4f max %.4f"
              % (d.min(axis=1).min(), np.median(d.min(axis=1)), d.min(axis=1).max()))
