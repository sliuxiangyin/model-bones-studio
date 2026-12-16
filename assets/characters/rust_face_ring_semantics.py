"""Semantic labelling of the MediaPipe eyelid ring on the measured mesh.

For each of the 16 ring points per eye: back-projected 3D position, then
classified against the measured eyeball pivot as
  upper / lower  (by height) and inner / outer (by side).
This is the correspondence the blink weight band needs.
"""
import json, os
from pathlib import Path
os.environ.setdefault("GLOG_minloglevel","3"); os.environ.setdefault("ABSL_MIN_LOG_LEVEL","3")
import numpy as np
from PIL import Image
import mediapipe as mp, importlib

OUT = Path(r"D:\code\model-bones-studio\assets\characters\face_probe_out")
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

PIV = {"subject LEFT (SHA +X)": np.array([0.1598,-0.2686,5.9600]),
       "subject RIGHT (SHA -X)": np.array([-0.1567,-0.2701,5.9601])}
RING_MP_LEFT  = [33,7,163,144,145,153,154,155,133,173,157,158,159,160,161,246]
RING_MP_RIGHT = [263,249,390,373,374,380,381,382,362,398,384,385,386,387,388,466]

for mp_name, ids, piv_name in (("MediaPipe 'left' ring", RING_MP_LEFT, "subject RIGHT (SHA -X)"),
                               ("MediaPipe 'right' ring", RING_MP_RIGHT, "subject LEFT (SHA +X)")):
    piv = PIV[piv_name]
    print(f"=== {mp_name}  ->  {piv_name}   pivot=({piv[0]:+.4f},{piv[1]:+.4f},{piv[2]:+.4f})")
    up=[]; lo=[]
    for i in ids:
        p = back(i)
        if p is None:
            print(f"   idx{i:<4} no depth"); continue
        dx = p[0]-piv[0]; dz = p[2]-piv[2]; dy = p[1]-piv[1]
        r  = float(np.linalg.norm(p-piv))
        vert = "upper" if dz > 0 else "lower"
        side = "outer" if (dx>0) == (piv[0]>0) else "inner"
        if dz > 0: up.append((i,dz,r))
        else: lo.append((i,dz,r))
        print(f"   idx{i:<4} SHA=({p[0]:+.4f},{p[1]:+.4f},{p[2]:+.4f})  dz={dz:+.4f} dy={dy:+.4f} r={r:.4f}  {vert}/{side}")
    if up: print(f"   -> upper-lid points: {len(up)}  dz {min(u[1] for u in up):+.4f}..{max(u[1] for u in up):+.4f}  r {min(u[2] for u in up):.4f}..{max(u[2] for u in up):.4f}")
    if lo: print(f"   -> lower-lid points: {len(lo)}  dz {min(l[1] for l in lo):+.4f}..{max(l[1] for l in lo):+.4f}  r {min(l[2] for l in lo):.4f}..{max(l[2] for l in lo):.4f}")
    print()
