# Copyright 2026 The Platypus Authors
# SPDX-License-Identifier: Apache-2.0

"""Makes the textures of examples/forest-flight with the standard library only (no downloads, no
numpy): bark, a foliage atlas, tree silhouettes for far away, ground, a detail map, gravel, grass,
flowers and water, each at the resolutions the example's levels of detail use. Smaller sizes are
box-filtered down from the largest, so a distant tree is the same picture, blurrier.

    python -I tools/make_forest_textures.py [out_dir]

The output goes to examples/forest-flight/assets/textures by default. It is deterministic.
"""

import math
import os
import random
import struct
import sys
import zlib


# ---------------------------------------------------------------- images


class Image:
    """RGBA floats 0..1, straight alpha, row-major, top row first."""

    def __init__(self, w, h, fill=(0.0, 0.0, 0.0, 0.0)):
        self.w, self.h = w, h
        self.px = [list(fill) for _ in range(w * h)]

    def get(self, x, y):
        return self.px[(y % self.h) * self.w + (x % self.w)]

    def blend(self, x, y, rgb, a):
        """Paints `rgb` over a pixel with coverage `a` (source over, straight alpha)."""
        if a <= 0.0 or not (0 <= x < self.w and 0 <= y < self.h):
            return
        p = self.px[y * self.w + x]
        out_a = a + p[3] * (1.0 - a)
        if out_a <= 0.0:
            return
        for k in range(3):
            p[k] = (rgb[k] * a + p[k] * p[3] * (1.0 - a)) / out_a
        p[3] = out_a

    def halved(self):
        """Half the size: each texel the alpha-weighted mean of 2 x 2 (so see-through texels do not darken)."""
        w, h = max(1, self.w // 2), max(1, self.h // 2)
        out = Image(w, h)
        for y in range(h):
            for x in range(w):
                acc = [0.0, 0.0, 0.0, 0.0]
                for dy in range(2):
                    for dx in range(2):
                        p = self.px[min(self.h - 1, y * 2 + dy) * self.w + min(self.w - 1, x * 2 + dx)]
                        acc[0] += p[0] * p[3]
                        acc[1] += p[1] * p[3]
                        acc[2] += p[2] * p[3]
                        acc[3] += p[3]
                if acc[3] > 0:
                    out.px[y * w + x] = [acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3], acc[3] / 4.0]
        return out

    def resized(self, w, h):
        img = self
        while img.w > w or img.h > h:
            img = img.halved()
        return img

    def save(self, path, linear=False):
        def enc(v):
            v = min(1.0, max(0.0, v))
            if not linear:  # the file holds sRGB; the picture was made in linear-ish values
                v = 12.92 * v if v <= 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055
            return int(v * 255 + 0.5)

        raw = bytearray()
        for y in range(self.h):
            raw.append(0)
            for x in range(self.w):
                p = self.px[y * self.w + x]
                raw += bytes((enc(p[0]), enc(p[1]), enc(p[2]), int(min(1.0, max(0.0, p[3])) * 255 + 0.5)))

        def chunk(tag, data):
            body = tag + data
            return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

        png = b"\x89PNG\r\n\x1a\n"
        png += chunk(b"IHDR", struct.pack(">IIBBBBB", self.w, self.h, 8, 6, 0, 0, 0))
        png += chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        png += chunk(b"IEND", b"")
        with open(path, "wb") as f:
            f.write(png)


# ---------------------------------------------------------------- noise


class Noise:
    """Tileable value noise: a lattice of `period` cells that wraps."""

    def __init__(self, seed, period):
        r = random.Random(seed)
        self.n = period
        self.v = [[r.random() for _ in range(period)] for _ in range(period)]

    def at(self, x, y):
        n = self.n
        xi, yi = math.floor(x), math.floor(y)
        fx, fy = x - xi, y - yi
        fx, fy = fx * fx * (3 - 2 * fx), fy * fy * (3 - 2 * fy)
        x0, x1, y0, y1 = xi % n, (xi + 1) % n, yi % n, (yi + 1) % n
        a = self.v[y0][x0] * (1 - fx) + self.v[y0][x1] * fx
        b = self.v[y1][x0] * (1 - fx) + self.v[y1][x1] * fx
        return a * (1 - fy) + b * fy


def octaves(seed, base, count):
    """Noise lattices whose periods double, so each octave tiles over the texture."""
    return [Noise(seed + k, base * 2**k) for k in range(count)]


def lerp(a, b, t):
    return a + (b - a) * t


def mix(c1, c2, t):
    return tuple(lerp(c1[k], c2[k], t) for k in range(3))


def shade(c, s):
    return (c[0] * s, c[1] * s, c[2] * s)


# ---------------------------------------------------------------- the textures (linear values)


def make_bark(size):
    stretch = octaves(11, 16, 4)
    fine = octaves(23, 16, 3)
    img = Image(size, size, (0, 0, 0, 1))
    dark, light = (0.02, 0.012, 0.008), (0.2, 0.13, 0.08)
    for y in range(size):
        v = y / size
        for x in range(size):
            u = x / size
            # Long vertical ridges: a lot of noise across, very little along.
            ridges = 0.0
            amp, norm = 1.0, 0.0
            for k, nz in enumerate(stretch):
                ridges += amp * nz.at(u * nz.n, v * max(1, nz.n // 16))
                norm += amp
                amp *= 0.55
            ridges /= norm
            speck = fine[0].at(u * fine[0].n, v * fine[0].n)
            t = min(1.0, max(0.0, (ridges - 0.5) * 2.6 + 0.5 + (speck - 0.5) * 0.3))
            c = mix(dark, light, t**1.4)
            img.px[y * size + x] = [c[0], c[1], c[2], 1.0]
    return img


def make_ground(size):
    nz = octaves(31, 4, 5)
    img = Image(size, size, (0, 0, 0, 1))
    deep, mid, dry = (0.035, 0.09, 0.02), (0.07, 0.17, 0.035), (0.16, 0.2, 0.05)
    for y in range(size):
        v = y / size
        for x in range(size):
            u = x / size
            n = 0.0
            amp, norm = 1.0, 0.0
            for k, z in enumerate(nz):
                n += amp * z.at(u * z.n, v * z.n)
                norm += amp
                amp *= 0.55
            n /= norm
            clump = nz[3].at(u * nz[3].n, v * nz[3].n)
            c = mix(deep, mid, min(1.0, n * 1.5))
            c = mix(c, dry, max(0.0, clump - 0.62) * 2.2)
            img.px[y * size + x] = [c[0], c[1], c[2], 1.0]
    return img


def make_detail(size):
    """A mid-grey speckle (0.5 in sRGB leaves the colour as it is) that adds close-up grain."""
    nz = octaves(41, 32, 3)
    img = Image(size, size, (0, 0, 0, 1))
    for y in range(size):
        v = y / size
        for x in range(size):
            u = x / size
            n = sum(z.at(u * z.n, v * z.n) / (1 + k) for k, z in enumerate(nz)) / 1.83
            g = 0.214 * (0.55 + 0.9 * n)  # 0.214 linear = 128 in sRGB
            img.px[y * size + x] = [g, g, g, 1.0]
    return img


def make_gravel(size):
    r = random.Random(53)
    cells = 14
    pts = [[(r.random(), r.random(), r.random(), r.random()) for _ in range(cells)] for _ in range(cells)]
    img = Image(size, size, (0, 0, 0, 1))
    for y in range(size):
        v = y / size * cells
        for x in range(size):
            u = x / size * cells
            ui, vi = int(u), int(v)
            best, second, tone = 9.0, 9.0, 0.5
            for dy in (-1, 0, 1):
                for dx in (-1, 0, 1):
                    cx, cy = (ui + dx), (vi + dy)
                    p = pts[cy % cells][cx % cells]
                    d = math.hypot(cx + p[0] - u, cy + p[1] - v)
                    if d < best:
                        second, best, tone = best, d, p[2]
                    elif d < second:
                        second = d
            edge = min(1.0, (second - best) * 6.0)
            base = lerp(0.07, 0.3, tone)
            warm = tone * 0.04
            rim = 0.35 + 0.65 * edge
            c = (base * rim + warm, base * rim * 0.93 + warm * 0.7, base * rim * 0.82)
            img.px[y * size + x] = [c[0], c[1], c[2], 1.0]
    return img


def leaf(img, cx, cy, length, width, angle, color, rnd):
    """A pointed leaf: widest a third of the way along, with a pale midrib and a darker rim."""
    ca, sa = math.cos(angle), math.sin(angle)
    reach = int(length) + 2
    for y in range(int(cy) - reach, int(cy) + reach + 1):
        for x in range(int(cx) - reach, int(cx) + reach + 1):
            dx, dy = x - cx, y - cy
            along = dx * ca + dy * sa
            across = -dx * sa + dy * ca
            t = along / length
            if t < 0.0 or t > 1.0:
                continue
            half = width * 0.5 * (math.sin(math.pi * t**0.75) ** 0.9)
            d = abs(across)
            if d > half:
                continue
            edge = d / max(half, 1e-3)
            c = shade(color, 1.0 - 0.38 * edge**3)
            if d < 0.7:
                c = mix(c, (0.35, 0.5, 0.15), 0.55)
            img.blend(x, y, c, 1.0)


def make_foliage(w, h):
    """Left half: a cluster of broad leaves. Right half: a fir branch of needles. Alpha cut out."""
    r = random.Random(61)
    img = Image(w, h)
    cell = h
    # Broad leaves.
    greens = [(0.035, 0.16, 0.025), (0.05, 0.21, 0.03), (0.075, 0.26, 0.04), (0.11, 0.3, 0.045), (0.14, 0.25, 0.03)]
    leaves = []
    for _ in range(150):
        a = r.random() * math.tau
        d = math.sqrt(r.random()) * cell * 0.4
        leaves.append((cell * 0.5 + math.cos(a) * d, cell * 0.5 + math.sin(a) * d * 0.9, r.random()))
    leaves.sort(key=lambda p: p[1] * 0.0 + p[2])
    for cx, cy, tone in leaves:
        ang = r.random() * math.tau
        shadeIdx = min(len(greens) - 1, int((0.3 + 0.7 * (1.0 - (cy / cell))) * tone * len(greens) + r.random() * 1.4))
        leaf(img, cx, cy, cell * (0.15 + 0.07 * r.random()), cell * (0.075 + 0.03 * r.random()), ang, greens[shadeIdx], r)
    # Fir branch: a spine up the middle with needles fanning off both sides.
    ox = cell
    needle = (0.03, 0.11, 0.03)
    for i in range(360):
        t = r.random()
        by = cell * (0.04 + 0.92 * t)
        spread = cell * 0.46 * (0.12 + 0.88 * (1.0 - abs(t - 0.45) * 1.5)) * (0.4 + 0.6 * r.random())
        side = 1 if r.random() < 0.5 else -1
        sx = ox + cell * 0.5
        ex = sx + side * spread
        ey = by + cell * 0.1 * (0.5 + r.random())
        steps = max(8, int(spread))
        col = mix(needle, (0.09, 0.23, 0.05), r.random() * 0.9)
        for s in range(steps + 1):
            f = s / steps
            x, y = lerp(sx, ex, f), lerp(by, ey, f)
            img.blend(int(x), int(y), shade(col, 0.7 + 0.5 * f), 1.0)
            img.blend(int(x), int(y) + 1, shade(col, 0.6 + 0.4 * f), 0.8)
    for y in range(int(cell * 0.02), int(cell * 0.98)):  # the spine
        img.blend(int(ox + cell * 0.5), y, (0.07, 0.04, 0.02), 1.0)
        img.blend(int(ox + cell * 0.5) + 1, y, (0.07, 0.04, 0.02), 1.0)
    return img


def make_far(size):
    """Two tree silhouettes side by side, for billboards seen from far away: a round-crowned tree, a fir."""
    img = Image(size * 2, size)
    r = random.Random(71)
    trunk = (0.05, 0.03, 0.02)
    # Round-crowned: a trunk and a crown of overlapping blobs, darker underneath.
    for y in range(int(size * 0.55), int(size * 0.98)):
        for x in range(int(size * 0.46), int(size * 0.54)):
            img.blend(x, y, trunk, 1.0)
    blobs = [(0.5, 0.3, 0.3), (0.32, 0.38, 0.2), (0.68, 0.38, 0.2), (0.4, 0.2, 0.2), (0.62, 0.22, 0.19), (0.5, 0.46, 0.2)]
    for bx, by, br in blobs:
        for y in range(size):
            for x in range(size):
                d = math.hypot(x / size - bx, y / size - by)
                if d < br:
                    t = d / br
                    light = 1.0 - 0.45 * (y / size - (by - br)) / (2 * br)
                    c = mix((0.05, 0.2, 0.035), (0.1, 0.3, 0.05), (1 - t) * 0.6 + r.random() * 0.2)
                    img.blend(x, y, shade(c, max(0.3, light)), 1.0)
    # Fir: stacked tiers narrowing upward.
    off = size
    for y in range(int(size * 0.8), int(size * 0.98)):
        for x in range(int(size * 0.47), int(size * 0.53)):
            img.blend(off + x, y, trunk, 1.0)
    tiers = 6
    for t in range(tiers):
        top = 0.04 + t * 0.12
        base = top + 0.26
        half = 0.07 + 0.34 * (t + 1) / tiers
        for y in range(int(top * size), int(min(base, 0.86) * size)):
            f = (y / size - top) / (base - top)
            hw = half * f
            for x in range(int((0.5 - hw) * size), int((0.5 + hw) * size) + 1):
                n = (x * 7 + y * 13) % 5 / 40.0
                img.blend(off + x, y, shade((0.02, 0.12 + n, 0.05), 0.6 + 0.5 * f), 1.0)
    return img


def make_grass(w, h):
    """A tuft of blades, dark at the root to pale at the tip, bending."""
    r = random.Random(81)
    img = Image(w, h)
    for i in range(11):
        bx = w * (0.18 + 0.64 * r.random())
        height = h * (0.55 + 0.42 * r.random())
        lean = (r.random() - 0.5) * w * 0.45
        base_w = w * (0.035 + 0.02 * r.random())
        tone = 0.75 + 0.5 * r.random()
        steps = int(height * 2)
        for s in range(steps):
            f = s / steps
            x = bx + lean * f * f
            y = h - 1 - f * height
            half = base_w * (1.0 - f) ** 0.8
            c = mix((0.025, 0.08, 0.015), (0.2, 0.34, 0.07), f)
            for xx in range(int(x - half) - 1, int(x + half) + 2):
                cover = max(0.0, min(1.0, half + 0.5 - abs(xx + 0.5 - x)))
                img.blend(xx, int(y), shade(c, tone), cover)
                img.blend(xx, int(y) + 1, shade(c, tone), cover)
    return img


def make_flowers(size):
    """Four flowers in a 2 x 2 atlas: yellow, pink, white, violet; each with a stem and leaves."""
    r = random.Random(91)
    img = Image(size, size)
    cell = size // 2
    colours = [(0.8, 0.55, 0.02), (0.75, 0.12, 0.3), (0.85, 0.82, 0.75), (0.28, 0.1, 0.6)]
    for i, col in enumerate(colours):
        ox, oy = (i % 2) * cell, (i // 2) * cell
        cx, cy = ox + cell * 0.5, oy + cell * 0.32
        for y in range(int(oy + cell * 0.3), oy + cell - 1):  # stem
            img.blend(int(cx), y, (0.04, 0.13, 0.025), 1.0)
            img.blend(int(cx) + 1, y, (0.05, 0.15, 0.03), 1.0)
        for side in (-1, 1):
            leaf(img, cx + side * 1.5, oy + cell * 0.8, cell * 0.28, cell * 0.12, math.radians(-90 + side * 55), (0.04, 0.16, 0.03), r)
        petals = 7 if i != 2 else 9
        for p in range(petals):
            a = p / petals * math.tau
            leaf(img, cx, cy, cell * 0.2, cell * 0.12, a, shade(col, 0.85 + 0.3 * r.random()), r)
        for y in range(int(cy) - 3, int(cy) + 4):
            for x in range(int(cx) - 3, int(cx) + 4):
                if (x - cx) ** 2 + (y - cy) ** 2 <= 9:
                    img.blend(x, y, (0.5, 0.35, 0.02), 1.0)
    return img


def make_water(size, normal):
    nz = octaves(101, 4, 4)
    img = Image(size, size, (0, 0, 0, 1))

    def height(u, v):
        return sum(z.at(u * z.n, v * z.n) / (1 + k) for k, z in enumerate(nz))

    e = 1.0 / size
    for y in range(size):
        v = y / size
        for x in range(size):
            u = x / size
            if normal:
                dx = (height(u + e, v) - height(u - e, v)) * size * 0.012
                dy = (height(u, v + e) - height(u, v - e)) * size * 0.012
                n = (-dx, -dy, 1.0)
                m = math.sqrt(n[0] ** 2 + n[1] ** 2 + n[2] ** 2)
                img.px[y * size + x] = [n[0] / m * 0.5 + 0.5, n[1] / m * 0.5 + 0.5, n[2] / m * 0.5 + 0.5, 1.0]
            else:
                t = height(u, v) / 2.1
                c = mix((0.01, 0.05, 0.05), (0.03, 0.14, 0.12), t)
                img.px[y * size + x] = [c[0], c[1], c[2], 1.0]
    return img


# ---------------------------------------------------------------- main


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join("examples", "forest-flight", "assets", "textures")
    os.makedirs(out, exist_ok=True)

    def write(name, img, sizes, linear=False, aspect=1):
        cur = img
        for s in sorted(sizes, reverse=True):
            cur = cur.resized(s * aspect, s) if (cur.w > s * aspect) else cur
            cur.save(os.path.join(out, f"{name}_{s}.png"), linear)
            print(f"{name}_{s}.png {cur.w}x{cur.h}")

    write("bark", make_bark(512), [512, 128, 32])
    write("foliage", make_foliage(512, 256), [256, 64, 16], aspect=2)
    write("far", make_far(128), [128, 32], aspect=2)
    write("ground", make_ground(512), [512, 128, 32])
    write("ground_detail", make_detail(512), [512])
    write("gravel", make_gravel(512), [512, 128])
    write("grass", make_grass(128, 128), [128, 32])
    write("flowers", make_flowers(128), [128])
    write("water", make_water(128, False), [128])
    write("water_normal", make_water(256, True), [256], linear=True)


if __name__ == "__main__":
    main()
