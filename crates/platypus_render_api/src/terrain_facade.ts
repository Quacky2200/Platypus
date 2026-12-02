// facade-when: Terrain
// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

/** Ground from a grid of heights: `const land = Terrain.create(200, 200, 128)`, then
 * `land.setHeights((x, z) => Terrain.fractal(x / 60, z / 60, 5) * 30)` (x and z in metres from
 * its centre). A mesh `width` x `length` metres with `resolution` quads a side, centred on its object,
 * a `MeshCollider` of the same triangles, and the engine's terrain shader (`builtin:terrain`):
 * sand low, grass, snow high and rock on steep slopes, no splat map. `heightAt` gives the ground's
 * height for placing things. Move `gameObject` to place it (it isn't meant to be turned or scaled). */
class Terrain {
  readonly gameObject: GameObject;
  readonly material: Material;
  readonly width: number;
  readonly length: number;
  readonly resolution: number;
  private heights: number[] = [];
  private mesh: Mesh;
  private collider: MeshCollider;

  constructor(width: number, length: number, resolution: number) {
    this.width = Math.max(0.1, width);
    this.length = Math.max(0.1, length);
    this.resolution = Math.max(2, Math.floor(resolution));
    const n = this.resolution;
    for (let i = 0; i < (n + 1) * (n + 1); i++) this.heights.push(0);
    this.material = new Material(new Color(0.3, 0.45, 0.2, 1), Color.black, 0.1);
    this.material.shader = "builtin:terrain";
    this.gameObject = new GameObject("Terrain");
    this.mesh = Mesh.createFlat({ positions: [0, 0, 0, 1, 0, 0, 0, 0, 1], triangles: [0, 2, 1] });
    this.gameObject.addComponent(MeshRenderer, { mesh: this.mesh, material: this.material });
    this.collider = this.gameObject.addComponent(MeshCollider);
    this.setLayers(new Color(0.76, 0.68, 0.48, 1), new Color(0.27, 0.42, 0.17, 1), new Color(0.38, 0.35, 0.32, 1), new Color(0.92, 0.93, 0.96, 1));
    this.setLevels(1, 22, 40, 1.5);
    this.material.setVector("detail", 6, 0.35, 1.5, 0);
    this.rebuild();
  }

  /** Ground `width` x `length` metres with `resolution` quads a side (more: finer hills). */
  static create(width: number, length: number, resolution: number): Terrain {
    return new Terrain(width, length, resolution);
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

  /** One grid point's height (`i` across, `j` along, 0 to `resolution`); call `rebuild` after a
   * batch of them. */
  setHeight(i: number, j: number, height: number): void {
    const n = this.resolution;
    if (i < 0 || j < 0 || i > n || j > n) return;
    this.heights[Math.floor(j) * (n + 1) + Math.floor(i)] = height;
  }

  /** Makes the mesh, its normals and the collider from the heights. */
  rebuild(): void {
    const n = this.resolution;
    const dx = this.width / n;
    const dz = this.length / n;
    const h = (i: number, j: number) => this.heights[Math.min(n, Math.max(0, j)) * (n + 1) + Math.min(n, Math.max(0, i))];
    const positions: number[] = [];
    const normals: number[] = [];
    const uv: number[] = [];
    const points: Vector3[] = [];
    for (let j = 0; j <= n; j++) {
      for (let i = 0; i <= n; i++) {
        const x = (i / n - 0.5) * this.width;
        const z = (j / n - 0.5) * this.length;
        const y = h(i, j);
        positions.push(x, y, z);
        points.push(new Vector3(x, y, z));
        // The slope from the neighbours either side.
        const sx = (h(i + 1, j) - h(i - 1, j)) / (2 * dx);
        const sz = (h(i, j + 1) - h(i, j - 1)) / (2 * dz);
        const len = Math.sqrt(sx * sx + 1 + sz * sz);
        normals.push(-sx / len, 1 / len, -sz / len);
        uv.push(i / n, j / n);
      }
    }
    const triangles: number[] = [];
    for (let j = 0; j < n; j++) {
      for (let i = 0; i < n; i++) {
        const a = j * (n + 1) + i;
        triangles.push(a, a + n + 1, a + 1, a + 1, a + n + 1, a + n + 2);
      }
    }
    this.mesh.setFlat({ positions, normals, uv, triangles });
    this.collider.setMesh(points, triangles, false);
  }

  /** The colours of the four bands: sand (low), grass, rock (steep) and snow (high). */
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
