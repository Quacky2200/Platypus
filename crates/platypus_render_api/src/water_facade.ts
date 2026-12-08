// facade-when: Water
// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

/** A sheet of moving water: `const sea = Water.create(80, 160)`. A square grid `size` metres
 * across (`resolution` quads a side), centred on its object, drawn with the engine's water shader
 * (`builtin:water`): four Gerstner waves, deep colour looking down, lighter at grazing angles and
 * on crests, foam on the highest. The scene under it shows through, bent by the waves and fading
 * into the deep colour with depth, with foam along the shore (`setOptics`); `useReflections`
 * mirrors the scene in it and `setUnderwaterFog` fogs the world below it. Move `gameObject` to
 * place it (it isn't meant to be turned or scaled). `heightAt` gives the surface's height for
 * floating things. */
class Water {
  readonly gameObject: GameObject;
  readonly material: Material;
  private height = 0.35;
  private length = 9;
  private speed = 1;
  private direction = 30;
  private choppiness = 0.6;

  constructor(size: number, resolution: number) {
    this.size = size;
    const n = Math.max(2, Math.floor(resolution));
    const positions: number[] = [];
    const uv: number[] = [];
    const normals: number[] = [];
    const triangles: number[] = [];
    for (let z = 0; z <= n; z++) {
      for (let x = 0; x <= n; x++) {
        positions.push((x / n - 0.5) * size, 0, (z / n - 0.5) * size);
        uv.push(x / n, z / n);
        normals.push(0, 1, 0);
      }
    }
    for (let z = 0; z < n; z++) {
      for (let x = 0; x < n; x++) {
        const a = z * (n + 1) + x;
        triangles.push(a, a + n + 1, a + 1, a + 1, a + n + 1, a + n + 2);
      }
    }
    const mesh = Mesh.createFlat({ positions, normals, uv, triangles });
    this.material = new Material(new Color(0.02, 0.12, 0.18, 1), Color.black, 0.95);
    this.material.renderingMode = "transparent";
    this.material.doubleSided = true;
    this.material.shader = "builtin:water";
    this.gameObject = new GameObject("Water");
    this.gameObject.addComponent(MeshRenderer, { mesh, material: this.material });
    this.setColors(new Color(0.02, 0.12, 0.18, 1), new Color(0.1, 0.38, 0.42, 1));
    this.setFoam(new Color(0.9, 0.95, 0.95, 1), 0.8);
    this.setLook(0.95, 0.75, 0.6);
    this.setOptics(0.6, 1, 0.3);
    this.apply();
  }

  private underwater: GameObject | null = null;
  private size = 0;
  private reflecting = false;

  /** How the scene under the water shows through it (the camera's view, where the world draws
   * the scene first): how murky it is (light lost per metre of water: 0 clear as glass, 2 a
   * muddy river; deep water takes the deep colour), how much the waves bend what is under them
   * (1: natural, 0: not at all), and how far from the shore foam reaches (metres of water depth). */
  setOptics(murk: number, refraction: number, shoreFoam: number): void {
    this.material.setVector("optics", Math.max(0, murk), Math.max(0, refraction), Math.max(0, shoreFoam), 0);
  }

  /** Mirrors the scene in the water (a `Mirror` on its object), the reflection bent by the waves.
   * It costs a render of the scene each frame. */
  useReflections(): void {
    if (!this.reflecting) {
      this.reflecting = true;
      Mirror.attach(this.gameObject);
    }
  }

  /** Fog under the surface: below the still level the world fades into `color` at `density`
   * (a `FogVolume` box `depth` metres deep under the water), so a camera that dives sees murk.
   * A density of 0 takes it away. */
  setUnderwaterFog(color: Color, density: number, depth: number): void {
    if (density <= 0) {
      if (this.underwater != null) {
        this.underwater.enabled = false;
      }
      return;
    }
    if (this.underwater == null) {
      this.underwater = new GameObject("Underwater");
      this.underwater.setParent(this.gameObject, false);
      FogVolume.attach(this.underwater);
    }
    const d = Math.max(0.1, depth);
    this.underwater.enabled = true;
    this.underwater.transform.localPosition = new Vector3(0, -d / 2, 0);
    const fog = FogVolume.findOn(this.underwater);
    fog.size = new Vector3(this.size, d, this.size);
    fog.density = density;
    fog.color = color;
    fog.blendDistance = 0;
  }

  /** Water `size` metres across with `resolution` quads a side (more: smoother waves). */
  static create(size: number, resolution: number): Water {
    return new Water(size, resolution);
  }

  /** The biggest wave's height (metres from the still level to a crest) and length (metres),
   * how fast they travel (1: as in deep water) and which way (degrees about y, 0 along +x). */
  setWaves(height: number, length: number, speed: number, direction: number): void {
    this.height = Math.max(0, height);
    this.length = Math.max(0.1, length);
    this.speed = speed;
    this.direction = direction;
    this.apply();
  }

  /** The colour looking straight down, and the colour at grazing angles and on crests. */
  setColors(deep: Color, shallow: Color): void {
    this.material.setColorProperty("deep", deep);
    this.material.setColorProperty("shallow", shallow);
  }

  /** Foam on the highest crests: its colour and how much (0 none). */
  setFoam(color: Color, amount: number): void {
    this.material.setColorProperty("foam", new Color(color.r, color.g, color.b, Math.max(0, amount)));
  }

  /** How mirror-like (0 to 1), how see-through looking down (1 solid), and how sharp the crests
   * (0 round, 1 sharp). */
  setLook(smoothness: number, opacity: number, choppiness: number): void {
    this.choppiness = Math.min(1, Math.max(0, choppiness));
    this.material.setVector("look", smoothness, opacity, this.choppiness, 0);
  }

  private apply(): void {
    this.material.setVector("waves", this.height, this.length, this.speed, (this.direction * Math.PI) / 180);
  }

  /** The water's height at world point (`x`, `z`) now: what floats there sits at this y. The same
   * waves as the shader's, read where they are (their small sideways sway left out). */
  heightAt(x: number, z: number): number {
    const turns = [0, 0.6, -0.9, 1.7];
    const lengths = [1, 0.61, 0.37, 0.23];
    const heights = [0.5, 0.28, 0.14, 0.08];
    const t = Time.time;
    const base = this.gameObject.transform.position;
    let y = 0;
    for (let i = 0; i < 4; i++) {
      const angle = (this.direction * Math.PI) / 180 + turns[i];
      const dx = Math.cos(angle);
      const dz = Math.sin(angle);
      const wl = Math.max(this.length * lengths[i], 0.05);
      const a = this.height * heights[i];
      const k = (2 * Math.PI) / wl;
      const c = Math.sqrt(9.81 / k) * this.speed;
      y += a * Math.sin(k * (dx * x + dz * z - c * t));
    }
    return base.y + y;
  }
}
