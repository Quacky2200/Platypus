# Copyright 2026 The Platypus Authors
# SPDX-License-Identifier: Apache-2.0

"""Measures popping: the mean absolute difference between consecutive frames of a bench run whose
segments are one frame each (`--bench-shots` writes a PNG per segment), with the standard library only.

    python -I tools/bench/make_pop_input.py out.json [frames] [warmup]    # the bench input
    platypus-app GAME --bench --bench-input out.json --bench-shots shots --fixed-dt 0.0166667 --size 640x360
    python -I tools/bench/frame_diff.py shots

A steady flight changes every frame by about the same amount; a level of detail that pops shows as a
spike. The summary is the median step, the largest, and how many steps are more than twice the median.
"""

import os
import struct
import sys
import zlib


def read_png(path):
    with open(path, "rb") as f:
        data = f.read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    pos, idat, width, height, depth, ctype = 8, b"", 0, 0, 8, 6
    while pos < len(data):
        (length,) = struct.unpack(">I", data[pos : pos + 4])
        tag = data[pos + 4 : pos + 8]
        body = data[pos + 8 : pos + 8 + length]
        if tag == b"IHDR":
            width, height, depth, ctype = struct.unpack(">IIBB", body[:10])
        elif tag == b"IDAT":
            idat += body
        pos += 12 + length
    channels = {2: 3, 6: 4, 0: 1, 4: 2}[ctype]
    assert depth == 8
    raw = zlib.decompress(idat)
    stride = width * channels
    out = bytearray()
    prev = bytearray(stride)
    i = 0
    for _ in range(height):
        ft = raw[i]
        line = bytearray(raw[i + 1 : i + 1 + stride])
        i += 1 + stride
        for x in range(stride):
            a = line[x - channels] if x >= channels else 0
            b = prev[x]
            c = prev[x - channels] if x >= channels else 0
            if ft == 1:
                line[x] = (line[x] + a) & 255
            elif ft == 2:
                line[x] = (line[x] + b) & 255
            elif ft == 3:
                line[x] = (line[x] + ((a + b) >> 1)) & 255
            elif ft == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                line[x] = (line[x] + pr) & 255
        out += line
        prev = line
    return width, height, channels, bytes(out)


def main(folder):
    # Files are "NN-name.png": order by the number, not as text (10 comes before 100 but after 9).
    files = sorted((f for f in os.listdir(folder) if f.endswith(".png")), key=lambda f: int(f.split("-")[0]))
    frames = [read_png(os.path.join(folder, f)) for f in files]
    steps = []
    for a, b in zip(frames, frames[1:]):
        w, h, ch, pa = a
        pb = b[3]
        # Skip the HUD panel in the top-left (370 x 300 pixels at any size): it changes its numbers.
        total, n = 0, 0
        for y in range(0, h, 2):
            for x in range(0, w, 2):
                if x < 370 and y < 300:
                    continue
                j = (y * w + x) * ch
                total += abs(pa[j] - pb[j]) + abs(pa[j + 1] - pb[j + 1]) + abs(pa[j + 2] - pb[j + 2])
                n += 3
        steps.append(total / n)
    ordered = sorted(steps)
    med = ordered[len(ordered) // 2]
    spikes = [i for i, s in enumerate(steps) if s > 2 * med]
    print(f"{len(frames)} frames: median step {med:.3f}, largest {ordered[-1]:.3f} ({ordered[-1] / med:.1f}x), "
          f"{len(spikes)} steps over twice the median")
    for i in spikes[:12]:
        print(f"  step {i}: {steps[i]:.3f}")


if __name__ == "__main__":
    main(sys.argv[1])
