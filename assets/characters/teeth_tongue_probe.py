"""Teeth and tongue: what the binding actually has to deal with.

Facts needed before writing the binding rules:
  * vertex / triangle budget per part
  * do the upper and lower teeth interpenetrate in the rest pose?
  * how close is the tongue to each dental arch?
  * are the parts left/right symmetric (so x=0 is a valid midline)?
  * how far does the WRONG jaw pivot move the lower teeth vs the real condyle?
"""
import json, struct
from pathlib import Path
import numpy as np

ROOT = Path(r"D:\code\model-bones-studio")
GLB = ROOT / "assets/characters/nren-12_preview.glb"

def read_glb(path):
    with open(path,"rb") as fh:
        fh.read(12); doc=bin=None
        while True:
            h=fh.read(8)
            if len(h)<8: break
            cl,ct=struct.unpack("<II",h); d=fh.read(cl)
            if ct==0x4E4F534A: doc=json.loads(d.decode("utf-8"))
            elif ct==0x004E4942: bin=d
    return doc,bin
DOC,BIN=read_glb(GLB)
ACC,MESH,NODE=DOC["accessors"],DOC["meshes"],DOC["nodes"]
def rf(a):
    bv=DOC["bufferViews"][a["bufferView"]]; off=bv.get("byteOffset",0)+a.get("byteOffset",0); n=a["count"]
    nc={"SCALAR":1,"VEC2":2,"VEC3":3,"VEC4":4}.get(a.get("type","SCALAR"), len(a["max"]) if "max" in a else 1)
    dt={5126:"<f4",5125:"<u4",5123:"<u2",5121:"u1"}[a["componentType"]]
    return np.frombuffer(BIN,dtype=dt,count=n*nc,offset=off).astype(np.float64).reshape(n,nc)
def ri(a):
    bv=DOC["bufferViews"][a["bufferView"]]; off=bv.get("byteOffset",0)+a.get("byteOffset",0)
    dt={5125:"<u4",5123:"<u2",5121:"u1"}[a["componentType"]]
    return np.frombuffer(BIN,dtype=dt,count=a["count"],offset=off).astype(np.int64)
IDENT=[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1]
parts={}
def walk(i,p):
    n=NODE[i]; m=n.get("matrix")
    if "matrix" not in n:
        t=n.get("translation",[0,0,0]); r=n.get("rotation",[0,0,0,1]); s=n.get("scale",[1,1,1])
        x,y,z,w=r; x2,y2,z2=x+x,y+y,z+z
        xx,xy,xz=x*x2,x*y2,x*z2; yy,yz,zz=y*y2,y*z2,z*z2; wx,wy,wz=w*x2,w*y2,w*z2
        m=[(1-(yy+zz))*s[0],(xy+wz)*s[0],(xz-wy)*s[0],0.0,(xy-wz)*s[1],(1-(xx+zz))*s[1],(yz+wx)*s[1],0.0,
           (xz+wy)*s[2],(yz-wx)*s[2],(1-(xx+yy))*s[2],0.0,t[0],t[1],t[2],1.0]
    W=np.array(p,dtype=np.float64).reshape(4,4) @ np.array(m,dtype=np.float64).reshape(4,4)
    if "mesh" in n: parts.setdefault(n.get("name","?"),[]).append((n["mesh"],W))
    for c in n.get("children",[]): walk(c,W)
for r0 in DOC["scenes"][DOC.get("scene",0)]["nodes"]: walk(r0,IDENT)

def get(name, pi=0):
    mi,W=parts[name][0]; pr=MESH[mi]["primitives"][pi]
    P=rf(ACC[pr["attributes"]["POSITION"]])
    Pw=(W[:3,:3]@P.T).T+W[:3,3]
    V=np.stack([Pw[:,0],-Pw[:,2],Pw[:,1]],axis=1)     # SHA
    F=ri(ACC[pr["indices"]]).reshape(-1,3) if "indices" in pr else None
    return V,F

upper,FU=get("上牙齿"); lower,FL=get("下牙齿"); tongue,FT=get("舌头")
head,FH=get("3d人物头部模型",0)

print("part budget (SHA coords; z = height, -y = forward)")
for nm,V,F in (("上牙齿",upper,FU),("下牙齿",lower,FL),("舌头",tongue,FT)):
    print(f"  {nm}: verts={len(V):<6} tris={len(F):<6} x[{V[:,0].min():+.4f},{V[:,0].max():+.4f}] "
          f"y[{V[:,1].min():+.4f},{V[:,1].max():+.4f}] z[{V[:,2].min():+.4f},{V[:,2].max():+.4f}]")

def min_dist(A,B):
    # chunked brute force, exact
    best=np.inf; arg=None
    for i in range(0,len(A),512):
        blk=A[i:i+512]
        d=np.linalg.norm(blk[:,None,:]-B[None,:,:],axis=2)
        j=d.argmin(); v=d.min()
        if v<best: best=v; arg=(i+j//len(B), j%len(B))
    return best, arg

print()
print("rest-pose clearances (min vertex-to-vertex distance)")
for a,an,b,bn in ((upper,"上牙齿",lower,"下牙齿"),(tongue,"舌头",lower,"下牙齿"),
                   (tongue,"舌头",upper,"上牙齿")):
    d,_=min_dist(a,b)
    print(f"  {an} <-> {bn}: {d:.4f}")

# interpenetration: lower teeth vertices above the upper arch's lowest plane
above = lower[lower[:,2] > upper[:,2].min()]
print()
print(f"  上牙最低面 z={upper[:,2].min():.4f}   下牙最高点 z={lower[:,2].max():.4f}")
print(f"  Y 方向包围盒重叠 {lower[:,2].max()-upper[:,2].min():.4f}")
print(f"  下牙中高于上牙最低面的顶点: {len(above)}/{len(lower)} ({len(above)/len(lower)*100:.1f}%)")
if len(above):
    d,_=min_dist(above, upper)
    print(f"  这些顶点到上牙表面的最近距离: {d:.4f}")

# left/right symmetry of each part
print()
print("left/right symmetry about x=0 (mean one-sided Hausdorff to the mirrored copy)")
for nm,V in (("上牙齿",upper),("下牙齿",lower),("舌头",tongue)):
    Mir=V.copy(); Mir[:,0]*=-1
    d=np.linalg.norm(V[:,None,:]-Mir[None,:,:],axis=2).min(axis=1)
    print(f"  {nm}: mean={d.mean():.5f} max={d.max():.5f}  (bbox centre x={ (V[:,0].min()+V[:,0].max())*0.5:+.5f})")

# jaw pivot impact on the lower teeth
draft_pivot = np.array([0.0110, -0.3064, 5.8012])          # current draft jaw bone head
condyle     = np.array([0.3600,  0.0140, 5.9100])          # measured condyle (ear centroid)
def rotate_about(pivot, pts, deg):
    a=np.radians(deg); axis=np.array([0.0,1.0,0.0])        # SHA: opening rotates about the X axis
    K=np.array([[0,-axis[2],axis[1]],[axis[2],0,-axis[0]],[-axis[1],axis[0],0]])
    R=np.eye(3)+np.sin(a)*K+(1-np.cos(a))*(K@K)
    return (pts-pivot)@R.T+pivot
print()
print("lower-teeth displacement under a 20 deg jaw opening")
for nm,piv in (("draft pivot (front of face)",draft_pivot),("real condyle",condyle)):
    moved=rotate_about(piv, lower, 20.0)
    disp=np.linalg.norm(moved-lower,axis=1)
    print(f"  {nm:<28} pivot={piv}  teeth displacement mean={disp.mean():.4f} max={disp.max():.4f}")
    print(f"  {'':28} lower-teeth centre moves by {np.linalg.norm(moved.mean(axis=0)-lower.mean(axis=0)):.4f}")
