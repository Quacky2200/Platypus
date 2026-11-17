# forest-flight

A forest to fly over, built to show levels of detail for geometry **and textures** without pop-in. A camera flies a loop
over about 2,350 trees on 12 x 12 chunks of 64 m, over hills, a river, a pond and a gravel path, under the procedural sky
with a cloud layer, fog and a sun with shadows.

## How the levels of detail work

Every chunk is one `LODGroup` with three levels. Each level is its own meshes **and its own textures**, and the group dithers
one level into the next over a narrow band (`fadeTransitionWidth`), so geometry and texture swap together with no hard pop:

| Level | Until about | Trees | Textures | Ground |
|---|---|---|---|---|
| near | 120 m | every tree on its own: curved trunk, real branches and twigs, a crown of leaf clusters (broad-leaf) or tiers of needle branches (fir); a solid low-poly crown that casts the shadow | bark 512 px, foliage 512 x 256 | mesh every 2 m, 512 px with a close-up grain map |
| mid | 350 m | the chunk's trees merged into one trunk mesh and one crown mesh of a few big cards | bark 128 px, foliage 128 x 64 | every 4 m, 128 px |
| far | 1.6 km | the chunk's trees as crossed billboards of a silhouette in one 64 x 32 atlas | 64 x 32 | every 16 m, 32 px |

A tree 12 m tall is about 40 px high on screen at 300 m, which is what the mid and far textures are sized for. The textures
are made by `tools/make_forest_textures.py` (standard library only; the smaller sizes are box-filtered down from the biggest,
so a distant tree is the same picture, blurrier). Chunk meshes are built relative to the chunk's centre, where its object
stands, so the group measures distance to the middle of the chunk and has a fixed size (nothing is re-measured each frame).

**Streaming the near trees.** The individual trees (three renderers each) exist only for chunks within 175 m of the camera
and are destroyed past 215 m; the chunk's `LODGroup` is told its new near renderers each time (`setLODs`). The near level
starts at about 120 m, so a chunk's trees are built well before they can be seen, and the scene holds about 500 individual
trees instead of 2,350. That removed most of the per-frame CPU work (a renderer costs about 130 ns a frame just to be
looked at) and the start-up time. Pressing `L` (geometry levels off) builds every tree to show what the alternative costs.

What it also has:

- **Trees** in nine variants (five broad-leaf, four fir) shared by every tree of a kind, so thousands of trees cost a handful
  of meshes. The near trees sway in the breeze (a gust field moves over the land): the chunks within 90 m of the camera swing
  their trees, half of them each frame.
- **Plants**: grass tufts, four kinds of flowers and bushes, merged per chunk. Grass thins out in three steps (layers the camera
  cuts at 110, 80 and 50 m, each holding a share of the tufts) and flowers and bushes go at 150 m (`Camera.layerCullDistances`).
- **Water**: one plane under the whole land; the river and the pond are where the ground dips below it. Scrolling normal map.
- **Gravel path** in two texture levels per chunk column.

## Keys

| Key | What |
|---|---|
| `K` | near fade on or off: foliage within 4 m of the camera dithers away (`Material.nearFadeDistance`) |
| `V` | camera height: over the crowns, through them, among the trunks |
| `T` | texture mip limit (0 to 3) |
| `A` | anti-aliasing 4x / 2x / off |
| `X` | LOD cross-fade on or off: off, the levels pop |
| `Y` | texture levels of detail on or off: off, every level uses the 512 px textures (the HUD shows the texture memory) |
| `L` | geometry levels of detail on or off: off, everything at full detail |
| `W` | wind, `S` shadows, `G` grass and flowers |
| `C` | pause the flight, `Z` slow it to a crawl, `H` hide the panel |

## What went wrong at first, and what fixed it

- **Speckle over the crowns.** Leaf cards casting soft, cut-out shadows onto each other made noise that looked like an
  artefact. Leaves no longer cast; each near tree has a solid, low-poly crown blob (a little inside the leaves, in their
  green) that casts a clean shadow. Mid and far levels cast nothing.
- **Popping.** The first version faded over a third of each level's range (a stippled band 40 m deep) and the mid level
  looked very different from the near one. The fade is now 0.18 and the mid crowns use many smaller clusters, so the
  levels look alike where they meet.
- **The camera flew through crowns.** It bobbed down to 16 m over the ground while a fir can be 21 m tall; frames inside a
  giant leaf card read as huge jumps and made the frame time spike. It now stays at least 28 m above the ground.
- **Frame rate.** The frame was CPU-bound (the same time at 360p and 1080p): 8,600 renderers looked at every frame. Streaming
  the near trees, a fixed LOD size, fewer leaf cards per crown and sway on half the trees each frame took the 720p frame
  from 5.3 ms to 2.7 ms.

## A tree right in front of the camera

When a crown fills the view, nothing can be culled (all of it is visible): the cost is overdraw, hundreds of leaf cards each
shaded with lighting, shadows and 4x MSAA. The first version's camera sometimes flew into crowns (17 fps in the worst frames).
What helps, in this example:

- the camera flies above the crowns by default (`V` to fly through them or among the trunks);
- `nearFadeDistance` on the foliage materials: cards within 4 m of the camera dither away (`K` turns it off to compare).
  Flying through crowns at 14 m, 640x360: the 99th percentile frame went from 10.4 to 6.9 ms and the worst from 19.9 to 11.5 ms
  (1920x1080: 9.6 to 6.3 and 15.8 to 7.5);
- shadow casters are culled per cascade, not once per light (the engine used to draw every caster into every cascade);
- the near trees exist only for chunks within 175 m, so there are about 500 individual trees, not 2,350.

- the engine's **depth pre-pass** (opaque and cut-out meshes' depth first, then lit once). 1920x1080 medians, pre-pass off to on:
  over the crowns 3.19 to 2.84 ms, through them 3.57 to 2.78, among the trunks 3.90 to 2.82 (99th percentile 6.05 to 3.90).
  `PLATYPUS_DEPTH_PREPASS=0` turns it off; `tools/bench/forest_prepass.sh` measures it.

Typical frames among the trees are now 2.4 to 2.9 ms.

## Benchmarks

`tools/bench/inputs/forest-flight.json` runs the flight in seven states, each also turning the one before's option off.
Windowless, RTX 5080, fixed 1/60 s steps:

```bash
platypus-app examples/forest-flight --bench --bench-input tools/bench/inputs/forest-flight.json \
  --bench-out out.json --fixed-dt 0.016666667 --size 1280x720
```

| State (each also turns off the one before's option) | 1280x720 | 1920x1080 |
|---|---|---|
| Default (4x AA, shadows, grass, wind, cross-fade) | 2.80 ms (357 fps) | 2.59 ms (386 fps) |
| 2x AA | 2.67 ms | 2.83 ms |
| No AA | 2.72 ms | 2.80 ms |
| No shadows | 2.10 ms | 2.06 ms |
| No grass | 1.95 ms | 1.91 ms |
| No wind | 1.86 ms | 1.99 ms |
| No geometry levels of detail (all 2,350 trees at full detail) | 4.19 ms | 4.34 ms |

Means, with the depth pre-pass on (single runs: differences of a few tenths of a millisecond between rows are noise).

- Resolution changes almost nothing: the frame is bound by the CPU (renderers, shadows' second pass over them, the sway).
- **Geometry LOD with streaming is worth 2.2x** against building every tree at full detail (1.9 ms against 4.2 ms; 2.7x before
  the depth pre-pass, which made the full-detail case cheaper).
- The single biggest costs left are shadows (0.3 to 0.8 ms: a second pass over the casters) and the sway (0.2 ms).

**Popping**, measured: `tools/bench/make_pop_input.py` writes a bench input of one-frame segments, `--bench-shots` saves a
PNG of each and `tools/bench/frame_diff.py` compares consecutive ones (the HUD masked). Over 480 frames of the flight
(8 s, 130 m) no step is more than 1.8x the median step, so no level change shows as a jump bigger than the camera's own
motion; with the camera flying through crowns (the bug above) there were 12 steps over twice the median.

## Build and run

```bash
python -I tools/make_forest_textures.py          # only to remake the textures; they are committed
cd tools && cargo run -q -p platypus_build -- build ../examples/forest-flight
cd .. && cargo run --release -p platypus_app -- examples/forest-flight
```

Screenshot run: `platypus-app examples/forest-flight --screenshot out.png --frames 600`.
