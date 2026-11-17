# baked-hall

A performance test for baked lighting and levels of detail. A 64 m gallery is lit by 248 point lamps and filled with 549
statues; a camera flies a fixed path through it so frame times compare between runs.

| Key | What |
|---|---|
| `B` | Bake the lamps (`Lightmapping.bake()`), or throw the bake away. Every lamp is marked `bakeMode: "baked"`: live until the bake finishes, then it leaves the live light list |
| `L` | Statue levels of detail on or off (off: `forceLod(0)`, every statue always at full detail) |
| `C` | Pause or resume the flight |

Compare three states with the HUD's frame rate and live light count:

1. **Live** (the start): 60 lights evaluated for every pixel.
2. **Baked** (press `B`, wait for the progress to finish): 0 live lights; the same light from one 3D texture read, with
   bounced light and warm / cool colour bleed from the walls that the live lamps don't have. The baked version has no
   lamp specular, and probes 1.5 m apart can't hold sharp shadow edges.
3. **LOD**: statues are `LODGroup`s with `autoSize` and `fadeTransitionWidth`: five parts up close, two further out,
   nothing when tiny, dithering between levels. Press `L` to see what they cost at full detail (`RenderStats` meshes).

Set `START_BAKED = true` at the top of `src/main.tsx` to start with the bake running (screenshot runs).

Engine features exercised: `Lightmapping` (`setBounds`, `spacing`, `samples`, `bounces`, `bake`, `clear`, `isBaking`,
`isBaked`, `progress`, `error`), `MeshRenderer.contributeGi`, `Light.bakeMode`, `LODGroup` (`autoSize`,
`fadeTransitionWidth`, `setLODs`, `forceLod`), `RenderStats`, `Application.fps`.

## Build and run

```bash
cd tools && cargo run -q -p platypus_build -- build ../examples/baked-hall
cd .. && cargo run --release -p platypus_app -- examples/baked-hall
```

Screenshot run: `platypus-app examples/baked-hall --screenshot out.png --frames 600` (the bake needs a few seconds of
frames to finish before the picture is taken). Design of the bake: `docs/baking.md`.

## Benchmark

`tools/bench/inputs/baked-hall.json` scripts the keys for the windowless benchmark (`1` / `2` set LOD on / off, `4` bakes,
`R` restarts the flight). It runs the same 600 frames of the flight in eight segments, each state twice in an A B B A order
to cancel drift: live full detail, live LOD, live LOD, live full detail, then (after 9000 frames for the bake to finish) baked
full detail, baked LOD, baked LOD, baked full detail. `tools/bench/baked_hall_summary.py` averages the pairs and shows the
spread between them.

```bash
platypus-app examples/baked-hall --bench --bench-input tools/bench/inputs/baked-hall.json --bench-out out.json   --fixed-dt 0.016666667 --size 3840x2160
python -I tools/bench/baked_hall_summary.py out.json
```

Measured on an RTX 5080 (Vulkan), release host, 248 lamps and 549 statues, median frame time. The first table is the
state of the renderer before the optimisations below, the second after all of them; the spread between each state's two
runs was under 10% except where noted.

| State | Before: 3840x2160 | Before: 1280x720 | After: 3840x2160 | After: 1280x720 |
|---|---|---|---|---|
| Live lights, full detail | 6.61 ms (151 fps) | 2.57 ms (389 fps) | 5.88 ms (170 fps) | 1.30 ms (769 fps) |
| Live lights, LOD | 6.70 ms (149 fps) | 2.31 ms (433 fps) | 5.92 ms (169 fps) | 1.36 ms (736 fps) |
| Baked lights, full detail | 2.77 ms (361 fps) | 2.26 ms (442 fps) | 1.38 ms (725 fps) | 1.24 ms (808 fps) |
| Baked lights, LOD | 2.19 ms (456 fps) | 1.81 ms (554 fps) | 1.44 ms (693 fps) | 1.30 ms (771 fps) |

Step by step (each step is its own commit, with its numbers in the message; 720p / 4K medians of the live full-detail and
baked full-detail states; this session's runs, so the "before" row differs a little from the table above):

| Step | Live | Baked |
|---|---|---|
| Before | 2.96 / 6.38 ms | 3.19 / 2.26 ms |
| Lean instance build in `views()` | 2.41 / 6.39 ms | 1.89 / 1.71 ms |
| + frustum pre-cull before copying | 2.66 / 6.53 ms | 1.53 / 1.45 ms |
| + tiled light lists | 1.38 / 5.85 ms | 1.28 / 1.39 ms |
| + cached `autoSize` LOD boxes | 1.30 / 5.88 ms | 1.24 / 1.38 ms |
| + `MeshInstance` built per camera, only for the renderers it keeps | 1.07 / 5.87 ms | 0.95 / 1.00 ms |
| + depth-sliced (clustered) lights past 1.5 MP | 1.07 / about 5.1 ms | 0.95 / 1.00 ms |

What it shows:

- **Baking** removes 248 live lights from every pixel: 4x faster at 4K, where the live frame is pixel-bound.
- **Tiled lights** (each pixel loops over the lights that reach its 32 px screen tile, not all 248) halve the live 720p frame;
  at 4K they gain only about 10%, because the tiles are 2D: a tile still lists lights far in front of or behind the
  surfaces in it. Depth-aware (clustered) lists are the next step for live lighting.
- **Building the instance per camera**: the per-frame pass makes a small `Body` (id, layer, position, matrix) for each of the
  2700 renderers and each camera builds the full 270-byte `MeshInstance` only for the ~100 it keeps: "v: meshes" fell from
  0.43 to 0.13 ms, and the 720p frame from about 1.3 to about 1.0 ms.
- **Depth slices** for large views (past 1.5 MP: 16 slices, 128 px tiles) cut the 4K live frame by about 13% (3 runs each,
  5.9 vs 5.1 ms) and cost too much CPU at 720p, so small views keep 2D tiles. The 4K live frame stays at 5 ms against 1.1
  baked because the lamps genuinely overlap: about 13 per pixel here. That is shading cost, not list length.
- **Pre-culling** in `views()` (drop meshes outside the frustum before they are copied, when no light casts shadows and there
  is no mirror or probe) is where the 720p CPU time went: the renderer's packing fell from 0.3 to 0.1 to 0.2 ms and
  `views()`'s tail from 0.4 to 0.8 ms to 0.2 ms.
- **LOD** still saves little here: the camera sees about 100 meshes of 2700 after culling, so there are few draws to save,
  and the live frame is bound by lights, not meshes. The small differences between its rows are inside the noise.
- Single runs are noisy (an early un-interleaved run measured 187 fps for a state that later measured 389): compare the
  spread column of `baked_hall_summary.py` before trusting a small difference.

### Where the CPU time goes

`PLATYPUS_WORLD_TIMES=1` prints the world pass's average phase times to stderr every 300 frames
(`platypus_render::world::frame_times`). After the steps above, at 720p: `WorldViews::views` about 0.9 ms (building every
renderer's `MeshInstance` 0.4 ms, `autoSize` groups 0.2 ms, LOD selection 0.06 ms, filtering and copying 0.2 ms), the
renderer's packing 0.1 to 0.2 ms, tiles 0.04 ms, upload 0.03 ms, submit 0.1 ms. What is left is spread across many
per-renderer passes; the next idea is a list of instances kept between frames, rebuilding only renderers that changed.
