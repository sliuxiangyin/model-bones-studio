"""Welded topology audit: mouth opening + eyelid skin.

The GLB splits vertices on UV seams / hard edges, so a naive boundary-edge
count on the index buffer is meaningless (10k+ fake boundary edges). This
weld-by-position first, then reports real topology.
"""
import json, struct
from collections import defaultdict, deque
from pathlib import Path
import numpy as np

GLB = Path(r"D:\code\model-bones-studio\assets\characters\nren-12_preview.glb")
BODY = "3d人物头部模型"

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
    nc = {"SCALAR":1,"VEC2":2,"VEC3":3,"VEC4":4}[a["type"]]
    dt = {5126:"<f4",5125:"<u4",5123:"<u2",5121:"<u1"}[a["componentType"]]
    return np.frombuffer(BIN, dtype=dt, count=a["count"]*nc, offset=off).astype(np.float64).reshape(a["count"], nc)

def ri(a):
    bv = DOC["bufferViews"][a["bufferView"]]
    off = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
    dt = {5125:"<u4",5123:"<u2",5121:"<u1"}[a["componentType"]]
    return np.frombuffer(BIN, dtype=dt, count=a["count"], offset=off).astype(np.int64)

def mat(n):
    if "matrix" in n: return np.array(n["matrix"], dtype=np.float64).reshape(4,4).T
    t = n.get("translation",[0,0,0]); r = n.get("rotation",[0,0,0,1]); s = n.get("scale",[1,1,1])
    x,y,z,w = r
    R = np.array([
        [1-2*(y*y+z*z), 2*(x*y-z*w),   2*(x*z+y*w)],
        [2*(x*y+z*w),   1-2*(x*x+z*z), 2*(y*z-x*w)],
        [2*(x*z-y*w),   2*(y*z+x*w),   1-2*(x*x+y*y)]])
    M = np.eye(4); M[:3,:3] = R*np.array(s); M[:3,3] = t
    return M

PARTS = {}
def walk(i, parent):
    n = NODE[i]; W = parent @ mat(n)
    if "mesh" in n: PARTS.setdefault(n.get("name","?"), []).append((n["mesh"], W))
    for c in n.get("children", []): walk(c, W)
for r0 in DOC["scenes"][DOC.get("scene",0)]["nodes"]: walk(r0, np.eye(4))

def get(name, pi=0):
    mi, W = PARTS[name][0]
    pr = MESH[mi]["primitives"][pi]
    P = rf(ACC[pr["attributes"]["POSITION"]])
    Pw = (W[:3,:3] @ P.T).T + W[:3,3]
    V = np.stack([Pw[:,0], -Pw[:,2], Pw[:,1]], axis=1)
    F = ri(ACC[pr["indices"]]).reshape(-1,3) if "indices" in pr else None
    return V, F

def weld(V, F, tol=1e-5):
    key = {}
    remap = np.empty(len(V), dtype=np.int64)
    for i in range(len(V)):
        k = (round(V[i,0]/tol), round(V[i,1]/tol), round(V[i,2]/tol))
        remap[i] = key.setdefault(k, len(key))
    W = np.zeros((len(key),3))
    for i in range(len(V)):
        W[remap[i]] = V[i]
    Fw = remap[F]
    Fw = Fw[(Fw[:,0]!=Fw[:,1]) & (Fw[:,1]!=Fw[:,2]) & (Fw[:,0]!=Fw[:,2])]
    return W, Fw, remap

def bbox(P):
    return f"x[{P[:,0].min():+.4f},{P[:,0].max():+.4f}] y[{P[:,1].min():+.4f},{P[:,1].max():+.4f}] z[{P[:,2].min():+.4f},{P[:,2].max():+.4f}]"

V, F = get(BODY, 0)
W, Fw, remap = weld(V, F)
print(f"head shell: raw verts={len(V)} tris={len(F)}  ->  welded verts={len(W)} tris={len(Fw)}")

# connected components (welded)
parent = list(range(len(W)))
def find(a):
    while parent[a] != a:
        parent[a] = parent[parent[a]]; a = parent[a]
    return a
for a,b,c in Fw:
    ra,rb,rc = find(a),find(b),find(c)
    parent[rb]=ra; parent[find(rc)]=ra
comp = defaultdict(list)
for i in range(len(W)): comp[find(i)].append(i)
comps = sorted(comp.values(), key=len, reverse=True)
print(f"\nconnected components (welded): {len(comps)}")
for i, c in enumerate(comps[:8]):
    P = W[c]
    print(f"   comp#{i}: {len(c):<6} verts  {bbox(P)}")

# boundary loops on the welded mesh
ec = defaultdict(int)
for a,b,c in Fw:
    for u,v in ((a,b),(b,c),(c,a)):
        ec[(min(u,v),max(u,v))] += 1
bedges = [e for e,n in ec.items() if n==1]
nonman = [e for e,n in ec.items() if n>2]
adj = defaultdict(list)
for a,b in bedges:
    adj[a].append(b); adj[b].append(a)
seen=set(); loops=[]
for s in sorted(adj):
    if s in seen: continue
    ring=[]; prev=s; cur=s
    while True:
        ring.append(cur); seen.add(cur)
        nxt=[x for x in adj[cur] if x!=prev and x not in seen]
        if not nxt: break
        prev,cur=cur,nxt[0]
    loops.append(ring)
loops.sort(key=len, reverse=True)
print(f"\nwelded boundary edges = {len(bedges)}   non-manifold edges = {len(nonman)}   loops = {len(loops)}")
for i, ring in enumerate(loops[:25]):
    P = W[ring]
    closed = "closed" if any(ring[0] in adj[x] for x in ring[1:]) else "open"
    print(f"   loop#{i}: {len(ring):<4} {closed:<6} {bbox(P)}")

print("\n--- mouth candidates (welded loops near the lip line) ---")
lower,_ = get("下牙齿"); upper,_ = get("上牙齿")
mouth_line = lower[:,2].max()
print(f"   lower teeth top z = {mouth_line:.4f}; upper teeth z[{upper[:,2].min():.4f},{upper[:,2].max():.4f}]")
for i, ring in enumerate(loops):
    P = W[ring]
    if abs(P[:,0].mean()) < 0.06 and P[:,1].mean() < -0.20 and P[:,2].min() < mouth_line+0.05 and P[:,2].max() > mouth_line-0.05:
        print(f"   MOUTH loop#{i}: n={len(ring)} {bbox(P)}")

print("\n--- eye hole rings (welded) ---")
for nm in ("左眼","右眼"):
    E,_ = get(nm); c=(E.min(axis=0)+E.max(axis=0))/2
    best=None
    for i, ring in enumerate(loops):
        P=W[ring]
        if P[:,0].min() < c[0] < P[:,0].max() and P[:,2].min() < c[2] < P[:,2].max():
            d=np.linalg.norm(P.mean(axis=0)-c)
            if best is None or d<best[0]: best=(d,i,ring)
    if best:
        d,i,ring = best
        P=W[ring]
        print(f"   {nm}: eye-hole loop#{i} n={len(ring)} {bbox(P)}")
        # geodesic-ish: how many shell rings of skin sit above the upper arc
        zmed = np.median(P[:,2])
        up = P[P[:,2] >= zmed]
        print(f"      upper arc: {len(up)} verts, z[{up[:,2].min():.4f},{up[:,2].max():.4f}]")
        dist = np.linalg.norm(P[:,None,:]-E[None,:,:],axis=2).min(axis=1)
        print(f"      hole edge -> eyeball surface distance: min={dist.min():.4f} mean={dist.mean():.4f} max={dist.max():.4f}")
        print(f"      eyeball radius ~{(E.max(axis=0)-E.min(axis=0)).max()/2:.4f}")

print("\n--- is the mouth an actual opening? ---")
# triangles of the welded mesh whose all 3 verts are inside the lip slit box
slit = (np.abs(W[:,0]) < 0.10) & (W[:,2] > mouth_line-0.03) & (W[:,2] < mouth_line+0.03) & (W[:,1] < -0.28)
inside = slit[Fw].all(axis=1)
print(f"   shell verts inside the lip-slit box: {int(slit.sum())}; triangles fully inside: {int(inside.sum())}")
if inside.any():
    P = W[Fw[inside]].reshape(-1,3)
    print(f"   those triangles span y[{P[:,1].min():+.4f},{P[:,1].max():+.4f}] z[{P[:,2].min():+.4f},{P[:,2].max():+.4f}]")

# depth profile along the face midline at the lip line: is there a cavity behind the lips?
print("\n   midline (|x|<0.02) profile near the lip line:")
for z in np.arange(mouth_line-0.06, mouth_line+0.061, 0.02):
    m = (np.abs(W[:,0]) < 0.02) & (np.abs(W[:,2]-z) < 0.012) & (W[:,1] < 0.10)
    if m.any():
        ys = np.sort(W[m][:,1])
        print(f"      z={z:.4f}: n={int(m.sum()):<4} y values (front->back): {np.round(ys[:14],4)}")
