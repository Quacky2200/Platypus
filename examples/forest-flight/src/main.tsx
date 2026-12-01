// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// A forest to fly over, built to show levels of detail for geometry AND textures.
//
// The land is 12 x 12 chunks of 64 m. Every chunk is one LODGroup with three levels, each its own
// meshes and its own textures, dithered into each other so nothing pops:
//   near (< ~120 m):  every tree on its own, with a curved trunk, real branches and a crown of leaf
//                     clusters (or tiers of fir needles) in 512 px bark and 512 x 256 foliage;
//                     the ground in a 512 px texture with a close-up grain map on top;
//   mid  (< ~350 m):  the chunk's trees merged into one trunk mesh and one crown mesh of a few big
//                     cards, in 128 px bark and 128 x 64 foliage; ground in 128 px;
//   far  (< ~1.3 km): the chunk's trees as crossed billboards of a silhouette in a 64 x 32 atlas
//                     (a 32 px tall tree is about the size one is on screen out there); ground in 32 px.
// Grass, flowers and bushes are merged per chunk on their own layers (grass in three, thinning out at 110, 80 and
// 50 m) and drop out past 150 m.
// Near trees sway in the breeze; a river, a pond and a gravel path wind through; the sky is the
// procedural sky with a cloud layer.
//
//   K  near fade: foliage within 4 m of the camera dithers away
//   T  texture mip limit (0 to 3)   A  anti-aliasing 4x / 2x / off   X  LOD cross-fade on or off (off: levels pop)
//   Y  texture levels of detail on or off (off: every level uses the 512 px textures)
//   L  geometry levels of detail on or off (off: everything at full detail)
//   M  texture streaming on or off (on: each texture keeps on the GPU only the mip levels its size on
//      screen needs; the panel shows what it keeps of what it would hold whole)
//   W  wind    S  shadows    G  grass and flowers    C  pause the flight    Z  slow flight    V  height: over the crowns, through them, among the trunks    H  hide the panel

import { addBush, addFlower, addTuft, makeVariants, type Variant } from "./trees.ts";
import { CHUNK, CHUNKS, GROUND_TILE, HALF, WATER_LEVEL, dry, height, pathMesh, terrainChunk } from "./terrain.ts";
import { MB } from "./meshbuilder.ts";
import { fbm2, rng } from "./noise.ts";

/** Chunks nearer than this to the camera (metres) have their trees swaying. */
const SWAY_RANGE = 90;
/** Trees a chunk can hold at most, and how dense the thickest forest is. */
const MAX_TREES = 30;
/** A chunk's size for its LODGroup: its diagonal plus a tree's height. */
const CHUNK_SIZE = 100;
/**
 * The individual near trees of a chunk exist only while the camera is within this many metres of its centre,
 * and go again past `DESPAWN_RANGE` (further, so a chunk on the edge doesn't flicker in and out). The near level
 * starts at about 120 m, so they are built well before they can be seen.
 */
const SPAWN_RANGE = 175;
const DESPAWN_RANGE = 215;
/** Chunks of trees built and torn down per frame at most. */
const SPAWNS_PER_FRAME = 3;

type Stats = {
  fps: number;
  drawn: number;
  culled: number;
  trees: number;
  nearTrees: number;
  swaying: number;
  mip: number;
  aa: number;
  nearFade: boolean;
  fade: number;
  texLod: boolean;
  geoLod: boolean;
  wind: boolean;
  shadows: boolean;
  grass: boolean;
  flying: boolean;
  texMemory: string;
  streaming: boolean;
  streamedMb: number;
  streamedTextures: number;
  loaded: boolean;
};

let pushStats: ((s: Stats) => void) | undefined;
let showPanel = true;

/** A renderer and the materials it uses with texture levels of detail on and off. */
type Swappable = { renderer: MeshRenderer; lod: Material; high: Material };

type Sway = { sway: GameObject; phase: number; strength: number };

type Spot = { x: number; y: number; z: number; v: number; yaw: number; s: number };

class ChunkInfo {
  centre: Vector3;
  chunk!: GameObject;
  group!: LODGroup;
  spots: Spot[] = [];
  /** The levels' renderers that always exist; the near trees' are added while the chunk is close. */
  baseNear: MeshRenderer[] = [];
  midR: MeshRenderer[] = [];
  farR: MeshRenderer[] = [];
  /** The individual near trees, alive only while the camera is within `SPAWN_RANGE` of the chunk. */
  treesRoot: GameObject | null = null;
  treeRenderers: MeshRenderer[] = [];
  treeSwaps: Swappable[] = [];
  swayers: Sway[] = [];
  constructor(centre: Vector3) {
    this.centre = centre;
  }
}

function tex(name: string, linear = false): Texture {
  return Texture.load(`assets/textures/${name}.png`, { filterMode: "trilinear", anisoLevel: 8, linear });
}

function approxMegabytes(textures: Texture[]): string {
  const seen = new Set<Texture>(textures);
  let bytes = 0;
  for (const t of seen) bytes += t.width * t.height * 4 * 1.33;
  return (bytes / 1048576).toFixed(1);
}

class Forest extends Component {
  private chunks: ChunkInfo[] = [];
  private groups: LODGroup[] = [];
  private swappables: Swappable[] = [];
  private camera?: Camera;
  private eye?: GameObject;
  private sun?: Light;
  private water?: Material;
  private clock = 0;
  private flying = true;
  /** 1, or a crawl (Z) so a level of detail's change is the only thing that moves between frames. */
  private speed = 1;
  /** How high the camera flies above the ground (V): over the crowns, through them, or among the trunks. */
  private altitude = 33;
  private wind = true;
  private shadows = true;
  private grass = true;
  private texLod = true;
  private geoLod = true;
  private fade = 0.18;
  private mip = 0;
  private aa = 4;
  /** Foliage within 4 m of the camera dithers away (K). */
  private nearFade = true;
  private foliageMats: Material[] = [];
  private treeCount = 0;
  private nearTrees = 0;
  private frameNo = 0;
  private treeAssets?: {
    meshes: { trunk: Mesh; crown: Mesh; blob: Mesh }[];
    variants: Variant[];
    bark: Material;
    barkHigh: Material;
    leaf: Material;
    leafHigh: Material;
    blob: Material;
  };
  private swaying = 0;
  private fpsSmooth = 60;
  private hudTimer = 0;
  /** Grass thins out with distance in three steps: layers cut at 110, 80 and 50 m, each holding a share of the tufts. */
  private grassLayers: number[] = [];
  private detailLayer = 0;
  private lodTextures: Texture[] = [];
  private highTextures: Texture[] = [];

  override onStart() {
    this.grassLayers = ["Grass", "Grass2", "Grass3"].map((n) => LayerMask.nameToLayer(n));
    this.detailLayer = LayerMask.nameToLayer("Detail");
    QualitySettings.antiAliasing = this.aa;
    // Texture streaming, before the textures load: those loaded from now on stream.
    QualitySettings.streamingMipmapsActive = true;
    this.setupSky();
    this.buildWorld();
    this.buildCamera();
    // The trees round the starting point exist from the first frame.
    this.streamTrees(this.flightAt(0), true);
  }

  private setupSky() {
    QualitySettings.shadowDistance = 140;
    QualitySettings.shadowCascades = 3;
    QualitySettings.shadowResolution = 2048;
    const sunDir = new Vector3(-0.55, 0.42, -0.35).normalized;
    RenderSettings.skybox = {
      zenith: new Color(0.1, 0.27, 0.7, 1),
      horizon: new Color(0.62, 0.74, 0.88, 1),
      ground: new Color(0.25, 0.3, 0.25, 1),
      sunDirection: sunDir,
      sunColor: new Color(14, 12, 9, 1),
      sunSize: 0.6,
    };
    RenderSettings.cloudLayer = { altitude: 1800, coverage: 0.42, opacity: 0.9, size: 2600, softness: 0.55, windSpeed: 7, windDirection: 60 };
    RenderSettings.tonemapping = "aces";
    RenderSettings.bloom = { threshold: 3, intensity: 0.5, scatter: 0.6 };
    RenderSettings.fogMode = "exponentialSquared";
    RenderSettings.fogColor = new Color(0.58, 0.7, 0.84, 1);
    RenderSettings.fogDensity = 0.00085;
    const sun = new GameObject("Sun", { rotation: Quaternion.lookRotation(sunDir.scale(-1)) });
    this.sun = sun.addComponent(Light, { type: "directional", color: new Color(1, 0.92, 0.78, 1), intensity: 1.45, shadows: "soft" });
  }

  private buildWorld() {
    const rand = rng(2026);
    const variants = makeVariants();
    // Each variant's meshes, built once and shared by every tree of that kind.
    const near = variants.map((v) => ({ trunk: v.nearTrunk.build(), crown: v.nearCrown.build(), blob: v.blob.build() }));

    // The textures, one set per level of detail.
    const barkNear = tex("bark_512");
    const barkMid = tex("bark_128");
    const leafNear = tex("foliage_256");
    const leafMid = tex("foliage_64");
    const farTex = tex("far_32");
    const groundNear = tex("ground_512");
    const groundDetail = tex("ground_detail_512");
    const groundMid = tex("ground_128");
    const groundFar = tex("ground_32");
    const gravelNear = tex("gravel_512");
    const gravelFar = tex("gravel_128");
    const grassTex = tex("grass_128");
    const flowerTex = tex("flowers_128");
    this.lodTextures = [barkNear, barkMid, leafNear, leafMid, farTex, groundNear, groundDetail, groundMid, groundFar, gravelNear, gravelFar, grassTex, flowerTex];
    // What "texture levels of detail off" uses everywhere: the biggest of each.
    const farHigh = tex("far_128");
    this.highTextures = [barkNear, leafNear, farHigh, groundNear, groundDetail, gravelNear, grassTex, flowerTex];

    const bark = (t: Texture) => Material.create({ mainTexture: t, smoothness: 0.05 });
    const foliage = (t: Texture, cutoff: number) => {
      const m = Material.create({ mainTexture: t, smoothness: 0.12 });
      m.renderingMode = "cutout";
      m.alphaCutoff = cutoff;
      m.doubleSided = true;
      // Cards within 4 m of the camera dither away: one at the nose would fill the screen many times over.
      m.nearFadeDistance = this.nearFade ? 4 : 0;
      this.foliageMats.push(m);
      return m;
    };
    const ground = (t: Texture, detail: Texture | null) => {
      const m = Material.create({ mainTexture: t, smoothness: 0.04 });
      if (detail) {
        m.detailAlbedoMap = detail;
        m.detailAlbedoMapScale = new Vector2(7, 7);
      }
      return m;
    };
    const matBarkNear = bark(barkNear);
    const matBarkMid = bark(barkMid);
    const matLeafNear = foliage(leafNear, 0.4);
    const matLeafMid = foliage(leafMid, 0.4);
    const matFar = foliage(farTex, 0.5);
    const matFarHigh = foliage(farHigh, 0.5);
    const matGroundNear = ground(groundNear, groundDetail);
    const matGroundMid = ground(groundMid, null);
    const matGroundFar = ground(groundFar, null);
    const matGravelNear = Material.create({ mainTexture: gravelNear, smoothness: 0.1 });
    const matGravelFar = Material.create({ mainTexture: gravelFar, smoothness: 0.1 });
    const matGrass = foliage(grassTex, 0.35);
    const matFlower = foliage(flowerTex, 0.5);
    // Texture levels of detail off: everything in the full-size textures.
    // The solid stand-in for a crown: dark, so it reads as the shaded inside of the leaves.
    const matBlob = Material.create({ color: new Color(0.05, 0.15, 0.035, 1), smoothness: 0 });
    matBlob.doubleSided = true;
    const matBarkHigh = matBarkNear;
    const matLeafHigh = matLeafNear;
    const matGroundHigh = matGroundNear;
    const matGravelHigh = matGravelNear;

    this.treeAssets = { meshes: near, variants, bark: matBarkNear, barkHigh: matBarkHigh, leaf: matLeafNear, leafHigh: matLeafHigh, blob: matBlob };

    const attach = (parent: GameObject, name: string, mesh: Mesh, lod: Material, high: Material, shadows = true) => {
      const go = new GameObject(name, { parent });
      const renderer = go.addComponent(MeshRenderer, { mesh, material: lod, shadowCastingMode: shadows ? "on" : "off" });
      if (lod !== high) this.swappables.push({ renderer, lod, high });
      return renderer;
    };

    for (let cz = 0; cz < CHUNKS; cz++) {
      for (let cx = 0; cx < CHUNKS; cx++) {
        const x0 = -HALF + cx * CHUNK;
        const z0 = -HALF + cz * CHUNK;
        const centre = new Vector3(x0 + CHUNK / 2, height(x0 + CHUNK / 2, z0 + CHUNK / 2), z0 + CHUNK / 2);
        const info = new ChunkInfo(centre);
        this.chunks.push(info);
        // The chunk's object is at its centre, so its LODGroup measures distance to the middle of it; the
        // meshes below are built relative to that.
        const chunk = new GameObject(`Chunk ${cx},${cz}`, { position: centre });
        // (`rand` below keeps the forest the same on every run.)

        // The three levels' renderers.
        const nearR: MeshRenderer[] = [];
        const midR: MeshRenderer[] = [];
        const farR: MeshRenderer[] = [];
        nearR.push(attach(chunk, "Ground", terrainChunk(cx, cz, 32, centre.x, centre.y, centre.z).build(), matGroundNear, matGroundHigh, false));
        midR.push(attach(chunk, "Ground (mid)", terrainChunk(cx, cz, 16, centre.x, centre.y, centre.z).build(), matGroundMid, matGroundHigh, false));
        farR.push(attach(chunk, "Ground (far)", terrainChunk(cx, cz, 4, centre.x, centre.y, centre.z).build(), matGroundFar, matGroundHigh, false));

        // Trees: how many and which, from a density field with clearings.
        const density = fbm2(x0 / 130 + 3, z0 / 130 + 9, 3);
        const wanted = Math.round(MAX_TREES * Math.min(1, Math.max(0, (density - 0.28) * 2.4)));
        const midTrunk = new MB();
        const midCrown = new MB();
        const farMb = new MB();
        const spots: Spot[] = [];
        for (let tries = 0; tries < wanted * 3 && spots.length < wanted; tries++) {
          const x = x0 + rand() * CHUNK;
          const z = z0 + rand() * CHUNK;
          if (!dry(x, z, 0.5)) continue;
          // Not on top of another tree.
          if (spots.some((p) => (p.x - x) ** 2 + (p.z - z) ** 2 < 14)) continue;
          // Fir on the high ground, broad-leaf lower down.
          const high = height(x, z) > 24 ? 0.75 : 0.25;
          const pine = rand() < high;
          const v = pine ? 5 + Math.floor(rand() * 4) : Math.floor(rand() * 5);
          spots.push({ x, y: height(x, z), z, v, yaw: rand() * Math.PI * 2, s: 0.8 + rand() * 0.5 });
        }
        for (const p of spots) {
          const variant: Variant = variants[p.v]!;
          // The tree in the merged levels; the individual near tree is made when the camera comes close.
          const lx = p.x - centre.x;
          const ly = p.y - 0.15 - centre.y;
          const lz = p.z - centre.z;
          midTrunk.append(variant.midTrunk, lx, ly, lz, p.yaw, p.s);
          midCrown.append(variant.midCrown, lx, ly, lz, p.yaw, p.s);
          farMb.append(variant.far, lx, ly, lz, p.yaw, p.s);
          this.treeCount++;
        }
        if (spots.length > 0) {
          midR.push(attach(chunk, "Trunks (mid)", midTrunk.build(), matBarkMid, matBarkHigh, false));
          midR.push(attach(chunk, "Crowns (mid)", midCrown.build(), matLeafMid, matLeafHigh, false));
          farR.push(attach(chunk, "Trees (far)", farMb.build(), matFar, matFarHigh, false));
        }

        // One group per chunk, three levels, dithered into each other.
        // A fixed size and the chunk's own position: nothing to measure each frame. At this size a level
        // lasts to about 120 m, 350 m and 1.6 km on a 62 degree view.
        const group = chunk.addComponent(LODGroup, { size: CHUNK_SIZE, fadeTransitionWidth: this.fade });
        group.setLODs([
          { screenRelativeTransitionHeight: 0.7, renderers: nearR },
          { screenRelativeTransitionHeight: 0.24, renderers: midR },
          { screenRelativeTransitionHeight: 0.052, renderers: farR },
        ]);
        this.groups.push(group);
        info.chunk = chunk;
        info.group = group;
        info.spots = spots;
        info.baseNear = nearR;
        info.midR = midR;
        info.farR = farR;

        // Plants on the ground, merged per chunk: grass, then flowers and bushes.
        // A quarter of the tufts are seen out to 110 m, a quarter to 80 m, half to 50 m: a ramp, not a cliff.
        const grassMbs = [new MB(), new MB(), new MB()];
        const detailMb = new MB();
        for (let i = 0; i < 360; i++) {
          const x = x0 + rand() * CHUNK;
          const z = z0 + rand() * CHUNK;
          if (!dry(x, z, 0.3)) continue;
          addTuft(grassMbs[i % 4 === 0 ? 0 : i % 4 === 1 ? 1 : 2]!, x - centre.x, height(x, z) - 0.05 - centre.y, z - centre.z, rand() * 3.14, 0.9 + rand() * 0.6);
        }
        for (let i = 0; i < 70; i++) {
          const x = x0 + rand() * CHUNK;
          const z = z0 + rand() * CHUNK;
          if (!dry(x, z, 0.3)) continue;
          addFlower(detailMb, x - centre.x, height(x, z) - 0.05 - centre.y, z - centre.z, rand() * 3.14, 0.4 + rand() * 0.25, Math.floor(rand() * 4));
        }
        const bushMb = new MB();
        for (let i = 0; i < 7; i++) {
          const x = x0 + rand() * CHUNK;
          const z = z0 + rand() * CHUNK;
          if (!dry(x, z, 1)) continue;
          addBush(bushMb, x - centre.x, height(x, z) - 0.1 - centre.y, z - centre.z, 1.3 + rand() * 1.1, rand);
        }
        const plants = new GameObject("Plants", { parent: chunk });
        grassMbs.forEach((mb, k) => {
          if (mb.vertexCount === 0) return;
          const go = new GameObject(`Grass ${k}`, { parent: plants });
          go.layer = this.grassLayers[k]!;
          go.addComponent(MeshRenderer, { mesh: mb.build(), material: matGrass, shadowCastingMode: "off" });
        });
        const detailGo = new GameObject("Flowers and bushes", { parent: plants });
        detailGo.layer = this.detailLayer;
        if (detailMb.vertexCount > 0) {
          const flowers = new GameObject("Flowers", { parent: detailGo });
          flowers.layer = this.detailLayer;
          flowers.addComponent(MeshRenderer, { mesh: detailMb.build(), material: matFlower, shadowCastingMode: "off" });
        }
        if (bushMb.vertexCount > 0) {
          const bushes = new GameObject("Bushes", { parent: detailGo });
          bushes.layer = this.detailLayer;
          bushes.addComponent(MeshRenderer, { mesh: bushMb.build(), material: matLeafNear, shadowCastingMode: "off" });
        }
      }
    }

    // The gravel path: a strip per chunk column, in two levels.
    for (let cx = 0; cx < CHUNKS; cx++) {
      const x0 = -HALF + cx * CHUNK;
      const path = new GameObject(`Path ${cx}`);
      const mesh = pathMesh(x0, x0 + CHUNK + 2).build();
      const a = attach(path, "Gravel", mesh, matGravelNear, matGravelHigh, false);
      const b = attach(path, "Gravel (far)", mesh, matGravelFar, matGravelHigh, false);
      path.addComponent(LODGroup, { autoSize: true, fadeTransitionWidth: 0.4 }).setLODs([
        { screenRelativeTransitionHeight: 0.3, renderers: [a] },
        { screenRelativeTransitionHeight: 0.03, renderers: [b] },
      ]);
    }

    // Water: one plane under the whole land; the river and the pond are where the ground dips below it.
    const waterMat = Material.create({ color: new Color(0.5, 0.75, 0.8, 0.82), mainTexture: tex("water_128"), smoothness: 0.96 });
    waterMat.normalMap = tex("water_normal_256", true);
    waterMat.normalScale = 0.7;
    waterMat.mainTextureScale = new Vector2(60, 60);
    waterMat.renderingMode = "fade";
    this.water = waterMat;
    const water = new GameObject("Water", { position: new Vector3(0, WATER_LEVEL, 0), scale: new Vector3((HALF * 2) / 10, 1, (HALF * 2) / 10) });
    water.addComponent(MeshRenderer, { mesh: "plane", material: waterMat, shadowCastingMode: "off" });
  }

  private setLevels(info: ChunkInfo) {
    info.group.setLODs([
      { screenRelativeTransitionHeight: 0.7, renderers: [...info.baseNear, ...info.treeRenderers] },
      { screenRelativeTransitionHeight: 0.24, renderers: info.midR },
      { screenRelativeTransitionHeight: 0.052, renderers: info.farR },
    ]);
  }

  /** Makes the chunk's near trees: a trunk with a solid crown shadow, a crown of leaves, swaying together. */
  private spawnTrees(info: ChunkInfo) {
    const a = this.treeAssets!;
    const root = new GameObject("Trees", { parent: info.chunk });
    info.treesRoot = root;
    for (const p of info.spots) {
      const tree = new GameObject("Tree", {
        position: new Vector3(p.x - info.centre.x, p.y - 0.15 - info.centre.y, p.z - info.centre.z),
        rotation: Quaternion.euler(0, (p.yaw * 180) / Math.PI, 0),
        scale: Vector3.one.scale(p.s),
        parent: root,
      });
      const sway = new GameObject("Sway", { parent: tree });
      const meshes = a.meshes[p.v]!;
      const trunk = sway.addComponent(MeshRenderer, { mesh: meshes.trunk, material: this.texLod ? a.bark : a.barkHigh });
      const crown = new GameObject("Crown", { parent: sway }).addComponent(MeshRenderer, {
        mesh: meshes.crown,
        material: this.texLod ? a.leaf : a.leafHigh,
        // The leaves don't cast shadows (cards speckle); the solid blob does.
        shadowCastingMode: "off",
      });
      const blob = new GameObject("Crown shadow", { parent: sway }).addComponent(MeshRenderer, { mesh: meshes.blob, material: a.blob });
      info.treeRenderers.push(trunk, crown, blob);
      info.treeSwaps.push({ renderer: trunk, lod: a.bark, high: a.barkHigh }, { renderer: crown, lod: a.leaf, high: a.leafHigh });
      info.swayers.push({ sway, phase: (p.x * 12.9898 + p.z * 78.233) % 6.28, strength: a.variants[p.v]!.species === "oak" ? 1 : 0.55 });
    }
    this.nearTrees += info.spots.length;
    this.setLevels(info);
  }

  private despawnTrees(info: ChunkInfo) {
    info.treesRoot?.destroy();
    info.treesRoot = null;
    this.nearTrees -= info.spots.length;
    info.treeRenderers = [];
    info.treeSwaps = [];
    info.swayers = [];
    this.setLevels(info);
  }

  /** Builds the trees of the nearest chunks inside `SPAWN_RANGE` and drops those past `DESPAWN_RANGE`. */
  private streamTrees(cam: Vector3, unlimited: boolean) {
    let builds = unlimited ? 1e9 : SPAWNS_PER_FRAME;
    let drops = unlimited ? 1e9 : SPAWNS_PER_FRAME;
    // With geometry levels of detail off every tree is built (a few chunks a frame), to show what that costs.
    const spawn = this.geoLod ? SPAWN_RANGE : 1e5;
    const despawn = this.geoLod ? DESPAWN_RANGE : 2e5;
    const wanted: { info: ChunkInfo; d2: number }[] = [];
    for (const c of this.chunks) {
      const dx = c.centre.x - cam.x;
      const dz = c.centre.z - cam.z;
      const d2 = dx * dx + dz * dz;
      if (c.treesRoot) {
        if (d2 > despawn * despawn && drops > 0) {
          this.despawnTrees(c);
          drops--;
        }
      } else if (c.spots.length > 0 && d2 < spawn * spawn) {
        wanted.push({ info: c, d2 });
      }
    }
    wanted.sort((a, b) => a.d2 - b.d2);
    for (const w of wanted) {
      if (builds-- <= 0) break;
      this.spawnTrees(w.info);
    }
  }

  private buildCamera() {
    this.eye = new GameObject("Camera", { position: new Vector3(0, 60, 0) });
    this.camera = this.eye.addComponent(Camera, { fieldOfView: 62, nearClipPlane: 0.3, farClipPlane: 3000, clearFlags: "skybox" });
    const far = this.camera.layerCullDistances;
    far[this.grassLayers[0]!] = 110;
    far[this.grassLayers[1]!] = 80;
    far[this.grassLayers[2]!] = 50;
    far[this.detailLayer] = 150;
    this.camera.layerCullDistances = far;
  }

  private applyFade() {
    for (const g of this.groups) g.fadeTransitionWidth = this.fade;
  }

  private applyTextureLods() {
    for (const s of this.swappables) s.renderer.material = this.texLod ? s.lod : s.high;
    for (const c of this.chunks) for (const s of c.treeSwaps) s.renderer.material = this.texLod ? s.lod : s.high;
  }

  private flightAt(t: number): Vector3 {
    const a = t * 0.062;
    const x = Math.cos(a) * 250 + Math.sin(a * 3.1) * 25;
    const z = Math.sin(a) * 215 + Math.cos(a * 2.3) * 25;
    // Well above the tallest tree (a fir can be 21 m): flying through a crown is not a level of detail test.
    const bob = this.altitude > 20 ? 5 : 1.5;
    const y = Math.max(height(x, z) + this.altitude + Math.sin(a * 4.7) * bob, WATER_LEVEL + this.altitude - 3);
    return new Vector3(x, y, z);
  }

  override onUpdate(dt: number) {
    if (input.getKeyDown("KeyC")) this.flying = !this.flying;
    if (input.getKeyDown("KeyZ")) this.speed = this.speed === 1 ? 0.12 : 1;
    if (input.getKeyDown("KeyV")) this.altitude = this.altitude > 20 ? 14 : this.altitude > 8 ? 5 : 33;
    if (input.getKeyDown("KeyW")) this.wind = !this.wind;
    if (input.getKeyDown("KeyH")) showPanel = !showPanel;
    if (input.getKeyDown("KeyG")) {
      this.grass = !this.grass;
      const mask = this.grass ? LayerMask.everything : LayerMask.everything & ~LayerMask.getMask("Grass", "Grass2", "Grass3", "Detail");
      if (this.camera) this.camera.cullingMask = mask;
    }
    if (input.getKeyDown("KeyS")) {
      this.shadows = !this.shadows;
      if (this.sun) this.sun.shadows = this.shadows ? "soft" : "none";
    }
    if (input.getKeyDown("KeyX")) {
      this.fade = this.fade > 0 ? 0 : 0.18;
      this.applyFade();
    }
    if (input.getKeyDown("KeyY")) {
      this.texLod = !this.texLod;
      this.applyTextureLods();
    }
    if (input.getKeyDown("KeyL")) {
      this.geoLod = !this.geoLod;
      for (const g of this.groups) g.forceLod(this.geoLod ? -1 : 0);
    }
    if (input.getKeyDown("KeyK")) {
      this.nearFade = !this.nearFade;
      for (const m of this.foliageMats) m.nearFadeDistance = this.nearFade ? 4 : 0;
    }
    if (input.getKeyDown("KeyA")) {
      this.aa = this.aa === 4 ? 2 : this.aa === 2 ? 1 : 4;
      QualitySettings.antiAliasing = this.aa;
    }
    if (input.getKeyDown("KeyT")) {
      this.mip = (this.mip + 1) % 4;
      QualitySettings.globalTextureMipmapLimit = this.mip;
    }
    if (input.getKeyDown("KeyM")) {
      QualitySettings.streamingMipmapsActive = !QualitySettings.streamingMipmapsActive;
    }

    if (this.flying) this.clock += dt * this.speed;
    const eye = this.eye;
    if (eye) {
      const here = this.flightAt(this.clock);
      const ahead = this.flightAt(this.clock + 1.2);
      eye.transform.position = here;
      eye.transform.rotation = Quaternion.lookRotation(new Vector3(ahead.x - here.x, ahead.y - here.y - 4.5, ahead.z - here.z));
    }

    // Near trees exist only for the chunks the camera is close to.
    this.frameNo++;
    if (eye) this.streamTrees(eye.transform.position, false);

    // The breeze: chunks near the camera sway their trees, half of them each frame (the steps are 30 Hz).
    this.swaying = 0;
    if (eye) {
      const cam = eye.transform.position;
      const t = this.clock;
      for (const c of this.chunks) {
        if (!c.treesRoot) continue;
        const dx = c.centre.x - cam.x;
        const dz = c.centre.z - cam.z;
        if (dx * dx + dz * dz > SWAY_RANGE * SWAY_RANGE) continue;
        for (let k = 0; k < c.swayers.length; k++) {
          const s = c.swayers[k]!;
          this.swaying++;
          if ((k + this.frameNo) % 2 !== 0) continue;
          if (!this.wind) {
            s.sway.transform.localRotation = Quaternion.identity;
            continue;
          }
          const gust = 0.65 + 0.35 * Math.sin(t * 0.37 + c.centre.x * 0.012);
          const a = s.strength * gust * (1.6 * Math.sin(t * 1.5 + s.phase) + 0.8 * Math.sin(t * 2.7 + s.phase * 2.3));
          const b = s.strength * gust * (1.2 * Math.sin(t * 1.2 + s.phase * 1.7) + 0.6 * Math.sin(t * 2.3 + s.phase));
          s.sway.transform.localRotation = Quaternion.euler(a, 0, b);
        }
      }
    }
    if (this.water) {
      this.water.mainTextureOffset = new Vector2(this.clock * 0.012, this.clock * 0.02);
    }

    this.fpsSmooth += (Application.fps - this.fpsSmooth) * Math.min(1, dt * 2);
    this.hudTimer += dt;
    if (this.hudTimer > 0.25 && pushStats) {
      this.hudTimer = 0;
      pushStats({
        fps: this.fpsSmooth,
        drawn: RenderStats.meshes,
        culled: RenderStats.culledMeshes,
        trees: this.treeCount,
        nearTrees: this.nearTrees,
        swaying: this.swaying,
        mip: this.mip,
        aa: this.aa,
        nearFade: this.nearFade,
        fade: this.fade,
        texLod: this.texLod,
        geoLod: this.geoLod,
        wind: this.wind,
        shadows: this.shadows,
        grass: this.grass,
        flying: this.flying,
        texMemory: approxMegabytes(this.texLod ? this.lodTextures : this.highTextures),
        streaming: QualitySettings.streamingMipmapsActive,
        streamedMb: RenderStats.streamedTextureMemory,
        streamedTextures: RenderStats.streamedTextures,
        loaded: true,
      });
    }
  }
}

register({ Forest });

function Line(props: { label: string; value: string; hot?: boolean }) {
  return (
    <box style={{ flexDirection: "row", justifyContent: "space-between", gap: 24 }}>
      <text style={{ color: "#a9b3c3", fontSize: 13 }}>{props.label}</text>
      <text style={{ color: props.hot ? "#ffd479" : "#f0f3f8", fontSize: 13 }}>{props.value}</text>
    </box>
  );
}

function Hud() {
  const [s, setS] = useState<Stats | null>(null);
  pushStats = setS;
  if (!showPanel || !s) return <box />;
  const onOff = (v: boolean) => (v ? "on" : "off");
  return (
    <box style={{ width: "100%", height: "100%", padding: 18, pointerEvents: "none" }}>
      <box style={{ alignSelf: "flex-start", padding: 14, gap: 6, borderRadius: 10, backgroundColor: "rgba(12, 14, 20, 0.72)", flexDirection: "column", width: 330 }}>
        <text style={{ color: "#ffffff", fontSize: 16, fontWeight: 600 }}>Forest flight</text>
        <Line label="Frame rate" value={`${s.fps.toFixed(0)} fps, ${(1000 / Math.max(s.fps, 1)).toFixed(1)} ms`} hot />
        <Line label="Trees (individual near)" value={`${s.trees} (${s.nearTrees})`} />
        <Line label="Swaying" value={`${s.swaying}`} />
        <Line label="Meshes" value={`${s.drawn} drawn, ${s.culled} culled`} />
        <Line label="Texture levels (Y)" value={`${onOff(s.texLod)}, about ${s.texMemory} MB`} hot={s.texLod} />
        <Line
          label="Texture streaming (M)"
          value={s.streaming ? `on, ${s.streamedMb.toFixed(1)} MB in ${s.streamedTextures} textures` : "off: whole"}
          hot={s.streaming}
        />
        <Line label="Mip limit (T) / AA (A)" value={`${s.mip} / ${s.aa}x`} />
        <Line label="Geometry levels (L)" value={onOff(s.geoLod)} />
        <Line label="Near fade (K)" value={onOff(s.nearFade)} />
        <Line label="Cross-fade (X)" value={s.fade > 0 ? `on (${s.fade})` : "off: pops"} />
        <Line label="Wind (W) / Shadows (S)" value={`${onOff(s.wind)} / ${onOff(s.shadows)}`} />
        <Line label="Grass and flowers (G)" value={onOff(s.grass)} />
        <text style={{ color: "#6f7a8c", fontSize: 12, marginTop: 4 }}>C {s.flying ? "pause" : "resume"} flight · H hide this</text>
      </box>
    </box>
  );
}

createRoot().render(<Hud />);
