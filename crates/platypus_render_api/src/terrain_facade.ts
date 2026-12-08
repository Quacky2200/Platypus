// facade-when: Terrain
// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

/** One square of the terrain's mesh: its object and its three levels of detail. */
class TerrainChunk {
  readonly gameObject: GameObject;
  readonly meshes: Mesh[] = [];
  constructor(gameObject: GameObject) {
    this.gameObject = gameObject;
  }
}

/** Ground from a grid of heights: `const land = Terrain.create(200, 200, 128)`, then
 * `land.setHeights((x, z) => Terrain.fractal(x / 60, z / 60, 5) * 30)` (x and z in metres from
 * its centre), or `setHeightsFromImage("assets/island.png", 40)`, or `Terrain.load` of a `.terrain`
 * file the editor's brushes made. Its mesh comes in chunks of 32 cells, each with three levels of
 * detail (skirts hide the seams between them), over a heightfield collider of the same grid; the
 * engine's terrain shader (`builtin:terrain`) colours it sand low, grass, snow high and rock on
 * steep slopes, or by painted layers (`useLayers`, `paint`). `setHole` cuts cells out (a cave's
 * mouth); `sculpt` raises, lowers, smooths and flattens. `heightAt` gives the ground's height for
 * placing things. Move `gameObject` to place it (it isn't meant to be turned or scaled). */
class Terrain {
  readonly gameObject: GameObject;
  readonly material: Material;
  readonly width: number;
  readonly length: number;
  readonly resolution: number;
  private heights: number[] = [];
  private holes: boolean[] = [];
  private holeCount = 0;
  private chunks: TerrainChunk[] = [];
  private chunkCells = 32;
  private chunksAcross = 1;
  private collider: MeshCollider;
  private splat: number[] = [];
  private splatSize = 0;
  private splatTexture: Texture | null = null;

  constructor(width: number, length: number, resolution: number) {
    this.width = Math.max(0.1, width);
    this.length = Math.max(0.1, length);
    this.resolution = Math.max(2, Math.floor(resolution));
    const n = this.resolution;
    for (let i = 0; i < (n + 1) * (n + 1); i++) this.heights.push(0);
    for (let i = 0; i < n * n; i++) this.holes.push(false);
    this.material = new Material(new Color(0.3, 0.45, 0.2, 1), Color.black, 0.1);
    this.material.shader = "builtin:terrain";
    this.gameObject = new GameObject("Terrain");
    this.collider = this.gameObject.addComponent(MeshCollider);
    this.chunkCells = Math.min(32, n);
    this.chunksAcross = Math.ceil(n / this.chunkCells);
    for (let cz = 0; cz < this.chunksAcross; cz++) {
      for (let cx = 0; cx < this.chunksAcross; cx++) {
        const go = new GameObject("Terrain chunk");
        go.setParent(this.gameObject, false);
        const chunk = new TerrainChunk(go);
        const levels: LodLevel[] = [];
        const heights = [0.3, 0.1, 0];
        for (let l = 0; l < 3; l++) {
          const part = new GameObject("Terrain level");
          part.setParent(go, false);
          const mesh = Mesh.createFlat({ positions: [0, 0, 0, 1, 0, 0, 0, 0, 1], triangles: [0, 2, 1] });
          chunk.meshes.push(mesh);
          const r = part.addComponent(MeshRenderer, { mesh, material: this.material });
          levels.push({ screenRelativeTransitionHeight: heights[l], renderers: [r] });
        }
        LODGroup.attach(go).setLODs(levels);
        this.chunks.push(chunk);
      }
    }
    this.setLayers(new Color(0.76, 0.68, 0.48, 1), new Color(0.27, 0.42, 0.17, 1), new Color(0.38, 0.35, 0.32, 1), new Color(0.92, 0.93, 0.96, 1));
    this.setLevels(1, 22, 40, 1.5);
    this.material.setVector("detail", 6, 0.35, 1.5, 0);
    this.material.setVector("layers", 0, 0, 0, 0);
    this.rebuild();
  }

  /** Ground `width` x `length` metres with `resolution` quads a side (more: finer hills). */
  static create(width: number, length: number, resolution: number): Terrain {
    return new Terrain(width, length, resolution);
  }

  /** The terrain a `.terrain` file holds (`toJson`'s text; the editor's terrain brushes save
   * them); a flat 100 m square when the file can't be read. */
  static load(src: string): Terrain {
    return Terrain.fromJson(TerrainCore.readText(src));
  }

  /** A terrain from `toJson`'s text. */
  static fromJson(text: string): Terrain {
    let data: any = null;
    try {
      data = JSON.parse(text);
    } catch (e) {
      data = null;
    }
    if (data == null) {
      return new Terrain(100, 100, 64);
    }
    const t = new Terrain(data.width, data.length, data.resolution);
    const heights: number[] = data.heights;
    const count = (t.resolution + 1) * (t.resolution + 1);
    if (heights != null && heights.length == count) {
      for (let i = 0; i < count; i++) t.heights[i] = heights[i];
    }
    const holes: number[] = data.holes;
    if (holes != null) {
      for (let k = 0; k < holes.length; k++) {
        const c = holes[k];
        if (c >= 0 && c < t.holes.length && !t.holes[c]) {
          t.holes[c] = true;
          t.holeCount++;
        }
      }
    }
    const weights: number[] = data.splat;
    const size: number = data.splatSize;
    if (weights != null && size > 0 && weights.length == size * size * 4) {
      t.splatSize = size;
      t.splat = weights.slice();
      t.uploadSplat();
    }
    t.rebuild();
    return t;
  }

  /** The heights, holes and painted layers as JSON text (for a `.terrain` file and `fromJson`). */
  toJson(): string {
    const holes: number[] = [];
    for (let c = 0; c < this.holes.length; c++) {
      if (this.holes[c]) holes.push(c);
    }
    return JSON.stringify({
      width: this.width,
      length: this.length,
      resolution: this.resolution,
      heights: this.heights,
      holes: holes,
      splatSize: this.splatSize,
      splat: this.splat,
    });
  }

  /** Smooth noise from 0 to 1 at (`x`, `z`) (one bump about every unit). */
  static noise(x: number, z: number): number {
    const hash = (i: number, j: number) => {
      const s = Math.sin(i * 127.1 + j * 311.7) * 43758.5453;
      return s - Math.floor(s);
    };
    const i = Math.floor(x);
    const j = Math.floor(z);
    const fx = x - i;
    const fz = z - j;
    const u = fx * fx * (3 - 2 * fx);
    const v = fz * fz * (3 - 2 * fz);
    const a = hash(i, j);
    const b = hash(i + 1, j);
    const c = hash(i, j + 1);
    const d = hash(i + 1, j + 1);
    return a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v;
  }

  /** `octaves` layers of `noise`, each twice as fine and half as strong: hills with bumps on
   * them, from 0 to 1. */
  static fractal(x: number, z: number, octaves: number): number {
    let sum = 0;
    let weight = 0;
    let amplitude = 1;
    let scale = 1;
    for (let o = 0; o < octaves; o++) {
      sum += Terrain.noise(x * scale + o * 19.3, z * scale - o * 7.7) * amplitude;
      weight += amplitude;
      amplitude *= 0.5;
      scale *= 2;
    }
    return weight > 0 ? sum / weight : 0;
  }

  /** Every height from `fn(x, z)` (metres, from the terrain's centre), then the mesh again. */
  setHeights(fn: (x: number, z: number) => number): void {
    const n = this.resolution;
    for (let j = 0; j <= n; j++) {
      for (let i = 0; i <= n; i++) {
        this.heights[j * (n + 1) + i] = fn((i / n - 0.5) * this.width, (j / n - 0.5) * this.length);
      }
    }
    this.rebuild();
  }

  /** Every height from a heightmap image (grey, 8 or 16 bits; its top row is the terrain's -z
   * edge): black at `low`, white at `low + height` metres. False when it can't be read. */
  setHeightsFromImage(src: string, height: number, low?: number): boolean {
    const n = this.resolution;
    const values = TerrainCore.heightmap(src, n, n);
    if (values.length != (n + 1) * (n + 1)) return false;
    const base = low ?? 0;
    for (let k = 0; k < values.length; k++) this.heights[k] = base + values[k] * height;
    this.rebuild();
    return true;
  }

  /** One grid point's height (`i` across, `j` along, 0 to `resolution`); call `rebuild` after a
   * batch of them. */
  setHeight(i: number, j: number, height: number): void {
    const n = this.resolution;
    if (i < 0 || j < 0 || i > n || j > n) return;
    this.heights[Math.floor(j) * (n + 1) + Math.floor(i)] = height;
  }

  /** A grid point's height (`i` across, `j` along), the nearest edge's beyond the grid. */
  heightOf(i: number, j: number): number {
    const n = this.resolution;
    const ci = Math.min(n, Math.max(0, Math.floor(i)));
    const cj = Math.min(n, Math.max(0, Math.floor(j)));
    return this.heights[cj * (n + 1) + ci];
  }

  /** Cuts cell (`i`, `j`) out of the ground (`hole`) or fills it in: no mesh and no collider
   * there. Call `rebuild` after a batch of them. */
  setHole(i: number, j: number, hole: boolean): void {
    const n = this.resolution;
    if (i < 0 || j < 0 || i >= n || j >= n) return;
    const c = Math.floor(j) * n + Math.floor(i);
    if (this.holes[c] != hole) {
      this.holes[c] = hole;
      this.holeCount += hole ? 1 : -1;
    }
  }

  /** Whether cell (`i`, `j`) is a hole. */
  isHole(i: number, j: number): boolean {
    const n = this.resolution;
    if (i < 0 || j < 0 || i >= n || j >= n) return false;
    return this.holes[Math.floor(j) * n + Math.floor(i)];
  }

  /** The grid point nearest world point (`x`, `z`), as [i, j] (may be outside the grid). */
  gridAt(x: number, z: number): number[] {
    const base = this.gameObject.transform.position;
    const n = this.resolution;
    return [((x - base.x) / this.width + 0.5) * n, ((z - base.z) / this.length + 0.5) * n];
  }

  /** A brush stroke at world point (`x`, `z`) reaching `radius` metres, strongest in the middle:
   * `"raise"` / `"lower"` by `strength` metres, `"smooth"` towards the neighbours' average and
   * `"flatten"` towards the height under the middle (by `strength`, 0 to 1). The mesh and collider
   * follow. */
  sculpt(x: number, z: number, radius: number, strength: number, mode: string): void {
    const n = this.resolution;
    const g = this.gridAt(x, z);
    const ri = (radius / this.width) * n;
    const rj = (radius / this.length) * n;
    const i0 = Math.max(0, Math.floor(g[0] - ri));
    const i1 = Math.min(n, Math.ceil(g[0] + ri));
    const j0 = Math.max(0, Math.floor(g[1] - rj));
    const j1 = Math.min(n, Math.ceil(g[1] + rj));
    if (i0 > i1 || j0 > j1) return;
    const middle = this.heightOf(Math.round(g[0]), Math.round(g[1]));
    const before = this.heights.slice();
    const at = (i: number, j: number) => before[Math.min(n, Math.max(0, j)) * (n + 1) + Math.min(n, Math.max(0, i))];
    for (let j = j0; j <= j1; j++) {
      for (let i = i0; i <= i1; i++) {
        const dx = (i - g[0]) / Math.max(ri, 1e-6);
        const dz = (j - g[1]) / Math.max(rj, 1e-6);
        const d2 = dx * dx + dz * dz;
        if (d2 > 1) continue;
        const fall = (1 - d2) * (1 - d2);
        const k = j * (n + 1) + i;
        const h = before[k];
        if (mode == "raise") {
          this.heights[k] = h + strength * fall;
        } else if (mode == "lower") {
          this.heights[k] = h - strength * fall;
        } else if (mode == "smooth") {
          const avg = (at(i - 1, j) + at(i + 1, j) + at(i, j - 1) + at(i, j + 1)) * 0.25;
          this.heights[k] = h + (avg - h) * Math.min(1, strength) * fall;
        } else if (mode == "flatten") {
          this.heights[k] = h + (middle - h) * Math.min(1, strength) * fall;
        }
      }
    }
    this.rebuildArea(i0, j0, i1, j1);
  }

  /** Paints with textures instead of the height bands: up to four layers, each a texture (or
   * none: white) tinted by `setLayers`' colour of its place (sand, grass, rock, snow), repeating
   * every `tiling[k]` metres; the ground starts as layer 1 everywhere, and `paint` brushes the
   * others on. The layer textures ride in the material's main, detail, emission and occlusion
   * maps. */
  useLayers(textures: (Texture | null)[], tiling: number[]): void {
    this.material.mainTexture = textures.length > 0 ? textures[0] : null;
    this.material.detailAlbedoMap = textures.length > 1 ? textures[1] : null;
    this.material.emissionMap = textures.length > 2 ? textures[2] : null;
    this.material.occlusionMap = textures.length > 3 ? textures[3] : null;
    const t = (k: number) => (tiling.length > k ? Math.max(0.01, tiling[k]) : 4);
    this.material.setVector("tiling", t(0), t(1), t(2), t(3));
    if (this.splatSize == 0) {
      this.splatSize = Math.min(512, this.resolution * 2);
      const s = this.splatSize;
      this.splat = [];
      for (let k = 0; k < s * s; k++) this.splat.push(0, 1, 0, 0);
    }
    this.uploadSplat();
  }

  /** Paints layer `layer` (0 to 3) at world point (`x`, `z`) within `radius` metres, by
   * `strength` (0 to 1) at the middle, fading out to the edge (`useLayers` first). */
  paint(x: number, z: number, radius: number, layer: number, strength: number): void {
    const s = this.splatSize;
    if (s == 0 || layer < 0 || layer > 3) return;
    const base = this.gameObject.transform.position;
    const u = ((x - base.x) / this.width + 0.5) * s;
    const v = ((z - base.z) / this.length + 0.5) * s;
    const ru = (radius / this.width) * s;
    const rv = (radius / this.length) * s;
    for (let b = Math.max(0, Math.floor(v - rv)); b <= Math.min(s - 1, Math.ceil(v + rv)); b++) {
      for (let a = Math.max(0, Math.floor(u - ru)); a <= Math.min(s - 1, Math.ceil(u + ru)); a++) {
        const dx = (a + 0.5 - u) / Math.max(ru, 1e-6);
        const dz = (b + 0.5 - v) / Math.max(rv, 1e-6);
        const d2 = dx * dx + dz * dz;
        if (d2 > 1) continue;
        const w = Math.min(1, strength) * (1 - d2) * (1 - d2);
        const k = (b * s + a) * 4;
        // Towards this layer; the others give way so the weights still add up to 1.
        for (let c = 0; c < 4; c++) {
          const target = c == layer ? 1 : 0;
          this.splat[k + c] += (target - this.splat[k + c]) * w;
        }
      }
    }
    this.uploadSplat();
  }

  /** Layer `layer`'s weight (0 to 1) at world point (`x`, `z`) (0 before `useLayers`). */
  layerAt(x: number, z: number, layer: number): number {
    const s = this.splatSize;
    if (s == 0 || layer < 0 || layer > 3) return 0;
    const base = this.gameObject.transform.position;
    const a = Math.min(s - 1, Math.max(0, Math.floor(((x - base.x) / this.width + 0.5) * s)));
    const b = Math.min(s - 1, Math.max(0, Math.floor(((z - base.z) / this.length + 0.5) * s)));
    return this.splat[(b * s + a) * 4 + layer];
  }

  /** A `keep` for `Grass.create` and `Grass.scatter` (`M11-GRS-02`): grass only where layer
   * `layer` is painted at least `threshold` (0 to 1) strongly, thinning out over a ragged edge
   * where the paint fades: `Grass.create(w, l, 30, (x, z) => land.heightAt(x, z), land.grassMask(1, 0.5))`.
   * Everywhere before `useLayers`. */
  grassMask(layer: number, threshold: number): (x: number, z: number, y: number) => boolean {
    return (x: number, z: number, y: number) => {
      if (this.splatSize == 0) return true;
      // Noise scatters the edge so it isn't a hard line.
      const jitter = (Terrain.noise(x * 3.7 + y * 0.01, z * 3.7) - 0.5) * 0.3;
      return this.layerAt(x, z, layer) >= threshold + jitter;
    };
  }

  private uploadSplat(): void {
    const s = this.splatSize;
    const colors: Color[] = [];
    for (let k = 0; k < s * s; k++) {
      colors.push(new Color(this.splat[k * 4], this.splat[k * 4 + 1], this.splat[k * 4 + 2], this.splat[k * 4 + 3]));
    }
    const old = this.splatTexture;
    this.splatTexture = Texture.create(s, s, colors, { filterMode: "bilinear", wrapMode: "clamp", linear: true, mipmaps: false });
    this.material.setTexture("splat", this.splatTexture);
    this.material.setVector("layers", 1, 0, 0, 0);
    if (old != null) old.destroy();
  }

  /** Makes every chunk's meshes and the collider from the heights. */
  rebuild(): void {
    const n = this.resolution;
    this.rebuildArea(0, 0, n, n);
  }

  /** The chunks touching grid points (`i0`..`i1`, `j0`..`j1`) again, and the collider. */
  private rebuildArea(i0: number, j0: number, i1: number, j1: number): void {
    const c = this.chunkCells;
    const across = this.chunksAcross;
    const cx0 = Math.max(0, Math.floor((i0 - 1) / c));
    const cx1 = Math.min(across - 1, Math.floor((i1 + 1) / c));
    const cz0 = Math.max(0, Math.floor((j0 - 1) / c));
    const cz1 = Math.min(across - 1, Math.floor((j1 + 1) / c));
    for (let cz = cz0; cz <= cz1; cz++) {
      for (let cx = cx0; cx <= cx1; cx++) {
        const chunk = this.chunks[cz * across + cx];
        for (let l = 0; l < 3; l++) {
          this.buildChunk(chunk.meshes[l], cx * c, cz * c, Math.pow(2, l));
        }
      }
    }
    this.buildCollider();
  }

  /** One level of a chunk: grid points every `step` cells from (`x0`, `z0`), triangles where no
   * cell under them is a hole, and a skirt hanging from its edges (hiding seams with a coarser
   * neighbour). */
  private buildChunk(mesh: Mesh, x0: number, z0: number, step: number): void {
    const n = this.resolution;
    const x1 = Math.min(n, x0 + this.chunkCells);
    const z1 = Math.min(n, z0 + this.chunkCells);
    const dx = this.width / n;
    const dz = this.length / n;
    const positions: number[] = [];
    const normals: number[] = [];
    const uv: number[] = [];
    const triangles: number[] = [];
    // The points of this level: every `step`, and always the chunk's last row and column.
    const xs: number[] = [];
    for (let i = x0; i < x1; i += step) xs.push(i);
    xs.push(x1);
    const zs: number[] = [];
    for (let j = z0; j < z1; j += step) zs.push(j);
    zs.push(z1);
    const point = (i: number, j: number, drop: number) => {
      const h = this.heightOf(i, j);
      positions.push((i / n - 0.5) * this.width, h - drop, (j / n - 0.5) * this.length);
      const sx = (this.heightOf(i + 1, j) - this.heightOf(i - 1, j)) / (2 * dx);
      const sz = (this.heightOf(i, j + 1) - this.heightOf(i, j - 1)) / (2 * dz);
      const len = Math.sqrt(sx * sx + 1 + sz * sz);
      normals.push(-sx / len, 1 / len, -sz / len);
      uv.push(i / n, j / n);
      return positions.length / 3 - 1;
    };
    const w = xs.length;
    for (let b = 0; b < zs.length; b++) {
      for (let a = 0; a < w; a++) point(xs[a], zs[b], 0);
    }
    const solid = (ia: number, ib: number, ja: number, jb: number) => {
      if (this.holeCount == 0) return true;
      for (let j = ja; j < jb; j++) {
        for (let i = ia; i < ib; i++) {
          if (this.holes[j * n + i]) return false;
        }
      }
      return true;
    };
    for (let b = 0; b + 1 < zs.length; b++) {
      for (let a = 0; a + 1 < w; a++) {
        if (!solid(xs[a], xs[a + 1], zs[b], zs[b + 1])) continue;
        const p = b * w + a;
        triangles.push(p, p + w, p + 1, p + 1, p + w, p + w + 1);
      }
    }
    // Skirts: each edge's points again, two of this level's cells lower, joined to the edge.
    const drop = Math.max(dx, dz) * step * 2;
    // `cells(k)`: the cells beside segment k ([i0, i1, j0, j1]); none hangs beside a hole.
    const hang = (indices: number[], cells: (k: number) => number[]) => {
      const low: number[] = [];
      for (let k = 0; k < indices.length; k++) {
        const v = indices[k];
        const i = Math.round((positions[v * 3] / this.width + 0.5) * n);
        const j = Math.round((positions[v * 3 + 2] / this.length + 0.5) * n);
        low.push(point(i, j, drop));
      }
      for (let k = 0; k + 1 < indices.length; k++) {
        const c = cells(k);
        if (!solid(c[0], c[1], c[2], c[3])) continue;
        triangles.push(indices[k], low[k], indices[k + 1], indices[k + 1], low[k], low[k + 1]);
        // Both faces, so it shows whichever way the gap is looked through.
        triangles.push(indices[k], indices[k + 1], low[k], indices[k + 1], low[k + 1], low[k]);
      }
    };
    const top: number[] = [];
    const bottom: number[] = [];
    for (let a = 0; a < w; a++) {
      top.push(a);
      bottom.push((zs.length - 1) * w + a);
    }
    const left: number[] = [];
    const right: number[] = [];
    for (let b = 0; b < zs.length; b++) {
      left.push(b * w);
      right.push(b * w + w - 1);
    }
    const lastZ = zs[zs.length - 2];
    const lastX = xs[w - 2];
    hang(top, (k: number) => [xs[k], xs[k + 1], z0, zs[1]]);
    hang(bottom, (k: number) => [xs[k], xs[k + 1], lastZ, z1]);
    hang(left, (k: number) => [x0, xs[1], zs[k], zs[k + 1]]);
    hang(right, (k: number) => [lastX, x1, zs[k], zs[k + 1]]);
    if (triangles.length == 0) {
      // Every cell a hole: one triangle of no size at the chunk's corner.
      const p = [positions[0], positions[1], positions[2]];
      mesh.setFlat({ positions: [p[0], p[1], p[2], p[0], p[1], p[2], p[0], p[1], p[2]], triangles: [0, 1, 2] });
      return;
    }
    mesh.setFlat({ positions, normals, uv, triangles });
  }

  /** The collider: a heightfield of the grid, or (with holes, which a heightfield can't have) a
   * triangle mesh leaving them out. */
  private buildCollider(): void {
    const n = this.resolution;
    if (this.holeCount == 0) {
      this.collider.setHeightfield(this.heights, n, n, this.width, this.length);
      return;
    }
    const points: Vector3[] = [];
    for (let j = 0; j <= n; j++) {
      for (let i = 0; i <= n; i++) {
        points.push(new Vector3((i / n - 0.5) * this.width, this.heights[j * (n + 1) + i], (j / n - 0.5) * this.length));
      }
    }
    const triangles: number[] = [];
    for (let j = 0; j < n; j++) {
      for (let i = 0; i < n; i++) {
        if (this.holes[j * n + i]) continue;
        const a = j * (n + 1) + i;
        triangles.push(a, a + n + 1, a + 1, a + 1, a + n + 1, a + n + 2);
      }
    }
    this.collider.setMesh(points, triangles, false);
  }

  /** The colours of the four bands: sand (low), grass, rock (steep) and snow (high); with
   * painted layers, each layer's tint. */
  setLayers(sand: Color, grass: Color, rock: Color, snow: Color): void {
    this.material.setColorProperty("sand", sand);
    this.material.setColorProperty("grass", grass);
    this.material.setColorProperty("rock", rock);
    this.material.setColorProperty("snow", snow);
  }

  /** Where the bands are: sand up to `sandTop` and snow from `snowStart` (world heights in
   * metres), rock on slopes steeper than `rockSlope` degrees, each fading over `blend` metres. */
  setLevels(sandTop: number, snowStart: number, rockSlope: number, blend: number): void {
    this.material.setVector("levels", sandTop, snowStart, Math.cos((rockSlope * Math.PI) / 180), blend);
  }

  /** The ground's height (world y) at world point (`x`, `z`), on the same triangles as the mesh
   * and collider; the edge's height beyond it. */
  heightAt(x: number, z: number): number {
    const n = this.resolution;
    const base = this.gameObject.transform.position;
    const gx = Math.min(n, Math.max(0, ((x - base.x) / this.width + 0.5) * n));
    const gz = Math.min(n, Math.max(0, ((z - base.z) / this.length + 0.5) * n));
    const i = Math.min(n - 1, Math.floor(gx));
    const j = Math.min(n - 1, Math.floor(gz));
    const fx = gx - i;
    const fz = gz - j;
    const h = (a: number, b: number) => this.heights[(j + b) * (n + 1) + i + a];
    // The cell's two triangles meet along the diagonal from (1, 0) to (0, 1).
    const y = fx + fz <= 1
      ? h(0, 0) + fx * (h(1, 0) - h(0, 0)) + fz * (h(0, 1) - h(0, 0))
      : h(1, 1) + (1 - fx) * (h(0, 1) - h(1, 1)) + (1 - fz) * (h(1, 0) - h(1, 1));
    return base.y + y;
  }
}
