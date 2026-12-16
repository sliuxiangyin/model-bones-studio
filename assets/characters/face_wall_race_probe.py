"""Multi-source race flood from the two lip edges inside the gap slab."""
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


sa, sb = [], []
for x, old_sep, best, nch, bnd in g.rows:
    if best is None:
        continue
    dist, ci, cj, pi, pj, arc = best
    a, b = pi, pj
    if signed(a, b, (REF[1], REF[2])) > 0:
        a, b = b, a
    edges = source_edges(x)
    sa.append(edges[(round(a[0] * 1e6), round(a[1] * 1e6))])
    sb.append(edges[(round(b[0] * 1e6), round(b[1] * 1e6))])

S_A = {v for e in sa for v in e}
S_B = {v for e in sb for v in e}

LOW, HIGH = -0.0706, 0.0814


def inside(v):
    return LOW < W[v][0] < HIGH


label = {}
tie = set()
q = deque()
for v in sorted(S_A):
    if inside(v):
        label[v] = 0
        q.append(v)
for v in sorted(S_B):
    if inside(v):
        if v in label and label[v] != 1:
            tie.add(v)
        else:
            label[v] = 1
            q.append(v)

front = set()
while q:
    v = q.popleft()
    lv = label[v]
    for n in adj[v]:
        if not inside(n):
            continue
        if n not in label:
            label[n] = lv
            q.append(n)
        elif label[n] != lv:
            front.add(n)
            front.add(v)

inside_verts = [v for v in range(len(W)) if inside(v)]
c0 = sum(1 for v in inside_verts if label.get(v) == 0)
c1 = sum(1 for v in inside_verts if label.get(v) == 1)
un = sum(1 for v in inside_verts if v not in label)
print("inside slab verts", len(inside_verts), "head", c0, "jaw", c1, "unassigned", un, "seed ties", len(tie))
F = W[sorted(front)]
print("front verts", len(front), "bbox x[%.4f,%.4f] y[%.4f,%.4f] z[%.4f,%.4f]" % (
    F[:, 0].min(), F[:, 0].max(), F[:, 1].min(), F[:, 1].max(), F[:, 2].min(), F[:, 2].max()))

# geometric label for comparison
xs = [r[0] for r in g.rows if r[2] is not None]
EA = []
EB = []
for x, old_sep, best, nch, bnd in g.rows:
    if best is None:
        continue
    dist, ci, cj, pi, pj, arc = best
    a, b = pi, pj
    if signed(a, b, (REF[1], REF[2])) > 0:
        a, b = b, a
    EA.append((x, a))
    EB.append((x, b))


def geom_label(p):
    x = min(max(p[0], xs[0]), xs[-1])
    i = 0
    while i + 2 < len(xs) and xs[i + 1] < x:
        i += 1
    x0, x1 = xs[i], xs[i + 1]
    t = np.clip((x - x0) / max(x1 - x0, 1e-9), 0, 1)
    a = (EA[i][1][0] + (EA[i + 1][1][0] - EA[i][1][0]) * t, EA[i][1][1] + (EA[i + 1][1][1] - EA[i][1][1]) * t)
    b = (EB[i][1][0] + (EB[i + 1][1][0] - EB[i][1][0]) * t, EB[i][1][1] + (EB[i + 1][1][1] - EB[i][1][1]) * t)
    return 1 if signed(a, b, (p[1], p[2])) < 0 else 0


mism = [v for v in inside_verts if v in label and geom_label(W[v]) != label[v]]
print("vs geometric mismatches:", len(mism), " (geom jaw->race head: %d, geom head->race jaw: %d)" % (
    sum(1 for v in mism if geom_label(W[v]) == 1 and label[v] == 0),
    sum(1 for v in mism if geom_label(W[v]) == 0 and label[v] == 1)))
if mism:
    M = W[mism]
    print("  mismatch bbox x[%.4f,%.4f] y[%.4f,%.4f] z[%.4f,%.4f]" % (
        M[:, 0].min(), M[:, 0].max(), M[:, 1].min(), M[:, 1].max(), M[:, 2].min(), M[:, 2].max()))
# front sample
if len(front):
    for i in np.linspace(0, len(F) - 1, 12).astype(int):
        print("  front (%.4f, %.4f, %.4f)" % tuple(F[i]))

# ---- mismatch analysis restricted to the region the weight rule actually uses ----
FRONT_LIMIT = g.LOW_MIN[1] + (g.LOW_MAX[1] - g.LOW_MIN[1]) * 1.2
print("front_limit", FRONT_LIMIT)
sel = [v for v in inside_verts if W[v][1] < FRONT_LIMIT]
print("slab verts with y < front_limit:", len(sel))
mm = [v for v in sel if v in label and geom_label(W[v]) != label[v]]
print("mismatches in rule region:", len(mm))
for v in mm[:60]:
    print("  (%.3f, %3f, %.3f) geom=%d race=%d" % (W[v][0], W[v][1], W[v][2], geom_label(W[v]), label[v]))
if mm:
    M = W[mm]
    print("  bbox x[%.4f,%.4f] y[%.4f,%.4f] z[%.4f,%.4f]" % (
        M[:,0].min(), M[:,0].max(), M[:,1].min(), M[:,1].max(), M[:,2].min(), M[:,2].max()))
