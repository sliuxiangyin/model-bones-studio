"""How close do the MediaPipe anchors land on the actual mesh?

Ground truth comes from the mesh itself:
  * eyeball pivot  = bounding-box centre of the eyeball mesh
  * eyelid rim     = the boundary loop of the eye hole in the head shell
  * brow           = the brow mesh vertices

MediaPipe anchors come from the RUST render (PNG + depth + camera matrix),
back-projected into the same SHA space.

Side convention: MediaPipe labels the subject's RIGHT eye as "left"
(indices 33/133/468-472). Measured here, not assumed.
"""
import json, os, struct
from collections import defaultdict
from pathlib import Path
os.environ.setdefault("GLOG_minloglevel", "3")
os.environ.setdefault("ABSL_MIN_LOG_LEVEL", "3")
import numpy as np
from PIL import Image
import mediapipe as mp
import importlib

ROOT = Path(r"D:\code\model-bones-studio")
GLB = ROOT / "assets/characters/nren-12_preview.glb"
OUT = ROOT / "assets/characters/face_probe_out"

# ---------- mesh ground truth ----------
def read_glb(path):
    with open(path, "rb") as fh:
        fh.read(12); doc = bin = None
        while True:
            head = fh.read(8)
            if len(head) < 8: break
            clen, ctype = struct.unpack("<II", head); data = fh.read(clen)
            if ctype == 0x4E4F534A: doc = json.loads(data.decode("utf-8"))
            elif ctype == 0x004E4942: bin = data
    return doc, bin

DOC, BIN = read_glb(GLB)
ACC, MESH, NODE = DOC["accessors"], DOC["meshes"], DOC["nodes"]
def rf(acc):
    bv = DOC["bufferViews"][acc["bufferView"]]
    off = bv.get("byteOffset",0)+acc.get("byteOffset",0); n = acc["count"]
    ncomp = {"SCALAR":1,"VEC2":2,"VEC3":3,"VEC4":4}.get(acc.get("type","SCALAR"), len(acc["max"]) if "max" in acc else 1)
    dt = {5126:"<f4",5125:"<u4",5123:"<u2",5121:"u1"}[acc["componentType"]]
    return np.frombuffer(BIN, dtype=dt, count=n*ncomp, offset=off).astype(np.float64).reshape(n,ncomp)
def ri(acc):
    bv = DOC["bufferViews"][acc["bufferView"]]
    off = bv.get("byteOffset",0)+acc.get("byteOffset",0)
    dt = {5125:"<u4",5123:"<u2",5121:"u1"}[acc["componentType"]]
    return np.frombuffer(BIN, dtype=dt, count=acc["count"], offset=off).astype(np.int64)

IDENT=[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1]
parts={}
def walk(idx,parent):
    n=NODE[idx]
    m=n.get("matrix")
    if "matrix" not in n:
        t=n.get("translation",[0,0,0]); r=n.get("rotation",[0,0,0,1]); s=n.get("scale",[1,1,1])
        x,y,z,w=r; x2,y2,z2=x+x,y+y,z+z
        xx,xy,xz=x*x2,x*y2,x*z2; yy,yz,zz=y*y2,y*z2,z*z2; wx,wy,wz=w*x2,w*y2,w*z2
        m=[(1-(yy+zz))*s[0],(xy+wz)*s[0],(xz-wy)*s[0],0.0,(xy-wz)*s[1],(1-(xx+zz))*s[1],(yz+wx)*s[1],0.0,
           (xz+wy)*s[2],(yz-wx)*s[2],(1-(xx+yy))*s[2],0.0,t[0],t[1],t[2],1.0]
    mm=np.array(m,dtype=np.float64).reshape(4,4)
    world = np.array(parent,dtype=np.float64).reshape(4,4) @ mm
    if "mesh" in n: parts.setdefault(n.get("name","?"), []).append((n["mesh"], world))
    for c in n.get("children",[]): walk(c, world)
for r0 in DOC["scenes"][DOC.get("scene",0)]["nodes"]: walk(r0, IDENT)

def prim_verts(node_name, prim_index=0):
    mi, world = parts[node_name][prim_index]
    prim = MESH[mi]["primitives"][prim_index]
    P = rf(ACC[prim["attributes"]["POSITION"]])
    Pw = (world[:3,:3] @ P.T).T + world[:3,3]
    return np.stack([Pw[:,0], -Pw[:,2], Pw[:,1]], axis=1)   # SHA

head = prim_verts("3d人物头部模型", 0)
eyeL = prim_verts("左眼", 0); eyeR = prim_verts("右眼", 0)
browL = prim_verts("左眉毛", 0); browR = prim_verts("右眉毛", 0)
lashL = prim_verts("左睫毛", 0); lashR = prim_verts("右睫毛", 0)

def bbox_center(V): return (V.min(axis=0)+V.max(axis=0))*0.5
PIV_L = bbox_center(eyeL); PIV_R = bbox_center(eyeR)
print(f"eyeball bbox centre  LEFT  = {PIV_L.round(4)}")
print(f"eyeball bbox centre  RIGHT = {PIV_R.round(4)}")
print(f"eyeball bbox size    LEFT  = {(eyeL.max(axis=0)-eyeL.min(axis=0)).round(4)}")

# eye-hole boundary loops of the head shell
def weld(V, F):
    key={}; remap=np.zeros(len(V),dtype=np.int64); uniq=[]
    for i in range(len(V)):
        k=(round(V[i,0],5),round(V[i,1],5),round(V[i,2],5))
        if k not in key:
            key[k]=len(uniq); uniq.append(V[i])
        remap[i]=key[k]
    return np.array(uniq), remap[F]

def boundary_loops(V, F):
    edge=defaultdict(int)
    for a,b,c in F:
        for u,v in ((a,b),(b,c),(c,a)): edge[(min(u,v),max(u,v))]+=1
    bnd=[e for e,cnt in edge.items() if cnt==1]
    adj=defaultdict(list)
    for u,v in bnd: adj[u].append(v); adj[v].append(u)
    seen=set(); loops=[]
    for start in adj:
        if start in seen: continue
        loop=[start]; seen.add(start); stack=[start]
        while stack:
            cur=stack.pop()
            for nxt in adj[cur]:
                if nxt not in seen:
                    seen.add(nxt); loop.append(nxt); stack.append(nxt)
        loops.append(loop)
    return loops

mi, world = parts["3d人物头部模型"][0]
prim = MESH[mi]["primitives"][0]
HP = rf(ACC[prim["attributes"]["POSITION"]])
HF = ri(ACC[prim["indices"]]).reshape(-1,3)
Hw = (world[:3,:3] @ HP.T).T + world[:3,3]
Hw = np.stack([Hw[:,0], -Hw[:,2], Hw[:,1]], axis=1)
uniq, F2 = weld(Hw, HF)
loops = boundary_loops(uniq, F2)
print(f"head shell: {len(uniq)} welded verts, {len(loops)} boundary loops")

def loop_for(pivot):
    best=None; bestd=1e9
    for loop in loops:
        pts = uniq[loop]
        d = np.linalg.norm(pts-pivot, axis=1).max()
        if d < 0.16 and d < bestd:
            bestd=d; best=loop
    return best
loopL = loop_for(PIV_L); loopR = loop_for(PIV_R)
rimL = uniq[loopL] if loopL else None
rimR = uniq[loopR] if loopR else None
print(f"eye-hole rim loops: left={len(loopL) if loopL else 0} verts, right={len(loopR) if loopR else 0} verts")
if rimL is not None:
    rr = np.linalg.norm(rimL-PIV_L, axis=1)
    print(f"  left  rim radius from the pivot: min={rr.min():.4f} max={rr.max():.4f} mean={rr.mean():.4f}")
if rimR is not None:
    rr = np.linalg.norm(rimR-PIV_R, axis=1)
    print(f"  right rim radius from the pivot: min={rr.min():.4f} max={rr.max():.4f} mean={rr.mean():.4f}")

# ---------- MediaPipe on the Rust render ----------
meta = json.loads((OUT/"rust_face_front.json").read_text(encoding="utf-8"))
W,H = meta["width"], meta["height"]
Minv = np.linalg.inv(np.array(meta["view_projection"],dtype=np.float64).T)
depth = np.fromfile(OUT/"rust_face_front.depth", dtype="<f4").reshape(H,W)
img = Image.open(OUT/"rust_face_front.png").convert("RGB")
_vm = importlib.import_module("mediapipe.tasks.python.vision")
_base = importlib.import_module("mediapipe.tasks.python.core.base_options")
_running=None
for _m in (_vm, importlib.import_module("mediapipe.tasks.python"),
           importlib.import_module("mediapipe.tasks.python.core")):
    if hasattr(_m,"RunningMode"): _running=_m.RunningMode; break
_FOL=getattr(_vm,"FaceLandmarkerOptions",None) or importlib.import_module(
    "mediapipe.tasks.python.vision.face_landmarker").FaceLandmarkerOptions
opts=_FOL(base_options=_base.BaseOptions(model_asset_path=str(OUT/"face_landmarker.task")),
          num_faces=1, running_mode=_running.IMAGE, min_face_detection_confidence=0.5)
with _vm.FaceLandmarker.create_from_options(opts) as det:
    res = det.detect(mp.Image(image_format=mp.ImageFormat.SRGB, data=np.asarray(img)))
lm = res.face_landmarks[0]
PX = np.array([[p.x*W, p.y*H] for p in lm])

def back(i):
    c,r = int(PX[i,0]), int(PX[i,1])
    if not (0<=c<W and 0<=r<H): return None
    d = float(depth[r,c])
    if not np.isfinite(d) or d >= 0.99999: return None
    ndc = np.array([(c+0.5)/W*2-1, 1-(r+0.5)/H*2, d, 1.0])
    w = Minv @ ndc; p = w[:3]/w[3]
    return np.array([p[0], -p[2], p[1]])

def stats(label, pts, target):
    if not pts: print(f"  {label}: no points"); return
    d = [float(np.linalg.norm(p-target)) for p in pts]
    d = np.array(d)
    print(f"  {label:<34} n={len(pts):<3} distance to the mesh: mean={d.mean():.4f} median={np.median(d):.4f} max={d.max():.4f}")

# MediaPipe "left" group lands on the subject's RIGHT eye (measured).
IRIS_L = list(range(468,473)); IRIS_R = list(range(473,478))
RING_L = [33,7,163,144,145,153,154,155,133,173,157,158,159,160,161,246]
RING_R = [263,249,390,373,374,380,381,382,362,398,384,385,386,387,388,466]
BROW_L = [70,63,105,66,107,55,65,52,53,46]
BROW_R = [300,293,334,296,336,284,282,283,276,275]
LIPS = [61,146,91,181,84,17,314,405,321,375,291,409,270,269,267,0,37,39,40,185]

print()
print("iris centroid vs the measured eyeball centre")
for nm, ids, piv in (("MediaPipe 'left' iris -> subject RIGHT", IRIS_L, PIV_R),
                      ("MediaPipe 'right' iris -> subject LEFT", IRIS_R, PIV_L)):
    pts = [p for p in (back(i) for i in ids) if p is not None]
    if not pts: print(f"  {nm}: none"); continue
    c = np.mean(pts, axis=0)
    print(f"  {nm}")
    print(f"     centroid = ({c[0]:+.4f},{c[1]:+.4f},{c[2]:+.4f})   measured pivot = ({piv[0]:+.4f},{piv[1]:+.4f},{piv[2]:+.4f})")
    print(f"     delta = ({c[0]-piv[0]:+.4f},{c[1]-piv[1]:+.4f},{c[2]-piv[2]:+.4f})   |delta| = {np.linalg.norm(c-piv):.4f}")

print()
print("eye-ring points vs the head-shell eye-hole rim")
for nm, ids, rim, piv in (("MediaPipe 'left' ring -> subject RIGHT", RING_L, rimR, PIV_R),
                          ("MediaPipe 'right' ring -> subject LEFT", RING_R, rimL, PIV_L)):
    pts = [back(i) for i in ids]
    good = [(i,p) for i,p in zip(ids,pts) if p is not None]
    if rim is None: print(f"  {nm}: no rim"); continue
    dists=[]; radii=[]
    for i,p in good:
        dists.append(float(np.linalg.norm(rim-p,axis=1).min()))
        radii.append(float(np.linalg.norm(p-piv)))
    print(f"  {nm}: {len(good)}/{len(ids)} back-projected")
    if dists:
        d=np.array(dists); r=np.array(radii)
        print(f"     distance to the nearest rim vertex : mean={d.mean():.4f} median={np.median(d):.4f} max={d.max():.4f}")
        print(f"     radius from the measured pivot      : min={r.min():.4f} max={r.max():.4f}")
        worst = sorted(good, key=lambda t: -np.linalg.norm(rim-t[1],axis=1).min())[:3]
        for i,p in worst:
            dd = float(np.linalg.norm(rim-p,axis=1).min())
            print(f"     worst: idx{i} at ({p[0]:+.4f},{p[1]:+.4f},{p[2]:+.4f}) distance={dd:.4f}")

print()
print("brow points vs the brow meshes")
stats("MediaPipe 'left' brow -> subject RIGHT", [back(i) for i in BROW_L], browR.mean(axis=0))
stats("MediaPipe 'right' brow -> subject LEFT", [back(i) for i in BROW_R], browL.mean(axis=0))
for nm, ids, part in (("'left' brow -> subject RIGHT brow mesh", BROW_L, browR),
                       ("'right' brow -> subject LEFT brow mesh", BROW_R, browL)):
    pts=[p for p in (back(i) for i in ids) if p is not None]
    if not pts: continue
    d=np.array([float(np.linalg.norm(part-p,axis=1).min()) for p in pts])
    print(f"  {nm:<40} distance to the nearest brow vertex: mean={d.mean():.4f} median={np.median(d):.4f} max={d.max():.4f}")

print()
print("mouth contour vs the head shell")
pts=[p for p in (back(i) for i in LIPS) if p is not None]
if pts:
    d=np.array([float(np.linalg.norm(uniq-p,axis=1).min()) for p in pts])
    print(f"  lips: n={len(pts)}/{len(LIPS)} distance to the nearest head-shell vertex: mean={d.mean():.4f} median={np.median(d):.4f} max={d.max():.4f}")
    print(f"  lip z range (SHA height): {min(p[2] for p in pts):.4f} .. {max(p[2] for p in pts):.4f}  (measured mouth band 5.60-5.70)")
