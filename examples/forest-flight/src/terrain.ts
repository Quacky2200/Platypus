// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// The ground: a height function (hills, a river, a pond), terrain meshes at several detail levels,
// the gravel path that winds across it, and where trees and plants may grow.

import { MB } from "./meshbuilder.ts";
import { fbm2, lerp, smoothstep } from "./noise.ts";

export const CHUNK = 64; // metres
export const CHUNKS = 12; // along each side
export const HALF = (CHUNK * CHUNKS) / 2;
export const WATER_LEVEL = 0;
/** Metres per repeat of the ground textures. */
export const GROUND_TILE = 6;

export function riverZ(x: number): number {
  return -40 + 40 * Math.sin(x / 110) + 18 * Math.sin(x / 47 + 1);
}

export function pathZ(x: number): number {
  return 115 + 55 * Math.sin(x / 150 + 2) + 10 * Math.sin(x / 31);
}

const POND = { x: -150, z: 205, radius: 36 };

export function height(x: number, z: number): number {
  let h = 15 + 28 * (fbm2(x / 240 + 11, z / 240 + 5, 4) - 0.45) + 3.2 * fbm2(x / 55, z / 55, 2);
  // The river: a channel with sloping banks.
  const dr = Math.abs(z - riverZ(x));
  h = lerp(h, -2.4, smoothstep(26, 5, dr) ** 1.3);
  // The pond: the land first eases down to near the water's level over a wide ring, then a bowl.
  const dp = Math.hypot(x - POND.x, z - POND.z);
  h = lerp(h, 1.4, smoothstep(POND.radius * 3.2, POND.radius * 1.2, dp) ** 1.5);
  h = lerp(h, -1.8, smoothstep(POND.radius * 1.0, POND.radius * 0.45, dp));
  return h;
}

/** Whether a tree or plant may stand here: dry, off the path, not on a steep bank. */
export function dry(x: number, z: number, margin = 0): boolean {
  if (height(x, z) < WATER_LEVEL + 1.1 + margin) return false;
  if (Math.abs(z - pathZ(x)) < 4.5 + margin) return false;
  return true;
}

/** Terrain over one chunk as a (cells x cells) grid, with a skirt that hides cracks to neighbours at other levels. */
export function terrainChunk(cx: number, cz: number, cells: number, ox = 0, oy = 0, oz = 0): MB {
  const mb = new MB();
  const x0 = -HALF + cx * CHUNK;
  const z0 = -HALF + cz * CHUNK;
  const step = CHUNK / cells;
  const row = cells + 1;
  const e = 0.6;
  const at = (i: number, j: number) => {
    const x = x0 + i * step;
    const z = z0 + j * step;
    const y = height(x, z);
    // The slope's normal from the height function.
    const nx = height(x - e, z) - height(x + e, z);
    const nz = height(x, z - e) - height(x, z + e);
    const l = Math.hypot(nx, 2 * e, nz);
    return { x, y, z, nx: nx / l, ny: (2 * e) / l, nz: nz / l };
  };
  for (let j = 0; j <= cells; j++) {
    for (let i = 0; i <= cells; i++) {
      const p = at(i, j);
      // Positions relative to (ox, oy, oz), the chunk's object; the texture still follows the world.
      mb.vert(p.x - ox, p.y - oy, p.z - oz, p.nx, p.ny, p.nz, p.x / GROUND_TILE, p.z / GROUND_TILE);
    }
  }
  for (let j = 0; j < cells; j++) {
    for (let i = 0; i < cells; i++) {
      const a = j * row + i;
      // Counter-clockwise seen from above.
      mb.tri.push(a, a + row, a + 1, a + 1, a + row, a + row + 1);
    }
  }
  // Skirts: the edge vertices copied down by a few metres.
  const drop = 5;
  const skirt = (ids: number[]) => {
    const down: number[] = [];
    for (const id of ids) {
      const x = mb.pos[id * 3]!;
      const y = mb.pos[id * 3 + 1]!;
      const z = mb.pos[id * 3 + 2]!;
      down.push(mb.vert(x, y - drop, z, mb.nrm[id * 3]!, mb.nrm[id * 3 + 1]!, mb.nrm[id * 3 + 2]!, mb.uv[id * 2]!, mb.uv[id * 2 + 1]!));
    }
    for (let k = 0; k < ids.length - 1; k++) {
      const a = ids[k]!;
      const b = ids[k + 1]!;
      mb.tri.push(a, b, down[k]!, b, down[k + 1]!, down[k]!, a, down[k]!, b, b, down[k]!, down[k + 1]!);
    }
  };
  const edge = (f: (k: number) => number) => Array.from({ length: row }, (_, k) => f(k));
  skirt(edge((k) => k)); // z0
  skirt(edge((k) => cells * row + k)); // z1
  skirt(edge((k) => k * row)); // x0
  skirt(edge((k) => k * row + cells)); // x1
  return mb;
}

/** The gravel path as a strip draped on the ground, uv.v along it. */
export function pathMesh(x0: number, x1: number): MB {
  const mb = new MB();
  const half = 1.7;
  let along = 0;
  let prev: { x: number; z: number } | null = null;
  const steps = Math.ceil((x1 - x0) / 2);
  for (let s = 0; s <= steps; s++) {
    const x = x0 + (s / steps) * (x1 - x0);
    const z = pathZ(x);
    if (prev) along += Math.hypot(x - prev.x, z - prev.z);
    prev = { x, z };
    // Across the path: perpendicular to its direction.
    const dz = pathZ(x + 0.5) - pathZ(x - 0.5);
    const l = Math.hypot(1, dz);
    const px = -dz / l;
    const pz = 1 / l;
    for (const side of [-1, 1]) {
      const wx = x + px * half * side;
      const wz = z + pz * half * side;
      mb.vert(wx, height(wx, wz) + 0.14, wz, 0, 1, 0, side < 0 ? 0 : 1, along / 3);
    }
  }
  for (let s = 0; s < steps; s++) {
    const a = s * 2;
    mb.tri.push(a, a + 1, a + 2, a + 1, a + 3, a + 2);
  }
  return mb;
}
