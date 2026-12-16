"""Replicate the shipped jaw rule and look for stretched triangles in the mouth."""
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
LOW, _ = get("\u4e0b\u7259\u9f7f", 0)
LOW_MIN, LOW_MAX = LOW.min(axis=0), LOW.max(axis=0)
WIN_Y = (LOW_MIN[1] - 0.068, LOW_MIN[1] + 0.045)
WIN_Z = (LOW_MAX[2] - 0.041, LOW_MAX[2] + 0.004)
FRONT_LIMIT = LOW_MIN[1] + (LOW_MAX[1] - LOW_MIN[1]) * 1.2
FRONT_FADE = 0.06
CORNER_BLEND, CORNER_HALF = 0.05, 0.03
SEAM_EPSILON = 0.002
CORNER_X, CORNER_RAMP = 0.05, 0.012


def smooth(e0, e1, v):
    t = np.clip((v - e0) / (e1 - e0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def slice_graph(x0, tris):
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
    k2 = {}; kid = np.empty(len(pts), dtype=np.int64)
    for i in range(len(pts)):
        k2[(round(pts[i,0]*1e6), round(pts[i,1]*1e6))] = k2.get((round(pts[i,0]*1e6), round(pts[i,1]*1e6)), len(k2))
        kid[i] = k2[(round(pts[i,0]*1e6), round(pts[i,1]*1e6))]
    uniq = np.zeros((len(k2), 2))
    for i in range(len(pts)): uniq[kid[i]] = pts[i]
    nb = defaultdict(set)
    for t in np.unique(tri_of):
        ids = kid[tri_of == t]
        for a in ids:
            for b in ids:
                if a != b: nb[int(a)].add(int(b))
    return uniq, nb


margin = 0.03
cand = np.array([t for t in Fw if any(
    (LOW_MIN[0] - margin <= W[i,0] <= LOW_MAX[0] + margin)
    and (WIN_Y[0] - margin <= W[i,1] <= WIN_Y[1] + margin)
    and (WIN_Z[0] - margin <= W[i,2] <= WIN_Z[1] + margin) for i in t)])
print(f"candidate triangles: {len(cand)}")

xs, upper, lower = [], [], []
plane = LOW_MIN[0]
while plane <= LOW_MAX[0]:
    pts, nb = slice_graph(plane + 1.3e-6, cand)
    um = lm = None
    for i in range(len(pts)):
        y, z = pts[i]
        if not (WIN_Y[0] < y < WIN_Y[1] and WIN_Z[0] < z < WIN_Z[1]): continue
        links = list(nb.get(i, ()))
        if len(links) < 2: continue
        zs = [pts[n][1] for n in links]
        if z <= min(zs) and z < max(zs) and (um is None or y < um[0]): um = (y, z)
        if z >= max(zs) and z > min(zs) and (lm is None or y < lm[0]): lm = (y, z)
    if um and lm:
        xs.append(plane); upper.append(um); lower.append(lm)
    plane += 0.004
xs = np.array(xs); upper = np.array(upper); lower = np.array(lower)
print(f"fold samples: {len(xs)} over x[{xs.min():+.3f},{xs.max():+.3f}]")


def signed_of(p):
    x_lo, x_hi = xs[0], xs[-1]
    xc = min(max(p[0], x_lo), x_hi)
    yu = np.interp(xc, xs, upper[:,0]); zu = np.interp(xc, xs, upper[:,1])
    yl = np.interp(xc, xs, lower[:,0]); zl = np.interp(xc, xs, lower[:,1])
    dy, dz = yl - yu, zl - zu
    return (dy * (p[2] - zu) - dz * (p[1] - yu)) / max(np.hypot(dy, dz), 1e-6)


def jaw_fraction(p):
    x_lo, x_hi = xs[0], xs[-1]
    xc = min(max(p[0], x_lo), x_hi)
    yu = np.interp(xc, xs, upper[:,0]); zu = np.interp(xc, xs, upper[:,1])
    yl = np.interp(xc, xs, lower[:,0]); zl = np.interp(xc, xs, lower[:,1])
    dy, dz = yl - yu, zl - zu
    length = max(np.hypot(dy, dz), 1e-6)
    signed = (dy * (p[2] - zu) - dz * (p[1] - yu)) / length
    if abs(signed) < SEAM_EPSILON:
        du = np.hypot(p[1] - yu, p[2] - zu)
        dl = np.hypot(p[1] - yl, p[2] - zl)
        hard = 1.0 if dl < du else 0.0
    else:
        hard = 1.0 if signed < 0 else 0.0
    blend = float(smooth(CORNER_X - CORNER_RAMP, CORNER_X + CORNER_RAMP, abs(p[0])))
    if blend <= 0.0:
        return hard
    soft = 1.0 - float(smooth(-CORNER_HALF, CORNER_HALF, signed))
    return hard * (1.0 - blend) + soft * blend


jaw = np.zeros(len(W))
for i in range(len(W)):
    p = W[i]
    if p[1] >= FRONT_LIMIT: continue
    fade = float(smooth(FRONT_LIMIT - FRONT_FADE, FRONT_LIMIT, p[1]))
    jaw[i] = jaw_fraction(p) * (1.0 - fade)

# 多数表决修正：缝线两侧的几何判据在唇缘附近会错判孤立顶点，
# 而两片唇在嘴角以内是互不相连的曲面，所以可以用网格邻接把孤立错判拉回来。
nbrs = [set() for _ in range(len(W))]
for a, b, c in Fw:
    nbrs[a].update((b, c)); nbrs[b].update((a, c)); nbrs[c].update((a, b))
label = np.where(jaw > 0.5, 1, 0)
HARD_LIMIT = CORNER_X - CORNER_RAMP
for _ in range(4):
    changed = 0
    for i in range(len(W)):
        if abs(W[i, 0]) >= HARD_LIMIT or W[i, 1] >= FRONT_LIMIT:
            continue
        if not nbrs[i]:
            continue
        votes = sum(int(label[n]) for n in nbrs[i])
        if votes * 2 > len(nbrs[i]) and label[i] == 0:
            label[i] = 1; changed += 1
        elif votes * 2 < len(nbrs[i]) and label[i] == 1:
            label[i] = 0; changed += 1
    print(f"   smoothing pass: {changed} flips")
    if changed == 0:
        break
for i in range(len(W)):
    if W[i, 1] >= FRONT_LIMIT:
        continue
    blend = float(smooth(CORNER_X - CORNER_RAMP, CORNER_X + CORNER_RAMP, abs(W[i, 0])))
    soft = 1.0 - float(smooth(-CORNER_HALF, CORNER_HALF, signed_of(W[i])))
    fade = float(smooth(FRONT_LIMIT - FRONT_FADE, FRONT_LIMIT, W[i, 1]))
    jaw[i] = (float(label[i]) * (1.0 - blend) + soft * blend) * (1.0 - fade)
print(f"jaw=1: {int((jaw>=0.999).sum())}  blended: {int(((jaw>0)&(jaw<0.999)).sum())}")

# which triangles straddle the two sheets (one vertex jaw, another head) inside the lip band?
band = (np.abs(W[:,0]) < 0.075) & (W[:,1] < -0.30) & (W[:,1] > -0.42) & (W[:,2] > 5.63) & (W[:,2] < 5.72)
Tv = jaw[Fw]
straddle = (Tv.max(axis=1) > 0.5) & (Tv.min(axis=1) < 0.5)
T0 = W[Fw]
inband = band[Fw].any(axis=1)
print(f"triangles straddling the seam inside the lip band: {int((straddle & inband).sum())}")

pivot = np.array([0.0, 0.0143, 5.910])
ang = np.radians(20.0)
R = np.array([[1,0,0],[0,np.cos(ang),-np.sin(ang)],[0,np.sin(ang),np.cos(ang)]])
moved = (W - pivot) @ R.T + pivot
Wb = W + (moved - W) * jaw[:, None]
T1 = Wb[Fw]
l0 = np.linalg.norm(T0[:, [0,1,2]] - T0[:, [1,2,0]], axis=2)
l1 = np.linalg.norm(T1[:, [0,1,2]] - T1[:, [1,2,0]], axis=2)
ratio = l1 / np.maximum(l0, 1e-9)
mouth = (np.abs(T0[:,:,0].mean(axis=1)) < 0.12) & (T0[:,:,1].mean(axis=1) < -0.25) & (T0[:,:,2].mean(axis=1) > 5.55) & (T0[:,:,2].mean(axis=1) < 5.75)
idx = np.nonzero(mouth)[0]
order = idx[np.argsort(-ratio[idx].max(axis=1))]
print(f"\nmouth triangles {len(idx)}; stretch max {ratio[idx].max():.2f}, 99pct {np.percentile(ratio[idx],99):.2f}, median {np.median(ratio[idx]):.2f}")
print("worst triangles:")
for t in order[:12]:
    c = T0[t].mean(axis=0)
    print(f"   stretch {float(ratio[t].max()):6.2f}  at ({c[0]:+.3f},{c[1]:+.3f},{c[2]:.4f})  jaw weights {[round(float(v),2) for v in Tv[t]]}  rest lengths {[round(float(v),4) for v in l0[t]]}")

def crossings(T, x, z):
    a, b, c = T[:, 0], T[:, 1], T[:, 2]
    v0 = b[:, [0, 2]] - a[:, [0, 2]]; v1 = c[:, [0, 2]] - a[:, [0, 2]]; v2 = np.array([x, z]) - a[:, [0, 2]]
    den = v0[:, 0] * v1[:, 1] - v1[:, 0] * v0[:, 1]
    ok = np.abs(den) > 1e-14; den = np.where(ok, den, 1.0)
    u = (v2[:, 0] * v1[:, 1] - v1[:, 0] * v2[:, 1]) / den
    w = (v0[:, 0] * v2[:, 1] - v2[:, 0] * v0[:, 1]) / den
    hit = ok & (u >= -1e-12) & (w >= -1e-12) & (u + w <= 1 + 1e-12)
    if not hit.any(): return np.array([])
    y = a[hit, 1] + u[hit] * (b[hit, 1] - a[hit, 1]) + w[hit] * (c[hit, 1] - a[hit, 1])
    return np.sort(y)

print("\nopen test (20 deg):")
Tb = Wb[Fw]
for x in (-0.05, -0.03, 0.0, 0.03, 0.05):
    zs = np.arange(5.50, 5.7201, 0.005)
    fy = np.array([crossings(Tb, x, z)[0] if len(crossings(Tb, x, z)) else 9.0 for z in zs])
    deep = zs[fy > -0.20]
    if len(deep):
        print(f"   x={x:+.2f}: OPEN z {deep.min():.3f}..{deep.max():.3f} height {deep.max()-deep.min():.3f}")
    else:
        print(f"   x={x:+.2f}: closed")


print("\nbridging triangles (one vertex clearly upper sheet, another clearly lower sheet):")
conf = np.full(len(W), -1)
for i in range(len(W)):
    p = W[i]
    if not (abs(p[0]) < 0.20 and -0.45 < p[1] < -0.25 and 5.55 < p[2] < 5.80):
        continue
    x_lo, x_hi = xs[0], xs[-1]
    xc = min(max(p[0], x_lo), x_hi)
    yu = np.interp(xc, xs, upper[:,0]); zu = np.interp(xc, xs, upper[:,1])
    yl = np.interp(xc, xs, lower[:,0]); zl = np.interp(xc, xs, lower[:,1])
    dy, dz = yl - yu, zl - zu
    signed = (dy * (p[2] - zu) - dz * (p[1] - yu)) / max(np.hypot(dy, dz), 1e-6)
    if signed > SEAM_EPSILON: conf[i] = 0
    elif signed < -SEAM_EPSILON: conf[i] = 1
Tc = conf[Fw]
bridge = (Tc == 0).any(axis=1) & (Tc == 1).any(axis=1)
Tx = W[Fw][:, :, 0].mean(axis=1)
bins = np.arange(-0.20, 0.2001, 0.02)
for b0, b1 in zip(bins[:-1], bins[1:]):
    sel = bridge & (Tx >= b0) & (Tx < b1)
    print(f"   x[{b0:+.2f},{b1:+.2f}): {int(sel.sum())} bridging triangles")
print(f"   total bridging: {int(bridge.sum())}")


print("\ntriangles with mixed hard labels, by x (stable under smoothing => the sheets are stitched there):")
Tl = label[Fw]
mixed = (Tl.min(axis=1) != Tl.max(axis=1))
Tx = W[Fw][:, :, 0].mean(axis=1)
Ty = W[Fw][:, :, 1].mean(axis=1)
Tz = W[Fw][:, :, 2].mean(axis=1)
inband = (Ty < -0.25) & (Tz > 5.60) & (Tz < 5.75) & (np.abs(Tx) < 0.12)
for b0, b1 in zip(np.arange(-0.12, 0.1201, 0.01)[:-1], np.arange(-0.12, 0.1201, 0.01)[1:]):
    sel = mixed & inband & (Tx >= b0) & (Tx < b1)
    if sel.sum():
        print(f"   x[{b0:+.2f},{b1:+.2f}): {int(sel.sum())} mixed triangles")
print(f"   total mixed in band: {int((mixed & inband).sum())}")

