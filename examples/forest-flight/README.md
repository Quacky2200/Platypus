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

A tree 12 m tall is about 40 px high on screen at 300 m, which is what the mid and far textures are sized for. The mesh levels
and the texture levels are made by `tools/make_forest_textures.py` (standard library only; the smaller sizes are box-filtered
down from the biggest, so a distant tree is the same picture, blurrier). Chunk meshes are built relative to the chunk's
centre, where its object stands, so the group measures distance to the middle of the chunk and has a fixed size (nothing is
re-measured each frame).

What it also has:

- **Trees** in nine variants (five broad-leaf, four fir) shared by every tree of a kind, so thousands of trees cost a handful
  of meshes. The near trees sway in the breeze (a gust field moves over the land); the chunks within 120 m of the camera
  swing their trees, and the rest stand still.
- **Plants**: grass tufts, four kinds of flowers and bushes, merged per chunk, on layers that the camera drops past 100 and 150 m
  (`Camera.layerCullDistances`).
- **Water**: one plane under the whole land; the river and the pond are where the ground dips below it. Scrolling normal map.
- **Gravel path** in two texture levels per chunk column.

## Keys

| Key | What |
|---|---|
| `T` | texture mip limit (0 to 3) |
| `X` | LOD cross-fade on or off: off, the levels pop |
| `Y` | texture levels of detail on or off: off, every level uses the 512 px textures (the HUD shows the texture memory) |
| `L` | geometry levels of detail on or off: off, everything at full detail |
| `W` | wind, `S` shadows, `G` grass and flowers |
| `C` | pause the flight, `H` hide the panel |

## What went wrong at first, and what fixed it

- **Speckle over the crowns.** Leaf cards casting soft, cut-out shadows onto each other made noise that looked like an
  artefact. Leaves no longer cast; each near tree has a solid, low-poly crown blob (a little inside the leaves, in their
  green) that casts a clean shadow. Mid and far levels cast nothing.
- **Popping.** The first version faded over a third of each level's range (a stippled band 40 m deep) and the mid level
  looked very different from the near one. The fade is now 0.18 and the mid crowns use many smaller clusters, so the
  levels look alike where they meet.
- **Frame rate.** Near crowns had about 240 leaf cards each; now about 150, and the transitions are further out.

## Benchmark

`tools/bench/inputs/forest-flight.json` runs the flight in five states (each also turning the one before's option off):
default, no shadows, no grass, no wind, no cross-fade. Windowless, 1280x720, RTX 5080:

```bash
platypus-app examples/forest-flight --bench --bench-input tools/bench/inputs/forest-flight.json \
  --bench-out out.json --fixed-dt 0.016666667 --size 1280x720
```

| State | Median frame |
|---|---|
| Default (shadows, grass, wind, cross-fade) | 3.6 ms (266 fps) |
| No shadows | 3.7 ms |
| No shadows, no grass | 3.1 ms |
| ... no wind | 3.7 ms |
| ... no cross-fade | 3.2 ms |

Runs of this machine vary by about 10%, so only the gaps between the first and last segments are more than noise: the
frame is bound by drawing the leaf cards (alpha-tested overdraw under 4x MSAA) and by about 2 ms of CPU for ~2,400 chunk
objects and their meshes.

## Build and run

```bash
python -I tools/make_forest_textures.py          # only to remake the textures; they are committed
cd tools && cargo run -q -p platypus_build -- build ../examples/forest-flight
cd .. && cargo run --release -p platypus_app -- examples/forest-flight
```

Screenshot run: `platypus-app examples/forest-flight --screenshot out.png --frames 600`.
