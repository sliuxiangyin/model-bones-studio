"""Distance-based two-source partition inside the gap slab (two independent BFS)."""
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
EA, EB = [], []
for x, old_sep, best, nch, bnd in g.rows:
    if best is None:
        continue
    dist, ci, cj, pi, pj, arc = best
    a, b = pi, pj
    if signed(a, b, (REF[1], REF[2])) > 0:
        a, b = b, a
    EA.append((x, a)); EB.append((x, b))
    edges = source_edges(x)
    for v in edges[(round(a[0] * 1e6), round(a[1] * 1e6))]:
        sa.add(v)
    for v in edges[(round(b[0] * 1e6), round(b[1] * 1e6))]:
        sb.add(v)
xs = [e[0] for e in EA]
LOW, HIGH = -0.0706, 0.0814
inside = lambda v: LOW < W[v][0] < HIGH


def bfs(seeds):
    dist = {}
    q = deque()
    for v in seeds:
        if inside(v):
            dist[v] = 0
            q.append(v)
    while q:
        v = q.popleft()
        dv = dist[v] + 1
        for n in adj[v]:
            if n not in dist and inside(n):
                dist[n] = dv
                q.append(n)
    return dist


dh = bfs(sa)
dj = bfs(sb)
slab = [v for v in range(len(W)) if inside(v)]
tie = [v for v in slab if v in dh and v in dj and dh[v] == dj[v]]
head = [v for v in slab if v in dh and (v not in dj or dh[v] < dj[v])]
jaw = [v for v in slab if v in dj and (v not in dh or dj[v] < dh[v])]
neither = [v for v in slab if v not in dh and v not in dj]
print("slab", len(slab), "head", len(head), "jaw", len(jaw), "tie", len(tie), "neither", len(neither))
if tie:
    T = W[tie]
    print("  tie bbox x[%.4f,%.4f] y[%.4f,%.4f] z[%.4f,%.4f]" % (
        T[:, 0].min(), T[:, 0].max(), T[:, 1].min(), T[:, 1].max(), T[:, 2].min(), T[:, 2].max()))

FRONT_LIMIT = g.LOW_MIN[1] + (g.LOW_MAX[1] - g.LOW_MIN[1]) * 1.2
lip_rear = max(max(a[0], b[0]) for (_, a), (_, b) in zip(EA, EB))
print("lip_rear_y %.4f front_limit %.4f" % (lip_rear, FRONT_LIMIT))


def geom_label(p):
    x = min(max(p[0], xs[0]), xs[-1])
    i = 0
    while i + 2 < len(xs) and xs[i + 1] < x:
        i += 1
    x0, x1 = xs[i], xs[i + 1]
    t = float(np.clip((x - x0) / max(x1 - x0, 1e-9), 0, 1))
    a = (EA[i][1][0] + (EA[i + 1][1][0] - EA[i][1][0]) * t, EA[i][1][1] + (EA[i + 1][1][1] - EA[i][1][1]) * t)
    b = (EB[i][1][0] + (EB[i + 1][1][0] - EB[i][1][0]) * t, EB[i][1][1] + (EB[i + 1][1][1] - EB[i][1][1]) * t)
    s = signed(a, b, (p[1], p[2]))
    if abs(s) < 0.002:
        da = (p[1] - a[0]) ** 2 + (p[2] - a[1]) ** 2
        db = (p[1] - b[0]) ** 2 + (p[2] - b[1]) ** 2
        return 1 if db < da else 0
    return 1 if s < 0 else 0


def race(v):
    if v in dh and v in dj:
        if dh[v] < dj[v]:
            return 0
        if dj[v] < dh[v]:
            return 1
        return 2
    if v in dh:
        return 0
    if v in dj:
        return 1
    return 2


rule = [v for v in slab if W[v][1] < FRONT_LIMIT and W[v][1] <= FRONT_LIMIT]
mism = [(v, geom_label(W[v]), race(v)) for v in rule if race(v) != 2 and geom_label(W[v]) != race(v)]
print("rule region", len(rule), "mismatch", len(mism),
      "jaw->head", sum(1 for _, gg, l in mism if gg == 1 and l == 0),
      "head->jaw", sum(1 for _, gg, l in mism if gg == 0 and l == 1))
# boundary jumps: edge crossing the slab boundary where race label != outside geometric label
jumps = 0
for a, b, c in Fw:
    for u, v in ((int(a), int(b)), (int(b), int(c)), (int(c), int(a))):
        iu, iv = inside(u), inside(v)
        if iu == iv:
            continue
        vi, vo = (u, v) if iu else (v, u)
        if vi in tie:
            continue
        lr = race(vi)
        if lr != 2 and lr != geom_label(W[vo]):
            jumps += 1
print("boundary jumps (race inside vs geometric outside):", jumps)
jumps_rule = 0
for a, b, c in Fw:
    for u, v in ((int(a), int(b)), (int(b), int(c)), (int(c), int(a))):
        iu, iv = inside(u), inside(v)
        if iu == iv:
            continue
        vi, vo = (u, v) if iu else (v, u)
        if vi in tie:
            continue
        lr = race(vi)
        if lr != 2 and lr != geom_label(W[vo]) and W[vo][1] < FRONT_LIMIT and W[vi][1] < FRONT_LIMIT:
            jumps_rule += 1
print("boundary jumps in rule region (y<front_limit both ends):", jumps_rule)
tierule = [v for v in tie if W[v][1] < FRONT_LIMIT]
print("ties in rule region:", len(tierule))
allm = [(v, geom_label(W[v]), race(v)) for v in slab if race(v) != 2 and geom_label(W[v]) != race(v)]
print("slab-wide mismatches:", len(allm))
for name, cond in (
        ("lip zone y<=lip_rear+0.01", lambda y: y <= lip_rear + 0.01),
        ("inner wall lip_rear+0.01<y<front_limit", lambda y: lip_rear + 0.01 < y < FRONT_LIMIT),
        ("y>=front_limit (outside rule)", lambda y: y >= FRONT_LIMIT)):
    sub = [(v, gg, l) for v, gg, l in allm if cond(W[v][1])]
    print("  %s: %d (jaw->head %d, head->jaw %d)" % (
        name, len(sub), sum(1 for _, gg, l in sub if gg == 1 and l == 0),
        sum(1 for _, gg, l in sub if gg == 0 and l == 1)))
if tie:
    print("tie verts:")
    for v in tie[:40]:
        Pp = W[v]
        print("  (%.3f, %.3f, %.3f)" % (Pp[0], Pp[1], Pp[2]))
if mism:
    M = W[[v for v, _, _ in mism]]
    print("  mismatch bbox x[%.4f,%.4f] y[%.4f,%.4f] z[%.4f,%.4f]" % (
        M[:, 0].min(), M[:, 0].max(), M[:, 1].min(), M[:, 1].max(), M[:, 2].min(), M[:, 2].max()))
    # split by depth: lip zone y <= -0.33 vs inner wall y > -0.33
    for name, cond in (("lip zone (y<=-0.33)", lambda y: y <= -0.33), ("inner wall (y>-0.33)", lambda y: y > -0.33)):
        sub = [(v, gg, l) for v, gg, l in mism if cond(W[v][1])]
        print("  %s: %d (jaw->head %d, head->jaw %d)" % (
            name, len(sub), sum(1 for _, gg, l in sub if gg == 1 and l == 0),
            sum(1 for _, gg, l in sub if gg == 0 and l == 1)))
    for v, gg, l in mism[:10]:
        p = W[v]
        print("    (%.3f, %.3f, %.3f) geom=%d race=%d" % (p[0], p[1], p[2], gg, l))
