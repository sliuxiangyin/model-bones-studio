"""Find where the upper and lower lip sheets actually connect (full slab, no window)."""
import sys
sys.path.insert(0, r"D:\code\model-bones-studio\assets\characters")
import face_gap_rule_probe as g
import numpy as np
from collections import deque, defaultdict

W = g.W
Fw = g.Fw
adj = defaultdict(set)
for a, b, c in Fw:
    adj[int(a)].update([int(b), int(c)])
    adj[int(b)].update([int(a), int(c)])
    adj[int(c)].update([int(a), int(b)])

REF = (g.LOW_MIN + g.LOW_MAX) / 2


def signed(a, b, p):
    dy = b[0] - a[0]
    dz = b[1] - a[1]
    L = max(np.hypot(dy, dz), 1e-6)
    return (dy * (p[1] - a[1]) - dz * (p[0] - a[0])) / L


def nearest(pt):
    return int(((W - np.array(pt)) ** 2).sum(axis=1).argmin())


seeds_a = set()
seeds_b = set()
for x, old_sep, best, nch, bnd in g.rows:
    if best is None:
        continue
    dist, ci, cj, pi, pj, arc = best
    a, b = pi, pj
    if signed(a, b, (REF[1], REF[2])) > 0:
        a, b = b, a
    seeds_a.add(nearest([x, a[0], a[1]]))
    seeds_b.add(nearest([x, b[0], b[1]]))

print("seeds head", len(seeds_a), "jaw", len(seeds_b), "overlap", len(seeds_a & seeds_b))
print("head seed x range", W[list(seeds_a)][:, 0].min(), W[list(seeds_a)][:, 0].max())
print("jaw seed x range", W[list(seeds_b)][:, 0].min(), W[list(seeds_b)][:, 0].max())


def bfs_path(xlow, xhigh):
    seen = set(seeds_a)
    parent = {v: None for v in seeds_a}
    q = deque(seeds_a)
    while q:
        v = q.popleft()
        if v in seeds_b:
            path = []
            cur = v
            while cur is not None:
                path.append(cur)
                cur = parent[cur]
            return path
        for n in adj[v]:
            if n in seen:
                continue
            p = W[n]
            if not (xlow <= p[0] <= xhigh):
                continue
            seen.add(n)
            parent[n] = v
            q.append(n)
    return None


for low, high in ((-0.0706, 0.0814), (-0.0706, 0.0335), (-0.0226, 0.0814)):
    path = bfs_path(low, high)
    if path is None:
        print("slab [%.4f, %.4f]: disconnected" % (low, high))
        continue
    P = W[path]
    print("slab [%.4f, %.4f]: path n=%d x[%.4f,%.4f] y[%.4f,%.4f] z[%.4f,%.4f]" % (
        low, high, len(path), P[:, 0].min(), P[:, 0].max(), P[:, 1].min(), P[:, 1].max(), P[:, 2].min(), P[:, 2].max()))
    # 打印路径上 x 最大/最小的 12 个点，以及路径中点
    order = np.argsort(P[:, 0])
    print("  low-x pts:", "; ".join("(%.3f,%.3f,%.3f)" % tuple(P[i]) for i in order[:6]))
    print("  high-x pts:", "; ".join("(%.3f,%.3f,%.3f)" % tuple(P[i]) for i in order[-6:]))
    print("  mid pts:", "; ".join("(%.3f,%.3f,%.3f)" % tuple(P[i]) for i in list(range(0, len(P), max(1, len(P) // 8)))))
