"""Jaw-open validation, v3: correct lip-edge detection (fold of the profile chain)."""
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
                t=d[i]/(d[i]-d[j]); q=p[i]+t*(p[j]-p[i]); pts.append((q[1],q[2]))
        if len(pts)==2: segs.append(pts)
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

def lip_edges(x0):
    """The lip edges are the folds of the profile: the upper lip's edge is where
    the chain stops descending and starts climbing (local z-min); the lower lip's
    edge is where it stops climbing and starts descending (local z-max)."""
    best_min=None; best_max=None
    for ch in slice_chains(x0):
        idx=[i for i,(y,z) in enumerate(ch) if -0.41 < y < -0.355 and 5.655 < z < 5.700]
        if len(idx) < 3: continue
        for i in idx:
            if i == 0 or i == len(ch)-1: continue
            y, z = ch[i]
            if z <= ch[i-1][1] and z <= ch[i+1][1]:
                if best_min is None or y < best_min[0]: best_min=(y,z)
            if z >= ch[i-1][1] and z >= ch[i+1][1]:
                if best_max is None or y < best_max[0]: best_max=(y,z)
    return best_min, best_max

print("1) lip edge curves")
xs = np.arange(-0.11, 0.1101, 0.01)
U=[]; L=[]
for x in xs:
    um, lm = lip_edges(x)
    if um and lm:
        U.append((x,um[0],um[1])); L.append((x,lm[0],lm[1]))
        print(f"   x={x:+.3f}: upper edge (y={um[0]:+.4f}, z={um[1]:.4f})  lower edge (y={lm[0]:+.4f}, z={lm[1]:.4f})  dz={um[1]-lm[1]:+.4f}")
    else:
        print(f"   x={x:+.3f}: not found um={um} lm={lm}")
U=np.array(U); L=np.array(L)
print(f"   upper edge z [{U[:,2].min():.4f},{U[:,2].max():.4f}]  lower edge z [{L[:,2].min():.4f},{L[:,2].max():.4f}]")
print(f"   samples where the lips overlap (upper edge below lower edge): {int((U[:,2]<L[:,2]).sum())}/{len(U)}")

def curve(arr, x):
    return float(np.interp(x, arr[:,0], arr[:,1])), float(np.interp(x, arr[:,0], arr[:,2]))

print("\n2) sheet classification by the slit line through the two edges")
jaw_w = np.zeros(len(W))
front = W[:,1] < -0.10
for i in range(len(W)):
    if not front[i]: continue
    x = W[i,0]; xc = np.clip(x, -0.11, 0.11)
    yu, zu = curve(U, xc); yl, zl = curve(L, xc)
    zline = zu + (W[i,1]-yu)*(zl-zu)/(yl-yu) if abs(yl-yu) > 1e-6 else (zu+zl)/2
    jaw_w[i] = 1.0 if W[i,2] < zline else 0.0
outside = front & (np.abs(W[:,0]) > 0.11)
fall = np.clip(1.0 - (np.abs(W[:,0])-0.11)/0.10, 0, 1)
jaw_w[outside] *= fall[outside]
print(f"   verts 100% jaw: {int((jaw_w>=0.999).sum())}, blended: {int(((jaw_w>0)&(jaw_w<0.999)).sum())}")

def crossings(T, x, z):
    a,b,c = T[:,0],T[:,1],T[:,2]
    v0=b[:,[0,2]]-a[:,[0,2]]; v1=c[:,[0,2]]-a[:,[0,2]]; v2=np.array([x,z])-a[:,[0,2]]
    den=v0[:,0]*v1[:,1]-v1[:,0]*v0[:,1]
    ok=np.abs(den)>1e-14; den=np.where(ok,den,1.0)
    u=(v2[:,0]*v1[:,1]-v1[:,0]*v2[:,1])/den
    w=(v0[:,0]*v2[:,1]-v2[:,0]*v0[:,1])/den
    hit=ok&(u>=-1e-12)&(w>=-1e-12)&(u+w<=1+1e-12)
    if not hit.any(): return np.array([])
    y=a[hit,1]+u[hit]*(b[hit,1]-a[hit,1])+w[hit]*(c[hit,1]-a[hit,1])
    return np.sort(y)

pivot = np.array([0.0, 0.0143, 5.910])
for deg in (10.0, 20.0):
    ang = np.radians(deg)
    R = np.array([[1,0,0],[0,np.cos(ang),-np.sin(ang)],[0,np.sin(ang),np.cos(ang)]])
    moved = (W - pivot) @ R.T + pivot
    Wb = W + (moved - W)*jaw_w[:,None]
    Tb = Wb[Fw]
    print(f"\n3) jaw {deg:.0f} deg, lower sheet 100% jaw")
    for x in (0.0, 0.03, 0.06):
        zs = np.arange(5.50, 5.7201, 0.005)
        fy = np.array([crossings(Tb,x,z)[0] if len(crossings(Tb,x,z)) else 9.0 for z in zs])
        deep = zs[fy > -0.20]
        if len(deep):
            print(f"   x={x:+.2f}: MOUTH OPEN  z {deep.min():.3f}..{deep.max():.3f}  height {deep.max()-deep.min():.3f}")
        else:
            print(f"   x={x:+.2f}: closed (front y {fy.min():+.4f}..{fy.max():+.4f})")
        print("      " + " ".join(f"{z:.3f}:{y:+.3f}" for z,y in zip(zs,fy)))
