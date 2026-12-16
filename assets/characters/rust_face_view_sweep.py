"""Detection rate and anchor accuracy across views, and with hair included.

Ground truth is the mesh itself (eyeball bbox centres, eye-hole rim loops of
the head shell). Every shot is rendered by the project's own WGPU pipeline, so
the only variable is the camera angle / part set.
"""
import json, os, struct
from collections import defaultdict
from pathlib import Path
os.environ.setdefault("GLOG_minloglevel","3"); os.environ.setdefault("ABSL_MIN_LOG_LEVEL","3")
import numpy as np
from PIL import Image
import mediapipe as mp, importlib

ROOT = Path(r"D:\code\model-bones-studio")
OUT = ROOT / "assets/characters/face_probe_out"

# ---------- mesh ground truth ----------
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
DOC,BIN=read_glb(ROOT/"assets/characters/nren-12_preview.glb")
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
def prim_verts(node,pi=0):
    mi,W=parts[node][0]; pr=MESH[mi]["primitives"][pi]
    P=rf(ACC[pr["attributes"]["POSITION"]])
    Pw=(W[:3,:3]@P.T).T+W[:3,3]
    return np.stack([Pw[:,0],-Pw[:,2],Pw[:,1]],axis=1)
eyeL=prim_verts("左眼"); eyeR=prim_verts("右眼")
PIV_L=(eyeL.min(axis=0)+eyeL.max(axis=0))*0.5
PIV_R=(eyeR.min(axis=0)+eyeR.max(axis=0))*0.5
mi,W=parts["3d人物头部模型"][0]; pr=MESH[mi]["primitives"][0]
HP=rf(ACC[pr["attributes"]["POSITION"]]); HF=ri(ACC[pr["indices"]]).reshape(-1,3)
Hw=(W[:3,:3]@HP.T).T+W[:3,3]; Hw=np.stack([Hw[:,0],-Hw[:,2],Hw[:,1]],axis=1)
key={}; remap=np.zeros(len(Hw),dtype=np.int64); uniq=[]
for i in range(len(Hw)):
    k=(round(Hw[i,0],5),round(Hw[i,1],5),round(Hw[i,2],5))
    if k not in key: key[k]=len(uniq); uniq.append(Hw[i])
    remap[i]=key[k]
uniq=np.array(uniq); F2=remap[HF]
edge=defaultdict(int)
for a,b,c in F2:
    for u,v in ((a,b),(b,c),(c,a)): edge[(min(u,v),max(u,v))]+=1
bnd=[e for e,cnt in edge.items() if cnt==1]
adj=defaultdict(list)
for u,v in bnd: adj[u].append(v); adj[v].append(u)
seen=set(); loops=[]
for st in adj:
    if st in seen: continue
    loop=[st]; seen.add(st); stk=[st]
    while stk:
        cur=stk.pop()
        for nx in adj[cur]:
            if nx not in seen: seen.add(nx); loop.append(nx); stk.append(nx)
    loops.append(loop)
def loop_for(piv):
    best=None; bd=1e9
    for lp in loops:
        d=np.linalg.norm(uniq[lp]-piv,axis=1).max()
        if d<0.16 and d<bd: bd=d; best=lp
    return uniq[best] if best is not None else None
rimL=loop_for(PIV_L); rimR=loop_for(PIV_R)

# ---------- MediaPipe ----------
_vm=importlib.import_module("mediapipe.tasks.python.vision")
_base=importlib.import_module("mediapipe.tasks.python.core.base_options")
_running=None
for _m in (_vm, importlib.import_module("mediapipe.tasks.python"),
           importlib.import_module("mediapipe.tasks.python.core")):
    if hasattr(_m,"RunningMode"): _running=_m.RunningMode; break
_FOL=getattr(_vm,"FaceLandmarkerOptions",None) or importlib.import_module(
    "mediapipe.tasks.python.vision.face_landmarker").FaceLandmarkerOptions

RING_A=[33,7,163,144,145,153,154,155,133,173,157,158,159,160,161,246]
RING_B=[263,249,390,373,374,380,381,382,362,398,384,385,386,387,388,466]
IRIS_A=list(range(468,473)); IRIS_B=list(range(473,478))

def analyse(tag, png):
    meta=json.loads((OUT/f"{png}.json").read_text(encoding="utf-8"))
    W,H=meta["width"],meta["height"]
    Minv=np.linalg.inv(np.array(meta["view_projection"],dtype=np.float64).T)
    depth=np.fromfile(OUT/f"{png}.depth",dtype="<f4").reshape(H,W)
    img=Image.open(OUT/f"{png}.png").convert("RGB")
    opts=_FOL(base_options=_base.BaseOptions(model_asset_path=str(OUT/"face_landmarker.task")),
              num_faces=1, running_mode=_running.IMAGE, min_face_detection_confidence=0.5)
    with _vm.FaceLandmarker.create_from_options(opts) as det:
        res=det.detect(mp.Image(image_format=mp.ImageFormat.SRGB,data=np.asarray(img)))
    if not res.face_landmarks:
        print(f"{tag:<14} -> NO FACE"); return
    lm=res.face_landmarks[0]
    PX=np.array([[p.x*W,p.y*H] for p in lm])
    def bp(i):
        c,r=int(PX[i,0]),int(PX[i,1])
        if not (0<=c<W and 0<=r<H): return None
        d=float(depth[r,c])
        if not np.isfinite(d) or d>=0.99999: return None
        ndc=np.array([(c+0.5)/W*2-1,1-(r+0.5)/H*2,d,1.0])
        w=Minv@ndc; p=w[:3]/w[3]
        return np.array([p[0],-p[2],p[1]])
    out=[]
    for gname,gids in (("A",IRIS_A),("B",IRIS_B)):
        pts=[p for p in (bp(i) for i in gids) if p is not None]
        if not pts: out.append((gname,None,None)); continue
        c=np.mean(pts,axis=0)
        dl=float(np.linalg.norm(c-PIV_L)); dr=float(np.linalg.norm(c-PIV_R))
        out.append((gname, min(dl,dr), "L" if dl<dr else "R"))
    rings=[]
    for gname,gids in (("A",RING_A),("B",RING_B)):
        pts=[p for p in (bp(i) for i in gids) if p is not None]
        if not pts: rings.append((gname,None,None,None)); continue
        dl=np.array([np.linalg.norm(rimL-p,axis=1).min() for p in pts])
        dr=np.array([np.linalg.norm(rimR-p,axis=1).min() for p in pts])
        if dl.mean()<dr.mean(): d,eye=dl,"L"
        else: d,eye=dr,"R"
        rings.append((gname,float(np.median(d)),eye,int((d<=0.03).sum())))
    ia=out[0]; ib=out[1]
    rt=[f"{t[0]}:{('%.4f'%t[1]) if t[1] is not None else 'n/a'}->{t[2]}" for t in out]
    rr=[f"{t[0]}:{('%.4f'%t[1]) if t[1] is not None else 'n/a'}({t[3]}/16 within 0.03, ->{t[2]})" for t in rings]
    print(f"{tag:<14} -> FACE, {len(lm)} lm | iris {rt[0]} {rt[1]} | ring {rr[0]} {rr[1]}")

shots=[("yaw 0",      "rust_face_front"),
       ("yaw -15",   "rust_face_yaw-15"),
       ("yaw +15",   "rust_face_yaw15"),
       ("yaw -30",   "rust_face_yaw-30"),
       ("yaw +30",   "rust_face_yaw30"),
       ("yaw -45",   "rust_face_yaw-45"),
       ("yaw +45",   "rust_face_yaw45"),
       ("yaw 0+hair","rust_face_hair")]
for tag,png in shots:
    analyse(tag,png)
print()
print("ground truth: eyeball bbox centres  L=(%.4f,%.4f,%.4f)  R=(%.4f,%.4f,%.4f)"
      % (*PIV_L,*PIV_R))
print("              eye-hole rim loops: left %d verts, right %d verts" % (len(rimL),len(rimR)))
