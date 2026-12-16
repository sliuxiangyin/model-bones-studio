"""Consolidated face-asset probe for the facial rig plan (read-only).

Every number quoted in P2-面部骨骼绑定方案.md comes from this script.

  uv run --no-project python assets/characters/face_asset_probe.py

Sections:
  1. Asset inventory (nodes, morph targets, skins)
  2. Body mesh topology after welding coincident GLB split-verts
  3. Eye aperture topology (is there eyelid skin?)
  4. Face-region vertex budget
  5. Rigid-part geometry + pivot candidates
  6. Draft jaw pivot vs anatomical TMJ
"""
import json
import math
import struct
from collections import defaultdict
from pathlib import Path

GLB = Path(__file__).resolve().parent / "nren-12_preview.glb"
BODY = "3d人物头部模型"
EYE_L, EYE_R = (0.160, -0.269, 5.960), (-0.157, -0.270, 5.960)


def load_glb(path):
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


DOC, BIN = load_glb(GLB)
ACC, MESH, NODE = DOC["accessors"], DOC["meshes"], DOC["nodes"]


def read_vec3(acc):
    bv = DOC["bufferViews"][acc["bufferView"]]
    off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    n = acc["count"] * 3
    vals = struct.unpack_from("<" + "f" * n, BIN, off)
    return [tuple(vals[i * 3:i * 3 + 3]) for i in range(acc["count"])]


def read_idx(acc):
    bv = DOC["bufferViews"][acc["bufferView"]]
    off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    fmt = {5121: "B", 5123: "H", 5125: "I"}[acc["componentType"]]
    return list(struct.unpack_from("<" + fmt * acc["count"], BIN, off))


def mul(a, b):
    o = [0.0] * 16
    for i in range(4):
        for j in range(4):
            o[i * 4 + j] = sum(a[i * 4 + k] * b[k * 4 + j] for k in range(4))
    return o


def node_matrix(node):
    if "matrix" in node:
        return node["matrix"]
    t = node.get("translation", [0, 0, 0])
    r = node.get("rotation", [0, 0, 0, 1])
    s = node.get("scale", [1, 1, 1])
    x, y, z, w = r
    x2, y2, z2 = x + x, y + y, z + z
    xx, xy, xz = x * x2, x * y2, x * z2
    yy, yz, zz = y * y2, y * z2, z * z2
    wx, wy, wz = w * x2, w * y2, w * z2
    return [(1 - (yy + zz)) * s[0], (xy + wz) * s[0], (xz - wy) * s[0], 0.0,
            (xy - wz) * s[1], (1 - (xx + zz)) * s[1], (yz + wx) * s[1], 0.0,
            (xz + wy) * s[2], (yz - wx) * s[2], (1 - (xx + yy)) * s[2], 0.0,
            t[0], t[1], t[2], 1.0]


def xform(m, p):
    return (m[0]*p[0] + m[4]*p[1] + m[8]*p[2] + m[12],
            m[1]*p[0] + m[5]*p[1] + m[9]*p[2] + m[13],
            m[2]*p[0] + m[6]*p[1] + m[10]*p[2] + m[14])


IDENT = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]
PARTS = {}


def walk(idx, parent):
    node = NODE[idx]
    world = mul(parent, node_matrix(node))
    if "mesh" in node:
        PARTS[node.get("name", "<unnamed>")] = (node["mesh"], world)
    for c in node.get("children", []):
        walk(c, world)


for r in DOC["scenes"][DOC.get("scene", 0)]["nodes"]:
    walk(r, IDENT)


def load(name):
    mi, w = PARTS[name]
    vs, tris, base = [], [], 0
    for pr in MESH[mi]["primitives"]:
        cnt = ACC[pr["attributes"]["POSITION"]]["count"]
        for p in read_vec3(ACC[pr["attributes"]["POSITION"]]):
            q = xform(w, p)
            vs.append((q[0], -q[2], q[1]))  # GLB Y-up -> SHA Z-up
        idx = read_idx(ACC[pr["indices"]]) if "indices" in pr else list(range(cnt))
        for k in range(0, len(idx), 3):
            tris.append((base + idx[k], base + idx[k + 1], base + idx[k + 2]))
        base += cnt
    return vs, tris


def pieces(vs, tris):
    adj = defaultdict(list)
    for a, b, c in tris:
        for e in ((a, b), (b, c), (c, a)):
            adj[e[0]].append(e[1]); adj[e[1]].append(e[0])
    seen, n = set(), 0
    for v in range(len(vs)):
        if v in seen:
            continue
        n += 1
        stack = [v]; seen.add(v)
        while stack:
            cur = stack.pop()
            for nb in adj[cur]:
                if nb not in seen:
                    seen.add(nb); stack.append(nb)
    return n


def components(vs, tris):
    adj = defaultdict(list)
    for a, b, c in tris:
        for e in ((a, b), (b, c), (c, a)):
            adj[e[0]].append(e[1]); adj[e[1]].append(e[0])
    seen, out = set(), []
    for v in range(len(vs)):
        if v in seen:
            continue
        stack, comp = [v], []
        seen.add(v)
        while stack:
            cur = stack.pop(); comp.append(cur)
            for nb in adj[cur]:
                if nb not in seen:
                    seen.add(nb); stack.append(nb)
        out.append(comp)
    return out


def bbox(pts):
    xs = [p[0] for p in pts]; ys = [p[1] for p in pts]; zs = [p[2] for p in pts]
    return (min(xs), min(ys), min(zs)), (max(xs), max(ys), max(zs))


print("=" * 72)
print("1. ASSET INVENTORY")
print("=" * 72)
morph = max((len(pr.get("targets", [])) for m in MESH for pr in m["primitives"]), default=0)
print(f"  mesh nodes={len(PARTS)}  skins={len(DOC.get('skins', []))}  "
      f"animations={len(DOC.get('animations', []))}  max morph targets={morph}")
for name, (mi, _) in sorted(PARTS.items()):
    vs, ts = load(name)
    print(f"    {name:<18} verts={len(vs):<7} tris={len(ts):<7} pieces={pieces(vs, ts)}")

print()
print("=" * 72)
print("2. BODY MESH TOPOLOGY (welded)")
print("=" * 72)
bverts, btris = load(BODY)
key_of, remap = {}, []
for i, v in enumerate(bverts):
    key = (round(v[0], 6), round(v[1], 6), round(v[2], 6))
    key_of.setdefault(key, len(key_of))
    remap.append(key_of[key])
V = [None] * len(key_of)
for i, v in enumerate(bverts):
    V[remap[i]] = v
T = [(remap[a], remap[b], remap[c]) for a, b, c in btris]
comps = sorted(components(V, T), key=len, reverse=True)
print(f"  raw GLB verts={len(bverts)} -> welded={len(V)}  tris={len(T)}")
print(f"  welded components={len(comps)}  sizes={[len(c) for c in comps[:6]]}")
for i, c in enumerate(comps[:4]):
    lo, hi = bbox([V[k] for k in c])
    print(f"    comp{i}: verts={len(c):<6} X[{lo[0]:+.3f},{hi[0]:+.3f}] "
          f"Y[{lo[1]:+.3f},{hi[1]:+.3f}] Z[{lo[2]:+.3f},{hi[2]:+.3f}]")
HEAD = max(comps, key=lambda c: max(V[k][2] for k in c))
BODY_C = comps[0]
lo_h, hi_h = bbox([V[k] for k in HEAD])
lo_b, hi_b = bbox([V[k] for k in BODY_C])
print(f"  head shell z[{lo_h[2]:+.4f},{hi_h[2]:+.4f}]   body shell z[{lo_b[2]:+.4f},{hi_b[2]:+.4f}]")
print(f"  head/body overlap band = {min(hi_h[2], hi_b[2]) - max(lo_h[2], lo_b[2]):.4f} "
      f"(separate shells, not welded)")

print()
print("=" * 72)
print("3. EYE APERTURE TOPOLOGY")
print("=" * 72)
edge_count = defaultdict(int)
for a, b, c in T:
    for e in ((a, b), (b, c), (c, a)):
        edge_count[tuple(sorted(e))] += 1
head_set = set(HEAD)
hb = [e for e, n in edge_count.items() if n == 1 and e[0] in head_set and e[1] in head_set]
par = {}


def find(x):
    while par.setdefault(x, x) != x:
        par[x] = par[par[x]]; x = par[x]
    return x


for e in hb:
    ra, rb = find(e[0]), find(e[1])
    if ra != rb:
        par[ra] = rb
loops = defaultdict(list)
for e in hb:
    loops[find(e[0])].append(e)
print(f"  head-shell open-boundary loops={len(loops)}  open edges={len(hb)}")
for nm, E in (("L", EYE_L), ("R", EYE_R)):
    loop = None
    for root, es in loops.items():
        vs = set()
        for a, b in es:
            vs.add(a); vs.add(b)
        d = min((V[k][0]-E[0])**2 + (V[k][1]-E[1])**2 + (V[k][2]-E[2])**2 for k in vs) ** 0.5
        if d < 0.12:
            loop = vs
    if loop is None:
        print(f"  eye {nm}: no aperture loop")
        continue
    lp = [V[k] for k in loop]
    lo, hi = bbox(lp)
    inside = sum(1 for k in HEAD if (V[k][0]-E[0])**2+(V[k][1]-E[1])**2+(V[k][2]-E[2])**2 < 0.08**2)
    ring = sum(1 for k in HEAD if (V[k][0]-E[0])**2+(V[k][1]-E[1])**2+(V[k][2]-E[2])**2 < 0.10**2)
    up = sum(1 for k in HEAD if (V[k][0]-E[0])**2+(V[k][1]-E[1])**2+(V[k][2]-E[2])**2 < 0.10**2 and V[k][2] > E[2])
    print(f"  eye {nm}: aperture loop={len(lp)} verts "
          f"X[{lo[0]:+.3f},{hi[0]:+.3f}] Y[{lo[1]:+.3f},{hi[1]:+.3f}] Z[{lo[2]:+.3f},{hi[2]:+.3f}]")
    print(f"     head verts inside r=0.08 of eye axis: {inside}   within r=0.10: {ring} (above {up} / below {ring-up})")
    print(f"     vertical aperture gap = {hi[2]-lo[2]:.4f}   (eyeball vertical size 0.163)")
    skin = [k for k in HEAD if V[k][2] > hi[2] + 0.01 and abs(V[k][0]-E[0]) < 0.09 and V[k][1] < lo[1] + 0.02]
    zs = sorted(V[k][2] for k in skin)
    print(f"     continuous lid/brow skin above rim: {len(skin)} verts, z {zs[0]:+.4f}..{zs[-1]:+.4f}")

print()
print("=" * 72)
print("4. FACE-REGION VERTEX BUDGET (head shell)")
print("=" * 72)


def cnt(pred):
    return sum(1 for k in HEAD if pred(V[k]))


for label, pred in [
    ("upper lip   z[5.72,5.82] y<-0.30", lambda p: 5.72 <= p[2] <= 5.82 and p[1] < -0.30),
    ("lower lip   z[5.60,5.70] y<-0.30", lambda p: 5.60 <= p[2] <= 5.70 and p[1] < -0.30),
    ("mouth wide  z[5.60,5.85]", lambda p: 5.60 <= p[2] <= 5.85 and abs(p[0]) < 0.15 and p[1] < -0.25),
    ("chin        z[5.40,5.56]", lambda p: 5.40 <= p[2] <= 5.56 and abs(p[0]) < 0.14 and p[1] < -0.20),
    ("nose tip    z[5.94,6.02]", lambda p: 5.94 <= p[2] <= 6.02 and abs(p[0]) < 0.05 and p[1] < -0.38),
    ("nose band   z[5.86,6.10]", lambda p: 5.86 <= p[2] <= 6.10 and abs(p[0]) < 0.09 and p[1] < -0.18),
    ("ear L       x[0.30,0.44]", lambda p: 0.30 <= p[0] <= 0.44 and 5.78 <= p[2] <= 6.02 and p[1] > -0.28),
    ("ear R       x[-0.44,-0.30]", lambda p: -0.44 <= p[0] <= -0.30 and 5.78 <= p[2] <= 6.02 and p[1] > -0.28),
    ("cheek L     x[0.10,0.26] z[5.86,5.98]", lambda p: 0.10 <= p[0] <= 0.26 and 5.86 <= p[2] <= 5.98),
]:
    print(f"  {label:<38}: {cnt(pred):>6}")

print()
print("=" * 72)
print("5. RIGID PART GEOMETRY")
print("=" * 72)
for name in ("左眼", "右眼", "上牙齿", "下牙齿", "舌头", "左眉毛", "右眉毛", "左睫毛", "右睫毛"):
    vs, ts = load(name)
    cx = sum(p[0] for p in vs)/len(vs); cy = sum(p[1] for p in vs)/len(vs); cz = sum(p[2] for p in vs)/len(vs)
    rs = [((p[0]-cx)**2+(p[1]-cy)**2+(p[2]-cz)**2)**0.5 for p in vs]
    lo, hi = bbox(vs)
    print(f"  {name:<6} centroid=({cx:+.4f},{cy:+.4f},{cz:+.4f}) "
          f"bboxctr=({(lo[0]+hi[0])/2:+.4f},{(lo[1]+hi[1])/2:+.4f},{(lo[2]+hi[2])/2:+.4f}) "
          f"R[{min(rs):.4f},{max(rs):.4f}] size=({hi[0]-lo[0]:.3f},{hi[1]-lo[1]:.3f},{hi[2]-lo[2]:.3f})")

print()
print("  teeth vs lips clearance (rest pose):")
ul = [V[k] for k in HEAD if 5.72 <= V[k][2] <= 5.82 and V[k][1] < -0.30]
ll = [V[k] for k in HEAD if 5.60 <= V[k][2] <= 5.70 and V[k][1] < -0.30]
for teeth, lip, tn, ln in (("上牙齿", ul, "upper", "upper lip"), ("下牙齿", ll, "lower", "lower lip")):
    tv, _ = load(teeth)
    d = min(min((v[0]-p[0])**2+(v[1]-p[1])**2+(v[2]-p[2])**2 for p in lip)**0.5 for v in tv)
    print(f"    {tn:>5} teeth -> {ln:<10} min distance = {d:.4f}")

print()
print("=" * 72)
print("6. DRAFT JAW PIVOT vs ANATOMICAL TMJ")
print("=" * 72)
zs = [V[k][2] for k in comps[0]] + [V[k][2] for k in HEAD]
minz, maxz = min(zs), max(zs)
H = maxz - minz
head_lm_z = minz + 0.86 * H
JAW_HEAD_Y, JAW_HEAD_Z = -0.030, 0.034
earL = [V[k] for k in HEAD if 0.30 <= V[k][0] <= 0.44 and 5.78 <= V[k][2] <= 6.02 and V[k][1] > -0.28]
earR = [V[k] for k in HEAD if -0.44 <= V[k][0] <= -0.30 and 5.78 <= V[k][2] <= 6.02 and V[k][1] > -0.28]
lt, _ = load("下牙齿")
ltc = (sum(p[0] for p in lt)/len(lt), sum(p[1] for p in lt)/len(lt), sum(p[2] for p in lt)/len(lt))
ear_c = [(sum(p[0] for p in e)/len(e), sum(p[1] for p in e)/len(e), sum(p[2] for p in e)/len(e)) for e in (earL, earR)]
print(f"  character height H = {H:.4f} source units")
print(f"  draft 'head' landmark z ~= {head_lm_z:+.4f} (ratio 0.86 of H)")
print(f"  draft 'jaw' bone HEAD  = head_lm + (0, {JAW_HEAD_Y*H:+.4f}, {JAW_HEAD_Z*H:+.4f})")
print(f"     -> z ~= {head_lm_z + JAW_HEAD_Z*H:+.4f} (y is relative to the head landmark)")
print(f"  anatomical TMJ (ear centroid) L=({ear_c[0][0]:+.4f},{ear_c[0][1]:+.4f},{ear_c[0][2]:+.4f}) "
      f"R=({ear_c[1][0]:+.4f},{ear_c[1][1]:+.4f},{ear_c[1][2]:+.4f})")
print(f"  lower-teeth centroid = ({ltc[0]:+.4f},{ltc[1]:+.4f},{ltc[2]:+.4f})")
print("  => the draft jaw pivot is a single midline point, not a bilateral TMJ pair;")
print("     a jaw rotation about it will swing the chin in a shallow arc instead of")
print("     rotating the mandible about the condyles.")
