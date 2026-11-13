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

Measured on an RTX 5080 (Vulkan), release host, 248 lamps and 549 statues (median frame time; the spread is the gap between
the state's two runs):

| State | 3840x2160 | 1280x720 |
|---|---|---|
| Live lights, full detail | 6.61 ms (151 fps) | 2.57 ms (389 fps) |
| Live lights, LOD | 6.70 ms (149 fps) | 2.31 ms (433 fps) |
| Baked lights, full detail | 2.77 ms (361 fps) | 2.26 ms (442 fps) |
| Baked lights, LOD | 2.19 ms (456 fps) | 1.81 ms (554 fps) |

What it shows:

- **Baking** removes 248 live lights from every pixel: 2.4 to 3 times faster at 4K, where the frame is pixel-bound.
- **LOD** saves about a quarter once the lights are gone (baked: 25% at both sizes). Live at 4K the 248-light fragment shader
  hides it completely. At 720p the frame is CPU-bound (about 2 ms of `WorldViews::views` and the renderer's packing for ~2700
  instances), so what LOD saves there is mesh work, not pixels.
- Single runs are noisy: an earlier un-interleaved run at 720p measured 187 fps for the same live state, and showed
  baked + LOD slower than baked at full detail, which the interleaved runs do not. Compare the spread column before trusting
  a small difference.

### Where the CPU time goes

`PLATYPUS_WORLD_TIMES=1` prints the world pass's average phase times to stderr every 300 frames
(`platypus_render::world::frame_times`). At 720p the renderer itself is cheap (packing 0.2 to 0.4 ms, upload 0.05, submit 0.1,
drawing a handful of runs); `WorldViews::views` is 1.3 to 2 ms of the frame: about 0.5 ms building every renderer's
`MeshInstance`, 0.25 ms measuring `autoSize` groups, 0.25 to 0.4 ms for the lights, fog volumes and beams, 0.1 ms selecting LOD
levels and 0.3 ms filtering and copying. No single hot spot: the ideas that would help are a per-frame list kept between frames
(only changed renderers rebuilt) and culling before copying.
