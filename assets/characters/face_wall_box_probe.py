"""Test which box cut actually disconnects the two lip-edge seed sets."""
import sys
sys.path.insert(0, r"D:\code\model-bones-studio\assets\characters")
import face_gap_rule_probe as g
import numpy as np
from collections import deque, defaultdict

W = g.W
Fw = g.Fw
CAND = g.cand
REF = (g.LOW_MIN + g.LOW_MAX) / 2
adj = defaultdict(set)
for a, b, c in Fw:
    adj[int(a)].update([int(b), int(c)])
    adj[int(b)].update([int(a), int(c)])
    adj[int(c)].update([int(a), int(b)])


def signed(a, b, p):
    dy = b[0] - a[0]
    dz = b[1] - a[1]
    L = max(np.hypot(dy, dz), 1e-6)
    return (dy * (p[1] - a[1]) - dz * (p[0] - a[0])) / L


def source_edges(plane):
    x0 = plane + 1.3e-6
    P = W[CAND]
    d = P[:, :, 0] - x0
    out = {}
    for t in range(len(CAND)):
        for i in range(3):
            j = (i + 1) % 3
            if (d[t, i] < 0) == (d[t, j] < 0):
                continue
            s = d[t, i] / (d[t, i] - d[t, j])
            q = P[t, i] + s * (P[t, j] - P[t, i])
            key = (round(q[1] * 1e6), round(q[2] * 1e6))
            a, b = int(CAND[t, i]), int(CAND[t, j])
            if key not in out:
                out[key] = (min(a, b), max(a, b))
    return out


sa, sb = set(), set()
for x, old_sep, best, nch, bnd in g.rows:
    if best is None:
        continue
    dist, ci, cj, pi, pj, arc = best
    a, b = pi, pj
    if signed(a, b, (REF[1], REF[2])) > 0:
        a, b = b, a
    edges = source_edges(x)
    for v in edges[(round(a[0] * 1e6), round(a[1] * 1e6))]:
        sa.add(v)
    for v in edges[(round(b[0] * 1e6), round(b[1] * 1e6))]:
        sb.add(v)


def test(name, box):
    x0, x1, y0, y1, z0, z1 = box
    def ok(v):
        p = W[v]
        return x0 < p[0] < x1 and y0 < p[1] < y1 and z0 < p[2] < z1
    seen = set(v for v in sa if ok(v))
    q = deque(seen)
    hit = None
    while q:
        v = q.popleft()
        if v in sb:
            hit = v
            break
        for n in adj[v]:
            if n not in seen and ok(n):
                seen.add(n)
                q.append(n)
    print("%-46s reachable=%s visited=%d" % (name, hit is not None, len(seen)))
    return hit


WI = g.WIN_Y
WZ = g.WIN_Z
GL, GR = -0.0706, 0.0814
INF = 10.0
test("slab [GL,GR] full", (GL, GR, -INF, INF, -INF, INF))
test("slab [GL,GR] y<=-0.2969 (lip window rear)", (GL, GR, -INF, WI[1], -INF, INF))
test("slab [GL,GR] y<=-0.2969 z in lip window", (GL, GR, -INF, WI[1], WZ[0], WZ[1]))
test("slab [GL,GR] y<=-0.20", (GL, GR, -INF, -0.20, -INF, INF))
test("slab [GL,GR] y<=-0.16", (GL, GR, -INF, -0.16, -INF, INF))
test("slab [GL,GR] y<=-0.15", (GL, GR, -INF, -0.15, -INF, INF))
test("slab [GL,+0.070] full", (GL, 0.070, -INF, INF, -INF, INF))
test("slab [GL,+0.072] full", (GL, 0.072, -INF, INF, -INF, INF))
test("slab [GL,+0.074] full", (GL, 0.074, -INF, INF, -INF, INF))
test("slab [GL,+0.076] full", (GL, 0.076, -INF, INF, -INF, INF))
test("slab [GL,+0.078] full", (GL, 0.078, -INF, INF, -INF, INF))
test("slab [-0.072,GR] full", (-0.072, GR, -INF, INF, -INF, INF))
test("slab [-0.074,GR] full", (-0.074, GR, -INF, INF, -INF, INF))
test("slab [-0.076,GR] full", (-0.076, GR, -INF, INF, -INF, INF))
