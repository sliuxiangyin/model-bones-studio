"""Anchor-walk lip gap rule, validated against the shipped fold rule.

Chain points are de-duplicated; the fold is the first turning point of the walk
(sign flip of the non-zero z deltas), which survives plateaus.
"""
import json, struct
from collections import defaultdict
from pathlib import Path
import numpy as np

GLB = Path(r"D:\code\model-bones-studio\assets\characters\nren-12_preview.glb")
BODY = "3d人物头部模型"
TOL = 1e-6


def read_glb(path):
    with open(path, "rb") as fh:
        fh.read(12); doc = bin_data = None
        while True:
            head = fh.read(8)
            if len(head) < 8: break
            clen, ctype = struct.unpack("<II", head)
            data = fh.read(clen)
            if ctype == 0x4E4F534A: doc = json.loads(data.decode("utf-8"))
            elif ctype == 0x004E4942: bin_data = data
    return doc, bin_data


DOC, BIN = read_glb(GLB)
ACC, MESH, NODE = DOC["accessors"], DOC["meshes"], DOC["nodes"]


def rf(a):
    bv = DOC["bufferViews"][a["bufferView"]]
    off = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
    nc = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}[a["type"]]
    dt = {5126: "<f4", 5125: "<u4", 5123: "<u2", 5121: "<u1"}[a["componentType"]]
    return np.frombuffer(BIN, dtype=dt, count=a["count"] * nc, offset=off).astype(np.float64).reshape(a["count"], nc)


def ri(a):
    bv = DOC["bufferViews"][a["bufferView"]]
    off = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
    dt = {5125: "<u4", 5123: "<u2", 5121: "<u1"}[a["componentType"]]
    return np.frombuffer(BIN, dtype=dt, count=a["count"], offset=off).astype(np.int64)


def mat(n):
    if "matrix" in n: return np.array(n["matrix"], dtype=np.float64).reshape(4, 4).T
    t = n.get("translation", [0, 0, 0]); r = n.get("rotation", [0, 0, 0, 1]); s = n.get("scale", [1, 1, 1])
    x, y, z, w = r
    R = np.array([[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
                  [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
                  [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]])
    M = np.eye(4); M[:3, :3] = R * np.array(s); M[:3, 3] = t
    return M


PARTS = {}
def walk(i, parent):
    n = NODE[i]; Wd = parent @ mat(n)
    if "mesh" in n: PARTS.setdefault(n.get("name", "?"), []).append((n["mesh"], Wd))
    for c in n.get("children", []): walk(c, Wd)
for r0 in DOC["scenes"][DOC.get("scene", 0)]["nodes"]: walk(r0, np.eye(4))


def get(name, pi=0):
    mi, Wd = PARTS[name][0]
    pr = MESH[mi]["primitives"][pi]
    P = rf(ACC[pr["attributes"]["POSITION"]])
    Pw = (Wd[:3, :3] @ P.T).T + Wd[:3, 3]
    Vv = np.stack([Pw[:, 0], -Pw[:, 2], Pw[:, 1]], axis=1)
    Ff = ri(ACC[pr["indices"]]).reshape(-1, 3) if "indices" in pr else None
    return Vv, Ff


def weld(Vv, Ff, tol=1e-5):
    key = {}; remap = np.empty(len(Vv), dtype=np.int64)
    for i in range(len(Vv)):
        k = (round(Vv[i, 0] / tol), round(Vv[i, 1] / tol), round(Vv[i, 2] / tol))
        remap[i] = key.setdefault(k, len(key))
    Ww = np.zeros((len(key), 3))
    for i in range(len(Vv)): Ww[remap[i]] = Vv[i]
    Fw = remap[Ff]
    Fw = Fw[(Fw[:, 0] != Fw[:, 1]) & (Fw[:, 1] != Fw[:, 2]) & (Fw[:, 0] != Fw[:, 2])]
    return Ww, Fw


V, F = get(BODY, 0)
W, Fw = weld(V, F)
LOW, _ = get("下牙齿", 0)
LOW_MIN, LOW_MAX = LOW.min(axis=0), LOW.max(axis=0)
WIN_Y = (LOW_MIN[1] - 0.068, LOW_MIN[1] + 0.045)
WIN_Z = (LOW_MAX[2] - 0.041, LOW_MAX[2] + 0.004)

ec = defaultdict(int)
for a, b, c in Fw:
    for u, v in ((a, b), (b, c), (c, a)):
        ec[(min(u, v), max(u, v))] += 1
bedges = {e for e, n in ec.items() if n == 1}

margin = 0.03
cand = np.array([t for t in Fw if any(
    (LOW_MIN[0] - margin <= W[i, 0] <= LOW_MAX[0] + margin)
    and (WIN_Y[0] - margin <= W[i, 1] <= WIN_Y[1] + margin)
    and (WIN_Z[0] - margin <= W[i, 2] <= WIN_Z[1] + margin) for i in t)])


def slice_graph(x0):
    P = W[cand]
    d = P[:, :, 0] - x0
    pts = []; tri_of = []; onb = []
    for i in range(3):
        j = (i + 1) % 3
        cross = (d[:, i] < 0) != (d[:, j] < 0)
        t = np.where(cross, d[:, i] / np.where(cross, d[:, i] - d[:, j], 1.0), 0.0)
        q = P[:, i, :] + t[:, None] * (P[:, j, :] - P[:, i, :])
        idx = np.nonzero(cross)[0]
        pts.append(np.stack([q[idx, 1], q[idx, 2]], axis=1)); tri_of.append(idx)
        ea = cand[idx, i]; eb = cand[idx, j]
        onb.append([(min(int(a), int(b)), max(int(a), int(b))) in bedges for a, b in zip(ea, eb)])
    pts = np.concatenate(pts, axis=0); tri_of = np.concatenate(tri_of, axis=0)
    onb = np.concatenate(onb, axis=0)
    key = {}; kid = np.empty(len(pts), dtype=np.int64)
    for i in range(len(pts)):
        k = (round(pts[i, 0] * 1e6), round(pts[i, 1] * 1e6))
        kid[i] = key.setdefault(k, len(key))
    uniq = np.zeros((len(key), 2)); bflag = np.zeros(len(key), dtype=bool)
    for i in range(len(pts)):
        uniq[kid[i]] = pts[i]
        bflag[kid[i]] = bflag[kid[i]] or onb[i]
    nb = defaultdict(set)
    for t in np.unique(tri_of):
        ids = kid[tri_of == t]
        for a in ids:
            for b in ids:
                if a != b: nb[int(a)].add(int(b))
    return uniq, nb, bflag


def in_window(p):
    return WIN_Y[0] < p[0] < WIN_Y[1] and WIN_Z[0] < p[1] < WIN_Z[1]


def build_chains(pts, nb):
    seen = set(); chains = []
    for i in range(len(pts)):
        if i in seen: continue
        comp = []; stack = [i]; seen.add(i)
        while stack:
            v = stack.pop(); comp.append(v)
            for n in nb[v]:
                if n not in seen:
                    seen.add(n); stack.append(n)
        cset = set(comp)
        ends = [v for v in comp if len([n for n in nb[v] if n in cset]) == 1]
        start = ends[0] if ends else comp[0]
        order = [start]; visited = {start}; cur = start
        while True:
            nxts = [n for n in nb[cur] if n not in visited and n in cset]
            if not nxts: break
            cur = nxts[0]; order.append(cur); visited.add(cur)
        dedup = [order[0]]
        for idx in order[1:]:
            p, q = pts[idx], pts[dedup[-1]]
            if abs(p[0] - q[0]) > TOL or abs(p[1] - q[1]) > TOL:
                dedup.append(idx)
        chains.append(dedup)
    return chains


def turning_point(order, pts, start, step):
    prev = 0; k = start
    while 0 <= k + step < len(order):
        b = pts[order[k]]; c = pts[order[k + step]]
        if not in_window(b): return None, None
        dz = c[1] - b[1]
        if abs(dz) > TOL:
            s = 1 if dz > 0 else -1
            if prev != 0 and s != prev:
                return k, b
            prev = s
        k += step
    return None, None


def next_turn_arc(order, pts, start, step):
    prev = 0; k = start; arc = 0.0
    while 0 <= k + step < len(order):
        b = pts[order[k]]; c = pts[order[k + step]]
        arc += float(np.hypot(c[0] - b[0], c[1] - b[1]))
        if not in_window(b): return None
        dz = c[1] - b[1]
        if abs(dz) > TOL:
            s = 1 if dz > 0 else -1
            if prev != 0 and s != prev:
                return arc
            prev = s
        k += step
    return None


def seg_cross(p1, p2, p3, p4):
    def o(a, b, c):
        return (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    d1 = o(p1, p2, p3); d2 = o(p1, p2, p4); d3 = o(p3, p4, p1); d4 = o(p3, p4, p2)
    return (d1 * d2 < 0) and (d3 * d4 < 0)


rows = []
plane = LOW_MIN[0]
while plane <= LOW_MAX[0]:
    pts, nb, bflag = slice_graph(plane + 1.3e-6)
    chains = build_chains(pts, nb)
    old_u = old_l = None
    for i in range(len(pts)):
        if not in_window(pts[i]): continue
        links = nb[i]
        if len(links) < 2: continue
        zs = [pts[o][1] for o in links]; z = pts[i][1]; y = pts[i][0]
        if z <= min(zs) and z < max(zs) and (old_u is None or y < old_u[0]): old_u = (y, z)
        if z >= max(zs) and z > min(zs) and (old_l is None or y < old_l[0]): old_l = (y, z)
    old_sep = float(np.hypot(old_u[0] - old_l[0], old_u[1] - old_l[1])) if old_u and old_l else None
    info = []
    for ci, order in enumerate(chains):
        win = [k for k, idx in enumerate(order) if in_window(pts[idx])]
        if not win: continue
        anchor = min(win, key=lambda k: pts[order[k]][0])
        found = []
        for step in (1, -1):
            k, p = turning_point(order, pts, anchor, step)
            if k is not None:
                found.append((k, p, next_turn_arc(order, pts, k, step)))
        if found:
            info.append((pts[order[anchor]][0], ci, order, found))
    info.sort(key=lambda t: t[0])
    best = None
    if len(info) >= 2:
        (_, ci, order_i, cand_i), (_, cj, order_j, cand_j) = info[0], info[1]
        for ki, pi, ai in cand_i:
            for kj, pj, aj in cand_j:
                dist = float(np.hypot(pi[0] - pj[0], pi[1] - pj[1]))
                if best is None or dist < best[0]:
                    arcs = [x for x in (ai, aj) if x is not None]
                    best = (dist, ci, cj, pi, pj, min(arcs) if arcs else None)
    elif len(info) == 1:
        _, ci, order, cand_one = info[0]
        if len(cand_one) >= 2:
            (k1, p1, a1), (k2, p2, a2) = cand_one[0], cand_one[1]
            lo, hi = sorted((k1, k2))
            path = sum(float(np.hypot(pts[order[t]][0] - pts[order[t + 1]][0],
                                      pts[order[t]][1] - pts[order[t + 1]][1])) for t in range(lo, hi))
            dist = float(np.hypot(p1[0] - p2[0], p1[1] - p2[1]))
            if path >= 2.0 * dist:
                arcs = [x for x in (a1, a2) if x is not None]
                best = (dist, ci, ci, p1, p2, min(arcs) if arcs else None)
    bnd = any(bflag[idx] and in_window(pts[idx]) for order in chains for idx in order)
    rows.append((plane, old_sep, best, len(chains), bnd))
    plane += 0.004

print("x        old_sep   new_sep   same_chain  chains  boundary  2nd_fold_arc")
for x, old_sep, best, nch, bnd in rows:
    if best is None:
        print("%+.3f   %-9s  %-9s  %-11s  %-6d  %-8s  -" % (x, "%.4f" % old_sep if old_sep else "-", "none", "-", nch, bnd))
    else:
        dist, ci, cj, pi, pj, arc = best
        print("%+.3f   %-9s  %-9s  %-11s  %-6d  %-8s  %s" % (
            x, "%.4f" % old_sep if old_sep else "-", "%.4f" % dist,
            "yes" if ci == cj else "no", nch, bnd, "%.4f" % arc if arc else "-"))

new_xs = [x for x, _, b, _, _ in rows if b is not None]
old_xs = [x for x, o, _, _, _ in rows if o is not None]
print("old rule x range: [%+.4f, %+.4f] slices=%d" % (min(old_xs), max(old_xs), len(old_xs)))
print("new rule x range: [%+.4f, %+.4f] slices=%d" % (min(new_xs), max(new_xs), len(new_xs)))
agree = sum(1 for _, o, b, _, _ in rows if o is not None and b is not None and abs(o - b[0]) < 5e-4)
print("slices where old and new agree within 5e-4: %d" % agree)
print("same-chain slices: %d" % sum(1 for _, _, b, _, _ in rows if b is not None and b[1] == b[2]))
print("slices with a boundary edge in the window: %d" % sum(1 for r in rows if r[4]))
seps = [b[0] for _, _, b, _, _ in rows if b is not None]
print("new gap separation: min %.4f max %.4f" % (min(seps), max(seps)))
