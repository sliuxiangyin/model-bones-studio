"""Diagnose the Rust-render detection: where do the eye-ring / iris landmarks
actually land, and does the depth back-projection agree with the measured
ground truth?"""
import json, os
from pathlib import Path
os.environ.setdefault("GLOG_minloglevel", "3")
os.environ.setdefault("ABSL_MIN_LOG_LEVEL", "3")
import numpy as np
from PIL import Image
import mediapipe as mp
import importlib

OUT = Path(r"D:\code\model-bones-studio\assets\characters\face_probe_out")
meta = json.loads((OUT/"rust_face_front.json").read_text(encoding="utf-8"))
W, H = meta["width"], meta["height"]
Minv = np.linalg.inv(np.array(meta["view_projection"], dtype=np.float64).T)
depth = np.fromfile(OUT/"rust_face_front.depth", dtype="<f4").reshape(H, W)
img = Image.open(OUT/"rust_face_front.png").convert("RGB")

_vm = importlib.import_module("mediapipe.tasks.python.vision")
_base = importlib.import_module("mediapipe.tasks.python.core.base_options")
_running = None
for _m in (_vm, importlib.import_module("mediapipe.tasks.python"),
           importlib.import_module("mediapipe.tasks.python.core")):
    if hasattr(_m, "RunningMode"): _running = _m.RunningMode; break
_FOL = getattr(_vm, "FaceLandmarkerOptions", None) or importlib.import_module(
    "mediapipe.tasks.python.vision.face_landmarker").FaceLandmarkerOptions
opts = _FOL(base_options=_base.BaseOptions(model_asset_path=str(OUT/"face_landmarker.task")),
            num_faces=1, running_mode=_running.IMAGE, min_face_detection_confidence=0.5)
with _vm.FaceLandmarker.create_from_options(opts) as det:
    res = det.detect(mp.Image(image_format=mp.ImageFormat.SRGB, data=np.asarray(img)))
lm = res.face_landmarks[0]
P = np.array([[p.x*W, p.y*H] for p in lm])
print(f"landmarks: {len(lm)}")
print(f"face bbox in pixels: x[{P[:,0].min():.0f},{P[:,0].max():.0f}] y[{P[:,1].min():.0f},{P[:,1].max():.0f}]   (frame {W}x{H})")
print(f"  centre of the face mesh: ({P[:,0].mean():.0f}, {P[:,1].mean():.0f})")

def bp(i):
    col, row = int(P[i,0]), int(P[i,1])
    if not (0 <= col < W and 0 <= row < H): return None, (col, row), None
    d = float(depth[row, col])
    if not np.isfinite(d) or d >= 0.99999: return None, (col, row), d
    ndc = np.array([(col+0.5)/W*2-1, 1-(row+0.5)/H*2, d, 1.0])
    w = Minv @ ndc
    p = w[:3]/w[3]
    return np.array([p[0], -p[2], p[1]]), (col, row), d

GT = {"L": np.array([0.1598,-0.2686,5.9600]), "R": np.array([-0.1567,-0.2701,5.9601])}
print()
for nm, ids in (("iris 468-472 (MediaPipe 'left')", list(range(468,473))),
                ("iris 473-477 (MediaPipe 'right')", list(range(473,478)))):
    print(nm)
    for i in ids:
        p, (c,r), d = bp(i)
        if p is None:
            print(f"   idx{i}: pixel=({c},{r}) depth={d} -> no usable depth")
        else:
            dl = np.linalg.norm(p-GT["L"]); dr = np.linalg.norm(p-GT["R"])
            print(f"   idx{i}: pixel=({c:4d},{r:4d}) SHA=({p[0]:+.4f},{p[1]:+.4f},{p[2]:+.4f})  d|L|={dl:.4f} d|R|={dr:.4f}")
    print()

RING_L = [33,7,163,144,145,153,154,155,133,173,157,158,159,160,161,246]
RING_R = [263,249,390,373,374,380,381,382,362,398,384,385,386,387,388,466]
for nm, ids, key in (("eye ring 'left'", RING_L, "L"), ("eye ring 'right'", RING_R, "R")):
    print(nm)
    for i in ids:
        p, (c,r), d = bp(i)
        if p is None:
            print(f"   idx{i}: pixel=({c},{r}) depth={d} -> no usable depth")
        else:
            rr = float(np.linalg.norm(p-GT[key]))
            print(f"   idx{i}: pixel=({c:4d},{r:4d}) SHA=({p[0]:+.4f},{p[1]:+.4f},{p[2]:+.4f})  radius from the eyeball centre={rr:.4f}")
    print()

for nm, idx in (("nose tip", 4), ("chin", 152), ("forehead", 10), ("left face edge", 234), ("right face edge", 454)):
    p, (c,r), d = bp(idx)
    print(f"  {nm:<15} idx{idx}: pixel=({c},{r}) depth={d}  SHA={'none' if p is None else '(%+.4f,%+.4f,%+.4f)'%tuple(p)}")

# ASCII of the eye band of the render, with the iris pixels marked.
ov = np.asarray(img).copy()
def paint(i, color):
    c, r = int(P[i,0]), int(P[i,1])
    if 0 <= c < W and 0 <= r < H:
        ov[max(0,r-2):r+3, max(0,c-2):c+3] = color
for i in list(range(468,478)): paint(i, [255,0,0])
for i in RING_L: paint(i, [0,255,255])
for i in RING_R: paint(i, [0,255,255])
Image.fromarray(ov).save(OUT/"rust_face_overlay.png")
band = np.asarray(Image.fromarray(ov).convert("L"))[int(P[:,1].min()):int(P[:,1].max())+1, int(P[:,0].min()):int(P[:,0].max())+1]
rows, cols = 26, 78
gy = band[:rows*(band.shape[0]//rows), :cols*(band.shape[1]//cols)].reshape(rows, band.shape[0]//rows, cols, band.shape[1]//cols).mean(axis=(1,3))
ramp = " .:-=+*#%@"
print()
print("overlay of the whole detected face (red = iris, cyan = eye rings):")
print("\n".join("".join(ramp[min(9,int(v*9.999))] for v in r) for r in gy))
