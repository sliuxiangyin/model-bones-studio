"""Full sagittal profile at the lip line: every chain, untruncated."""
import json, struct
from collections import defaultdict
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
    key={}; remap=np.empty(len(V), dtype=np.int64)
    for i in range(len(V)):
        k=(round(V[i,0]/tol), round(V[i,1]/tol), round(V[i,2]/tol))
        remap[i]=key.setdefault(k, len(key))
    W=np.zeros((len(key),3))
    for i in range(len(V)): W[remap[i]]=V[i]
    Fw=remap[F]
    Fw=Fw[(Fw[:,0]!=Fw[:,1])&(Fw[:,1]!=Fw[:,2])&(Fw[:,0]!=Fw[:,2])]
    return W, Fw

V, F = get(BODY, 0)
W, Fw = weld(V, F)

def slice_chains(x0):
    segs=[]
    for tri in Fw:
        p=W[tri]; d=p[:,0]-x0
        pts=[]
        for i in range(3):
            j=(i+1)%3
            if (d[i]<0)!=(d[j]<0):
                t=d[i]/(d[i]-d[j]); q=p[i]+t*(p[j]-p[i]); pts.append((round(q[1],5), round(q[2],5)))
        if len(pts)==2 and pts[0]!=pts[1]: segs.append(pts)
    adj=defaultdict(list)
    for a,b in segs: adj[a].append(b); adj[b].append(a)
    seen=set(); chains=[]
    for s in sorted(adj):
        if s in seen: continue
        ch=[s]; seen.add(s); prev=s; cur=s
        while True:
            nxt=[q for q in adj[cur] if q!=prev and q not in seen]
            if not nxt: break
            prev,cur=cur,nxt[0]; ch.append(cur); seen.add(cur)
        chains.append(ch)
    return chains

for x0 in (0.005, 0.045):
    chains = slice_chains(x0)
    print("="*78)
    print(f"SAGITTAL PROFILE at x={x0:+.3f}  (y: front=-0.46 .. back=+0.42, z: height)")
    for i, ch in enumerate(sorted(chains, key=lambda c: min(p[0] for p in c))):
        P = np.array(ch)
        if P[:,1].min() > 5.72 or P[:,1].max() < 5.63: continue
        if P[:,0].min() > -0.33: continue
        print(f"\n  chain#{i}: {len(ch)} pts  y[{P[:,0].min():+.4f},{P[:,0].max():+.4f}] z[{P[:,1].min():.4f},{P[:,1].max():.4f}]")
        # print only the part near the lips
        sel = [p for p in ch if -0.41 < p[0] < -0.30 and 5.63 < p[1] < 5.72]
        print("    lip part: " + " ".join(f"({a:+.4f},{b:.4f})" for a,b in sel))
