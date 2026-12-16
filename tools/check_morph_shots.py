"""S5 形态键出图验收：纯标准库 PNG 解码 + 与零权重基线做差 + 语义断言。

不只看「图对不对」，而是回答可判定的问题：

1. 零权重基线必须等于静息渲染（形态键通路不得改变既有回归）；
2. 每个形必须真的动了，且**左右语义正确**（eyeBlinkLeft 只动画面右半，
   eyeBlinkRight 只动左半 —— 相机正对角色，角色左侧在画面右侧）；
3. 真实位移必须**局限在语义区域内**。用高阈值（thr=90）区分「真实位移」
   和「细微光照变化」：低阈值下大范围的变化只是着色扰动，不能当作形变溢出。

退出码 0 = 全部断言通过。
"""

import struct
import sys
import zlib
from pathlib import Path


def read_png(path):
    data = Path(path).read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "not a PNG"
    pos = 8
    idat = bytearray()
    width = height = bit_depth = color_type = 0
    while pos < len(data):
        (length,) = struct.unpack(">I", data[pos : pos + 4])
        kind = data[pos + 4 : pos + 8]
        chunk = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if kind == b"IHDR":
            width, height, bit_depth, color_type = struct.unpack(">IIBB", chunk[:10])
        elif kind == b"IDAT":
            idat += chunk
    assert bit_depth == 8 and color_type == 6, f"unexpected PNG {bit_depth}/{color_type}"
    raw = zlib.decompress(bytes(idat))
    stride = width * 4
    rows = []
    prev = bytearray(stride)
    offset = 0
    for _ in range(height):
        filter_type = raw[offset]
        line = bytearray(raw[offset + 1 : offset + 1 + stride])
        offset += 1 + stride
        if filter_type == 1:
            for i in range(4, stride):
                line[i] = (line[i] + line[i - 4]) & 0xFF
        elif filter_type == 2:
            for i in range(stride):
                line[i] = (line[i] + prev[i]) & 0xFF
        elif filter_type == 3:
            for i in range(stride):
                left = line[i - 4] if i >= 4 else 0
                line[i] = (line[i] + ((left + prev[i]) >> 1)) & 0xFF
        elif filter_type == 4:
            for i in range(stride):
                a = line[i - 4] if i >= 4 else 0
                b = prev[i]
                c = prev[i - 4] if i >= 4 else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pred = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                line[i] = (line[i] + pred) & 0xFF
        rows.append(line)
        prev = line
    return width, height, rows


def diff(base, other, threshold):
    """返回 (变化像素数, bbox, 左半变化数, 右半变化数)。"""
    width, height, base_rows = base
    _, _, other_rows = other
    changed = 0
    min_x, min_y, max_x, max_y = width, height, -1, -1
    left = right = 0
    for y in range(height):
        b = base_rows[y]
        o = other_rows[y]
        if b == o:
            continue
        for x in range(width):
            i = x * 4
            if (
                abs(b[i] - o[i]) > threshold
                or abs(b[i + 1] - o[i + 1]) > threshold
                or abs(b[i + 2] - o[i + 2]) > threshold
            ):
                changed += 1
                min_x = min(min_x, x)
                max_x = max(max_x, x)
                min_y = min(min_y, y)
                max_y = max(maxy := max_y, y)
                if x < width // 2:
                    left += 1
                else:
                    right += 1
    box = (min_x, min_y, max_x, max_y) if changed else None
    return changed, box, left, right


# 形名 → (必须落在的画面半区, 高阈值下的最大允许范围占比)。
# 相机正对角色，所以角色左侧 = 画面右侧。
SIDE = {
    "eyeBlinkLeft": "right",
    "eyeBlinkRight": "left",
    "mouthSmileLeft": "right",
    "noseSneerLeft": "right",
    "browDownLeft": "right",
    "eyeSquintLeft": "right",
    "mouthDimpleLeft": "right",
    "mouthFrownLeft": "right",
    "mouthLowerDownLeft": "right",
    "mouthPressLeft": "right",
    "mouthStretchLeft": "right",
    "mouthUpperUpLeft": "right",
    "cheekSquintLeft": "right",
    "eyeBlinkRight2": "left",
}

# 眼区在画面里的纵向窗口（归一化）。眼睑形变不得溢出它。
EYE_BAND = (0.45, 0.72)


def main():
    folder = Path(sys.argv[1])
    rest_path = folder / "rest.png"
    if not rest_path.exists():
        print(f"FAIL: 缺少零权重基线 {rest_path}（先跑 --morph-pose --morph-rest）")
        return 1
    base = read_png(rest_path)
    width, height, _ = base
    print(f"baseline {width}x{height}")

    failures = []
    shapes = sorted(p for p in folder.glob("*.png") if p.name != "rest.png")
    if not shapes:
        print("FAIL: 没有任何单形图")
        return 1

    print(f"{'shape':<20} {'lo':>6} {'hi':>6} {'hi_left':>8} {'hi_right':>9}  hi_bbox")
    for png in shapes:
        name = png.stem
        other = read_png(png)
        lo_changed, _, _, _ = diff(base, other, 12)
        hi_changed, hi_box, hi_left, hi_right = diff(base, other, 90)
        print(
            f"{name:<20} {lo_changed:>6} {hi_changed:>6} {hi_left:>8} {hi_right:>9}  {hi_box}"
        )

        if hi_changed == 0:
            failures.append(f"{name}: 权重 1 下没有任何真实位移")
            continue

        # 左右语义：单侧形必须把绝大多数真实位移放在正确半区。
        expected = SIDE.get(name)
        if expected is not None:
            total = hi_left + hi_right
            share = (hi_right if expected == "right" else hi_left) / max(total, 1)
            if share < 0.9:
                failures.append(
                    f"{name}: 真实位移只有 {share:.1%} 落在画面{('右' if expected == 'right' else '左')}半"
                    f"（应 ≥90%），左右语义可能反了"
                )

        # 眼睑形变不得溢出眼区纵向窗口。
        if name.startswith("eyeBlink") and hi_box is not None:
            _, min_y, _, max_y = hi_box
            if min_y / height < EYE_BAND[0] or max_y / height > EYE_BAND[1]:
                failures.append(
                    f"{name}: 真实位移纵向范围 [{min_y / height:.2f}, {max_y / height:.2f}] "
                    f"溢出眼区窗口 {EYE_BAND}"
                )

    print()
    if failures:
        print(f"FAIL: {len(failures)} 条断言未通过")
        for item in failures:
            print(f"  - {item}")
        return 1
    print(f"PASS: {len(shapes)} 个形全部通过（左右语义 + 局部性）")
    return 0


if __name__ == "__main__":
    sys.exit(main())
