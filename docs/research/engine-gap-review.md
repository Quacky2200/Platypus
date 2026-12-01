# Engine gap review against Unity and Unreal (2026-12-01)

A review of what Platypus has today against what Unity and Unreal games usually rely on, leaving out the editor and
the items TODO.md already planned. The resulting work is TODO.md "M11 — Engine core gaps". The user's order for it:
threading (physics too), async asset loading, data assets, input actions first; then GPU-driven rendering, generated LODs,
materials and shaders; skinning last.

The basics are broad for a young engine: PBR with tiled / clustered lights, volumetric fog, auto exposure, hot reload, a
debugger (CDP and DAP), multiplayer with rewind physics, spatial audio with zones and portals, GOAP / HTN / flow fields.
The gaps sit in three places: the core architecture (threading, asset loading), the content pipeline (materials, terrain,
data assets), and the gameplay frameworks the big engines ship out of the box.

## What exists today (evidence)

- **Rendering:** forward PBR with a depth pre-pass, tiled lights at 8+ lights and clustered past 1.5 MP (`world/tiles.rs`, CPU
  built). Light caps per quality level (Low 8, Medium 32). Sun CSM, spot and point shadows sharing 24 layers, PCF only.
  Instancing only for consecutive opaque draws of the same mesh and texture; no indirect draws, no GPU or occlusion
  culling (`world/cull.rs` is CPU frustum culling). Manual `LODGroup` with cross-fade; no generated LODs (DESIGN §7.1 mentions
  meshopt, no code). No SSAO, SSR, TAA, decals, terrain, foliage, water, area lights, cookies. Baked probe grid
  (`platypus_bake`), no UV lightmaps. One fixed Standard material; user WGSL only for post effects, which run after
  tonemapping. GPU skinning, 4 weights, no morph targets. CPU particles.
- **Performance architecture:** no ECS (generational arena, `platypus_scene`). Scripts, physics, render submission, UI and
  replication all on one game thread (`docs/README.md` "The frame pipeline"). Exceptions: animators on scoped threads
  (`platypus_animation/src/parallel.rs`), the lighting bake, kira's audio thread, QUIC's tokio runtime. No job system, no
  render thread. Asset loads block the frame they happen in (`docs/assets-and-models.md`); no texture or world streaming
  (audio streams). Benchmarks (`docs/benchmarks.md`): most examples 400-3,400 fps; `crowd` 49 fps with 500-2,000 skinned
  65-bone figures, bone matrices rebuilt every frame.
- **Physics (rapier 0.36):** raycast, raycastAll, overlapSphere; no shape casts, no layer collision matrix. Triggers, contacts,
  CCD, joints, character controller, physics materials. No vehicles, no ragdoll builder. 2D is the 3D world locked to a plane.
  Fixed 60 Hz, at most 5 catch-up ticks; `Time.timeScale` does not scale physics.
- **Animation:** one-layer Animator with parameters, transitions, Any state; 1D blend trees; clip events. No layers or masks,
  IK, root motion, retargeting, morph targets, timeline.
- **AI (`platypus_ai`):** A*, NavGrid, flow fields and swarms, GOAP, HTN, steering. No navmesh, behaviour trees, utility AI,
  sight perception.
- **Audio:** kira mixer with buses, streaming, four DSP effects, zones, occlusion, portals, Doppler. No HRTF, compressor,
  music system.
- **Gameplay:** raw keys / mouse / gamepads, `getAxis`; no action maps or rebinding. `PlayerPrefs` and scene JSON; no save
  games. No localization, tweening, pooling, coroutines (`setTimeout` only), data assets. Prefabs are unlinked copies.
  `CameraFollow` / `CameraOrbit`; no virtual cameras.
- **Shipping:** env-var stage timings and `--bench`, no profiler UI. Local crash reports, no upload. Windows only tested.
  VFS mounts mods last but there is no script-mod story. Steam achievements, stats, lobbies; no Workshop, leaderboards, Cloud.

## Before the editor

These shape formats and APIs the editor will be built on, so retrofitting them later costs more.

1. **Async asset loading.** Load screens, background loading and "not loaded yet" handles. The editor's asset browser and
   Play mode need it too. Texture and world streaming build on it.
2. **Material and shader system.** Games need custom surface shaders (toon, water, dissolve, vertex wind). The material
   asset format (shader plus parameters) should exist before the editor gets a material inspector. A shader graph can
   come later; custom WGSL surface shaders cover most needs.
3. **Data assets** (Unity `ScriptableObject`, Unreal `DataAsset`): typed, inspectable data files for items, weapons,
   enemy stats. `@property` exists on components but not on standalone assets.
4. **Input actions and rebinding:** action maps, contexts, rebinding saved to prefs, controller glyphs; an asset the editor
   will edit.
5. **Save games:** the hot-reload scene serialization exposed to games, with slots and versioned formats (the Watch list
   already notes format versioning).

## Speed

- **Job system and render thread.** A shared worker pool for animation, culling, skinning prep and particles, then render
  command building off the game thread. The largest available win.
- **GPU-driven rendering.** Static batching, then GPU culling writing indirect draws. Needed for foliage and terrain anyway.
- **Generated mesh LODs** at cook time (meshopt), so `LODGroup` works without hand-made levels.
- **Skinning at scale.** Compute skinning and baked vertex-animation textures for crowds (GPU bone matrices are already
  planned).
- **Shader warm-up.** A pipeline cache built at cook time, warmed on load (the Watch list notes compile stutter).
- **Physics off the game thread,** stepping while scripts run and read one tick behind, like Unreal's async physics. Also
  `Time.timeScale` should scale physics (a correctness bug).

## Features most games expect (were not in TODO.md)

| Area | Missing |
|---|---|
| Animation | IK (two-bone, look-at, FABRIK), ragdolls (builder, animation to physics blend), humanoid retargeting, sprite flipbooks |
| Rendering | SSAO, decals, terrain, foliage and grass instancing, water, area lights, light cookies, post effects in HDR |
| Gameplay | Tweening, object pooling, behaviour trees, utility AI, sight perception, coroutines / `setInterval`, event bus |
| Cameras | Virtual cameras: blends, priorities, shake, confiners, dolly tracks |
| Cinematics | A timeline / sequencer for animation, audio, cameras and events |
| Localization | String tables, locale switching, font fallback per language |
| Physics | Vehicles, convex decomposition for dynamic concave colliders |
| Audio | Compressor / limiter, a music system (stems, beat-synced transitions) |
| Shipping | Crash report upload, a mod story, Steam Workshop, leaderboards, Steam Cloud |

## Already planned elsewhere in TODO.md

Navmesh, root motion, animator layers and masks, morph targets, prefab overrides and nesting, shape casts, the collision
matrix, Hi-Z occlusion, SSR, TAA, lightmaps and GI, the profiler, GPU particles and trails, tilemaps and atlases, mobile.
