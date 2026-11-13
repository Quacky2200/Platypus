# baked-hall

A performance test for baked lighting and levels of detail. A 64 m gallery is lit by 60 point lamps and lined with 63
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
