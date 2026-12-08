// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// The Terrain panel's model (editor/src/terrain-edit.ts).

import { BRUSHES, brushNamed, cellCentre, cellsUnder, heightColour } from "../src/terrain-edit.ts";
import { eq, report, same, test, yes } from "./check.ts";

export function run(): string {
  test("the brushes sculpt, paint the four layers and cut and fill holes", () => {
    eq(BRUSHES.length, 10, "ten brushes");
    same(brushNamed("Smooth").mode, "smooth", "smooth sculpts");
    eq(brushNamed("Paint rock").layer, 2, "rock is layer 2");
    same(brushNamed("Cut hole").kind, "hole", "holes");
    same(brushNamed("nothing").name, "Raise", "an unknown name: the first");
  });

  test("map cells sit across the terrain and brushes cover grid cells", () => {
    const c = cellCentre(0, 0, 32, 64, 32);
    eq(c[0], -31, "the first cell's middle, a metre in");
    eq(c[1], -15.5, "half a metre in along a 32 m side");
    const last = cellCentre(31, 31, 32, 64, 32);
    eq(last[0], 31, "the last");
    const cells = cellsUnder(0, 0, 2, 64, 64, 64);
    eq(cells[0], 30, "two metres either side of the middle of 64 cells");
    eq(cells[2], 34, "inclusive");
    const edge = cellsUnder(-40, 40, 8, 64, 64, 64);
    eq(edge[0], 0, "clamped to the grid");
    eq(edge[3], 63, "clamped");
  });

  test("heights show dark low and light high", () => {
    same(heightColour(0, 0, 10), "rgb(40, 38, 34)", "the lowest");
    same(heightColour(10, 0, 10), "rgb(240, 228, 204)", "the highest");
    yes(heightColour(5, 5, 5).length > 0, "flat ground has a colour");
  });

  return report();
}
