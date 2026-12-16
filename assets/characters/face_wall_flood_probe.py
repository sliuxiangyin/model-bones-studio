"""Replicate the Rust flood exactly: seeds from slice-point source edges, slab cut at gap ends."""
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


seeds_a = []
seeds_b = []
for x, old_sep, best, nch, bnd in g.rows:
    if best is None:
        continue
    dist, ci, cj, pi, pj, arc = best
    a, b = pi, pj
    if signed(a, b, (REF[1], REF[2])) > 0:
        a, b = b, a
    edges = source_edges(x)
    ea = edges.get((round(a[0] * 1e6), round(a[1] * 1e6)))
    eb = edges.get((round(b[0] * 1e6), round(b[1] * 1e6)))
    if ea is None or eb is None:
        print("missing source edge at x=%.4f ea=%s eb=%s" % (x, ea, eb))
        continue
    seeds_a.append(ea)
    seeds_b.append(eb)

print("slices seeded:", len(seeds_a), len(seeds_b))
sa = sorted({v for e in seeds_a for v in e})
sb = sorted({v for e in seeds_b for v in e})
print("seed verts head", len(sa), "jaw", len(sb), "overlap", len(set(sa) & set(sb)))
print("seed head x range %.4f..%.4f  jaw x range %.4f..%.4f" % (
    W[sa][:, 0].min(), W[sa][:, 0].max(), W[sb][:, 0].min(), W[sb][:, 0].max()))


def flood(xlow, xhigh):
    sheet = {}
    conflict = set()
    q = deque()
    for label, seeds in ((0, sa), (1, sb)):
        for v in seeds:
            p = W[v]
            if not (xlow < p[0] < xhigh):
                continue
            if v not in sheet:
                sheet[v] = label
                q.append(v)
            elif sheet[v] != label:
                conflict.add(v)
    while q:
        v = q.popleft()
        label = sheet[v]
        for n in adj[v]:
            if not (xlow < W[n][0] < xhigh):
                continue
            if n not in sheet:
                sheet[n] = label
                q.append(n)
            elif sheet[n] != label:
                conflict.add(n)
    return sheet, conflict


for low, high in ((-0.0706, 0.0814), (-0.0706, 0.0335), (-0.0226, 0.0814), (-0.0226, 0.0334)):
    sheet, conflict = flood(low, high)
    cnt = [sum(1 for v, l in sheet.items() if l == 0), sum(1 for v, l in sheet.items() if l == 1)]
    msg = "slab [%.4f, %.4f]: head %d jaw %d conflict %d" % (low, high, cnt[0], cnt[1], len(conflict))
    if conflict:
        C = W[sorted(conflict)]
        msg += "  conflict x[%.4f,%.4f] y[%.4f,%.4f] z[%.4f,%.4f]" % (
            C[:, 0].min(), C[:, 0].max(), C[:, 1].min(), C[:, 1].max(), C[:, 2].min(), C[:, 2].max())
    print(msg)

# ---- shortest path between the two seed sets inside the gap slab ----
def bfs_path(xlow, xhigh):
    seen = set(sa)
    parent = {v: None for v in sa if xlow < W[v][0] < xhigh}
    q = deque(parent.keys())
    seen = set(parent.keys())
    target = None
    while q:
        v = q.popleft()
        if v in sb:
            target = v
            break
        for n in adj[v]:
            if n in seen:
                continue
            if not (xlow < W[n][0] < xhigh):
                continue
            seen.add(n)
            parent[n] = v
            q.append(n)
    if target is None:
        return None
    path = []
    cur = target
    while cur is not None:
        path.append(cur)
        cur = parent[cur]
    return path[::-1]

path = bfs_path(-0.0706, 0.0814)
P = W[path]
print("PATH n=%d bbox x[%.4f,%.4f] y[%.4f,%.4f] z[%.4f,%.4f]" % (
    len(path), P[:, 0].min(), P[:, 0].max(), P[:, 1].min(), P[:, 1].max(), P[:, 2].min(), P[:, 2].max()))
# print condensed path: every 1/24th plus extremes
idx = sorted(set(list(range(0, len(path), max(1, len(path) // 24))) + [len(path) - 1]))
for i in idx:
    print("  [%3d] %s" % (i, "(%.4f, %.4f, %.4f)" % tuple(P[i])))
