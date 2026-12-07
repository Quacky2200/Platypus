# Baked lighting

`Lightmapping.bake()` fills a grid of light probes with the scene's static lighting. Surfaces then take
their ambient light from the grid (one 3D texture read) instead of the ambient colour or the sky's
blurriest mip, so bounced light and baked lights cost nothing per frame. This is the first slice of the
M7 "baked lighting" item: probes, not UV lightmaps (see "Not done").

## Pieces

| Where | What |
|---|---|
| `crates/platypus_bake` | The bake itself, with no GPU or engine types. `bake(tris, lights, settings, progress)` returns a `Baked` grid. `bvh.rs` (nearest hit / any hit over two-sided triangles), `rng.rs` (PCG, cosine-weighted directions), `lib.rs` (the path tracer, buried-probe fill, `Baked::sample`) |
| `platypus_engine_api::lightmapping` | The script namespace `Lightmapping`: `setBounds`, `spacing`, `samples`, `bounces`, `bake()`, `clear()`, `isBaking`, `isBaked`, `progress`, `error`. Scripts write a request; the host takes it with `take_request()` and reports with `set_status()` |
| `platypus_render_api` components | `MeshRenderer.contributeGi` (the mesh blocks and bounces light in the bake), `Light.bakeMode` (`realtime` or `baked`), `LODGroup.fadeTransitionWidth` and `autoSize`, `Light.shadowDistance` |
| `platypus_app/src/world_view/bake.rs` | `WorldViews::pump_bake` (once a frame, from `render_sync::sync`): gathers the triangles of active `contributeGi` renderers (primitives or `mesh_data`, through their world matrices; albedo is colour × (1 - metallic), emission is kept) and the baked lights, runs the bake on a `bake` thread, reports progress, keeps the result in `WorldViews::baked` |
| `platypus_render::world::baked` | `BakedLighting { id, data }`, `fits`, the upload to one `Rgba16Float` 3D texture, `WorldRenderer::set_baked` (called by `apply_world_view`; the same `id` is not uploaded twice) |
| `world.wgsl` | `baked_ambient(n, p)`, called from `ambient_light` when `Globals.bake_min.w` is 1 |

## What a probe holds

An *ambient cube*: six colours `F(d)` for `±x, ±y, ±z`. `F(n)` is what the diffuse term multiplies the
surface colour by (`diffuse = albedo * F(n)`), the same convention as the renderer's live lights: a light
adds `color * max(n·l, 0) * falloff`, and sky light of colour `c` gives `c`. The bake therefore uses the
renderer's falloff (`(1 - (d/range)^4)^2 / (1 + d^2)`) and spot smoothstep, so a baked light looks like
the live one it replaces.

Per probe and face: `samples` cosine-weighted rays. A ray that leaves the scene returns the sky (the
scene's ambient colour); one that hits a triangle returns `emission + albedo * (direct + bounce)`, where
`direct` is the baked lights at the hit with shadow rays, and `bounce` is one more cosine ray, up to
`bounces` deep. The baked lights' direct light at the probe itself is added to each face. Probes whose
rays mostly leave through the back of a triangle are inside geometry; they take the mean of the open
probes round them, spreading inward.

## On the GPU

The grid is one 3D texture, `6 * nx` wide: the six faces are blocks along x, each `nx` texels wide.
The shader reads three faces (one per axis, by the normal's signs), each with the hardware's trilinear
filter, and weights them by the normal's squared components. The coordinates are clamped to the centres
of a block's first and last texels, so the filter never blends into the next face. Grids more than
341 probes wide are refused (`Status::Failed`: raise the spacing). A 1×1×1 placeholder is bound when
nothing is baked (`bake_min.w` = 0 keeps the shader on the old path).

## Baked lights

A light with `bakeMode = "baked"` is part of the bake. Until a bake exists it is drawn live like any
other; once `WorldViews::baked` is set it is left out of the view's light list (`views()`), so it is not
counted twice. `clear()` brings it back. Baked lights lose their specular (probes carry diffuse light
only): mixed mode is a follow-up.

## Not done

- UV lightmaps (an atlas per mesh, `Renderer.lightmapIndex`), which need a second UV set in the vertex
  format and an unwrapper; probes can't hold hard shadow edges finer than their spacing.
- Saving a bake with the scene (it is rebuilt by calling `bake()` again).
- Baked specular and reflection probes: a `ReflectionProbe` with `refreshMode: "once"` already captures
  once, but its cubemap is not saved.
- Unity's progressive/GPU baker features: light cookies, area lights, emissive meshes lighting others
  only through the bounce rays (emission works, as a bounce source).
- Dynamic objects are lit by the grid too (it is a volume), but do not contribute to it.

## Tests

`M7-BAKE-01..06` (the bake: sky, shadow, bounce, buried probes, sampling, refusals), `M7-BAKE-07` (half
floats), `M7-BAKE-08` (a GPU render with baked probes), `M7-BAKE-09` (the script API), `M7-BAKE-10` (the
app: a bake to a grid, baked lights leaving the live list).

# LOD cross-fade, shadow distance and `maximumLodLevel`

- `QualitySettings.maximumLodLevel` skips LOD levels more detailed than it (`LodGroup::level`). The
  property is `maximumLodLevel`, not Unity's `maximumLODLevel`: the macro's casing.
- `LODGroup.fadeTransitionWidth` (0 to 1): under each transition height the two levels draw together over
  that share of it (`LodGroup::shown`). `MeshInstance.lod_fade` and `lod_fade_in` pack into
  `GpuMesh.layer.w`; `fs_mesh` discards by a screen-space noise, the level coming in taking the pixels
  the going-out one leaves. No time state, so it follows the camera exactly. Shadows come from both
  levels.
- `Light.shadowDistance` (`Shadows.distance`): a spot or point light whose lit sphere lies wholly past it
  casts no shadow; the sun's cascades stop at the shorter of it and the quality's shadow distance.
- `LODGroup.autoSize`: the group's size is the largest side of the world box round its renderers and
  its reference point that box's centre (`world_view/lod_bounds.rs`; mesh boxes are cached by mesh id and
  vertex count). Skinned meshes use their bind-pose box.

# World pass CPU and light culling (2026-11-13)

- `PLATYPUS_WORLD_TIMES=1` prints average CPU phase times of `WorldViews::views` and the renderer to stderr
  (`platypus_render::world::frame_times`; one relaxed load per mark when off). The `pack` phase also prints its opaque
  parts: `pack: opaque cull` (frustum and fog tests with the batching keys), `pack: opaque sort` and `pack: opaque records`
  (instance records); the plain `pack` line is the rest. At 100k blocks in `examples/draw-calls` (RTX 4050 Laptop,
  1280x720) the parallel cull, sort and records took `pack` from 16.1 to 11.5 ms and the frame from 62.5 to 55.8 ms
  (TODO.md "M11.e GPU-driven rendering" has the table).
- **Pre-cull:** `views()` drops meshes outside the camera frustum before copying them (for the shared entries too: it decides each camera's `shown` places, not a copy) when no light casts shadows, there is
  no mirror or reflection probe, and the mesh is not skinned (`WorldView::precull` counts them, so
  `RenderStats.culledMeshes` still adds up). Casters out of view must still reach the shadow maps, mirrors and probes
  draw from the main view's list, so those cases keep everything.
- **Tiled lights** (`world/tiles.rs`): views with 8 or more lights get per-tile lists (32 px tiles, a light's range sphere
  projected to a tile rectangle; directional lights and spheres that reach the camera plane are in every tile), built on
  the CPU as compressed rows (offsets, then indices) in one storage buffer at globals binding 5 (the fragment stage has
  four storage buffers to spend). `fs_mesh` loops over its tile's slice; the fog volume's light pass still loops over all
  lights. `WorldRenderer::tiled_lights` turns it off for comparisons (`M7-TILE-03` checks the two draw the same pixels).
- **Clusters:** views past 1.5 megapixels also slice the tiles in depth (16 exponential slices from 0.5 m, 128 px tiles;
  `tiles::grid_for`), so a light is only listed where its sphere spans the surface's depth. Small views keep plain 32 px
  tiles. The shader reads the slice count from `Globals.tiles.z`.
- **Instances per camera:** simple renderers keep one `MeshInstance` across frames in the shared list (remade only on a
  component change, a move, a layer or animation-culling change); each camera lists the places it shows. The others
  (skinned, LOD members, mirrored, spot beams) still get a small `Body` per frame and each camera builds the `MeshInstance`
  only for the bodies it keeps (layer, LOD, frustum). The change check walks the shared entries (their scene object
  cached), on the worker pool past 4096 entries; the others are listed apart and walked each frame. When only moves
  happened since last frame (the scene's state version and a digest of the inputs are unchanged), it walks just the moved
  objects' entries from the scene's move journal (`PLATYPUS_MOVED_CHECK=0` disables). Each camera's shown list is also cached
  while the camera and entries stay (`PLATYPUS_SHOWN_CACHE=0` disables). At 100k blocks in `examples/draw-calls` (release,
  windowless `--bench`, RTX 4050) a frame takes 12.8 to 13.3 ms, 16.5 ms with `PLATYPUS_MOVED_CHECK=0` (TODO.md "M11.e").
- **Occlusion culling:** `Camera.useOcclusionCulling` (off by default) culls shared entries hidden behind last frame's depth
  (a Hi-Z pyramid, `docs/world-rendering.md`). `examples/draw-calls` takes `-- --occlusion 1` and the O key.
- **Shadow casters per layer:** each cascade of the sun and each face of a point light draws only the casters whose box reaches
  its own volume (`aabb_past_near`), not every caster of the light.
- **Near fade:** `Material.nearFadeDistance` (metres, 0 off) dithers a surface away close to the camera (perspective views; bits 9 to
  16 of `GpuMesh.layer.w` in tenths of a metre). A leaf card at the camera's nose would otherwise fill the screen many times over:
  in `forest-flight`, flying through crowns, the 99th percentile frame fell from 10.4 to 6.9 ms (640x360) and the worst from 19.9 to
  11.5 ms.
- **Depth pre-pass:** the opaque and cut-out meshes (not skinned, not glowing) are drawn first with `fs_mesh_depth` (the discards
  of `fs_mesh` only, colour masked off), then the main pass draws them with depth `LessEqual` and no writes (`mesh_after`), so each
  pixel is lit once. `WorldRenderer::depth_prepass`, on unless `PLATYPUS_DEPTH_PREPASS=0`. Windowless, 1080p, medians:
  `forest-flight` through the crowns 3.57 to 2.78 ms, among the trunks 3.90 to 2.82 ms (over the crowns 3.19 to 2.84); `baked-hall`
  live lights 1.66 to 1.07 ms (baked 0.91 to 0.88); `world` unchanged. `tools/bench/forest_prepass.sh` and its summary script.
- **`autoSize` cache:** `WorldViews::group_box` keeps each group's box until a renderer's mesh or world matrix changes.
