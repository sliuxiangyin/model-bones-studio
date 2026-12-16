"""Follow-up measurements for the face rig plan.

a) Do the brow / lash meshes float off the head shell surface?
b) How far must the upper lid travel to close the eye aperture?
c) Is there any eyelid geometry behind the aperture (socket wall)?
d) Closest-point correspondence: can lash verts be driven by the lid rim?
"""
import json
import struct
from collections import defaultdict
from pathlib import Path

GLB = Path(r"D:\code\model-bones-studio\assets\characters\nren-12_preview.glb")
BODY = "3d人物头部模型"
EYE_L, EYE_R = (0.160, -0.269, 5.960), (-0.157, -0.270, 5.960)

with open(GLB, "rb") as fh:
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

accs, meshes, nodes = doc["accessors"], doc["meshes"], doc["nodes"]


def read_vec3(acc):
    bv = doc["bufferViews"][acc["bufferView"]]
    off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    n = acc["count"] * 3
    vals = struct.unpack_from("<" + "f" * n, bin_data, off)
    return [tuple(vals[i*3:i*3+3]) for i in range(acc["count"])]


def read_idx(acc):
    bv = doc["bufferViews"][acc["bufferView"]]
    off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    fmt = {5121: "B", 5123: "H", 5125: "I"}[acc["componentType"]]
    return list(struct.unpack_from("<" + fmt * acc["count"], bin_data, off))


def mul(a, b):
    o = [0.0]*16
    for i in range(4):
        for j in range(4):
            o[i*4+j] = sum(a[i*4+k]*b[k*4+j] for k in range(4))
    return o


def node_matrix(node):
    if "matrix" in node:
        return node["matrix"]
    t = node.get("translation", [0,0,0]); r = node.get("rotation", [0,0,0,1]); s = node.get("scale", [1,1,1])
    x, y, z, w = r; x2, y2, z2 = x+x, y+y, z+z
    xx, xy, xz = x*x2, x*y2, x*z2; yy, yz, zz = y*y2, y*z2, z* z2
    wx, wy, wz = w*x2, w*y2, w*z2
    return [(1-(yy+zz))*s[0], (xy+wz)*s[0], (xz-wy)*s[0], 0.0,
            (xy-wz)*s[1], (1-(xx+zz))*s[1], (yz+wx)*s[1], 0.0,
            (xz+wy)*s[2], (yz-wx)*s[2], (1-(xx+yy))*s[2], 0.0, t[0], t[1], t[2], 1.0]


def xform(m, p):
    return (m[0]*p[0]+m[4]*p[1]+m[8]*p[2]+m[12], m[1]*p[0]+m[5]*p[1]+m[9]*p[2]+m[13], m[2]*p[0]+m[6]*p[1]+m[10]*p[2]+m[14])


IDENT = [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1]
parts = {}


def walk(idx, parent):
    node = nodes[idx]
    world = mul(parent, node_matrix(node))
    if "mesh" in node:
        parts[node.get("name", "<unnamed>")] = (node["mesh"], world)
    for c in node.get("children", []):
        walk(c, world)


for r in doc["scenes"][doc.get("scene", 0)]["nodes"]:
    walk(r, IDENT)


def load(name):
    mi, w = parts[name]
    vs, tris, base = [], [], 0
    for pr in meshes[mi]["primitives"]:
        cnt = accs[pr["attributes"]["POSITION"]]["count"]
        for p in read_vec3(accs[pr["attributes"]["POSITION"]]):
            q = xform(w, p)
            vs.append((q[0], -q[2], q[1]))
        idx = read_idx(accs[pr["indices"]]) if "indices" in pr else list(range(cnt))
        for k in range(0, len(idx), 3):
            tris.append((base+idx[k], base+idx[k+1], base+idx[k+2]))
        base += cnt
    return vs, tris


bverts, btris = load(BODY)
key_of, remap = {}, []
for i, v in enumerate(bverts):
    key = (round(v[0], 6), round(v[1], 6), round(v[2], 6))
    key_of.setdefault(key, len(key_of))
    remap.append(key_of[key])
V = [None]*len(key_of)
for i, v in enumerate(bverts):
    V[remap[i]] = v
T = [(remap[a], remap[b], remap[c]) for a, b, c in btris]

adj = defaultdict(list)
for a, b, c in T:
    for e in ((a, b), (b, c), (c, a)):
        adj[e[0]].append(e[1]); adj[e[1]].append(e[0])
seen, comps = set(), []
for v in range(len(V)):
    if v in seen:
        continue
    stack, comp = [v], []
    seen.add(v)
    while stack:
        cur = stack.pop(); comp.append(cur)
        for nb in adj[cur]:
            if nb not in seen:
                seen.add(nb); stack.append(nb)
    comps.append(comp)
comps.sort(key=len, reverse=True)
HEAD = max(comps, key=lambda c: max(V[k][2] for k in c))

# aperture loops
edge_count = defaultdict(int)
for a, b, c in T:
    for e in ((a, b), (b, c), (c, a)):
        edge_count[tuple(sorted(e))] += 1
head_set = set(HEAD)
hb = [e for e, n in edge_count.items() if n == 1 and e[0] in head_set and e[1] in head_set]
par = {}


def find(x):
    while par.setdefault(x, x) != x:
        par[x] = par[parent[x]] if False else par[par[x]]
        x = par[x]
    return x


for e in hb:
    ra, rb = find(e[0]), find(e[1])
    if ra != rb:
        par[ra] = rb
loops = defaultdict(list)
for e in hb:
    loops[find(e[0])].append(e)


def aperture(E):
    best = None
    bd = 9
    for root, es in loops.items():
        vs = set()
        for a, b in es:
            vs.add(a); vs.add(b)
        d = min((V[k][0]-E[0])**2+(V[k][1]-E[1])**2+(V[k][2]-E[2])**2 for k in vs) ** 0.5
        if d < bd and d < 0.12:
            bd, best = d, vs
    return best


def surface_y_near(x, z, tol=0.02):
    ys = sorted(V[k][1] for k in HEAD if abs(V[k][0]-x) < tol and abs(V[k][2]-z) < tol)
    return ys


print("=== a) brow / lash vs head-shell surface ===")
for brow, lash in (("左眉毛", "左睫毛"), ("右眉毛", "右睫毛")):
    bv, _ = load(brow)
    lv, _ = load(lash)
    for label, vs in ((brow, bv), (lash, lv)):
        # compare to head-shell front surface at the same x,z
        deltas = []
        for v in vs[:400]:
            ys = surface_y_near(v[0], v[2], 0.015)
            if ys:
                deltas.append(v[1] - ys[0])  # negative = in front of the face
        if deltas:
            deltas.sort()
            print(f"  {label:<6} offset from face surface: min={deltas[0]:+.4f} "
                  f"median={deltas[len(deltas)//2]:+.4f} max={deltas[-1]:+.4f} (n={len(deltas)})")

print()
print("=== b) upper-lid travel to close the aperture ===")
for nm, E in (("L", EYE_L), ("R", EYE_R)):
    loop = aperture(E)
    rim = [V[k] for k in loop]
    upper = [p for p in rim if p[2] > E[2]]
    lower = [p for p in rim if p[2] <= E[2]]
    uz = max(p[2] for p in rim); lz = min(p[2] for p in rim)
    # nearest lower-rim point for each upper-rim point
    travel = []
    for u in upper:
        n = min((((u[0]-p[0])**2+(u[1]-p[1])**2+(u[2]-p[2])**2) ** 0.5) for p in lower)
        travel.append(n)
    travel.sort()
    print(f"  eye {nm}: upper rim={len(upper)} verts, lower rim={len(lower)} verts")
    print(f"    aperture height={uz-lz:.4f}  upper->nearest-lower travel: "
          f"min={travel[0]:.4f} median={travel[len(travel)//2]:.4f} max={travel[-1]:.4f}")
    # eyeball surface radius check
    ev, _ = load("左眼" if nm == "L" else "右眼")
    d = [((p[0]-E[0])**2+(p[1]-E[1])**2+(p[2]-E[2])**2) ** 0.5 for p in ev]
    print(f"    eyeball radius from SHA eye landmark: min={min(d):.4f} max={max(d):.4f}")

print()
print("=== c) socket wall behind the aperture? ===")
for nm, E in (("L", EYE_L), ("R", EYE_R)):
    loop = aperture(E)
    rim = [V[k] for k in loop]
    behind = [k for k in HEAD
              if (V[k][0]-E[0])**2+(V[k][1]-E[1])**2+(V[k][2]-E[2])**2 < 0.10**2
              and V[k][1] > max(p[1] for p in rim) + 0.005]
    print(f"  eye {nm}: head verts deeper than the rim inside r=0.10: {len(behind)}"
          f"  (0 = no socket wall, eyeball is simply exposed)")

print()
def dist(a, b):
    return ((a[0]-b[0])**2 + (a[1]-b[1])**2 + (a[2]-b[2])**2) ** 0.5


print("=== d) lash-to-rim correspondence (for driving lashes with the lid) ===")
for nm, E, lash in (("L", EYE_L, "左睫毛"), ("R", EYE_R, "右睫毛")):
    loop = aperture(E)
    rim = [V[k] for k in loop]
    lv, _ = load(lash)
    near = 0
    for v in lv:
        best = min(dist(v, p) for p in rim)
        if best < 0.05:
            near += 1
    print(f"  {lash}: {near}/{len(lv)} verts within 0.05 of the aperture rim")
