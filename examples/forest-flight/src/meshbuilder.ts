// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Builds meshes from plain number arrays (positions, normals, uvs, triangles), the cheap way to
// make thousands of vertices: `Mesh.createFlat` takes them as they are.

export class MB {
  pos: number[] = [];
  nrm: number[] = [];
  uv: number[] = [];
  tri: number[] = [];

  get vertexCount() {
    return this.pos.length / 3;
  }

  vert(x: number, y: number, z: number, nx: number, ny: number, nz: number, u: number, v: number): number {
    this.pos.push(x, y, z);
    this.nrm.push(nx, ny, nz);
    this.uv.push(u, v);
    return this.pos.length / 3 - 1;
  }

  /** A tapered tube from `a` to `b`: `rings` + 1 rings of `sides` (radius `ra` to `rb`). uv.v runs along it. */
  tube(ax: number, ay: number, az: number, ra: number, bx: number, by: number, bz: number, rb: number, sides: number, rings: number, uScale = 1, vScale = 1) {
    let dx = bx - ax;
    let dy = by - ay;
    let dz = bz - az;
    const len = Math.hypot(dx, dy, dz) || 1;
    dx /= len;
    dy /= len;
    dz /= len;
    // Two axes across the tube.
    let px = 0;
    let py = 1;
    let pz = 0;
    if (Math.abs(dy) > 0.95) {
      px = 1;
      py = 0;
    }
    let sx = dy * pz - dz * py;
    let sy = dz * px - dx * pz;
    let sz = dx * py - dy * px;
    const sl = Math.hypot(sx, sy, sz) || 1;
    sx /= sl;
    sy /= sl;
    sz /= sl;
    const tx = dy * sz - dz * sy;
    const ty = dz * sx - dx * sz;
    const tz = dx * sy - dy * sx;
    const first = this.vertexCount;
    for (let r = 0; r <= rings; r++) {
      const f = r / rings;
      const cx = ax + (bx - ax) * f;
      const cy = ay + (by - ay) * f;
      const cz = az + (bz - az) * f;
      const radius = ra + (rb - ra) * f;
      for (let s = 0; s <= sides; s++) {
        const a = (s / sides) * Math.PI * 2;
        const ca = Math.cos(a);
        const sa = Math.sin(a);
        const nx = sx * ca + tx * sa;
        const ny = sy * ca + ty * sa;
        const nz = sz * ca + tz * sa;
        this.vert(cx + nx * radius, cy + ny * radius, cz + nz * radius, nx, ny, nz, (s / sides) * uScale, f * len * vScale);
      }
    }
    const row = sides + 1;
    for (let r = 0; r < rings; r++) {
      for (let s = 0; s < sides; s++) {
        const i = first + r * row + s;
        this.tri.push(i, i + row, i + 1, i + 1, i + row, i + row + 1);
      }
    }
  }

  /**
   * A flat card centred at (cx, cy, cz): `rx, ry, rz` is its half-width axis and `ux, uy, uz` its
   * half-height axis. The texture rectangle is [u0, u1] x [v0, v1] (v up). The normal points up and
   * out so a card lights like a leaf, not like a mirror.
   */
  card(cx: number, cy: number, cz: number, rx: number, ry: number, rz: number, ux: number, uy: number, uz: number, u0: number, v0: number, u1: number, v1: number, nx: number, ny: number, nz: number) {
    const a = this.vert(cx - rx - ux, cy - ry - uy, cz - rz - uz, nx, ny, nz, u0, v0);
    const b = this.vert(cx + rx - ux, cy + ry - uy, cz + rz - uz, nx, ny, nz, u1, v0);
    const c = this.vert(cx + rx + ux, cy + ry + uy, cz + rz + uz, nx, ny, nz, u1, v1);
    const d = this.vert(cx - rx + ux, cy - ry + uy, cz - rz + uz, nx, ny, nz, u0, v1);
    // Both windings: the material is double sided, but a single face keeps the vertex count low.
    this.tri.push(a, b, c, a, c, d);
  }

  /** Copies `other` in, turned by `yaw` about y, scaled and moved. */
  append(other: MB, x: number, y: number, z: number, yaw: number, scale: number) {
    const ca = Math.cos(yaw);
    const sa = Math.sin(yaw);
    const base = this.vertexCount;
    for (let i = 0; i < other.pos.length; i += 3) {
      const px = other.pos[i]! * scale;
      const py = other.pos[i + 1]! * scale;
      const pz = other.pos[i + 2]! * scale;
      const nx = other.nrm[i]!;
      const ny = other.nrm[i + 1]!;
      const nz = other.nrm[i + 2]!;
      this.pos.push(x + px * ca + pz * sa, y + py, z - px * sa + pz * ca);
      this.nrm.push(nx * ca + nz * sa, ny, -nx * sa + nz * ca);
    }
    for (let i = 0; i < other.uv.length; i++) this.uv.push(other.uv[i]!);
    for (let i = 0; i < other.tri.length; i++) this.tri.push(other.tri[i]! + base);
  }

  build(): Mesh {
    return Mesh.createFlat({ positions: this.pos, normals: this.nrm, uv: this.uv, triangles: this.tri });
  }
}
