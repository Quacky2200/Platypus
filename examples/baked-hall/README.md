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

`tools/bench/inputs/baked-hall.json` scripts the keys for the windowless benchmark: the same 600 frames of the flight (`R`
restarts it) in four states, one after the other: live lights with full detail (`L` turns LOD off), live lights with LOD,
baked lights with LOD (`B`; its 9000 warm-up frames give the bake time to finish), baked lights with full detail.

```bash
platypus-app examples/baked-hall --bench --bench-input tools/bench/inputs/baked-hall.json --bench-out out.json \
  --fixed-dt 0.016666667 --size 3840x2160
```

Measured on an RTX 5080 (Vulkan), release host, 248 lamps and 549 statues:

| State | 3840x2160 | 1280x720 |
|---|---|---|
| Live lights, full detail | 112 fps | 187 fps |
| Live lights, LOD | 108 fps | 192 fps |
| Baked lights, LOD | 178 fps | 176 fps |
| Baked lights, full detail | 208 fps | 215 fps |

What it shows:

- **Baking pays when pixels dominate:** at 4K dropping 248 live lights for the probe texture is about 1.6 to 1.9 times
  faster. At 720p the frame is limited by about 5 ms of CPU-side render work (2700 mesh instances), so lights don't show.
- **LOD did not help here, and baked + LOD is slower than baked at full detail.** The camera sees roughly 100 meshes of
  2700 after frustum culling either way, so there are few draws to save, and the cross-fade draws both levels in its
  zone and discards pixels. This is a finding, not a tuned result: try `fadeTransitionWidth: 0` in `src/main.tsx`.
- Runs vary by tens of percent with GPU clocks and what else is running (an earlier run with brighter lamps measured
  127 fps live against 315 to 389 baked at 4K). Repeat before trusting a small difference.
