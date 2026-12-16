"""Auto-annotation feasibility probe.

Three questions decide how hard automatic part labelling is:

Q1 CLUSTERING FEASIBILITY
   Are the pieces of one part closer to each other than to pieces of
   another part? If yes, spatial clustering alone can group parts.
   If not, clustering cannot separate them and semantic rules are needed.

Q2 APERTURE-LOOP DISCRIMINATION
   The head shell has 26 open-boundary loops. Can the 2 eye loops be
   picked out unambiguously by distance to the eyeball centres?

Q3 MIRROR-SYMMETRY AS A FREE CONFIDENCE METRIC
   If left/right pairs mirror to within a small tolerance, then a
   failed mirror match is an objective signal that a label is wrong.
"""
import json
import struct
from collections import defaultdict
from pathlib import Path

GLB = Path(r"D:\code\model-bones-studio\assets\characters\nren-12_preview.glb")
BODY = "3d人物头部模型"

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
    xx, xy, xz = x*x2, x*y2, x*z2; yy, yz, zz = y*y2, y*z2, z*z2
    wx, wy, wz = w*x2, w*y2, w*z2
    return [(1-(yy+zz))*s[0], (xy+wz)*s[0], (xz-wy)*s[0], 0.0,
            (xy-wz)*s[1], (1-(xx+zz))*s[1], (yz+wx)*s[1], 0.0,
            (xz+wy)*s[2], (yz-wx)*s[2], (1-(xx+yy))*s[2], 0.0, t[0], t[1], t[2], 1.0]


def xform(m, p):
    return (m[0]*p[0]+m[4]*p[1]+m[8]*p[2]+m[12], m[1]*p[0]+m[5]*p[1]+m[9]*p[2]+m[13],
            m[2]*p[0]+m[6]*p[1]+m[10]*p[2]+m[14])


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


def d2(a, b):
    return (a[0]-b[0])**2 + (a[1]-b[1])**2 + (a[2]-b[2])**2


def dist(a, b):
    return d2(a, b) ** 0.5


def pieces(vs, tris):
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


def centroid(vs, comp):
    n = len(comp)
    return (sum(vs[k][0] for k in comp)/n, sum(vs[k][1] for k in comp)/n, sum(vs[k][2] for k in comp)/n)


print("=" * 74)
print("Q1  CLUSTERING FEASIBILITY: intra-part vs inter-part piece gaps")
print("=" * 74)

TARGETS = ["左眼", "右眼", "左眉毛", "右眉毛", "左睫毛", "右睫毛", "上牙齿", "下牙齿", "舌头"]

stats = {}
for name in TARGETS:
    vs, tris = load(name)
    comps = pieces(vs, tris)
    cents = [centroid(vs, c) for c in comps]
    sizes = [len(c) for c in comps]
    # nearest-neighbour distance between piece centroids
    nn = []
    for i in range(len(cents)):
        best = min((dist(cents[i], cents[j]) for j in range(len(cents)) if j != i),
                   default=float("inf"))
        nn.append(best)
    nn.sort()
    stats[name] = (cents, min(nn), sorted(nn)[len(nn)//2])
    print(f"  {name:<6} pieces={len(comps):<4} pieceVert med={sorted(sizes)[len(sizes)//2]:<4} "
          f"NN-gap min={nn[0]:.5f} med={sorted(nn)[len(nn)//2]:.5f}")

print()
print("  inter-part minimum piece-centroid distances:")
for i, a in enumerate(TARGETS):
    row = []
    for b in TARGETS:
        if a == b:
            row.append("   -   ")
            continue
        ca = stats[a][0]; cb = stats[b][0]
        m = min(dist(x, y) for x in ca for y in cb)
        row.append(f"{m:.4f}")
    print(f"    {a:<8} " + " ".join(row))
print("    " + " " * 8 + " ".join(f"{t[:5]:>6}" for t in TARGETS))

print()
print("  --- overlap check: does any inter-part gap fall BELOW the intra-part gap? ---")
for a in TARGETS:
    intra = stats[a][1]
    worst = None
    for b in TARGETS:
        if a == b:
            continue
        ca = stats[a][0]; cb = stats[b][0]
        m = min(dist(x, y) for x in ca for y in cb)
        if worst is None or m < worst[1]:
            worst = (b, m)
    flag = "  <-- CLUSTERS MERGE" if worst[1] < intra else ""
    print(f"    {a:<8} intra-gap={intra:.5f}  closest other part={worst[0]} at {worst[1]:.5f}{flag}")

print()
print("=" * 74)
print("Q2  APERTURE-LOOP DISCRIMINATION (26 head-shell boundary loops)")
print("=" * 74)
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
head_set = set(HEAD)

edge_count = defaultdict(int)
for a, b, c in T:
    for e in ((a, b), (b, c), (c, a)):
        edge_count[tuple(sorted(e))] += 1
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

eyeball_centres = {}
for nm in ("左眼", "右眼"):
    vs, _ = load(nm)
    xs = [p[0] for p in vs]; ys = [p[1] for p in vs]; zs = [p[2] for p in vs]
    eyeball_centres[nm] = ((min(xs)+max(xs))/2, (min(ys)+max(ys))/2, (min(zs)+max(zs))/2)

rows = []
for root, es in loops.items():
    vs = set()
    for a, b in es:
        vs.add(a); vs.add(b)
    c = centroid(V, vs)
    dL = min(dist(V[k], eyeball_centres["左眼"]) for k in vs)
    dR = min(dist(V[k], eyeball_centres["右眼"]) for k in vs)
    rows.append((len(es), len(vs), c, min(dL, dR), dL, dR))
rows.sort(key=lambda r: -r[0])
print(f"  {'edges':>5} {'verts':>5} {'d_left_eye':>10} {'d_right_eye':>11}   centre")
for ne, nv, c, dm, dL, dR in rows[:8]:
    print(f"  {ne:>5} {nv:>5} {dL:>10.4f} {dR:>11.4f}   "
          f"({c[0]:+.3f},{c[1]:+.3f},{c[2]:+.3f})")
print("  ...")
for ne, nv, c, dm, dL, dR in rows[-3:]:
    print(f"  {ne:>5} {nv:>5} {dL:>10.4f} {dR:>11.4f}   "
          f"({c[0]:+.3f},{c[1]:+.3f},{c[2]:+.3f})")
eye_loops = [r for r in rows if r[3] < 0.12]
print(f"  loops within 0.12 of an eyeball centre: {len(eye_loops)} "
      f"(sizes {[r[0] for r in eye_loops]})")
print(f"  next-closest non-eye loop distance: "
      f"{min((r[3] for r in rows if r[3] >= 0.12), default=float('inf')):.4f}")

print()
print("=" * 74)
print("Q3  MIRROR SYMMETRY AS A FREE CONFIDENCE METRIC")
print("=" * 74)
pairs = [("左眼", "右眼"), ("左眉毛", "右眉毛"), ("左睫毛", "右睫毛")]
for l, r in pairs:
    lv, _ = load(l)
    rv, _ = load(r)
    lc = centroid(lv, list(range(len(lv))))
    rc = centroid(rv, list(range(len(rv))))
    mid = ((lc[0]+rc[0])/2, (lc[1]+rc[1])/2, (lc[2]+rc[2])/2)
    sep = abs(lc[0]-rc[0])
    xerr = abs(abs(lc[0]-mid[0]) - abs(rc[0]-mid[0]))
    yerr = abs(lc[1]-rc[1])
    zerr = abs(lc[2]-rc[2])
    print(f"  {l}/{r}: separation={sep:.4f}  "
          f"x-mirror err={xerr:.5f} ({xerr/sep*100:.2f}% of sep)  "
          f"y err={yerr:.5f}  z err={zerr:.5f}")
    print(f"     implied midline x = {mid[0]:+.5f}")
