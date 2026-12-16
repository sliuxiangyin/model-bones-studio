"""Corrected mirror-symmetry test.

The previous version compared |lc.x - mid.x| against |rc.x - mid.x|, which is
identically zero by construction and carries no information. The meaningful
test is a directional Hausdorff distance between the mirrored left part and
the right part: if the two halves really are mirror images, every mirrored
left vertex lands on a right vertex.

Also: does assuming the midline is x=0 hold as well as estimating it from
the pair? And how large is the mirror residual relative to part size, i.e.
what threshold would separate "correctly labelled" from "wrongly labelled"?
"""
import json
import struct
from collections import defaultdict
from pathlib import Path

GLB = Path(r"D:\code\model-bones-studio\assets\characters\nren-12_preview.glb")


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
    t = node.get("translation", [0, 0, 0]); r = node.get("rotation", [0, 0, 0, 1]); s = node.get("scale", [1, 1, 1])
    x, y, z, w = r; x2, y2, z2 = x + x, y + y, z + z
    xx, xy, xz = x * x2, x * y2, x * z2; yy, yz, zz = y * y2, y * z2, z * z2
    wx, wy, wz = w * x2, w * y2, w * z2
    return [(1 - (yy + zz)) * s[0], (xy + wz) * s[0], (xz - wy) * s[0], 0.0,
            (xy - wz) * s[1], (1 - (xx + zz)) * s[1], (yz + wx) * s[1], 0.0,
            (xz + wy) * s[2], (yz - wx) * s[2], (1 - (xx + yy)) * s[2], 0.0,
            t[0], t[1], t[2], 1.0]


def xform(m, p):
    return (m[0]*p[0] + m[4]*p[1] + m[8]*p[2] + m[12], m[1]*p[0] + m[5]*p[1] + m[9]*p[2] + m[13],
            m[2]*p[0] + m[6]*p[1] + m[10]*p[2] + m[14])


IDENT = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]
parts = {}


def walk(idx, parent):
    node = NODE[idx]
    world = mul(parent, node_matrix(node))
    if "mesh" in node:
        parts[node.get("name", "<unnamed>")] = (node["mesh"], world)
    for c in node.get("children", []):
        walk(c, world)


for r in DOC["scenes"][DOC.get("scene", 0)]["nodes"]:
    walk(r, IDENT)


def load(name):
    mi, w = parts[name]
    vs, base = [], 0
    for pr in MESH[mi]["primitives"]:
        for p in read_vec3(ACC[pr["attributes"]["POSITION"]]):
            q = xform(w, p)
            vs.append((q[0], -q[2], q[1]))
        base += ACC[pr["attributes"]["POSITION"]]["count"]
    return vs


class Grid:
    """Spatial hash for nearest-neighbour queries."""

    def __init__(self, pts, cell):
        self.cell = cell
        self.pts = pts
        self.buckets = defaultdict(list)
        for i, p in enumerate(pts):
            key = (int(p[0] // cell), int(p[1] // cell), int(p[2] // cell))
            self.buckets[key].append(i)

    def nearest(self, p):
        cx, cy, cz = int(p[0] // self.cell), int(p[1] // self.cell), int(p[2] // self.cell)
        best = float("inf")
        for r in (1, 2, 3):
            found = False
            for dx in range(-r, r + 1):
                for dy in range(-r, r + 1):
                    for dz in range(-r, r + 1):
                        for i in self.buckets.get((cx+dx, cy+dy, cz+dz), ()):
                            q = self.pts[i]
                            d = (q[0]-p[0])**2 + (q[1]-p[1])**2 + (q[2]-p[2])**2
                            if d < best:
                                best = d
                                found = True
            if found:
                return best ** 0.5
        # Fallback: exhaustive scan, so a genuine "no correspondence" case
        # returns a finite distance instead of infinity.
        for q in self.pts:
            d = (q[0]-p[0])**2 + (q[1]-p[1])**2 + (q[2]-p[2])**2
            if d < best:
                best = d
        return best ** 0.5


def hausdorff(a_pts, b_pts):
    grid = Grid(b_pts, 0.01)
    ds = [grid.nearest(p) for p in a_pts]
    ds.sort()
    n = len(ds)
    return ds[-1], ds[n//2], sum(ds)/n


print("=" * 76)
print("MIRROR TEST: mirrored left part vs right part (directional Hausdorff)")
print("=" * 76)
print("  'max' = worst mirrored vertex -> worst right vertex")
print("  'part size' = bounding-box diagonal, for scale reference")
print()

for l, r in (("左眼", "右眼"), ("左眉毛", "右眉毛"), ("左睫毛", "右睫毛")):
    lv = load(l)
    rv = load(r)
    xs = [p[0] for p in lv] + [p[0] for p in rv]
    ys = [p[1] for p in lv] + [p[1] for p in rv]
    zs = [p[2] for p in lv] + [p[2] for p in rv]
    diag = ((max(xs)-min(xs))**2 + (max(ys)-min(ys))**2 + (max(zs)-min(zs))**2) ** 0.5

    lcx = sum(p[0] for p in lv)/len(lv)
    rcx = sum(p[0] for p in rv)/len(rv)
    mid_est = (lcx + rcx)/2

    for label, mid in (("midline = 0 (assumed)", 0.0),
                       ("midline = pair estimate", mid_est)):
        mirrored = [(2*mid - p[0], p[1], p[2]) for p in lv]
        mx, md, mean = hausdorff(mirrored, rv)
        print(f"  {l}/{r}  {label:<26} mid={mid:+.5f}  "
              f"max={mx:.5f}  med={md:.5f}  mean={mean:.5f}  "
              f"(part diag {diag:.4f}, max/diag {mx/diag*100:.2f}%)")
    print()

print("=" * 76)
print("NEGATIVE CONTROL: mirror a WRONG pair (must be clearly worse)")
print("=" * 76)
cases = [(("左眼", "右眼"), ("左眼", "左眉毛"), "eye mirrored against brow"),
         (("左睫毛", "右睫毛"), ("左睫毛", "左眼"), "lash mirrored against eye"),
         (("左眉毛", "右眉毛"), ("左眉毛", "左睫毛"), "brow mirrored against lash")]
for (l, r), (wl, wr), desc in cases:
    lv = load(l)
    rv = load(r)
    wrong = load(wr)
    mid = (sum(p[0] for p in lv)/len(lv) + sum(p[0] for p in rv)/len(rv))/2
    ok = hausdorff([(2*mid-p[0], p[1], p[2]) for p in lv], rv)
    bad = hausdorff([(2*mid-p[0], p[1], p[2]) for p in lv], wrong)
    print(f"  {desc}:")
    print(f"     correct pair  max={ok[0]:.5f} mean={ok[2]:.5f}")
    print(f"     wrong pair    max={bad[0]:.5f} mean={bad[2]:.5f}   "
          f"ratio max={bad[0]/max(ok[0],1e-9):.1f}x  mean={bad[2]/max(ok[2],1e-9):.1f}x")
