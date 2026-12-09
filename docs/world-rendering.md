# World rendering

Code: [platypus_render/src/world](../crates/platypus_render/src/world/mod.rs) (the GPU pass),
[platypus_app/world_view.rs](../crates/platypus_app/src/world_view.rs) (cameras and planes from scripts),
[platypus_app/panels.rs](../crates/platypus_app/src/panels.rs) (world panels), the drawing and input routing
in [platypus_app/main.rs](../crates/platypus_app/src/main.rs), and
`render_sync.rs` / `native_render.rs` (native registries turned into `WorldViews` ops each frame). The old
script side (`js/engine/src/rendering.ts` and the other `@platypus/engine` files, `render.*` ops sent through
`__platypus_op`, the `__platypus_*` calls back into JS) was deleted with QuickJS on 2026-10-28; the `render.*` ops
below are now the internal vocabulary between the native registries and `WorldViews`. Milestones M5.a and M5.a2. Objects and
components are in [scene-and-objects.md](scene-and-objects.md); the 2D UI renderer is in
[rendering.md](rendering.md). Textures, sprites and glTF models are in
[assets-and-models.md](assets-and-models.md); particles are in [particles.md](particles.md).

The world holds lit meshes (built-in primitives, script meshes, model meshes), quads (planes, sprites,
world panels, particles, halos) and lights. There is no ECS or scene graph on the GPU side: each frame
the app builds a flat `WorldView` per camera.

## The world pass

`WorldRenderer` ([world/mod.rs](../crates/platypus_render/src/world/mod.rs), shader `world.wgsl`) draws
`WorldView`s into a `RenderTarget`:

- `WorldView { camera: WorldCamera, viewport: [x, y, w, h], quads: Vec<WorldQuad>, meshes:
  Vec<MeshInstance>, lights: Vec<Light>, ambient, skybox, clip_plane, probes, fxaa, fog, target_texture, grid, lines, strokes, fills, shapes }`.
  The viewport is normalized, from the top-left of the target. `target_texture` names a render texture
  to draw into instead of the screen (see Render textures). `grid` and `lines` are the editor's ground grid
  and gizmo lines (see Editor grid and gizmo lines). `strokes` are thick 2D lines and `fills` their filled shapes, and `shapes` the per-shape ranges of both (see Thick 2D lines).
- `WorldCamera { view_proj, position, forward, orthographic, clear }`. `WorldCamera::new(world,
  projection, near, far, size, clear)` builds it from the camera's world matrix and a viewport `size`
  in pixels (for the aspect). `Projection` is `Perspective { fov_y_degrees }` or `Orthographic {
  half_height }`.
- `WorldQuad { model, color, texture, uv, additive, order, layer, flat }`. `flat` quads (sprites) write no depth, so
  sprites at one depth are not cut by the rounding error in a tilt (`RDY-RND-03`). The unit quad (-0.5..0.5 in x and y,
  facing +z) is placed by `model`. `color` is linear straight-alpha RGBA that multiplies the texture.
  `uv` is the part of the texture shown. `additive` adds light instead of covering (glows). `order` is
  the sorting order (see below). `layer` (0 to 31) is the object's layer, used by culling masks.
- `MeshInstance { mesh, model, color, emission, smoothness, metallic, unlit, texture, tiling, glow,
  cast_shadows, mirror, layer, maps, specular, mode, alpha_cutoff, double_sided }`. `mesh` is a
  built-in primitive id or a mesh set with `set_mesh`. `color` is linear straight-alpha RGBA;
  `emission` is light the mesh gives off (it lights nothing else); `smoothness` 0..1 is
  1 - roughness and `metallic` 0..1 is Unity's metallic workflow (see Shading); `unlit` ignores lights; `tiling` is scale (xy) and offset (zw), Unity's
  `mainTextureScale`/`mainTextureOffset`. `glow` is `MeshGlow::None`, `Additive` or `Beam`. The material fields are under Materials.
- `WorldTexture` is how quads and meshes name a texture: `Frame(i)` indexes the `textures` slice given
  to the render call (world panels, drawn fresh each frame, premultiplied alpha), and `Asset(id)` is a
  texture the renderer keeps (`set_texture`, straight alpha). `None` is plain colour. `Reflection(i)` is
  set by the renderer itself for a mirror (see Planar mirrors).

`render_views(gpu, target, views, textures)` first updates reflection probes and renders mirrors (below),
then calls `render_views_with`, which does one render pass per target:

1. The target is cleared to black. Parts no view covers stay black.
2. **Cameras draw in order**, which the app sorts by `depth` (lower first), so a higher camera draws
   over a lower one, like Unity's camera depth.
3. For each view, the pass sets the viewport and scissor to its pixel rect (`viewport_px`), then
   draws a fullscreen triangle with the **background fill** (`fs_fill`): the camera's `clear` colour,
   or the sky along each pixel's view ray when the view has `skybox` and there is a sky, replaces the
   colour in the viewport (no blending, depth compare `Always`) and writes depth 1.0. So a later
   camera fully replaces what was under its viewport, and its depth starts fresh.
4. **Opaque meshes** (not `blended()`: no glow, and mode `Opaque` with colour alpha 1, or `Cutout`) are sorted by `(mesh, texture)` and drawn instanced:
   consecutive instances of one mesh and texture are one draw call. Depth test `Less`, depth writes on.
   - In `WorldRenderer::render_views`, rigid (non-skinned) opaque meshes are tested against the frustum and the fog's cull
     distance, and given their batching key (`OpaqueKey`: mesh, textures, both faces, cut-out, skinned, probe), in one pass.
     A view with at least `PARALLEL_INSTANCES` (2048) meshes runs that pass on the engine's worker pool (`platypus_jobs`,
     rayon). Skinned meshes are tested in turn (their boxes and the bone pack are cached in `RefCell`s).
   - Entries are sorted as indices by `(key, place in the view's list)`, the order the old stable sort gave, so frames
     do not change.
   - `gpu_mesh_record` builds the instance record for opaque and see-through meshes alike. Past the same threshold the
     records are written straight into the instance buffer on the pool.
5. **See-through things** (blended meshes: `Fade` or `Transparent` mode, alpha below 1 or a glow; and all quads) are drawn after, back to
   front in one list: first by `order` (lower first; meshes are order 0), then by distance. In a
   perspective view distance is straight-line (squared) to the camera; in an orthographic view it is
   the distance along the view direction, so everything at one depth is equally far, like Unity's 2D
   sorting. Blending is premultiplied alpha.
   - Quads and see-through meshes depth test with `LessEqual` and write depth, so layered sprites at the
     same z do not fight. Culling is off: planes show from both sides.
   - **Glow** (additive quads, `MeshGlow::Additive`, `Beam`) uses its own pipelines with **no depth
     writes**: they light what is behind them and hide nothing. A quad's colour is stored
     premultiplied with zero coverage, so blending just adds it.

Consecutive items with the same mesh or texture and kind draw in one call.

### Thick 2D lines

`WorldView.strokes: Vec<Stroke { a, b, width, color }>` holds one capsule per segment; `width` is in
world units. They come from `LineRenderer2D` through `render.stroke`. One instance per segment: `vs_stroke`
lays a quad along the segment, square to the camera's forward axis, a pixel wider than the line (the pixel
size comes from unprojecting at each end). `fs_stroke` cuts a capsule by signed distance, so edges are
smooth without MSAA and joins and caps are round. Strokes are depth-tested and blended before the
see-through things (so sprites, text and panels show over them) and before the gizmo lines (`M5-RND-24`). Known limits: where see-through segments
overlap they look darker; the width is not scaled by the object.

**Fills.** `WorldView.fills: Vec<FillVertex { position, color }>` holds triangles (three vertices each) in
world space ([fill.rs](../crates/platypus_render/src/world/fill.rs)). `tessellate_fill(points, FillRule)` turns a
closed outline into triangles with lyon. Points that are not finite are skipped, and fewer than three
leave nothing. `FillRule` is `EvenOdd` (the default, GDI's `Alternate`: a crossing star's middle is a hole)
or `NonZero` (GDI's `Winding`: the star is solid). `WorldViews` tessellates when the `render.stroke` op
arrives (in the object's local space) and moves the triangles through the object's matrix each frame. The
fills are drawn by `vs_shape` / `fs_shape` with the strokes, each fill just before its outline, so an outline sits on its fill. Fill
edges are only as smooth as MSAA makes them (an outline hides them). A stroke `width` of 0 draws no
outline, only the fill (`M5-RND-25`).

**Draw order.** `WorldView.shapes: Vec<ShapeRun { fills, strokes }>` gives each shape's range of `fills`
(vertices) and `strokes` (segments). Shapes draw one at a time in that order, each fill then its outline, so a
later shape covers an earlier one whole. Empty `shapes` draws every fill, then every stroke. All of it comes
before the see-through things and after the opaque meshes (still depth-tested). `render.stroke` takes a
final `sortingOrder`; `WorldViews::views` sorts shapes by it, then by component id (creation order), and
builds one run per shape for each camera (`M5-RND-25`).

### Editor grid and gizmo lines

Two optional parts of a view, for the editor's Scene view. Both are left out of mirror and probe renders.

- **Grid** (`WorldView.grid`, from `Camera.sceneGrid`). Drawn after the opaque meshes and before the
  see-through things: a fullscreen triangle (`fs_grid`) that intersects each pixel's view ray with the
  plane y = 0, so there is no geometry. Lines every 1 m and every 10 m are anti-aliased with `fwidth`
  of the plane coordinates, fade with distance, and the X axis is red and the Z axis blue. The shader
  writes `frag_depth` of the hit point, so meshes hide the grid by the normal depth test (`Less`);
  depth is not written, so things drawn after it are unaffected. Rays that miss the plane are discarded.
- **Lines** (`WorldView.lines: Vec<GizmoLine { a, b, color }>`, from `render.gizmos`). Drawn last in
  the view, over everything. One instanced vertex buffer holds the segments; `vs_line` expands each
  to a screen-space quad of constant width (so lines stay thin at any distance), clipping the segment
  to the near plane first. Two pipelines draw the same lines: depth `LessEqual` at full alpha, and
  `Greater` at 0.25 of the alpha, so a line behind a mesh shows faintly. Neither writes depth.

Only the screen's last pass is the **final pass** (`render_views_with(..., final_pass)`): HDR post passes,
bloom, exposure, tonemapping, FXAA and the other post passes run there, in that order. Mirror, probe and render texture renders are ungraded and unsmoothed.

One quad storage buffer and one mesh-instance buffer hold every view's data. A uniform buffer holds a
`GpuGlobals` per view (`view_proj`, background, shadow matrix and settings), picked with a dynamic
offset, and a lights buffer is bound per view. Group 1 is the material (`material_group`, one bind group
per `MaterialKey`): the main texture and sampler, then the normal, metallic, occlusion, emission, detail
and reflection textures (8 bindings; missing maps bind a 1 texel default). Group 2 holds the shadow
arrays, the sky cube and the shadow matrices. Buffers grow to a power of two. `GpuGlobals` also holds
`inv_view_proj` and the viewport (for the skybox), `env` (sky present, intensity, last mip, ambient from
sky), `flags` (draw the sky; target size) and `clip` (the clip plane). Per mesh instance, `GpuMesh`
carries `metallic` and the mirror flag (in `params`) and the probe it uses. The depth textures are
`Depth32Float`, kept per size in a map (the screen, mirrors and probe faces; cleared when it holds
more than 8). `viewport_size(rect, size)` gives a
viewport's pixel size, for a camera's aspect. `render(...)` is the single-camera shortcut.

A 0x0 target returns early.

## Meshes and lights

**Meshes.** [mesh.rs](../crates/platypus_render/src/world/mesh.rs): `MeshData { positions, normals, uvs,
tangents, indices }`. Meshes are right-handed, y up, counter-clockwise front faces, with Unity's sizes (a 1 m
cube, a sphere of radius 0.5, a 2 m capsule, a 10 m plane). `primitive(name)` builds `cube`, `sphere`,
`capsule`, `cylinder`, `plane` and `quad`; every renderer registers them at `PRIMITIVE_BASE +
index` (`primitive_id`). Script and model meshes use ids below `PRIMITIVE_BASE`. `MeshData::complete`
makes up smooth normals, zero UVs and tangents when they are missing (tangents point along increasing u,
`w` gives the bitangent's side, `M5-MAT-01`), and `is_valid` refuses indices that are out
of range or not whole triangles. `beam()` is the open cone for spot-light beams (`BEAM_MESH`). Mesh UVs
run top-down; the shader flips them so tiling works bottom-up like Unity's.

**Shading.** `vs_mesh`/`fs_mesh` in `world.wgsl`. The surface colour is `texture * colour`; opaque meshes
ignore the texture's alpha, see-through ones use it. Shading is metallic-roughness PBR, Cook-Torrance
like Unity's Standard shader:

- `roughness = 1 - smoothness` (clamped to at least 0.045), `f0 = mix(0.04, colour, metallic)`, and the
  diffuse albedo is `colour * (1 - metallic)`. So a metal has tinted reflections and no diffuse.
- Every light in the view adds `(kd + spec * PI) * light colour * N.L`. `spec` is `ggx` (normal
  distribution) times `smith` (Schlick geometry, Unreal's k for direct light) times `fresnel`
  (Schlick) over `4 N.V N.L`; `kd = (1 - fresnel) * albedo`. Diffuse is not divided by pi (light
  intensities are Unity's), so the specular is scaled up by pi to match.
- `LightKind::Directional` (parallel rays along `direction`), `Point` (fades out at `range`), `Spot`
  (a cone with soft edges between an inner and outer angle) and `Pyramid` feed that sum. A `Pyramid` is
  HDRP's pyramid spot: `outer_degrees` across its height, `aspect` times as wide (in tangent), edges
  softened from `inner_degrees`, its width along `right` (the light object's +x, set by the app). A thin
  wide one is a sheet of light (a scanner, a slot). `spot_falloff` in `world.wgsl` gives the cone or
  pyramid falloff, `spot_bound_cos` the cone round it, and `spot_axes` the two axes across the direction
  (the same in `mod.rs`) that the pyramid's turn is measured from. `GpuLight.spot` carries cosines in x/y,
  the aspect in z (0: a cone) and the turn in w.
- **Area lights.** `LightKind::Area { width, height, right }` is a glowing rectangle (Unity's rectangle area light, lit live as in
  HDRP: a window, a light panel, a screen). It shines along `direction` from its front only and fades out at `range`; `right` is the
  width's direction (the light object's +x, set by the app). It is kind 3 on the GPU: its half sizes in `spot.xy`, its turn about the
  facing in `spot.w` (as a pyramid's). The mesh shader's `area_light` uses the representative-point method: the diffuse light comes
  from the rectangle's point nearest the surface, the highlight from where the mirror ray meets the rectangle's plane (clamped onto
  the rectangle, so glossy floors show its shape), mixed by smoothness. The strength is `area / (area + d²)` times the range fade,
  so it stays finite up close. The fog treats it as a point that lights only its front half. Spot falloff and cookies skip it, and
  baking treats it as a point at its centre. Test `M11-AREA-01` (golden).
  - **Diffuse.** A rectangle's diffuse light is its exact polygon form factor (the edge integral, the diffuse case of LTC), so a
    big panel lights a wall by how much of the sky it covers. There are no LTC specular tables (group 1 has no texture slot free), so the
    highlight stays Karis's representative point.
  - **Shadows.** Rectangles and discs cast shadows from one 150 degree map at their centre, facing along `direction` (`shadows.rs`);
    past that the front half's edge is unshadowed. Tubes get a six-face cube, as a point light does (`local_shadow`).
  - **Tube and disc.** `LightKind::Tube` is GPU kind 4: a glowing rod along the object's x (its axis in `direction`), `areaSize` its
    length and radius. It shines all round; its representative point lies on the axis and its strength is that of a point light at the
    tube's surface (`tube_light`). `LightKind::Disc` is kind 5: `areaSize.x` is the diameter; it shines from the front only; its
    representative point is the rectangle's and its strength follows its area (`disc_light`). The fog's facing test follows the kind.
    In the app they are the `tube` and `disc` light types (`world_view.rs`); scripts' `Light.type`.
- Light from all around comes from the environment (below): `albedo * ambient_light(n)` for the diffuse
  and `env_brdf_approx(f0, roughness, N.V) * reflected` for the specular. `env_brdf_approx` is Karis's
  analytic fit of the split-sum environment BRDF, so there is no lookup texture.
- `emission` is added after lighting. Back faces are lit with the flipped normal.
- Shadows scale each light's `N.L` term (see Shadows).

### Skinned meshes

`MeshData` can also hold `joints` and `weights` (four per vertex). A mesh with them gets a second vertex
buffer of `SkinVertex { joints: [u32; 4], weights: [f32; 4] }` (attributes 4 and 5). `MeshInstance::bones`
is `Some((first, count))` for a skinned renderer, pointing into `WorldView::bones`: one matrix per bone,
the bone's world matrix times its inverse bind pose, kept by `WorldViews`' bone cache
(`platypus_app/src/bone_cache.rs`) from the renderer's `Skin`
([animation-3d.md](animation-3d.md#skinned-meshes) has the script side). The list is an `Arc<Vec<Mat4>>`
shared by every view; a skeleton's run is worked out again only when one of its bones moved since it was
built (`Scene::moved_since`: `update_world` moves `Scene::epoch` on, a move stamps the object and all below
it, `M5-OBJ-11`), so a culled crowd costs one check per bone (`M5-CUL-07`). From 4096 bones a frame, the check for moved bones
runs in parallel on the job pool and the stale runs' matrices are worked out on it too, each run into its own slice of the list
(the 1,000-figure crowd's bone work went from 3.3-4.4 to 1.6-1.9 ms a frame). `PLATYPUS_WORLD_TIMES` shows it as `v: bones`.

**Render thread.** The main window is drawn on a long-lived `platypus-render` thread (`platypus_app/src/render_thread.rs`).
`Gfx` keeps the gpu, the window and the last size; the surface, `UiRenderer` and `LazyWorld` (together `Drawn`) live in a
`RenderSlot`. Each frame the game thread syncs the registries and builds owned data (views, panel textures, the draw list with the
FPS overlay), then hands the renderers and a job to the thread, which encodes, submits and presents while the next frame's scripts
run. `RenderSlot::get()` waits for that frame and takes the renderers back at first use: uploads, panels, resizes, screenshots and
secondary windows. Animation culling hears what a frame saw one frame later. A panic on the render thread resumes on the game thread.
On by default; `PLATYPUS_RENDER_THREAD=0` draws on the game thread. Windowless benches: crowd 40-54 to 31-32 ms a frame,
threads 10.9 to 9.1 ms, draw-calls (100k blocks) 17.5 to 14.5 ms.

- The main pass has four extra pipelines (`skinned`: opaque or see-through, one- or two-sided) using
  `vs_mesh_skinned` with the normal `fs_mesh`. Bone matrices go in a storage buffer (binding 4 of the
  mesh group). Only the runs of skinned meshes some pass draws (a view, a mirror, a probe, the shadow maps)
  go in it, each once a frame (`world/bone_pack.rs`: placed by list and run the first time a pass draws one,
  converted then, and each pass uploads only what was placed since; `WorldStats::bones` counts them); the
  instance's `maps.w` carries the packed first bone plus one (0: a rigid mesh).
- `skin_matrix` blends the four bone matrices by weight. The object's own `model` matrix is ignored:
  bones are already in world space.
- The shadow pass has `vs_shadow_skinned` and reads the same packed list, so skinned casters bend the shadow.
  Skinned cut-outs cast solid shadows. Skinned and rigid casters are drawn in separate runs.
- Skinned meshes are frustum culled in every view by their bind-pose box under every bone
  (`WorldRenderer::world_box`; the mesh bounds would be wrong, as bones move away from them). The boxes are cached
  per frame in `skin_boxes` and shared by the shadow pass, `note_seen` and each view (`M5-CUL-05`).
- Renderers with identical bones and bind poses (a crowd of one skeleton) share one run of bone matrices in
  `views()` (`M5-SKN-05`).
- The golden is `M5-RND-21`.

### Materials

`MaterialMaps` and the other `MeshInstance` fields follow Unity's Standard shader. Maps are
`WorldTexture`s, each optional:

- **Normal map** (`normal`, `normal_scale`): tangent space, green up, read as linear data. `vs_mesh` builds
  the tangent frame from the mesh's tangents; `fs_mesh` perturbs the normal.
- **Metallic and smoothness** (`metallic_gloss`): metallic in red and smoothness in alpha. The material's
  metallic is replaced by the map's and its smoothness scales the map's. With `gltf_packing` it is read
  the glTF way: occlusion in red, roughness in green, metallic in blue, multiplying the factors.
- **Occlusion** (`occlusion`, `occlusion_strength`): darkens sky light and reflections only, not direct light.
- **Emission** (`emission`) multiplies the emission colour.
- **Detail** (`detail`, `detail_tiling`) is multiplied over the albedo (x2 in gamma space, so mid grey
  changes nothing) with its own tiling.
- **Specular workflow**: `specular: Some(rgb)` is the head-on reflectance, `metallic` is ignored, the
  albedo is darkened by the specular's strength, and the metallic map is read as sRGB colour (rgb) plus
  smoothness (a). `MaterialKey.metallic_srgb` picks that view.
- **Rendering mode** (`RenderMode`): `Opaque` (a colour alpha below 1 still draws as `Fade`), `Cutout`
  (holes where alpha is below `alpha_cutoff`; the shadow pass has its own entry points,
  `vs_shadow_cutout` / `fs_shadow_cutout`, so shadows get the holes), `Fade` (everything fades) and
  `Transparent` (highlights and reflections stay, for glass). `double_sided` draws back faces too.

### Custom shaders

`Material.shader` names a WGSL file of the game. The mesh shaders in `world.wgsl` build a `Surface`
(albedo, alpha, normal, metallic, smoothness, occlusion, emission, specular) in `surface_at`:
`standard_surface` reads the Unity Standard maps first, then the shader's `surface` hook changes it, and
the engine lights the result. The surface is built before any discard (`dropped`: clip, LOD dither, near
fade), so a custom alpha can cut holes. The standard shader keeps its product order, so its pictures
are unchanged.

A shader file may define four things, and the ones it leaves out get defaults:

- `struct Properties { .. }`: the material's values (`f32`, `i32`, `u32` and their 2-4 component vectors),
  at most 256 bytes. It is bound as the `props` uniform (group 1, binding 8).
- `fn surface(in: SurfaceIn, s: Surface) -> Surface`: `in` has the world position, normal, tangent, UVs,
  screen position, the material colour, `front` and the instance; `s` is the standard surface.
- `fn vertex(v: VertexIn) -> vec3<f32>`: the new world position (`placed`, called by the mesh, depth and
  shadow vertex entry points).

- `fn lighting(li: LightIn) -> LightOut`: how one light shades a pixel. The mesh fragment shader calls it for
  every light. `LightIn` has `surface`, `albedo` and `f0` (after the metallic or specular workflow),
  `roughness`, `normal`, `view` and `light` (unit directions to the eye and the light), `ndl` (the cosine of
  the normal and the light, not clamped, so a toon ramp or wrap lighting reads the dark side), `color` (the
  light's colour times its falloff, shadow and cookie), `world` and `instance`. `LightOut` is the light's
  `diffuse` and `specular`; the engine adds ambient light, reflections and emission, then fog. The standard
  model is `standard_lighting` (Cook-Torrance with Lambert diffuse), which is what `lighting` does by default.

A shader also has two textures of its own, at material bindings 10 and 11 (group 1), visible to the vertex and
fragment stages. It declares them under its own names, such as `@group(1) @binding(10) var ramp:
texture_2d<f32>;`, and samples them with `samp`. `texture_names` in `shader.rs` finds the names. A texture
nobody sets is white.

`g.time.x` is game seconds (`WorldRenderer::time`, set by the app from `Time.time`).

[shader.rs](../crates/platypus_render/src/world/shader.rs) does the work on the CPU:

- `compose` puts the game's WGSL first and `world.wgsl` after it, with the `// <custom-shader>` part
  replaced by `const CUSTOM_SHADER: bool = true;` and defaults for what the game left out, so errors
  name the game's own lines.
- `shader_info` parses and validates the source with naga and turns `Properties` into a list of
  `ShaderProperty { name, kind, offset }` (`kind`: `F32`/`I32`/`U32` with 1-4 components). More than
  `PROPERTIES_SIZE` (256) bytes is an error.
- `pack` writes values by name into the 256-byte uniform.
- `ShadowPipelines` holds the plain, skinned and cut-out shadow pipelines of a shader.

The renderer API is `WorldRenderer::set_shader(gpu, id, source, path)` (returns the properties or the
error text), `remove_shader`, `set_material(gpu, id, shader, bytes)` and `remove_material`. A
`MeshInstance` names its material with `material` (0 is the standard shader), and `MaterialKey.custom`
keeps the bind groups apart. Pipelines are keyed by (shader, format, samples). `set_shader` builds the new
shader's pipelines for every target already in use, so they are not made when it first shows.

**Pipeline cache and warm-up.** [pipeline_cache.rs](../crates/platypus_render/src/world/pipeline_cache.rs)
(`set_folder`, `open`, `save`) keeps the driver's pipeline cache (Vulkan, where the device offers
`PIPELINE_CACHE`) in a file per GPU, named by `wgpu::util::pipeline_cache_key` and written by temp file and
rename. `WorldRenderer::new` opens it; the mesh pipelines and `ShadowPipelines` are built through it.
`save_pipeline_cache` writes it back, `built_pipelines` counts what was built, and `warm_up(gpu, format,
samples)` builds the standard shader's set and every custom shader's. The app sets the folder to the player's
data folder `pipeline-cache/` or `PLATYPUS_PIPELINE_CACHE` (screenshot and bench runs have no prefs folder, so
only the variable gives them one). The cache the renderer opens is shared per device (`pipeline_cache::share`, `for_device`, `is_shared`), so
bloom, post-processing, fog volumes, GPU culling, Hi-Z, skinning, decals, the environment, FXAA and upscaling
build their pipelines through it too. `lazy_world.rs` warms up the HDR format when it builds the renderer, and
`LazyWorld::warm_for(gpu, format, samples)` builds the window's format and the HDR target at the game's MSAA the
first time each pair is seen. `frame_drawn` writes the cache at frame 60 and every 300 frames when more pipelines were built. It is not made at
cook time: a cache belongs to one GPU and driver. On `examples/shaders` (RTX 4050, Vulkan) the first frame took
8.6 s cold and 0.42 s with the file; with the driver's own shader cache warm it is the same either way. Test
`M11-PSO-01`, `M11-PSO-02`.
Shadow casters of a custom shader always take the cut-out way (bind group 1), on the CPU-culled and
GPU-culled paths, so `vertex` and the surface's alpha shape the shadow too.

The app side is [shaders.rs](../crates/platypus_app/src/world_view/shaders.rs) (`Shaders`): it loads each
shader file once, checks it, packs the material values, and queues `ShaderUpload`s that `apply_world_view`
in `main.rs` applies. When a `.wgsl` file changes it reloads the shader and packs the materials again. A material
upload carries its texture slots: the app maps each texture the script set (`Material.setTexture`) to the slot
whose name the shader declared.

**Shader graphs.** A material's `shader` may name a `.shadergraph` file (JSON, asset kind `shader`) instead of
WGSL. [shader_graph.rs](../crates/platypus_render/src/world/shader_graph.rs) `compile` turns it into the WGSL a
game would write (`Properties`, `surface`, `vertex`, the textures at bindings 10 and 11), which then goes through
`shader.rs` like any custom shader. A graph has `properties` (`float` or `color`), up to two `textures`, `nodes`
and `outputs`. There are 26 node types: `add`, `subtract`, `multiply`, `divide`, `mix`, `power`, `min`, `max`,
`step`, `smoothstep`, `sin`, `cos`, `fract`, `floor`, `abs`, `saturate`, `oneMinus`, `negate`, `length`,
`normalize`, `dot`, `swizzle`, `combine`, `noise`, `sample` and `fresnel`. Every value is a `vec4<f32>`. An input
names a node, a property, a built-in (`uv`, `world`, `object`, `normal`, `view`, `time`, `color`, `screen`) or is
a number or a list of up to four. The outputs are `albedo`, `emission`, `alpha`, `smoothness`, `metallic`,
`occlusion` and `vertexOffset`. The editor edits graphs in its Shader Graph panel
([editor.md](editor.md#shader-graph-panel)).
`custom_material` in `render_sync.rs` reads the script's properties; colour properties go through
`colorSpace` like the material's own colours. The script side is under Materials in
[assets-and-models.md](assets-and-models.md#materials-and-meshes). `examples/shaders` shows a dissolve cut-out whose shadow dissolves
too, wind grass (vertex only), a hologram rim, waves on a script grid, world-space stripes, a toon sphere
(`toon.wgsl`: its own `lighting` and a ramp texture) and a flag waving from `flag.shadergraph`. Tests are
`M11-SHD-01`..`06`.

**Built-in shaders.** The engine brings its own shaders: `shader::BUILTINS` lists `(name, source)` pairs and
`builtin(path)` returns the source of a path like `builtin:water` (none for a game file). A material whose `shader`
is `builtin:<name>` gets the engine's source: `world_view/shaders.rs` reads it instead of a game file. They are
`builtin:water`, `builtin:terrain` and `builtin:grass`.

Textures keep two views: `Rgba8UnormSrgb` for colours and a linear `Rgba8Unorm` view of the same data
for maps, chosen per binding. A texture's `srgb` flag (false for `linear` textures) also makes the CPU
mip chain average in linear space. Samplers are keyed by filter, wrap and anisotropy (`SamplerKey`).

**Lights from scripts.** `Light` sends `render.light component object type [r g b] intensity range
spotAngle innerSpotAngle haloSize beamIntensity shadows(none|hard|soft) shadowStrength cullingMask volumetricIntensity spotShape(cone|pyramid) aspectRatio shadowDistance baked cookie cookieSize [areaWidth areaHeight]` (`type`: directional, point, spot or area; the area size is argument 20, default 1 x 1). `Light.spotShape` and `aspectRatio` (default 1) make a spot light a pyramid, `spotAngle` high. `cookie` (argument 18, a texture id, 0 or null for none) and `cookieSize` (19, metres, default 10) are the light's cookie, with `[cookieScrollX cookieScrollY]` (argument 21, one array) sliding a directional one (see "Light cookies"). Colour is
multiplied by intensity before it reaches `Light`. A light shines along its object's -z, like
Unity's. `RenderSettings.ambientLight` sends `render.ambient` (the default is a dim blue-grey).

**Halos.** With `haloSize` above 0 the app adds an additive quad at the light that faces each camera,
using the soft spot texture (`DEFAULT_PARTICLE_TEXTURE`) in the light's hue at steady brightness. It is
pulled half its size towards the camera, so nearby walls do not slice it in two.

**Beams.** With `beamIntensity` above 0 on a spot light, the app adds a `BEAM_MESH` instance with
`MeshGlow::Beam`: a cone as long as the range and as wide as the outer angle, unlit and additive. The
shader (`m.params.y > 1.5`) fades it where the surface turns away from the eye and towards the open end.

## Water

[water.wgsl](../crates/platypus_render/src/world/builtin/water.wgsl) is `builtin:water`, made by `Water.create`
(`docs/platypus-api.md`). Its `Properties`:

- `deep`, `shallow`: the colour looking down, and at grazing angles and on crests.
- `foam`: rgb colour and amount in alpha.
- `waves`: height, length (metres), speed (1 is how deep-water waves travel) and direction (radians).
- `look`: smoothness, opacity and choppiness.
- `optics`: murk (per metre of water crossed), refraction strength and shore-foam depth (metres).

`vertex` lifts the grid with four Gerstner waves. Their turns from the direction are 0, 0.6, -0.9 and 1.7 rad,
their lengths x1, 0.61, 0.37 and 0.23, their heights x0.5, 0.28, 0.14 and 0.08. Each travels at the deep-water
speed `sqrt(9.81 / k)` times `speed`. The steepness is spread over the four so crests don't loop. `surface` takes
the analytic normal of the same sum. The colour mixes `deep` and `shallow` by fresnel and crest height, and foam
covers the highest crests. Alpha is `opacity`, rising to 1 at grazing angles and in foam. The engine's lighting
gives the sun's highlight and the sky's reflection. Test `M11-WAT-01`; `examples/water` shows calm, breeze and
storm seas.

With the scene grab (below) the water shows what is under it. The lookup into `scene` is bent by the wave normal times
`optics.y` (refraction); something in front of the water, nearer than its surface, is not bent. The water crossed
along the view ray is the grab's distance minus the surface's. `exp(-crossed * optics.x)` of the scene comes through, as
emission divided by the pre-exposure, and the albedo fades out as it does; the rest is the water's own colour. Foam
also forms where the water crossed is under `optics.z` metres (the shore). Without a grab (a mirror or probe render, or
a view with no `scene` slot) the water is see-through by opacity as before. Test `M11-WAT-02`.

### The scene grab

[scene_grab.rs](../crates/platypus_render/src/world/scene_grab.rs). A see-through (blended) mesh whose custom material's
shader names one of its two textures `scene` (group 1, binding 10 or 11) makes the frame's world pass two passes:
the opaque meshes, the grid and 2D shapes; then a grab pass; then the see-through things and the gizmo lines. The grab
pass copies the resolved HDR colour (rgb) and each pixel's distance from its view's camera (a, in metres; 0 where nothing
was drawn) into an `Rgba16Float` texture, view by view (up to 16; with MSAA it reads the multisampled depth). Such a
frame forces the HDR target on and keeps its depth. The texture is bound in the `scene` slot (an empty 1x1 where there
is no grab, such as mirror and probe renders), and the bind groups of these materials are made each frame. No new binding
is used: group 1 is at the 16-sampled-texture limit with custom textures.

## Terrain

[terrain.wgsl](../crates/platypus_render/src/world/builtin/terrain.wgsl) is `builtin:terrain`, made by `Terrain.create`
(`docs/platypus-api.md`). Its `Properties`:

- `sand`, `grass`, `rock`, `snow`: the colours of the four bands.
- `levels`: sand's top and snow's bottom (world metres), the cosine of the slope where rock starts, and the width of each fade (metres).
- `detail`: the noise's size (metres), how strongly it shades the colour, and how far it moves the bands (metres).

- `layers`: x is 1 when painted layers replace the bands. `tiling`: metres per repeat of each of the four layer textures.
- `splat` (texture slot, binding 10): the splat map, its uv across the whole terrain.

There is no vertex stage. With `layers.x` on (`Terrain.useLayers`, `M11-TER-04`), `surface` weighs four layers by the splat map (weights divided by their
sum). Each layer is a texture (the material's main, detail, emission and occlusion maps; white without one) sampled by world xz over `tiling`
metres and multiplied by its band's colour (`sand`, `grass`, `rock`, `snow`). Smoothness is 0.15 plus 0.3 of the fourth weight, metallic 0, and emission
and occlusion are left off since those maps hold layers. Otherwise (the bands): `surface` uses the mesh's own normal (the script works it out from the
heights). Grass is the base. Sand mixes in below `levels.x` and snow above `levels.y`, by world height plus a
wobble from value noise (a hash of the cell, smoothed). Rock mixes in where `in.normal.y` falls below `levels.z`, at any
height, with a little noise on the slope. The colour is then shaded by two noise octaves. Smoothness differs per band
(grass 0.1, sand 0.2, rock 0.25, snow 0.45); metallic is 0. Test `M11-WAT-01`; `examples/terrain` shows an island in a sea.

## Grass

[grass.wgsl](../crates/platypus_render/src/world/builtin/grass.wgsl) is `builtin:grass`, made by `Grass.create`
(`docs/platypus-api.md`). Its `Properties`:

- `root`, `tip`: the colour at the roots and at the tips.
- `wind`: strength (how far tips move, metres), speed, direction (radians about y) and gusts (0 to 1).
- `fade`: where blades start thinning out and where none are left (metres from the camera).
- `push0` to `push3`: up to four pushers, each a vec4 (xyz where, w how far in metres; 0 leaves the slot unused), set by `Grass.setPusher`.
  Blades within the radius bend away from the pusher, more at the tip and more the closer it is, and a pusher more than its radius plus a metre above or below a blade leaves it alone.

A blade's height is the mesh's v read bottom-up (`1 - uv.y` in the shader: 0 at the root, 1 at the tip). `vertex` bends a vertex
by `h²` along the wind, so tips move and roots stay: a sway (a sine by place and time, with a per-cell phase) plus a gust, a soft
blob of value noise blown along the wind; a bent tip also drops a little. `surface` mixes `root` to `tip` by height (varied a
little per cell), leans the normal towards up (as a lawn reads from a distance), and fades with distance by a dither: a hash of the
place (stable, not per frame) against how much is kept, written as a cut-out alpha (the material is `cutout`, double-sided,
no shadows). Test `M11-WAT-01` (its properties too); `examples/meadow` is hills under grass in still, breeze and gale winds.

## Sky and environment

`WorldRenderer::set_sky(Option<Sky>)` and [environment.rs](../crates/platypus_render/src/world/environment.rs)
with `env.wgsl`. `Sky { zenith, horizon, ground, sun_direction, sun_color, sun_size }` is a procedural
sky in linear HDR colours (the sun is usually brighter than 1). Scripts set it with
`RenderSettings.skybox` (`ProceduralSky`, all fields optional), which sends `render.sky`; `null` removes it.

- **The map.** When the sky changes, the next render redraws it (`redraw_sky`) into a fresh `EnvMap`: a
  128-texel `Rgba16Float` cube with a full mip chain. `EnvPass::draw_sky` draws `fs_sky` into each face
  (`sky_color`: horizon-to-zenith gradient, a soft step down to the ground, a sun disc with a soft edge and
  a glow) and `blur_mips` fills mips 1.. with a 4-tap box from the mip above, each face on its own (seams
  blur a little differently at face edges). Without a sky the renderer holds a 1-texel black cube, and
  `env.x` is 0.
- **Background.** A camera with `clearFlags: "skybox"` (`render.camera` last argument `skybox`; the
  default `solidColor` sends `color`) sets `WorldView.skybox`. `fs_fill` unprojects each pixel with
  `inv_view_proj` and samples mip 0 along that ray. With no sky it falls back to the camera colour.
- **Cloud layer.** `WorldView.clouds` (`CloudLayer { altitude, size, coverage, opacity, softness, color, offset, fade }`, HDRP's
  cloud layer; `RenderSettings.cloudLayer` sends `render.clouds`) is drawn by `fs_fill` over the background colour or sky
  (`with_clouds`): each ray looking up meets the deck at `altitude`, five octaves of value noise there (scaled by `size`, shifted
  by the wind's `offset`) give cover past `1 - coverage` with soft edges, thick parts a little darker underneath, fading as
  `exp(-t / fade)` along the ray. It is part of the background, so distance fog leaves it alone and height fog covers it.
  `WorldViews::advance_clouds(dt)` moves `offset` by the wind each frame (`M7-CLOUD-01`..`04`).
- **Reflections.** `environment(dir, roughness, ...)` samples the cube along the reflected view
  direction at `lod = sqrt(roughness) * last_mip`, so rough surfaces see the blurry mips. Without a sky it
  returns the view's ambient colour. Everything is multiplied by `environment_intensity`
  (`RenderSettings.reflectionIntensity`).
- **Sky light.** `ambient_light(n)` samples the blurriest mip (about the average sky) along the normal
  instead of the flat `ambient` colour, when there is a sky and `ambient_from_sky` is on
  (`RenderSettings.ambientMode`, `"skybox"` by default; `"color"` keeps `ambientLight`). The app copies
  `sky` and `environment` from `WorldViews` to `WorldRenderer` before each draw (`main.rs`).
- The cube is bound in group 2 with the shadow map; only a probe changes it (see Reflection probes).

## Planar mirrors

A `Mirror` component on an object with a `MeshRenderer` sends `render.mirror component object [nx ny nz]`
(the local normal: with no normal set, +z on a quad `MeshRenderer` and +y otherwise; a written normal wins, `M5-RND-26`). `WorldViews::views` turns it into
`MeshInstance.mirror = Some(Mirror { normal, point })` in world space (the object's matrix applied to the
normal and its origin).

`render_views` handles mirrors before the real pass. The **main view** (biggest viewport) is the only one
reflected:

1. For each mirror mesh in it, `reflection_view` clones the view with: the camera moved by the
   reflection matrix `x - 2 (n . x + d) n`; a clip plane `[n, d + 1e-3]` so only what is in front of the
   mirror is drawn (the hair hides the seam); the projection flipped left to right (`flip * view_proj *
   reflect`) because a reflection reverses triangle winding and the flip reverses it back, so culling
   still works; and all mirror meshes removed (no mirrors in mirrors).
2. `render_views_with` draws that view into its own `Rgba16Float` texture (`reflection_target(k)`,
   one per mirror, the size of the target; bloom is paused). The clip is `clipped()` in the shader, a
   `discard` for any fragment with `dot(clip.xyz, p) + clip.w < 0`.
3. The mirror mesh gets `WorldTexture::Reflection(k)` and `params.w = 1`. In `fs_mesh` its colour is
   white times the mesh colour (the tint), and the specular `reflected` term is read from that texture at
   the **screen position**, mirrored in x within the viewport (`viewport.x * 2 + viewport.z - pos.x`),
   because the reflection was rendered flipped. The usual Fresnel and metallic terms still apply.
4. Other views have `mirror` cleared, so they see the sky (or probe) in the mirror instead.

Each mirror costs one more render of the scene. The mirror must be a flat plane through the object's origin.

The lookup in `fs_mesh` is offset by how far the shading normal leans off the surface's own normal, so normal maps and
water waves ripple the reflection; a flat mirror is unchanged.

## Reflection probes

A `ReflectionProbe` component sends `render.probe component object [sx sy sz] resolution boxProjection
everyFrame` (the size is halved into `half_extents`; resolution is clamped to 16..1024). `WorldViews::views`
gives every camera the active probes as `ReflectionProbe { id, position, half_extents, resolution,
box_projection, render }`. `render` is true when `everyFrame` is on or the probe was asked for:
adding or re-sending the op and `renderProbe()` (`render.probeRender`) put it in `probe_requests`, and
the app clears that set after each draw (`probes_rendered`). So `refreshMode: "viaScripting"` renders
when added and on `renderProbe()`.

- **Capture.** `update_probes` runs first in `render_views`, using the main view's probe list. Probes no
  longer listed lose their cubemap. A probe is captured when it has no map of the right size or `render`
  is set: six views of the main view's world from `position` (90 degree perspective, near 0.05, far 1000,
  `face_camera(face)` for direction and up) are each drawn into one shared `Rgba16Float` 2D target per
  face size. `EnvPass::copy_face` copies it into the cube face, flipping x (`fs_copy_flip`: a camera's
  image and a cube face are mirror images). Then `blur_mips` fills the chain. Probe views have no probes
  and no mirrors, so they see the sky there.
- **Which probe a mesh uses.** `probe_for`: the smallest-volume probe with a captured map whose box holds
  the mesh's centre (`model.w_axis`). No probe: the sky. The choice goes into `GpuMesh.probe` and
  `probe_box` (centre and mip count, half extents and box-projection flag). Runs of opaque meshes are
  split by probe id, so each run binds that probe's cube in group 2 (`lighting_group`, one bind group per
  probe map).
- **Box projection.** With `box_projection`, `environment` intersects the reflected ray with the probe's
  box from the shaded point and samples the cube towards that hit as seen from the probe centre, so walls
  line up and floors look grounded. Without it the probe acts as infinitely far.
- **Sampling.** `lod = sqrt(roughness) * (mips - 1)` of the probe's cube, times `environment_intensity`.
  A probe replaces only the specular reflection; diffuse sky light still comes from the sky.

## Shadows

[shadows.rs](../crates/platypus_render/src/world/shadows.rs). `WorldRenderer::draw_shadows` plans and draws
all shadow maps **once a frame**, from the main screen view (the biggest viewport, not a render
texture's). Every view drawn that frame reads the same maps: other cameras, mirrors, probe faces and
render textures. Casters are the main view's opaque and cutout meshes with `cast_shadows` on (cutout
casters keep their holes).

`shadows::plan(camera, lights, settings)` returns a `ShadowPlan`: a `ShadowSlot` per casting light (a light
with `Shadows { soft, strength }`, strength above 0), a matrix per map, and texel sizes for the normal
offset.

- **Sun.** The first directional light with shadows gets `shadow_cascades` (1 to 4) cascades in a
  `Depth32Float` array of `shadow_resolution` texels. With 2 or more, the main camera's view out to
  `shadow_distance` is split into slices that grow with distance, each fitted with a sphere and an
  orthographic map, moved in whole texels so edges do not crawl. One cascade is a single sphere that
  distance across in front of the camera.
- **Spot and point lights.** A spot light gets one perspective map (a little wider than its cone; for a pyramid, than the cone round its corners, `bounding_degrees`), a
  point light a cube of six 90 degree maps (faces +x, -x, +y, -y, +z, -z). They share a second array at
  half the sun's resolution with at most `MAX_LOCAL_LAYERS` (24) layers. Lights are taken nearest the
  camera first and a light that no longer fits goes without. The maps reach the light's `range`.
- `ShadowArray` holds each texture array: one view to sample, one per layer to draw into. Arrays are
  recreated when the size or layer count changes. `GpuLight.shadow` carries the slot's first matrix
  index, strength, filter radius and texel size; `shadow_matrices` is a storage buffer in group 2.
- **Shader.** `sun_shadow` takes the first cascade whose map holds the point (offset along the normal by
  1.5 texels); `local_shadow` picks the cube face from the direction to the light (the offset grows with
  distance). Both use `pcf`, a (2r + 1)^2 box of comparison samples, and mix the result with 1 by the
  strength. Outside every map a point is lit.
- `WorldStats::shadow_maps` counts the maps drawn in the frame (`M5-RND-20` checks 4 + 1 + 6).
- Scripts set the distance, size and cascades with `QualitySettings.shadowDistance` (default 25 m),
  `shadowResolution` (default 2048, 256 to 8192) and `shadowCascades` (1, 2 or 4; Low 1, Medium 2, High and
  Ultra 4): `render.shadowSettings 0 distance resolution cascades`. The app copies them to `WorldRenderer`
  before each draw.

Each `MeshInstance` has `cast_shadows` (`MeshRenderer.shadowCastingMode`, `on` / `off`): opaque runs are
grouped by it too, and the shadow pass draws only the casting ones.

## Bloom and post-processing

[bloom.rs](../crates/platypus_render/src/world/bloom.rs) and `bloom.wgsl`, [fxaa.rs](../crates/platypus_render/src/world/fxaa.rs).
Post effects run only in the screen's **final pass**.

**Bloom.** `RenderSettings.bloom` (`{ threshold, intensity, scatter }`, default off) sends `render.bloom`; the
app sets `WorldRenderer::bloom`. With bloom on (`intensity` above 0), `render_views` draws the world into an
`Rgba16Float` texture (`HDR_FORMAT`), so emission and hot lights can be brighter than white.
`BloomPass::encode` picks the bright parts above `threshold` (with a soft knee), blurs them down a chain
of half-size textures (at most 7 levels, fewer for small targets) and back up. `scatter` sets how far the
blur spreads. Pipelines are cached per colour format and the textures per size.

**Exposure and tonemapping.** `Grading { exposure, tonemapping }` is applied after bloom by `fs_grade`
as the HDR texture is copied to the target. `Tonemapping` is `None` (clipped at white), `Neutral`
(Khronos PBR Neutral: colours kept until a soft shoulder) or `Aces` (filmic). Exposure multiplies the light
by 2 to the stops. `RenderSettings.tonemapping` (`"none"`, `"neutral"`, `"aces"`) and `postExposure` (stops,
-10 to 10) send `render.post 0 postExposure tonemapping`; the app sets `WorldRenderer::grading`. A
non-identity grading also draws through the HDR texture.

**Auto exposure.** `Grading.auto_exposure: Option<AutoExposure>` (`min_ev` -10, `max_ev` 20, `compensation` 0,
`speed_dark_to_light` 3, `speed_light_to_dark` 1) adapts the exposure to the view, like HDRP's Automatic mode.
The HDRP-style settings are in `AutoExposure`; the state is per camera.

- **Per camera.** Each `WorldView` has an `exposure_key`; the app sets it to the camera's id. `BloomPass` keeps
  `eyes: HashMap<u32, Eye>`. An `Eye` has a 16-byte `meter` storage buffer (x: the adapted exposure in stops,
  y: 1 once set, z: the metered EV100), a `ViewParams` uniform (`rect` in uv, `weight`, `snap`, `hold`), a
  `MAP_READ` staging buffer for read-back and a blend `weight` (0..1). `encode` takes an `ExposureView { key,
  rect }` per view: the biggest first (drawn over everything), the others with scissor rects. The meter
  compute runs once per view over its own rect; the prefilter and the composite draw per view with that
  view's eye. An eye unused for 600 frames is dropped. HDR textures are still cached per size, but no longer
  hold the meter. Split screens each adapt to what they show. Test `M7-EXP-02`.
- **Metering.** `cs_meter` (one workgroup of 256) bins the log2 luminance of a 64x64 grid of the view's rect
  into a 256-bin histogram (-16..+16). Samples are weighted by `Metering`: `Average` (all alike),
  `CenterWeighted` (`exp(-|d|^2*6)`, the default) or `Spot` (a circle of radius 0.12 in the middle). The
  average is taken between `low_percent` and `high_percent` of the histogram (0 and 100 by default). That
  becomes EV100 (+3), clamped to `min_ev..max_ev`, and gives the target stops `-ev - log2(1.2) +
  compensation` (HDRP's `1/(1.2*2^EV100)`). Test `M7-EXP-03`.
- **Soft floor and curve.** Below `dark_below` (EV100, 5) the metered EV becomes `dark_below + (ev -
  dark_below) * dark_adaptation` (1 by default: no change), so a dark place brightens only part of the way
  instead of hitting `min_ev`'s wall. The compensation curve has up to `MAX_CURVE_POINTS` (8) points of
  (EV100, stops), joined by straight lines, flat past the ends, and is added to `compensation`. Test
  `M7-EXP-06`.
- **Adapting.** The first use snaps to the target (so does a per-eye `snap`, set for new cameras and
  `reset_exposure`); after that the meter eases with `1 - exp(-dt*speed)`, using `speed_dark_to_light` when the
  target is lower (the view got brighter). `hold` keeps the adapted value as it is. `Grading.delta_time` is set
  by the app from the frame time; the pass caps it at 1/15 s.
- **Blending.** `Grading.fixed_ev: Option<f32>` is a manual exposure in EV100 (`None`: x1), and
  `Grading.transition` is the seconds auto exposure takes to blend in and out. Each eye's `weight` moves
  towards 1 while auto is on and 0 while it is off, by `dt / transition` (at once for 0). The shader multiplies
  by `exposure * exp2(mix(fixed_stops, adapted, weight))` (`auto_scale()`). A change of `fixed_ev` also
  eases over `transition` (smoothstep): each eye keeps `fixed`, `fixed_from`, `fixed_to` and `fixed_t`
  (a new camera starts at the target), and the shader reads the eased `fixed`, not `fixed_ev`. `BloomPass::fading()` keeps the post
  pass running while a weight fades out after auto is switched off. Test `M7-EXP-04`.
- **Bloom.** The prefilter threshold is applied to the light times `auto_scale()`, not to post exposure, so
  what blooms is what looks bright now.
- **Read-back.** After submit, `after_submit` maps each eye's staging buffer (`device.poll(Poll)`); `collect`
  reads them next frame into `ExposureReading { ev, scene_ev }` (the EV100 in use, and how bright it metered;
  NaN before the first). `WorldRenderer::exposure(key)` and `reset_exposure(key)` expose them. When a camera's
  values change, the app sets `Camera.exposure` and
  `Camera.sceneBrightness` (natively; the `__platypus_exposure` JS call is gone). `Camera.resetExposure()` sends `render.exposureReset id`; `WorldViews` queues it
  and the app applies it. Test `M7-EXP-05`.
- **Script settings.** `RenderSettings.autoExposure` is `{ minEV, maxEV, compensation, speedDarkToLight,
  speedLightToDark, metering ("average" | "centerWeighted" | "spot"), lowPercent, highPercent, darkAdaptation,
  darkBelow, curve: [ev, stops][], hold }` or `null` (the default). `RenderSettings.fixedExposure` (EV100 or
  `null`) and `exposureTransition` (seconds) go with it, and `freezeExposure()` turns auto off after copying
  the main camera's `exposure` into `fixedExposure`, so nothing changes on screen.
  `QualitySettings.autoExposure` (on by default, saved with quality) is the player's switch: off, the
  game's `auto` is sent as null, so it blends out to the manual exposure. All of it rides on `render.post`.
  Test `M7-EXP-01`.

**FXAA.** `Camera.antialiasing = "fxaa"` (camera op argument 14) sets `WorldView.fxaa`. If the main view
has it, `FxaaPass` runs over the finished, tonemapped image: it finds edges by gamma-space luma contrast
and blends along them. It is cheaper than MSAA and smooths texture and shading edges too, a little
blurrier. Its textures are cached per size.

**Post-process passes.** Passes marked `hdr` run on the HDR picture before bloom. After FXAA, a view's `WorldView::post` (scripts' `PostProcess` passes: built-in effects
or their own WGSL) run over its part of the picture, with depth and normals available; see
[postprocessing.md](postprocessing.md). With any pass present the frame takes the HDR path like bloom, the world
pass keeps its depth buffer when a pass reads it, and the chain ping-pongs between two target-format textures
before its last pass draws into the target.

## Fog

`RenderSettings.fog` (off by default) with `fogMode` (`"linear"`, `"exponential"`, `"exponentialSquared"`),
`fogColor` (linear), `fogDensity` (per metre, for the exponential modes) and `fogStartDistance` /
`fogEndDistance` (linear) send `render.fog`; the defaults are Unity's and the settings are saved with the
scene. The app keeps one `Fog { mode, color, density, start, end }` and gives it to every `WorldView`
whose camera shows it (`Camera.fog`, `render.camera` argument 17, on by default; off for a minimap).

- **Shader.** `GpuGlobals` has `fog` (rgb colour, w mode: 0 none, 1 linear, 2 exponential, 3 squared),
  `fog_params` (density, start, end) and `view_dir` (the camera's forward axis, w = 1 if orthographic).
  `fog_amount(p)` is the share of fog between the camera and the world position `p`; `fogged(c, p)`
  applies it to a premultiplied colour, so what a pixel covers turns to fog colour and light it only adds
  (alpha 0: glows, beams) fades out. `fs_mesh`, `fs_quad`, `fs_shape` and `fs_stroke` call it, so sprites,
  particles, panels, text and 2D shapes fog like meshes.
- **Distance.** Perspective cameras measure straight to the point, so turning the camera doesn't move
  the fog. Orthographic cameras use depth along the view, so a 2D scene fogs by layer.
- **Height fog.** `RenderSettings.heightFog` (`{ density, baseHeight, falloff }`, `null` by default, used
  only while `fog` is on) sends a seventh `render.fog` argument and sets `Fog.height: Option<HeightFog>`
  and `GpuGlobals.fog_height` (x density, y base height, z falloff, w on). The density is `density` per
  metre at `baseHeight`, thinning by e every `1 / falloff` metres above it and thickening below.
  `height_clear(a, b)` integrates it exactly along a segment, and `fog_amount` multiplies it into the
  distance fog's transmittance. Orthographic views measure from the camera plane. For height fog alone,
  use the exponential mode with `fogDensity` 0.
- **Background.** Distance fog leaves the background fill (colour or skybox) clear. `fs_fill` applies height
  fog to it out to the far plane, so the horizon sinks into the fog. Match the camera's background colour
  to `fogColor` for a seamless horizon with distance fog alone.
- **Light shafts.** `RenderSettings.volumetricFog` (`{ intensity, anisotropy, steps, distance }`, defaults
  1, 0.4, 4, 50, plus an optional `albedo` colour, white by default, `sharpDistance` / `sharpSamples`, below, and `resolution` (`"low"|"medium"|"high"|"ultra"`, `high` by default); `null` by default, used only while
  `fog` is on, saved with scenes) sends an eighth `render.fog` argument, `[intensity anisotropy steps
  distance r g b sharpDistance sharpSamples detail]` (albedo and the last three optional; `detail` 0..3 is `Fog.volumetric.detail`; anisotropy clamped to +-0.95, steps to 1..16, sharpSamples to 4..128), and sets `Fog.volumetric:
  Option<VolumetricFog>` and `GpuGlobals.fog_volume` (x intensity, y anisotropy, z steps, w reach; 0 off).
  `volume.rs` (`VolumePass`) owns an `Rgba16Float` 3D texture per view slot, sized by `volume::SIZES` (`VolumetricFog.detail`: low 160x90x48, medium 240x135x64, high 320x180x96, ultra 480x270x128; finer means sharper beams and a dearer fill). `encode` takes the size and remakes the slot's texture when it changes. The pass is temporal. Per slot it also keeps two
  "lit cell" 3D textures (ping-pong), a uniform buffer (`GpuFrame` / WGSL `VolumeFrame`: previous
  `view_proj`, previous camera and ortho flag, previous forward and distance, jitter xyz, blend w) and the
  last `VolumeCamera`. `VolumeCamera.lights` is a key of which directional lights light the fog, which of them
  have shadows and the sun's cascade count; when it changes the history is dropped (blend 1) instead of blended out. Once per view with shafts, before the render pass, `cs_volume_light` (4x4x4
  workgroups) lights every cell with one `scattered_all` sample at a Halton(2,3,5) point inside the cell
  (64 points, `JITTER`; frame 0 = the cell middle), reprojects the cell's middle into last frame's lit cells
  (`last_cell`) and blends with `1 - history_weight` (1.0 with no history: the first frame or after a size
  change; clamped to 0.02..1). Cells so average over their whole extent, so bars' shadows don't come out in stair steps, for
  about an eighth of the shadow lookups. Then the compute entry `cs_volume` (8x8 workgroups, one thread per
  screen cell) walks the cell's view ray and reads the lit cells (trilinear). Slices are spaced by the square of their index out to the reach
  (`slice_distance(w) = reach * w * w`), with `steps` sub-samples per slice. Each sample adds the drop in
  `fog_clear` times the lit cell (`scattered_all`, above) and the running total is stored at each slice centre. `scattered_all`
  sums every directional light with `Light.volumetricIntensity` > 0 (in `GpuLight.color.w`): a hard
  shadow (`sun_shadow` / `local_shadow` with PCF radius 0), times `phase(cos)` (Henyey-Greenstein,
  isotropic = 1). `in_volume(light)` says which lights are in the volume: directional lights, and spot and
  point lights with shadows (their beams are cut into blades by bars, slats and planks, finer than a
  pixel's ray samples can follow). Spot and point lights without shadows are worked out per pixel
  (below). The pass binds the view's globals (dynamic offset), the lighting group and group 3 bindings 1 (`volume_out`, write-only), 3 (`light_history`), 4 (frame uniform), 5 (`light_in`) and 6 (`light_out`), so the globals and shadow group layouts are visible to COMPUTE.
  Draws read the volume through group 3 (binding 0 `texture_3d`, binding 2 a linear sampler; the world
  pipeline layout has this fourth group) in `shafts(p, px, distance)`: a sample at the screen uv and
  `sqrt(min(len, last) / reach)`. Past the last slice the sun lights the rest of the fog as at its middle.
  The result is tinted by `albedo` (`VolumetricFog.albedo`, `GpuGlobals.fog_albedo`) and scaled by
  `intensity`. The albedo is separate from the fog colour, which is how the fog looks in ambient light: a
  night fog can be dark yet glow white under a lamp. Views without shafts bind
  `VolumePass::empty()`, a black 1-texel volume. `fs_fill` adds shafts to the background only when height
  fog is on. The cost doesn't depend on overdraw.
- **Denoising.** `volumetricFog.denoising` (`"none" | "reprojection" | "gaussian" | "both"`, `both` by
  default; HDRP's modes) is `Denoising` on `VolumetricFog`, sent as the 11th `render.fog` number
  (0..3). `temporal()` (reprojection) blends with last frame's cells; without it every cell is sampled at
  its middle and stands alone. `spatial()` (gaussian) makes `lit_at` read four taps half a cell out across
  the screen as the volume is added up (`GpuGlobals.fog_sharp.z` = 1) so each cell's grain is smoothed
  without softening beams; `reprojection` alone saves those reads (slower GPUs). Other settings:
  `historyWeight` (0.9, up to 0.98; 12th number), `samples` (1..8 shadow samples per cell per frame; 13th)
  and `motionSamples` (1..8, default 2; 14th), see motion below.
- **Grain, moire and motion.** Each cell shifts the frame's Halton offset by `cell_hash(id)` (a
  Cranley-Patterson rotation), so a regular pattern (blind slats, a grate) leaves grain the blending
  smooths, not moire bands from neighbouring cells all erring alike. The first frame, with no history,
  samples cell middles. History is read by `history_at`, a 5-tap Catmull-Rom filter (the bilinear
  trick, corners left out, clamped at zero), so reprojecting each frame doesn't blur it. A cell whose
  history moved by some cells takes more of the new frame (`MOTION_TRUST` 0.15 per cell). Extra samples
  follow an R3 sequence; cells whose view moved, or that have no history, take `motionSamples`
  (`VolumeFrame.samples` x/y), so the cost is paid only while the camera moves.
- **Moving lights.** `VolumeCamera.local_poses` (up to `LOCAL_POSES` = 4 shadowed spot or point lights:
  position, direction, range) tell `light_shift` how far the furthest light's beam swept since last
  frame (its move plus its turn times range; more lights than that count as 1 m). `VolumeFrame.samples.z`
  carries it. The further it swept, the more of the new frame counts (`LIGHT_TRUST` 4 per metre), capped
  at a quarter (`light_fresh`), so a sweeping beam leaves a short trail, not smeared old places.
- **Depth bias.** `volume_to(uv, depth)` reads the volume a slice and a half short of a surface (as
  Unreal does): cells at a surface's depth reach behind it, and a wall would show the beam on its far
  side as a disc of haze (`M7-FOG-15`).
- **God rays.** The volume's cells blur beams finer than themselves (window bars, grates, leaves). With
  `volumetricFog.sharpDistance` > 0 (default 0, off; `VolumetricFog.sharp_distance`, `GpuGlobals.fog_sharp` x)
  the directional lights' shafts within that distance are worked out per pixel by `sharp_sun` in `world.wgsl`:
  `sharpSamples` (default 32, `fog_sharp` y) points on the ray, spaced by the square of their index, so
  closer together near the eye, are tested with `sun_visible` (the sun's shadow map, PCF radius 1). Where
  two neighbouring points disagree (one lit, one shadowed), the step is binary-searched (`EDGE_SEARCH` = 6)
  for the exact edge and only the lit length counts. There is no per-pixel dither, so beams don't shimmer
  or lens as the camera moves. It suits large openings (a canopy, a roof hole); a shadow thinner than a
  step, wholly between two samples, is missed and thin bars alias into a hatch: use a finer `resolution`
  for those, or more samples.
  then supplies only what lies beyond: `shafts` adds `sharp_sun` minus `volume_to(uv, near)` (the volume's
  light out to a distance) to the volume's total. It costs `sharpSamples` shadow lookups per fogged pixel.
- **Spot and point shafts.** The volume's cells are several pixels wide, which blurred spot cones, so
  spot and point lights without shadows light the fog per pixel (shadowed ones go through the volume,
  above). `local_shafts(eye, dir, len, distance)` finds each such
  light's stretch of the view ray: inside its range sphere and, for a spot, its cone (a quadratic), so the
  cone has sharp edges up to its tip and a point light a round glow. Up to three stretches (before, inside
  and after the cone) are tested at their middles; each lit one gets 12 fixed samples
  (`LOCAL_SHAFT_SAMPLES`). The fog's transmittance (`media_clear`: distance and height fog and the
  volumes) is taken at the stretch's ends and shared evenly between the samples. `shafts` adds the result
  to the volume's.
- **Fog volumes.** `FogVolume` (a component; size default 10x2x10, `density` 0.5, `color` (0.75, 0.78, 0.82),
  `blendDistance` 1) is a box of fog in its own colour: mist over a pond, smoke in a room. It sends
  `render.fogVolume` and follows its object's position and scale (world-aligned; rotation is ignored).
  Each camera gets the 8 nearest volumes (`MAX_FOG_VOLUMES`) its layers show, none when `Camera.fog` is
  off, as `WorldView.fog_volumes: Vec<FogVolume { centre, half_extents, density, color, blend }>`.
  `render.remove` and destroyed objects drop them. `GpuGlobals.fog_local` (x count) and `local_fogs`
  (`GpuFogVolume`: centre + density, half extents + blend, colour; colour w = 1 for an ellipsoid) carry
  them to the shader. `shape` (`"box"` by default, or `"ellipsoid"`; `render.fogVolume` seventh argument,
  `FogVolume.ellipsoid`) makes a soft round blob inside the box, with the edge fade measured in from the
  ellipsoid's surface.
  `local_fog_clear(a, b, i)` finds with a slab test where the view segment crosses the box, then takes 8
  fixed samples of `density` times a smoothstep edge fade over `blend` metres, so it is smooth from pixel
  to pixel. `local_clear` multiplies the volumes together, and `through_volumes` applies each in its own
  colour after the global fog in `fogged`, and in `fs_fill` for the background. Lit fog (the shafts)
  is added last, after the volumes, so a lamp glows in its mist rather than being darkened by it. They work without
  `RenderSettings.fog`. `cs_volume` multiplies `local_clear` into its transmittance, so light shafts
  light the volumes.
- **Culling.** `Fog.cull` (`RenderSettings.fogCulling`, default on; the ninth `render.fog` argument)
  skips what the distance fog hides completely. `Fog::cull_distance()` is the linear end, `ln(255) /
  density` (exponential) or `sqrt(ln 255) / density` (squared): under one 8-bit step gets through.
  `cull::FogReach` tests a world box against it: perspective cameras by the distance to the box's nearest
  point, orthographic ones by depth. Meshes, quads and point/spot lights wholly past it are skipped and
  counted in `WorldStats::fog_culled`. Height fog and fog volumes never cull. With a background unlike the
  fog colour, culled things would have been fog-coloured silhouettes, so turn culling off there.
  Scripts read `RenderStats` (`meshes`, `culledMeshes`, `quads`, `culledQuads`, `fogCulled`, `lights`,
  `culledLights`, `shadowMaps`, `shadowCasters`); the host hands them to the native `RenderStats` each frame they change.
- **Left clear.** The editor grid and gizmo lines.

`examples/fishtank` uses linear fog for its depth haze. `examples/fog` is a misty clearing with a pergola
and a lamp post, showing every kind of fog (menu or keys F, H, L, Q). `examples/fog-teapots` (teapots
fading into fog), `fog-raider` (a PS1-style scene, renamed from `fog-ps1`), `fog-blocks` (a block hill in
fog and cloud), `fog-park` (a Victorian park in the fog) and `fog-white-room` (the Animus's endless white room: a
clear bubble in white fog under the cloud layer, an animated mannequin) show it in scenes. `godrays-cell` (a barred prison window, dust; keys G/F/D/T), `godrays-room` (a broken roof, mullioned window and shutters; G/F/D) and `godrays-forest` (canopy beams; G/F/Space) show god rays. `fog-world` is an endless streamed block
world: 16x16-column chunk meshes, recycled around a wandering camera, with linear fog as the render
distance and a spare ring of chunks past the fog to show fog culling. In a release build with vsync off,
culling drew 45-50 meshes against 65-73 (16-20 hidden by fog), about 2.2 against 2.7 ms a frame. It has presets on 1-4 (very small, 2 chunks; medium, 6; large, 10; far: no fog, 14), Space to pause, a time budget for chunk building, and log lines with chunks, meshes drawn and culled and a pop-in count (chunks missing inside the fog). Chunks are built into reused typed arrays and `WorldStats` counts what the fog hid during culling itself.

## Decals

Forward decals (`world/decals.rs`, `world.wgsl`): an image projected onto the meshes inside a box, lit with the surface.

- **Shader.** The mesh shader's `with_decals` loops over the frame's decals after the surface (and any custom `surface`)
  and before lighting (`apply_decal` does one). A pixel inside a decal's box (a unit cube through its `model`) mixes the
  decal's colour, times its atlas image, into the base colour by the coverage (unless `paintColor` is off), and zeroes
  `metallic` by the same amount. `smoothness` (not -1) sets the surface's smoothness by the coverage. The cover fades
  by `angleFade` (the cosine sits in `dir.w`) on surfaces turned away from the decal, and near the box's two ends
  along its projection axis (-z). Glowing meshes and beams get no decals.
- **Normals.** `normalMap` (tangent space, `normalStrength`) is applied in the decal's frame (x along the box's x, y
  up the image) on the shading normal, by the coverage.
- **Data.** A uniform at group 0 binding 8 (16 bytes plus 112 a decal, up to `MAX_DECALS` = 64; the fragment stage's
  storage buffers are spent). Two atlases: the sRGB colour atlas is binding 9 (also visible to compute, for cookies in
  fog). It is one 2048 square, 5-mip, 2-layer `Rgba8Unorm` texture (a `D2Array`): layer 0 holds the colours, written and
  mipped through `Rgba8UnormSrgb` views and decoded in the shader by `atlas_colour` (cookies too), layer 1 the linear normal
  maps. Binding 10 is the ambient occlusion texture now. Each layer has 256 slots (256 pixels each) with 5 mips
  (down to 16 pixels a slot). A slot is drawn from the renderer's own texture by a blit on first use, from the mip
  nearest the slot's size. When an atlas is full, a slot no current decal uses is reused. The shader picks the mip from the
  pixel's world size (`fwidth` of the world position) over the decal's texel size.
- **Views.** `WorldView.decals`. Each view gets its own decal uniform, made from its camera's layers (the app filters
  by `camera.shows`): the 64 of highest `priority`, drawn lowest first. A decal whose image hasn't loaded is skipped
  until it has. `WorldRenderer::decal_count()` is how many the last render drew (the first view's).
- **Tiles.** A view with tiled lights or 8 or more decals gets two mask words per screen tile (`tiles.rs`
  `add_decals`), after the light indices (base = `clusters + 1 + tile_data[clusters]`). The shader loops over the set
  bits, so a pixel tests only the decals its tile names.
- **App.** The `decal` op (`decal component object texture [r g b a] opacity [sx sy sz] angleFade ..`) keeps each
  component's settings; `world_view/decals.rs` builds a `FrameDecal` per decal each frame from the active objects (the
  object's matrix times `size`, opacity in the colour's alpha, plus its layer), and `world_view.rs` filters them per camera.

`examples/decals` is a room with an arrow, a tag, a hazard band that stays off the wall (angle fade) and paint
sprayed where rays land, each decal placed with `Quaternion.lookRotation(-normal, up)`. Tests: `M11-DCL-01` (atlas
slots and uniform size), `M11-DCL-02` (golden: colour and textured decals, none on the turned-away side) and
`M11-DCL-03` (a script's `Decal` reaching every view as a box; `world_view.rs`).

## Ambient-only occlusion

The built-in `ambientOcclusion` effect (`docs/postprocessing.md`) with `ambient_only` on (the default) darkens only the ambient light and
reflections, so a sunlit wall's foot stays sunlit. It is not a pass over the picture; `ao_params` / `ao_on` in `world/mod.rs` find it in the
view's `post`.

- **Phases.** The world pass runs in phases: Depth (only with AO: the depth pre-pass as its own pass), Main, and Blend (with a scene grab).
  Without AO the pre-pass is part of Main. The background fill is drawn in the first phase, because it clears the camera's depth.
- **Openness.** `world/ambient.rs` works at half the target's resolution into an `R8Unorm` texture each frame. Twelve samples in a disc
  `radius` metres wide around each point's world position (rebuilt from depth, the normal from neighbouring depths) count by how far above
  the surface they lie and fade with distance; then a depth-aware 5 x 5 blur. A view without AO gets a white texture.
- **Shader.** The mesh shader multiplies its `occlusion` (which scales ambient light and reflections only) by that texture, group 0 binding 10.
- **`ambient_only` 0** keeps the old three-pass screen effect.

Test `M11-AO-02`.

## Light cookies

A light shines through an image (Unity's cookie): a window's frame, a torch's pattern, stained glass. The cookie shares the decal atlas.

- **Data.** The renderer's `Light.cookie` is `Option<LightCookie { texture, size, scroll }>` (derives `Default`). The GPU light's `cookie` is a
  rectangle in the decal atlas (width 0: none). The Light struct grew a vec4 (112 bytes). The atlas draws cookie
  images as well as decal images: `DecalAtlas::update(gpu, decals, cookies, source)`, and `rect_of` finds a slot.
- **Shader.** The mesh shader's `light_cookie(light, p, travel)` multiplies each light's colour (diffuse and
  specular) by the image's colour times its alpha.
- **Spot lights.** The image fills the cone (or pyramid) along the light's own axes, from `spot_axes` and `spot.w`,
  with the image's up along the light's up.
- **Directional lights.** The image repeats every `size` metres square onto the light. The size travels in `spot.x`,
  which directional lights don't use. `scroll` (metres a second along the light's right and up) slides it, using the frame time.
- **Point lights.** The cookie is a cube: six faces in one image, 3 across and 2 down (+right, -right, +up, -up,
  +forward, -forward), each seen looking out from the light; the up and down faces have the light's forward as up.
  `cube_cookie_uv` picks the face; the cube follows the light's facing, not its roll.
- **Fog.** Cookies tint the fog's light shafts too: `scattered()` (the volume and the local shafts) and the
  sharp-sun march (`sharp_sun`) multiply by the cookie, which is why the colour atlas is visible to compute.
- **App.** The `light` op's arguments 18 (`cookie`), 19 (`cookieSize`) and 21 (`cookieScroll`, `[x, y]`) become `LightCookie` in `world_view.rs`.

`examples/decals` has a spot light through a stained-glass window image. Test: `M11-COOKIE-01` (golden).
Area lights ignore cookies.

## Render textures

A `RenderTexture(width, height)` is a `Texture` that
cameras draw into. It sends `render.renderTexture id width height` (`setSize` sends it again; up to 16384
texels); the app calls `WorldRenderer::set_render_texture`, which makes a `RENDER_TEXTURE_FORMAT`
(`Rgba8UnormSrgb`) texture kept under that id. Materials, sprites and quads show it like any asset
texture (`WorldTexture::Asset(id)`). `Texture.destroy()` removes it.

`Camera.targetTexture` (camera op argument 15, `null` clears it) sets `WorldView.target_texture`. A camera
with a target texture is not `Camera.main` and is not a screen view.

`Camera.targetCanvas` (a screen UI `<canvas>` element) uses the same path: `WorldViews::sync_canvases`
(`canvas_cameras.rs`) makes and resizes a render texture per such camera from the element's box at the UI's pixel
scale, and the UI renderer shows `WorldRenderer::render_texture_view` where it draws the element
(`UiRenderer::set_external_image`). Input passthrough, canvases in other windows or world panels are not done, and
views out of sight still render.

`render_views` draws in this order: shadows, then the render textures (`render_into_texture`, each
texture's cameras in depth order, with the world's lights and sky but no bloom, grading or FXAA), then the
screen. So the screen sees this frame's picture. A camera cannot sample its own texture: in its own
views, things showing it draw plain colour; other render textures show their latest picture. Scenes save
`RenderTexture` (size) like other textures (`M5-RTX-01`).

## Screen UI over the world

`UiRenderer::render_overlay(gpu, target, cmds)` (web-ui's `crates/web_ui_render/src/ui/mod.rs`) is
`render` with two changes: the canvas starts **transparent** instead of cleared, and its final blit
**blends** (premultiplied alpha) onto what the target holds, with `LoadOp::Load`. The blit pipeline is
cached by `(format, overlay)`.

That canvas holds only UI, so backdrop filters and blend modes there would see no world. When the
draw list has either (`needs_backdrop`: a `BackdropBlur`, or a `PushLayer` with a blend mode),
`UiRenderer::render_over(gpu, target, backdrop, cmds)` is used instead: the world is drawn into
`backdrop_target` (a cached texture of the target's size and format that can be sampled, unlike a
swapchain image), the canvas is **seeded** with a copy of it (a blit into canvas 0 in place of its
clear), the UI is drawn as usual, and the final blit **replaces** the target's pixels. Frames
without those effects keep the cheaper overlay path.

`draw_frame` in `main.rs` picks the path:

- No active camera: `UiRenderer::render` over the plain `CLEAR` colour, as before M5.a.
- UI that reads the world: `render_views` into `backdrop_target`, then `render_over`.
- Otherwise: `WorldRenderer::render_views`, then `render_overlay`.

Screenshot runs and window frames both go through `draw_frame`.

## Components from scripts

`Camera`, `PlaneRenderer`, `MeshRenderer`, `Light`, `SpriteRenderer`, `ParticleSystem`, `Mirror`,
`ReflectionProbe`, `LODGroup` and `WorldPanel` are native components (`platypus_render_api`). They reach the renderer as
`render.*` ops keyed by the component id, and `WorldViews`
([world_view.rs](../crates/platypus_app/src/world_view.rs)) stores them in one map per kind.

| Op | Arguments |
|---|---|
| `render.camera` | `component object fov near far [r g b a] depth orthographic orthographicSize [x y w h] clearFlags(skybox\|color) cullingMask [32 cull distances]\|null cullSpherical antialiasing targetTexture\|null grid` (`grid` is `Camera.sceneGrid`) |
| `render.gizmos` | `camera [ax ay az bx by bz r g b a ...]` (10 floats per line segment, world space; the camera shows them until replaced, and a later `render.camera` keeps them; non-finite lines are dropped) |
| `render.stroke` | `component object width [r g b a] closed [x0 y0 x1 y1 ...] [fill r g b a]\|null evenodd\|nonzero sortingOrder` (the last three are optional: a fill colour and rule make the points a closed, filled shape; `sortingOrder` is the draw order among shapes; width 0 draws the fill alone; points on the object's local XY plane; `views()` turns them into world segments through the object's matrix, skips them by the camera's culling mask, and `render.remove` or destroying the object drops them) |
| `render.plane` | `component object [w h] [r g b a]` |
| `render.mesh` | `id [positions] [normals] [uvs] [indices] [joints, 4 per vertex] [weights, 4 per vertex]` (a script mesh; `id null` removes it) |
| `render.meshRenderer` | `component object mesh(name \| id) [r g b a] [er eg eb] smoothness unlit texture\|null [scale x y, offset x y] castShadows metallic ... [bone objects]\|null [bind poses, 16 each]` (the last two for `SkinnedMeshRenderer`) |
| `render.light` | `component object type [r g b] intensity range spotAngle innerSpotAngle haloSize beamIntensity shadows shadowStrength cullingMask` |
| `render.sprite` | `component object texture [x y w h]\|null [pivot x y] pixelsPerUnit [r g b a] flipX flipY sortingOrder` |
| `render.particles`, `render.particleControl` | see [particles.md](particles.md) |
| `render.texture`, `render.textureRemove`, `render.model` | see [assets-and-models.md](assets-and-models.md) |
| `render.ambient` | `0 [r g b]` |
| `render.fog` | `0 mode(linear\|exponential\|exponentialSquared) [r g b] density start end [heightDensity baseHeight falloff]\|null [intensity anisotropy steps distance [r g b [sharpDistance sharpSamples [detail]]]]\|null cull`, or `0 null` for clear air |
| `render.fogVolume` | `component object [sx sy sz] density [r g b] blendDistance shape(box\|ellipsoid)` |
| `render.sky` | `0 [zenith rgb] [horizon rgb] [ground rgb] [sun dir xyz]\|null [sun rgb] sunSize intensity ambientFromSky`, or `0 null` for none |
| `render.mirror` | `component object [nx ny nz] cullingMask` (local plane normal) |
| `render.probe`, `render.probeRender` | `component object [sx sy sz] resolution boxProjection everyFrame cullingMask`; `component` (render again next frame) |
| `render.bloom` | `0 threshold intensity scatter`, or `0 null` for off |
| `render.post` | `0 exposureStops tonemapping auto fixedEV transition`; `auto` is `[minEV, maxEV, compensation, darkToLight, lightToDark, metering(0 average, 1 centre, 2 spot), lowPercent, highPercent, hold, darkAdaptation, darkBelow, curvePoints, ev0, stops0, ...]` or null; `fixedEV` is EV100 or null |
| `render.exposureReset` | `cameraId` (that camera's auto exposure jumps to what it sees) |
| `render.quality` | `0 antiAliasing renderScale shadows(disable\|hardOnly\|all) softRadius lodBias vSyncCount anisotropic mipLimit volumetricFog hdr additionalLights(-1: all) additionalLightShadows` (see Quality settings) |
| `render.lodGroup` | `component object size [heights per level] [[renderer ids] per level] forcedLevel(-1: none)` |
| `render.shadowSettings` | `0 distance resolution` |
| `render.panel` | `component object [w h] pixelsPerMeter resolution [r g b a] interactive` (handled by `Panels`) |
| `render.text` | `component object text [r g b a] fontSize fontFamily\|null fontWeight align maxWidth pixelsPerUnit resolution` (a `TextMesh`; handled by `Panels::apply_text`, see World panels) |
| `render.remove` | `component` (removes a camera, plane, mesh renderer, light, sprite, particle system, mirror, probe, panel or text mesh) |

The component re-sends its op when a property changes. The defaults are a dark clear colour, `depth`
0 and a full-screen `rect`. A bad op (unknown primitive, mesh with bad indices) logs a warning.

`MeshRenderer` takes a primitive name or a `Mesh` and a `Material` (`color`, `emission`, `smoothness`,
`metallic`, `unlit`, `mainTexture`, tiling; `Material.create` and `with` take named settings, and
`withColor` and `withTexture` make copies; see [assets-and-models.md](assets-and-models.md#materials-and-meshes)). `Mesh.create` sends script
data (`Mesh.createFlat` does too, from flat arrays). `GameObject.createPrimitive(type)` makes an
object with the matching mesh and collider.

`WorldViews::views(scene, size, extra)` runs every frame, after `update_world`:

- Keeps cameras whose object is active, sorted by `depth` (a stable sort, so ties keep the order they
  were added).
- Takes only the position and rotation from a camera's world matrix. Scale is ignored.
- Builds the shared lists once: planes, then sprites (only once their texture size is known), then
  `extra` (the panel quads) become quads; mesh renderers plus spot-light beams become `MeshInstance`s;
  lights become `Light`s; halos are kept as positions.
- Builds the probe list (active probe objects) and each mirror's world plane, and sets `skybox` from
  the camera's `clearFlags`.
- Gives each camera a `WorldView` with clones of those lists, plus per-camera quads: the particles'
  quads and the halos, built facing that camera's rotation.
- **Shared meshes.** Simple mesh renderers (rigid: not skinned, outside every LOD group, not on a mirror's object) keep one
  `MeshInstance` each in `WorldViews`' shared store (`world_view/shared.rs`), an `Arc<Vec<MeshInstance>>` written in place
  (copied on write if a view still holds last frame's list). An entry is remade only when its renderer component was set or
  removed (marked in `set_renderer` and the removals), or its object moved (`Scene::moved_since` against the epoch the entry
  was made at), changed layer or changed animation-culling key; an active toggle only flips a flag. Each camera's
  `WorldView.shared: SharedMeshes { list, shown }` holds the list and the places that camera shows (after layer masks, cull
  distances and the pre-cull frustum test). `WorldView.meshes` then holds only the per-frame ones (skinned, LOD members,
  mirrored, spot beams), still built per camera. The renderer reads a view's own meshes then its shared ones
  (`WorldView::all_meshes`, `mesh_count`, `mesh_at`) in the shadow casters, the opaque and see-through passes, the seen list and
  the stats. The scene keeps a short move journal (`Scene::moved_in(epoch)`, `JOURNAL_EPOCHS`) and a `state_version()`
  (bumped by layer, enabled, parent and destroy changes and `note_state_change`, unique per scene). While the state version
  and a digest of the keepable and key inputs are unchanged, the entry check walks only the moved objects' entries
  (`PLATYPUS_MOVED_CHECK=0` goes back to walking all; `M11-GPU-04`). Each camera's shown list is built by `shared::shown`
  (on the worker pool past 4096 entries, each mesh's box looked up once per frame) and kept per camera while the camera and
  the entries are unchanged (`PLATYPUS_SHOWN_CACHE=0` turns the cache off; `M11-GPU-05`). Frames with render textures, reflection probes or mirrors first flatten the shared meshes into each view
  (`WorldView::flattened`, at the top of `render_views`), since those passes edit copies of views. Tests `M11-GPU-01`,
  `M11-GPU-02`.
- **The renderer's copies of shared meshes** (`world/shared_cache.rs`). Each shared entry has a stamp
  (`SharedMeshes::stamps`), new on every write, from one counter for the whole process (a store made after a reload never
  reuses one). At the start of `render_views` the renderer brings its copies up to date: per entry its world box, batch key
  and instance record, redone only where the stamp changed or the mesh has been uploaded since, on the worker pool. The
  opaque pass and the shadow casters of a view whose list the copies were made from read them instead of transforming
  boxes, keying and building records each frame. A shared entry's record and key are the same for every view: shared
  meshes are rigid, and a frame with reflection probes flattens them. The pictures are the same either way (`M11-GPU-03`).
- **Records on the GPU.** The record buffer (`meshes`, group 0 binding 2) holds the shared records first, then the frame's
  own. The shared part is written only in runs of places that changed (`SharedCache::take_dirty`), or whole after the buffer
  grows or a frame without shared meshes wrote its own records over it (`shared_on_gpu`, `upload_meshes`). Draws don't
  index records directly: every mesh shader reads `meshes[mesh_index[instance_index]]` and passes the resolved slot to the
  fragment stage. `mesh_index` (binding 6) is a `u32` per drawn instance, uploaded each frame: a shared entry's place, or the
  number of shared records plus the place among the frame's own. The shadow casters' bind group gives an identity list
  (`identity_index`, written once per growth), since their records are in draw order. The shared records and the GPU's
  entry boxes go up at the start of `render_views`, before the shadow maps draw.
- **GPU culling and indirect draws** (`world/gpu_cull.rs`, `gpu_cull.wgsl`). The renderer's copies group the shared opaque
  entries into batches by key (mesh, textures, both faces, cut-out), regrouped only when a key, look or mesh changes (a
  move doesn't). The GPU keeps each entry's world box, batch, layer and caster flag. A cull job tests a list of entries
  in a compute pass and appends each one that passes to its batch's part of the job's list (an atomic count per batch);
  a second pass writes each batch's `draw_indexed_indirect` arguments. A camera's job tests its shown entries against
  its frustum and the fog's reach, into its part of `mesh_index` after the CPU's lists; the depth pre-pass and the opaque
  pass then draw one indirect draw per batch, and the CPU passes those entries over. Each shadow map layer (a cascade, a
  cube face) is a job over the main view's shown entries that keeps the casters on the light's layers and leaves the
  near plane out (as the CPU's `aabb_past_near`), into its part of `shadow_index`, drawn from the shared records with
  their own bind group (cut-out batches with their textures). Within a batch the instance order is whatever the atomics
  give: opaque meshes don't depend on it. It needs `INDIRECT_FIRST_INSTANCE` (web-ui's device asks for it where
  offered); without it, or with `PLATYPUS_GPU_CULL=0`, the CPU draws them as before (`WorldRenderer::gpu_culling`).
  `RenderStats` counts a GPU-culled view's batched shown entries as drawn, since nothing is read back. Pictures match
  the CPU's in and out of view, shadows included (`M11-GPU-03`).
- **Hi-Z occlusion culling** (`world/hiz.rs`, `hiz.wgsl`, `hiz_down.wgsl`). `WorldView::occlusion_culling` (script
  `Camera.useOcclusionCulling`, off by default) turns it on for a view. After the world pass the depth of such a view is
  reduced to a farthest-depth pyramid. Next frame's GPU cull (`gpu_cull.wgsl`, `occluded`) drops each shared entry whose box
  lies entirely behind the pyramid, using last frame's camera. A camera that moved more than a little skips the test, and an
  object may appear one frame late after being uncovered. It needs GPU culling. `WorldRenderer::gpu_culled_drawn` reads back
  the instance counts for tests (`M11-GPU-07`).
- **Mesh LODs** (`world/mesh_lod.rs`). A `MeshData` can carry `lods` (`MeshLod { indices, error }`, the error absolute
  in mesh units, coarser levels after finer). `pack_levels` appends the levels to the mesh's index buffer (`LodRange`
  per level), turns each error into one relative to the local box diagonal and drops levels that are no coarser or
  not smaller. `LodPick` picks per view and per instance the coarsest level whose projected error stays under
  `MESH_LOD_ERROR` (1/1080 of the screen height, about a pixel at 1080p) divided by `WorldRenderer::lod_bias`
  (`QualitySettings.lodBias`, set by the app). The world error is the relative error times the world box
  diagonal; a perspective view divides it by the distance to the box. Opaque entries sort by (key, lod, place), so a
  level is one run. Shadow casters use the camera's pick. This is separate from `LODGroup`: it needs no hand-made
  meshes or group, the host makes the levels (`docs/assets-and-models.md`, `Mesh.generateLods`).
  On the GPU path `SlotLayout` gives a batch's full mesh its own slot and puts further levels in slots after all
  batches, each with room for its list. The cull shader picks the level for each entry from the slot's `error`, `levels`
  and `more`, appends it to that level's list, and the args pass writes the level's `first_index`: one indirect draw per
  level. Shadow jobs pick by the camera, not the light. `PLATYPUS_MESH_LODS=0` turns the levels off (`M11-LOD-01..04`).
  A script mesh goes up at once without levels; `world_view.rs` (`lod_jobs`, `take_made_lods`) makes the levels of
  `Mesh.generateLods` on the worker pool and swaps the mesh in again with them, unless a later mesh op replaced it or it
  was removed (`M11-LOD-05`). Screenshot, bench and headless runs make them in turn, so frames repeat.
  Between generated levels the switch is dithered. Within `mesh_lod::FADE_BAND` (0.25 of the allowed error) before a
  level's switch, the instance draws at both levels with complementary screen-space dither. The GPU cull
  (`gpu_cull.wgsl`) and the CPU pack (`LodPick::pick`) both list it twice, with the fade in the top 9 bits of its
  `mesh_index` entry (`mesh_lod::faded_index`); `world.wgsl` `index_at` masks the record index and `MeshOut.fade` carries
  the fade to the fragment stage, which drops the pixel by the dither. Shadow maps don't fade (`M11-LOD-06`).
  `MeshRenderer.lodBias` (default 1, multiplies the size used to pick) and `forceLodLevel` (default -1: none) are
  carried in `MeshInstance::lod_bias` / `lod_level` and, for the GPU cull, in bits 9 to 19 of the shared entries' place
  flags (`mesh_lod::flag_bits`).
  `examples/mesh-lods` (`--rocks`, `--lods`, `--detail`): 3000 rocks of 25,600 triangles take 28.6 ms a frame without
  levels and 2.6 ms with them (12000: 98.2 and 6.7 ms; RTX 4050 Laptop, 1280x720, `--bench`).
- **Compute skinning** (`world/skinning.rs` `ComputeSkin`, `world/skin.wgsl`; automatic). Each pass skins in its
  vertex shader unless compute skinning is on. Each frame counts the passes that draw skinned meshes and the skinned
  vertices they draw, and `skinning::wanted(passes, vertices, on)` turns it on from 7 passes, or from 4 passes with at
  least 1M skinned vertices, and off again under half of that (M11-SKN-02). `PLATYPUS_COMPUTE_SKIN` or
  `WorldRenderer::set_compute_skinning(gpu, on)` (read back with `compute_skinning()`) still force it either way. When
  on, a skinned mesh is placed the first time a pass draws it (`skinned_vertices`, keyed by its mesh and
  its bones' place in the frame's bone list, like `bone_pack`) and skinned by a compute pass at the start of that pass's
  commands (`encode_skinning`: in the shadow encoder before the maps, and in its own submission after the views' bone
  upload) into shared vertex buffers of 36 bytes a vertex in two streams: positions (12 bytes, all a shadow pass reads) and packed
  shading (24 bytes: Snorm16x4 normal and tangent, and the uv). Compact pipeline variants with the same shaders draw
  them. Each job writes through a window bound with a dynamic offset
  (under `max_storage_buffer_binding_size`), with one bind group per mesh. The buffer grows, copying what earlier passes
  skinned, up to the device's `max_buffer_size`; past that, meshes skin in their vertex shader. Every pass then draws the
  mesh as a rigid one from that buffer (`Run.vertices` / `ShadowRun.vertices`, records with an identity model and no bones
  from `skinned_record`, `vertices_of`). Meshes no pass draws are never skinned (`M5-CUL-07` still holds); a mirror's copy
  of a view skins in its vertex shader. Skinned meshes' vertex and skin buffers have STORAGE usage (`MeshBuffers.vertex_count`).
  With the old 48-byte vertex it cost more than the repeated skinning saved (2000 mannequins, four sun cascades: 40.0 / 39.7
  ms a frame with it, 38.8 / 35.3 ms without); the compact streams pay where passes are many (point lights' six faces,
  mirrors). `examples/crowd` with 1,000 figures in view (`-- --lamp 1` adds a shadow-casting point light): 52.9 ms a frame
  against 56.9 with a sun, 54.5 against 58.0 with sun and lamp (RTX 4050 Laptop). Pictures match vertex skinning
  (`M11-SKN-01`).
- **Baked vertex animation** (`world/vertex_animation.rs`; `M11-VAT-01`). A clip baked for a mesh is `VertexAnimationData
  { vertex_count, frames, fps, positions, normals }`: every vertex's position and normal for every frame, in the mesh's
  space. `WorldRenderer::set_vertex_animation(gpu, id, mesh, &data)` (id 1..4095) stores it in the `VertexAtlas`, one
  Rgba32Float texture 4096 texels wide that every bake shares (group 0, binding 7, vertex stage). Row 0 holds a header per
  id (first texel, vertex count, frames, fps); the frames follow, two texels a vertex (position, normal). The atlas grows by
  copying, up to `max_texture_dimension_2d` rows. Setting one widens the mesh's bounds to hold every frame and clears the
  shared cache so the boxes are remade; `has_vertex_animation(id)` asks if one is there.
  `MeshInstance::vertex_animation` is a `VertexAnimationPlay { id, speed, offset }`, carried in the record's `vat` lane.
  In `world.wgsl`, `animated(m, vertex_index, position, normal)` blends the two frames around
  `(g.time.x * speed + offset) * fps` (looping); `vs_mesh` (and the depth pre-pass), `vs_shadow` and `vs_shadow_cutout` use
  it (the CPU shadow-caster records carry `vat` too). To the renderer a crowd member is a
  rigid mesh: it stays in the shared instance list and the GPU cull, with no bones and no per-frame CPU work.
  `VertexAnimationPlay` also has `next` (a second bake of the same mesh) and `blend` (0 to 1): both clips are sampled and
  mixed in the vertex shaders, for walk into run (`M11-VAT-02`). Tangents are baked too (when the mesh has them) as a
  24-bit octahedral code (12 bits a coordinate, one whole-number float) in the normal texel's spare lane, with the side in
  the position texel's w; `vat_tangent` in `world.wgsl` decodes them for normal maps. A bake without tangents uses the
  mesh's own. A speed change keeps the phase: `render_sync` (`vat_phase_shift`) moves the renderer's offset by the
  difference, so it stays where it was in its clip. One clip per bake.
  `VertexAnimationData` is also a file: `to_bytes` / `from_bytes` write and read a `.vat` (`PVAT`, version 1, vertex count,
  frame count, frame rate, a has-tangents flag, then positions, normals and tangents as little-endian floats;
  `M11-VAT-03`). A loaded bake grows the box of each mesh that plays it.
- **Baking on the host** (`platypus_app/src/vertex_bake.rs` `bake()`). It reads a `SkinnedMeshRenderer`'s mesh and bones,
  poses the root with `ClipRef::sample_animation` for each frame (inside `platypus_scene::api::enter`), builds each bone's
  matrix as inverse(root world) * bone world * bind pose, and skins every vertex on the CPU. Frames are
  `round(length * fps)`, at most 600. It returns nothing yet while the mesh or bind poses are missing (a model still
  loading); `render_sync` keeps the request in `Cache.bakes` and retries. `resources()` runs the bakes and queues
  `WorldViews::vertex_animation_uploads`, which `apply_world_view` in `main.rs` applies. Mesh renderers pass
  `vertexAnimation`, its speed, offset, next and blend into `MaterialExtras.vertex_animation`. A bake kept in a file (see
  `bakeCached`, `load` in platypus-api.md) is read, not posed, and saves in scenes by its file; others are not saved.
  `examples/crowd` key B plays one on 2000 walkers: 4.4 to 4.6 ms a frame against 34 to 40 ms with Animators (script and
  sync 0.07 against 13 to 14 ms; RTX 4050, plugged in).
- A plane lies flat in its object's XZ plane facing +y, like Unity's Plane (`lay_flat`).
- With no cameras it returns an empty list, so only screen UI is drawn.

Components on destroyed objects are dropped by `forget_objects`.

A `Camera` has `sceneGrid` (default off, not saved with scenes), and `Gizmos` is
Unity's immediate-mode line drawing: `color`, `matrix`, `drawLine`, `drawRay`, `drawWireCube`,
`drawWireDisc`, `drawWireSphere` and `drawFrustum` append world-space segments (through `matrix`, in
`color`) to one list, `lineCount` reads it, `clear()` drops it, and `present(camera)` sends it as
`render.gizmos` and starts over. The lines belong to that camera until the next `present`, so calling it
with nothing drawn clears them. Unlike Unity, nothing calls `OnDrawGizmos`: the editor draws what it wants
and presents it each frame (see [editor.md](editor.md#the-scene-view)). `Camera.main` skips cameras whose
object has `HideFlags.HideInHierarchy`.

`LineRenderer2D` draws thick lines on the object's local XY plane:
`points`, `width`, `color` and `loop`, plus `fillColor` (null: no fill), `fillRule` (`evenodd` by default,
or `nonzero`) and `sortingOrder` (higher draws over lower, equal ones in creation order; sprites and text show over shapes). A fill always closes the shape, and a `width` of 0 leaves just the fill. It sends the points
flat at most once per frame (in `onPreRender`) and sends `render.remove` when destroyed.

`Shapes` makes points for `LineRenderer2D`, after GDI's drawing calls:
`rectangle`, `roundedRectangle`, `ellipse`, `circle`, `arc`, `pie`, `regularPolygon`, `polygon`, `triangle`,
`bezier`, and the cardinal splines `curve` and `closedCurve` (tension 0.5 is Catmull-Rom). They lie on the XY
plane with y up, and angles are in degrees counter-clockwise from +x. Closed shapes do not repeat the first
point: set `loop`, or add a `fillColor`.

`Spline` and `SplineAnimate` are the core of Unity's Splines (`M5-SPL-01`). A
`Spline` is a list of knots (`position`, `tangentIn`, `tangentOut`, `mode`); every segment is a cubic Bezier.
A knot's `TangentMode` is `auto` (a cardinal spline through its neighbours: a third of `tension` times the chord
across the knot, so 0.5 is Catmull-Rom like GDI's curves), `bezier` (its own handles, relative to the knot) or
`linear` (a third of the way to each neighbour, so straight runs keep an even speed). `closed` joins the last
knot to the first. `addKnot`, `insertKnot`, `removeKnot`, `setPosition`, `setTangents` (makes the knot
`bezier`) and `setMode` edit it; `version` goes up on every change. `evaluate(t)` and `tangent(t)` take `t` 0 to 1
by distance, through a length table (32 samples per segment, rebuilt after a change), so speed is steady.
The control points are cached in a `Float64Array` (12 numbers per segment, cleared on change) and evaluated with plain numbers (`pointInto`), for lengths and `nearest` too. `segmentPoint(i, u)` uses a segment's own parameter. `length`, `sample(perSegment)` (points for
`LineRenderer2D`) and `nearest(p)` (`t`, point, distance) read it. `SplineAnimate` moves its object along
`spline` (set from code, not saved) over `duration` seconds: `loopMode` is `loop`, `pingPong` or `once`,
`alignment` `path` turns the object to face along the spline (z rotation on a flat one, else a look rotation),
`container` puts the spline in another object's space, `playing` pauses it, and `elapsed` jumps. `place()`
moves it now.

`CameraFollow` and `CameraOrbit` are script components that move a camera object in `onLateUpdate`.
They have no Rust side.

### Virtual cameras

`VirtualCamera` and `CameraBrain` work like Cinemachine. They are generated components, so `addComponent`, scene files and the
editor know them. A `VirtualCamera` is a shot. A `CameraBrain` goes on the real camera and shows one shot at a time.

`VirtualCamera` fields:

| Field | Default | Meaning |
|---|---|---|
| `priority` | 10 | The highest live shot is shown. Ties go to the one added last. |
| `follow` | none | The shot sits at `offset` from this object. With none, it stays at its own object. |
| `lookAt` | none | The shot faces this object. With none, it is turned as its own object. |
| `offset` | (0, 3, 6) | Where it sits from `follow`. Behind is +z, since forward is -z. |
| `offsetInTargetSpace` | off | The offset turns with the followed object. |
| `damping` | 0.3 | Smooth time in seconds. 0 snaps. |
| `fieldOfView` | 60 | Degrees. |
| `noiseAmplitude` | 0 | Metres of handheld drift. |
| `noiseFrequency` | 0.5 | Drift speed in Hz. |
| `confine`, `confineMin`, `confineMax` | off | A box the camera stays in. |
| `trackPosition` | 0 | On a dolly track: where along it the camera rides, 0 at the start to 1 at the end, by distance. |
| `autoDolly` | off | On a dolly track: ride to the point nearest `follow` instead of `trackPosition`. |
| `trackContainer` | none | The object whose space the track's points are in. With none, the world. |
| `screenPosition` | (0.5, 0.5) | Where `lookAt` sits on the screen, 0 to 1 across and down (the framing composer). |
| `deadZone` | (0, 0) | Width and height, as a share of the screen, of a box around `screenPosition`: the aim holds while the target stays inside. |
| `aimDamping` | 0 | Seconds the aim takes to turn back once the target leaves the dead zone. |
| `confiner2D` | none | An object with a `BoxCollider2D` (an orthographic camera's whole view stays inside) or `PolygonCollider2D` the camera's x and y stay in. |

A shot can ride a `Spline` as a dolly. `setTrack(spline)` puts it on the track, `track()` returns it and `clearTrack()` takes it
off, back to sitting at `offset`. On a track the goal is the point at `trackPosition` (or, with `autoDolly`, the point nearest
`follow`) in place of `follow` plus `offset`. The camera is still damped and still faces `lookAt`. Tween `trackPosition` for a
dolly move. The track is saved with the scene as its `Spline` (`dolly_point` in `components.rs`).

Followers keep easing even when they are not shown, so a cut to one finds it in place.

Each frame the `CameraBrain` takes the live (active in the hierarchy) virtual camera with the highest priority. It sets its
object's position and rotation and the `Camera`'s field of view. When the shot changes, it blends from where the camera was over
`blendTime` (1 s; 0 is a cut; the first shot is always a cut). `blendEase` is `easeInOut` (smoothstep) or `linear`.
`shake(amplitude, seconds)` adds trauma that fades at 1.5 a second. The offset scales with trauma squared, with a small roll.
`activeCamera()` returns the shot shown and `isBlending()` says whether a blend is running.
`setBlend(from, to, seconds)` gives the cut from one shot to another its own blend time (0 is a hard cut), and `setBlendTo(to,
seconds)` does so for a cut from any shot; a pair's own time wins. Both replace `blendTime` for that cut and are not saved with
the scene.

The brains run last of the camera late updates, after `CameraFollow` and `CameraOrbit`
(`late_update_camera_brains`, `native_render.rs`). Both components are in the World2d renderer tier. The shots are computed by
`virtual_camera_pose` and `camera_noise` in `crates/platypus_render_api/gen/components.rs`; tests are in `ik_tests.rs`.
`examples/cameras` has a cart lapping a track: 1 is a wide tower shot, 2 a damped chase shot with a turning offset, 3 a handheld
close-up (noise, 35 degrees, confined to the infield), 4 a dolly on a curved rail outside the ring. Space shakes the camera.

## Coordinates

- Right-handed, +y up. A camera looks down its **-z**. Projections have depth 0 to 1
  (`glam::camera::rh::proj::directx`), and `Matrix4x4` in `platypus_math` matches, so a camera's matrices
  in TypeScript equal what the renderer uses.
- **Z against Unity.** Unity is left-handed with **+z forward**; Platypus is right-handed with **-z
  forward** (`Vector3.forward` is `(0, 0, -1)`, `Vector3.back` is `(0, 0, 1)`; `Vector3.right` is +x in
  both). Quaternions, Euler angles (degrees, Unity's order) and `lookRotation` behave as in a
  right-handed system, so a positive turn about +y is counter-clockwise seen from above. Porting Unity
  code: negate z in positions and directions, and the sign of rotations about x and y; a model that
  looks along +z (glTF, the net-arena mannequin) needs a 180 degree turn about y to face `forward`.
  Do not copy `(sin yaw, 0, cos yaw)` from Unity samples: here a heading `yaw` (degrees, 0 faces -z,
  growing to the right) gives forward `(sin yaw, 0, -cos yaw)` and right `(cos yaw, 0, sin yaw)`;
  `examples/net-arena` (`game.ts`, `moveLocal` and `onFire`) is the worked case, and the server's
  shot direction uses the same heading as the client's camera.
- A quad faces +z. A panel's top-left corner is at (-w/2, +h/2) in its object's space.
- **Screen points are top-left UI pixels**: the window's pixels divided by the DPI scale and the UI
  scale. These are the units of `Screen.width` and `height` and of pointer event `clientX/Y`.
  Viewport points are 0 to 1 from the top-left, and NDC y is flipped (`1 - v * 2`).
- `Camera` conversions in TypeScript: `screenToViewportPoint`, `viewportToScreenPoint`,
  `viewportPointToRay`, `screenPointToRay`, `worldToViewportPoint`, `worldToScreenPoint`,
  `viewportToWorldPoint`, `screenToWorldPoint`. `z` is the distance in front of the camera. A camera's
  `rect` maps the screen to its viewport. `pixelRect` and `aspect` follow `Screen`. `Camera.main` is the
  first active camera added, and `Camera.allCameras` lists them in draw order.

## World panels

A `WorldPanel` component puts React UI on a plane. In a script:

```ts
const panel = menu.addComponent(WorldPanel, { width: 640, height: 400, pixelsPerMeter: 170 });
createRoot(panel).render(<Menu />);
```

**Panel roots.** `createRoot(panel)` gives the panel its own native reconciler (`web_ui_react::Runtime`)
whose ops go to the panel's tree, keyed by the component id; the screen is target 0. (The QuickJS commit
targets, `__platypus_commit(ops, target)`, `ScriptRuntime::drain_targeted_commits` and `App::apply_script_output`
are gone.) `Panels::get_or_create(target, ...)` makes the panel's tree on first use.

**Panel trees.** Each `Panel` has its own `UiTree` and `Interaction` (hover, focus, scroll state):

- `new_panel_tree` builds the tree with the system fonts, replays every font the scripts loaded
  (`font_sources`) and adds every stylesheet (`sheet_sources`: `game.css` under the key `GAME_CSS`, and
  `addStyleSheet` sheets under their script ids). Later `loadFont`, `addStyleSheet` and
  `removeStyleSheet` calls update the screen and all existing panels, so every tree has the same CSS.
- Size, `pixelsPerMeter` (default 500), `resolution` (default 2, clamped 0.25 to 4) and `tint` come
  from `render.panel`. Size is clamped to at least 1 UI pixel.

**TextMesh.** A `TextMesh` is text in the world with no React
root: `text`, `fontSize`, `color`, `font`, `fontWeight`, `alignment`, `maxWidth`, `pixelsPerUnit` (default 100)
and `resolution`. It sends `render.text` at most once per frame and `render.remove` when destroyed.
`Panels::apply_text` makes a panel (not interactive) and builds its UI tree in Rust: one absolutely
positioned `text` element, so it shrink-wraps its text. The text is white and the colour is the panel's
tint, like a sprite. `whiteSpace` is `pre`, or `pre-wrap` when `maxWidth` is above 0, with `maxWidth` set as
the element's max width. The tree is laid out with room to spare, then the panel is fitted to the text's
content box (at least 1 pixel) and drawn centred on its object (`M5-TXT-01`). The panel remembers what it
laid out (`text_key`: text, font size, family, weight, alignment, max width). A new colour or scale alone only
changes the quad's tint and skips layout, and the texture is redrawn only after a new layout (`drawn`). Other
panels are redrawn every frame (a TODO in TODO.md).

**Textures.** `Panels::render` runs every frame before the world pass. For each active panel (a TextMesh whose
layout is already drawn at the same size keeps its texture and skips the rest) it sets
the tree size and clock, loads images, builds the draw list and draws it with
`UiRenderer::render` into the panel's own `Rgba8UnormSrgb` texture (cleared transparent). The texture
is `size * resolution` pixels, capped at 4096, and is recreated when that changes. It returns one
`WorldQuad` per panel (model = the object's world matrix scaled to the size in metres, `color` = tint)
and the texture views. The quads go to `WorldViews::views` as `extra`, so every camera sees them.
Panels on inactive objects are skipped, and `forget_objects` drops panels on destroyed objects.

**Input routing.** `Surface` is `Screen` or `Panel(id)`. `App` keeps `pointer_on`, `keys_on`,
`buttons_down` and `pointer_px`, and `handle_on(surface, input)` runs one `Input` on that surface's
tree and interaction.

- `route_pointer` runs on mouse move. With no button down it asks `surface_at(px, py)`; the surface
  that is left gets `PointerLeave`, the new one gets `PointerMove`.
- `surface_at`: if the **screen UI** has an element at the point, it wins. Otherwise
  `camera_ray(px, py)` casts a ray, `Panels::hit` picks the nearest interactive panel it meets, and
  the point becomes the hit in that panel's UI pixels. Otherwise it is the screen.
- **`pointerEvents: none` rule.** Screen UI wins wherever `UiTree::hit_test` finds an element other
  than the root. A full-screen layout box (a HUD wrapper) would therefore hide every panel behind it.
  Layout boxes that cover the screen must set `pointerEvents: "none"`; children with their own
  handlers still get events.
- A drag stays with the surface it started on. While a button is down, the position is projected onto
  that panel's plane with `Panels::project` (outside its bounds too), or `(-1e6, -1e6)` if the ray
  misses.
- Press, release, wheel and cursor go to `pointer_on`. The cursor shape and image come from that
  surface's tree. A press sets `keys_on`, so keys, text and IME go to the surface clicked last (and the
  `focus` op also sets it, through `surface_of(node)`). `Modifiers` and `WindowBlur` go to every
  surface. Each panel gets `Input::Refresh` per frame.
- IME is allowed when the focused surface has an editor. For a panel the candidate-window area is not
  set.
- `camera_ray` takes the last view whose viewport contains the point (the camera drawn on top), then
  unprojects the near and far NDC points through the inverse `view_proj`. `ray_quad` intersects the
  ray with the quad plane in the quad's own space and returns `(u, v, distance)` with (0, 0) at the
  top-left. `None` means parallel or behind.

## Layers and culling

Every GameObject has a `layer` from 0 to 31 (`GameObject.layer`, op `scene.layer id n`, default 0;
`ScriptScene::layer` reads it, 0 for unknown ids). `LayerMask`
(the `LayerMask` API) names layers: Unity's built-ins (0 Default, 1 TransparentFX,
2 Ignore Raycast, 4 Water, 5 UI) plus the game's `project.json` `layers` (`{ "8": "Player" }`,
passed on by `info.rs`). A mask is a `u32`, a bit per layer; scripts may use signed masks (`~mask`),
which are made unsigned before they cross the op boundary. Missing or null masks mean every layer
(`ALL_LAYERS`).

**What a mask filters.**
- **Camera** `cullingMask`: the camera draws only meshes, planes, sprites, panels, particles and halos
  on those layers. `layerCullDistances` (32 numbers, 0: out to the far plane) hides a layer's things
  beyond a distance, measured along the view, or straight from the camera with `layerCullSpherical`.
  The app does this in `WorldViews::views` with `Camera::shows(layer, at, position, forward)`, using
  each object's origin. Every list is held as `Tagged { layer, at, item }` and filtered per camera,
  so the `WorldView`s already hold only what that camera draws. Panels return `(object, quad)` pairs
  so their quads carry the panel object's layer.
- **Light** `cullingMask`: `fs_mesh` checks the mask against each instance's `layer` (`in_mask`), so a
  light lights only those layers. The shadow-casting light's mask also picks which meshes cast its
  shadows.
- **Mirror** and **ReflectionProbe** `cullingMask`: the layers drawn into the reflection or cubemap.
  Set them before the component starts.

**Frustum culling** ([cull.rs](../crates/platypus_render/src/world/cull.rs)) runs in `render_views_with`,
per view. `Frustum::from_view_proj` takes the six planes from the matrix (wgpu depth 0 to 1; works for
perspective and orthographic) and tests spheres and boxes. Meshes use the box of their mesh data
(`bounds`) moved by the instance matrix (`transform_aabb`); quads use `QUAD_BOUNDS`.
- Opaque runs get a `visible` flag. Opaque meshes out of view are skipped in the colour pass but
  **still drawn into the shadow map**, so a plank above the camera still shadows the floor in view.
  Runs are split by `visible` as well as by mesh and texture.
- See-through meshes and quads out of view are dropped before sorting.
- Point and spot lights whose range sphere misses the frustum are dropped; directional lights never
  are. The shadow light's index is looked up again in the kept list for each view.
- Shadow casters outside every shadow layer of their lights are left out of the shadow maps.
- `WorldRenderer::stats()` returns `WorldStats` (meshes, quads and lights drawn and culled, summed
  over the views of the last `render_views` call, and `shadow_casters`, the casters drawn into shadow maps),
  which the tests use.

**LOD groups.** `LODGroup` (`size`, `setLODs([{ screenRelativeTransitionHeight,
renderers }])`, `forceLOD(i)`) sends `render.lodGroup`. Levels go from most to least detailed, and the
heights must go down. For each camera `views()` computes how tall the group looks: `Camera::screen_height(size, distance)`
is `size / (2 · distance · tan(fov / 2))` (perspective) or `size / (2 · half_height)` (orthographic),
where `size` is the group's size times the largest world scale of its object. That is multiplied by
`QualitySettings.lodBias` (`Quality.lod_bias`; Low 0.4, Medium 0.7, High 1, Ultra 2). The first
level whose height is at most that value is shown; below the last, nothing. The renderers of the other
levels are left out of that camera's `meshes` (`Tagged.renderer` holds the MeshRenderer id). A forced
level wins at any distance. Groups are removed with `render.remove` or when their object is destroyed.

`examples/layers` shows camera masks and cull distances (with a minimap camera that sees only map
markers), field of view and render distance, and LOD groups with `lodBias`. Light, probe and mirror
masks are covered by the `M5-RND-15` golden.

## Quality settings

`WorldRenderer` has the knobs; scripts set them through `QualitySettings`
(`QualitySettings`, native), whose levels (Low / Medium / High / Ultra, overridable in the game's
`package.json` under `platypus.quality`) send `render.quality` (anti-aliasing, render scale, shadow mode,
soft filter, `lodBias`, `vSyncCount`, anisotropic filtering, texture mip limit) and `render.shadowSettings`
(distance, map size, cascades). The default level is applied when the
game starts; the app copies the values onto the renderer before each frame.

- **MSAA** (`msaa`): the main world pass draws into a multisampled colour target (cached by size,
  format and count) with a multisampled depth buffer, resolving into the target (or the bloom HDR
  texture). Pipelines are cached by format and sample count. `supported_samples` lowers the count to
  what the GPU allows for the format and depth: without `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`
  (requested at device creation when the adapter has it) only WebGPU's guaranteed 1 and 4. Mirror
  and probe renders stay single-sampled.
- **Render scale** (`render_scale`, 0.25 to 2): `render_views` draws the whole world (probes,
  mirrors, bloom) into a texture of the scaled size (`upscale.rs`) and stretches it over the target
  with a bilinear blit. Screen UI is drawn afterwards at full resolution.
- **Vsync** (`vSyncCount`, 0 or 1, on by default; `Quality.vsync`): the app calls `WindowSurface::set_vsync` before each frame
  (never waiting for it in screenshot runs), which switches between `AutoVsync` and `AutoNoVsync`. With it off, `Application.targetFrameRate` caps the
  frame rate (see [platform.md](platform.md)). The quality choice is saved in `PlayerPrefs` as `platypus.quality`
  and restored at startup; its vsync is kept only with `playerVSync: true` (every save writes it), else the level's is used.
- **Shadow quality** (`shadow_quality`: `Disable`, `HardOnly`, `All`; `soft_shadow_radius` 1 to 3: `QualitySettings.softShadowQuality` `low`, `medium` or `high`):
  the shadow pass is skipped when disabled, soft shadows become one sample under `HardOnly`, and the
  soft filter is a (2r + 1)^2 box of comparison samples (3x3, 5x5 or 7x7; the radius is in `GpuLight.shadow`).
- **Texture quality** (`anisotropicFiltering`: `disable`, `enable`, `forceEnable`; `globalTextureMipmapLimit`
  0 to 3): `QualitySettings` sends them in `render.quality` (`M5-QUA-02`). `Anisotropic` sets how
  each texture's `anisoLevel` (a Texture option, 1 to 16, trilinear only) is honoured: `Disable` makes it 1,
  `Enable` uses the texture's level, `ForceEnable` uses at least 9. The mip limit drops that many top
  levels of every texture. Samplers are cached per filter, wrap and anisotropy.

### Render pipeline

Platypus has one render pipeline, as Unity 7 does (it keeps URP; HDRP and the Built-in pipeline go
away). `PipelineAsset` (`world/pipeline.rs`, Unity's URP asset) is plain settings, all on by
default: `volumetric_fog`, `max_additional_lights`, `additional_light_shadows` and `hdr`. Each frame
the app copies the quality level's asset onto `WorldRenderer.pipeline` (`world_view::Quality.pipeline`,
parsed from `render.quality` arguments 9 to 12; a light count of -1 means no cap). What they do:

- **No `volumetric_fog`:** the fog's light shafts and god rays are dropped; fog is drawn without them.
- **`max_additional_lights`:** a view gets the main light (the brightest directional) plus the nearest N others.
- **No `additional_light_shadows`:** the shadow plan has no spot or point light maps (the main light still casts).
- **No `hdr`:** no post pass, so no bloom, exposure or tonemapping; colours clip at white.

The quality levels set them: Low (the phones' tier) has no shafts, 8 additional lights and no local
shadows; Medium 32 lights and no local shadows; High and Ultra everything. `QualitySettings` has
`volumetricFog`, `hdr`, `additionalLights` and `additionalLightShadows` (and `autoExposure`).
`platypus.quality.default` in `package.json` is a level name, or a map by `operatingSystemFamily` with a
`default` key (`{ "Android": "Low", "default": "High" }`). `platypus.renderPipeline` and
`renderPipelineSettings` no longer pick anything: they log a warning. (History: a Built-in /
Universal / HD choice existed briefly before this.) Tests `M7-RP-01` to `M7-RP-03`.

### Real-world light units

`platypus.lightUnits` in `package.json` is `"physical"` or `"legacy"` (the default: Platypus's own units);
scripts read it as `GraphicsSettings.lightUnits`. It is a project switch, not a pipeline
(`Manifest.physical_units` in `info.rs`, passed to `WorldViews::with_physical_units` and
`WorldRenderer.physical_units`). With `physical`:

- Light intensity is read as lux for directional lights (divided by pi into the renderer's units) and
  as lumens for spot and point lights (divided by 4 pi squared: lumens to candela over a sphere,
  then by pi). The app does this when it handles the light op.
- **Pre-exposure:** in the final pass everything drawn is multiplied by each camera's last exposure,
  so real-world values (a 200000 nit view is past fp16's 65504) fit the HDR target, and the post pass
  divides it out. Test `M7-HD-01`.
- `Camera.aperture`, `shutterSpeed` and `iso` (defaults f/16, 1/200 s, ISO 200, HDRP's) give
  `physicalExposure` = log2(N^2 / t) - log2(ISO / 100), an EV100 to use as `RenderSettings.fixedExposure`.
- `Light.illuminanceAt(point, normal?)` is a light meter: the lux from every light (lumens to candela over
  4 pi, inverse square, cosine), ignoring shadows. `Light.measureIlluminance` also counts shadows with
  physics rays (walls need colliders) and resolves after the next physics tick. Test `M7-HD-02`;
  `examples/light-units` is the manual check.

## Cooked texture uploads

`WorldRenderer::set_texture` builds the mip chain (`mip_chain`) and calls the shared upload with a
`CookedTexture { width, height, format, srgb, mips, filter, wrap, anisotropy }`. `TexelFormat` is `Rgba8`,
`Bc1` (8 bytes per 4 x 4 block) or `Bc3` (16). `set_cooked_texture` uploads such levels as they are, with
the matching wgpu format (the sRGB variant when `srgb`; a linear view format for the sampling path) and
whole-block row sizes. It returns false for data that fails `is_valid`, is too big, or is BC when the GPU
lacks `TEXTURE_COMPRESSION_BC` (`supports_bc`; `gpu.rs` requests it when the adapter has it). The app
then decodes the cooked texture and uses `set_texture`. How cooking makes them:
[assets-and-models.md](assets-and-models.md#cooking).

## Limits

- Only the first directional light with shadows casts sun shadows; spot and point lights share 24 layers,
  nearest first. Casters come from the main screen view's opaque and cutout meshes (no transparent casters).
- Bloom, exposure settings and tonemapping are one setting for every camera (auto exposure's adapted state is per camera); FXAA follows the main view's camera.
  Mirrors, probes and render textures are ungraded.
- Mirrors are flat, rendered only for the main view, show no mirrors inside mirrors, and cost a full
  extra scene render each. Other views see the sky in them.
- Probes are captured from the main view's world without mirrors or other probes. A mesh uses one probe
  (by its centre), with no blending between probes; the cube mips are a box blur, not a GGX
  prefilter. The sky is one fixed 128-texel map, and only specular reflections use probes.
- There is no screen-space reflection.
- Water's refraction and depth colour read the opaque scene only (other see-through things are not in the grab); no caustics.
- Skinning is four bones per vertex, in the vertex shader (or a compute pass, opt-in: see Compute skinning). A moving skeleton's matrices are built every frame,
  seen or not (the frustum test needs its bone box); only drawn ones are uploaded.
- Frustum culling is conservative: meshes are tested by the bounding box of their mesh, quads by the unit
  quad, and nothing is occlusion culled. Cull distances are per layer, not per object.
- Panels re-render every frame while visible, with no dirty tracking; only TextMesh panels skip it until their text changes.
- Panels are not occluded by other world quads for hit testing: the nearest interactive panel wins.
- Plane quads are not hit tested.
- Pointer events on a panel use UI pixels of the panel, not the screen scale.

## Tests

Goldens in [platypus_render/tests/world.rs](../crates/platypus_render/tests/world.rs): `M5-RND-05` (a floor
in perspective, a plane seen through a half-transparent one, a textured plane, and screen UI blended
over the view) and `M5-RND-06` (a perspective view, an orthographic top-down view and an inset
drawn in depth order). `M5-RND-07` (lit primitives), `-08` (textured meshes and sprites), `-09` (bloom, additive glows and a
beam) and `-10` (directional shadows) cover the M5.a2 work. The materials work adds `M5-RND-11` (a smoothness by metallic sphere grid under the
procedural sky, with the skybox as background), `M5-RND-12` (a planar mirror: reflected camera, clip plane
and screen-space sampling) and `M5-RND-13` (a box-projected reflection probe in a room). Later goldens: `M5-RND-17` (material maps and
rendering modes under a sky), `-18` (tonemapping, exposure and FXAA), `-19` (a render texture shown on a
monitor quad) and `-20` (cascades, a spot light and a point light; it also checks the shadow map count), and `-21`
(a tube skinned to two bones, bent, with a bent shadow), `-22` (the ground grid: axes, fade, hidden by a box) `-23` (gizmo lines: constant width, faint behind a mesh) `-24` (thick 2D strokes: round joins and caps, soft edges, a 2-pixel line, hidden behind a cube) and `-25` (filled shapes: tessellation units, both fill rules, a golden, the `world_view` unit and JS units). Cooked textures are tested with cooking
(`M5-AST-06`, see [assets-and-models.md](assets-and-models.md#tests)).
Unit tests: `M5-MAT-01` (tangents, `mesh.rs`) and `M5-SHD-01` (shadow planning, `shadows.rs`). The JS units
`M5-MAT-02` (`Material` ops and scene saves), `M5-RTX-01` (render textures) and `M5-SHD-02` (cascades) in
`js/engine/test` were deleted with QuickJS, as were the "JS unit" parts of the `M7-FOG` and `M7-SPOT` tests below.
Render pipeline and light units: `M7-RP-01`..`03`, `M7-HD-01`, `M7-HD-02`.
Auto exposure: `M7-EXP-01` (adapts to the view), `-02` (per camera, split screens), `-03` (metering modes and percentiles), `-04` (fixed exposure, blending, hold, freeze), `-05` (read-back, `Camera.exposure`, reset), `-06` (soft floor and compensation curve).

Fog: `M7-FOG-01` (golden: the three modes against clear air, background clear), `M7-FOG-02` (orthographic depth fog; quads, shapes and strokes fog) and `M7-FOG-03` (`render.fog` and `Camera.fog` reaching `WorldView.fog`, in `world_view.rs`; JS units in `fog.test.ts`) and `M7-FOG-04` (height fog: golden, unit and JS unit; the horizon sinks into it) and `M7-FOG-05` (light shafts: golden, unit and JS unit; the froxel volume) and `M7-FOG-06` (fog volumes: golden, unit in `world_view.rs` and JS unit) and `M7-FOG-07` (fog culling: `FogReach` unit, integration counts, JS unit) and `M7-FOG-08` (spot cones and lantern glows per pixel: golden) and `M7-FOG-09` (typed arrays arriving as number lists, `typed_arrays_arrive_as_number_lists` in the script conformance tests) and `M7-FOG-10` (god rays: golden of a grate of thin bars; the ripple along a row is 30% higher with them) and `M7-FOG-11` (the temporal volume: averaged frames ripple less than one) and `M7-FOG-12` (a turning sun's beams follow without trailing) and `M7-FOG-13` (the volume's noise settings and denoising modes) and `M7-FOG-14` (a turning camera's beams: motion trust, Catmull-Rom history, `motionSamples`) and `M7-FOG-15` (depth bias; shadowed local lights in the volume; light motion). Pyramid spot lights: `M7-SPOT-01` (a wide, thin rectangle, turned with its object) and `M7-SPOT-02` (`spotShape` and `aspectRatio` in the light op, JS unit).
`examples/materials` is the manual check. `M5-PNL-02` (rays and panel quads) is a unit test in `panels.rs`, `M5-PNL-01`
(per-root commits) and `M5-CAM-01` (camera conversions) were JS tests, deleted with QuickJS.
`examples/world` is the manual check (`M5-PNL-03`).
