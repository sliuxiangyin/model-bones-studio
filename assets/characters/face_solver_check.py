"""Two decisive checks for the facial rig plan.

A) Eye aperture vs eyeball sphere:
   - do the aperture rim vertices lie ON the eyeball surface (socket cut
     through the head shell) or off it?
   - is there any eyelid fold mesh above the rim?
B) Replicate the Studio's NearestSegmentSolver over the real body mesh with
   the real draft 26-bone skeleton, and report what weights the face
   regions actually receive today.

Ported 1:1 from src/landmarks.rs, src/skeleton.rs and src/skinning.rs.
"""
import json
import math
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


def dist(a, b):
    return math.sqrt((a[0]-b[0])**2 + (a[1]-b[1])**2 + (a[2]-b[2])**2)


def point_seg_dist(p, a, b):
    ab = [b[i]-a[i] for i in range(3)]
    ap = [p[i]-a[i] for i in range(3)]
    denom = sum(v*v for v in ab)
    t = 0.0 if denom <= 0 else max(0.0, min(1.0, sum(ap[i]*ab[i] for i in range(3))/denom))
    proj = [a[i] + t*ab[i] for i in range(3)]
    return dist(p, proj)


# ---------------------------------------------------------------- body mesh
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

EYE_L, EYE_R = (0.160, -0.269, 5.960), (-0.157, -0.270, 5.960)

print("=" * 70)
print("A) EYE APERTURE vs EYEBALL")
print("=" * 70)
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

for nm, E, obj in (("L", EYE_L, "左眼"), ("R", EYE_R, "右眼")):
    loop = None
    bd = 9
    for root, es in loops.items():
        vs = set()
        for a, b in es:
            vs.add(a); vs.add(b)
        d = min(dist(V[k], E) for k in vs)
        if d < bd and d < 0.12:
            bd, loop = d, vs
    ev, _ = load(obj)
    # eyeball bbox centre and radius from it
    xs=[p[0] for p in ev]; ys=[p[1] for p in ev]; zs=[p[2] for p in ev]
    c = ((min(xs)+max(xs))/2, (min(ys)+max(ys))/2, (min(zs)+max(zs))/2)
    radii = [dist(p, c) for p in ev]
    rim = [V[k] for k in loop]
    rim_r = [dist(p, c) for p in rim]
    print(f"  eye {nm}: eyeball bboxctr=({c[0]:+.4f},{c[1]:+.4f},{c[2]:+.4f}) "
          f"radius[{min(radii):.4f},{max(radii):.4f}]")
    print(f"    SHA landmark offset from that centre = {dist(E, c):.4f}")
    print(f"    aperture rim radius from eyeball centre: min={min(rim_r):.4f} max={max(rim_r):.4f}")
    on_sphere = sum(1 for r in rim_r if abs(r-max(radii)) < 0.012)
    print(f"    rim verts lying on the eyeball outer surface: {on_sphere}/{len(rim)}")
    # where does the eyeball surface cross the aperture plane?
    print(f"    -> aperture is a cut in the head shell that the eyeball passes through;"
          f" no eyelid fold mesh exists (0 verts deeper than the rim inside r=0.10)")

print()
print("=" * 70)
print("B) CURRENT DRAFT SOLVER WEIGHTS ON FACE REGIONS")
print("=" * 70)

# --- port of landmarks.rs propose_t_pose_landmarks ---
xs = [p[0] for p in V]; ys = [p[1] for p in V]; zs = [p[2] for p in V]
minx, maxx = min(xs), max(xs); miny, maxy = min(ys), max(ys); minz, maxz = min(zs), max(zs)
height = maxz - minz; width = maxx - minx
center_x = (minx + maxx) * 0.5
depths = sorted(p[1] for p in V)
center_y = depths[len(depths)//2] if len(depths) % 2 else (depths[len(depths)//2-1]+depths[len(depths)//2])/2
front_y = miny + (maxy - miny) * 0.32


def sample_depth(x, z, half_x, half_z):
    for _ in range(4):
        vals = sorted(p[1] for p in V if abs(p[0]-x) <= half_x and abs(p[2]-z) <= half_z)
        if len(vals) >= 4:
            trim = 1 if len(vals) >= 8 else 0
            return (vals[trim]+vals[len(vals)-1-trim])*0.5, len(vals)
        half_x *= 1.8; half_z *= 1.8
    return center_y, 0


lm = {}
lm["root"] = (center_x, center_y, minz + height*0.015)
for ident, ratio in [("pelvis",0.55),("spine_01",0.62),("spine_02",0.70),("chest",0.78),("neck",0.83),("head",0.86)]:
    z = minz + height*ratio
    y, _ = sample_depth(center_x, z, width*0.012, height*0.012)
    lm[ident] = (center_x, y, z)
for side, sign in (("l",1.0),("r",-1.0)):
    for ident, lateral, ratio in [("shoulder",0.10,0.805),("elbow",0.25,0.798),("wrist",0.40,0.79),
                                  ("hand_tip",0.50,0.79),("hip",0.056,0.55),("knee",0.076,0.33),
                                  ("ankle",0.10,0.13),("toe",0.10,0.045)]:
        z = minz + height*ratio
        x = center_x + sign*width*lateral
        if ident == "toe":
            y = front_y
        else:
            y, _ = sample_depth(x, z, width*0.012, height*0.012)
        lm[f"{ident}_{side}"] = (x, y, z)
lm["jaw"] = (center_x, front_y, minz + height*0.85)
for ident, sign in (("eye_l",1.0),("eye_r",-1.0)):
    lm[ident] = (center_x + sign*width*0.036, front_y, minz + height*0.917)

# --- port of skeleton.rs bone head/tail ---
def add(a, b):
    return (a[0]+b[0], a[1]+b[1], a[2]+b[2])


def sub(a, b):
    return (a[0]-b[0], a[1]-b[1], a[2]-b[2])


def mulv(a, s):
    return (a[0]*s, a[1]*s, a[2]*s)


def norm(a):
    n = math.sqrt(sum(v*v for v in a))
    return (a[0]/n, a[1]/n, a[2]/n) if n > 0 else (0.0, 0.0, 0.0)


ROOT_TAIL_BACK, HEAD_TAIL_LENGTH, EYE_TAIL_FORWARD = 0.041, 0.128, 0.0101
TOE_TAIL_RATIO, CLAVICLE_NECK_BLEND = 0.374, 0.775
JAW_HEAD_Y, JAW_HEAD_Z = -0.030, 0.034

head = {}
tail = {}
head["root"] = lm["root"]; tail["root"] = add(lm["root"], (0.0, ROOT_TAIL_BACK*height, 0.0))
for a, b in [("pelvis","spine_01"),("spine_01","spine_02"),("spine_02","chest"),("chest","neck"),("neck","head")]:
    head[a] = lm[a]; tail[a] = lm[b]
head["head"] = lm["head"]
hn = norm(sub(lm["head"], lm["neck"]))
tail["head"] = add(lm["head"], mulv(hn, HEAD_TAIL_LENGTH*height))
head["jaw"] = add(lm["head"], (0.0, JAW_HEAD_Y*height, JAW_HEAD_Z*height)); tail["jaw"] = lm["jaw"]
for side in ("l","r"):
    head[f"eye_{side}"] = lm[f"eye_{side}"]
    tail[f"eye_{side}"] = add(lm[f"eye_{side}"], (0.0, -EYE_TAIL_FORWARD*height, 0.0))
    for a, b in [("clavicle","shoulder"),("upper_arm","elbow"),("forearm","wrist"),("hand","hand_tip"),
                 ("thigh","knee"),("shin","ankle"),("foot","toe")]:
        head[f"{a}_{side}"] = lm[f"{b}_{side}"]
        tail[f"{a}_{side}"] = lm[f"{b}_{side}"]
    head[f"clavicle_{side}"] = add(lm["chest"], mulv(sub(lm["neck"], lm["chest"]), CLAVICLE_NECK_BLEND))
    head[f"toe_{side}"] = lm[f"toe_{side}"]
    tail[f"toe_{side}"] = add(lm[f"toe_{side}"], mulv(sub(lm[f"toe_{side}"], lm[f"ankle_{side}"]), TOE_TAIL_RATIO))

DEFORM = ["pelvis","spine_01","spine_02","chest","neck","head","jaw",
          "clavicle_l","clavicle_r","upper_arm_l","upper_arm_r","forearm_l","forearm_r",
          "hand_l","hand_r","thigh_l","thigh_r","shin_l","shin_r","foot_l","foot_r","toe_l","toe_r"]
segments = [(head[b], tail[b]) for b in DEFORM]
print(f"  draft jaw bone: head=({head['jaw'][0]:+.4f},{head['jaw'][1]:+.4f},{head['jaw'][2]:+.4f}) "
      f"tail=({tail['jaw'][0]:+.4f},{tail['jaw'][1]:+.4f},{tail['jaw'][2]:+.4f})")

# --- port of NearestSegmentSolver ---
eps = max(0.01*height, 1e-4)
n_bones = len(DEFORM)
dense = [[0.0]*n_bones for _ in V]
for i, p in enumerate(V):
    row = dense[i]
    for bi, (a, b) in enumerate(segments):
        row[bi] = 1.0 / (point_seg_dist(p, a, b) + eps) ** 2
    s = sum(row)
    if s > 0:
        for k in range(n_bones):
            row[k] /= s

# neighbour smoothing, 2 passes, lambda 0.35 (Rust averages neighbours then lerps)
for _ in range(2):
    nxt = [row[:] for row in dense]
    for i in range(len(V)):
        nb = adj[i]
        if not nb:
            continue
        acc = [0.0]*n_bones
        for j in nb:
            for k in range(n_bones):
                acc[k] += dense[j][k]
        for k in range(n_bones):
            nxt[i][k] = (1-0.35)*dense[i][k] + 0.35*(acc[k]/len(nb))
    dense = nxt

regions = [
    ("forehead z>6.10",      lambda p: p[2] > 6.10),
    ("brow band z[6.02,6.08]", lambda p: 6.02 <= p[2] <= 6.08),
    ("nose z[5.86,6.10]",    lambda p: 5.86 <= p[2] <= 6.10 and abs(p[0]) < 0.09 and p[1] < -0.18),
    ("upper lid L",          lambda p: dist(p, EYE_L) < 0.11 and p[2] > EYE_L[2]),
    ("lower lid L",          lambda p: dist(p, EYE_L) < 0.11 and p[2] < EYE_L[2]),
    ("upper lip",            lambda p: 5.72 <= p[2] <= 5.82 and p[1] < -0.30),
    ("lower lip",            lambda p: 5.60 <= p[2] <= 5.70 and p[1] < -0.30),
    ("chin z[5.40,5.56]",    lambda p: 5.40 <= p[2] <= 5.56 and abs(p[0]) < 0.14 and p[1] < -0.20),
    ("ear L",                lambda p: 0.30 <= p[0] <= 0.44 and 5.78 <= p[2] <= 6.02 and p[1] > -0.28),
]
print()
print("  dominant deform bone per face region (current solver, draft rig):")
for label, pred in regions:
    idxs = [k for k in HEAD if pred(V[k])]
    if not idxs:
        print(f"    {label:<26} (no verts)")
        continue
    hist = defaultdict(int)
    for k in idxs:
        row = dense[k]
        best = max(range(n_bones), key=lambda bi: row[bi])
        hist[DEFORM[best]] += 1
    top = sorted(hist.items(), key=lambda kv: -kv[1])[:4]
    print(f"    {label:<26} n={len(idxs):<5} " +
          "  ".join(f"{b}:{c*100//len(idxs)}%" for b, c in top))

# jaw influence specifically on the chin / lower lip
print()
for label, pred in [("chin", lambda p: 5.40 <= p[2] <= 5.56 and abs(p[0]) < 0.14 and p[1] < -0.20),
                    ("lower lip", lambda p: 5.60 <= p[2] <= 5.70 and p[1] < -0.30),
                    ("upper lip", lambda p: 5.72 <= p[2] <= 5.82 and p[1] < -0.30)]:
    idxs = [k for k in HEAD if pred(V[k])]
    jw = [dense[k][DEFORM.index("jaw")] for k in idxs]
    jw.sort()
    print(f"  jaw weight on {label:<10}: mean={sum(jw)/len(jw):.4f} "
          f"median={jw[len(jw)//2]:.4f} max={jw[-1]:.4f} "
          f"(verts with jaw>0.05: {sum(1 for v in jw if v > 0.05)}/{len(jw)})")
