"""Crop the mouth region out of a face-pose render for inspection."""
import sys
from pathlib import Path
from PIL import Image

src = Path(sys.argv[1])
out = Path(sys.argv[2])
box = tuple(int(v) for v in sys.argv[3:7]) if len(sys.argv) >= 7 else (300, 780, 760, 1024)
image = Image.open(src).crop(box)
scale = float(sys.argv[7]) if len(sys.argv) >= 8 else 2.0
image = image.resize((int(image.width * scale), int(image.height * scale)), Image.LANCZOS)
image.save(out)
print(f"{src.name} -> {out} ({image.width}x{image.height})")
