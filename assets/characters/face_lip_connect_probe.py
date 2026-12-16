"""Where do the upper and lower lip sheets actually connect? BFS over the welded surface."""
import json, struct
from collections import defaultdict, deque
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

adj = defaultdict(set)
for a, b, c in Fw:
    adj[a].update([b, c]); adj[b].update([a, c]); adj[c].update([a, b])


def nearest(pt):
    return int(((W - np.array(pt)) ** 2).sum(axis=1).argmin())


upper_seed = nearest([0.0, -0.3822, 5.6766])
lower_seed = nearest([0.0, -0.3720, 5.6782])
print("upper seed", W[upper_seed], "lower seed", W[lower_seed])


def bfs(x0, y_back, z_hi=WIN_Z[1]):
    seen = {upper_seed}; q = deque([upper_seed]); parent = {upper_seed: None}
    while q:
        v = q.popleft()
        for n in adj[v]:
            if n in seen: continue
            p = W[n]
            if abs(p[0]) > x0: continue
            if not (WIN_Y[0] <= p[1] <= y_back): continue
            if not (WIN_Z[0] <= p[2] <= z_hi): continue
            seen.add(n); parent[n] = v; q.append(n)
    return lower_seed in seen, len(seen), parent


for y_back, label in ((WIN_Y[1], "lip window"), (-0.25, "y<=-0.25"), (-0.15, "y<=-0.15"), (0.5, "no depth limit")):
    print("=== depth limit %s (y_back=%.4f)" % (label, y_back))
    for x0 in (0.02, 0.04, 0.05, 0.06, 0.07, 0.08, 0.09, 0.10, 0.12):
        hit, n, parent = bfs(x0, y_back)
        extra = ""
        if hit:
            path = []; v = lower_seed
            while v is not None:
                path.append(v); v = parent[v]
            P = W[path]
            extra = " path n=%d  x[%.4f,%.4f] y[%.4f,%.4f] z[%.4f,%.4f]" % (
                len(path), P[:, 0].min(), P[:, 0].max(), P[:, 1].min(), P[:, 1].max(), P[:, 2].min(), P[:, 2].max())
        print("  |x|<=%.2f reachable=%s visited=%d%s" % (x0, hit, n, extra))
