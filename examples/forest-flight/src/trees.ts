// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// The geometry of the plants. A tree comes in three levels of detail, each its own pair of meshes
// (a trunk in the bark texture, a crown of cut-out leaf cards):
//   near: a curved trunk with real branches, a crown of many leaf clusters (broad-leaf), or tiers of
//         needle branches (fir), in the full-size textures;
//   mid:  a plain trunk and a few big leaf cards, in the medium textures;
//   far:  two crossed billboards of a tree silhouette, in the smallest.

import { MB } from "./meshbuilder.ts";
import { rng } from "./noise.ts";

export type Variant = {
  species: "oak" | "pine";
  height: number;
  nearTrunk: MB;
  nearCrown: MB;
  midTrunk: MB;
  midCrown: MB;
  far: MB;
  /** A solid, low-poly stand-in for the crown: it casts the crown's shadow (leaf cards cast speckle) and fills the gaps between leaves. */
  blob: MB;
};

/** Atlas halves of the foliage texture: broad leaves on the left, fir needles on the right. */
const LEAF_U = [0.0, 0.5] as const;
const NEEDLE_U = [0.5, 1.0] as const;
/** Halves of the far atlas: a round crown, a fir. */
const FAR_OAK = [0.0, 0.5] as const;
const FAR_PINE = [0.5, 1.0] as const;

type Rand = () => number;

/** A cluster of leaves: `cards` crossed cards of side `size` at a point, in any direction. */
function leafCluster(mb: MB, x: number, y: number, z: number, size: number, cards: number, r: Rand, uRange: readonly [number, number] = LEAF_U) {
  const theta0 = r() * Math.PI * 2;
  for (let i = 0; i < cards; i++) {
    const theta = theta0 + (i / cards) * Math.PI + (r() - 0.5) * 0.6;
    const tilt = 0.15 + (i / cards) * 1.6 + r() * 0.3;
    const rx = (Math.cos(theta) * size) / 2;
    const rz = (Math.sin(theta) * size) / 2;
    const ux = (Math.sin(theta) * Math.sin(tilt) * size) / 2;
    const uy = (Math.cos(tilt) * size) / 2;
    const uz = (-Math.cos(theta) * Math.sin(tilt) * size) / 2;
    // Normals point up, so a canopy takes the sky's light as a whole instead of speckling.
    mb.card(x, y, z, rx, 0, rz, ux, uy, uz, uRange[0], 0, uRange[1], 1, 0, 1, 0);
  }
}

/** A trunk curving to `(lx, lz)` at the top, flaring at the root; returns points along it. */
function curvedTrunk(mb: MB, h: number, lx: number, lz: number, r0: number, r1: number, sides: number, segments: number): { x: number; y: number; z: number; r: number }[] {
  const pts: { x: number; y: number; z: number; r: number }[] = [];
  for (let i = 0; i <= segments; i++) {
    const t = i / segments;
    const flare = i === 0 ? 1.35 : i === 1 ? 1.1 : 1;
    pts.push({ x: lx * t * t, y: h * t, z: lz * t * t, r: (r0 + (r1 - r0) * t) * flare });
  }
  for (let i = 0; i < segments; i++) {
    const a = pts[i]!;
    const b = pts[i + 1]!;
    mb.tube(a.x, a.y, a.z, a.r, b.x, b.y, b.z, b.r, sides, 1, 1, 0.35);
  }
  return pts;
}

function oakVariant(seed: number): Variant {
  const r = rng(seed);
  const h = 9 + r() * 3.5;
  const lx = (r() - 0.5) * 1.6;
  const lz = (r() - 0.5) * 1.6;
  const nearTrunk = new MB();
  const nearCrown = new MB();
  const pts = curvedTrunk(nearTrunk, h, lx, lz, 0.5, 0.16, 9, 7);
  const tips: { x: number; y: number; z: number }[] = [];
  // Branches leave the upper trunk, rise and bend outward, and end in a ball of leaves.
  const branches = 7;
  for (let i = 0; i < branches; i++) {
    const t = 0.38 + 0.55 * (i / (branches - 1));
    const idx = Math.min(pts.length - 2, Math.floor(t * (pts.length - 1)));
    const p = pts[idx]!;
    const yaw = (i / branches) * Math.PI * 2 * 1.618 + r() * 0.8;
    const pitch = 0.5 + r() * 0.5;
    const len = 3.2 + r() * 2.6 * (1.1 - t * 0.5);
    const ex = p.x + Math.cos(yaw) * Math.cos(pitch) * len;
    const ey = p.y + Math.sin(pitch) * len * 0.9;
    const ez = p.z + Math.sin(yaw) * Math.cos(pitch) * len;
    // A bent branch: two tube segments with a bow in the middle.
    const mx = (p.x + ex) / 2 + (r() - 0.5) * 0.8;
    const my = (p.y + ey) / 2 + 0.5;
    const mz = (p.z + ez) / 2 + (r() - 0.5) * 0.8;
    nearTrunk.tube(p.x, p.y, p.z, 0.2 - t * 0.08, mx, my, mz, 0.12, 6, 1, 1, 0.5);
    nearTrunk.tube(mx, my, mz, 0.12, ex, ey, ez, 0.04, 5, 1, 1, 0.5);
    tips.push({ x: ex, y: ey, z: ez });
    // A few twigs.
    for (let k = 0; k < 2; k++) {
      const tw = 0.45 + r() * 0.4;
      const bx = lerpv(mx, ex, tw);
      const by = lerpv(my, ey, tw);
      const bz = lerpv(mz, ez, tw);
      const ty = yaw + (k === 0 ? 1 : -1) * (0.7 + r() * 0.5);
      const tl = 1.1 + r() * 0.9;
      const tx = bx + Math.cos(ty) * tl;
      const tyy = by + 0.5 + r() * 0.5;
      const tz = bz + Math.sin(ty) * tl;
      nearTrunk.tube(bx, by, bz, 0.05, tx, tyy, tz, 0.02, 4, 1, 1, 0.5);
      tips.push({ x: tx, y: tyy, z: tz });
    }
  }
  const top = pts[pts.length - 1]!;
  tips.push({ x: top.x, y: top.y + 0.8, z: top.z });
  for (const t of tips) {
    const clusters = 2;
    for (let c = 0; c < clusters; c++) {
      leafCluster(nearCrown, t.x + (r() - 0.5) * 2.0, t.y + (r() - 0.5) * 1.2 + 0.3, t.z + (r() - 0.5) * 2.0, 2.4 + r() * 1.2, 3, r);
    }
  }
  for (let c = 0; c < 6; c++) {
    leafCluster(nearCrown, top.x + (r() - 0.5) * 3.6, top.y + r() * 2.0, top.z + (r() - 0.5) * 3.6, 3.0 + r(), 3, r);
  }
  // Mid: a plain trunk and a handful of big leaf clusters.
  const midTrunk = new MB();
  curvedTrunk(midTrunk, h, lx, lz, 0.5, 0.2, 6, 3);
  const midCrown = new MB();
  // Close to what the near crown looks like from a distance: a few more, smaller clusters.
  for (let i = 0; i < 15; i++) {
    const t = tips[(i * 2) % tips.length]!;
    leafCluster(midCrown, t.x * 0.9, t.y, t.z * 0.9, 3.6 + r() * 1.3, 2, r);
  }
  leafCluster(midCrown, top.x, top.y + 1, top.z, 5.5, 2, r);
  // The blob: an ellipsoid a little inside the leaves.
  const blob = new MB();
  let cxs = 0;
  let cys = 0;
  let czs = 0;
  for (const t of tips) {
    cxs += t.x;
    cys += t.y;
    czs += t.z;
  }
  ellipsoid(blob, cxs / tips.length, cys / tips.length + 0.4, czs / tips.length, 2.4, 1.8, 2.4);
  return { species: "oak", height: h, nearTrunk, nearCrown, midTrunk, midCrown, far: billboard(h * 0.85, h * 1.15, FAR_OAK), blob };
}

/** A low-poly ellipsoid (8 segments, 4 rings), normals pointing out. */
function ellipsoid(mb: MB, cx: number, cy: number, cz: number, rx: number, ry: number, rz: number) {
  const seg = 8;
  const rings = 4;
  const first = mb.vertexCount;
  for (let j = 0; j <= rings; j++) {
    const phi = (j / rings) * Math.PI;
    for (let i = 0; i <= seg; i++) {
      const th = (i / seg) * Math.PI * 2;
      const nx = Math.sin(phi) * Math.cos(th);
      const ny = Math.cos(phi);
      const nz = Math.sin(phi) * Math.sin(th);
      mb.vert(cx + nx * rx, cy + ny * ry, cz + nz * rz, nx, ny, nz, 0, 0);
    }
  }
  const row = seg + 1;
  for (let j = 0; j < rings; j++) {
    for (let i = 0; i < seg; i++) {
      const a = first + j * row + i;
      mb.tri.push(a, a + 1, a + row, a + 1, a + row + 1, a + row);
    }
  }
}

function lerpv(a: number, b: number, t: number) {
  return a + (b - a) * t;
}

function pineVariant(seed: number): Variant {
  const r = rng(seed);
  const h = 11 + r() * 5;
  const nearTrunk = new MB();
  const nearCrown = new MB();
  curvedTrunk(nearTrunk, h, (r() - 0.5) * 0.5, (r() - 0.5) * 0.5, 0.36, 0.07, 8, 6);
  // Tiers of needle branches: wide at the bottom, narrow at the top, each a card drooping outward.
  const tiers = 10;
  for (let k = 0; k < tiers; k++) {
    const f = k / (tiers - 1);
    const y = 2.6 + (h - 3.0) * f;
    const reach = 3.6 * (1.0 - f * 0.85) + 0.7;
    const cards = 6;
    const spin = r() * Math.PI * 2;
    for (let i = 0; i < cards; i++) {
      const a = spin + (i / cards) * Math.PI * 2 + (r() - 0.5) * 0.3;
      const ca = Math.cos(a);
      const sa = Math.sin(a);
      const droop = 0.32;
      // Right across the branch, up along it (outward and down a little).
      const w = reach * 0.62;
      const ux = (ca * reach) / 2;
      const uz = (sa * reach) / 2;
      const uy = (-droop * reach) / 2;
      mbCard(nearCrown, (ca * reach) / 2, y + droop * reach * 0.1, (sa * reach) / 2, -sa * w, 0, ca * w, ux, uy, uz, NEEDLE_U, 0.9);
    }
  }
  leafClusterNeedleTop(nearCrown, h);
  // Mid: a plain trunk, four tiers of big needle cards.
  const midTrunk = new MB();
  curvedTrunk(midTrunk, h, 0, 0, 0.36, 0.1, 6, 2);
  const midCrown = new MB();
  for (let k = 0; k < 5; k++) {
    const f = k / 4;
    const y = 2.4 + (h - 3) * f;
    const reach = 4.6 * (1.0 - f * 0.8) + 0.9;
    for (let i = 0; i < 4; i++) {
      const a = (i / 4) * Math.PI * 2 + f * 1.3;
      const ca = Math.cos(a);
      const sa = Math.sin(a);
      mbCard(midCrown, (ca * reach) / 2, y, (sa * reach) / 2, -sa * reach * 0.7, 0, ca * reach * 0.7, (ca * reach) / 2, (-0.3 * reach) / 2, (sa * reach) / 2, NEEDLE_U, 0.9);
    }
  }
  const blob = new MB();
  blob.tube(0, 3.2, 0, 1.4, 0, h - 0.6, 0, 0.1, 8, 2);
  return { species: "pine", height: h, nearTrunk, nearCrown, midTrunk, midCrown, far: billboard(h * 0.62, h * 1.05, FAR_PINE), blob };
}

/** A card from its centre, half-width axis and half-height axis, with the normal from their cross product (up-biased). */
function mbCard(mb: MB, cx: number, cy: number, cz: number, rx: number, ry: number, rz: number, ux: number, uy: number, uz: number, uRange: readonly [number, number], bias: number) {
  // The cross product of the axes, flipped upward, mixed with straight up so a tier shades as a whole.
  let nx = ry * uz - rz * uy;
  let ny = rz * ux - rx * uz;
  let nz = rx * uy - ry * ux;
  if (ny < 0) {
    nx = -nx;
    ny = -ny;
    nz = -nz;
  }
  const l = Math.hypot(nx, ny, nz) || 1;
  nx = (nx / l) * (1 - bias);
  ny = (ny / l) * (1 - bias) + bias;
  nz = (nz / l) * (1 - bias);
  mb.card(cx, cy, cz, rx, ry, rz, ux, uy, uz, uRange[0], 0, uRange[1], 1, nx, ny, nz);
}

function leafClusterNeedleTop(mb: MB, h: number) {
  // The tip: two upright needle cards.
  for (let i = 0; i < 2; i++) {
    const a = (i / 2) * Math.PI;
    const ca = Math.cos(a);
    const sa = Math.sin(a);
    mbCard(mb, 0, h - 0.9, 0, -sa * 0.7, 0, ca * 0.7, 0, 1.0, 0, NEEDLE_U, 0.5);
  }
}

/** Two crossed upright quads showing a silhouette from the far atlas, a trunk's width from the ground. */
function billboard(width: number, height: number, u: readonly [number, number]): MB {
  const mb = new MB();
  for (let i = 0; i < 2; i++) {
    const a = (i / 2) * Math.PI * 0.5 + 0.4;
    const rx = (Math.cos(a) * width) / 2;
    const rz = (Math.sin(a) * width) / 2;
    mb.card(0, height / 2 - 0.2, 0, rx, 0, rz, 0, height / 2, 0, u[0], 0, u[1], 1, 0.0, 1.0, 0.0);
  }
  return mb;
}

export function makeVariants(): Variant[] {
  const out: Variant[] = [];
  for (let i = 0; i < 5; i++) out.push(oakVariant(101 + i * 17));
  for (let i = 0; i < 4; i++) out.push(pineVariant(301 + i * 29));
  return out;
}

/** A bush: a low ball of leaf clusters (the broad leaves), added to `mb` at a place. */
export function addBush(mb: MB, x: number, y: number, z: number, size: number, r: Rand) {
  for (let i = 0; i < 7; i++) {
    const a = r() * Math.PI * 2;
    const d = r() * size * 0.45;
    leafCluster(mb, x + Math.cos(a) * d, y + size * (0.25 + 0.4 * r()), z + Math.sin(a) * d, size * (0.55 + 0.35 * r()), 3, r);
  }
}

/** A tuft of grass: two crossed upright quads of the grass texture. */
export function addTuft(mb: MB, x: number, y: number, z: number, yaw: number, size: number) {
  for (let i = 0; i < 2; i++) {
    const a = yaw + i * Math.PI * 0.5;
    mb.card(x, y + size * 0.35, z, (Math.cos(a) * size) / 2, 0, (Math.sin(a) * size) / 2, 0, size * 0.35, 0, 0, 0, 1, 1, 0, 1, 0);
  }
}

/** A flower: crossed quads showing one of the atlas's four flowers (0 to 3). */
export function addFlower(mb: MB, x: number, y: number, z: number, yaw: number, size: number, kind: number) {
  const u0 = (kind % 2) * 0.5;
  const v0 = kind < 2 ? 0.5 : 0;
  for (let i = 0; i < 2; i++) {
    const a = yaw + i * Math.PI * 0.5;
    mb.card(x, y + size * 0.5, z, (Math.cos(a) * size) / 2, 0, (Math.sin(a) * size) / 2, 0, size * 0.5, 0, u0, v0, u0 + 0.5, v0 + 0.5, 0, 1, 0);
  }
}
