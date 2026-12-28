"""Did the panel appear, with its yellow bars?

    check_panel.py before.bmp after.bmp

Compares two pictures of the screen, taken before and after the app started
with pretend displays. Reads BMP because that needs no libraries.
"""

import struct
import sys


def load(path):
    data = open(path, "rb").read()
    offset, = struct.unpack_from("<I", data, 10)
    width, height, _, bits = struct.unpack_from("<iiHH", data, 18)
    step = bits // 8
    stride = (width * step + 3) // 4 * 4
    rows = [data[offset + y * stride:][: width * step] for y in range(abs(height))]
    if height > 0:
        rows.reverse()
    return width, abs(height), step, rows


w, h, step, before = load(sys.argv[1])
w2, h2, step2, after = load(sys.argv[2])
assert (w, h, step) == (w2, h2, step2), "the screen changed size"

changed = yellow = 0
left, top, right, bottom = w, h, 0, 0
for y in range(0, h, 2):
    if before[y] == after[y]:
        continue
    for x in range(0, w, 2):
        i = x * step
        b, g, r = after[y][i : i + 3]
        if before[y][i : i + 3] == after[y][i : i + 3]:
            continue
        changed += 1
        left, top, right, bottom = min(left, x), min(top, y), max(right, x), max(bottom, y)
        yellow += r > 225 and 185 < g < 240 and b < 110

print(f"screen {w} x {h}, changed area {right - left} x {bottom - top} at {left}, {top}")
if not changed:
    sys.exit("nothing appeared on the screen")
share = 100 * yellow / changed
print(f"yellow {share:.1f} %")
if share < 10:
    sys.exit("something appeared, but it is not the panel")
print("the panel is there")
