// facade-when: Grass
// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

/** Grass over the ground: `Grass.create(120, 120, 4, (x, z) => land.heightAt(x, z), (x, z, y) => y > 3)`.
 * Tufts of blades scattered `density` to a square metre over `width` x `length` metres around
 * the world's origin, standing on `heightAt` where `keep` allows, merged into a mesh per 16 m
 * chunk (one draw each, culled by chunk). The engine's grass shader (`builtin:grass`) sways the
 * tips in the wind, colours them from root to tip and thins them out with distance. Shadows off.
 * `Grass.scatter` places other things (bushes, rocks, trees) the same way, one object each. */
class Grass {
  readonly root: GameObject;
  readonly material: Material;

  constructor(width: number, length: number, density: number, heightAt: (x: number, z: number) => number, keep: (x: number, z: number, y: number) => boolean) {
    this.material = new Material(Color.white, Color.black, 0.1);
    this.material.renderingMode = "cutout";
    this.material.alphaCutoff = 0.5;
    this.material.doubleSided = true;
    this.material.shader = "builtin:grass";
    this.root = new GameObject("Grass");
    this.setColors(new Color(0.08, 0.16, 0.04, 1), new Color(0.42, 0.62, 0.18, 1));
    this.setWind(0.18, 1.2, 30, 0.6);
    this.setFade(35, 55);
    const chunk = 16;
    const rand = () => Random.range(0, 1);
    const across = Math.ceil(width / chunk);
    const along = Math.ceil(length / chunk);
    for (let cz = 0; cz < along; cz++) {
      for (let cx = 0; cx < across; cx++) {
        const x0 = -width / 2 + cx * chunk;
        const z0 = -length / 2 + cz * chunk;
        const cxm = x0 + chunk / 2;
        const czm = z0 + chunk / 2;
        const positions: number[] = [];
        const normals: number[] = [];
        const uv: number[] = [];
        const triangles: number[] = [];
        const tufts = Math.round(density * chunk * chunk);
        for (let t = 0; t < tufts; t++) {
          const x = x0 + rand() * chunk;
          const z = z0 + rand() * chunk;
          const y = heightAt(x, z);
          if (!keep(x, z, y)) continue;
          const size = 0.7 + rand() * 0.6;
          for (let b = 0; b < 4; b++) {
            // A blade: a narrow triangle turned any way, leaning a little.
            const turn = rand() * Math.PI * 2;
            const w = (0.04 + rand() * 0.03) * size;
            const h = (0.35 + rand() * 0.35) * size;
            const lean = (rand() - 0.5) * 0.25 * h;
            const sx = Math.cos(turn);
            const sz = Math.sin(turn);
            const ox = x - cxm + (rand() - 0.5) * 0.12;
            const oz = z - czm + (rand() - 0.5) * 0.12;
            const first = positions.length / 3;
            positions.push(ox - sx * w, y, oz - sz * w);
            positions.push(ox + sx * w, y, oz + sz * w);
            positions.push(ox - sz * lean, y + h, oz + sx * lean);
            // The blade faces across its width.
            for (let k = 0; k < 3; k++) normals.push(-sz, 0, sx);
            uv.push(0, 0, 1, 0, 0.5, 1);
            triangles.push(first, first + 2, first + 1);
          }
        }
        if (positions.length === 0) continue;
        const go = new GameObject("Grass chunk", { parent: this.root, position: new Vector3(cxm, 0, czm) });
        go.addComponent(MeshRenderer, {
          mesh: Mesh.createFlat({ positions, normals, uv, triangles }),
          material: this.material,
          shadowCastingMode: "off",
        });
      }
    }
  }

  /** Grass over `width` x `length` metres around the origin, `density` tufts a square metre,
   * standing on `heightAt(x, z)` wherever `keep(x, z, y)` says. */
  static create(width: number, length: number, density: number, heightAt: (x: number, z: number) => number, keep: (x: number, z: number, y: number) => boolean): Grass {
    return new Grass(width, length, density, heightAt, keep);
  }

  /** Calls `place(x, y, z)` at up to `count` random spots over `width` x `length` metres around
   * the origin that `keep(x, z, y)` allows (`y` from `heightAt`): for bushes, rocks and trees.
   * The same `seed`, the same spots (it seeds `Random`). How many it placed. */
  static scatter(count: number, width: number, length: number, seed: number, heightAt: (x: number, z: number) => number, keep: (x: number, z: number, y: number) => boolean, place: (x: number, y: number, z: number) => void): number {
    Random.initState(Math.floor(seed));
    const rand = () => Random.range(0, 1);
    let placed = 0;
    for (let i = 0; i < count * 4 && placed < count; i++) {
      const x = (rand() - 0.5) * width;
      const z = (rand() - 0.5) * length;
      const y = heightAt(x, z);
      if (!keep(x, z, y)) continue;
      place(x, y, z);
      placed++;
    }
    return placed;
  }

  /** The colour at the roots and at the tips. */
  setColors(root: Color, tip: Color): void {
    this.material.setColorProperty("root", root);
    this.material.setColorProperty("tip", tip);
  }

  /** How far the tips move (metres), how fast they sway, which way the wind blows (degrees about
   * y) and how strong its gusts are (0 to 1). */
  setWind(strength: number, speed: number, direction: number, gusts: number): void {
    this.material.setVector("wind", strength, speed, (direction * Math.PI) / 180, gusts);
  }

  /** Grass bends away from pusher `index` (0 to 3) at `position` within `radius` metres (a player
   * walking through, a ball rolling): call it each frame as the thing moves; a radius of 0 frees
   * the slot. */
  setPusher(index: number, position: Vector3, radius: number): void {
    const i = Math.floor(index);
    if (i < 0 || i > 3) return;
    this.material.setVector(`push${i}`, position.x, position.y, position.z, Math.max(0, radius));
  }

  /** Blades start thinning out `start` metres from the camera, and are gone by `end`. */
  setFade(start: number, end: number): void {
    this.material.setVector("fade", start, end, 0, 0);
  }
}
