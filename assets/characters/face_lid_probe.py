"""Eyelid weight band validation: rotate the upper lid about the eyeball axis."""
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
    nc = {"SCALAR":1,"VEC2":2,"VEC3":3,"VEC4":4}[a["type"]]
    dt = {5126:"<f4",5125:"<u4",5123:"<u2",5121:"<u1"}[a["componentType"]]
    return np.frombuffer(BIN, dtype=dt, count=a["count"]*nc, offset=off).astype(np.float64).reshape(a["count"], nc)


def ri(a):
    bv = DOC["bufferViews"][a["bufferView"]]
    off = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
    dt = {5125:"<u4",5123:"<u2",5121:"<u1"}[a["componentType"]]
    return np.frombuffer(BIN, dtype=dt, count=a["count"], offset=off).astype(np.int64)


def mat(n):
    if "matrix" in n: return np.array(n["matrix"], dtype=np.float64).reshape(4,4).T
    t = n.get("translation",[0,0,0]); r = n.get("rotation",[0,0,0,1]); s = n.get("scale",[1,1,1])
    x,y,z,w = r
    R = np.array([
        [1-2*(y*y+z*z), 2*(x*y-z*w),   2*(x*z+y*w)],
        [2*(x*y+z*w),   1-2*(x*x+z*z), 2*(y*z-x*w)],
        [2*(x*z-y*w),   2*(y*z+x*w),   1-2*(x*x+y*y)]])
    M = np.eye(4); M[:3,:3] = R*np.array(s); M[:3,3] = t
    return M


PARTS = {}
def walk(i, parent):
    n = NODE[i]; W = parent @ mat(n)
    if "mesh" in n: PARTS.setdefault(n.get("name","?"), []).append((n["mesh"], W))
    for c in n.get("children", []): walk(c, W)
for r0 in DOC["scenes"][DOC.get("scene",0)]["nodes"]: walk(r0, np.eye(4))


def get(name, pi=0):
    mi, W = PARTS[name][0]
    pr = MESH[mi]["primitives"][pi]
    P = rf(ACC[pr["attributes"]["POSITION"]])
    Pw = (W[:3,:3] @ P.T).T + W[:3,3]
    V = np.stack([Pw[:,0], -Pw[:,2], Pw[:,1]], axis=1)
    F = ri(ACC[pr["indices"]]).reshape(-1,3) if "indices" in pr else None
    return V, F


def weld(V, F, tol=1e-5):
    key = {}; remap = np.empty(len(V), dtype=np.int64)
    for i in range(len(V)):
        k = (round(V[i,0]/tol), round(V[i,1]/tol), round(V[i,2]/tol))
        remap[i] = key.setdefault(k, len(key))
    W = np.zeros((len(key), 3))
    for i in range(len(V)): W[remap[i]] = V[i]
    Fw = remap[F]
    Fw = Fw[(Fw[:,0]!=Fw[:,1])&(Fw[:,1]!=Fw[:,2])&(Fw[:,0]!=Fw[:,2])]
    return W, Fw


V, F = get(BODY, 0)
W, Fw = weld(V, F)

# boundary loops
edge = defaultdict(int)
for a, b, c in Fw:
    for u, v in ((a, b), (b, c), (c, a)):
        edge[(int(min(u, v)), int(max(u, v)))] += 1
adj = defaultdict(list)
for (u, v), n in edge.items():
    if n == 1:
        adj[u].append(v); adj[v].append(u)
seen = set(); loops = []
for s in sorted(adj):
    if s in seen: continue
    ring = [s]; seen.add(s); prev = s; cur = s
    while True:
        nxt = [q for q in adj[cur] if q != prev and q not in seen]
        if not nxt: break
        prev, cur = cur, nxt[0]; ring.append(cur); seen.add(cur)
    if len(ring) >= 6: loops.append(ring)
print(f"boundary loops >= 6 verts: {len(loops)}; sizes {sorted((len(l) for l in loops), reverse=True)[:8]}")

EYES = {}
for name in PARTS:
    if "\u773c" in name and "\u775b" not in name:
        Pv, _ = get(name, 0)
        EYES[name] = (Pv.min(axis=0), Pv.max(axis=0))
print("eyeballs:", {k: (np.round(v[0], 4).tolist(), np.round(v[1], 4).tolist()) for k, v in EYES.items()})


def smooth(e0, e1, v):
    t = np.clip((v - e0) / (e1 - e0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def seg_dist(p, a, b):
    ab = b - a
    t = np.clip(np.dot(p - a, ab) / max(np.dot(ab, ab), 1e-18), 0.0, 1.0)
    return float(np.linalg.norm(p - (a + t * ab)))


for name, (lo, hi) in EYES.items():
    center = 0.5 * (lo + hi)
    radius = 0.5 * float(np.linalg.norm(hi - lo))
    best = None
    for ring in loops:
        P = W[ring]
        if P[:,0].min() > hi[0] or P[:,0].max() < lo[0]: continue
        c = P.mean(axis=0)
        d = float(np.linalg.norm(c - center))
        if best is None or d < best[0]: best = (d, ring)
    if best is None:
        print(f"\n{name}: no ring"); continue
    ring = best[1]
    P = W[ring]
    zmed = float(np.median(P[:, 2]))
    upper = [i for i in ring if W[i, 2] >= zmed]
    inner = min(upper, key=lambda i: abs(W[i, 0]))
    outer = max(upper, key=lambda i: abs(W[i, 0]))
    print(f"\n{name}: ring {len(ring)} verts, z[{P[:,2].min():.4f},{P[:,2].max():.4f}] median {zmed:.4f}")
    print(f"   eye center ({center[0]:+.4f},{center[1]:+.4f},{center[2]:.4f}) r={radius:.4f}")
    print(f"   upper arc {len(upper)} verts; inner canthus ({W[inner,0]:+.4f},{W[inner,1]:+.4f},{W[inner,2]:.4f}) outer ({W[outer,0]:+.4f},{W[outer,1]:+.4f},{W[outer,2]:.4f})")
    hole = P[:,2].max() - P[:,2].min()
    print(f"   hole height {hole:.4f}")

    arc = np.array([W[i] for i in upper])
    canthi = np.array([W[inner], W[outer]])
    # weight band
    w = np.zeros(len(W))
    R_FALL = 0.07
    CANTHUS_R = 0.035
    for i in range(len(W)):
        p = W[i]
        if abs(p[0] - center[0]) > 0.16 or abs(p[1] - center[1]) > 0.16: continue
        if p[2] < min(W[inner,2], W[outer,2]) - 1e-4: continue
        d = min(seg_dist(p, arc[k], arc[k+1]) for k in range(len(arc)-1))
        dc = float(np.linalg.norm(p - canthi, axis=1).min())
        w[i] = (1.0 - smooth(0.0, R_FALL, d)) * smooth(0.0, CANTHUS_R, dc)
    print(f"   lid weight: full {int((w>=0.999).sum())}, partial {int(((w>0)&(w<0.999)).sum())}")
    print(f"   upper arc weights: min {min(w[i] for i in upper):.3f} max {max(w[i] for i in upper):.3f}")

    for deg in (32.0, 45.0, 52.0, 56.0):
        ang = np.radians(deg)
        # rotation about the X axis through the eye centre, closing downward
        R = np.array([[1,0,0],[0,np.cos(ang),-np.sin(ang)],[0,np.sin(ang),np.cos(ang)]])
        moved = (W - center) @ R.T + center
        Wb = W + (moved - W) * w[:, None]
        ring_b = Wb[ring]
        up_b = Wb[upper]
        low = [i for i in ring if W[i,2] < zmed]
        low_b = Wb[low]
        # opening height: vertical gap between the deformed upper arc and the lower arc,
        # measured as the smallest vertical distance over the shared x range
        iu = int(np.argmin(np.abs(up_b[:,0] - center[0])))
        il = int(np.argmin(np.abs(low_b[:,0] - center[0])))
        gap = up_b[iu,2] - low_b[il,2]
        print(f"   {deg:4.0f} deg: at eye-centre x the opening is {gap:+.4f} (was {hole:.4f}); upper arc z[{up_b[:,2].min():.4f},{up_b[:,2].max():.4f}] y[{up_b[:,1].min():+.4f},{up_b[:,1].max():+.4f}]")
        # edge stretch near the eye
        T = Wb[Fw]
        T0 = W[Fw]
        l0 = np.linalg.norm(T0[:, [0,1,2]] - T0[:, [1,2,0]], axis=2)
        l1 = np.linalg.norm(T[:, [0,1,2]] - T[:, [1,2,0]], axis=2)
        ratio = l1 / np.maximum(l0, 1e-9)
        near = (np.abs(T0[:, :, 0].mean(axis=1) - center[0]) < 0.16) & (np.abs(T0[:, :, 2].mean(axis=1) - center[2]) < 0.16)
        print(f"          edge stretch near eye: max {ratio[near].max():.2f}, 99pct {np.percentile(ratio[near], 99):.2f}, min {ratio[near].min():.2f}")
