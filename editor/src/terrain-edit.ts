// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// The Terrain panel's model (`M11-TER-06`): its brushes, the map's cells in the terrain's world,
// and how a cell is shown. The strokes themselves are the engine's `Terrain.sculpt`, `paint` and
// `setHole`, so the editor and games shape ground the same way.

/** A brush the panel offers: what it is called and what it does. */
export interface Brush {
  name: string;
  /** `"sculpt"` (with `mode`), `"paint"` (with `layer`), `"hole"` or `"fill"`. */
  kind: string;
  mode: string;
  layer: number;
}

export const BRUSHES: Brush[] = [
  { name: "Raise", kind: "sculpt", mode: "raise", layer: 0 },
  { name: "Lower", kind: "sculpt", mode: "lower", layer: 0 },
  { name: "Smooth", kind: "sculpt", mode: "smooth", layer: 0 },
  { name: "Flatten", kind: "sculpt", mode: "flatten", layer: 0 },
  { name: "Paint sand", kind: "paint", mode: "", layer: 0 },
  { name: "Paint grass", kind: "paint", mode: "", layer: 1 },
  { name: "Paint rock", kind: "paint", mode: "", layer: 2 },
  { name: "Paint snow", kind: "paint", mode: "", layer: 3 },
  { name: "Cut hole", kind: "hole", mode: "", layer: 0 },
  { name: "Fill hole", kind: "fill", mode: "", layer: 0 },
];

/** The brush called `name` (the first, Raise, when there's none). */
export function brushNamed(name: string): Brush {
  for (const b of BRUSHES) {
    if (b.name === name) return b;
  }
  return BRUSHES[0];
}

/** The world point (x, z: metres from the terrain's centre) at the middle of map cell (`a`
 * across, `b` down) of a `cells` x `cells` map over a `width` x `length` terrain. */
export function cellCentre(a: number, b: number, cells: number, width: number, length: number): number[] {
  return [((a + 0.5) / cells - 0.5) * width, ((b + 0.5) / cells - 0.5) * length];
}

/** The grid cells (i across, j along; `resolution` a side) a brush of `radius` metres at world
 * point (`x`, `z`) covers, for cutting holes: [i0, j0, i1, j1], inclusive. */
export function cellsUnder(x: number, z: number, radius: number, resolution: number, width: number, length: number): number[] {
  const gi = (x / width + 0.5) * resolution;
  const gj = (z / length + 0.5) * resolution;
  const ri = (radius / width) * resolution;
  const rj = (radius / length) * resolution;
  const clamp = (v: number) => Math.min(resolution - 1, Math.max(0, v));
  return [clamp(Math.floor(gi - ri)), clamp(Math.floor(gj - rj)), clamp(Math.floor(gi + ri)), clamp(Math.floor(gj + rj))];
}

/** A map cell's colour for height `h` between `low` and `high`: dark low, light high, as a CSS
 * `rgb()`. */
export function heightColour(h: number, low: number, high: number): string {
  const t = high > low ? Math.min(1, Math.max(0, (h - low) / (high - low))) : 0.5;
  const v = Math.round(40 + t * 200);
  return `rgb(${v}, ${Math.round(v * 0.95)}, ${Math.round(v * 0.85)})`;
}

/** The colours the map shows the painted layers in (sand, grass, rock, snow). */
export const LAYER_COLOURS = ["rgb(194, 173, 122)", "rgb(69, 107, 43)", "rgb(97, 89, 82)", "rgb(235, 237, 245)"];
