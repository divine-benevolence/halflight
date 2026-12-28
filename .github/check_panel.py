"""Did the panel appear, and is the painting in it?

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

changed = grass = lamp = sky = 0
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
        grass += g > r + 12 and g > b + 40
        lamp += r > 200 and 130 < g < 235 and b < 160
        sky += b > r + 25 and b > g + 8

print(f"screen {w} x {h}, changed area {right - left} x {bottom - top} at {left}, {top}")
if not changed:
    sys.exit("nothing appeared on the screen")
shares = {name: 100 * n / changed for name, n in (("grass", grass), ("lamplight", lamp), ("sky", sky))}
print(", ".join(f"{name} {share:.1f} %" for name, share in shares.items()))
if shares["grass"] < 4 or shares["lamplight"] < 2:
    sys.exit("something appeared, but it is not the painting")
print("the panel is there")
